'use strict'
// 用真实服务重开合成的大会话。只改独立试验库的时间，保留真实工具调用号、前缀、正文和预览。
const fs=require('node:fs'),http=require('node:http'),path=require('node:path'),zlib=require('node:zlib')
const assert=require('node:assert/strict'),{DatabaseSync}=require('node:sqlite')
const {Bridge}=require('./test-bridge.cjs')
const {root,makeTrial,Compact,isolatedConfig}=require('./rust-archive-kit.cjs')
const {reply,model,delay}=require('./read-wire-kit.cjs')
const style=require('./style-contract.cjs')
const variant=process.argv.includes('--custom')?'custom':'official'
const dir=makeTrial('wake-up'),home=path.join(dir,'home'),cwd=path.join(dir,'project')
for(const d of [home,cwd])fs.mkdirSync(d)
// 本用例单独测 c11 的长间隔整理。首次预览与跨请求稳定性在 early-wire 中覆盖。
// 这里的 read_file 是客户端构造的合成工具，专测旧版投影；B17 的真实操作对照在 compact-semantics 中。
const resume=process.argv.includes('--classic')?{mode:'classic',idleTrim:true,midTurn:false,
 usageStats:true,cacheDiagnostics:true,resumeIdleMinutes:180,resumeMinTokens:160000,keepRounds:3,minTokens:950000,midTokens:950000}:{earlyPreview:false}
const runtime=isolatedConfig(root,dir,variant,{...resume,studioRevisions:{B17:false}})
const ctl=new Compact(runtime,dir)
let phase='seed',thread,bridge,n=0,problem
const tasks=[],snapshots=[],max=28
const rows=Array.from({length:max},(_,i)=>'输出段 '+i+'\n'+(i===15?'Warning: 保留此诊断\n':'')+
 Array.from({length:340},(_,j)=>'Item '+i+' / '+j+' | '+('X'+(i+7)).repeat(24)).join('\n'))
