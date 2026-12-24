'use strict'
// 只有用户在原版应用中发起操作后才运行。窗口继续工作，不会为安装或回退强行关闭进程。
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto'),cp=require('node:child_process')
const release=require('../studio-release.cjs')
const known=new Set(['check','download','rollback'])
const active=new Set(['starting','checking','downloading','waiting'])
const valid=id=>typeof id==='string'&&/^[a-f0-9]{32}$/.test(id)
const tag=ctx=>crypto.createHash('sha256').update(path.resolve(ctx.root).toLowerCase()).digest('hex').slice(0,16)
const file=ctx=>path.join(ctx.store,'studio-action-'+tag(ctx)+'.json')
const ticket=ctx=>path.join(ctx.root,'.studio-rollback-wait')
function read(p){
 try{
   const s=fs.lstatSync(p)
   if(!s.isFile()||s.isSymbolicLink()||s.size>4096)return ''
   return fs.readFileSync(p,'utf8')
 }catch{return ''}
}
function state(ctx){
 try{
   const value=JSON.parse(read(file(ctx)))
   return valid(value.id)&&known.has(value.kind)&&Number.isFinite(value.until)?value:null
 }catch{return null}
}
function put(ctx,data){
 const temp=file(ctx)+'.'+crypto.randomUUID()
 try{
   fs.writeFileSync(temp,JSON.stringify(data),{flag:'wx'})
   fs.renameSync(temp,file(ctx))
 }finally{if(fs.existsSync(temp))fs.unlinkSync(temp)}
}
function current(ctx){
 const j=state(ctx)
 if(!j||j.build!==ctx.version||j.until<Date.now())return null
 if(j.kind==='rollback'&&j.phase==='waiting'&&read(ticket(ctx))!==j.id)return null
 return {id:j.id,phase:j.phase,kind:j.kind,bytes:j.bytes||0,total:j.total||0,
  busy:active.has(j.phase),until:j.until,version:j.version||null}
}
function run(program,args,root){
 const env={...process.env}
 for(const key of Object.keys(env))if(/^(ELECTRON_|NODE_|CODEX_STUDIO_|OPENAI_|GH_TOKEN|GITHUB_TOKEN)/i.test(key))delete env[key]
 return new Promise((ok,bad)=>{
   const child=cp.spawn(program,args,{cwd:root,env,detached:true,windowsHide:true,stdio:'ignore'})
   child.once('spawn',()=>{child.unref();ok()})
   child.once('error',()=>bad(Error('无法启动本机维护任务。')))
 })
}
async function start(ctx,kind,version){
 if(!known.has(kind))throw Error('未知维护操作。')
 fs.mkdirSync(ctx.store,{recursive:true})
 const st=fs.lstatSync(ctx.store)
 if(!st.isDirectory()||st.isSymbolicLink())throw Error('本机状态目录不可用。')
 const lock=file(ctx)+'.lock'
 const prev=fs.lstatSync(lock,{throwIfNoEntry:false})
 if(prev?.isFile()&&!prev.isSymbolicLink()&&Date.now()-prev.mtimeMs>120000)fs.unlinkSync(lock)
 try{fs.writeFileSync(lock,'1',{flag:'wx'})}
 catch{throw Error('另一个窗口正在操作，请稍后重试。')}
 try{
   if(current(ctx)?.busy)throw Error('已有一项操作在进行，请先完成或取消。')
   const data={id:crypto.randomBytes(16).toString('hex'),kind,build:ctx.version,version,
     phase:kind==='rollback'?'waiting':'starting',until:Date.now()+60000*(kind==='rollback'?15:kind==='check'?2:25)}
   const rollback=kind==='rollback'
   const exe=path.join(ctx.root,rollback?'desktop/resources/app/StudioRollback.exe':'desktop/Codex Studio.exe')
   const entry=fs.lstatSync(exe,{throwIfNoEntry:false})
   if(!entry?.isFile()||entry.isSymbolicLink())throw Error('当前安装缺少对应的维护组件。')
   if(rollback){
      const old=state(ctx),prior=read(ticket(ctx))
      if(old&&old.kind==='rollback'&&prior===old.id&&old.until<Date.now())fs.unlinkSync(ticket(ctx))
      fs.writeFileSync(ticket(ctx),data.id,{flag:'wx'})
   }
   try{
     put(ctx,data)
     await (ctx.run||run)(exe,[rollback?'--after-exit':'--studio-maintenance',data.id],ctx.root)
   }catch{
     if(rollback&&read(ticket(ctx))===data.id)fs.unlinkSync(ticket(ctx))
     put(ctx,{...data,phase:'failed'})
     throw Error('未能启动维护操作，现有版本没有变化。')
   }
   return current(ctx)
 }finally{fs.unlinkSync(lock)}
}
function cancel(ctx,id){
 const j=state(ctx)
 if(!j||!valid(id)||j.id!==id||!current(ctx)?.busy)throw Error('操作已结束，请刷新状态。')
 if(j.kind==='rollback'){
   if(read(ticket(ctx))!==id)throw Error('正在核验上一版，请查看系统确认窗口。')
   fs.unlinkSync(ticket(ctx))
 }
 put(ctx,{...j,phase:'cancelled'})
 return {cancelled:true}
}
// 使用应用现有的匿名网络会话和系统代理。只查询固定仓库、下载同版本并再次验证。
async function worker(ctx,id,fetcher){
 const job=state(ctx)
 if(!job||!valid(id)||job.id!==id||job.build!==ctx.version||job.phase!=='starting'||
    !['check','download'].includes(job.kind)||job.until<=Date.now())return
 const ctl=new AbortController()
 const alive=()=>{
   const s=current(ctx)
   return s?.id===id&&s.busy
 }
 const update=(phase,bytes,total)=>{
   if(!alive())return false
   Object.assign(job,{phase,bytes,total})
   put(ctx,job)
   return true
 }
 const timer=setInterval(()=>{if(!alive())ctl.abort()},450)
 try{
   if(!update('checking'))return
   const opts={root:ctx.root,store:ctx.store,fetcher,manual:true,timeout:11000}
   let found=await release.refresh(opts)
   if(!found.ok&&found.retry&&alive())found=await release.refresh(opts,2)
   if(!found.ok){update('failed');return}
   if(job.kind==='check'){update('complete');return}
   const info=found.info
   if(!info||info.version!==job.version){update('changed');return}
   if(!update('downloading',0,info.size))return
   const path=await release.download(info,ctx.store,fetcher,ctl.signal,(n,total)=>update('downloading',n,total))
   if(!alive())return
   if(!await release.verified(path,info))throw Error('安装器内容不一致。')
   if(!update('launching',info.size,info.size))return
   try{
     await (ctx.launch||release.launch)(path,ctx.root)
     if(state(ctx)?.id===id)put(ctx,{...job,phase:'wizard'})
   }catch{if(state(ctx)?.id===id)put(ctx,{...job,phase:'failed'})}
 }catch{update('failed')}
 finally{clearInterval(timer)}
}
module.exports={start,cancel,current,worker}
