'use strict'
// 仅在独立的临时归档测试。候选正文、用量及经历的时间均由本测试构造。
const path=require('node:path'),fs=require('node:fs'),assert=require('node:assert/strict')
const root=process.env.LC_RUN_ROOT,folder=path.join(root,'desktop/resources/app/compact')
const {Vault,hash}=require(path.join(folder,'vault.cjs'))
const {Projector}=require(path.join(folder,'project.cjs'))
const {plan,seal}=require(path.join(folder,'budget.cjs'))
const {protectPrefix}=require(path.join(folder,'context-input.cjs'))
const tmp=path.join(__dirname,'.tmp')
fs.mkdirSync(tmp,{recursive:true})
const dir=fs.mkdtempSync(path.join(tmp,'budget-')),db=new Vault(dir)
const renderer=()=>new Projector(db,()=>({dir:path.join(folder,'upstream'),version:'1.2.1'}))
const day=86400000
const base='已读取的目录条目与数据编号，行内容正常。'
function row(i,text,extra={}){
 return {id:'read-'+i,index:i,name:'read_file',signature:hash(text).slice(0,32),source:hash('test-'+i).slice(0,32),
   group:1,round:i+1,read:true,bytes:Buffer.byteLength(text),failed:false,text,...extra}
}
function hydrate(list){return list.map((x,i)=>({...x,key:'k'+i,seq:i,current:x.text,tokens:Math.ceil(x.bytes/4)}))}
function compare(){
 const old=Array.from({length:6},(_,i)=>row(i,base.repeat(55),{prefix:i*80000}))
 const docs=hydrate([...old,row(6,base.repeat(80))])
 const stamp=seal(docs,6)
 const anchor={rows:6,raw:688382,input:426561,seal:stamp,at:Date.now()-300}
 const q={total:690883,rows:docs,wire:2,budget:{v:1,anchor}}
 const opt={dynamicBudget:true},r=plan(q,docs,{totalTokens:965000},opt)
 assert.equal(r.estimate,429062)
 assert.equal(r.added,2501);assert.equal(r.local,690883);assert.equal(r.anchored,true)
 assert.ok(r.estimate<650000&&r.local>650000)
 assert.ok(docs[4].keptPrefix<docs[4].prefix)
 assert.equal(protectPrefix(docs,[{doc:docs[4],kind:'cut',text:'短'}],r.estimate,{protectPrefix:true,minCutBenefit:500}),false)
 assert.equal(plan(q,docs,null,{dynamicBudget:false}).estimate,q.total)
 assert.equal(plan({...q,budget:{v:1,anchor:null}},docs,{totalTokens:700000},opt).estimate,q.total)
 for(const b of [{input:0},{input:1},{rows:20},{raw:700000},{at:Date.now()+86400000},{seal:'0'.repeat(64)}]){
   assert.equal(plan({...q,budget:{v:1,anchor:{...anchor,...b}}},hydrate(q.rows),null,opt).anchored,false)
 }
 const changed=hydrate(q.rows)
 changed[0].current='另一份折叠内容';changed[0].tokens=10
 assert.equal(plan(q,changed,null,opt).anchored,false,'已发送预览发生变化时必须重新取得实测值')
}
async function scenario(id,{enable=true,short=false,sameTurn=false,early=false,mutate=false}={}){
 db.configure({mode:'classic',idleTrim:enable,dynamicBudget:true,autoUpdate:false,minTokens:980000,midTokens:980000,
   usageStats:true,resumeMinTokens:160000,resumeIdleMinutes:180,keepRounds:3})
 let p=renderer()
 const big=Array.from({length:6},(_,i)=>row(i,(i===2?'Warning: 合成诊断\n':'')+i+' '+base.repeat(550),{prefix:(early?100:136000)+i*9000}))
 const docs=[...big,row(6,base.repeat(100),{prefix:190000,failed:true}),row(7,base.repeat(100),{prefix:191000}),row(8,base.repeat(100),{prefix:192000})]
 const q={thread:id,type:'project',wire:2,budget:{v:1,anchor:null},turn:'first',group:1,round:9,window:828400,total:199000,model:'gpt-6.3-astra',rows:docs}
 const initial=await p.request(q)
 assert.equal(initial.edits.length,0)
 const previous=JSON.parse(db.state(id).last)
 previous.at-=short?60000:day
 db.set('UPDATE state SET last=? WHERE thread=?',JSON.stringify(previous),id)
 p.close();p=renderer()
 if(mutate)docs[1]=row(1,'不同的旧结果 '+base.repeat(550),{prefix:145000})
 const next={...q,turn:sameTurn?q.turn:'resumed',group:2,total:q.total+500}
 const resumed=await p.request(next)
 if(!enable||short||sameTurn||early||mutate)assert.equal(resumed.edits.length,0,'禁止重写可能仍可复用的旧前缀')
 else{
   assert.ok(resumed.receipt.idle>=3,'长间隔重开未触发有收益的旧工具整理')
   for(const x of resumed.edits){
     assert.ok(x.index!==2&&x.index<6&&x.text.includes('[shadow:cut:'))
     assert.equal(db.lookup(id,x.id,hash(docs[x.index].text)).raw,docs[x.index].text)
   }
   p.close();p=renderer()
   const again=await p.request(next)
   assert.deepEqual(again.edits,resumed.edits,'恢复后不得反复变更同一旧段')
   assert.equal(again.receipt.idle,0)
   console.log('隔离旧会话：原始估计',q.total+500,'整理后估计',resumed.receipt.estimate,'可回读段',resumed.receipt.idle)
 }
 p.close()
}
async function run(){
 compare()
 await scenario('long_idle')
 await scenario('short_idle',{short:true})
 await scenario('off_idle',{enable:false})
 await scenario('same_idle',{sameTurn:true})
 await scenario('early_idle',{early:true})
 await scenario('changed_idle',{mutate:true})
 console.log('预算与续接通过：增量校准、旧估算跨阈值、前缀与预览变动回退、同轮排除、诊断保护和原文恢复。')
}
run().catch(e=>{console.error('预算验收失败：',e.message.slice(0,161),e.stack.split('\n').find(s=>s.includes('budget-test'))?.slice(-110));process.exitCode=1}).finally(()=>db.close())
