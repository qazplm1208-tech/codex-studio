'use strict'
// 只调整合成数据库的观察时间。实际计算、写入、回读和重开均由发行版归档程序处理。
const assert=require('node:assert/strict')
const {Lab,root,sha}=require('./rust-archive-kit.cjs')
const minute=60000
const scope=['a'.repeat(32),'at_test_catalog']
function fixture(thread,agent=false){
 const rows=[]
 function add(i,prefix,size,opts={}){
  const text='模拟原文 '+i+' '+String(i).padStart(4,'0').repeat(size/4)
  rows.push({id:'read-'+i,index:i,bytes:Buffer.byteLength(text),text,read:true,name:'read_file',group:1,round:i+1,
    prefix,source:sha('source-'+i).slice(0,32),signature:sha(text).slice(0,32),...opts})
 }
 // 48 段较早的稀疏结果会占满旧版 40 段名额；真正有收益的是末端连续读取。
 for(let i=0;i<48;i++)add(i,5000+4000*i,7000)
 add(48,211000,7600)
 for(let i=49;i<55;i++)add(i,517000+(i-49)*11000,42000)
 add(55,583000,7000,{failed:true})
 add(56,585000,7100,{read:false})
 add(57,587000,7200)
 add(58,589000,7300)
 add(59,591000,7400)
 return {type:'project',wire:2,thread,turn:'旧任务',group:1,round:60,window:870000,
   model:'gpt-6.3-astra',provider:'openai',agent,total:594000,budget:{v:1,anchor:{resumeScope:scope}},rows}
}
function alter(db,thread,age){
 const off=db.status(thread).last
 assert.ok(off.at>0)
 off.at=Date.now()-age*minute
 db.query(sql=>sql.prepare('UPDATE state SET last=? WHERE thread=?').run(JSON.stringify(off),thread))
}
async function runCase(name,opt={},source=root){
 const db=new Lab('resume-'+name,source)
 try{
  const q=fixture('case_'+name,!!opt.agent)
  const setup={mode:'classic',deduplicate:false,midTurn:false,keepRounds:3,minTokens:980000,midTokens:980000,
     dynamicBudget:true,cacheFirst:true,resumeIdleMinutes:180,resumeMinTokens:160000,usageStats:true,subagentTools:true}
  if(!opt.defaults)setup.idleTrim=!opt.disabled
  if(opt.before)opt.before(q)
  if(opt.threshold)setup.resumeMinTokens=800000
  db.configure(setup)
  if(opt.agent){
    // 只标注 49 至 59 为子线程自己读到的内容；其他段是继承的历史。
    for(let i=49;i<60;i++)q.rows[i].inline=true
  }
  const initial=await db.request(q)
  assert.equal(initial.edits.length,0)
  for(const row of q.rows)delete row.inline
  alter(db,q.thread,opt.age??395)
  if(!opt.agent||opt.evict)await db.close()
  const next={...q,turn:'新任务',group:2,total:q.total+800}
  if(opt.mutate)opt.mutate(next)
  const result=await db.request(next)
  if(opt.skip){
    assert.equal(result.edits?.length||0,0,'该保留原样：'+name)
    assert.equal(result.receipt?.idleBytes??0,0)
    return {bytes:0,sections:0}
  }
  const bytes=result.edits.reduce((sum,item)=>sum+q.rows[item.index].bytes-Buffer.byteLength(item.text),0)
  if(!opt.old){
    assert.equal(result.receipt.resumeMinutes,395)
    assert.equal(result.receipt.idleBytes,bytes)
    assert.equal(result.receipt.idle,result.edits.length)
    assert.ok(result.edits.length>=4,'尾段选择失效：'+name)
    assert.ok(result.edits.every(x=>x.index>=49&&x.index<55&&x.text.includes('[shadow:cut:')))
    for(const item of result.edits)assert.equal(await db.raw(q.thread,item.id),q.rows[item.index].text)
    await db.close()
    const again=await db.request(next)
    assert.deepEqual(again.edits,result.edits,'重开必须稳定沿用已核验的预览')
    assert.equal(again.receipt.idleBytes,0,'不能重复计入同一笔缩短')
  }
  return {bytes,sections:result.edits.length}
 }finally{await db.close()}
}
async function run(){
 const current=await runCase('current')
 const defaults=await runCase('defaults',{defaults:true})
 assert.deepEqual(defaults,current)
 const agent=await runCase('agent',{agent:true})
 const cases={
  off:{disabled:true},below:{threshold:true},short:{age:179},future:{age:-15},evicted:{agent:true,evict:true},
  turn:{mutate:q=>q.turn='旧任务'},group:{mutate:q=>q.group=1},
  window:{mutate:q=>q.window=890000},model:{mutate:q=>q.model='gpt-6.2-sol'},
  provider:{mutate:q=>q.provider='custom'},host:{mutate:q=>q.host='localhost'},
  prompt:{mutate:q=>q.budget={v:1,anchor:{resumeScope:['b'.repeat(32),scope[1]]}}},
  source:{mutate:q=>q.rows[5].source='b'.repeat(32)},
  noGain:{mutate:q=>q.total=830000},
  changed:{mutate:q=>{const first=q.rows[0];first.text=first.text.slice(0,-1)+'Z';first.signature=sha(first.text).slice(0,32)}},
  renamed:{mutate:q=>q.rows[3].name='exec_command'},
  flagged:{mutate:q=>q.rows[50].failed=true},
  noOrigin:{before:q=>q.rows.forEach(r=>r.source='')},
  noPrefix:{before:q=>q.rows.forEach(r=>delete r.prefix)},
  noHistory:{before:q=>q.rows.forEach(r=>r.group=0)},
  noWindow:{before:q=>delete q.window},
  protected:{before:q=>q.rows.forEach(r=>r.failed=true)},
 }
 for(const [name,opts] of Object.entries(cases))await runCase(name,{...opts,skip:true})
 let previous
 if(process.env.STUDIO_C10_ROOT){
   previous=await runCase('previous',{old:true},process.env.STUDIO_C10_ROOT)
   assert.ok(previous.bytes<current.bytes,'新策略没有找到旧版遗漏的尾部读段')
 }
 console.log('长间隔回放',JSON.stringify({previous,current,agent,protectedCases:Object.keys(cases).length}))
}
run().catch(e=>{console.error('长间隔恢复验收失败：',e.message.slice(0,168),e.stack.split('\n').find(x=>x.includes('resume-policy'))?.slice(-124));process.exitCode=1})
