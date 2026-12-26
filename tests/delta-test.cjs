'use strict'
const assert=require('node:assert/strict')
const {Lab,sha:hash}=require('./rust-archive-kit.cjs')
const p=new Lab('delta')
p.configure({mode:'hybrid',usageStats:true,midTurn:false,ingressMinTokens:64000})
const source='4'.repeat(32),thread='checkpointDelta'
const rows=Array.from({length:2000},(_,i)=>'行号 '+(i+1)+'：测试历史增量、文件变化校验和中文标记 🐟')
const before=rows.join('\n')
const after=rows.slice()
after.splice(1560,2)
after.splice(1234,5,...Array.from({length:5},(_,i)=>'替换行 '+i))
after.splice(22,0,'新增甲','新增乙','新增丙')
const fresh=after.join('\n')
const again=fresh.replace('新增甲','新增甲再次调整')
function row(id,text,round,overrides={}){
 return {name:'read_file',read:true,group:1,round,index:round-1,id,source,text,bytes:Buffer.byteLength(text),failed:false,prefix:20000,digest:hash(text),signature:hash(text).slice(0,32),...overrides}
}
const a=row('a',before,1),b=row('b',fresh,2),c=row('c',again,3)
async function send(rows,mark=true){
 if(mark)await p.request({type:'capture',thread,rows:rows.slice(-1)})
 return p.request({type:'project',wire:2,thread,turn:'test',group:1,round:rows.length,total:300000,model:'gpt-6.3-astra',window:900000,rows})
}
// diff 的 500 批随机往返另由 archive-rs/src/delta.rs 单元测试覆盖。
// 这里通过真正的发布程序检验不可构建增量时的安全回退。
async function run(){
 const wrong=[
   {source:'0'.repeat(32)},{failed:true},{name:'write_file',read:false},{id:'a'},
   row('b','Process exited with code 1\n'+fresh,2),
   row('b','全面替换为不相关行\n'.repeat(2000),2)
 ]
 const misses=wrong.map(changes=>({row:{...b,...changes}}))
 misses.push({row:b,missing:true},{row:b,shortened:true})
 for(const [index,v] of misses.entries()){
   const other='delta-protect-'+index
   if(!v.missing)await p.request({type:'capture',thread:other,rows:[v.shortened?{...b,text:b.text.slice(0,260)+'额外原文'+b.text.slice(260)}:v.row]})
   const reply=await p.request({type:'project',thread:other,turn:'temp',wire:2,group:1,round:2,total:300000,model:'gpt-6.3-astra',window:900000,rows:[a,v.row]})
   assert.ok(!reply.edits?.some(r=>r.text.includes('[shadow:delta:')),'受保护或无完整来源的正文生成了差异：'+index)
 }
 assert.equal((await send([a])).edits.length,0)
 const two=await send([a,b])
 const change=two.edits.find(e=>e.id==='b')
 assert.ok(change&&change.text.includes('[shadow:delta:'))
 assert.ok(change.text.includes('新增 3 行，删除 2 行，替换 5 行'))
 for(const word of ['新增甲','新增乙','新增丙','替换行 0','替换行 4'])assert.ok(change.text.includes(word))
 assert.equal(two.edits.some(v=>v.id==='a'),false)
 const three=await send([a,b,c])
 assert.equal(three.edits.find(e=>e.id==='b').text,change.text)
 assert.ok(three.edits.find(e=>e.id==='c').text.includes('新增甲再次调整'))
 for(const z of [a,b,c]){
   const v=p.list(thread).find(r=>r.callId===z.id)
   assert.ok(v)
   assert.equal(await p.raw(thread,v.ref),z.text)
   assert.ok(p.tool(thread,{action:'read',target:v.ref,offset:1,limit:1}).text.includes('行号 1'))
 }
 await p.close()
 const replay=await send([a,b,c],false)
 assert.deepEqual(replay.edits,three.edits)
 console.log('行级增量通过：2,000 行，新增 3、删除 2、替换 5，前后均可回读。字节数',b.bytes,'→',Buffer.byteLength(change.text),'；异常输入均未生成同源差异。')
}
run().catch(e=>{console.error('增量验证未通过：',e.message.slice(0,125),e.stack.split('\n')[1]);process.exitCode=1}).finally(()=>p.close())
