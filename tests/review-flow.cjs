'use strict'
// 串起项目简报、计划、命令复核、范围和写前终审。在真实引擎上检查只读性、工具声明和用量归属。
const {assert,variant,via,run,main,initial,modified,body,one,read,tree,ok,exec,proposal,input,fs,path}=require('./thread-review-kit.cjs')
const {git,fixed}=require('./edit-guard-kit.cjs')
const shared={project:'桌面计时器',background:'复用已有工作区的初始化逻辑',constraints:'保持报表接口不变',necessity:'默认值来自计时器模块，需核对当前工作分支'}
const detail='核对本地分支是否为约定的维护基线'
const prompt='继续调整计时器的初值。先核对本地基线，保持其他功能不变。'
const note=()=>input({name:'studio_review_context',args:shared})
const plan=()=>input({name:'update_plan',args:{plan:[{step:'修改计时器默认值',status:'in_progress'}]}})
const query='git -C . branch -a'
const by=component=>Object.fromEntries(['change','progress','appeal','scope','asks'].map(k=>[k,component[k]]))
const declarations=p=>JSON.stringify([p.tools||[],p.input.filter(v=>v.role==='developer'||v.type==='additional_tools')])
async function test({ws,access}){
 const src=access==='workspace-write'?{sandbox:'workspace-write',approvalPolicy:'on-request',approvalsReviewer:'user'}:fixed
 const extra=variant==='custom'&&access==='workspace-write'?['-c','features.prefer_mxc=true']:[]
 let token,baseline,ref,branch,tail=0,globalKey,continuations=0
 const stages=[],ids=new Set(),sizes=[]
 const {d,audit}=await run({usage:true,ws,choice:'agent',prompt,threadSettings:src,extra,
   prefs:{studioRevisions:{B31:true,B32:true}},
   started(t,b,d){baseline=tree(d);branch=git(d,'branch','--show-current').trim();assert.ok(branch);assert.equal(t.sandbox.type,access==='workspace-write'?'workspaceWrite':'dangerFullAccess')},
   steps({n,p,d,audit,text,seq}){
    if(ws){
     assert.equal(p.type,'response.create')
     if(!tail){globalKey=p.prompt_cache_key;assert.ok(globalKey)}
     if(p.prompt_cache_key)assert.equal(p.prompt_cache_key,globalKey)
     if(p.previous_response_id){assert.equal(p.previous_response_id,'local_reader_'+tail);continuations++}
     tail=seq
    }
    if(n<9)assert.deepEqual(tree(d),baseline,'审查前已经有写入')
    const schema=declarations(p)
    if(n===1){
      assert.ok(schema.includes('studio_review_context'));assert.ok(!schema.includes('review_reason'))
      return input({name:'studio_read',args:{paths:[main]}})
    }
    if(n===2){assert.ok(text.includes(initial));return note()}
    if(n===3){
      assert.equal(audit.progress+audit.change+audit.scope+audit.appeal,0,'同步简报不应单独调用审查模型')
      const at=text.indexOf('{"project":');assert.ok(at>=0)
      ref=JSON.parse(text.slice(at).trim()).project
      assert.deepEqual(ref.main,shared);assert.ok(ref.read_modules.includes(main))
      return plan()
    }
    if(n===4){assert.equal(audit.progress,1);return input(exec(query))}
    if(n===5){
      assert.equal(audit.appeal,0,'主代理申请前不应自行复核')
      token=/review_id=([0-9a-f]{24})\b/.exec(text)?.[1]
      assert.ok(token,'第一次只应返回复核号')
      assert.ok(schema.includes('review_reason')&&schema.includes('review_id'),'缺少必要时的复核参数说明')
      return input(exec(query,{review_id:token,review_reason:detail}))
    }
    if(n===6){
      assert.equal(audit.appeal,1)
      assert.ok(text.includes(branch)&&!text.includes('改动保护'),'复核通过后没有按原流程执行本机查询')
      if(ws)assert.ok(schema.includes('exec_command')&&!schema.includes('review_reason'),'复核后应撤掉临时参数')
      return proposal([[main,'update']])
    }
    if(n===7){assert.equal(audit.scope,1);return input(exec(query,{review_id:token,review_reason:detail}))}
    if(n===8){assert.equal(audit.appeal,1);assert.ok(text.includes('改动保护'),'重复票据仍可执行');return one()}
    assert.equal(n,9)
    assert.equal(read(d,main),body.replace(initial,modified))
    assert.ok(!text.includes('改动保护'))
   },
   review({name,data,d,headers,p}){
    assert.ok(headers['thread-id']);ids.add(headers['thread-id'])
    assert.equal(ids.size,1,'同轮切换了审查角色')
    assert.deepEqual(data.tasks,[prompt]);assert.deepEqual(data.project,ref)
    const packet=JSON.stringify(data)
    for(const bad of [token,query,d.thread,d.cwd,branch&&'*** Begin Patch'])if(bad)assert.ok(!packet.includes(bad))
    assert.ok(!p.tools?.length&&!p.previous_response_id)
    assert.deepEqual(tree(d),baseline)
    stages.push(name);sizes.push(Buffer.byteLength(packet))
    if(name==='progress')return {decision:'continue',detail:'',suggestion:''}
    if(name==='appeal'){
      assert.equal(data.reason,detail)
      assert.deepEqual(data.actions.map(x=>x.op),['branch'])
      assert.equal(data.actions[0].target,'.')
      return ok()
    }
    if(name==='scope'){assert.equal(data.files[0].path,main);return ok()}
    assert.equal(name,'change')
    assert.ok(data.changes.length===1&&data.changes[0].path===main&&data.changes[0].diff.includes(initial))
    assert.ok(data.scope.some(e=>e.path===main))
    return ok()
   }
 })
 assert.deepEqual(stages,['progress','appeal','scope','change'])
 assert.deepEqual(by(audit),{change:1,progress:1,appeal:1,scope:1,asks:0})
 if(ws){assert.equal(d.ws.connections,1);assert.equal(continuations,audit.main-1)}
 const dir=path.join(d.ctl.home,'usage-v1')
 const rows=fs.readdirSync(dir).filter(x=>x.endsWith('.jsonl')).map(x=>fs.readFileSync(path.join(dir,x),'utf8')).join('\n')
 for(const privateWord of Object.values(shared).concat([detail,token,query]))assert.ok(!rows.includes(privateWord),'用量记录包含不需要的信息')
 console.log('审查链路交叉验收',JSON.stringify({variant,via,ws,access,stages,identities:ids.size,continuations,connections:d.ws?.connections||0,bytes:sizes,briefBytes:Buffer.byteLength(JSON.stringify(ref)),counts:audit}))
}
;(async()=>{
 await test({ws:true,access:'danger-full-access'})
 if(process.argv.includes('--workspace'))await test({ws:false,access:'workspace-write'})
})().catch(e=>{console.error('联合审查管线未通过',e.message.split('\n')[0].slice(0,117),e.stack.split('\n').filter(s=>s.includes('review-flow.cjs')).map(x=>x.split(':').slice(-2).join(':')).join(' '));process.exitCode=1})
