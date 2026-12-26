'use strict'
// 所有文件均由测试实时生成，绝不使用用户聊天。检验缓存命中、同长度改写、增长、损坏和过期策略。
const fs=require('node:fs'),path=require('node:path'),zlib=require('node:zlib'),assert=require('node:assert/strict'),crypto=require('node:crypto')
const {DatabaseSync}=require('node:sqlite')
const {Runtime,row:measurement,key}=require('./rust-runtime-kit.cjs')
const t=new Runtime('history'),source=t.home,home=t.live
for(const d of [home,path.join(source,'sessions')])fs.mkdirSync(d,{recursive:true})
const db=new DatabaseSync(path.join(source,'state_5.sqlite'))
db.exec('CREATE TABLE threads (id text primary key,rollout_path text,source text,created_at integer,updated_at integer)')
const id1=crypto.randomUUID(),id2=crypto.randomUUID(),marker='LOCAL_ONLY_'+crypto.randomUUID()
const when=new Date(),at=+new Date(when.getFullYear(),when.getMonth(),when.getDate(),9,15,0)
const stamp=(t,type,payload)=>JSON.stringify({timestamp:new Date(t).toISOString(),type,payload})
const iso=[when.getFullYear(),String(when.getMonth()+1).padStart(2,'0'),String(when.getDate()).padStart(2,'0')].join('-')
const src1=path.join(source,'sessions','one.jsonl'),src2=path.join(source,'sessions','two.jsonl.zst')
const row=(id,n)=>stamp(at+n,'token_usage_record',{thread_id:id,response_id:'answer-'+n,turn_id:'turn-'+n,
 model:'gpt-6.3-astra',usage:{input_tokens:n,cached_input_tokens:2,output_tokens:8,total_tokens:n+8}})
const privateBody=stamp(at,'response_item',{role:'user',type:'message',content:[{type:'input_text',text:marker+'中文 🐟'.repeat(150000)}]})
const header=id=>[stamp(at-90000,'session_meta',{id}),privateBody,
 stamp(at,'turn_context',{turn_id:'turn-100',effort:'high'}),stamp(at,'event_msg',{type:'token_count',rate_limits:{limit_id:'codex',primary:{used_percent:60,window_minutes:300}}})].join('\r\n')+'\r\n'
