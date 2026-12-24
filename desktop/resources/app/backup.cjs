'use strict'
// 升级前增量快照：只读必要配置和持久数据库。对象按内容复用，密钥由 Windows 当前用户保护。
// 恢复只允许导出到全新的私有目录，绝不覆盖在线数据库或用户配置。
const fs=require('node:fs'),path=require('node:path'),os=require('node:os'),cp=require('node:child_process')
const {DatabaseSync,backup}=require('node:sqlite')
const crypto=require('node:crypto'),zlib=require('node:zlib')
const SIZE=1024*1024,VERSION=1
const fileRe=/^(?:home\/(?:config\.toml|AGENTS\.md|session_index\.jsonl|\.codex-global-state\.json)|sqlite\/(?:state|thread_history|turn_metadata|goals|queue|memories(?:_v2)?)_\d+\.sqlite|sqlite\/\.codex-global-state\.sqlite|home\/sqlite\/(?:codex|codex-dev)\.db|studio\/(?:live-compact\.json|archive\.key|history\.sqlite))$/
const idRe=/^[0-9]{13}-[a-f0-9]{12}$/
const need=(ok,text)=>{if(!ok)throw Error(text)}
function location(root,local=process.env.LOCALAPPDATA){
 const norm=s=>path.resolve(s).toLowerCase()
 if(norm(root)===norm(path.join(local,'Programs','Codex Studio')))return path.join(local,'CodexStudioBackups','managed-01774')
 return path.join(path.dirname(root),'.studio-user-backups')
}
function checkPath(file,kind){
 const s=fs.lstatSync(file,{throwIfNoEntry:false})
 if(!s)return false
 need(!s.isSymbolicLink()&&(kind==='dir'?s.isDirectory():s.isFile()),'备份位置不是安全的普通文件或目录')
 return true
}
function guard(folder){
 for(let p=path.resolve(folder);;p=path.dirname(p)){
   checkPath(p,'dir')
   if(path.dirname(p)===p)return
 }
}
function readKey(root,dir,create){
 guard(dir)
 need(checkPath(dir,'dir'),'尚无升级备份')
 const hasKey=checkPath(path.join(dir,'archive.key'))
 const active=fs.readdirSync(dir).some(f=>f==='objects'||f.endsWith('.snapshot'))
 need(hasKey||create&&!active,'此 Windows 用户的备份密钥不可用')
 const prog=path.join(root,'desktop/resources/app/compact/VaultKey.exe')
 need(checkPath(prog),'缺少本机密钥助手')
 const child=cp.spawnSync(prog,[],{windowsHide:true,timeout:15000,maxBuffer:1024,stdio:['ignore','pipe','ignore'],
  env:{SystemRoot:process.env.SystemRoot,USERPROFILE:process.env.USERPROFILE,LOCALAPPDATA:process.env.LOCALAPPDATA,CODEX_STUDIO_LC_HOME:dir}})
 need(child.status===0&&child.stdout?.length===32,'不能打开当前用户的备份，请检查 Windows 登录环境')
 return child.stdout
}
function seal(buffer,k,label){
 const nonce=crypto.randomBytes(12)
 const enc=crypto.createCipheriv('aes-256-gcm',k,nonce)
 enc.setAAD(Buffer.from('studio-upgrade/1/'+label))
 const body=Buffer.concat([enc.update(zlib.deflateRawSync(buffer,{level:1})),enc.final()])
 return Buffer.concat([nonce,enc.getAuthTag(),body])
}
function unseal(bytes,k,label,max){
 const dec=crypto.createDecipheriv('aes-256-gcm',k,bytes.subarray(0,12))
 dec.setAAD(Buffer.from('studio-upgrade/1/'+label));dec.setAuthTag(bytes.subarray(12,28))
 return zlib.inflateRawSync(Buffer.concat([dec.update(bytes.subarray(28)),dec.final()]),{maxOutputLength:max})
}
function writeNew(file,body){
 need(!checkPath(file),'备份文件已存在')
 const tmp=file+'.'+crypto.randomBytes(8).toString('hex')+'.part'
 try{fs.writeFileSync(tmp,body,{flag:'wx'});fs.renameSync(tmp,file)}
 finally{if(checkPath(tmp))fs.unlinkSync(tmp)}
}
function readFile(p,max){
 need(checkPath(p)&&fs.statSync(p).size<=max,'备份对象缺失或长度异常')
 return fs.readFileSync(p)
}
function fileStamp(f){
 const stat=v=>{
   if(!checkPath(v))return '-'
   const st=fs.statSync(v,{bigint:true})
   return [st.dev,st.ino,st.size,st.mtimeNs,st.ctimeNs].join(':')
 }
 return [stat(f),stat(f+'-wal'),stat(f+'-journal')].join('|')
}
function manifest(dir,id,k){
 need(idRe.test(id),'快照编号无效')
 const b=readFile(path.join(dir,id+'.snapshot'),16*SIZE)
 const m=JSON.parse(unseal(b,k,'snapshot/'+id,32*SIZE))
 need(m.id===id&&m.schema===VERSION&&Array.isArray(m.files)&&m.files.length<500,'快照清单格式异常')
 for(const f of m.files){
   need(fileRe.test(f.name)&&Array.isArray(f.parts)&&f.parts.every(p=>/^[a-f0-9]{64}$/.test(p))&&
        Number.isSafeInteger(f.size)&&f.size>=0&&f.parts.length===Math.ceil(f.size/SIZE),'备份文件映射不正确')
 }
 return m
}
function entries(dir,k){
 return fs.readdirSync(dir).filter(f=>f.endsWith('.snapshot')&&idRe.test(f.slice(0,-9)))
  .sort().reverse().map(f=>manifest(dir,f.slice(0,-9),k))
}
const keyId=(key,chunk)=>crypto.createHmac('sha256',key).update(chunk).digest('hex')
function chunkAt(dir,id,key){
 need(/^[a-f0-9]{64}$/.test(id),'块编号不正确')
 const chunk=unseal(readFile(path.join(dir,'objects',id+'.blk'),SIZE*2),key,'block/'+id,SIZE)
 need(keyId(key,chunk)===id,'备份内容核对失败')
 return chunk
}
function verifyFile(dir,item,key,target){
 const sha=crypto.createHash('sha256')
 let fd=null,bytes=0
 try{
   if(target){
     const p=path.join(target,item.name)
     guard(path.dirname(p))
     fs.mkdirSync(path.dirname(p),{recursive:true})
     fd=fs.openSync(p,'wx')
   }
   for(const id of item.parts){
     const chunk=chunkAt(dir,id,key)
     if(fd!==null)need(fs.writeSync(fd,chunk)===chunk.length,'导出写入不完整')
     sha.update(chunk);bytes+=chunk.length
   }
   need(bytes===item.size&&sha.digest('hex')===item.sha,'验证备份摘要失败')
 }finally{if(fd!==null)fs.closeSync(fd)}
}
async function database(file,dir,use){
 const tmp=path.join(dir,'database-'+crypto.randomUUID()+'.tmp')
 const db=new DatabaseSync(file,{readOnly:true})
 try{
   // 固定读事务。即使原版仍在追加会话，也不会在每次写入时从头开始备份。
   db.exec('PRAGMA query_only=ON; PRAGMA busy_timeout=3500; PRAGMA trusted_schema=OFF; BEGIN;')
   db.prepare('SELECT count(*) FROM sqlite_schema').get()
   await backup(db,tmp,{rate:2048})
   db.exec('ROLLBACK')
   const copied=new DatabaseSync(tmp,{readOnly:true})
   try{
     copied.exec('PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;')
     need(copied.prepare('PRAGMA quick_check').get()?.quick_check==='ok','数据库一致性检查失败')
   }finally{copied.close()}
   return use(tmp)
 }finally{
   db.close()
   for(const suffix of ['','-shm','-wal','-journal'])if(checkPath(tmp+suffix))fs.unlinkSync(tmp+suffix)
 }
}
function inputs(opts){
 const {home,sqlite,root,context}=opts,result=[]
 for(const dir of new Set([root,home,sqlite,context]))guard(dir)
 const file=(name,dest,db=false)=>{
  need(fileRe.test(name),'不支持备份这一类文件')
  if(checkPath(dest))result.push({name,path:dest,db})
 }
 file('studio/live-compact.json',path.join(root,'live-compact.json'))
 for(const name of ['config.toml','AGENTS.md','session_index.jsonl','.codex-global-state.json'])file('home/'+name,path.join(home,name))
 if(checkPath(sqlite,'dir')){
   for(const item of fs.readdirSync(sqlite))if(fileRe.test('sqlite/'+item))file('sqlite/'+item,path.join(sqlite,item),true)
 }
 guard(path.join(home,'sqlite'))
 for(const name of ['codex.db','codex-dev.db'])file('home/sqlite/'+name,path.join(home,'sqlite',name),true)
 file('studio/archive.key',path.join(context,'archive.key'))
 file('studio/history.sqlite',path.join(context,'history.sqlite'),true)
 return result
}
function saveChunks(file,name,dir,key,counters){
 const buf=Buffer.allocUnsafe(SIZE),sha=crypto.createHash('sha256'),parts=[]
 const fd=fs.openSync(file,'r')
 const size=fs.fstatSync(fd).size
 try{
   for(let pos=0;pos<size;){
     const length=Math.min(SIZE,size-pos)
     let n=0
     while(n<length){
        const got=fs.readSync(fd,buf,n,length-n,pos+n)
        need(got>0,'读取备份源时数据改变')
        n+=got
     }
     const part=buf.subarray(0,n),id=keyId(key,part)
     const dst=path.join(dir,'objects',id+'.blk')
     if(!checkPath(dst)){
       const sealed=seal(part,key,'block/'+id)
       writeNew(dst,sealed)
       counters.newBytes+=sealed.length;counters.blocks++
     }else counters.reused+=part.length
     sha.update(part);parts.push(id);pos+=n
   }
   return {name,size,sha:sha.digest('hex'),parts}
 }finally{buf.fill(0);fs.closeSync(fd)}
}
function prune(dir,all,keep){
 if(all.length<=keep)return
 const used=new Set(all.slice(0,keep).flatMap(m=>m.files.flatMap(x=>x.parts)))
 const stale=new Set()
 for(const m of all.slice(keep)){
   for(const file of m.files)for(const ref of file.parts)if(!used.has(ref))stale.add(ref)
   const p=path.join(dir,m.id+'.snapshot')
   if(checkPath(p))fs.unlinkSync(p)
 }
 for(const id of stale){
   const p=path.join(dir,'objects',id+'.blk')
   if(checkPath(p))fs.unlinkSync(p)
 }
}
async function snapshot(opts){
 const {dir,engine,version}=opts
 guard(dir)
 const key=readKey(engine,dir,true),objs=path.join(dir,'objects')
 try{
   guard(objs);fs.mkdirSync(objs,{recursive:true})
   const list=entries(dir,key),last=list[0]
   const counters={newBytes:0,reused:0,blocks:0,unchanged:0}
   const files=[]
   for(const src of inputs(opts)){
     const before=fileStamp(src.path)
     const prev=last?.files.find(m=>m.name===src.name)
     if(prev&&prev.stamp===before){
       // 不复制未改变的数据库，但仍认证每个已引用的加密块，不能把损坏的旧块带进新快照。
       verifyFile(dir,prev,key)
       files.push(prev);counters.unchanged++;counters.reused+=prev.size;continue
     }
     const save=file=>saveChunks(file,src.name,dir,key,counters)
     const item=src.db?await database(src.path,dir,save):save(src.path)
     const stable=before===fileStamp(src.path)
     if(!src.db)need(stable,'设置文件在备份期间发生变化，请重试')
     item.stamp=stable?before:null
     verifyFile(dir,item,key)
     files.push(item)
   }
   need(files.length,'未找到可备份的本机设置')
   const id=Date.now()+'-'+crypto.randomBytes(6).toString('hex')
   const record={schema:VERSION,id,version,created:Date.now(),files,counters}
   writeNew(path.join(dir,id+'.snapshot'),seal(Buffer.from(JSON.stringify(record)),key,'snapshot/'+id))
   const verified=manifest(dir,id,key)
   for(const entry of verified.files)for(const p of entry.parts)need(checkPath(path.join(objs,p+'.blk')),'快照有缺失块')
   try{prune(dir,[verified,...list],Math.max(1,Math.min(12,Math.trunc(opts.keep)||3)))}catch{}
   return {id,count:verified.files.length,...counters}
 }finally{key.fill(0)}
}
function inspect(root,dir,id,mode='list'){
 guard(dir);guard(path.join(dir,'objects'))
 if(!checkPath(dir,'dir'))return []
 const key=readKey(root,dir,false)
 try{
   if(mode==='list')return entries(dir,key).map(e=>({id:e.id,created:e.created,version:e.version,count:e.files.length,...e.counters}))
   const m=manifest(dir,id,key)
   let target
   if(mode==='export'){
     target=path.join(dir,'恢复副本-'+Date.now()+'-'+crypto.randomBytes(4).toString('hex'))
     fs.mkdirSync(target)
   }else need(mode==='verify','未知快照操作')
   for(const item of m.files)verifyFile(dir,item,key,target)
   return {count:m.files.length,target}
 }finally{key.fill(0)}
}
module.exports={snapshot,location,inspect}
if(require.main===module)(async()=>{
 const engine=path.resolve(__dirname,'../../..')
 const [op,root,dir,version]=process.argv.slice(2)
 need(op==='upgrade'&&path.isAbsolute(root)&&path.isAbsolute(dir)&&path.basename(root)==='Codex Studio','备份目录错误')
 const home=process.env.CODEX_HOME||path.join(os.homedir(),'.codex')
 const sqlite=process.env.CODEX_SQLITE_HOME||home
 const context=path.join(process.env.LOCALAPPDATA,'CodexPinned-0.177.4/live-compact')
 const config=JSON.parse(fs.readFileSync(path.join(root,'live-compact.json'),'utf-8').replace(/^\uFEFF/,''))
 if(config.autoBackup===false){console.log('STUDIO_BACKUP_DISABLED');return}
 const info=await snapshot({dir,engine,root,version,home,sqlite,context,keep:config.backupRetention})
 console.log('STUDIO_BACKUP_OK '+JSON.stringify(info))
})().catch(e=>{console.error(/^[\u4e00-\u9fff]/.test(e.message)?e.message:'无法完成一致性备份，请检查磁盘空间和数据库状态。');process.exitCode=1})
