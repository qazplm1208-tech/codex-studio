'use strict'
// 使用短生命周期工作线程做历史解压和统计。大报表不占住插件消息循环，也不让渲染器常驻整份历史。
const {isMainThread,Worker,parentPort,workerData}=require('node:worker_threads')
const path=require('node:path')
if(!isMainThread&&workerData?.studioReport===1){
 const {ctx,query}=workerData
 require('./operations.cjs').usage(ctx,query).then(data=>parentPort.postMessage({ok:true,data}),
   error=>parentPort.postMessage({ok:false,reason:/^[\u4e00-\u9fff]/.test(error.message)?error.message:'本机用量暂时无法读取。'}))
}
const active=new Map()
let queue=Promise.resolve()
function build(ctx,query){
 return new Promise((ok,bad)=>{
  const worker=new Worker(path.join(__dirname,'report-worker.cjs'),{workerData:{studioReport:1,ctx,query},
    env:{SystemRoot:process.env.SystemRoot||'',LOCALAPPDATA:ctx.local,USERPROFILE:process.env.USERPROFILE||'',
      CODEX_HOME:ctx.home,CODEX_SQLITE_HOME:ctx.sqlite,NODE_NO_WARNINGS:'1'}})
  let complete=false
  const timer=setTimeout(()=>{void worker.terminate();finish(false,'本机统计时间过长，请缩短日期范围。')},125000)
  function finish(success,data){
    if(complete)return
    complete=true;clearTimeout(timer)
    if(success)ok(data)
    else bad(Error(data))
  }
  worker.once('message',m=>finish(m.ok,m.ok?m.data:m.reason))
  worker.once('error',()=>finish(false,'统计线程启动失败，请检查本机安装。'))
  worker.once('exit',()=>finish(false,'统计线程在完成前退出。'))
 })
}
function usage(ctx,query){
 const config={store:ctx.store,local:ctx.local,root:ctx.root,home:ctx.home,sqlite:ctx.sqlite,version:ctx.version}
 const key=JSON.stringify([config,query])
 if(active.has(key))return active.get(key)
 if(active.size>=6)return Promise.reject(Error('有多个统计请求在处理，请稍后再试。'))
 const result=queue.then(()=>build(config,query)).finally(()=>{active.delete(key)})
 queue=result.catch(()=>{})
 active.set(key,result)
 return result
}
module.exports={usage}
