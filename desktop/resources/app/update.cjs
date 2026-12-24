'use strict'
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto'),cp=require('node:child_process')
const {workerData,parentPort}=require('node:worker_threads')
const pin=require('./pin.json')
const ps=path.join(process.env.SystemRoot,'System32/WindowsPowerShell/v1.0/powershell.exe')
const psEnv={...process.env,PSModulePath:[path.join(path.dirname(ps),'Modules'),path.join(process.env.ProgramFiles,'WindowsPowerShell/Modules')].join(';')}
const base=path.resolve(__dirname,'../../..')
const join=path.join
function sha(file){
 const h=crypto.createHash('sha256'),buf=Buffer.allocUnsafe(2*1024*1024),f=fs.openSync(file,'r')
 try{let n;while((n=fs.readSync(f,buf))>0)h.update(buf.subarray(0,n));return h.digest('hex')}finally{fs.closeSync(f)}
}
function check(f,want){
 if(!fs.existsSync(f)||fs.lstatSync(f).isSymbolicLink()||sha(f)!==want)throw Error('固定文件验证失败，已阻止启动或更新。请检查 '+path.basename(f))
}
function verifyEngine(root){
 const dir=join(root,'engine')
 for(const [name,digest] of Object.entries(pin.files))check(join(dir,name),digest)
 const v=cp.execFileSync(join(dir,'bin/codex.exe'),['--version'],{cwd:dir,encoding:'utf8',windowsHide:true,timeout:12000}).trim()
 if(v!=='codex-cli '+pin.version)throw Error('版本校验失败，已阻止切换引擎')
 return v
}
function verifyApp(dir){
 for(const file of ['ChatGPT.exe','resources/app.asar','resources/webview.asar','resources/skydive/Skydive.exe','resources/owl-app.ini'])
   if(!fs.statSync(join(dir,file),{throwIfNoEntry:false})?.size)throw Error('界面组件不完整，缺少 '+file)
 for(const [name,o] of Object.entries(pin.pins))check(join(dir,'resources',name),o.sha)
 return true
}
function shell(command){
 return cp.execFileSync(ps,['-NoProfile','-NonInteractive','-Command',"$ErrorActionPreference='Stop';[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false);"+command],{env:psEnv,windowsHide:true,timeout:25000,encoding:'utf8',stdio:['ignore','pipe','ignore']}).trim()
}
// 安装和界面更新调用同一套官方原包校验逻辑。自动启动只读取已经就绪的包，不等待大文件下载。
function helperFile(root,helpers){
 const exe=join(helpers||join(root,'desktop/resources/app'),'OfficialDesktop.exe')
 const st=fs.lstatSync(exe)
 if(!st.isFile()||st.isSymbolicLink())throw Error('官方原包助手无效')
 return exe
}
function prefetch(root=base){
 try{
  const job=cp.spawn(helperFile(root),['prefetch'],{cwd:root,detached:true,stdio:'ignore',windowsHide:true})
  job.on('error',()=>{})
  job.unref()
 }catch{}
}
function officialSource(root,mode,version,helpers){
 const action=mode==='auto'?'ready':mode==='install'?'install':'manual'
 const exe=helperFile(root,helpers)
 const dir=join(root,'.studio-source-'+crypto.randomBytes(8).toString('hex'))
 fs.mkdirSync(dir)
 try{
   const result=cp.spawnSync(exe,[action,dir,version||'-'],{cwd:root,windowsHide:true,timeout:action==='ready'?310000:2100000,
     encoding:'utf8',maxBuffer:65536,stdio:['ignore','pipe','pipe']})
   let body
   try{body=JSON.parse((result.stdout||'').replace(/^\uFEFF/,''))}catch{}
   if(result.status!==0||!body?.ok)throw Error(body?.error||'无法校验 OpenAI 官方原包。')
   if(!body.changed){
     if(action==='install')throw Error('没有可用的已验证官方原包。')
     return {dir,version,status:body.status}
   }
   const item=body.package
   if(item?.source!=='official-msix-x64'||!/^[a-f0-9]{64}$/.test(item.sha256)||!/^\d+\.\d+\.\d+\.\d+$/.test(item.version))
     throw Error('官方原包校验记录无效。')
   return {dir,version:item.version,source:item.source,sha256:item.sha256}
 }catch(error){clearStage(root,dir);throw error}
}
function newer(a,b){
 const a1=a.split('.').map(Number),b1=b.split('.').map(Number)
 if(a1.length!==4||b1.length!==4||[...a1,...b1].some(x=>!Number.isInteger(x)))throw Error('版本号格式无效')
 for(let i=0;i<4;i++)if(a1[i]!==b1[i])return a1[i]>b1[i]
 return false
}
function meta(dir){return JSON.parse(fs.readFileSync(join(dir,'studio-version.json'),'utf8'))}
function save(file,data){const tmp=file+'.new';fs.writeFileSync(tmp,JSON.stringify(data,null,2));fs.renameSync(tmp,file)}
function isRunning(dir){
 const roots=shell("Get-Process -Name ChatGPT,Skydive,codex -ErrorAction SilentlyContinue | ForEach-Object { $_.Path };exit 0")
 return roots.split(/\r?\n/).some(p=>p.toLowerCase().startsWith(dir.toLowerCase()+path.sep))
}
// 只允许更新桌面产品文件。冻结独立引擎、插件、技能、rg、Chromium、语音和自制客户端。
const gui=['ChatGPT.exe','Codex.exe','owl-shell-runtime.json','resources/app.asar','resources/webview.asar',
 'resources/app.asar.unpacked','resources/native','resources/skydive','resources/owl-app.ini','resources/owl-electron-app.json',
 'resources/chatgpt-app-dark.ico','resources/chatgpt-app-light.ico','resources/chatgpt-tray-dark.ico','resources/chatgpt-tray-light.ico',
 'resources/icon-chatgpt.ico','resources/codex-classic.wav','resources/codex-notification.wav','resources/artifact-template-picker',
 'resources/accessibility','resources/cua_node','resources/masque-proxy-origins.txt']
