'use strict'
require('node:fs').mkdirSync(require('node:path').join(__dirname,'.tmp'),{recursive:true})
const fs=require('node:fs'),path=require('node:path'),http=require('node:http'),zlib=require('node:zlib'),assert=require('node:assert/strict')
const root=path.resolve(process.env.LC_RUN_ROOT||path.resolve(__dirname,'../dist/Codex-0.177.4'))
const {Bridge}=require('./test-bridge.cjs')
const {Compact,isolatedConfig,sha}=require('./rust-archive-kit.cjs')
const trial=fs.mkdtempSync(path.join(__dirname,'.tmp/wire-')),home=path.join(trial,'home'),cwd=path.join(trial,'project')
for(const d of [home,cwd])fs.mkdirSync(d)
const baseline=process.argv.includes('--stock'),idle=ms=>new Promise(r=>setTimeout(r,ms))
// lc_generate_log 是客户端动态工具，不是已确认的只读命令。默认验证原样保留，
// 另用兼容样本覆盖旧投影、暂停、恢复和按编号回查的完整断言。
const compatibility=process.argv.includes('--legacy-dynamic')
const runtime=compatibility?isolatedConfig(root,trial,'official',{studioRevisions:{B17:false}}):root
const raw=Array.from({length:2000},(_,i)=>i===901?'中部证据：L902_PURPLE_CEDAR_970814':i===1350?'HTTP 503 Error: retry-3690':String(i).padStart(5,'0')+' 运行日志 version-42 task-pipeline daily detail and health check').join('\n')
const requests=[],events=[],toolCalls=[],problems=[]
let turn=0,b,threadId,compact,round=0,requestSeq=0
const bodyOf=x=>typeof x==='string'?x:Array.isArray(x)?x.map(c=>c.text??'').join('\n'):JSON.stringify(x||'')
const outputs=rows=>(rows||[]).filter(i=>i.type==='function_call_output'||i.type==='custom_tool_call_output').map(i=>({id:i.call_id,text:bodyOf(i.output)}))
const emit=(res,n,tool,args,txt='已完成本机上下文验证')=>{
 const write=e=>res.write('event: '+e.type+'\ndata: '+JSON.stringify(e)+'\n\n')
 const response={id:'resp_studio_'+n,object:'response',created_at:Math.floor(Date.now()/1000),model:'gpt-6.3-astra',status:'in_progress',output:[]}
 const item=tool?{type:'function_call',id:'fc_studio_'+n,call_id:'call_studio_'+n,name:tool,status:'in_progress',arguments:''}:
  {type:'message',role:'assistant',id:'msg_studio_'+n,content:[],status:'in_progress',phase:'final_answer'}
 res.writeHead(200,{'Content-Type':'text/event-stream','Cache-Control':'no-cache'})
 write({type:'response.created',response})
 write({type:'response.output_item.added',output_index:0,item})
 if(tool){
   item.arguments=JSON.stringify(args)
   write({type:'response.function_call_arguments.delta',item_id:item.id,output_index:0,delta:item.arguments})
 }else{
   write({type:'response.output_text.delta',item_id:item.id,output_index:0,content_index:0,delta:txt})
   item.content=[{type:'output_text',text:txt,annotations:[]}]
 }
 item.status='completed'
 write({type:'response.output_item.done',output_index:0,item})
 write({type:'response.completed',response:{...response,status:'completed',output:[item],usage:{input_tokens:7701,input_tokens_details:{cached_tokens:3100},output_tokens:45,total_tokens:7746}}})
 res.end()
}
const service=http.createServer(async(req,res)=>{
 try{
 const chunks=[];for await(const c of req)chunks.push(c)
 if(!req.url.endsWith('/responses')){res.writeHead(404);res.end();return}
 const bytes=Buffer.concat(chunks),payload=JSON.parse(req.headers['content-encoding']==='zstd'?zlib.zstdDecompressSync(bytes):bytes)
 const n=++requestSeq,items=payload.input||[],tools=JSON.stringify(payload.tools||[])
 const o=outputs(items)
 if(n===1)console.log('请求字段',Object.keys(payload),'输入类型',items.map(x=>x.type).slice(0,11))
 const q={n,items,o,hasRecall:tools.includes('live_compact_context')||JSON.stringify(items).includes('live_compact_context'),fixture:tools.includes('lc_generate_log')||JSON.stringify(items).includes('lc_generate_log')}
 requests.push(q)
 console.log('模型请求',n,'可回读',q.hasRecall,'有测试工具',q.fixture,'原文大小',o.map(k=>[k.id,k.text.length,k.text.includes('[shadow:'),k.text.includes('L902_PURPLE_CEDAR_970814')]))
 if(n>12)throw Error('超出测试请求上限')
 if(turn===1&&round++===0)return emit(res,n,'lc_generate_log',{})
 if(turn===1&&round===2&&!baseline&&q.hasRecall&&o.some(r=>r.text.includes('[shadow:')))return emit(res,n,'live_compact_context',{action:'read',target:'call_studio_1',query:'L902_PURPLE_CEDAR'})
 return emit(res,n)
 }catch(e){problems.push(e.message);res.writeHead(500);res.end()}
})
async function boot(){
 let adapter
 if(!baseline){
  compact=new Compact(runtime,trial,()=>{})
  assert.ok(compact.vault,compact.error)
  adapter=await compact.adapter('official')
  assert.ok(adapter,'未找到适配的运行时')
 }
 b=new Bridge(path.join(root,'engine/bin/codex.exe'),home,cwd,[],adapter)
 b.on('request',q=>{
   toolCalls.push(q.params?.tool||q.method)
   if(q.method==='item/tool/call'&&q.params.tool==='lc_generate_log')b.answer(q.id,{success:true,contentItems:[{type:'inputText',text:raw}]})
   else {problems.push('不应把本地归档请求交给原版界面');b.answer(q.id,null,'本测试仅允许本地生成日志')}
 })
 b.on('event',m=>{
  if(m.method==='error')problems.push((m.params.error?.message||'').slice(0,150))
  // 普通测试的用量只能由专用后端记录。
  if(m.method==='turn/completed')events.push(m.params.turn)
 })
 const info=await b.start()
 console.log('版本',info.userAgent.split(' ')[0])
}
async function send(n){
 turn=n;round=0
 const before=events.length
 const x=await b.rpc('turn/start',{threadId,input:[{type:'text',text:'本机验证_'+n,text_elements:[]}]})
 for(let i=0;i<240&&!events.slice(before).find(a=>a.id===x.turn.id);i++)await idle(100)
 const t=events.slice(before).find(a=>a.id===x.turn.id)
 assert.equal(t?.status,'completed','未完成，状态 '+t?.status+' '+problems.join('，').slice(0,200))
}
async function test(){
 await new Promise(ok=>service.listen(0,'127.0.0.1',ok))
 fs.writeFileSync(path.join(home,'config.toml'),['model_provider="local"','model="gpt-6.3-astra"','check_for_update_on_startup=false','sandbox_mode="read-only"','approval_policy="on-request"','[model_providers.local]','name="测试服务"','base_url="http://127.0.0.1:'+service.address().port+'/v1"','wire_api="responses"','supports_websockets=false','request_max_retries=0','stream_max_retries=0','[analytics]','enabled=false','[feedback]','enabled=false'].join('\n'))
 await boot()
 const start=await b.rpc('thread/start',{cwd,historyMode:'paginated',dynamicTools:[{type:'function',name:'lc_generate_log',description:'返回固定测试日志',inputSchema:{type:'object',properties:{},additionalProperties:false},deferLoading:false}]})
 threadId=start.thread.id
 await send(1)
 console.log('交互',toolCalls,'问题',problems);assert.ok(!toolCalls.includes('live_compact_context')&&!problems.length)
 const rows=await b.rpc('thread/turns/list',{threadId,limit:10,sortDirection:'desc',itemsView:'full'})
 const list=rows.data[0].items.find(m=>m.tool==='lc_generate_log')
 console.log('界面记录保留中部标记',JSON.stringify(list||{}).includes('L902_PURPLE_CEDAR_970814'))
 assert.ok(requests[0].fixture)
 assert.ok(requests[1].o.length)
 if(baseline){
    assert.equal(requests[0].hasRecall,false)
    console.log('原生回执摘要='+sha(requests[1].o[0].text))
    return
 }
 const status=compact.status(threadId)
 console.log('归档状态',status.stats,status.last?.reason)
 assert.equal(requests[0].hasRecall,true)
 const lookup=requests[1].o[0]
 if(!compatibility){
    assert.equal(requests.length,2,'不应对未知来源自动发起额外回读')
    // 固定引擎自身也会截短超长结果。对照本次相同输入的原版引擎，不能拿界面中的
    // 完整原件替代实际的模型输入；默认保护必须逐字节保留原生回执。
    const stock=require('node:child_process').spawnSync(process.execPath,['--no-warnings',__filename,'--stock'],
      {encoding:'utf8',timeout:60000,windowsHide:true})
    assert.equal(stock.status,0,'原版引擎基准调用失败')
    assert.equal(sha(lookup.text),/^原生回执摘要=([a-f0-9]{64})$/m.exec(stock.stdout)?.[1])
    assert.ok(!lookup.text.includes('[shadow:'))
    assert.ok(JSON.stringify(list).includes('L902_PURPLE_CEDAR_970814'))
    assert.equal(status.stats.count,0)
    assert.equal(status.reads,0)
    console.log('动态工具逐字保留原生回执，没有误缩或多余回读')
    return
 }
 assert.ok(lookup.text.includes('[shadow:'))
 assert.equal(lookup.text.includes('L902_PURPLE_CEDAR_970814'),false)
 assert.ok(requests[2].o.at(-1).text.includes('L902_PURPLE_CEDAR_970814'))
 assert.equal(lookup.text,requests[2].o[0].text)
 assert.ok(JSON.stringify(list).includes('L902_PURPLE_CEDAR_970814'))
 assert.equal(status.stats.ingress,1)
 assert.equal(status.reads,1)
 await send(2)
 assert.equal(requests.at(-1).o[0].text,lookup.text)
 await compact.action({id:threadId,kind:'pause'})
 await send(3)
 assert.equal(requests.at(-1).o[0].text.includes('[shadow:'),false)
 await compact.action({id:threadId,kind:'resume'})
 b.stop();for(let i=0;i<50&&b.proc;i++)await idle(100)
 compact.close();await boot()
 await b.rpc('thread/resume',{threadId,excludeTurns:true})
 await send(4)
 assert.equal(requests.at(-1).o[0].text,lookup.text)
 assert.equal(status.usage?.cachedInputTokens,3100);console.log('真实 App Server 和本地模型闭环验证完成',status.usage?.cachedInputTokens)
}
test().catch(e=>{console.log(e.message.slice(0,260),e.stack?.split('\n').slice(1,3));process.exitCode=1}).finally(()=>{b?.stop();compact?.close();service.closeAllConnections();service.close()})
