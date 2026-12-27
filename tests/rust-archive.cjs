'use strict'
// 全部测试使用临时历史和模拟工具。提供 LC_PREVIOUS_ROOT 时额外核对 c7 的双向读写。
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const {connection,root,program,sha,makeTrial}=require('./rust-archive-kit.cjs')
const {DatabaseSync}=require('node:sqlite')
const exe=path.join(root,program),test=makeTrial('rust-archive'),home=path.join(test,'live-compact')
const oldRoot=process.env.LC_PREVIOUS_ROOT
const previous=oldRoot?require(path.join(oldRoot,'desktop/resources/app/compact/vault.cjs')):null
// 固定包含 e432 分段的合成编号，防止将 UUID 中间段误判为错误码并跳过去重。
const privateMarker='LOCAL_FIXED_12b82728-e432-48dd-9876-1b2cea203231'
const start=()=>connection(exe,home)
const wire=(index,id,text,source='same',opts={})=>({index,id,text,name:'read_file',bytes:Buffer.byteLength(text),source:sha(source).slice(0,32),
 group:1,round:index+1,read:true,prefix:40000+index*4000,signature:sha(text).slice(0,32),...opts})
const omit=({text,...v})=>v
function job(thread,rows,extra={}){
 return {type:'project',wire:2,thread,rows,turn:'turn1',group:1,round:rows.length,
  window:828400,model:'gpt-6.3-astra',provider:'openai',total:54000,budget:{v:1,anchor:null},...extra}
}
const text=Array.from({length:90},(_,i)=>i+' · 缓存演示 '+privateMarker+' '+i*i).join('\n')
const first=wire(0,'one',text),second=wire(1,'two',text)
const changed=wire(2,'three',text.replace('45 · 缓存演示','45 · 本次变化📚'))
const previousData='由历史兼容样本创建：'+text
let server
const call=q=>server.send(q)
const take=async(thread,row)=>call({type:'capture',thread,turn:'turn1',rows:[{id:row.id,text:row.text}]})
const archive=async(thread,action,extra={})=>{
 const r=await call({type:'archive',thread,arguments:{action,...extra}})
 if(!r.success)throw Error('归档操作失败 '+String(r.archive).slice(0,98))
 return JSON.parse(r.archive.slice(r.archive.indexOf('\n')+1))
}
async function testAll(){
 if(previous){
  const db=new previous.Vault(home)
  try{
   db.ensure('legacy')
   db.atomic(()=>db.write('legacy',{id:'c7_demo',name:'read_file',text:previousData,raw:previousData,digest:sha(previousData)},'ingress','前版摘要','ingress:abc123'))
  }finally{db.close()}
 }
 server=start()
 const health=await call({type:'health'})
 assert.ok(health.native&&health.protocol===2)
 if(previous)assert.ok((await archive('legacy','read',{target:'ingress:abc123#L1'})).text.includes('由历史兼容样本'))
 const thread='budget-v8'
 await take(thread,first)
 const initial=await call(job(thread,[first]))
 assert.deepEqual(initial.edits,[])
 assert.equal(initial.receipt.anchored,false)
 assert.equal(initial.receipt.seal,sha('[]'))
 const anchor={rows:1,seal:initial.receipt.seal,input:34567,raw:54000,at:Date.now()}
 await take(thread,second)
 const repeated=await call(job(thread,[omit(first),second],{total:56820,budget:{v:1,anchor}}))
 assert.equal(repeated.edits.length,1)
 assert.equal(repeated.edits[0].id,'two')
 assert.ok(repeated.edits[0].text.includes('[shadow:repeat:'))
 assert.equal(repeated.receipt.anchored,true)
 assert.equal(repeated.receipt.estimate,34567+2820-Math.ceil(second.bytes/4)+Math.ceil(Buffer.byteLength(repeated.edits[0].text)/4))
 assert.equal((await call({type:'status',thread})).last.wire.reused,first.bytes)
 await take(thread,changed)
 const delta=await call(job(thread,[omit(first),omit(second),changed]))
 assert.equal(delta.edits.length,2)
 assert.equal(delta.edits[0].text,repeated.edits[0].text)
 assert.ok(delta.edits[1].text.includes('本次变化📚')&&delta.edits[1].text.includes('[shadow:delta:'))
 const list=(await archive(thread,'list')).items
 const entry=list.find(r=>r.callId==='three')
 assert.equal(entry.kind,'delta')
 assert.ok((await archive(thread,'read',{target:entry.ref+'#L46-L46'})).text.includes('本次变化📚'))
 assert.deepEqual((await archive(thread,'find',{query:'本次变化'})).matches.map(x=>x.line),[46])
 assert.ok((await archive(thread,'help')).read.includes('nextColumn'))
 await assert.rejects(archive('other','read',{target:entry.ref}))
 await call({type:'control',thread,kind:'pause'})
 assert.equal((await call({type:'status',thread})).paused,true)
 assert.deepEqual(await call(job(thread,[first,second,changed])),{})
 await call({type:'control',thread,kind:'resume'})
 const reloaded=await call(job(thread,[first,second,changed]))
 assert.deepEqual(reloaded.edits,delta.edits)
 const miss=await call(job('new',[omit(first),second]))
 assert.deepEqual(miss,{need:[0]})
 assert.equal((await call({type:'list',thread:'new'})).length,0)
 const source=JSON.stringify(Array.from({length:320},(_,i)=>({id:i,text:'位置占位',tag:155})))
 const change=source.replace('"id":130','"id":130,"changed":"📗"')
 const single=[wire(0,'single-a',source),wire(1,'single-b',change)]
 for(const [n,d]of single.entries()){
  await take('single',d)
  const response=await call(job('single',single.slice(0,n+1)))
  if(n)assert.ok(response.edits[0].text.includes('单段变更')&&response.edits[0].text.includes('📗'))
 }
 const receipt=n=>'Script completed\nWall time '+n+'.3 seconds\nOutput:\n'
 const output='valid indicator 314.1592 '.repeat(450)
 const bodyRows=[wire(0,'old',receipt(8)+output),wire(1,'fresh',receipt(2)+output)]
 await call(job('status',bodyRows.slice(0,1)))
 await take('status',bodyRows[1])
 const same=await call(job('status',bodyRows))
 assert.ok(same.edits[0].text.startsWith(receipt(2))&&same.edits[0].text.includes('[shadow:repeat:'))
 const stem='中文内容🍊abc'.repeat(12000)
 const long=wire(0,'large',stem)
 await take('large',long)
 const big=await call(job('large',[long]))
 assert.ok(big.edits[0].text.includes('[shadow:ingress:'))
 let bytes='',offset=1,column=1
 for(let i=0;i<40;i++){
  const page=await archive('large','read',{target:'large',offset,column})
  bytes+=page.text.replace(/^L1  /,'')
  if(!page.nextOffset)break
  offset=page.nextOffset;column=page.nextColumn
 }
 assert.equal(bytes,stem)
 for(const [key,series] of Object.entries({
  failure:[{failed:true}],write:[{name:'apply_patch'}],approval:[{marker:'Waiting for approval'}],running:[{marker:'Process running with session 1'}]
 })){
  for(const item of series){
   const d=wire(0,'p',(item.marker||'')+'\n'+stem,'synthetic',item)
   await take(key,d);assert.equal((await call(job(key,[d]))).edits?.length||0,0)
  }
 }
 await call({type:'configure',options:{mode:'penro',ingressMinTokens:64000,keepRounds:1}})
 const stage=[wire(0,'sa',text),wire(1,'sb',text+'b'),wire(2,'sc',text+'c'),wire(3,'sd',text+'d','other',{group:2})]
 const stageResult=await call(job('folding',stage,{turn:'turn2',total:275000,window:280000,group:2}))
 assert.ok(stageResult.notice?.includes('<live_compact_notice>'))
 const members=JSON.parse(stageResult.notice.match(/ids 为 (\[[^\]]+\])/)[1])
 assert.equal(members.length,3)
 await assert.rejects(archive('folding','fold',{ids:members.slice().reverse(),summary:'不允许顺序变化'}))
 const folded=await archive('folding','fold',{ids:members,summary:'第一阶段完成，保留原始记录'})
 assert.ok(folded.saved>0)
  const memory=await archive('folding','notes',{query:'第一阶段完成',category:'result'})
  assert.equal(memory.total,1)
  assert.equal(memory.items[0].fold,folded.ref)
  assert.equal(memory.items[0].summary,'第一阶段完成，保留原始记录')
  assert.ok(!JSON.stringify(memory).includes(privateMarker),'按需检索不应直接展开阶段原文')
 assert.equal((await archive('folding','read',{target:folded.ref+':catalog'})).summary,'第一阶段完成，保留原始记录')
 assert.ok((await archive('folding','read',{target:folded.ref})).text.includes(privateMarker))
 await assert.rejects(archive('folding','fold',{ids:members,summary:'不能重复折叠'}))
 const replay=await call(job('folding',stage,{turn:'turn2',total:275000,window:280000,group:2}))
 assert.equal(replay.edits.length,3)
 assert.ok(replay.edits[0].text.includes('第一阶段完成'))
 await call({type:'configure',options:{mode:'hybrid'}})
 // 模拟外部写入不完整，必须拒绝之前验证过的内存预览，并且可在原件恢复后继续。
 await call(job(thread,[first,second,changed]))
 const sqlite=new DatabaseSync(path.join(home,'history.sqlite'))
 try{
  const old=sqlite.prepare('select payload from archive where thread=? and ref=?').get(thread,entry.ref).payload
  const replace=sqlite.prepare('update archive set payload=? where thread=? and ref=?')
  replace.run(old.slice(0,7),thread,entry.ref)
  await assert.rejects(archive(thread,'read',{target:entry.ref}))
  assert.deepEqual(await call(job(thread,[first,second,changed])),{})
  replace.run(old,thread,entry.ref)
  assert.deepEqual((await call(job(thread,[first,second,changed]))).edits,delta.edits)
  assert.equal(sqlite.prepare('pragma quick_check').get().quick_check,'ok')
  assert.ok(sqlite.prepare('select sum(projections) n from local_usage_v1').get().n>5)
 }finally{sqlite.close()}
 await server.stop()
 server=start()
 assert.deepEqual(await call(job(thread,[omit(first),omit(second),omit(changed)])),{need:[0,1,2]})
 assert.deepEqual((await call(job(thread,[first,second,changed]))).edits,delta.edits)
 if(previous){
  const old=new previous.Vault(home)
  try{
   assert.equal(old.lookup(thread,'three',sha(changed.text)).raw,changed.text)
   assert.equal(old.read('folding',{target:folded.ref+':catalog'}).summary,'第一阶段完成，保留原始记录')
  }finally{old.close()}
  console.log('归档跨版通过：c7 提供历史，Rust 读回并追加，c7 可读取新原文和折叠摘要。')
 }
 await server.stop();server=null
 console.log('Rust 归档通过：握手、增量预算、缺项补交、去重与差异、异常保护、长行续读、连续折叠、隔离、原件异常恢复及跨进程复用。')
}
testAll().catch(e=>{
 console.error('Rust 归档验收失败：',e.name,String(e.message).split('\n')[0].slice(0,88),e.stack.split('\n').find(s=>s.includes('rust-archive.cjs'))?.slice(-88))
 if(server)server.child.kill()
 process.exitCode=1
})
