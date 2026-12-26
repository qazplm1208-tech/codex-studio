'use strict'
const {performance}=require('node:perf_hooks'),assert=require('node:assert/strict')
const {Lab,sha:hash}=require('./rust-archive-kit.cjs')
const p=new Lab('bench')
p.configure({mode:'hybrid',usageStats:true})
function makeRow(i){
 const text=Array.from({length:35},(_,k)=>'R'+i+'  第 '+k+' 行文件读取内容 路径编号'+i+' value '+(k*i)+', additional message #'+k+'\n').join('')
 return {index:i,round:i+1,group:1,prefix:30000+800*i,id:'call-'+i,name:'exec',read:true,text,signature:hash(text).slice(0,32),bytes:Buffer.byteLength(text)}
}
async function go(){
 for(const count of [120,840]){
  const rows=Array.from({length:count},(_,i)=>makeRow(i))
  const q={type:'project',wire:2,provider:'openai',model:'gpt-6.3-astra',turn:'t',thread:'long-'+count,group:1,round:count,total:count*900+30000,window:1000000}
  const bytes=Buffer.byteLength(JSON.stringify(rows)),start=performance.now()
  const cold=await p.request({...q,rows})
  const coldMs=performance.now()-start
  assert.ok(!cold.need)
  const sliced=rows.slice(0,-1).map(({text,...other})=>other)
  const warm=[]
  let edits=0
  for(let i=0;i<8;i++){
    const last=makeRow(count+i)
    await p.request({type:'capture',thread:q.thread,rows:[last]})
    const batch=[...sliced,(({text,...other})=>other)(rows.at(-1)),last]
    const t=performance.now()
    const r=await p.request({...q,round:count+i+1,rows:batch})
    warm.push(+(performance.now()-t).toFixed(1))
    assert.ok(!r.need,'请求重复缺项')
    edits+=r.edits.length
    const {text,...ref}=rows.at(-1);sliced.push(ref);rows.push(last)
  }
  const output=p.status(q.thread).last
  assert.ok(output.wire.reused>output.wire.loaded*80,'长历史重复传输了过多正文')
  console.log(JSON.stringify({输入条数:count,已处理UTF8字节:bytes,首次毫秒:Math.round(coldMs),后续毫秒:warm,最后传输:output.wire,重复替换:edits}))
 }
}
go().catch(e=>{console.log('压力测试失败',e.message.slice(0,130),e.detail?.slice(0,90));process.exitCode=1}).finally(()=>p.close())
