'use strict'
require('node:fs').mkdirSync(require('node:path').join(__dirname,'.tmp'),{recursive:true})
// 全部请求只进本地模拟服务。结果来自独立进程，检查时仅输出长度、次数和是否匹配。
const fs=require('node:fs'),path=require('node:path'),http=require('node:http'),zlib=require('node:zlib'),assert=require('node:assert/strict')
const root=path.resolve(process.env.LC_RUN_ROOT||path.resolve(__dirname,'../dist/Codex-0.177.4'))
const base=path.join(root,'desktop/resources/app/compact'),{Compact}=require(path.join(base,'controller.cjs'))
const {collect,parse}=require(path.join(base,'usage.cjs'))
const {Bridge}=require('./test-bridge.cjs')
const dirname=fs.mkdtempSync(path.join(__dirname,'.tmp/scenario-')),home=path.join(dirname,'home'),cwd=path.join(dirname,'project')
for(const d of [home,cwd])fs.mkdirSync(d)
const variant=process.argv.includes('--custom')?'custom':'official'
const option=process.argv.includes('--code')?'code':'normal'
const noStats=process.argv.includes('--no-stats')
const noDiag=process.argv.includes('--no-diagnostics')
const noRoute=process.argv.includes('--no-route')
const noBudget=process.argv.includes('--no-budget')
const single=process.argv.includes('--single-line')
const increment=single||process.argv.includes('--delta')
const idleCheck=process.argv.includes('--idle')
function children(){
 const powershell=path.join(process.env.SystemRoot,'System32/WindowsPowerShell/v1.0/powershell.exe')
 const code='$rows=@(Get-CimInstance Win32_Process -Filter ("ParentProcessId="+$env:QA_PARENT)|Where-Object {$_.ExecutablePath -eq $env:QA_RUNNER -and $_.CommandLine.Contains("native-host.cjs")}|ForEach-Object{[math]::Round($_.WorkingSetSize/1MB,1)});ConvertTo-Json -InputObject $rows -Compress'
 const out=require('node:child_process').spawnSync(powershell,['-NoProfile','-NonInteractive','-Command',code],{
  env:{...process.env,QA_PARENT:String(bridge.proc.pid),QA_RUNNER:path.join(root,'desktop/Codex Studio.exe')},encoding:'utf8',windowsHide:true,timeout:10000})
 assert.equal(out.status,0,'未能核对独立应用服务的归档进程')
 return JSON.parse(out.stdout)
}
const background=process.argv.includes('--background')
const model='gpt-6.3-astra',delay=ms=>new Promise(r=>setTimeout(r,ms))
const marker='LOCAL-PROBE-NEVER-IN-METRICS-'+Date.now()
const raw=single?JSON.stringify(Array.from({length:94},(_,i)=>({id:i+1,entry:marker+' reference '+i,state:'queued'}))):Array.from({length:94},(_,i)=>(i+1)+'\t'+marker+' 查看目标文档内容 [reference '+i+']').join('\n')
const delta=single?raw.replace('reference 46','reference 46 CHANGED_VALUE_47 📚'):raw.replace('47\t','47\tCHANGED_VALUE_47 ')
const changedLine=single?1:47
const sample={n:0,requests:[],tools:[],errors:[],done:[],compact:false}
let bridge,ctl,threadId,stage='seed',probe
function emit(res,n,item,complete=false){
 const txt='已完成本地用例 '+n
 const response={id:'local_usage_'+n,object:'response',model,created_at:Math.floor(Date.now()/1000),status:'in_progress',output:[]}
 const write=e=>res.write('event: '+e.type+'\ndata: '+JSON.stringify(e)+'\n\n')
 res.writeHead(200,{'Content-Type':'text/event-stream','Cache-Control':'no-cache'})
 write({type:'response.created',response})
 if(!item)item={type:'message',role:'assistant',id:'m_'+n,content:[],status:'in_progress',phase:'final_answer'}
 if(item.type==='function_call'){
  const args=item.arguments;item.arguments=''
  write({type:'response.output_item.added',output_index:0,item})
  item.arguments=args
  write({type:'response.function_call_arguments.delta',item_id:item.id,output_index:0,delta:args})
 }else if(item.type==='custom_tool_call'){
  const code=item.input;item.input=''
  write({type:'response.output_item.added',output_index:0,item})
  item.input=code
  write({type:'response.custom_tool_call_input.delta',item_id:item.id,output_index:0,delta:code})
 }else if(item.type==='message'){
  write({type:'response.output_item.added',output_index:0,item})
  write({type:'response.output_text.delta',item_id:item.id,content_index:0,output_index:0,delta:txt})
  item.content=[{type:'output_text',text:txt,annotations:[]}]
 }
 if(item.type!=='compaction')item.status='completed'
 write({type:'response.output_item.done',output_index:0,item})
 const counts=complete?{input_tokens:8101,input_tokens_details:{cached_tokens:0},output_tokens:61,total_tokens:8162}:{input_tokens:background?35000:7500,input_tokens_details:{cached_tokens:4200,cache_write_tokens:601},output_tokens_details:{reasoning_tokens:11},output_tokens:40,total_tokens:background?35040:7540}
 write({type:'response.completed',response:{...response,status:'completed',output:[item],usage:counts}})
 res.end()
}
function action(n,name,args={}){
 return {type:'function_call',id:'fn_'+n,call_id:'ct_'+n,name,status:'in_progress',arguments:JSON.stringify(args)}
}
function codeCall(n,changed){
 // 直接以 Code Mode 的 text 输出两段。这里不执行任何 shell 或外部操作。
 const js='// Get-Content 本地结果模拟\nconst a=Array.from({length:94},(_,i)=>(i+1)+"\\t"+'+JSON.stringify(marker)+'+" 查看目标文档内容 [reference "+i+"]").join("\\n");text('+(changed?'a.replace("47\\t","47\\tCHANGED_VALUE_47 ")':'a')+');text("保留尾段_'+n+'");'
 return {type:'custom_tool_call',id:'code_'+n,call_id:'ct_'+n,name:'exec',status:'in_progress',input:js}
}
const server=http.createServer(async(req,res)=>{
 try{
  const chunks=[];for await(const d of req)chunks.push(d)
  if(!req.url.endsWith('/responses')){res.writeHead(404);res.end();return}
  const b=Buffer.concat(chunks),payload=JSON.parse(req.headers['content-encoding']==='zstd'?zlib.zstdDecompressSync(b):b)
  const n=stage==='plain'?27:++sample.n,items=payload.input||[],last=items.at(-1)
  if(n>28)throw Error('模拟请求过多')
  const outputs=items.filter(i=>i.type==='function_call_output'||i.type==='custom_tool_call_output').map(o=>{
    const fields=typeof o.output==='string'?[o.output]:o.output.map(c=>c.text||'')
    return {id:o.call_id,fields,bytes:fields.map(s=>Buffer.byteLength(s)),text:fields.join('\n')}
  })
  const trigger=last?.type==='compaction_trigger'
  sample.requests.push({n,stage,outputs,trigger})
  console.log('请求',n,stage,trigger?'压缩':'普通',outputs.map(o=>[o.id,o.bytes,o.text.includes('[shadow:')]))
  if(trigger)return emit(res,n,{type:'compaction',encrypted_content:'test_compaction_result'},true)
  if(stage==='seed'&&n<=3)return emit(res,n,option==='code'?codeCall(n,n===3):action(n,'read_file',{number:increment?1:n}))
  if(stage==='read'&&sample.requests.filter(r=>r.stage==='read').length===1)return emit(res,n,action(n,'live_compact_context',{action:'read',target:probe,offset:changedLine,limit:1}))
  if(stage==='help'&&sample.requests.filter(r=>r.stage==='help').length===1)return emit(res,n,action(n,'live_compact_context',{action:'help'}))
  if(stage==='fail'&&sample.requests.filter(r=>r.stage==='fail').length===1)return emit(res,n,action(n,'read_file',{number:4}))
  if(stage==='media'&&sample.requests.filter(r=>r.stage==='media').length===1)return emit(res,n,action(n,'read_file',{number:5}))
  return emit(res,n)
 }catch(e){sample.errors.push(e.message.slice(0,130));res.writeHead(500);res.end()}
})
async function boot(){
 ctl=new Compact(root,dirname,()=>{})
 const adapter=await ctl.adapter(variant)
 assert.ok(adapter)
 bridge=new Bridge(path.join(root,'engine/bin/codex.exe'),home,cwd,[],adapter)
 bridge.on('request',q=>{
   if(q.method==='item/tool/call'&&q.params.tool==='read_file'){
     const num=increment&&stage==='seed'?sample.tools.length+1:q.params.arguments.number
     sample.tools.push(num)
     const parts=[{type:'inputText',text:'Script completed\nWall time '+num+'.3 seconds\nOutput:\n'},{type:'inputText',text:num===3?delta:raw},{type:'inputText',text:'保留尾段_'+num}]
     if(num===5)parts.push({type:'inputImage',imageUrl:'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII='})
     bridge.answer(q.id,{success:num!==4,contentItems:parts});return
   }
   if(variant==='custom'&&ctl.answer(bridge,q))return
   sample.errors.push('非预期工具 '+q.method)
   bridge.answer(q.id,null,'校验不允许执行该操作')
 })
 bridge.on('event',e=>{
    if(e.method==='error')sample.errors.push((e.params.error?.message||'未知错误').slice(0,130))
    if(e.method==='turn/completed')sample.done.push(e.params.turn)
    if(e.method==='item/completed'&&e.params.item?.type==='contextCompaction'){
       sample.compact=true
       sample.compactTurn=e.params.turnId
    }
    if(variant==='custom'&&e.method==='thread/tokenUsage/updated')ctl.track(e.params.threadId,e.params.tokenUsage)
 })
 const info=await bridge.start();assert.ok(info.userAgent.includes('/0.177.4 '))
}
async function send(s){
 stage=s
 const result=await bridge.rpc('turn/start',{threadId,model,effort:increment&&s==='help'?'high':'ultra',input:[{type:'text',text:'本地验证 '+s,text_elements:[]}]})
 for(let i=0;i<350&&!sample.done.some(t=>t.id===result.turn.id);i++)await delay(65)
 const t=sample.done.find(t=>t.id===result.turn.id)
 assert.ok(t?.status==='completed','会话未完成 '+s+' '+t?.status+' '+sample.errors.slice(-2))
 return sample.requests.at(-1)
}
async function stop(){
 const b=bridge
 if(b){
  b.stop();for(let i=0;i<92&&b.proc&&b.proc.exitCode==null;i++)await delay(65)
  assert.ok(!b.proc||b.proc.exitCode!=null||b.proc.signalCode!=null)
 }
 ctl?.close();ctl=null;bridge=null
}
async function go(){
 await new Promise(ok=>server.listen(0,'127.0.0.1',ok))
 fs.writeFileSync(path.join(home,'config.toml'),['model_provider="local"','model="'+model+'"','check_for_update_on_startup=false','sandbox_mode="read-only"','approval_policy="on-request"','[model_providers.local]','name="本地测试"','base_url="http://127.0.0.1:'+server.address().port+'/v1"','wire_api="responses"','supports_websockets=false','request_max_retries=0','stream_max_retries=0','[model_providers.local.capabilities]','remote_compaction="v2"','[analytics]','enabled=false','[feedback]','enabled=false'].join('\n'))
 if(background)fs.appendFileSync(path.join(home,'config.toml'),'\n[features.async_compaction]\nenabled=true\nmodel_async_compact_threshold_percent=1\n')
 await boot()
 const dyn=option==='code'?[]:[{type:'function',name:'read_file',description:'本地只读测试',inputSchema:{type:'object',properties:{number:{type:'integer'}},required:['number'],additionalProperties:false},deferLoading:false}]
 const x=await bridge.rpc('thread/start',{cwd,historyMode:'paginated',dynamicTools:dyn})
 threadId=x.thread.id
 if(background){
   await send('only')
   let report
   for(let i=0;i<100;i++){
     await delay(70)
     report=await collect(parse([]),path.join(dirname,'live-compact'))
     if(report.按请求类型.some(x=>x.类型==='后台压缩'))break
   }
   console.log('后台压缩检查',report.按请求类型.map(x=>[x.类型,x.请求,x.输入]))
   assert.ok(sample.requests.some(r=>r.trigger),'未收到预期的后台压缩触发')
   assert.equal(report.总计.请求,2)
   assert.equal(report.统计覆盖.有前缀诊断的请求,2)
   const bg=report.缓存异常.find(r=>r.类型==='后台压缩')
   assert.ok(bg&&bg.连续一致项数===bg.之前项数&&bg.预估复用===35000)
   assert.equal(report.按请求类型.find(x=>x.类型==='后台压缩')?.输入,8101)
   assert.equal(report.压缩合计.请求,1)
   console.log('验证完成，独立核对未采纳的后台压缩用量')
   return
 }
 if(idleCheck){
   await send('plain')
   const observed=children()
   console.log('纯聊天归档进程',JSON.stringify(observed))
   if(!process.argv.includes('--baseline'))assert.equal(observed.length,0,'纯聊天不需要启动归档服务')
 }
 const seed=await send('seed')
 if(option==='normal')assert.deepEqual(sample.tools,[1,2,3])
 const [a,b,c]=seed.outputs
 if(!a?.text.includes(marker)){console.log('输出分类',String(a?.text||'').slice(0,113));throw Error('没有收到预期的合成读取结果')}
 assert.equal(a.fields[1],raw,'首份正文必须保留')
 assert.ok(b.text.includes('[shadow:repeat:')&&b.fields[1].length<raw.length/2,'第二次读取没有缩短')
 assert.ok(c.text.includes('CHANGED_VALUE_47')&&c.text.includes(increment?'[shadow:delta:':'[shadow:overlap:'),'本次变化未保留')
 for(const [i,r] of seed.outputs.entries()){
   assert.ok(r.fields[0].startsWith('Script completed')&&r.fields[2].includes('保留尾段_'+(i+1)))
   assert.equal(r.id,'ct_'+(i+1))
 }
 const before=Buffer.byteLength(raw+delta),after=Buffer.byteLength(b.fields[1]+c.fields[1])
 if(single){
   assert.ok(c.fields[1].includes('📚')&&c.fields[1].includes('单段变更'))
   assert.ok(after<before/3)
 }
 console.log('模型收到的两次后续正文',before,after,'字节')
 const info=ctl.status(threadId)
 assert.ok(info.last.wire.reused>0,'按需复用未发生')
 const entry=ctl.vault.list(threadId).find(r=>r.callId==='ct_3')
 assert.ok(entry);probe=entry.ref
 assert.ok(ctl.vault.tool(threadId,{action:'read',target:probe+'#L'+changedLine+'-L'+changedLine}).text.includes('CHANGED_VALUE_47'))
 const full=await bridge.rpc('thread/turns/list',{threadId,limit:10,sortDirection:'desc',itemsView:'full'})
 if(option==='normal')assert.ok(JSON.stringify(full).includes('CHANGED_VALUE_47')&&JSON.stringify(full).includes('reference 73'))
 console.log('后台按需传输',info.last.wire)
 if(idleCheck){
   const active=children()
   assert.equal(active.length,1)
   console.log('使用工具后归档进程工作集 MiB',JSON.stringify(active))
   if(process.argv.includes('--baseline')||process.argv.includes('--short'))return
   await delay(186000)
   assert.equal(children().length,0,'归档子进程在真实空闲期后没有退出')
   const replay=await send('after-idle')
   for(let i=0;i<seed.outputs.length;i++)assert.deepEqual(seed.outputs[i].fields,replay.outputs[i].fields)
   const read=await send('read')
   assert.ok(read.outputs.at(-1).text.includes('CHANGED_VALUE_47'))
   console.log('真实空闲回收通过：纯聊天不启动；有工具时启动；闲置 186 秒退出；唤醒后相同前缀和原文回读均正确。')
   return
 }
 if(option==='normal'){
   const read=await send('read');assert.ok(read.outputs.at(-1).text.includes('CHANGED_VALUE_47'),'回读校验失败')
   const guide=await send('help');assert.ok(guide.outputs.at(-1).text.includes('nextColumn'),'帮助未按需出现')
   const failed=await send('fail');assert.ok(failed.outputs.at(-1).text.includes(marker)&&!failed.outputs.at(-1).text.includes('[shadow:'),'失败输出被改动')
   const media=await send('media');assert.ok(media.outputs.at(-1).text.includes(marker)&&!media.outputs.at(-1).text.includes('[shadow:'),'混合结果被改动')
 }
 const id=threadId
 await stop();await boot()
 await bridge.rpc('thread/resume',{threadId:id,excludeTurns:true})
 const restored=await send('restore')
 for(let i=0;i<3;i++)assert.deepEqual(restored.outputs[i].fields,seed.outputs[i].fields,'恢复后投影不一致')
 stage='compact'
 await bridge.rpc('thread/compact/start',{threadId})
 // 压缩项可先于整个轮次结束；须等完成事件，不能向仍在执行的压缩轮次插入测试消息。
 const finishedCompact=()=>sample.compact&&sample.done.some(t=>t.id===sample.compactTurn&&t.status==='completed')
 for(let i=0;i<220&&!finishedCompact();i++)await delay(65)
 assert.ok(finishedCompact()&&sample.requests.some(r=>r.trigger),'没有完成压缩轮次 '+sample.errors)
 const compactRequest=sample.requests.find(r=>r.trigger)
 for(const item of restored.outputs){
    const same=compactRequest.outputs.find(o=>o.id===item.id)
    assert.ok(same&&JSON.stringify(same.fields)===JSON.stringify(item.fields),'压缩应复用采样时的工具正文，不能重新计算或展开')
 }
 await send('after')
 const rep=await collect(parse(['--turns','--requests']),path.join(dirname,'live-compact'))
 if(noStats){assert.equal(rep.总计.请求,0);console.log('停用统计后无用量写入');return}
 assert.equal(rep.总计.请求,sample.n,'出现丢失或重复的用量记录')
 assert.equal(rep.总计.输入,(sample.n-1)*7500+8101)
 assert.equal(rep.总计.缓存读取,(sample.n-1)*4200)
 assert.equal(rep.总计.缓存写入,(sample.n-1)*601)
 assert.equal(rep.总计.其中推理,(sample.n-1)*11)
 assert.equal(rep.总计.合计,(sample.n-1)*7540+8162)
 assert.equal(rep.压缩合计.请求,1);assert.equal(rep.压缩合计.输入,8101)
 assert.equal(rep.零命中压缩样本[0].输入,8101)
 if(noRoute||noDiag){
   const folder=path.join(dirname,'live-compact/usage-v1')
   const raw=fs.readdirSync(folder).filter(v=>v.endsWith('.jsonl')).flatMap(v=>
      fs.readFileSync(path.join(folder,v),'utf8').trim().split(/\r?\n/).filter(Boolean).map(l=>JSON.parse(l)))
   assert.equal(raw.length,sample.n)
   if(noRoute){
     assert.ok(raw.every(x=>!Object.hasOwn(x,'route')),'关掉路由观测后不应记录标识或时间')
     console.log('关闭路由后无路由字段，继续核对独立缓存诊断。')
   }else{
     const ordinary=raw.filter(x=>x.kind==='sample')
     assert.ok(ordinary.length&&ordinary.every(x=>x.route?.v===1&&x.route.body===model),'关闭缓存诊断不应关掉路由观测')
   }
 }
 if(noDiag){
   assert.equal(rep.统计覆盖.有前缀诊断的请求,0)
   assert.equal(rep.工具输入估算.length,0)
   console.log('关闭缓存诊断后仍保留已启用的路由观测，不记录前缀诊断。')
   return
 }
 if(increment){
   assert.ok(rep.逐响应.some(r=>r.强度==='high'&&r.迹象.includes('推理强度变化')),'未识别强度变化')
   console.log('强度变化核对通过：ultra → high')
 }
 assert.equal(rep.统计覆盖.有前缀诊断的请求,rep.总计.请求)
 assert.ok(rep.工具输入估算.length>0&&rep.工具输入估算.some(r=>r.输入结果字节>500))
 const diag=rep.缓存异常.find(x=>x.类型==='前台压缩')
 assert.ok(diag&&diag.连续一致项数===diag.之前项数&&diag.预估复用===7500,'采样与压缩请求前缀诊断不符')
 assert.equal(rep.压缩后首条.请求,1)
 assert.ok(rep.按版本.some(v=>v.版本.includes(require(path.join(base,'../package.json')).version)))
 console.log('实际诊断通过',variant,diag.连续一致项数,diag.之前项数,'工具类别',rep.工具输入估算.length)
 assert.ok(rep.按模型与强度.some(x=>x.窗口及构建_指令_模型_强度_服务档位.includes('ultra')))
 const loc=path.join(dirname,'live-compact/usage-v1')
 for(const name of fs.readdirSync(loc)){
   const log=fs.readFileSync(path.join(loc,name),'utf8')
   for(const secret of [marker,threadId,'保留尾段','local_usage_',dirname,'CHANGED_VALUE_47'])assert.ok(!log.includes(secret),'用量数据中不应出现测试正文或原始标识')
 }
 if(noBudget){
   const available=rep.逐响应.filter(r=>r.上下文校准)
   assert.ok(available.length>0&&available.every(r=>!r.上下文校准.校准&&r.上下文校准.原估算===r.上下文校准.当前估算))
   console.log('关闭动态校准后恢复本地估算，原文和压缩前缀保持一致。')
 }else if(increment){
   const anchored=rep.逐响应.filter(r=>r.上下文校准?.校准)
   assert.ok(anchored.length>=3,'没有对工具请求完成增量校准')
   assert.ok(anchored.every(r=>r.上下文校准.当前估算>0))
   assert.ok(rep.缓存健康.已校准===anchored.length)
   assert.ok(!rep.逐响应.some(r=>r.压缩后首条&&r.上下文校准?.校准),'切换压缩基线后仍复用了旧段估算')
   for(const q of rep.逐响应)if(q.未命中拆分)assert.equal(q.未命中拆分.原前缀差额+q.未命中拆分.增长内未命中,q.未命中输入)
   console.log('服务端口径校准回环通过',variant,'实测锚点复用',anchored.length,'条，切换窗口即失效。')
 }
 assert.ok(!sample.errors.length,'不应有工具异常 '+sample.errors.slice(-1))
 console.log('验证完成',variant,option,sample.n,'次模型响应，1 次压缩，线程恢复、脱敏与回读正常。',path.basename(dirname))
}
go().catch(e=>{console.error('校验失败',e.message.slice(0,166),e.stack.split('\n').filter(x=>x.includes('flow.cjs')).slice(0,3),sample.errors.slice(-1));process.exitCode=1}).finally(async()=>{await stop();server.closeAllConnections();server.close()})
