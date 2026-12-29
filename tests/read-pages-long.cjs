'use strict'
// 128 页连续翻阅，中途重启归档服务。除重开后的第一帧外，旧页只送元数据。
// 只测旧预览不变、交给模型的新增正文与回读；这里没有服务器缓存用量。
const {Lab,sha}=require('./rust-archive-kit.cjs')
const assert=require('node:assert/strict')
const lines=Array.from({length:7000},(_,i)=>'row '+i+' | check '+(i*1261)+' | 窗口内连续阅读 | test fixture 🔸 '+'ABCDEFGHIJKLMNOPQRSTUVWXYZ12345')
const set=Array.from({length:128},(_,i)=>{
 const text=lines.slice(i*50,i*50+100).join('\n')
 return {id:'long_page_'+i,index:i,group:1,round:i+1,name:'exec',read:true,verified:true,text,source:sha('read'+i).slice(0,32),signature:sha(text).slice(0,32),bytes:Buffer.byteLength(text),prefix:13000+i*2300}
})
async function test(on){
 const p=new Lab('c22-long')
 const seen=[],times=[],thread='long_qa'
 const metadata=set.map(({text,...r})=>r)
 let sent=0,source=0,checks=0,links=0
 const recalls=[]
 try{
  p.configure({mode:'hybrid',midTurn:false,deduplicate:true,earlyPreview:true,studioRevisions:{B17:true,B24:on}})
  for(const r of set){
    const i=r.index
    if(i===64)await p.close()
    const previous=i===64?set.slice(0,i):metadata.slice(0,i)
    const start=performance.now()
    const v=await p.request({type:'project',wire:2,thread,turn:'same',model:'synthetic',group:1,round:i+1,total:r.prefix+2300,
      window:860000,budget:{v:1,anchor:null},rows:[...previous,{...r,inline:true}]})
    times.push(performance.now()-start)
    assert.ok(Array.isArray(v.edits),'未能返回结果 '+i)
    const data=set.slice(0,i+1).map(x=>x.text)
    for(const e of v.edits)data[e.index]=e.text
    for(let k=0;k<i;k++){assert.ok(seen[k]===data[k],'已有前缀被重新投影：'+k);checks++}
    if(data[i]!==r.text){recalls.push(i);links+=(data[i].match(/overlap:[a-f0-9]+#L/g)||[]).length}
    seen.push(data[i])
    source+=r.bytes;sent+=Buffer.byteLength(data[i])
    if(i===64)assert.ok(v.edits.some(e=>e.index<64),'重开时应继续使用已有的预览')
  }
  for(const idx of recalls){
    const fetched=await p.raw(thread,set[idx].id)
    assert.equal(sha(fetched),sha(set[idx].text))
  }
  const disk=p.query(db=>db.prepare('SELECT sum(length(payload)) AS n FROM archive').get().n)
  const sorted=times.slice().sort((a,b)=>a-b)
  return {count:set.length,source,sent,checks,links,reads:recalls.length,payload:disk,ms:+times.reduce((a,b)=>a+b,0).toFixed(1),p50:+sorted[64].toFixed(2),p95:+sorted[121].toFixed(2)}
 }finally{await p.dispose()}
}
;(async()=>{
 const off=await test(false),on=await test(true)
 console.log('长历史翻页与中途重开',JSON.stringify({off,on}))
 assert.equal(on.checks,8128)
 assert.equal(on.source,off.source)
 assert.equal(off.links,0)
 assert.ok(on.sent<off.sent&&on.links>50)
 assert.equal(on.reads,127)
})().catch(e=>{console.error(e.stack.slice(0,420));process.exitCode=1})
