'use strict'
// 读取相同的合成工具历史，交替发出重复片段和全新片段。协议、写库与回读都在真实进程运行。
const {Lab,sha,root}=require('./rust-archive-kit.cjs')
const assert=require('node:assert/strict'),path=require('node:path'),cp=require('node:child_process'),fs=require('node:fs')
const old=process.env.STUDIO_C8_ROOT
assert.ok(old&&path.isAbsolute(old),'请用 STUDIO_C8_ROOT 指定原始 c8 载荷')
const short=process.argv.includes('--short')
const manifest=path.join(root,'desktop/resources/app/package.json')
const current=fs.existsSync(manifest)&&/^0\.177\.4-(c[1-9]\d*)$/.exec(require(manifest).version)?.[1]||'current'
const make=(text,i)=>({id:'read_'+i,index:i,group:1,round:i+1,name:'read_file',read:true,failed:false,
     signature:sha(text).slice(0,32),source:sha('query_'+i).slice(0,32),bytes:Buffer.byteLength(text),text})
function body(i){
 return Array.from({length:72},(_,k)=>k===30?'warning: #'+i+' 必须保留的提示':
   'L'+(k+1)+' fn sample_'+i+'_'+k+'() { return value('+(i*43+k*129)+'); }').join('\n')
}
function sample(pid){
 assert.ok(Number.isInteger(pid)&&pid>0)
 const code='$p=Get-Process -Id '+pid+';[pscustomobject]@{peak=[math]::Round($p.PeakWorkingSet64/1MB,1);private=[math]::Round($p.PrivateMemorySize64/1MB,1);cpu=[math]::Round($p.CPU*1000)}|ConvertTo-Json -Compress'
 const r=cp.spawnSync(path.join(process.env.SystemRoot,'System32/WindowsPowerShell/v1.0/powershell.exe'),['-NoProfile','-NonInteractive','-Command',code],{timeout:15000,encoding:'utf8',windowsHide:true})
 assert.equal(r.status,0)
 return JSON.parse(r.stdout)
}
const quantile=(a,q)=>a.slice().sort((x,y)=>x-y)[Math.ceil(q*a.length)-1]
const raw=Array.from({length:272},(_,i)=>make(body(i),i))
const metadata=raw.map(({text,...r})=>r)
function verify(shortened,expected){
 const lines=[],seen=new Set()
 for(const line of shortened.split('\n').slice(1)){
   const m=line.match(/^\[L(\d+)–L(\d+) = read_(\d+):L(\d+)–L(\d+)\]$/)
   if(!m){lines.push(line);continue}
   assert.equal(+m[1],lines.length+1)
   const old=raw[+m[3]].text.split('\n').slice(+m[4]-1,+m[5])
   assert.equal(old.length,+m[2]-m[1]+1)
   assert.ok(!old.some(s=>s.includes('warning:')))
   lines.push(...old)
   seen.add(m[3])
 }
 assert.ok(seen.size>=1)
 assert.equal(lines.join('\n'),expected,'按引用展开后的正文不一致')
}
async function trial(modern,join,loops=short?22:80){
 const key=(modern?current:'c8')+(join?'-joined':'')
 const p=new Lab(key+'-overlap',modern?root:old)
 const thread='cost',turn='turn'
 const msg={type:'project',thread,turn,wire:2,round:raw.length+1,group:1,total:328000,
   model:'gpt-6.3-astra',provider:'openai',window:840000,budget:{v:1,anchor:null}}
 try{
    p.configure({mode:'hybrid',midTurn:false,usageStats:false,incrementalDiff:false})
    const base=await p.request({...msg,rows:raw})
    assert.deepEqual(base.edits,[])
    const start=sample(p.proc.child.pid)
    const ms=[],cases=[]
    let shots=0,before=0,after=0
    for(let n=0;n<loops;n++){
       const reuse=n%2===0,prior=(n*71+17)%raw.length
       const text=reuse?raw[prior].text.replace('L19 fn','L19 变化_'+n+' fn'):body(600+n)
       const item={...make(text,raw.length+n),index:raw.length,round:msg.round}
       if(join)item.inline=true
       const then=performance.now()
       if(!join)await p.request({type:'capture',thread,turn,rows:[item]})
       const r=await p.request({...msg,rows:[...metadata,item]})
       ms.push(performance.now()-then)
       assert.equal(r.need,undefined)
       assert.ok(Array.isArray(r.edits))
       assert.ok(r.edits.every(change=>change.id===item.id),'基线不应被自动改写')
       if(join)assert.equal(r.receipt.joinedBytes,item.bytes)
       const value=r.edits[0]?.text||text
       if(!reuse)assert.equal(value,text,'新内容不应误判为重复')
       if(modern&&reuse){
          assert.ok(value.includes('变化_'+n)&&value.includes('warning: #'+prior+' 必须保留的提示'))
          verify(value,text)
       }
       if(value!==text){shots++;cases.push([item.id,text])}
       before+=item.bytes;after+=Buffer.byteLength(value)
    }
    const end=sample(p.proc.child.pid)
    for(const [id,text] of cases)assert.equal(await p.raw(thread,id),text)
    const round=n=>Math.round(n*100)/100
    return {key,loops,shots,before,after,p50:round(quantile(ms,.5)),p95:round(quantile(ms,.95)),
       cpuMs:end.cpu-start.cpu,peakMiB:end.peak,privateMiB:end.private}
 }finally{await p.close()}
}
async function main(){
 const report=[]
 for(let i=0;i<(short?1:3);i++){
    const sequence=i%2===0?[[false,false],[true,false],[true,true]]:[[true,true],[true,false],[false,false]]
    for(const [modern,joined]of sequence)report.push(await trial(modern,joined))
 }
 console.log(JSON.stringify(report))
}
main().catch(e=>{console.error('索引对照失败：',e.message.slice(0,145),e.stack.split('\n').filter(s=>s.includes('overlap-bench')).join('\n').slice(0,190));process.exitCode=1})
