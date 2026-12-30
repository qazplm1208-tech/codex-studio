'use strict'
// 在同一个真实根轮里连续等待本机模拟用户确认；等待期间不允许提前落盘、偷跑模型或重发问题。
// 缺省为短测。长等待仅经调用者显式传参，不设置任何计划任务。
const assert=require('node:assert/strict')
const cp=require('node:child_process'),path=require('node:path'),fs=require('node:fs')
const {variant,via,run,model,read,tree,ok,delay,proposal,userReply,profile,
 approved,disagree,block,add,patch}=require('./thread-review-kit.cjs')
const opt=(name,fallback)=>Number(process.argv.find(s=>s.startsWith(name+'='))?.split('=')[1]??fallback)
const rounds=opt('--rounds',3),seconds=opt('--hold',1)
assert.ok(Number.isInteger(rounds)&&rounds>0&&rounds<=28&&Number.isInteger(seconds)&&seconds>=0&&seconds<=600)
const long=seconds>=20,started=Date.now(),samples=[]
const keys=new Set()
function measure(d,b){
 const id=b.proc.pid
 assert.ok(id>0&&b.proc.exitCode==null)
 const cmd="$ErrorActionPreference='Stop';$p=Get-Process -Id "+id+";if($p.Name -notin 'codex-studio-native','codex-studio-app-server'){throw '非预期测试目标'}; [ordered]@{cpu=[math]::Round($p.CPU,4);handles=$p.HandleCount;threads=$p.Threads.Count;private=[math]::Round($p.PrivateMemorySize64/1MB,2)} |ConvertTo-Json -Compress"
 const r=cp.spawnSync(process.env.STUDIO_QA_PWSH||'pwsh.exe',['-NoLogo','-NoProfile','-NonInteractive','-Command',cmd],
   {windowsHide:true,cwd:d.folder,timeout:17000,encoding:'utf8',env:{...process.env,USERPROFILE:d.home,LOCALAPPDATA:d.home,APPDATA:d.home,HOME:d.home,TEMP:d.home,TMP:d.home}})
 assert.ifError(r.error);assert.equal(r.status,0,'无法测量私有测试进程')
 return JSON.parse(r.stdout)
}
const target=k=>'tests/part-'+k+'.txt',contents=k=>'CASE_'+k
let fail,active=false,index=1,phase=0,granted=0,observed=0,id
const writes=k=>k%3!==0
async function main(){
 const {audit,d}=await run({
   choice:'user',usage:true,prompt:'先了解情况，不必写入。',
   review(r){
      assert.equal(r.name,'change','用户审核范围时不能偷偷让另一个模型代批')
      assert.equal(r.data.changes.length,1)
      assert.equal(r.data.changes[0].path,target(index))
      assert.ok(writes(index))
      return ok()
   },
   answer(q,b,d,h){
     const cycle=index
     const before=tree(d),beforeCalls=d.received
     const recorded=JSON.stringify(h)
     assert.equal(q.params.threadId,d.thread)
     assert.ok(!keys.has(q.params.questions[0].id))
     keys.add(q.params.questions[0].id)
     assert.equal(q.params.questions[0].options[0].label,disagree)
     assert.ok(q.params.questions[0].question.includes(target(cycle)))
     const until=(async()=>{
       const open=Date.now(),base=long?measure(d,b):null
       assert.equal(id,b.proc.pid,'进程不应在等待期间重启')
       await delay(seconds*1000)
       assert.equal(d.received,beforeCalls,'等待期间模型被额外调用')
       assert.equal(JSON.stringify(h),recorded,'出现额外审批请求或后台分析')
       assert.deepEqual(tree(d),before,'用户答复前文件发生变化')
       assert.ok(b.requests.has(q.id),'未答复的问题在等待期间被移除')
       if(long){
         const end=measure(d,b)
         const data={cycle,ms:Date.now()-open,cpu:+(end.cpu-base.cpu).toFixed(4),handles:end.handles,private:end.private,threads:end.threads,requestsDuringWait:d.received-beforeCalls}
         samples.push(data);console.log(JSON.stringify(data))
       }
       observed++
       if(writes(cycle))granted++
       userReply(q,b,writes(cycle)?approved:disagree)
     })()
     until.catch(e=>{fail=e;b.answer(q.id,null,'仅限合成用例，已停止。')})
   },
   steps({n,d,text,audit}){
    try{
     if(!active){assert.equal(n,1);return}
     if(phase===1){phase=2;return patch(block(add(target(index),contents(index))),via)}
     if(phase===2){
       const seen=Object.hasOwn(tree(d),target(index))
       assert.equal(seen,writes(index),'批准和实际写入不符：'+index+' '+text.slice(0,119))
       if(seen)assert.equal(read(d,target(index)),contents(index)+'\n')
       assert.equal(audit.change,granted)
       index++
     }
     if(index>rounds)return
     phase=1
     return proposal([[target(index),'add','补充单项回归用例','核对批次 '+index]])
    }catch(e){fail=e;throw e}
   },
   async afterTurn(d,b){
     active=true
     id=b.proc.pid
     const done=d.events.length
     await b.rpc('turn/start',{threadId:d.thread,model,effort:'medium',input:[{type:'text',text:'逐项补充合成测试。等待用户选择，未批准的项保留原样。',text_elements:[]}]})
     const until=Date.now()+(rounds*(seconds+14)+50)*1000
     while(!fail&&d.events.length===done&&Date.now()<until&&b.proc)await delay(long?1000:60)
     if(fail)throw fail
     assert.equal(d.events.length,done+1)
     assert.deepEqual(d.events.at(-1),[d.thread,'completed'])
   }
 })
 assert.equal(index,rounds+1)
 assert.equal(audit.asks,rounds);assert.equal(observed,rounds);assert.equal(audit.change,granted)
 assert.equal(audit.main,rounds*2+2)
 const key=profile(d),files=fs.readdirSync(path.join(d.ctl.home,'change-review-v1'))
 assert.deepEqual(files.filter(f=>f!=='writer.lock'&&f!==key+'.rail.json'),[key+'.json'],
   '多次确认只应复用本会话的设置和审查记录')
 assert.ok(files.includes(key+'.rail.json'),'写前审查没有留下公开回执')
 const summary={variant,via,rounds,seconds,wallSeconds:+((Date.now()-started)/1000).toFixed(1),granted,rejected:rounds-granted,extraModelCallsWhileIdle:0,audit}
 if(samples.length){
  summary.privateRange=[Math.min(...samples.map(x=>x.private)),Math.max(...samples.map(x=>x.private))]
  summary.handlesRange=[Math.min(...samples.map(x=>x.handles)),Math.max(...samples.map(x=>x.handles))]
  summary.idleCpuSeconds=+samples.reduce((n,r)=>n+r.cpu,0).toFixed(3)
 }
 console.log('等待确认时间与权限',JSON.stringify(summary))
}
main().catch(e=>{console.error('等待确认核对失败',e.message.slice(0,165),e.stack.split('\n').filter(l=>l.includes('thread-review')).slice(0,2));process.exitCode=1})
