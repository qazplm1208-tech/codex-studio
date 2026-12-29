'use strict'
// 全新用户只需在会话里选模式。不假定上游默认已打开计划工具，也不能覆盖明确关闭。
const {assert,variant,via,run,input,mode,scan,read,body,main}=require('./thread-review-kit.cjs')
const plan=()=>input({name:'update_plan',args:{plan:[{step:'修改计时器起始值',status:'in_progress'}]}})
function tools(p){
 const extra=(p.input||[]).filter(r=>r.type==='additional_tools').map(r=>r.tools)
 return JSON.stringify([p.tools,extra])
}
function review({name,data}){
 assert.equal(name,'progress')
 assert.equal(data.trigger,'plan')
 return {decision:'continue',detail:'',suggestion:''}
}
async function verify(choice,setting){
 const active=choice!=='direct'
 const exposed=setting==='true'||(active&&setting==='none')
 const config=setting==='none'?[]:['[tools.update_plan]',...(setting==='empty'?[]:['enabled='+setting])]
 const {audit}=await run({choice,config,review,
   steps({n,p,d}){
     if(n===1){
       const names=tools(p)
       assert.equal(names.includes('update_plan'),exposed,'计划注册与会话开关不符')
       assert.equal(names.includes('studio_propose_scope'),['agent','user'].includes(choice),'范围工具与计划工具串档')
       return plan()
     }
     assert.equal(n,2)
     assert.equal(read(d,main),body)
   }
 })
 assert.equal(audit.progress,Number(active&&exposed))
 assert.equal(audit.scope+audit.asks+audit.change,0)
 return {choice,setting,exposed,reviews:audit.progress}
}
async function toggle(){
 const {audit}=await run({choice:'direct',review,
  steps({n,p,d,audit}){
    if(n===1){assert.ok(!tools(p).includes('update_plan'));mode(d,'patch');return scan()}
    if(n===2)return plan()
    if(n===3){assert.equal(audit.progress,1);mode(d,'direct');return scan()}
    if(n===4)return plan()
    assert.equal(n,5)
    assert.equal(read(d,main),body)
  }
 })
 assert.equal(audit.progress,1)
}
async function test(){
 const seen=[]
 for(const choice of ['direct','patch','agent','user']){
   for(const setting of ['none','false','empty','true']){
     try{seen.push(await verify(choice,setting))}
     catch(e){throw Error(choice+' / '+setting+'：'+e.message)}
   }
 }
 await toggle()
 console.log('计划注册和同轮切换',JSON.stringify({variant,via,seen,toggle:true}))
}
test().catch(e=>{console.error('计划核验失败：',e.message.slice(0,160));process.exitCode=1})
