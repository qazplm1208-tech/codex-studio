'use strict'
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
async function benchmark(root,mode='default'){
 const folder=path.join(root,'desktop/resources/app/compact')
 const {Vault,hash}=require(path.join(folder,'vault.cjs'))
 const {Projector}=require(path.join(folder,'project.cjs'))
 const tmp=path.join(__dirname,'.tmp')
 fs.mkdirSync(tmp,{recursive:true})
 const home=fs.mkdtempSync(path.join(tmp,'spans-')),db=new Vault(home)
 db.configure({mode:'hybrid',usageStats:true,autoUpdate:false,...(mode==='isolate'?{midTurn:false,ingressMinTokens:64000}:{})})
 const start=()=>new Projector(db,()=>({dir:path.join(folder,'upstream'),version:'1.2.1'}))
 let p=start()
 const make=(name,text,i,source)=>({index:i,round:i+1,group:1,signature:hash(text).slice(0,32),
  id:'sample_'+i,name,source:hash(source).slice(0,32),read:true,bytes:Buffer.byteLength(text),text,failed:false,prefix:30000})
 async function pair(label,name,a,b,extra={}){
   const thread='tool_'+label,turn='localtest'
   const rows=[make(name,a,0,label),{...make(name,b,1,label),...extra}]
   const draw=async(n,capture=true)=>{
    const data=rows.slice(0,n)
    if(capture)await p.request({type:'capture',thread,rows:[data[n-1]]})
    return p.request({wire:2,type:'project',thread,turn,rows:data,model:'gpt-6.3-astra',round:n,total:45000,window:260000,group:1})
   }
   const first=await draw(1),second=await draw(2)
   const view=second.edits.find(t=>t.index===1)?.text||b
   assert.equal(first.edits.find(t=>t.index===0)?.text,second.edits.find(t=>t.index===0)?.text,'不能改已发送前缀')
   for(const [i,raw] of [a,b].entries()){
     const saved=db.lookup(thread,rows[i].id,hash(raw))
     if(saved)assert.equal(saved.raw,raw)
   }
   const old=second.edits
   p.close();p=start()
   assert.deepEqual((await draw(2,false)).edits,old,'重开后预览不同')
   return {label,raw:Buffer.byteLength(b),bytes:Buffer.byteLength(view),view}
 }
 try{
   const data=Array.from({length:208},(_,i)=>({id:'A-'+(1100+i),status:'queued',units:19+i%9,batch:i%12}))
   const a=JSON.stringify(data)
   data[114].status='turn-ready-🐟'
   const b=JSON.stringify(data)
   const header=n=>'Script completed\nWall time '+n+'.2 seconds\nOutput:\n'
   const body=Array.from({length:280},(_,i)=>String(i+100000)+' valid row in local table').join(' ')
   const json=await pair('records','read_file',a,b)
   const log=await pair('run','exec_command',header(9)+body,header(2)+body)
   if(mode==='isolate'&&process.env.C6_COMPARE!=='1'){
    assert.ok(json.view.includes('turn-ready-🐟')&&json.view.includes('[shadow:delta:')&&json.bytes<json.raw/4)
    assert.ok(log.view.startsWith(header(2))&&log.view.includes('[shadow:repeat:')&&log.bytes<log.raw/4)
    const combined=await pair('combined','exec_command',header(104)+a,header(2)+b)
    assert.ok(combined.view.startsWith(header(2))&&combined.view.includes('turn-ready-🐟')&&combined.view.includes('[shadow:delta:'))
    assert.ok(combined.bytes<combined.raw/4&&combined.view.includes('相对 Output: 后正文'))
    const diffSource=await pair('different','read_file',a,b,{source:'0'.repeat(32)})
    assert.equal(diffSource.view,b)
    const failed=await pair('failed','exec_command',header(9)+body,header(2)+body,{failed:true})
    assert.equal(failed.view,header(2)+body)
    const err=await pair('alert','read_file','Warning: '+a,'Warning: '+b)
    assert.ok(err.view.includes('Warning:')&&err.view.includes('turn-ready-🐟'))
    const partial=await pair('private','read_file',a,'Process running with session 191\n'+b)
    assert.equal(partial.view,'Process running with session 191\n'+b)
   }
   return [json,log]
 }finally{p.close();db.close()}
}
module.exports={benchmark}
if(require.main===module)(async()=>{
 const data=await benchmark(process.env.LC_RUN_ROOT,'isolate')
 console.log('精简投影通过：同源单行变更、执行头变化、跨源隔离、错误保护、旧版回读和重开。',data.map(v=>v.raw+'→'+v.bytes+' 字节').join('，'))
})().catch(e=>{console.error('文本增量失败',e.message.slice(0,175),e.stack.split('\n').find(s=>s.includes('tool-compact'))?.slice(-83));process.exitCode=1})
