'use strict'
const path=require('node:path'),fs=require('node:fs'),zlib=require('node:zlib'),assert=require('node:assert/strict'),crypto=require('node:crypto')
const {DatabaseSync}=require('node:sqlite')
const root=process.env.LC_RUN_ROOT||path.resolve(__dirname,'..'),lib=path.join(root,'desktop/resources/app/compact')
const {collect,parse,present}=require(path.join(lib,'usage.cjs'))
const history=require(path.join(lib,'history.cjs'))
const {key,oldKey}=history
const tmp=path.join(__dirname,'.tmp')
fs.mkdirSync(tmp,{recursive:true})
const home=fs.mkdtempSync(path.join(tmp,'coverage-')),stats=path.join(home,'live-compact'),dir=path.join(stats,'usage-v1')
for(const sub of ['sessions','archived_sessions','live-compact/usage-v1'])fs.mkdirSync(path.join(home,sub),{recursive:true})
const d='2026-11-12',origin=+new Date(d+'T12:03:05')
const db=new DatabaseSync(path.join(home,'state_5.sqlite'))
db.exec('create table threads(id text primary key,source text,rollout_path text,created_at integer,updated_at integer,cli_version text);create table thread_spawn_edges(parent_thread_id text, child_thread_id text,status text)')
const primary=crypto.randomUUID(),agent=crypto.randomUUID(),fork=crypto.randomUUID(),secret='TEST_PRIVATE_ITEM_THAT_MUST_NOT_BE_PRINTED'
function add(id,file,role='vscode'){
 db.prepare('insert into threads values(?,?,?,?,?,?)').run(id,role,file,Math.floor(origin/1000)-86400,Math.floor(origin/1000)+120,'0.177.4')
}
const a=path.join(home,'sessions','rollout-'+primary+'.jsonl'),b=path.join(home,'archived_sessions','rollout-'+agent+'.jsonl.zst')
const no=path.join(home,'sessions','gone.jsonl'),out=path.join(home,'external.jsonl')
const turn='t-main',at=(t,type,payload)=>JSON.stringify({timestamp:new Date(origin+t).toISOString(),type,payload})
function row(t,thread_id,response_id,all,hit,turn_id=turn){
 return at(t,'token_usage_record',{thread_id,response_id,turn_id,root_turn_id:turn,model:'gpt-6.3-astra',usage:{input_tokens:all,cached_input_tokens:hit,output_tokens:12,total_tokens:all+12}})
}
const body=[at(-3,'session_meta',{id:primary}),at(-2,'session_meta',{id:fork}),
 at(-1,'turn_context',{turn_id:turn,effort:'persistent'}),
 at(0,'event_msg',{type:'thread_settings_applied',thread_settings:{service_tier:'priority'}}),
 at(0,'event_msg',{type:'token_count',rate_limits:{limit_id:'codex',primary:{used_percent:47,window_minutes:300,resets_at:1800000000}}}),
 at(0,'response_item',{type:'additional_tools',tools:[{name:secret}]}),
 at(0,'response_item',{role:'user',type:'message',content:[{text:secret}]}),row(0,primary,'a',800,400),row(1,primary,'b',900,600),
 row(2,primary,'b',900,600),row(4,fork,'unrelated',999999,0),
 at(3,'compacted',{compaction_response_id:'b'}),row(5,primary,'next',128,0),'{bad'].join('\n')
fs.writeFileSync(a+'.zst',zlib.zstdCompressSync(Buffer.from(body)))
fs.writeFileSync(b,zlib.zstdCompressSync(Buffer.from([at(-1,'session_meta',{id:agent}),row(6,agent,'sub',300,200,'subturn')].join('\n'))))
fs.writeFileSync(out,row(0,primary,'outside',999999,1))
add(primary,a);add(agent,b,'subagent');add('outside',out);add('gone',no)
const broken=path.join(home,'sessions/bad.jsonl.zst')
fs.writeFileSync(broken,'非压缩数据');add('bad',broken)
db.prepare('insert into thread_spawn_edges values(?,?,?)').run(primary,agent,'completed')
db.close()
const sample={v:1,at:origin,build:'0.177.4-c4',thread:key('thread',primary),turn:key('turn',turn),root:key('root',turn),response:key('response','a'),
 client:'official',role:'main',kind:'sample',model:'gpt-6.3-astra',effort:'persistent',tier:'default',template:'v2',input:800,cached:400,write:0,output:12,reasoning:0,total:812,cache:{schema:1,first:true,tools:{read:{calls:2,results:2,bytes:400}}}}