const make=(n)=>header(id1)+row(id1,n)+'\r\n'
fs.writeFileSync(src1,make(100))
fs.utimesSync(src1,new Date(at+7000),new Date(at+7000))
fs.writeFileSync(src2,zlib.zstdCompressSync(Buffer.from(header(id2)+Array.from({length:36},(_,i)=>row(id2,200+i)).join('\n'))))
for(const [id,p] of [[id1,src1],[id2,src2]])db.prepare('INSERT INTO threads VALUES(?,?,?,?,?)').run(id,p,'vscode',Math.floor(at/1000)-1800,Math.floor(at/1000)+300)
db.close()
const run=(...flags)=>t.usage('--merged','--date',iso,...flags)
function same(x,y){
 const drop=r=>{const {历史加速,...rest}=r;return rest}
 assert.deepEqual(drop(x),drop(y))
}
function equalTimestampPages(){
 // 同毫秒、跨会话，且记录数量超过 8 个完整页。每一页由独立 MCP 进程查询，
 // 不能依赖哈希表的迭代顺序或同一进程刚好复用了上一页的数据。
 const service=new Runtime('page-ties')
 const rows=Array.from({length:129},(_,i)=>measurement(10000+i,{
   at,thread:key('thread','synthetic-tie-'+i%5),turn:key('turn','turn-'+i)
 }))
 service.save(rows,iso)
 const expected=new Set(rows.map(x=>x.response.slice(0,12)))
 assert.equal(expected.size,129)
 const page=n=>service.query({detail:'requests',period:'custom',from:iso,to:iso,page:n}).records
 const seen=[]
 let last
 for(let index=0;index<=8;index++){
   const result=page(index)
   assert.equal(result.size,129)
   assert.equal(result.total,9)
   assert.equal(result.index,index)
   assert.equal(result.items.length,index===8?1:16)
   seen.push(...result.items.map(x=>x.响应))
   last=result
 }
 assert.equal(seen.length,129)
 assert.equal(new Set(seen).size,129,'深分页把同一毫秒的记录重复展示或漏掉了')
 assert.deepEqual(new Set(seen),expected,'分页编号与原始合成记录不一致')
 const clamped=page(30000)
 assert.equal(clamped.index,8,'越界分页未夹紧到最后一页')
 assert.deepEqual(clamped.items,last.items,'越界取回的尾页与第 8 页不一致')
 console.log('同毫秒深分页通过：5 个会话、129 条唯一响应，9 页无重复，越界正确返回第 8 页。')
}
async function test(){
 const raw=await run('--no-index'),cold=await run(),warm=await run()
 assert.equal(raw.总计.请求,37)
 assert.equal(raw.历史加速,undefined)
 assert.equal(cold.历史加速.写入,2)
 assert.equal(warm.历史加速.命中,2)
 same(raw,cold);same(raw,warm)
 const range=await run('--days','7')
 same(range,await run('--days','7','--no-index'))
 const subset=await run()
 assert.equal(subset.历史加速.命中,2);same(raw,subset)
 const file=t.cache
 const ix=new DatabaseSync(file)
 try{
   for(const q of ix.prepare('SELECT body FROM history').all()){
     const plain=zlib.zstdDecompressSync(q.body).toString()
     for(const a of [marker,source,id1,id2,'answer-201','turn-201'])assert.ok(!plain.includes(a))
   }
   ix.exec('UPDATE history SET body=zeroblob(n)')
 }finally{ix.close()}
 const corrupt=await run()
 assert.equal(corrupt.历史加速.回退,2);same(corrupt,raw)
 fs.writeFileSync(src1,make(109))
 fs.utimesSync(src1,new Date(at+7000),new Date(at+7000))
 const written=await run()
 assert.equal(written.历史加速.命中,1)
 assert.equal(written.总计.输入,raw.总计.输入+9)
 fs.appendFileSync(src1,row(id1,323)+'\n')
 const larger=await run()
 assert.equal(larger.总计.请求,38);same(larger,await run('--no-index'))
 assert.equal((await run('--study')).历史加速,undefined)
 const details=await run('--requests')
 const options={view:'usage',detail:'requests',period:'custom',from:iso,to:iso}
 for(const page of [0,1,2,30]){
   const p=t.query({...options,page}).records
   assert.equal(p.size,38)
   assert.equal(p.index,Math.min(2,page))
   assert.deepEqual(p.items,details.逐响应.slice().reverse().slice(16*p.index,16*p.index+16))
 }
 const frame={method:'tools/call',params:{name:'studio_query',arguments:options}}
 const [a,b]=t.requests([frame,frame])
 assert.deepEqual(a.records,b.records)
 assert.equal(a.records.items.length,16)
 assert.equal(b.records.size,38)
 assert.throws(()=>t.command(['clear-index']))
 assert.throws(()=>t.call('studio_clear_index',{accept:false}))
 assert.equal(t.call('studio_clear_index',{accept:true}).cleared,2)
 assert.ok(fs.existsSync(src1)&&fs.existsSync(src2))
 const next=await run()
 assert.equal(next.历史加速.命中,0)
 same(next,larger)
 const second=new DatabaseSync(t.cache)
 try{second.exec('UPDATE history SET stamp_time=0')}finally{second.close()}
 const expired=await run();assert.equal(expired.历史加速.命中,0);same(expired,larger)
 const oldIndex=new DatabaseSync(path.join(path.dirname(t.cache),'counts-v2.sqlite'))
 try{oldIndex.exec('CREATE TABLE archive(data BLOB);INSERT INTO archive VALUES(zeroblob(12));')}finally{oldIndex.close()}
 assert.equal(JSON.parse(t.command(['clear-index','--confirm'])).cleared,3)
 assert.equal(fs.readFileSync(src1,'utf8'),make(109)+row(id1,323)+'\n')
 t.settings({historyIndex:false})
 assert.equal((await run()).历史加速,undefined)
 equalTimestampPages()
 console.log('历史加速通过：压缩与长中文行、匿名字段、重复复用、跨期一致、写入失效、损坏回退、请求合并和按页读取。')
}
test().catch(e=>{console.error('历史索引验收失败',e.message.slice(0,151),e.stack.split('\n').find(l=>l.includes('history-index'))?.slice(-88));process.exitCode=1})
