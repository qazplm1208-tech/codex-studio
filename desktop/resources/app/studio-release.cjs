'use strict'
// Studio 本身的更新只读取固定 GitHub 项目的正式 Release。
// 无论网络响应包含什么内容，都不能切换到其他仓库、重定向到任意域名或静默运行程序。
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto')
const {Readable,Transform}=require('node:stream')
const {pipeline}=require('node:stream/promises')
const {spawn}=require('node:child_process')
const CURRENT=require('./package.json').version
const REPO='qazplm1208-tech/codex-studio'
const HOME='https://github.com/'+REPO+'/releases'
const API='https://api.github.com/repos/'+REPO+'/releases/latest'
const LIMIT=1024*1024*1024
const MAX_META=512*1024
const sleepError=()=>new Error('已取消下载')
function components(version){
 const found=typeof version==='string'&&/^(\d{1,5})\.(\d{1,5})\.(\d{1,5})(?:-c([1-9]\d{0,5}))?$/.exec(version)
 if(!found||found[0]!==version||found.slice(1,4).some(x=>x!==String(Number(x))))return null
 return found.slice(1).map(n=>Number(n||0))
}
function newer(v,current=CURRENT){
 const a=components(v),b=components(current)
 if(!a||!b)return false
 for(let i=0;i<a.length;i++)if(a[i]!==b[i])return a[i]>b[i]
 return false
}
function candidate(release,current=CURRENT){
 if(!release||release.draft!==false||release.prerelease!==false||!Array.isArray(release.assets))return null
 const tag=release.tag_name
 if(typeof tag!=='string'||!tag.startsWith('v')||!newer(tag.slice(1),current))return null
 const version=tag.slice(1),name='Codex-Studio-Setup-'+version+'-x64.exe'
 const page=HOME+'/tag/'+tag,url=HOME+'/download/'+tag+'/'+name
 if(release.html_url!==page)return null
 const items=release.assets.filter(x=>x?.name===name)
 if(items.length!==1)return null
 const item=items[0]
 if(item.state!=='uploaded'||item.browser_download_url!==url||!Number.isSafeInteger(item.size)||item.size<=0||item.size>LIMIT)return null
 if(typeof item.digest!=='string'||!/^sha256:[0-9a-f]{64}$/i.test(item.digest)||item.digest.length!==71)return null
 return Object.freeze({version,name,page,url,size:item.size,sha:item.digest.substring(7).toLowerCase()})
}
function enabled(root){
 try{
  const file=path.join(root,'live-compact.json')
  const st=fs.lstatSync(file)
  if(!st.isFile()||st.isSymbolicLink()||st.size>32768)return false
  return JSON.parse(fs.readFileSync(file,'utf8').replace(/^\uFEFF/,'')).checkStudioUpdates!==false
 }catch{return false}
}
function flags(signal,headers={}){
 return {method:'GET',redirect:'manual',credentials:'omit',cache:'no-store',referrerPolicy:'no-referrer',signal,
   headers:{'User-Agent':'CodexStudio-Windows/'+CURRENT,...headers}}
}
async function lookup(fetcher,ms=4500){
 const timer=new AbortController()
 const job=setTimeout(()=>timer.abort(),ms)
 try{
   const res=await fetcher(API,flags(timer.signal,{Accept:'application/vnd.github+json','X-GitHub-Api-Version':'2022-11-28'}))
   if(res.status!==200||!res.body||Number(res.headers.get('content-length'))>MAX_META)return null
   const parts=[];let bytes=0
   for await(const chunk of Readable.fromWeb(res.body)){
     if((bytes+=chunk.length)>MAX_META)return null
     parts.push(chunk)
   }
   return candidate(JSON.parse(Buffer.concat(parts).toString('utf8')))
 }catch{return null}
 finally{clearTimeout(job);timer.abort()}
}
function trusted(url,start){
 const u=new URL(url)
 if(u.protocol!=='https:'||u.port||u.username||u.password||u.hash)return false
 return u.href===start||['release-assets.githubusercontent.com','objects.githubusercontent.com','github-releases.githubusercontent.com'].includes(u.hostname)
}
async function assetResponse(info,fetcher,signal){
 let url=info.url
 for(let n=0;n<=4;n++){
   if(!trusted(url,info.url))throw Error('下载地址未通过校验')
   const r=await fetcher(url,flags(signal,{Accept:'application/octet-stream'}))
   if([301,302,303,307,308].includes(r.status)){
     const location=r.headers.get('location')
     if(r.body)await r.body.cancel()
     if(!location)throw Error('下载地址无效')
     url=new URL(location,url).href
     continue
   }
   if(r.status!==200||!r.body||(r.url&&!trusted(r.url,info.url)))throw Error('GitHub 下载服务不可用')
   const length=r.headers.get('content-length')
   if(length!==null&&Number(length)!==info.size)throw Error('安装器大小与发布记录不同')
   return r
 }
 throw Error('下载跳转次数过多')
}
async function hashFile(file){
 const h=crypto.createHash('sha256')
 for await(const chunk of fs.createReadStream(file))h.update(chunk)
 return h.digest('hex')
}
async function verified(file,info){
 const st=fs.lstatSync(file,{throwIfNoEntry:false})
 return !!st&&st.isFile()&&!st.isSymbolicLink()&&st.size===info.size&&await hashFile(file)===info.sha
}
async function download(info,store,fetcher,signal,onProgress){
 if(!newer(info.version)||info.name!=='Codex-Studio-Setup-'+info.version+'-x64.exe'||
    info.url!==HOME+'/download/v'+info.version+'/'+info.name||
    !/^[a-f0-9]{64}$/.test(info.sha)||!Number.isSafeInteger(info.size)||info.size<=0||info.size>LIMIT)throw Error('发布信息无效')
 if(signal.aborted)throw sleepError()
 const directory=path.join(store,'studio-updates')
 fs.mkdirSync(directory,{recursive:true})
 for(const entry of [store,directory]){
   const stat=fs.lstatSync(entry)
   if(!stat.isDirectory()||stat.isSymbolicLink())throw Error('更新目录不允许使用链接')
 }
 const temp=fs.mkdtempSync(path.join(directory,'release-')),part=path.join(temp,'setup.part'),file=path.join(temp,info.name)
 // 每次都用新目录，只清理本次下载未完成的文件。
 let done=false
 const controller=new AbortController()
 const stop=()=>controller.abort()
 const control=setTimeout(stop,20*60*1000)
 signal.addEventListener('abort',stop,{once:true})
 try{
   const response=await assetResponse(info,fetcher,controller.signal)
   let count=0,stamp=0
   const check=new Transform({transform(chunk,_enc,cb){
     count+=chunk.length
     if(count>info.size)return cb(Error('文件超过预期大小'))
     if(Date.now()-stamp>180||count===info.size){stamp=Date.now();onProgress(count,info.size)}
     cb(null,chunk)
   }})
   await pipeline(Readable.fromWeb(response.body),check,fs.createWriteStream(part,{flags:'wx'}),{signal:controller.signal})
   if(signal.aborted)throw sleepError()
   if(count!==info.size||!await verified(part,info))throw Error('下载内容校验失败')
   if(signal.aborted)throw sleepError()
   fs.renameSync(part,file);done=true
   return file
 }finally{
   clearTimeout(control);signal.removeEventListener('abort',stop)
   controller.abort()
   if(!done){
     try{fs.unlinkSync(part)}catch{}
     try{fs.rmdirSync(temp)}catch{}
   }
 }
}
function portable(root){
 const f=path.join(root,'.codex-studio-install.json')
 if(!fs.existsSync(f))return false
 const st=fs.lstatSync(f)
 if(!st.isFile()||st.isSymbolicLink()||st.size>8*1024*1024)throw Error('本机安装记录无效')
 const rec=JSON.parse(fs.readFileSync(f,'utf8').replace(/^\uFEFF/,''))
 if(rec.product!=='CodexStudio.Windows.x64.01774'||typeof rec.root!=='string'||
   path.resolve(rec.root).toLowerCase()!==path.resolve(root).toLowerCase())throw Error('本机安装记录不一致')
 return rec.portable===true
}
function launch(file,root){
 const standalone=portable(root)
 const args=standalone?['/PORTABLE','/D='+path.resolve(root)]:[]
 const opts={detached:true,stdio:'ignore',cwd:path.dirname(file),shell:false}
 // NSIS 指定目录必须放在命令行末尾，包含空格时也不加引号。
 if(standalone){
   if(!/^[a-zA-Z]:\\/.test(root)||/["\r\n]/.test(root)||path.basename(root)!=='Codex Studio')throw Error('独立安装目录不正确')
   opts.windowsVerbatimArguments=true
   opts.argv0='"'+file+'"'
 }
 return new Promise((ok,bad)=>{
   const proc=spawn(file,args,opts)
   proc.once('error',()=>bad(Error('无法打开安装程序')))
   proc.once('spawn',()=>{proc.unref();ok()})
 })
}
async function run(opts){
 const {root,store,fetcher,ask,progress,openPage,failed,start=launch}=opts
 if(!enabled(root))return false
 const info=await lookup(fetcher,opts.timeout)
 if(!info)return false
 let ui
 try{
   const action=await ask(info)
   if(action==='page'){await openPage(info.page);return false}
   if(action!=='install')return false
   ui=await progress(info)
   const file=await download(info,store,fetcher,ui.signal,ui.update)
   if(ui.signal.aborted)return false
   if(!await verified(file,info))throw Error('安装前再次校验失败')
   if(ui.signal.aborted)return false
   ui.finish()
   await start(file,root)
   return true
 }catch{
   if(ui?.signal.aborted)return false
   ui?.finish()
   if(await failed(info))await openPage(info.page)
   return false
 }finally{ui?.finish()}
}
module.exports={CURRENT,API,HOME,components,newer,candidate,enabled,lookup,trusted,verified,download,portable,run}
