'use strict'
// 每次只执行一条固定的本机 PowerShell 命令。实际记录模型回环次数、输出和退出码。
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path')
const {play,output,delay}=require('./read-wire-kit.cjs')
const {root,recordTestProgram}=require('./rust-archive-kit.cjs')
const variant=process.argv.includes('--custom')?'custom':'official'
const extra=variant==='custom'?['-c','features.prefer_mxc=true','-c','features.statsig_gates=true']:[]
const progress=`Write-Output 'C19_START'
Start-Sleep -Seconds 12
Write-Output 'C19_BUILD 1/3: 0 errors, 2 warnings'
Start-Sleep -Seconds 2
Write-Output 'C19_PACK 2/3'
Start-Sleep -Seconds 3
Write-Output 'C19_END'
exit 7`
const diagnosis=progress.replace('C19_BUILD 1/3: 0 errors, 2 warnings','error[E0425]: C19_BUILD').replace('C19_PACK 2/3','C19_PACK[2].done')
function prepare({runtime}){
 const src=path.join(root,'engine/bin/codex.exe'),dest=path.join(runtime,'engine/bin/codex.exe')
 try{fs.linkSync(src,dest)}catch(e){if(e.code!=='EXDEV')throw e;fs.copyFileSync(src,dest,fs.constants.COPYFILE_EXCL)}
 recordTestProgram(dest)
}
const send=(code,name,args)=>code?{exec:'// @exec: {"yield_time_ms":30000}\ntext(await tools.'+name+'('+JSON.stringify(args)+'))'}:{name,args}
function read(p,code){
 const raw=output(p).trim()
 if(code){
   const begin=raw.indexOf('\n{')
   assert.ok(begin>=0,'代码模式没有返回终端结果：'+raw.slice(0,135))
   return JSON.parse(raw.slice(begin+1))
 }
 const id=raw.match(/Process running with session ID (\d+)/)?.[1]
 const exit=raw.match(/Process exited with code (-?\d+)/)?.[1]
 assert.ok(id||exit,'原生工具没有返回终端状态：'+raw.slice(0,135))
 return {session_id:id?Number(id):undefined,exit_code:exit?Number(exit):undefined,output:raw.split('\nOutput:\n').at(-1)}
}
async function scenario(mode){
 const code=mode==='early'||mode==='legacy'
 const legacy=mode==='legacy',smart=mode==='smart'||mode==='early'
 const cmd=code?diagnosis:progress
 const parts=[],polls=[]
 let session,exit
 const state=await play({variant,extra,prepare,prefs:{studioRevisions:{B13:!legacy}},fixtureBudget:8},(p,n)=>{
   if(n===1){
     const wire=JSON.stringify([p.tools,p.input])
     assert.ok(wire.includes('write_stdin'))
     assert.equal(wire.includes('等本机非交互长命令'),!legacy,'工具说明未随 B13 切换')
     if(!legacy)assert.match(wire,/遇到这段单行原文/)
     return send(code,'exec_command',{cmd,login:false})
   }
   const poll=args=>{polls.push(args);return send(code,'write_stdin',{session_id:session,chars:'',...args})}
   const result=read(p,code)
   parts.push(result.output)
   if(n===2){
     assert.ok(result.session_id,'命令应先向模型交还一个可复用的会话')
     session=result.session_id
     return poll(legacy?{yield_time_ms:25000}:smart?{wait:true}:{})
   }
   if(result.session_id!=null){
     assert.equal(result.session_id,session,'提前唤醒时必须保留原会话')
     if(mode==='early'){
       if(n===3){
         assert.match(result.output,/error\[E0425\]: C19_BUILD/)
         assert.doesNotMatch(result.output,/C19_PACK|C19_END/,'错误行没有及时唤醒')
         return poll({wait:true,until:'C19_PACK[2].done'})
       }
       assert.equal(n,4)
       assert.match(result.output,/C19_PACK\[2\]\.done/)
       assert.doesNotMatch(result.output,/C19_END/,'字面条件没有及时唤醒')
       return poll({wait:true})
     }
     assert.equal(mode,'ordinary','普通进度或错误计数不应结束长等待')
     return poll({})
   }
   exit=result.exit_code
 })
 assert.equal(exit,7,'非零退出码被覆盖')
 const text=parts.join('\n')
 for(const label of ['C19_START','C19_BUILD','C19_PACK','C19_END']){
   assert.equal(text.split(label).length,2,'终端输出遗漏、重复或命令被重新执行：'+label)
 }
 if(mode==='early')assert.equal(polls.length,3)
 if(legacy)assert.equal(polls.length,1,'原生长超时应在命令结束时一次性交付所有输出')
 if(mode==='smart')assert.equal(polls.length,1)
 assert.equal(state.received,polls.length+2)
 return {mode,requests:state.received,polls:polls.length,exit}
}
async function limits(){
 const started="Write-Output 'C19_LIMIT_START'; Start-Sleep -Seconds 22; Write-Output 'C19_LIMIT_END'; exit 0"
 let id,turn,bridge,wake,steer
 await play({variant,extra,prepare,fixtureBudget:9,started(_,b){
  bridge=b
  b.on('event',e=>{if(e.method==='turn/started')turn=e.params.turn.id})
 }},async(p,n,d)=>{
  const poll=args=>send(false,'write_stdin',{session_id:id,wait:true,...args})
  const toggle=enabled=>{
   const file=path.join(d.runtime,'live-compact.json')
   const cfg=JSON.parse(fs.readFileSync(file,'utf8'))
   cfg.studioRevisions={...cfg.studioRevisions,B13:enabled}
   fs.writeFileSync(file,JSON.stringify(cfg))
  }
  if(n===1)return send(false,'exec_command',{cmd:started,login:false})
  if(n===2){id=read(p,false).session_id;assert.ok(id);toggle(false);return poll({})}
  if(n===3){assert.match(output(p),/未开启长命令等待/,'关闭后不接受旧工具表的新等待');toggle(true);return poll({chars:'不允许发送'})}
  if(n===4){assert.match(output(p),/空输入/);return poll({until:'无效\n两行'})}
  if(n===5){assert.match(output(p),/单行/);return poll({yield_time_ms:5000})}
  const result=read(p,false)
  if(n===6){
   assert.equal(result.session_id,id,'超时不得终止或重新执行命令')
   assert.ok(turn)
   wake=Date.now()
   steer=delay(350).then(()=>bridge.rpc('turn/steer',{
    threadId:d.thread,expectedTurnId:turn,input:[{type:'text',text:'C19_STEER_LOCAL',text_elements:[]}]
   })).catch(e=>({problem:e.message}))
   return poll({})
  }
  if(n===7){
   const answer=await steer
   assert.ok(!answer?.problem,'插入的合成消息未被接收')
   assert.equal(result.session_id,id,'收到消息后应交还仍在运行的会话')
   assert.ok(Date.now()-wake<5000,'没有在新消息到达时及时交还控制权')
   assert.ok(JSON.stringify(p.input).includes('C19_STEER_LOCAL'),'等待器不应消费模型的新消息')
   return poll({})
  }
  assert.equal(n,8)
  assert.equal(result.exit_code,0)
  assert.match(result.output,/C19_LIMIT_END/)
 })
}
async function interrupted(){
 let turn,bridge,began,ended,stop
 const state=await play({variant,extra,prepare,fixtureBudget:2,expectInterrupted:true,started(_,b){
  bridge=b
  b.on('event',e=>{
   if(e.method==='turn/started')turn=e.params.turn.id
   if(e.method==='turn/completed'&&e.params.turn.id===turn)ended=Date.now()
  })
 }},(p,n,d)=>{
  if(n===1)return send(false,'exec_command',{cmd:"Start-Sleep -Seconds 17; Write-Output 'C19_FINAL'",login:false})
  const session_id=read(p,false).session_id
  assert.ok(turn&&session_id)
  began=Date.now()
  stop=delay(480).then(()=>bridge.rpc('turn/interrupt',{threadId:d.thread,turnId:turn})).catch(e=>({problem:e.message}))
  return send(false,'write_stdin',{session_id,wait:true})
 })
 assert.ok(!(await stop)?.problem,'用户中断指令未被接收')
 assert.equal(state.received,2,'用户中断后不应继续发起模型请求')
 assert.ok(ended-began<5000,'中断没有及时唤醒等待')
}
async function boundary(tty){
 const cmd=tty?"Start-Sleep -Seconds 13; exit 3":
  "Start-Sleep -Seconds 12; Write-Output ('C19_FILL:' + 'x'*780); Start-Sleep -Seconds 4; Write-Output 'C19_FINAL'; exit 3"
 let session
 const state=await play({variant,extra,prepare,fixtureBudget:4},(p,n)=>{
  if(n===1)return send(false,'exec_command',{cmd,tty,login:false})
  if(n===2){
   session=read(p,false).session_id
   assert.ok(session)
   return send(false,'write_stdin',{session_id:session,wait:true,max_output_tokens:225})
  }
  if(n===3){
   if(tty)assert.match(output(p),/只支持非交互命令/,'不能长时间锁住交互终端')
   else {
    const result=read(p,false)
    assert.equal(result.session_id,session)
    assert.ok(result.output.includes('C19_FILL:'+'x'.repeat(780)),'接近预算时应完整返回已收集数据')
   }
   return send(false,'write_stdin',{session_id:session,chars:'',yield_time_ms:20000})
  }
  const result=read(p,false)
  assert.equal(result.exit_code,3)
  if(!tty)assert.match(result.output,/C19_FINAL/,'过量输出交还后丢失尾部')
 })
 assert.equal(state.received,4)
}
async function run(){
 const ordinary=await scenario('ordinary')
 const smart=await scenario('smart')
 assert.ok(ordinary.requests>smart.requests,'同一合成流程的等待回环没有减少')
 const legacy=await scenario('legacy')
 const early=await scenario('early')
 await limits()
 if(process.argv.includes('--stress')){await boundary(false);await boundary(true);await interrupted()}
 console.log('非交互命令等待、错误和条件唤醒、消息、时限及回退通过',JSON.stringify({variant,ordinary,smart,legacy,early}))
}
run().catch(e=>{console.error('长等待验证失败',e.message.slice(0,215),e.stack.split('\n').filter(s=>s.includes('wait-wire')).join('\n').slice(0,350));process.exitCode=1})
