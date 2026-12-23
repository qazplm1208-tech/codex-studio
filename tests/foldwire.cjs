'use strict'
require('node:fs').mkdirSync(require('node:path').join(__dirname,'.tmp'),{recursive:true})
const fs=require('node:fs'),path=require('node:path'),http=require('node:http'),zlib=require('node:zlib'),assert=require('node:assert/strict')
const root=path.resolve(process.env.LC_RUN_ROOT||path.resolve(__dirname,'../dist/Codex-0.177.4')),ui=path.join(root,'desktop/resources/app')
const {Bridge}=require('./test-bridge.cjs')
const {Compact}=require(path.join(ui,'compact/controller.cjs'))
const trial=fs.mkdtempSync(path.join(__dirname,'.tmp/wire-')),home=path.join(trial,'home'),cwd=path.join(trial,'project')
for(const d of [home,cwd])fs.mkdirSync(d)
const baseline=process.argv.includes('--stock'),idle=ms=>new Promise(r=>setTimeout(r,ms))
const raw=Array.from({length:260},(_,i)=>i===151?'中部证据：L902_PURPLE_CEDAR_970814':i===158?'HTTP 503 Error: retry-3690':String(i).padStart(5,'0')+' 运行日志 version-42 task-pipeline daily detail and health check').join('\n')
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
 if(turn===1&&round++<3)return emit(res,n,'lc_generate_log',{})
 if(turn===2&&round++===0)return emit(res,n,'lc_generate_log',{})
 if(turn===2&&round===2){
    const tip=o.find(i=>i.text.includes('<live_compact_notice>'))
    console.log('工具结尾收到折叠提示',!!tip,'尾项',items.at(-1).type,'可折叠记录',compact.vault.list(threadId).map(x=>x.kind))
    if(tip){
      const match=tip.text.match(/ids 为 (\[[^\]]+\])/)
      if(!match)throw Error('提示没有可用的折叠编号')
      return emit(res,n,'live_compact_context',{action:'fold',ids:JSON.parse(match[1]),summary:'阶段一的工具已完成；调用返回的 HTTP 503 仍需下一轮验证。原始证据在本地归档。'})
    }
 }
 if(turn===2&&round===3){
   console.log('模型实际收到阶段摘要',o.some(z=>z.text.includes('阶段一的工具已完成')))
 }
 return emit(res,n)
 }catch(e){problems.push(e.message);res.writeHead(500);res.end()}
})
async function boot(){
 let adapter
 if(!baseline){
  compact=new Compact(root,trial,()=>{})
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
  if(m.method==='thread/tokenUsage/updated')compact?.track(m.params.threadId,{last:{inputTokens:270000,cachedInputTokens:200000,totalTokens:600000,outputTokens:15},modelContextWindow:258400})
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
 compact.vault.configure({mode:'penro',ingressMinTokens:64000,keepRounds:1})
 await send(1)
 await send(2)
 console.log('交互',toolCalls,'问题',problems);assert.ok(!toolCalls.includes('live_compact_context')&&!problems.length)
 const info=compact.status(threadId)
 console.log('阶段折叠结果',info.stats,info.last)
 assert.equal(info.stats.folds,1)
 assert.ok(requests.at(-1).o.some(x=>x.text.includes('阶段一的工具已完成')))
 const firstRead=compact.vault.tool(threadId,{action:'read',target:'call_studio_1',query:'L902_PURPLE_CEDAR'})
 assert.ok(firstRead.text.includes('970814'))
 console.log('模拟模型调用折叠、严格按阶段回读通过')
}
test().catch(e=>{console.log(e.message.slice(0,260),e.stack?.split('\n').slice(1,3));process.exitCode=1}).finally(()=>{b?.stop();compact?.close();service.closeAllConnections();service.close()})
