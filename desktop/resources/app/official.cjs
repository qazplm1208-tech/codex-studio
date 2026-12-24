'use strict'
const fs=require('node:fs'),path=require('node:path')
const {environment}=require('./bridge.cjs')
const {Compact}=require('./compact/controller.cjs')

// 只选择窗口。保留原始引擎和自制窗口两个明确的回退入口。
function mode(args){
 if(args.includes('--custom'))return null
 if(args.includes('--skydive'))return 'skydive'
 if(args.includes('--stock'))return 'stock'
 return 'official'
}

function requestedThread(args){
 const arg=args.find(v=>typeof v==='string'&&v.startsWith('--studio-thread='))
 const id=arg?.slice('--studio-thread='.length)
 return id&&/^[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12}$/i.test(id)?id:null
}
async function prepare(root,store,home,which,thread=null){
 if(!['official','dot','skydive','stock'].includes(which))throw Error('未知的原版窗口')
 const native=path.join(root,'app')
 const stock=which==='stock'
 // 为带精简指令的窗口保留独立的 Electron 配置，避免已有的 Dot 进程接管新启动。
 const data=path.join(store,stock?'official-ui':'studio-official-ui')
 fs.mkdirSync(data,{recursive:true})
 let compact=null
 try{
   let cli=path.join(native,'resources/codex.exe'),archive=null
   if(!stock){
     compact=new Compact(root,store,()=>{})
     const target=await compact.adapter('official')
     if(!target)throw Error('原版界面专用服务未通过校验。请检查程序文件，或使用原始引擎入口。')
     cli=target.exe
     archive=target.home
   }
   const env=environment(cli,home)
   delete env.CODEX_STUDIO_DESKTOP
   if(!stock)env.CODEX_STUDIO_DESKTOP='1'
   delete env.CODEX_STUDIO_LIVE_COMPACT
   delete env.CODEX_STUDIO_LC_HOME
   if(archive){
     env.CODEX_STUDIO_LIVE_COMPACT='1'
     env.CODEX_STUDIO_LC_HOME=archive
   }
   env.CODEX_ELECTRON_USER_DATA_PATH=data
   const args=['--user-data-dir='+data]
   if(which==='official'&&thread&&requestedThread(['--studio-thread='+thread])===thread)args.push('--single-argument','codex://threads/'+thread)
   if(which==='skydive')args.push('--open-skydive')
   if(which==='dot')args.push('--single-argument','codex://dots')
   return {exe:path.join(native,'ChatGPT.exe'),env,args,compact,cwd:native}
 }catch(error){
   compact?.close()
   throw error
 }
}
module.exports={mode,prepare,requestedThread}