const bg={...sample,at:origin+2,response:key('response','bg'),kind:'background',input:13000,cached:0,total:13012,cache:{schema:1,expectedRead:12222,change:'tool_output',firstDiff:4,matchedItems:3,modelChanged:true,effortChanged:true,gapMs:8700}}
fs.writeFileSync(path.join(dir,'usage-'+d+'-'+'a'.repeat(32)+'.jsonl'),[sample,bg].map(x=>JSON.stringify(x)).join('\n'))
async function query(...args){return collect(parse(['--date',d,'--merged',...args]),stats,home)}
async function run(){
 assert.throws(()=>parse(['--from',d,'--to','2026-01-01']))
 assert.equal(parse(['--from',d,'--to',d]).since,d)
 assert.equal(parse(['--study']).mode,'history')
 assert.equal(parse(['--study','--merged']).mode,'merged')
 assert.equal(parse(['--merged','--study']).mode,'merged')
 assert.throws(()=>parse(['--native','--study']))
 assert.equal(parse(['--yesterday'],new Date('2026-01-01T12:00:00')).until,'2025-12-31')
 const data=await query('--issues','--turns','--requests','--study')
 assert.equal(data.指令增量研究.find(x=>x.类别==='工具定义')?.新增次数,1)
 assert.equal(data.统计覆盖.计数冲突,0)
 assert.equal(data.总计.请求,5);assert.equal(data.总计.输入,15128);assert.equal(data.总计.缓存读取,1200)
 assert.equal(data.统计覆盖.候选会话,5);assert.equal(data.统计覆盖.压缩文件,2);assert.equal(data.统计覆盖.不可读会话,3);assert.equal(data.统计覆盖.可读率百分比,40)
 assert.equal(data.统计覆盖.两边均有,1);assert.equal(data.统计覆盖.历史独有,3);assert.equal(data.统计覆盖.后台独有,1)
 assert.equal(data.压缩合计.请求,2);assert.equal(data.压缩后首条.输入,128);assert.equal(data.压缩后首条.压缩前总输入,900)
 assert.equal(data.额度快照[0].剩余百分比,53);assert.equal(data.工具输入估算[0].估算Token,100)
 assert.ok(data.按服务档位.some(x=>x.档位==='Fast 加速'&&x.请求===2))
 assert.equal(data.按模型.length,1);assert.equal(data.按模型[0].模型,'gpt-6.3-astra')
 assert.equal(data.按模型[0].平均每次输入,3025.6)
 assert.equal(data.按模型[0].平均每次缓存读取,240);assert.equal(data.按模型[0].平均每次输出,12)
 for(const entry of data.按推理强度){
   assert.equal(entry.平均每次输入,+(entry.输入/entry.请求).toFixed(1))
   assert.equal(entry.平均每次输出,12)
 }
 assert.ok(present(data).includes('平均缓存读取'))
 assert.equal(data.按任务.length,1);assert.equal(data.按任务[0].子代理请求,1);assert.equal(data.按主会话归集[0].请求,5)
 assert.equal(data.按会话.length,2);assert.equal(data.按轮次.length,2)
 const problem=data.缓存异常.find(x=>x.类型==='后台压缩')
 assert.ok(problem.迹象.includes('推理强度变化'))
 assert.equal(problem.首差项,4);assert.equal(problem.预估复用,12222);assert.match(problem.判断,/工具结果/);assert.equal(problem.请求间隔毫秒,8700)
 for(const id of [oldKey(primary).slice(0,12),key('thread',primary).slice(0,12)]){
  assert.equal((await query('--thread',id)).总计.请求,4)
  assert.equal((await query('--thread',id,'--history')).总计.请求,3)
  assert.equal((await query('--thread',id,'--native')).总计.请求,2)
  assert.equal((await query('--thread',id,'--family')).总计.请求,5)
 }
 assert.equal((await query('--build','c4')).总计.请求,2)
 for(const privateItem of [primary,agent,fork,secret,home])assert.ok(!(JSON.stringify(data)+present(data)).includes(privateItem))
 // 同一响应出现冲突，不能累加；完整的后台记录优先于共享历史。
 const newer={...sample,input:801,total:813}
 fs.writeFileSync(path.join(dir,'usage-'+d+'-'+'a'.repeat(32)+'.jsonl'),[newer,bg].map(x=>JSON.stringify(x)).join('\n'))
 const mismatch=await query()
 assert.equal(mismatch.统计覆盖.计数冲突,1);assert.equal(mismatch.总计.输入,15129);assert.equal(mismatch.总计.请求,5)
 fs.writeFileSync(a,'')
 const recovered=await query('--history')
 assert.equal(recovered.统计覆盖.压缩文件,2);assert.equal(recovered.总计.请求,4)
 const both=path.join(home,'sessions/both.jsonl')
 fs.writeFileSync(both,body);fs.writeFileSync(both+'.zst',zlib.zstdCompressSync(Buffer.from(body)))
 assert.equal(history.rollouts(home,{rollout_path:both}).length,2)
 console.log('双来源用量已验证：Zstandard、继承历史、旧编号、交叉去重、主子任务归集、加速、额度、压缩前后、匿名异常和坏文件。')
}
run().catch(e=>{console.error('用量合并验证失败：',e.message.slice(0,160),e.stack.split('\n')[1]);process.exitCode=1})
