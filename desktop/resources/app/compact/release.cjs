'use strict'
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto'),zlib=require('node:zlib'),cp=require('node:child_process')
const {allowed,Planner}=require('./engine.cjs')
const pub=require('./npm-public.json'),baseDir=path.join(__dirname,'upstream')
const base=JSON.parse(fs.readFileSync(path.join(baseDir,'package.json'),'utf8')).version
const product='dsh-live-compact',max=4*1024*1024
const versionOK=v=>typeof v==='string'&&/^1\.(?:0|[1-9]\d{0,4})\.(?:0|[1-9]\d{0,4})$/.test(v)
function newer(v,old){if(!versionOK(v)||!versionOK(old))throw Error('只接受兼容的 1.x 稳定版');const a=v.split('.').map(Number),b=old.split('.').map(Number);return a[1]>b[1]||(a[1]===b[1]&&a[2]>b[2])}
function verify(meta){
 if(meta?.name!==product||!versionOK(meta.version))throw Error('上游包名称或版本不符合要求')
 const d=meta.dist,s=d?.signatures?.find(x=>x.keyid===pub.keyid)
 if(d?.tarball!=='https://registry.npmjs.org/'+product+'/-/'+product+'-'+meta.version+'.tgz'||!/^sha512-[\w+/]{86}==$/.test(d.integrity)||!s)throw Error('缺少有效的官方发行签名')
 const key=crypto.createPublicKey({key:Buffer.from(pub.key,'base64'),type:'spki',format:'der'})
 if(!crypto.verify('sha256',Buffer.from(product+'@'+meta.version+':'+d.integrity),key,Buffer.from(s.sig,'base64')))throw Error('npm 签名不匹配，已保留旧版本')
 return true
}
// 不运行上游的安装脚本。仅读取许可文件及白名单内的纯算法模块。
function filesFrom(meta,archive){
 verify(meta)
 if(archive.length>max||'sha512-'+crypto.createHash('sha512').update(archive).digest('base64')!==meta.dist.integrity)throw Error('更新包校验失败')
 const tar=zlib.gunzipSync(archive,{maxOutputLength:12*1024*1024}),found=new Map()
 let pos=0
 while(pos+512<=tar.length){
    const head=tar.subarray(pos,pos+512)
    if(head.every(x=>x===0))break
    const name=head.toString('utf8',0,100).split('\0')[0]
    const size=Number.parseInt(head.toString('ascii',124,136).split('\0')[0].trim(),8)
    if(!Number.isSafeInteger(size)||size<0||pos+512+size>tar.length)throw Error('更新包文件边界不正确')
    if(![0,48,53].includes(head[156])||name.includes('..')||name.includes('\\')||!name.startsWith('package/'))throw Error('不支持的更新包成员')
    const file=name.slice(8)
    if(allowed.includes(file)){
       if(found.has(file)||!size||size>1048576||head[156]===53)throw Error('上游模块尺寸异常')
       found.set(file,tar.subarray(pos+512,pos+512+size))
    }
    pos+=512+Math.ceil(size/512)*512
 }
 if(allowed.some(k=>!found.has(k)))throw Error('发行版缺少必要的接口或许可文件')
 const info=JSON.parse(found.get('package.json').toString('utf8'))
 const repo=String(info.repository?.url||info.repository).replace(/^git\+/,'').replace(/\.git$/,'').toLowerCase()
 if(repo!=='https://github.com/tranquillitatis-lab/dsh-live-compact'||info.name!==product||info.version!==meta.version||info.license!=='MIT')throw Error('包来源、许可证或版本发生变化，保留已知版本')
 return found
}
function read(home){
 try{
   const obj=JSON.parse(fs.readFileSync(path.join(home,'updates.json'),'utf8'))
   if(!versionOK(obj.active))throw Error()
   return obj
 }catch{return {active:base,previous:null,checked:0,status:'使用随附策略'}}
}
function write(home,obj){
 const to=path.join(home,'updates.json'),tmp=to+'.'+crypto.randomUUID()
 fs.writeFileSync(tmp,JSON.stringify(obj,null,2),{flag:'wx'})
 fs.renameSync(tmp,to)
}
const selected=new Map()
function stamp(dir){
 return [...allowed,'registry.json','release.tgz'].map(n=>{
   const f=fs.lstatSync(path.join(dir,n))
   if(!f.isFile()||f.isSymbolicLink())throw Error('更新成员不是普通文件')
   return f.size+'-'+f.mtimeMs+'-'+f.ctimeMs
 }).join('/')
}
function locate(home,v){
 if(v===base)return {dir:baseDir,version:base}
 if(!versionOK(v)||!newer(v,base))throw Error('无效的本地策略版本')
 const dir=path.join(home,'versions',v)
 const meta=JSON.parse(fs.readFileSync(path.join(dir,'registry.json'),'utf8'))
 if(meta.version!==v)throw Error('版本记录不一致')
 const archive=path.join(dir,'release.tgz')
 if(fs.statSync(archive).size>max)throw Error('归档尺寸异常')
 const files=filesFrom(meta,fs.readFileSync(archive))
 for(const [key,value]of files){
   const f=path.join(dir,key)
   if(fs.lstatSync(f).isSymbolicLink()||!fs.readFileSync(f).equals(value))throw Error('策略完整性检查失败')
 }
 return {dir,version:v,verified:files,stamp:stamp(dir)}
}
function current(home){
 const state=read(home)
 if(state.active===base){selected.delete(home);return locate(home,base)}
 const hit=selected.get(home)
 if(hit?.version===state.active&&hit.checked===state.checked){try{if(stamp(hit.dir)===hit.stamp)return hit}catch{}}
 try{const picked=locate(home,state.active);picked.checked=state.checked;selected.set(home,picked);return picked}
 catch{
   selected.delete(home)
   let fallback
   try{fallback=locate(home,state.previous)}catch{fallback=locate(home,base)}
   try{write(home,{...state,active:fallback.version,previous:null,hold:state.active,failed:true,status:'文件校验失败，已回退到 '+fallback.version})}catch{}
   return fallback
 }
}
async function smoke(dir){
 const planner=await Planner.open(dir)
 try{
   const text='本地兼容性测试。已完成的工具返回，数据片段 ABC 123。\n'.repeat(720)
   const query={model:'gpt-6.3-astra',group:2,window:240000,total:75000,round:6,archiveReads:0,stepKey:'smoke',rows:Array.from({length:6},(_,i)=>({seq:i,key:'g'+i,group:i===5?2:1,round:i+1,name:'shell',text,failed:false,read:false,tokens:13000,newInput:i===5}))}
   for(const [localCut,ingressOffload,stageFold]of [[true,true,true],[false,true,true],[true,false,false]]){
     const x=planner.decide({...query,options:{localCut,ingressOffload,stageFold,midTurn:true}})
     if(x.keep!==3||x.cutFloor!==20000||x.fold!==stageFold||!Array.isArray(x.chosen)||x.chosen.some(y=>y.kind==='cut'&&Number(y.key.slice(1))>2)||
         x.chosen.some(y=>y.kind==='ingress')!==ingressOffload||x.chosen.some(y=>y.kind==='cut')!==localCut)throw Error('新策略未通过三种模式与最近三轮保护测试')
   }
 }finally{planner.close()}
}
function unpack(home,meta,archive){
 const files=filesFrom(meta,archive)
 const parent=path.join(home,'versions')
 fs.mkdirSync(parent,{recursive:true})
 if(fs.lstatSync(parent).isSymbolicLink())throw Error('更新目录不能使用链接')
 const dir=path.join(parent,meta.version)
 if(fs.existsSync(dir)){
    const existing=fs.lstatSync(dir)
    if(!existing.isDirectory()||existing.isSymbolicLink())throw Error('发现非普通策略目录')
    try{locate(home,meta.version);return dir}catch{
      const invalid=path.join(parent,'.invalid-'+crypto.randomUUID())
      fs.renameSync(dir,invalid)
    }
 }
 if(!fs.existsSync(dir)){
   const stage=path.join(parent,'.stage-'+crypto.randomUUID())
   fs.mkdirSync(stage)
   for(const [file,value] of files)fs.writeFileSync(path.join(stage,file),value,{flag:'wx'})
   fs.writeFileSync(path.join(stage,'registry.json'),JSON.stringify(meta))
   fs.writeFileSync(path.join(stage,'release.tgz'),archive)
   fs.renameSync(stage,dir)
 }
 return dir
}
async function apply(home,mode,metadata=latest,download=getPackage){
 const prev=read(home)
 if(mode==='auto'&&Date.now()-prev.checked<12*3600000)return prev
 const now=Date.now()
 try{
    if(mode==='rollback'){
       if(!prev.previous)throw Error('没有可回退版本')
       const old=locate(home,prev.previous)
       await smoke(old.dir)
       const next={...prev,active:old.version,previous:prev.active,hold:prev.active,checked:now,status:'已回退，自动更新将跳过刚撤回的版本'}
       write(home,next);return next
    }
    const meta=await metadata()
    verify(meta)
    const update={...prev,failed:false,checked:now,latest:meta.version}
    if(!newer(meta.version,prev.active)){
       const available=locate(home,prev.active)
       await smoke(available.dir)
       update.status='已是最新稳定版，兼容性检查通过'
    }else if(mode==='auto'&&meta.version===prev.hold)update.status='已跳过撤回的版本'
    else{
       const archive=await download(meta,home)
       const folder=unpack(home,meta,archive)
       locate(home,meta.version)
       await smoke(folder)
       update.previous=prev.active;update.active=meta.version;update.hold=null;update.status='策略验证通过，下次模型请求生效'
    }
    write(home,update);return update
 }catch(e){
    const err={...prev,checked:now,status:'更新未应用，继续使用本地版本。'+(/^[\u4e00-\u9fff]/.test(e.message)?e.message.slice(0,95):'请检查网络和发行包兼容性。'),failed:true}
    write(home,err);return err
 }
}
function latest(){
 const ps=path.join(process.env.SystemRoot,'System32/WindowsPowerShell/v1.0/powershell.exe')
 const env={...process.env,PSModulePath:[path.join(path.dirname(ps),'Modules'),path.join(process.env.ProgramFiles,'WindowsPowerShell/Modules')].join(';')}
 const code="$ErrorActionPreference='Stop';[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); [Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12; $m=Invoke-RestMethod -Uri 'https://registry.npmjs.org/dsh-live-compact/latest' -TimeoutSec 16 -MaximumRedirection 0; $m | Select-Object name,version,dist | ConvertTo-Json -Depth 8 -Compress"
 const r=cp.spawnSync(ps,['-NoProfile','-NonInteractive','-Command',code],{env,timeout:22000,maxBuffer:65536,windowsHide:true,encoding:'utf8'})
 if(r.status!==0)throw Error('暂时无法连接 npm 官方注册表。')
 const m=JSON.parse(r.stdout.replace(/^\uFEFF/,''))
 verify(m)
 return {name:m.name,version:m.version,dist:{integrity:m.dist.integrity,tarball:m.dist.tarball,signatures:m.dist.signatures}}
}
function getPackage(meta,home){
 verify(meta)
 // 两项均为可选的本机绝对路径。未配置时继续使用内置策略。
 const python=process.env.STUDIO_PYTHON||path.join(process.env.SystemDrive||'C:','/Python313/python.exe')
 const dl=process.env.STUDIO_DOWNLOADER||path.join(process.env.USERPROFILE,'.phuket-switch','direct-download','direct_download.py')
 if(![python,dl].every(p=>path.isAbsolute(p)&&fs.statSync(p,{throwIfNoEntry:false})?.isFile()))throw Error('Phuket Switch 下载器不可用，已保留当前策略。')
 const dir=path.join(home,'downloads'),file=product+'-'+meta.version+'.tgz'
 fs.mkdirSync(dir,{recursive:true})
 const get=probe=>{
   const a=['-u',dl,'--physical-nic','-c','16','--retries','5','-d',dir,...(probe?['--info']:['-o',file]),'--json',meta.dist.tarball]
   const r=cp.spawnSync(python,a,{timeout:125000,encoding:'utf8',windowsHide:true,maxBuffer:65536})
   if(r.status!==0)throw Error('物理网卡下载失败，保留当前策略。')
   const item=JSON.parse(r.stdout)
   if(!item.ok||(item.totalSize||0)>max)throw Error('下载未通过大小及结果检查。')
   return item
 }
 get(true)
 const to=path.join(dir,file)
 if(!fs.existsSync(to)){
   const r=get(false)
   if(path.resolve(r.path).toLowerCase()!==to.toLowerCase())throw Error('返回的下载文件位置有误。')
 }
 if(fs.lstatSync(to).isSymbolicLink()||fs.statSync(to).size>max)throw Error('下载文件无效。')
 return fs.readFileSync(to)
}
module.exports={base,baseDir,verify,filesFrom,read,current,locate,smoke,apply,unpack,write,latest,getPackage,newer}
if(require.main===module){
 const home=process.env.CODEX_STUDIO_LC_HOME
 if(!home||!path.isAbsolute(home))process.exit(2)
 apply(home,process.argv[2]||'manual').then(r=>process.stdout.write(JSON.stringify(r))).catch(()=>process.exit(3))
}
