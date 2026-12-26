'use strict'
// 从旧版与新版安装目录各启动一份独立归档服务，按同一条标准输入协议测量。
// 所有原件均为合成数据。只在本测试自己的新目录写入，不打开真实配置和账号。
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const cp=require('node:child_process'),readline=require('node:readline'),crypto=require('node:crypto')
const trial=path.resolve(process.env.LC_RUN_ROOT),prior=path.resolve(process.env.LC_PREVIOUS_ROOT)
const tmp=path.join(__dirname,'.tmp')
fs.mkdirSync(tmp,{recursive:true})
const dir=fs.mkdtempSync(path.join(tmp,'rust-archive-speed-'))
const {Vault,hash}=require(path.join(prior,'desktop/resources/app/compact/vault.cjs'))
const provider='openai',thread='local-speed',turn='cold-start'
const seed=path.join(dir,'seed')
const init=path.join(seed,'live-compact'),vault=new Vault(init)
const rows=[]
const t=Date.now()
try{
 vault.configure(JSON.parse(fs.readFileSync(path.join(prior,'live-compact.json'))))
 vault.atomic(()=>{
    vault.ensure(thread)
    for(let i=0;i<104;i++){
      const text=Array.from({length:630},(_,k)=>'line-'+String(k).padStart(4,'0')+' / cell '+i+' · 文件读取的行号和内容 '+((i+1)*104729+k*73)%303351+' / '+String(k*7+i*883)).join('\n')
      const row={index:i,id:'demo-'+i,read:true,name:'read_file',group:1,round:i+1,signature:hash(text).slice(0,32),source:hash('demo-'+i).slice(0,32),bytes:Buffer.byteLength(text),text,prefix:i*1000,failed:false}
      const preview='已归档：'+text.slice(0,150)+'\n'+text.slice(-100)+'\n[shadow:ingress:'+i+']'
      if(i%4!==3)vault.write(thread,{...row,raw:text,digest:hash(text)},'ingress',preview,'ingress:'+i)
      rows.push(row)
    }
 })
}finally{vault.close()}
fs.writeFileSync(path.join(init,'updates.json'),JSON.stringify({active:'1.2.1',checked:t}))
const envelope={type:'project',wire:2,thread,turn,provider,group:1,round:105,total:782000,model:'gpt-6.3-astra',window:930000,budget:{v:1,anchor:null}}
const cold=JSON.stringify({...envelope,rows})+'\n'
const warm=JSON.stringify({...envelope,rows:rows.map(({text,...r})=>r)})+'\n'
const capture=JSON.stringify({type:'capture',thread,turn,rows:[]})+'\n'
const tick=ms=>new Promise(y=>setTimeout(y,ms))
function memory(pid){
 const code='$p=Get-Process -Id '+pid+';[pscustomobject]@{working=[math]::Round($p.WorkingSet64/1MB,1);private=[math]::Round($p.PrivateMemorySize64/1MB,1);peak=[math]::Round($p.PeakWorkingSet64/1MB,1);cpu=[math]::Round($p.CPU*1000)}|ConvertTo-Json -Compress'
 const r=cp.spawnSync(path.join(process.env.SystemRoot,'System32/WindowsPowerShell/v1.0/powershell.exe'),['-NoProfile','-NonInteractive','-Command',code],{timeout:13000,encoding:'utf8',windowsHide:true})
 assert.equal(r.status,0)
 return JSON.parse(r.stdout)
}
const round=x=>Math.round(x*100)/100
const inputs=rows.reduce((s,r)=>s+r.bytes,0)
async function run(useNew,i){
 const root=useNew?trial:prior,label=useNew?'c8':'c7'
 const home=path.join(dir,label+i,'live-compact')
 fs.cpSync(init,home,{recursive:true})
 const env={TEMP:dir,TMP:dir,CODEX_STUDIO_LC_HOME:home}
 for(const k of ['SystemRoot','ProgramFiles','USERPROFILE','LOCALAPPDATA'])env[k]=process.env[k]
 if(!useNew)Object.assign(env,{ELECTRON_RUN_AS_NODE:'1',NODE_NO_WARNINGS:'1'})
 const desktop=path.join(root,'desktop')
 const args=useNew?[]:[path.join(desktop,'resources/app/compact/native-host.cjs')]
 const exe=useNew?path.join(desktop,'resources/app/StudioArchive.exe'):path.join(desktop,'Codex Studio.exe')
 const started=performance.now()
 const child=cp.spawn(exe,args,{cwd:desktop,env,windowsHide:true,stdio:['pipe','pipe','ignore']})
 const stream=readline.createInterface({input:child.stdout,crlfDelay:Infinity})
 child.stdin.on('error',()=>{})
 let pending
 stream.on('line',text=>{const item=pending;pending=null;if(item){clearTimeout(item.timer);item.ok(text)}})
 const send=line=>new Promise((ok,bad)=>{
    const timer=setTimeout(()=>bad(Error('归档服务未按期应答')),12000)
    pending={ok,bad,timer}
    child.stdin.write(line)
 })
 const exit=new Promise(ok=>child.once('exit',ok))
 try{
   assert.deepEqual(JSON.parse(await send(capture)),{})
   const ready=round(performance.now()-started)
   const idle=memory(child.pid)
   const start=performance.now(),first=JSON.parse(await send(cold)),initial=round(performance.now()-start)
   assert.equal(first.edits.length,78)
   const digest=x=>crypto.createHash('sha256').update(JSON.stringify(x.edits.map(v=>[v.id,v.index,v.text]).sort((a,b)=>a[1]-b[1]))).digest('hex')
   const identity=digest(first)
   const times=[]
   for(let n=0;n<64;n++){
      const t=performance.now(),reply=await send(warm)
      const latency=performance.now()-t
      if(n>=4)times.push(latency)
      const received=JSON.parse(reply)
      assert.equal(digest(received),identity,'投影结果不一致')
      assert.equal(received.receipt.seal,first.receipt.seal)
   }
   const end=memory(child.pid)
   times.sort((a,b)=>a-b)
   return {label,i,bytes:inputs,ready,idle:idle.working,initial,median:round((times[29]+times[30])/2),
      p95:round(times[56]),private:end.private,rss:end.working,peak:end.peak,cpuMs:end.cpu-idle.cpu,identity}
 }finally{
   child.stdin.end()
   const ended=await Promise.race([exit,tick(3500).then(()=>false)])
   if(ended===false)child.kill()
   assert.equal(ended,0)
 }
}
async function main(){
 const outcomes=[]
 for(let i=1;i<=3;i++)for(const current of (i%2?[false,true]:[true,false])){
   const result=await run(current,i)
   if(outcomes.length)assert.equal(result.identity,outcomes[0].identity)
   console.log(JSON.stringify(result))
   outcomes.push(result)
 }
 const data={}
 for(const group of ['c7','c8']){
  const values=outcomes.filter(x=>x.label===group)
  data[group]=Object.fromEntries(['ready','idle','initial','median','p95','private','rss','peak','cpuMs'].map(k=>[k,values.map(x=>x[k]).sort((a,b)=>a-b)[1]]))
 }
 console.log('三轮交替运行中位数（时间毫秒，工作集 MiB）',JSON.stringify(data))
}
main().catch(e=>{console.error('归档性能对照失败',String(e.message).slice(0,95),e.stack?.split('\n').find(t=>t.includes('rust-archive-bench'))?.slice(-68));process.exitCode=1})
