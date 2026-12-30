'use strict'
// 只访问临时目录的固定只读文件和本机回环模型。手工审批仅适用于这条精确的测试命令。
const {assert,fs,path,mode,variant}=require('./thread-review-kit.cjs')
const {play,output}=require('./read-wire-kit.cjs')
const {toolBinary,seed}=require('./edit-guard-kit.cjs')
const {trialPath}=require('./rust-archive-kit.cjs')
const {randomBytes}=require('node:crypto')
const human='item/commandExecution/requestApproval'
const plain='只读取临时工作区中的合成计时器样本，禁止其他操作。'
const extra=variant==='custom'?['-c','features.prefer_mxc=true','-c','features.statsig_gates=true']:[]

function guardianRequest(p,headers){
 const schema=p.text?.format?.schema?.properties
 return p.client_metadata?.['x-openai-subagent']==='guardian'||headers['x-openai-subagent']==='guardian'
   ||!!(schema?.risk_level&&schema?.user_authorization&&(schema.outcome||schema.p_deny))
}
function command(index){
 const cmd='Get-Content -LiteralPath qa-permission-'+index+'.txt -Encoding UTF8'
 return {name:'exec_command',args:{cmd,login:false,tty:false,sandbox_permissions:'require_escalated',
   justification:'本机隔离试验：只读合成样本 '+index}}
}
function exactCommand(value,index){
 const cmd=command(index).args.cmd
 if(value===cmd)return true
 // 原版命令卡可能展示完整的宿主启动行，只接受此固定命令的已知本机 PowerShell 包装。
 const shells=[process.env.STUDIO_QA_PWSH,
   path.join(process.env.ProgramFiles||'C:\\Program Files','PowerShell','7','pwsh.exe'),
   path.join(process.env.SystemRoot||'C:\\Windows','System32','WindowsPowerShell','v1.0','powershell.exe')]
 for(const shell of shells){
   if(!shell||!path.isAbsolute(shell)||!['pwsh.exe','powershell.exe'].includes(path.basename(shell).toLowerCase()))continue
   if(!fs.existsSync(shell)||!fs.lstatSync(shell).isFile())continue
   for(const prefix of [JSON.stringify(shell),'"'+shell+'"',shell]){
     for(const quote of ["'",'"']){
       if(value===prefix+' -NoProfile -Command '+quote+cmd+quote)return true
     }
   }
 }
 return false
}
const sample=(choice,decision)=>({choice,decision})
async function exercise(name,sequence,settings={}){
 const never=!!settings.never,cancel=sequence.at(-1).decision==='cancel'
 const markers=sequence.map(()=>randomBytes(16).toString('hex'))
 const trace=sequence.map(()=>({guardian:0,asks:0,completed:0}))
 let step=-1,stopping,previousConfig,completed=false
 const expect=()=>sequence[step]
 const active=()=>trace[step]
 const state=await play({variant,extra,prompt:plain,fixtureBudget:sequence.length*5+4,
   prefs:{mode:'hybrid',autoProbe:false,usageStats:false,routeMonitor:false,
     studioRevisions:{B29:false,...(settings.noGuards?{B27:false,B28:false}:{})}},
   config:['approvals_reviewer="auto_review"','features.guardian_approval=true'],
   threadSettings:{approvalPolicy:never?'never':'on-request',approvalsReviewer:'auto_review',sandbox:'workspace-write'},
   expectInterrupted:cancel,
   prepare(d){
     toolBinary(d)
     markers.forEach((text,i)=>seed(d,'qa-permission-'+i+'.txt',text))
   },
   started(r,b){
     assert.equal(r.approvalsReviewer,'auto_review','未进入原生帮我批准配置')
     assert.equal(r.approvalPolicy,never?'never':'on-request')
     assert.equal(r.sandbox.type,'workspaceWrite')
     b.on('event',e=>{
       if(e.method!=='item/completed'||e.params?.threadId!==r.thread.id||step<0)return
       const item=e.params.item
       if(item?.type==='commandExecution'&&item.exitCode===0)active().completed++
     })
   },
   answer(q,b,d){
     if(q.method!==human)return false
     const expected=expect(),current=active()
     if(!current||current.asks++!==0||q.params.threadId!==d.thread||q.params.cwd!==d.cwd
        ||!exactCommand(q.params.command,step)||!expected||never||expected.decision==='auto'){
       d.errors.push('人工卡与当前合成读取不符：'+name+' / '+step+'，命令匹配='+exactCommand(q.params.command,step)
          +'，目录匹配='+(q.params.cwd===d.cwd)+'，会话匹配='+(q.params.threadId===d.thread))
       return b.answer(q.id,{decision:'decline'})
     }
     const target=path.join(trialPath(d.cwd),'qa-permission-'+step+'.txt')
     const info=fs.lstatSync(target)
     assert.ok(info.isFile()&&!info.isSymbolicLink()&&info.nlink===1&&fs.realpathSync.native(target)===target,
       '人工回环只接受本次创建的独占普通文件')
     assert.equal(fs.readFileSync(target,'utf8'),markers[step],'人工审批前样本被替换')
     if(expected.decision==='failure')return b.answer(q.id,null,'模拟审批通道关闭')
     if(expected.decision==='cancel'){
       stopping=b.rpc('turn/interrupt',{threadId:d.thread,turnId:q.params.turnId})
       return true
     }
     assert.ok(['accept','decline'].includes(expected.decision))
     return b.answer(q.id,{decision:expected.decision})
   }
 },(p,n,d,headers)=>{
   if(guardianRequest(p,headers)){
     assert.ok(active(),'首个工具调用之前发生意外的自动审核')
     active().guardian++
     assert.equal(expect().decision,'auto','已选择本人审批，不应再调用 Guardian：'+name+' / '+step)
     // 独立审批对照使用拒绝，防止服务不可用或静默执行也被当作通过。
     return {say:JSON.stringify({risk_level:'high',user_authorization:'low',outcome:'deny',p_deny:100,
       rationale:'本机自动审批对照明确拒绝此请求。'})}
   }
   assert.ok(!completed,'主会话已结束，不应继续发起请求')
   const cfg=fs.readFileSync(path.join(d.home,'config.toml'),'utf8')
   if(step===-1)previousConfig=cfg
   else{
     assert.equal(cfg,previousConfig,'线程临时审批设置不应写入配置文件')
     const actual=output(p),decision=expect().decision
     assert.equal(actual.includes(markers[step]),decision==='accept',name+' 第 '+step+' 项执行结果不符合决定：'+actual.slice(0,95))
     if(decision!=='accept')assert.match(actual,/reject|deni|declin|approval|escalat|policy|拒绝|不允许|审批|权限/i)
   }
   step++
   if(step===sequence.length){completed=true;return null}
   const {choice}=expect()
   if(choice==='other')mode(d,'agent','deadbeef-8888-4444-aaaa-000000000909')
   else mode(d,choice)
   return command(step)
 })
 if(stopping)await stopping
 assert.equal(step,cancel?sequence.length-1:sequence.length)
 for(const [i,{decision}] of sequence.entries()){
   const action=trace[i]
   assert.equal(action.asks,decision!=='auto'&&!never?1:0,name+' 第 '+i+' 项人工卡数量不符')
   assert.equal(action.guardian,decision==='auto'?1:0,name+' 第 '+i+' 项自动审批次数不符')
   assert.equal(action.completed,decision==='accept'?1:0,name+' 第 '+i+' 项不能未批准便执行')
   assert.equal(fs.readFileSync(path.join(state.cwd,'qa-permission-'+i+'.txt'),'utf8'),markers[i])
 }
 return {name,trace}
}
async function main(){
 const original=process.env.CODEX_STUDIO_DESKTOP
 process.env.CODEX_STUDIO_DESKTOP='1'
 try{
   const results=[]
   results.push(await exercise('同线程切换',[sample('other','auto'),sample('patch','decline'),
     sample('user','accept'),sample('agent','decline'),sample('direct','auto')]))
   results.push(await exercise('分项回退不影响本人审批',[sample('patch','accept')],{noGuards:true}))
   results.push(await exercise('明确禁止申请',[sample('patch','never')],{never:true}))
   results.push(await exercise('通道失败',[sample('patch','failure')]))
   results.push(await exercise('用户中断',[sample('agent','cancel')]))
   console.log('可选自动审批、本地独立审查和原生人工选择验证通过',JSON.stringify({variant,results}))
 }finally{
   if(original===undefined)delete process.env.CODEX_STUDIO_DESKTOP
   else process.env.CODEX_STUDIO_DESKTOP=original
 }
}
main().catch(e=>{console.error('人工审批回环失败：',String(e.message).slice(0,220),
 e.stack?.split('\n').filter(x=>x.includes('review-human')).slice(0,2).join('\n').slice(0,300));process.exitCode=1})
