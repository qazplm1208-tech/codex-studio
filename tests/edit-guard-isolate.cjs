'use strict'
// 两个用户线程各自保有根任务，工作区和真实服务进程相同。并发测试在独占夹具中进行。
// 可选的长期观察由上层显式调用；正常集成测试只做短回环，不创建任何定时任务。
const assert=require('node:assert/strict'),path=require('node:path'),fs=require('node:fs')
const {play,delay,model,output}=require('./read-wire-kit.cjs')
const {fixed,toolBinary,repo,read,block,patch,change,git}=require('./edit-guard-kit.cjs')
const fileA='src/任务一.rs',fileB='src/任务二.rs',locked='src/旧代码.rs',other='docs/help.txt'
const head='// 任务记录\n\n'
const line=n=>'const N: u32 = '+n+';'
const value=n=>head+line(n)+'\n'
const op=(file,from,to,allow,via='direct')=>({file,from,to,allow,tool:patch(block(change(file,line(from),line(to))),via)})
const scope=name=>'仅修改：'+name
async function run({variant,cycles=2,idle=0,observe}){
 assert.ok(Number.isInteger(cycles)&&cycles>=1&&cycles<=26)
 assert.ok(Number.isFinite(idle)&&idle>=0&&idle<=10*60*1000)
 const metrics={variant,cycles,scopes:0,routes:0,admitted:0,refused:0}
 const previous=process.env.CODEX_STUDIO_DESKTOP
 process.env.CODEX_STUDIO_DESKTOP='1'
 let failed,idA,idB,gitBefore
 const pending=new Map()
 function register(id,ops){
   assert.ok(!pending.has(id))
   pending.set(id,{pos:0,ops})
 }
 function dispatch(q,n,d,h){
   try{
     const id=h['thread-id']||q.prompt_cache_key
     if(n===1){
       idA=d.thread
       assert.equal(id,idA,'不能确认真实线程编号')
       register(idA,[op(fileB,0,3,false),op(fileA,0,1,true)])
     }
     const record=pending.get(id)
     assert.ok(record,'当前请求不属于已登记的合成任务')
     if(record.pos>0){
       const prev=record.ops[record.pos-1],text=output(q)
       assert.equal(text.includes('改动保护'),!prev.allow,'合成线程的权限与预期不符：'+text.slice(0,128))
       assert.ok(read(d,prev.file)===value(prev.allow?prev.to:prev.from),'文件与所属任务的结果不符')
       if(prev.allow)metrics.admitted++;else metrics.refused++
     }
     metrics.routes++
     if(record.ops.length===record.pos){pending.delete(id);return}
     return record.ops[record.pos++].tool
   }catch(e){failed=e;throw e}
 }
 try{
   const result=await play({variant,threadSettings:fixed,prompt:scope(fileA),fixtureBudget:192,
     prepare(d){
       toolBinary(d)
       repo(d,Object.fromEntries([fileA,fileB,locked,other].map(f=>[f,value(0)])))
       gitBefore=git(d,'ls-files','-s','-z')
     },
     async afterTurn(d,bridge){
       const check=async(plans)=>{
         const start=d.events.length
         await Promise.all(plans.map(({id,text,ops})=>{
           register(id,ops)
           return bridge.rpc('turn/start',{threadId:id,model,effort:'medium',input:[{type:'text',text,text_elements:[]}]})
         }))
         const until=Date.now()+35000
         while(!failed&&bridge.proc&&d.events.length<start+plans.length&&Date.now()<until)await delay(25)
         if(failed)throw failed
         const received=d.events.slice(start)
         assert.equal(received.length,plans.length,'未收到全部原生结束事件')
         for(const plan of plans){
           assert.ok(received.some(([id,status])=>id===plan.id&&status==='completed'))
           assert.ok(!pending.has(plan.id))
         }
         assert.equal(read(d,locked),value(0),'未授权目标泄露写入')
         assert.deepEqual(d.errors,[])
       }
       const checkStore=()=>{
         const dir=path.join(d.ctl.home,'edit-scope-v1')
         assert.equal(fs.realpathSync.native(dir),dir)
         const names=fs.readdirSync(dir)
         assert.equal(names.length,2,'每个受限线程只产生一份范围记录')
         for(const name of names){
           assert.ok(/^[a-f0-9]{64}\.bin$/.test(name))
           const f=path.join(dir,name),meta=fs.lstatSync(f)
           assert.ok(meta.isFile()&&meta.nlink===1&&meta.size>0&&meta.size<65536)
         }
         return names.sort().map(name=>[name,fs.statSync(path.join(dir,name)).mtimeMs])
       }
       idB=(await bridge.rpc('thread/start',{cwd:d.cwd,historyMode:'paginated',...fixed})).thread.id
       assert.notEqual(idA,idB)
       await check([{id:idB,text:scope(fileB),ops:[op(fileA,1,4,false),op(fileB,0,1,true)]}])
       const sealed=checkStore()
       metrics.scopes=sealed.length
       if(observe)await observe(0,d,bridge,metrics)
       for(let i=1;i<=cycles;i++){
         if(idle)await delay(idle)
         await check([
           {id:idA,text:'继续核对第一个任务。',ops:[op(locked,0,i,false),op(fileA,i,i+1,true)]},
           {id:idB,text:'继续核对第二个任务。',ops:[op(locked,0,i,false),op(fileB,i,i+1,true)]}
         ])
         assert.deepEqual(checkStore(),sealed,'续接或被拦截不应反复落盘范围文件')
         assert.equal(git(d,'ls-files','-s','-z'),gitBefore)
         if(observe)await observe(i,d,bridge,metrics)
       }
       const last=cycles+1
       await check([{id:idA,text:'扩大范围：'+fileB,ops:[op(fileB,last,60,false)]}])
       await check([{id:idA,text:'允许修改 '+fileB+' 的已有改动',ops:[op(fileB,last,60,true)]}])
       await check([{id:idB,text:'继续第二项。',ops:[op(fileB,60,61,false),op(fileA,last,90,false)]}])
       const independent=(await bridge.rpc('thread/start',{cwd:d.cwd,historyMode:'paginated',...fixed})).thread.id
       await check([{id:independent,text:'修订文档计数。',ops:[op(other,0,1,true)]}])
       assert.equal(read(d,fileA),value(last))
       assert.equal(read(d,fileB),value(60))
       assert.equal(git(d,'ls-files','-s','-z'),gitBefore)
       checkStore()
     }
   },dispatch)
   assert.equal(result.received,metrics.routes)
   assert.equal(metrics.admitted,4+2*cycles)
   assert.equal(metrics.refused,5+2*cycles)
   console.log('同服务并发任务边界',JSON.stringify(metrics))
   return metrics
 }finally{
   if(previous===undefined)delete process.env.CODEX_STUDIO_DESKTOP
   else process.env.CODEX_STUDIO_DESKTOP=previous
 }
}
module.exports={run}
if(require.main===module)run({variant:process.argv.includes('--custom')?'custom':'official'}).catch(e=>{
 console.error('任务隔离未通过：',e.message.slice(0,180),e.stack.split('\n').filter(l=>l.includes('isolate.cjs')).slice(0,2));process.exitCode=1
})
