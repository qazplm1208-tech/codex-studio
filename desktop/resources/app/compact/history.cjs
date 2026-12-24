'use strict'
// 原生统计、旧版记录和断点续接共用同一份路径检查。所有历史库连接均为只读。
const path=require('node:path'),fs=require('node:fs'),zlib=require('node:zlib'),crypto=require('node:crypto')
const {DatabaseSync}=require('node:sqlite')
const {StringDecoder}=require('node:string_decoder')
const {pipeline}=require('node:stream/promises')
const oid=Buffer.from('6ba7b8129dad11d180b400c04fd430c8','hex')
// 与 Rust 的 Uuid::new_v5(NAMESPACE_OID, "studio1/组/值") 保持一致，仅用于本机统计关联。
function key(group,value){
 const b=crypto.createHash('sha1').update(oid).update('studio1/'+group+'/'+value).digest().subarray(0,16)
 b[6]=(b[6]&15)|80;b[8]=(b[8]&63)|128
 return b.toString('hex')
}
const oldKey=s=>crypto.createHash('sha256').update('studio-history-v1\n'+String(s)).digest('hex').slice(0,32)
const exists=p=>{try{const st=fs.lstatSync(p);return st.isFile()&&!st.isSymbolicLink()}catch{return false}}
const real=p=>fs.realpathSync.native(p)
const canonical=p=>process.platform==='win32'?path.toNamespacedPath(p).toLowerCase():path.resolve(p)
function open(file){
 if(!exists(file))throw Error('未找到可用的会话索引')
 const db=new DatabaseSync(file,{readOnly:true})
 db.exec('PRAGMA query_only=ON;PRAGMA trusted_schema=OFF;PRAGMA busy_timeout=1500')
 return db
}
function index(home,sqliteHome=home,withTitles=false){
 const db=open(path.join(sqliteHome,'state_5.sqlite'))
 try{
  const columns=new Set(db.prepare('PRAGMA table_info(threads)').all().map(v=>v.name))
  for(const name of ['id','rollout_path'])if(!columns.has(name))throw Error('当前会话索引缺少关键字段')
  const keep=['id','rollout_path','source','cli_version','model_provider','updated_at','created_at','archived','cwd','originator','attached_thread_parent_id']
  if(withTitles)keep.push('title','name')
  const rows=db.prepare('SELECT '+keep.filter(x=>columns.has(x)).join(',')+' FROM threads').all()
  const edges=new Map()
  if(db.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name='thread_spawn_edges'").get()){
   try{
    for(const row of db.prepare('SELECT parent_thread_id,child_thread_id FROM thread_spawn_edges').all()){
     if(row.parent_thread_id&&row.child_thread_id)edges.set(row.child_thread_id,row.parent_thread_id)
    }
   }catch{}
  }
  const aliases=new Map(),parents=new Map(),threads=new Map()
  for(const rec of rows){
   const tid=key('thread',rec.id)
   let parent=edges.get(rec.id)||rec.attached_thread_parent_id
   if(!parent&&typeof rec.source==='string'&&rec.source.startsWith('{')){
    try{parent=JSON.parse(rec.source).subagent?.thread_spawn?.parent_thread_id}catch{}
   }
   if(parent&&parent!==rec.id)parents.set(tid,key('thread',parent))
   aliases.set(oldKey(rec.id),tid)
   threads.set(tid,{...rec,tid,role:parent||/subagent/i.test(rec.source)?'agent':/internal/i.test(rec.source)?'internal':'main'})
  }
  return {home,threads,parents,aliases}
 }finally{db.close()}
}
function resolveId(catalog,prefix){
 if(!prefix)return ''
 const matches=new Set()
 for(const id of catalog?.threads?.keys()||[])if(id.startsWith(prefix))matches.add(id)
 for(const [old,id] of catalog?.aliases||[])if(old.startsWith(prefix))matches.add(id)
 if(matches.size>1)throw Error('匿名编号不唯一，请输入更长的编号')
 return matches.size?[...matches][0]:prefix
}
function rollouts(home,record){
 if(!record?.rollout_path||typeof record.rollout_path!=='string')return []
 const roots=['sessions','archived_sessions'].map(d=>path.join(home,d)).filter(p=>{
  try{const s=fs.lstatSync(p);return s.isDirectory()&&!s.isSymbolicLink()}catch{return false}
 }).map(p=>canonical(real(p))+path.sep)
 const source=record.rollout_path
 const file=source.endsWith('.jsonl.zst')?source.slice(0,-4):source
 if(!file.endsWith('.jsonl')||!path.isAbsolute(file))return []
 const paths=source.endsWith('.zst')?[source,file]:[file,file+'.zst']
 return paths.filter(f=>{
  try{
   if(!roots.some(p=>canonical(f).startsWith(p))||!exists(f))return false
   const dest=canonical(real(f))
   return roots.some(p=>dest.startsWith(p))
  }catch{return false}
 })
}
async function eachLine(file,fn,cap=80*1024*1024){
 const compressed=file.endsWith('.zst')
 if(compressed&&!zlib.createZstdDecompress)throw Error('需要支持 Zstandard 的 Node.js 运行时')
 const src=fs.createReadStream(file,{highWaterMark:256*1024})
 let tail='',discard=false,bad=0
 const decoder=new StringDecoder('utf8')
 function part(chunk){
  let start=0
  while(start<chunk.length){
   const at=chunk.indexOf('\n',start),end=at<0?chunk.length:at
   if(!discard){
    if(tail.length+end-start>cap){bad++;discard=true;tail=''}
    else tail+=chunk.slice(start,end)
   }
   if(at<0)break
   if(!discard&&tail)fn(tail.endsWith('\r')?tail.slice(0,-1):tail)
   discard=false;tail='';start=at+1
  }
 }
 const consume=async stream=>{for await(const chunk of stream)part(decoder.write(chunk))}
 if(compressed)await pipeline(src,zlib.createZstdDecompress(),consume)
 else await pipeline(src,consume)
 part(decoder.end())
 if(tail&&!discard){
  if(tail.trimEnd().endsWith('}'))fn(tail)
  else if(tail.trim())bad++
 }
 return bad
}

