'use strict'
const {dialog,BrowserWindow,shell}=require('electron')
const path=require('node:path')
const release=require('./studio-release.cjs')
const fetcher=require('./release-net.cjs').transport(require('electron'))

async function progress(info){
 const cancel=new AbortController()
 let completed=false
 const box=new BrowserWindow({width:440,height:200,useContentSize:true,show:false,resizable:false,
  autoHideMenuBar:true,minimizable:true,maximizable:false,title:'Codex Studio 更新',
  webPreferences:{preload:path.join(__dirname,'release-preload.cjs'),nodeIntegration:false,contextIsolation:true,sandbox:true,webSecurity:true}})
 box.setMenu(null)
 box.webContents.setWindowOpenHandler(()=>({action:'deny'}))
 box.webContents.on('will-navigate',e=>e.preventDefault())
 box.on('close',()=>{if(!completed)cancel.abort()})
 box.webContents.on('render-process-gone',()=>cancel.abort())
 try{await box.loadFile(path.join(__dirname,'release.html'))}
 catch(error){if(!box.isDestroyed())box.destroy();throw error}
 function update(bytes,total){
   if(!box.isDestroyed()&&!cancel.signal.aborted){
      box.setProgressBar(bytes/total)
      box.webContents.send('studio-release-progress',info.version,bytes,total)
   }
 }
 update(0,info.size);box.show()
 return {signal:cancel.signal,update,finish:()=>{
    completed=true
    if(!box.isDestroyed())box.destroy()
 }}
}
async function startup(root,store,options={}){
 return release.run({
   root,store,fetcher,manual:options.manual,background:options.background,
   onStatus:options.manual?async result=>{
     await dialog.showMessageBox({type:result.ok?'info':'warning',title:'检查 Studio 更新',
       message:result.ok?'当前已经是最新版本 '+release.CURRENT+'。':result.reason,buttons:['确定']})
   }:undefined,
   notifyLater:async info=>{
     const result=await dialog.showMessageBox({type:'info',title:'Codex Studio 更新',
        message:'后台重试发现新版 '+info.version,detail:'当前窗口已启动。退出应用后重新打开即可安装，也可以查看发布说明。',
        buttons:['稍后','查看发布说明'],defaultId:0,cancelId:0,noLink:true})
     if(result.response===1)await shell.openExternal(info.page)
   },
   ask:async info=>{
     options.beforePrompt?.()
     const already=options.alreadyStarted?.()
     const answer=await dialog.showMessageBox({type:'info',title:'Codex Studio 更新',
       message:'发现新版 Codex Studio '+info.version,
       detail:(already?'应用已启动，下载不会强行关闭当前窗口。安装前请从托盘退出原版窗口及 Skydive。\n\n':'')+'当前版本 '+release.CURRENT+'。安装包约 '+Math.ceil(info.size/1048576)+' MiB，来自 GitHub 的 qazplm1208-tech/codex-studio。\n\n确认后将下载并核对 SHA-256，再打开安装向导。请先保存任务并退出旧的 Studio 副本。官方界面将从 OpenAI 直链原包提取，无需预装 Codex。',
       buttons:['下载并安装','稍后','查看发布说明'],defaultId:1,cancelId:1,noLink:true})
     return ['install','later','page'][answer.response]||'later'
   },
   progress,openPage:page=>shell.openExternal(page),
   failed:async info=>(await dialog.showMessageBox({type:'warning',title:'未能完成更新',
     message:'无法下载、验证或启动 '+info.version+' 的安装程序。',
     detail:'未替换现有程序。可以继续使用当前版本，或前往 GitHub Release 查看安装说明。',
     buttons:['继续使用当前版本','查看发布页'],defaultId:0,cancelId:0,noLink:true})).response===1
 })
}
module.exports={startup}
