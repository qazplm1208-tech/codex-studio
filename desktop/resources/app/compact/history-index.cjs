'use strict'
// 这是可随时丢弃的查询索引，不是聊天备份。只保存逐响应匿名计数、枚举、时间及额度快照。
// 命中必须同时匹配文件身份、大小、修改时间和计数口径。任何异常均退回原始历史。
const path=require('node:path'),fs=require('node:fs'),crypto=require('node:crypto'),zlib=require('node:zlib')
const {DatabaseSync}=require('node:sqlite')
const {rollouts}=require('./history.cjs')
const digest=data=>crypto.createHash('sha256').update(data).digest('hex')
const cap=16*1024*1024,maxBytes=96*1024*1024
const id=/^[a-f0-9]{32}$/
const enumeration=/^[a-zA-Z0-9._-]{1,80}$/
const knownLimit=/^(?:codex|codex_bengalfox|codex-other|codex_review|默认|分组-[a-f0-9]{7})$/i
const isNum=n=>Number.isSafeInteger(n)&&n>=0
const safeName=v=>typeof v==='string'&&enumeration.test(v)
const knownModel=v=>safeName(v)&&/^(?:gpt-|o[134](?:-|$)|codex-|custom-[a-f0-9]{10}$)/.test(v)
function validRow(v){
 return v.length===15&&isNum(v[0])&&id.test(v[1])&&id.test(v[2])&&id.test(v[3])&&
  ['other','v1','v2','upstream'].includes(v[4])&&safeName(v[5])&&safeName(v[6])&&knownModel(v[7])&&
  (v[8]===0||v[8]===1)&&isNum(v[9])&&isNum(v[10])&&v[10]<=v[9]&&isNum(v[11])&&isNum(v[12])&&isNum(v[13])&&isNum(v[14])
}
function validLimit(a){
 return a.length===7&&isNum(a[0])&&knownLimit.test(a[1])&&['primary','secondary'].includes(a[2])&&
   isNum(a[3])&&Number.isFinite(a[4])&&Number.isFinite(a[5])&&(a[6]===null||isNum(a[6]))
}
function options(){
 try{
  const file=path.resolve(__dirname,'../../../../live-compact.json')
  const s=fs.lstatSync(file)
  if(!s.isFile()||s.isSymbolicLink()||s.size>32768)return null
  return JSON.parse(fs.readFileSync(file,'utf8').replace(/^\uFEFF/,''))
 }catch{return null}
}
function verifyPath(dir,create){
 const full=path.resolve(dir)
 for(let item=full;;item=path.dirname(item)){
   const s=fs.lstatSync(item,{throwIfNoEntry:false})
   if(s&&(!s.isDirectory()||s.isSymbolicLink()))return null
   if(path.dirname(item)===item)break
 }
 if(create)fs.mkdirSync(full,{recursive:true})
 const file=path.join(full,'counts-v2.sqlite')
 for(const fileName of [file,file+'-shm',file+'-wal',file+'-journal']){
   const s=fs.lstatSync(fileName,{throwIfNoEntry:false})
   if(s&&(!s.isFile()||s.isSymbolicLink()||s.nlink!==1))return null
 }
 return file
}
function signature(file,role){
 const s=fs.lstatSync(file,{bigint:true})
 if(s.isSymbolicLink()||!s.isFile()||!s.size)return null
 return digest([file,s.dev,s.ino,s.size,s.mtimeNs,s.ctimeNs,role].join('\0'))
}
function encode(value){
 if(value.bad||value.items.length>48000||value.snapshots.length>32000)return null
 const rows=value.items.map(x=>[x.at,x.turn,x.root,x.response,x.template,x.effort,x.tier,x.model,x.kind==='historical'?1:0,
   x.input,x.cached,x.write,x.output,x.reasoning,x.total])
 const limits=value.snapshots.map(q=>[q.at,q.limit,q.mode,q.minutes,q.used,q.remaining,q.reset])
 if(!rows.every(validRow)||!limits.every(validLimit))return null
 const raw=Buffer.from(JSON.stringify([rows,limits]))
 return raw.length<=cap?zlib.deflateRawSync(raw,{level:1}):null
}
function decode(payload,record,opt){
 const [rows,limits]=JSON.parse(zlib.inflateRawSync(payload,{maxOutputLength:cap}).toString('utf8'))
 if(!Array.isArray(rows)||!Array.isArray(limits)||!rows.every(validRow)||!limits.every(validLimit))return null
 const items=[],snapshots=[]
 for(const a of rows){
   if(a[0]<opt.start||a[0]>=opt.end)continue
   items.push({v:1,at:a[0],client:'shared',build:'history',thread:record.tid,turn:a[1],root:a[2],response:a[3],role:record.role,
     kind:a[8]?'historical':'sample',model:a[7],effort:a[5],tier:a[6],template:a[4],input:a[9],cached:a[10],write:a[11],
     output:a[12],reasoning:a[13],total:a[14]})
 }
 for(const q of limits)if(q[0]>=opt.start&&q[0]<opt.end){
   snapshots.push({at:q[0],limit:q[1],mode:q[2],minutes:q[3],used:q[4],remaining:q[5],reset:q[6]})
 }
 return {items,snapshots,bad:0,study:{}}
}
function connect(file){
 const db=new DatabaseSync(file)
 try{
   db.exec('PRAGMA trusted_schema=OFF;PRAGMA busy_timeout=120;PRAGMA temp_store=MEMORY;PRAGMA cache_size=-2048;PRAGMA auto_vacuum=INCREMENTAL;PRAGMA journal_mode=WAL;PRAGMA synchronous=NORMAL;')
   db.exec('CREATE TABLE IF NOT EXISTS archive (tid TEXT PRIMARY KEY, stamp TEXT NOT NULL, start INTEGER NOT NULL, stop INTEGER NOT NULL, cached INTEGER NOT NULL, n INTEGER NOT NULL, sha TEXT NOT NULL, data BLOB NOT NULL) WITHOUT ROWID')
   return db
 }catch(e){db.close();throw e}
}
function directory(home){return path.join(home,'query-cache')}
function clear(home){
 const file=verifyPath(directory(home),false)
 if(!file||!fs.existsSync(file))return {cleared:0}
 const db=connect(file)
 try{
   const n=db.prepare('DELETE FROM archive').run().changes
   db.exec('PRAGMA wal_checkpoint(TRUNCATE);PRAGMA incremental_vacuum')
   return {cleared:n}
 }finally{db.close()}
}
function create(home,catalog,opt){
 const cfg=options()
 if(opt.noIndex||opt.study||!cfg?.usageStats||cfg.historyIndex===false)return null
 let db
 try{
  const file=verifyPath(opt.indexHome||directory(home),true)
  if(!file)return null
  db=connect(file)
  const cutoff=Date.now()-Math.min(7,Math.max(1,Math.trunc(cfg.usageRetentionDays)||7))*86400000
  const get=db.prepare('SELECT n,sha,data FROM archive WHERE tid=? AND stamp=? AND start<=? AND stop=? AND cached>=? AND n<=? AND length(data)=n')
  const set=db.prepare('INSERT OR REPLACE INTO archive(tid,stamp,start,stop,cached,n,sha,data) VALUES (?,?,?,?,?,?,?,?)')
  const info={命中:0,重读:0,写入:0,回退:0,跳过:0}
  let queue=[],queued=0,broken=false
  function flush(){
   if(!queue.length)return
   try{
     db.exec('BEGIN IMMEDIATE')
     for(const row of queue)set.run(...row)
     db.exec('COMMIT')
     info.写入+=queue.length
   }catch{
     try{db.exec('ROLLBACK')}catch{}
     info.回退++;broken=true
   }finally{queue=[];queued=0}
  }
  function find(record){
   try{
    const paths=rollouts(catalog.home,record)
    if(paths.length!==1){info.跳过++;return null}
    const p=paths[0],sig=signature(p,record.role)
    if(!sig){info.跳过++;return null}
    const cached=get.get(record.tid,sig,opt.start,opt.end,cutoff,cap)
    if(cached){
      try{
        if(cached.sha===digest(cached.data)){
          const data=decode(cached.data,record,opt)
          if(data&&sig===signature(p,record.role)){
            info.命中++
            return {result:{compressed:p.endsWith('.zst'),oversize:0,value:data}}
          }
        }
      }catch{}
      info.回退++
    }
    info.重读++
    return {p,sig}
   }catch{info.回退++;return null}
  }
  function save(row,key,result){
   if(!key||broken||!result||result.oversize||result.value.bad)return
   try{
    if(key.p.endsWith('.zst')!==result.compressed||signature(key.p,row.role)!==key.sig)return
    const data=encode(result.value)
    if(!data){info.跳过++;return}
    queue.push([row.tid,key.sig,opt.start,opt.end,Date.now(),data.length,digest(data),data])
    queued+=data.length
    if(queue.length>=30||queued>=1500000)flush()
   }catch{info.回退++}
  }
  function close(){
   flush()
   try{
     const old=db.prepare('DELETE FROM archive WHERE cached<?').run(cutoff)
     const n=db.prepare('SELECT sum(n) AS total, count(*) AS rows FROM archive').get()
     if(n.total>maxBytes||n.rows>4096){
       db.exec('DELETE FROM archive WHERE tid IN (SELECT tid FROM (SELECT tid,row_number() OVER(ORDER BY cached DESC,tid) AS pos,sum(n) OVER(ORDER BY cached DESC,tid) AS used FROM archive) WHERE pos>4096 OR used>100663296)')
     }
     if(old.changes||n.total>maxBytes)db.exec('PRAGMA incremental_vacuum(512)')
   }catch{}finally{db.close()}
   return info
  }
  return {find,save,close}
 }catch{try{db?.close()}catch{}return null}
}
module.exports={create,clear,directory}
