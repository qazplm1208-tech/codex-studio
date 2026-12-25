'use strict'
// 使用原有 MCP 生命周期。平时只检查内存压力，达到条件才启动短命的本机助手。
const path=require('node:path'),fs=require('node:fs'),os=require('node:os'),cp=require('node:child_process')
const minute=60000,quiet=5*minute,cooldown=45*minute
function canRun(s){return s.reduceIdleMemory===true&&s.usageStats===true}
function pressure(){return os.freemem()<Math.min(os.totalmem()/8,3*1024**3)}
function silent(ctx,now){
 try{
  const root=path.join(ctx.store,'live-compact'),dir=path.join(root,'usage-v1')
  for(const name of [root,dir]){
    const st=fs.lstatSync(name)
    if(!st.isDirectory()||st.isSymbolicLink())return false
  }
  const files=fs.readdirSync(dir).filter(n=>/^usage-\d{4}-\d\d-\d\d-[a-f0-9]{32}\.jsonl$/.test(n))
  return !!files.length&&files.every(f=>{
    const s=fs.lstatSync(path.join(dir,f))
    return s.isFile()&&!s.isSymbolicLink()&&now-s.mtimeMs>=quiet
  })
 }catch{return false}
}
function execute(ctx,apply){
 return new Promise(resolve=>{
    const file=path.join(ctx.root,'desktop/resources/app/StudioMemory.exe')
    try{
      const st=fs.lstatSync(file)
      if(!st.isFile()||st.isSymbolicLink()||!canRun(require('./settings.cjs').settings(ctx.root).values))return resolve(null)
      const env={}
      for(const k of ['SystemRoot','WINDIR','USERPROFILE','LOCALAPPDATA','APPDATA','PROGRAMFILES','TEMP','TMP']){
        if(process.env[k])env[k]=process.env[k]
      }
      env.PATH=path.join(env.SystemRoot,'System32')
      cp.execFile(file,[apply?'--trim':'--observe'],{cwd:ctx.root,env,windowsHide:true,timeout:12000,maxBuffer:2048},(err,stdout)=>{
        if(err)return resolve(null)
        try{resolve(JSON.parse(stdout))}catch{resolve(null)}
      })
    }catch{resolve(null)}
 })
}
function plan(prior,now,ok){
 const t=Number.isSafeInteger(prior?.at)&&prior.at<=now?prior.at:0
 if(!ok)return null
 if(t&&now-t<(prior.state==='hidden'?quiet:prior.state==='trimmed'?cooldown:10*minute))return null
 return {apply:!!t&&prior.state==='hidden'&&now-t<=quiet+2*minute}
}
function sanitize(v,at){
 const z=n=>Number.isSafeInteger(n)&&n>=0&&n<2**44?n:0
 const state=['hidden','trimmed','visible','busy','small','skip'].includes(v?.state)?v.state:'skip'
 return {state,at,trimmed:Math.min(2,z(v?.trimmed)),before:z(v?.before),after:z(v?.after)}
}
function manager(ctx,claim,save,env={}){
 let previouslyHidden=false,running=false
 return async(s,now=Date.now())=>{
   if(running)return
   const ok=canRun(s)&&(env.pressure||pressure)()&&(env.silent||silent)(ctx,now)
   if(!ok){previouslyHidden=false;return}
   running=true
   try{
     const slot=claim(now)
     if(!slot)return
     const result=await (env.execute||execute)(ctx,slot.apply&&previouslyHidden)
     const safe=sanitize(result,now)
     previouslyHidden=safe.state==='hidden'
     save(slot,safe)
   }catch{previouslyHidden=false}
   finally{running=false}
 }
}
module.exports={manager,plan,sanitize,pressure,silent,canRun}
