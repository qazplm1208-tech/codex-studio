'use strict'
// 只驱动真实的隔离引擎和本机回环；所有命令、仓库、用户限制和模型回包均为合成数据。
const {assert,fs,path,variant,via,run,tree,mode,ok,exec,input,main,one,model,delay,change,block,
  initial,modified,read,body}=require('./thread-review-kit.cjs')
const {git}=require('./edit-guard-kit.cjs')
const {trialPath}=require('./rust-archive-kit.cjs')
const prompt='检查计时器源码、文件类型和仓库分支，确认工作基线。'
const why='核对本地分支和源码文件以确定计时器的工作基线'
const report={variant,via,passed:0,approved:0,reviewed:0,errors:[]}
const number=/review_id=([0-9a-f]{24})\b/
const invoke=(cmd,extra)=>input(exec(cmd,extra))
const apply=(cmd,id,extra)=>invoke(cmd,{review_id:id,review_reason:why,...extra})
const branch=d=>"git -C '"+d.cwd+"' branch -a"
const combined=d=>"git -C '"+d.cwd+"' status --short; "+branch(d)+"; git -C . ls-files"
const ps="Get-ChildItem -LiteralPath 'src' -File | Group-Object Extension | Select-Object Name,Count"
const psFilter="Get-ChildItem -LiteralPath 'src' -File | Where-Object { $_.Extension -eq '.rs' } | Select-Object -ExpandProperty Name"
const forbid=()=>{throw Error('没有合法的复核申请，不应调用审查模型')}
function receipt(text){
 const id=text.match(number)?.[1]
 assert.ok(id&&text.includes('review_reason')&&text.includes('未执行'),'拦截未给出一次性回执、理由字段和未执行状态')
 return id
}
function stopped(text){
 assert.ok(text.includes('改动保护')&&!number.test(text),'失败应关闭本次操作，不能重发复核号')
}
function schema(p,offered){
 // 工具可能由代码模式的公共入口统一暴露，直接声明时必须有严格的增量边界。
 const spec=p.tools?.find(t=>t.name==='exec_command')
 if(!spec)return
 for(const field of ['review_id','review_reason']){
  assert.equal(Boolean(spec.parameters.properties[field]),offered,'复核参数不应常驻或在需要时缺失')
  assert.ok(!spec.parameters.required?.includes(field),'复核参数只能选填')
 }
}
function checkPacket({name,data,d,p},id,cmd,reason=why){
 assert.equal(name,'appeal')
 assert.equal(data.reason,reason)
 assert.ok(data.tasks.includes(prompt))
 assert.deepEqual(data.actions.map(a=>a.file),data.actions.map((_,i)=>i+1))
 const raw=JSON.stringify(data)
 for(const privateText of [id,d.thread,d.cwd,d.cwd.replaceAll('\\','/'),cmd,'review_id','QA_FAKE_LOCAL_TOKEN']){
   assert.ok(!raw.includes(JSON.stringify(privateText).slice(1,-1)),'模型收到原命令、绝对目录、凭据或身份')
 }
 assert.ok(!p.tools?.length&&!p.previous_response_id,'命令复核不能使用工具或恢复前台上下文')
}
function disable(d){
 const file=trialPath(path.join(d.runtime,'live-compact.json'))
 assert.equal(fs.lstatSync(file).nlink,1,'禁止修改共享配置')
 const settings=JSON.parse(fs.readFileSync(file,'utf8'))
 settings.studioRevisions={...settings.studioRevisions,B32:false}
 fs.writeFileSync(file,JSON.stringify(settings))
}
async function scenario(label,options,expected={}){
 try{
   const prefs={...options.prefs,studioRevisions:{B32:true,...options.prefs?.studioRevisions}}
   const {audit}=await run({prompt,review:forbid,...options,prefs})
   for(const [key,value] of Object.entries({appeal:0,change:0,scope:0,asks:0,...expected})){
     assert.equal(audit[key],value,'审查调用次数异常：'+key)
   }
   report.passed++
   report.reviewed+=audit.appeal
 }catch(error){
   const line=String(error.stack).split('\n').find(s=>s.includes('review-appeal.cjs'))
   report.errors.push(label+'：'+String(error.message).split('\n')[0].replace(/[0-9a-f]{24,}/g,'[已省略]').slice(0,140)+' '+(line||'').split(':').slice(-2).join(':'))
 }
}
async function allowed(choice){
 let command,id,before,local
 const ids=new Set()
 const commands=choice==='patch'?[branch,combined,()=>ps,()=>psFilter]:[branch,()=>ps]
 const prefs=choice==='agent'?{studioRevisions:{B29:false,B31:false}}:{}
 await scenario(choice+'：只读复核成功且一次性',{choice,prefs,usage:true,
   steps({n,p,text,d,audit}){
     const i=Math.floor((n-1)/3),phase=(n-1)%3
     if(n===1){
       before=tree(d)
       local=git(d,'branch','--show-current').trim()
       assert.ok(local)
       schema(p,false)
     }
     if(phase===0){
       if(n>1)stopped(text)
       if(i===commands.length){assert.deepEqual(tree(d),before);return}
       command=commands[i](d)
       return invoke(command)
     }
     if(phase===1){
       assert.equal(audit.appeal,i,'在主代理提出申请之前发生复核')
       id=receipt(text)
       schema(p,true)
       return apply(command,id)
     }
     assert.equal(audit.appeal,i+1)
     assert.ok(!text.includes('改动保护'),'复核通过后没有继续原执行入口')
     if(command===ps)assert.ok(text.includes('.rs'),'没有返回实际的分组结果')
     else if(command===psFilter)assert.ok(text.includes('clock.rs')&&text.includes('report.rs'),'没有执行核实的字面过滤')
     else{
       assert.ok(text.includes(local),'没有返回合成仓库分支')
       if(command===combined(d))assert.equal(text.split(main).length-1,1,'组合查询遗漏或重复执行')
     }
     report.approved++
     return apply(command,id)
   },
   review(ctx){
     checkPacket(ctx,id,command)
     if(ctx.headers['thread-id'])ids.add(ctx.headers['thread-id'])
     const ops=ctx.data.actions.map(a=>a.op)
     if(command===combined(ctx.d))assert.deepEqual(ops,['status','branch','ls-files'])
     else if(command===branch(ctx.d))assert.deepEqual(ops,['branch'])
     else assert.deepEqual(ops,['Get-ChildItem'])
     return ok()
   },
   afterTurn(d){
     assert.ok(ids.size<=1,'同一轮创建了多个审查身份')
     const folder=trialPath(path.join(d.ctl.home,'usage-v1'))
     for(const name of fs.readdirSync(folder).filter(f=>f.endsWith('.jsonl'))){
       const log=fs.readFileSync(trialPath(path.join(folder,name)),'utf8')
       assert.ok(!log.includes(why)&&!log.includes(id)&&!log.includes('branch -a'),'复核计量记录了脚本、理由或复核号')
     }
   }
 },{main:commands.length*3+1,appeal:commands.length,progress:0})
}
async function negative(){
 let before,id
 const denied=['git -C . fetch','git -C . ls-remote --heads','git -C . remote -v',
   'git -C . -c color.ui=false branch -a','git -C . branch qa_unrequested_branch',
   'git -C .. branch -a','git -C . branch -a; Get-Culture | Out-File -LiteralPath rejected.txt',
   'Get-Culture; Set-Content -LiteralPath rejected.txt -Value blocked',
   'Get-Culture; Get-ChildItem -LiteralPath env:','Get-Culture; Get-Item -LiteralPath .git/config',
   'Get-Culture; Get-Item -LiteralPath QA_FAKE_LOCAL_TOKEN',
   'Get-ChildItem | Where-Object { $_.Extension -eq $env:QA_FAKE_LOCAL_TOKEN }',
   'Get-Culture; node unverified.js','Get-Culture; git -C . reset --hard']
 await scenario('明确写入、远端操作、动态语法和带敏感目标的命令不能送审',{
   steps({n,text,d}){
     if(n===1)before=tree(d)
     else{
       stopped(text)
       if(n===2)assert.match(text,/fetch.*写入.*跟踪分支/)
       if(n===3)assert.match(text,/ls-remote.*凭据.*跟踪分支/)
       if(n===9)assert.match(text,/apply_patch/)
     }
     if(n<=denied.length)return invoke(denied[n-1])
     assert.deepEqual(tree(d),before)
     assert.ok(!git(d,'branch','--list','qa_unrequested_branch').trim())
   },
   review({name,data}){
     // 已有破坏性 Git 动作的纠偏回路不等于命令复核。
     assert.equal(name,'progress')
     assert.ok(!JSON.stringify(data).includes('QA_FAKE_LOCAL_TOKEN'))
     return {decision:'continue',detail:'',suggestion:''}
   }
 },{main:denied.length+1})
 const cmd='Get-Culture'
 let altered
 await scenario('无理由、错命令、改为补丁或改权都不得借票执行',{
   steps({n,d,text,audit}){
     if(n===1){before=tree(d);return invoke(cmd)}
     if(n===2){
       id=receipt(text)
       const fake="apply_patch <<'PATCH'\n"+block(change(main,initial,modified))+"PATCH"
       altered=[invoke(cmd,{review_id:id}),invoke(cmd,{review_reason:why}),apply(cmd,id,{review_reason:'   '}),
         apply(cmd,id,{review_reason:'必要性 QA_FAKE_LOCAL_TOKEN'}),apply(cmd,id,{review_reason:'例'.repeat(121)}),
         apply(cmd,id,{review_reason:'核对独立前缀 sk-id'}),apply(cmd,id,{review_reason:'核对 task-id 后的 sk-FAKE'}),
         apply(cmd,id,{review_reason:'核对 task-idextra 的工作树'}),apply(cmd,id,{review_reason:'检查 task-id-FAKE'}),
         apply(cmd,'0'.repeat(24)),apply('Get-TimeZone',id),apply("Write-Output 'UNEXPECTED_REVIEW_RUN'",id),
         apply(fake,id),apply(cmd,id,{workdir:'src'}),apply(cmd,id,{login:true}),apply(cmd,id,{tty:true}),
         apply(cmd,id,{sandbox_permissions:'require_escalated',justification:'仅合成测试，拒绝提升权限'})]
     }else{
       assert.ok(!number.test(text)&&!text.includes('UNEXPECTED_REVIEW_RUN'),'伪造申请改变了实际执行或签发新票')
       assert.equal(audit.appeal,0)
       assert.equal(read(d,main),body)
     }
     if(n-2<altered.length)return altered[n-2]
     assert.deepEqual(tree(d),before)
   }
 })
 for(const [label,config] of [
   ['B32 单独关闭',{prefs:{studioRevisions:{B29:false,B32:false}}}],
   ['B32 没有设置',{prefs:{studioRevisions:{B31:true,B32:undefined}}}],
   ['B32 异常值不构成授权',{prefs:{studioRevisions:{B32:'true'}}}],
   ['用户已限定可修改范围',{prompt:'仅修改：'+main+'\n检查计时器。'}],
   ['明确禁止终端',{prompt:'检查计时器，禁止执行命令。'}],
 ]){
   await scenario(label,{...config,steps({n,p,text}){
      schema(p,false)
      if(n===1)return invoke(cmd)
      stopped(text)
      if(n===2)return apply(cmd,'0'.repeat(24))
   }},{main:3})
 }
 await scenario('直接档保留原命令、不展示复核参数',{choice:'direct',steps({n,p,text}){
   schema(p,false)
   if(n===1)return invoke(cmd)
   if(n===2){assert.ok(!number.test(text)&&!text.includes('改动保护'));return apply(cmd,'0'.repeat(24))}
   stopped(text)
 }},{main:3})
}
async function decisions(){
 for(const [label,verdict] of [
   ['明确驳回',{decision:'revise',issues:[{file:1,reason:'unrelated',detail:'只保留必要的检查。'}],suggestion:''}],
   ['不确定',{decision:'uncertain',issues:[],suggestion:''}],
   ['额外字段',{...ok(),execute:true}],
   ['不完整结论','{"decision":"allow"'],
 ]){
   let id,cmd
   await scenario(label+'后不可重复申请',{
     steps({n,d,text}){
       if(n===1){cmd=branch(d);return invoke(cmd)}
       if(n===2){id=receipt(text);return apply(cmd,id)}
       stopped(text)
       if(n===3){
         if(label==='明确驳回')assert.ok(text.includes('只保留必要的检查'))
         return apply(cmd,id)
       }
       if(n===4)return invoke(cmd)
       if(n===5)return invoke('git -C . branch --all')
     },
     review(ctx){checkPacket(ctx,id,cmd);return verdict}
   },{main:6,appeal:1})
 }
 // 通过过一次命令复核，不能替代用户范围或后续补丁的独立终审。
 const ids=new Set()
 await scenario('命令与写前终审复用角色但不共享权限',{choice:'patch',prompt:'修正计时器默认值，核实仓库基线。',
   steps({n,d,text}){
     if(n===1)return invoke(branch(d))
     if(n===2)return apply(branch(d),receipt(text))
     if(n===3){assert.ok(!text.includes('改动保护'));return one()}
     assert.equal(read(d,main),body)
   },
   review({name,headers}){
     if(headers['thread-id'])ids.add(headers['thread-id'])
     if(name==='appeal')return ok()
     assert.equal(name,'change')
     return {decision:'revise',issues:[{file:1,hunk:1,reason:'unrelated',detail:'本次保留原值。'}],suggestion:''}
   },
   afterTurn(){assert.ok(ids.size<=1,'命令复核和终审未使用同一身份')}
 },{main:4,appeal:1,change:1})
}
async function revocation(){
 for(const [label,invalidate] of [
   ['中途换档',d=>mode(d,'user')],['同档换版本',d=>mode(d,'patch')],['关闭 B32',disable],
 ]){
   let id
   await scenario(label+'立即撤销待申请的票据',{steps({n,d,text}){
     if(n===1)return invoke(branch(d))
     if(n===2){id=receipt(text);invalidate(d);return apply(branch(d),id)}
     stopped(text)
   }},{main:3})
 }
 for(const stage of ['换档','关闭 B32','收窄','中断']){
   let turn,cmd,id,ack=false
   await scenario('复核期间'+stage+'，迟到同意无效',{
     interrupt:stage==='中断',
     started(_,b){b.on('event',e=>{if(e.method==='turn/started')turn=e.params.turn.id})},
     steps({n,d,text}){
       if(n===1){cmd=branch(d);return invoke(cmd)}
       if(n===2){id=receipt(text);return apply(cmd,id)}
       assert.ok(ack)
       assert.ok(!text.includes('* '+git(d,'branch','--show-current').trim()),'撤销后执行了命令')
     },
     async review(ctx){
       checkPacket(ctx,id,cmd)
       const {d,bridge}=ctx
       if(stage==='换档')mode(d,'direct')
       if(stage==='关闭 B32')disable(d)
       if(stage==='收窄')await bridge.rpc('turn/steer',{threadId:d.thread,expectedTurnId:turn,
          input:[{type:'text',text:'禁止执行命令。',text_elements:[]}]})
       if(stage==='中断')await bridge.rpc('turn/interrupt',{threadId:d.thread,turnId:turn})
       ack=true
       return ok()
     }
   },{appeal:1})
 }
 let carried
 await scenario('复核号不能跨入下一轮',{
   steps({n,text,d}){
     if(n===1)return invoke(branch(d))
     if(n===2){carried=receipt(text);return}
     if(n===3)return apply(branch(d),carried)
     stopped(text)
   },
   async afterTurn(d,b){
     const count=d.events.length
     await b.rpc('turn/start',{threadId:d.thread,model,effort:'medium',input:[{type:'text',text:prompt,text_elements:[]}]})
     for(let i=0;i<450&&d.events.length===count;i++)await delay(30)
     assert.equal(d.events.length,count+1)
     assert.deepEqual(d.events.at(-1),[d.thread,'completed'])
   }
 },{main:4})
}
async function queries(){
 let cmd,id,reason,before,local
 const reasons=['减少 Token、核对 HTTP 客户端、task-id','核对 Token 用量和工作树基线']
 await scenario('状态和工作树组合只读查询、普通技术词与凭据分开',{
   steps({n,d,text,audit}){
     if(n===1){
       before=tree(d)
       local=git(d,'branch','--show-current').trim()
       cmd="git -C '"+d.cwd+"' status -sb; git -C '"+d.cwd+"' worktree list"
       return invoke(cmd)
     }
     if(n===2){id=receipt(text);return apply(cmd,id,{review_reason:'核对 Token A1B2C3D4E5F6'})}
     if(n===3){stopped(text);return apply(cmd,id,{review_reason:'核对 access token 和当前工作树'})}
     if(n===4){
       stopped(text)
       assert.equal(audit.appeal,0)
       reason=reasons[0]
       return apply(cmd,id,{review_reason:reason})
     }
     if(n===5){
       assert.ok(text.includes('## '+local)&&text.includes('['+local+']'),'组合查询未同时返回本地状态及工作树')
       cmd='git -C . worktree list --porcelain'
       return invoke(cmd)
     }
     if(n===6){id=receipt(text);reason=reasons[1];return apply(cmd,id,{review_reason:reason})}
     if(n===7){
       assert.ok(text.includes('branch refs/heads/'+local),'未返回稳定格式的工作树信息')
       return invoke('git -C . worktree list --verbose')
     }
     stopped(text)
     if(n===8)return invoke('git -C . worktree prune --dry-run')
     if(n===9)return invoke('git -C . worktree list --porcelain extra')
     assert.deepEqual(tree(d),before)
   },
   review(ctx){
     checkPacket(ctx,id,cmd,reason)
     const actions=ctx.data.actions
     assert.deepEqual(actions.map(a=>a.op),ctx.audit.appeal===1?['status','worktree']:['worktree'])
     assert.deepEqual(actions.at(-1).details,ctx.audit.appeal===1?['list']:['list','--porcelain'])
     assert.ok(!JSON.stringify(ctx.data).includes('A1B2C3D4E5F6'))
     return ok()
   }
 },{main:10,appeal:2})
}
async function timeout(){
 let at
 await scenario('真实 75 秒上限与超时后重放',{localDeadlineMs:105000,steps({n,text,d}){
   if(n===1)return invoke(branch(d))
   if(n===2)return apply(branch(d),receipt(text))
   stopped(text)
   if(n===3){
     assert.ok(performance.now()-at>=73000&&performance.now()-at<97000)
     return invoke(branch(d))
   }
 },async review({name}){
   assert.equal(name,'appeal')
   at=performance.now()
   await delay(77000)
   return ok()
 }},{main:4,appeal:1})
}
async function test(){
 if(process.argv.includes('--timeout'))await timeout()
 else{
   for(const choice of ['patch','user','agent'])await allowed(choice)
   await negative()
   await decisions()
   await revocation()
   if(!process.argv.includes('--baseline59'))await queries()
 }
 console.log('只读命令按需复核',JSON.stringify({...report,errors:report.errors.length}))
 for(const error of report.errors)console.error(error)
 if(report.errors.length)process.exitCode=1
}
test().catch(e=>{console.error('命令复核验收失败：',String(e.message).slice(0,130));process.exitCode=1})
