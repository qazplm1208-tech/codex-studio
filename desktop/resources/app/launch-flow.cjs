'use strict'
// 本地候选校验始终需要完成；GitHub 的版本查询不再串行挡住首个窗口。
// 若已知存在新版，或确认对话框已经打开，仍等待用户作出选择，避免边启动边替换程序。
async function startup(sync,check,known=false,grace=200){
 let waiting=false,showing=false,background,finished=false,install=false
 const t0=performance.now()
 const options={
   background:task=>{background=Promise.resolve(task).catch(()=>{})},
   beforePrompt:()=>{showing=true},
   alreadyStarted:()=>waiting
 }
 const operation=Promise.resolve().then(()=>check(options))
   .then(value=>{install=value===true}).catch(()=>{}).finally(()=>{finished=true})
 await sync
 if(!known&&!showing&&!finished){
   const remaining=Math.max(0,grace-(performance.now()-t0))
   let timer
   if(remaining>0){
     try{await Promise.race([operation,new Promise(resolve=>{timer=setTimeout(resolve,remaining)})])}
     finally{clearTimeout(timer)}
   }
 }
 if(known||showing)await operation
 waiting=!finished
 const complete=operation.then(()=>background).catch(()=>{})
 return {install,complete,late:waiting}
}
function knownUpdate(store){
 const r=require('./studio-release.cjs')
 const last=r.lastStatus(store)
 return !!(last?.latest&&r.components(last.latest)&&r.newer(last.latest))
}
module.exports={startup,knownUpdate}