function guiPath(p){return gui.some(g=>p===g||p.startsWith(g+'/'))}
function copyFiles(src,dst,filter,relative=''){
 const root=join(src,relative)
 if(fs.lstatSync(root).isSymbolicLink())throw Error('发现链接，拒绝跨目录更新')
 for(const ent of fs.readdirSync(root,{withFileTypes:true})){
   const rel=relative?relative+'/'+ent.name:ent.name
   if(rel==='studio-version.json')continue
   if(ent.isSymbolicLink())throw Error('更新源含有链接，未替换原文件')
   if(ent.isDirectory()){
     if(relative===''&&rel!=='resources'&&filter===guiPath)continue
     if(relative==='resources'&&filter===guiPath&&!guiPath(rel))continue
     copyFiles(src,dst,filter,rel)
   }else if(ent.isFile()&&filter(rel)){
     const f=join(src,rel),d=join(dst,rel)
     fs.mkdirSync(path.dirname(d),{recursive:true})
     fs.copyFileSync(f,d,fs.constants.COPYFILE_EXCL)
     if(sha(f)!==sha(d))throw Error('复制文件校验失败 '+path.basename(d))
   }
 }
}
// 只清理启动器在当前安装目录自行创建的暂存目录，不跟随链接。
function clearStage(root,dir){
 if(path.dirname(path.resolve(dir))!==path.resolve(root)||!/^\.studio-(source|stage|retired)-[a-f0-9]{16}$/.test(path.basename(dir)))throw Error('暂存路径不正确')
 if(!fs.existsSync(dir))return
 if(fs.lstatSync(dir).isSymbolicLink())throw Error('暂存路径不能是链接')
 fs.rmSync(dir,{recursive:true,force:false,maxRetries:2})
}
function swap(root,next){
 const app=join(root,'app'),prev=join(root,'previous'),retired=join(root,'.studio-retired-'+crypto.randomBytes(8).toString('hex'))
 const undo=next===prev
 if(fs.existsSync(prev)&&!undo)fs.renameSync(prev,retired)
 const temp=undo?retired:prev
 try{
   fs.renameSync(app,temp)
   try{
     fs.renameSync(next,app)
     if(undo)fs.renameSync(temp,prev)
   }catch(e){
     if(fs.existsSync(app))fs.renameSync(app,next)
     fs.renameSync(temp,app)
     throw e
   }
 }catch(e){
   if(!undo&&fs.existsSync(retired)&&!fs.existsSync(prev))fs.renameSync(retired,prev)
   throw Error('官方界面文件正被占用，关闭副本的原生窗口后重试')
 }
 if(!undo&&fs.existsSync(retired))try{clearStage(root,retired)}catch{}
}
function info(root){
 const app=join(root,'app'),prev=join(root,'previous')
 return {version:meta(app).version,previous:fs.existsSync(join(prev,'studio-version.json'))?meta(prev).version:null,engine:pin.version}
}
function update(root,mode,source,running=isRunning,probe){
 const app=join(root,'app'),prev=join(root,'previous'),block=join(root,'update-hold.json')
 if(!fs.existsSync(app)&&fs.existsSync(prev)){verifyApp(prev);fs.renameSync(prev,app)}
 const current=info(root)
 if(mode==='verify'){verifyEngine(root);verifyApp(app);return {...current,status:'已校验引擎和界面副本'}}
 if(mode==='rollback'){
   if(!current.previous)throw Error('还没有可回退的界面版本')
   if(running(app))throw Error('请先关闭副本的原生界面和 Skydive')
   verifyApp(prev)
   save(block,{version:current.version,at:Date.now(),reason:'已手动回退，暂停刚才的界面版本'})
   swap(root,prev)
   return {...info(root),status:'已切换到上一次保留的界面，已暂停自动安装刚回退的版本'}
 }
 if(!['auto','manual'].includes(mode))throw Error('未知的界面更新操作')
 // 遇到回退或不兼容版本时，连候选目录的解压也跳过。更高版本仍可正常进入验证。
 let floor=current.version
 if(mode==='auto'&&!source&&fs.existsSync(block)){
   const held=JSON.parse(fs.readFileSync(block,'utf8')).version
   if(newer(held,floor))floor=held
 }
 const pkg=source?source():officialSource(root,mode,floor)
 if(!source&&!pkg.source){
   pkg.version=current.version
   if(floor!==current.version)pkg.status='已暂停不兼容或已回退的界面；可手动重新检查。'
 }
 try{return adopt(root,mode,pkg,running,probe,current,app,block)}
 finally{if(!source)clearStage(root,pkg.dir)}
}
function adopt(root,mode,pkg,running,probe,current,app,block){
 if(!newer(pkg.version,current.version))return {...current,status:pkg.status||'已与 OpenAI 官方直链版本同步。'}
 if(mode==='auto'&&fs.existsSync(block)&&JSON.parse(fs.readFileSync(block,'utf8')).version===pkg.version)return {...current,status:'该版本已暂停，可手动重试'}
 if(running(app))return {...current,status:'检测到新界面，副本的原生窗口关闭后下次启动时更新'}
 verifyEngine(root)
 const stage=join(root,'.studio-stage-'+crypto.randomBytes(8).toString('hex'))
 fs.mkdirSync(stage)
 try{
   copyFiles(app,stage,p=>!guiPath(p))
   copyFiles(pkg.dir,stage,guiPath)
   try{verifyApp(stage)}
   catch(e){
     save(block,{version:pkg.version,at:Date.now(),reason:'候选界面组件不完整或与固定引擎不匹配'})
     throw e
   }
   save(join(stage,'studio-version.json'),{version:pkg.version,source:pkg.source,sha256:pkg.sha256,at:new Date().toISOString()})
   if(probe&&!probe(stage)){
     save(block,{version:pkg.version,at:Date.now(),reason:'候选界面未能连接固定引擎'})
     throw Error('新版界面未能连接固定引擎，已保留现有版本')
   }
   if(running(app))throw Error('原生窗口已打开，暂不替换')
   swap(root,stage)
   try{if(fs.existsSync(block)&&!fs.lstatSync(block).isSymbolicLink())fs.unlinkSync(block)}catch{}
   return {...info(root),status:'已同步官方界面，固定引擎未更改'}
 }finally{if(fs.existsSync(stage))clearStage(root,stage)}
}
if(parentPort&&workerData?.studioUpdate){
 process.noAsar=true
 try{
   const probe=dir=> {
     try{
       const result=cp.spawnSync(ps,['-NoProfile','-NonInteractive','-Command',fs.readFileSync(join(__dirname,'probe.ps1'),'utf8')],{env:{...psEnv,STUDIO_CANDIDATE:dir},windowsHide:true,timeout:58000,encoding:'utf8'})
       return result.status===0&&result.stdout.includes('STUDIO_OK')
     }catch{return false}
   }
   const result=workerData.mode==='engine'?verifyEngine(base):update(base,workerData.mode,undefined,isRunning,probe)
   parentPort.postMessage({ok:true,result})
 }catch(e){parentPort.postMessage({ok:false,error:e.code?'校验或更新失败（'+e.code+'），请检查文件占用和磁盘空间':e.message})}
}
module.exports={verifyEngine,verifyApp,update,info,newer,guiPath,officialSource,prefetch,clearStage}