function outputs(p){
 return p.input.filter(x=>x.type==='function_call_output').map(i=>({id:i.call_id,value:typeof i.output==='string'?i.output:i.output.map(c=>c.text).join('\n')}))
}
const server=http.createServer(async(req,res)=>{
 try{
  if(!req.url.endsWith('/responses')){res.writeHead(404);res.end();return}
  const parts=[];for await(const b of req)parts.push(b)
  const bytes=Buffer.concat(parts)
  const q=JSON.parse(req.headers['content-encoding']==='zstd'?zlib.zstdDecompressSync(bytes):bytes)
  assert.ok(++n<=max+5,'请求数量不正确')
  style.checkInput(q.input)
  const tool=phase==='seed'&&n<=max?{name:'read_file',args:{n:n-1}}:null
  if(!tool)snapshots.push(outputs(q))
  const input=18000+Math.min(n-1,max)*7000
  reply(res,n,tool,{input_tokens:input,input_tokens_details:{cached_tokens:Math.max(0,input-7500)},output_tokens:18,total_tokens:input+18})
 }catch(e){problem=e;res.writeHead(500);res.end()}
})
async function start(){
 bridge=new Bridge(path.join(root,'engine/bin/codex.exe'),home,cwd,[],await ctl.adapter(variant))
 bridge.on('request',m=>{
   if(m.method==='item/tool/call'&&m.params.tool==='read_file'){
      const i=m.params.arguments.n
      return bridge.answer(m.id,{success:true,contentItems:[{type:'inputText',text:rows[i]}]})
   }
   problem=Error('用例出现了其他工具请求');bridge.answer(m.id,null,'只接受模拟读取')
 })
 bridge.on('event',m=>{if(m.method==='turn/completed')tasks.push(m.params.turn)})
 await bridge.start()
 if(thread)await bridge.rpc('thread/resume',{threadId:thread,model,excludeTurns:true})
 else thread=(await bridge.rpc('thread/start',{cwd,historyMode:'paginated',model,dynamicTools:[
  {type:'function',name:'read_file',description:'仅用于验证合成的读操作',deferLoading:false,inputSchema:{type:'object',
   properties:{n:{type:'integer'}},required:['n'],additionalProperties:false}}]})).thread.id
}
async function send(stage){
 phase=stage
 const t=await bridge.rpc('turn/start',{threadId:thread,model,effort:'medium',input:[{type:'text',text:'隔离回环 '+phase,text_elements:[]}]})
 for(let i=0;i<1000&&!problem&&!tasks.some(x=>x.id===t.turn.id);i++)await delay(60)
 if(problem)throw problem
 assert.equal(tasks.find(x=>x.id===t.turn.id)?.status,'completed','回环模拟未结束：'+stage)
}
async function stop(){
 if(!bridge)return
 const b=bridge;bridge=null;b.stop()
 for(let i=0;i<120&&b.proc&&b.proc.exitCode==null;i++)await delay(55)
 assert.ok(!b.proc||b.proc.exitCode!=null||b.proc.signalCode!=null,'旧模拟进程没有正常退出')
}
async function main(){
 await new Promise(ok=>server.listen(0,'127.0.0.1',ok))
 fs.writeFileSync(path.join(home,'config.toml'),['model_provider="local"','model="'+model+'"','model_context_window=872000',
  'model_auto_compact_token_limit=790000','check_for_update_on_startup=false','approval_policy="on-request"','sandbox_mode="read-only"',
  '[model_providers.local]','name="回环"','base_url="http://127.0.0.1:'+server.address().port+'/v1"','wire_api="responses"',
  'supports_websockets=false','request_max_retries=0','stream_max_retries=0','[analytics]','enabled=false'].join('\n'))
 await start();await send('seed');await stop()
 const first=ctl.status(thread).last
 console.log('模拟首轮',JSON.stringify({estimate:first.current,round:first.round,stamp:!!first.resume,group:first.resume?.group}))
 assert.ok(first.resume&&first.current>=160000)
 const db=new DatabaseSync(path.join(ctl.home,'history.sqlite'))
 try{
  first.at=Date.now()-395*60000
  assert.equal(db.prepare('UPDATE state SET last=? WHERE thread=?').run(JSON.stringify(first),thread).changes,1)
 }finally{db.close()}
 await start();await send('resume')
 const status=ctl.status(thread).last
 console.log('模拟续接',JSON.stringify({estimate:status.current,minutes:status.resumeMinutes,verified:status.resumeVerified,idle:status.idle,bytes:status.idleBytes,reason:status.reason}))
 assert.ok(status.resumeVerified&&status.idle>0&&status.idleBytes>0)
 await send('follow')
 assert.equal(snapshots.length,3)
 const [a,b,c]=snapshots
 assert.equal(a.length,max)
 assert.deepEqual(b,c,'再次发送不应改变同一组预览')
 assert.deepEqual(a.map(r=>r.id),b.map(r=>r.id))
 let total=0,edits=0
 for(let i=0;i<max;i++){
   assert.ok(a[i].value.includes(rows[i]),'初始读取应保留工具正文')
   if(i>=max-3||i===15)assert.equal(a[i].value,b[i].value,'最后三轮和诊断不能被整理')
   if(a[i].value!==b[i].value){
     const ref=b[i].value.match(/\[shadow:(cut:[^\]]+)\]/)?.[1];assert.ok(ref)
     const got=ctl.tool(thread,{action:'read',target:ref,offset:101,limit:1})
     assert.ok(got.text.includes(rows[i].split('\n')[100]),'必须可回读被遮盖的中间行')
     edits++;total+=Buffer.byteLength(a[i].value)-Buffer.byteLength(b[i].value)
   }
 }
 assert.equal(edits,status.idle);assert.equal(total,status.idleBytes)
 const payload=await bridge.rpc('thread/turns/list',{threadId:thread,limit:5,sortDirection:'desc',itemsView:'full'})
 const originals=payload.data.flatMap(t=>t.items).filter(i=>i.tool==='read_file')
 assert.equal(originals.length,max);assert.ok(originals.every(x=>!JSON.stringify(x).includes('[shadow:cut:')))
 const logs=path.join(ctl.home,'usage-v1')
 const meta=fs.readdirSync(logs).filter(f=>f.endsWith('.jsonl')).flatMap(f=>fs.readFileSync(path.join(logs,f),'utf8').trim().split(/\r?\n/).map(s=>JSON.parse(s)))
 const measured=meta.filter(r=>r.cache?.budget?.idleBytes>0)
 assert.equal(measured.length,1);assert.equal(measured[0].cache.budget.idleBytes,total)
 assert.ok(measured[0].cache.budget.resumeMinutes>=395)
 console.log('重开后续接成功，原件、预览和独立计数均通过。',variant,edits,total)
}
main().catch(e=>{console.error('重开回环未通过：',e.message.slice(0,124),e.stack.split('\n').find(s=>s.includes('resume-wire'))?.slice(-107));process.exitCode=1}).finally(async()=>{
 await stop();ctl.close();server.closeAllConnections();server.close()
})
