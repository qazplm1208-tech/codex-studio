'use strict'
// 所有文件均由测试实时生成，绝不使用用户聊天。检验缓存命中、同长度改写、增长、损坏和过期策略。
const fs=require('node:fs'),path=require('node:path'),zlib=require('node:zlib'),assert=require('node:assert/strict'),crypto=require('node:crypto')
const {DatabaseSync}=require('node:sqlite')
const base=process.env.LC_RUN_ROOT||path.resolve(__dirname,'..')
const lib=path.join(base,'desktop/resources/app/compact')
const {parse,collect}=require(path.join(lib,'usage.cjs'))
const cache=require(path.join(lib,'history-index.cjs'))
const service=require(path.join(lib,'../studio/report-worker.cjs'))
const temp=path.join(__dirname,'.tmp')
fs.mkdirSync(temp,{recursive:true})
const dir=fs.mkdtempSync(path.join(temp,'fast-history-')),source=path.join(dir,'home'),store=path.join(dir,'local')
const home=path.join(store,'live-compact')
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
fs.writeFileSync(src2,zlib.zstdCompressSync(Buffer.from(header(id2)+Array.from({length:36},(_,i)=>row(id2,200+i)).join('\n'))))
for(const [id,p] of [[id1,src1],[id2,src2]])db.prepare('INSERT INTO threads VALUES(?,?,?,?,?)').run(id,p,'vscode',Math.floor(at/1000)-1800,Math.floor(at/1000)+300)
db.close()
const run=(...flags)=>collect(parse(['--merged','--date',iso,...flags]),home,source)
function same(x,y){
 const drop=r=>{const {历史加速,...rest}=r;return rest}
 assert.deepEqual(drop(x),drop(y))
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
 const file=path.join(cache.directory(home),'counts-v2.sqlite')
 const ix=new DatabaseSync(file)
 try{
   for(const q of ix.prepare('SELECT data FROM archive').all()){
     const plain=zlib.inflateRawSync(q.data).toString()
     for(const a of [marker,source,id1,id2,'answer-201','turn-201'])assert.ok(!plain.includes(a))
   }
   ix.exec('UPDATE archive SET data=zeroblob(n)')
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
 const opt=parse(['--date',iso,'--merged','--requests'])
 const details=await collect(opt,home,source)
 for(const page of [0,1,2,30]){
   const result=await collect({...opt,requestPage:page},home,source)
   const p=result.响应分页
   assert.equal(p.size,38)
   assert.deepEqual(p.items,details.逐响应.slice().reverse().slice(16*p.index,16*p.index+16))
 }
 const ctx={home:source,sqlite:source,root:base,store,local:dir,version:'0.177.4-c7'}
 const a=service.usage(ctx,{period:'today',detail:'requests'}),b=service.usage(ctx,{period:'today',detail:'requests'})
 assert.equal(a,b)
 const reply=await a
 assert.equal(reply.records.items.length,16)
 assert.equal(reply.records.size,38)
 assert.equal(cache.clear(home).cleared,2)
 assert.ok(fs.existsSync(src1)&&fs.existsSync(src2))
 const next=await run()
 assert.equal(next.历史加速.命中,0)
 same(next,larger)
 console.log('历史加速通过：压缩与长中文行、匿名字段、重复复用、跨期一致、写入失效、损坏回退、请求合并和按页读取。')
}
test().catch(e=>{console.error('历史索引验收失败',e.message.slice(0,151),e.stack.split('\n').find(l=>l.includes('history-index'))?.slice(-88));process.exitCode=1})
