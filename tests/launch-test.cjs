'use strict'
const assert=require('node:assert/strict'),path=require('node:path')
const root=process.env.LC_RUN_ROOT||path.resolve(__dirname,'..')
const flow=require(path.join(root,'desktop/resources/app/launch-flow.cjs'))
const wait=n=>new Promise(ok=>setTimeout(ok,n))
function gate(){let open;const task=new Promise(ok=>{open=ok});return {open,task}}
async function check(){
 const local=gate(),wire=gate(),retry=gate()
 let started=false,remoteSettled=false,status
 const ready=flow.startup(local.task,async hooks=>{
   status=hooks
   await wire.task
   assert.equal(hooks.alreadyStarted(),true)
   hooks.background(retry.task)
   return false
 },false,0).then(v=>{started=true;return v})
 await wait(12);assert.equal(started,false)
 local.open()
 const result=await Promise.race([ready,wait(650)])
 assert.ok(result?.late&&!result.install&&status.alreadyStarted())
 result.complete.then(()=>{remoteSettled=true})
 wire.open();await wait(12);assert.equal(remoteSettled,false)
 retry.open();await result.complete
 assert.equal(remoteSettled,true)
 const known=gate()
 let early=false
 const found=flow.startup(Promise.resolve(true),()=>known.task,true,0).then(x=>{early=true;return x})
 await wait(12);assert.equal(early,false)
 known.open(true);assert.equal((await found).install,true)
 const answer=gate()
 let first=false
 const ask=flow.startup(wait(6),async options=>{options.beforePrompt();await answer.task;return true},false,0).then(x=>{first=true;return x})
 await wait(24);assert.equal(first,false)
 answer.open();assert.equal((await ask).install,true)
 const fail=await flow.startup(Promise.resolve(),async()=>{throw Error('模拟断网')})
 assert.equal(fail.install,false);await fail.complete
 await assert.rejects(flow.startup(Promise.reject(Error('本机文件校验失败')),async()=>false),/本机文件/)
 console.log('启动时序通过：慢网不阻挡窗口、保留后台重试、已发现的更新等用户选择、本机校验失败仍阻止启动。')
}
check().catch(e=>{console.error('启动验收失败',e.message.slice(0,136));process.exitCode=1})
