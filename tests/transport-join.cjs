'use strict'
// 与正式应用相同的两条原件路径：小块随请求投影，大块和原生截短块单独提交原件。
const {play,output}=require('./read-wire-kit.cjs')
const {connection,Lab}=require('./rust-archive-kit.cjs')
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path')
const variant=process.argv.includes('--custom')?'custom':'official'
const name='read_file'
const doc=(k,n)=>Array.from({length:n},(_,i)=>'BATCH_'+k+'_'+i+' 中文示例行：keep-line-'+(k*732+i)).join('\n')
const small=doc(1,128),middle=doc(2,1310),big=doc(3,2420)
const rows=[small,small,middle,big]
const size=Buffer.byteLength
assert.ok(size(small)<12000&&size(middle)>48000&&size(middle)<=65536&&size(big)>65536)
const spec={type:'function',name,description:'固定测试返回',inputSchema:{type:'object',properties:{part:{type:'integer'}},required:['part'],additionalProperties:false},deferLoading:false}
async function run(){
 const trace=[]
 // 这里的 read_file 是客户端构造的合成工具，专测旧版投影；B17 的真实操作对照在 compact-semantics 中。
 const state=await play({variant,prefs:{studioRevisions:{B17:false}},dynamicTools:[spec],answer(q,b){
   if(q.params?.tool!==name)return false
   const n=q.params.arguments.part
   return b.answer(q.id,{success:true,contentItems:[{type:'inputText',text:rows[n]}]})
 }},(p,n)=>{
   if(n>1)trace.push(output(p))
   if(n<=rows.length)return {name,args:{part:n-1}}
 })
 assert.equal(trace.length,4)
 assert.equal(trace[0],small)
 assert.ok(trace[1].includes('[shadow:repeat:'))
 const log=path.join(state.folder,'live-compact/usage-v1')
 const events=fs.readdirSync(log).filter(n=>n.endsWith('.jsonl')).flatMap(n=>fs.readFileSync(path.join(log,n),'utf8').trim().split(/\r?\n/).map(JSON.parse))
 events.sort((a,b)=>a.input-b.input)
 assert.equal(events.length,5)
 const joined=events.slice(1).map(r=>r.cache?.budget?.joinedBytes)
 assert.deepEqual(joined.slice(0,2),[size(small),size(small)],'小块原件被传输了两次')
 assert.ok(joined[2]===0||joined[2]===size(middle),'中段应由原生截断结果决定是否合并')
 assert.equal(joined[3],0,'超过同传上限的大块应走原件通道')
 const channel=connection(state.ctl.exe,state.ctl.home)
 try{
    for(const n of [1,2,3]){
       const ref=/\[shadow:([^\]]+)\]/.exec(trace[n])?.[1]
       assert.ok(ref,'没有可回读的预览：'+n+'，发出字节 '+size(trace[n]))
       const text=await Lab.prototype.raw.call({request:v=>channel.send(v)},state.thread,ref)
       assert.equal(size(text),size(rows[n]),'回读原件长度不对')
       assert.equal(text,rows[n])
    }
 }finally{await channel.stop()}
 console.log('原文与同传核验通过',JSON.stringify({variant,received:rows.map(v=>size(v)),joined,visible:trace.map(v=>size(v))}))
}
run().catch(e=>{console.error('原件通道失败：',e.message.slice(0,240),e.stack.split('\n').filter(s=>s.includes('transport-join')).join('\n').slice(0,220));process.exitCode=1})