// 统计不解析聊天正文。对长行先按 UTF-8 头判断类型，不把大附件或整段工具输出扩展为 JS 字符串。
// 极少数类型跨块时保留前缀，确认需要后再拼接整行；原始回读和指令研究仍使用完整解析器。
async function eachUsageLine(file,fn,accept){
 const src=fs.createReadStream(file,{highWaterMark:256*1024})
 const max=80*1024*1024,peek=768
 let keep=[],size=0,checked=false,skip=false,bad=0,lastByte=0
 const trim=(line,final)=>{
   if(!line)return
   if(line.length>max){bad++;return}
   if(final&&!line.trimEnd().endsWith('}')){if(line.trim())bad++;return}
   fn(line.endsWith('\r')?line.slice(0,-1):line)
 }
 function part(buf){
   let pos=0
   while(pos<buf.length){
     const at=buf.indexOf(10,pos),end=at===-1?buf.length:at
     if(end>pos)lastByte=buf[end-1]
     const n=end-pos
     if(!skip&&n){
       if(!size&&at>=0){
         if(n<=peek||accept(buf.toString('utf8',pos,pos+peek)))trim(buf.toString('utf8',pos,end),false)
       }else{
         const b=buf.subarray(pos,end)
         keep.push(b);size+=n
         if(!checked&&size>=peek){
           checked=true
           const prefix=keep.length===1?b:Buffer.concat(keep,peek)
           if(!accept(prefix.toString('utf8',0,peek))){skip=true;keep=[]}
         }
         if(!skip&&size>max*3){skip=true;keep=[];bad++}
       }
     }
     if(at<0)break
     if(!skip&&size)trim(Buffer.concat(keep,size).toString('utf8'),false)
     keep=[];size=0;checked=false;skip=false;lastByte=0
     pos=at+1
   }
 }
 const consume=async stream=>{for await(const b of stream)part(b)}
 if(file.endsWith('.zst')){
   if(!zlib.createZstdDecompress)throw Error('需要支持 Zstandard 的运行时')
   await pipeline(src,zlib.createZstdDecompress({chunkSize:256*1024}),consume)
 }else await pipeline(src,consume)
 if(size&&!skip)trim(Buffer.concat(keep,size).toString('utf8'),true)
 if(skip&&lastByte!==125&&lastByte!==13&&lastByte!==32&&lastByte!==9)bad++
 return bad
}
// 文件在读取期间可能被宿主压缩。每次重试使用独立收集器，不重放半截文件的计数。
async function readRollout(home,record,newReader){
 const tried=new Set()
 for(let round=0;round<2;round++){
  for(const file of rollouts(home,record)){
   if(tried.has(file))continue
   tried.add(file)
   const reader=newReader()
   let valid=true,hasHeader=false,readable=false
   try{
    const accept=line=>{
     if(!valid)return
     // 出现空壳或截断的首份文件时尝试另一个格式，不能将空壳当作已覆盖的会话。
     if(!readable&&line.trimStart().startsWith('{')&&line.trimEnd().endsWith('}'))readable=true
     if(/"type"\s*:\s*"session_meta"/.test(line.slice(0,140))){
      const meta=JSON.parse(line).payload
      // 派生会话会串接上游 session_meta；只用首个会话头确认本文件的归属。
      // 逐响应处理仍须匹配 token_usage_record.thread_id，不能重复计算继承内容。
      if(!hasHeader&&meta?.id){hasHeader=true;if(meta.id!==record.id){valid=false;return}}
     }
     reader.accept(line)
    }
    const oversize=reader.statisticsOnly?await eachUsageLine(file,accept,h=>!readable||h.includes('session_meta')||reader.prefix(h)):await eachLine(file,accept)
    if(!valid||!readable)continue
    return {compressed:file.endsWith('.zst'),oversize,value:reader.finish()}
   }catch{}
  }
 }
 return null
}
module.exports={key,oldKey,exists,open,index,resolveId,eachLine,rollouts,readRollout}
