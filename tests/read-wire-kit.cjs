'use strict'
// 只在独立目录和回环端口内驱动真实引擎。伪服务的 usage 只固定流程，不用来衡量命中率。
const fs=require('node:fs'),path=require('node:path'),http=require('node:http'),zlib=require('node:zlib')
const assert=require('node:assert/strict')
const {setTimeout:delay}=require('node:timers/promises')
const {Bridge}=require('./test-bridge.cjs')
const {Compact,root,makeTrial,isolatedConfig}=require('./rust-archive-kit.cjs')
const model='gpt-6.3-astra'
function reply(res,n,item,meter,transformations){
 const response={id:'local_reader_'+n,object:'response',model,created_at:Math.floor(Date.now()/1000),status:'in_progress',output:[]}
 const write=e=>res.write('event: '+e.type+'\ndata: '+JSON.stringify(e)+'\n\n')
 res.writeHead(200,{'Content-Type':'text/event-stream','Cache-Control':'no-cache'})
 write({type:'response.created',response})
 const id='reader_'+n,call_id='readcall_'+n
 if(item?.compact){
    item={type:'compaction',encrypted_content:'local_fixture_checkpoint_'+n}
 }else if(item?.exec||item?.patch){
    item={id,call_id,name:item.patch?'apply_patch':'exec',type:'custom_tool_call',status:'in_progress',input:item.patch||item.exec}
    write({type:'response.output_item.added',output_index:0,item:{...item,input:''}})
    write({type:'response.custom_tool_call_input.delta',item_id:id,output_index:0,delta:item.input})
 }else if(item?.search){
    item={type:'tool_search_call',call_id,execution:'client',arguments:{query:item.search}}
 }else if(item?.name){
    item={type:'function_call',name:item.name,namespace:item.namespace,id,call_id,status:'in_progress',arguments:JSON.stringify(item.args||{})}
    write({type:'response.output_item.added',output_index:0,item:{...item,arguments:''}})
    write({type:'response.function_call_arguments.delta',item_id:id,output_index:0,delta:item.arguments})
 }else{
    const answer=typeof item?.say==='string'?item.say:'离线测试结束'
    item={type:'message',role:'assistant',id,status:'in_progress',phase:'final_answer',content:[]}
    write({type:'response.output_item.added',output_index:0,item})
    write({type:'response.output_text.delta',item_id:id,content_index:0,output_index:0,delta:answer})
    item.content=[{type:'output_text',text:answer,annotations:[]}]
 }
 if(item.type!=='compaction')item.status='completed'
 write({type:'response.output_item.done',output_index:0,item})
 const input=22000+n*360
 write({type:'response.completed',response:{...response,status:'completed',output:[item],input_transformations:transformations,
    usage:meter||{input_tokens:input,input_tokens_details:{cached_tokens:12800},output_tokens:36,total_tokens:input+36}}})
 res.end()
}
function output(p){
 const value=(p.input||[]).findLast(x=>['custom_tool_call_output','function_call_output'].includes(x.type))?.output
 return typeof value==='string'?value:(value||[]).map(a=>a.text||'').join('\n')
}
async function play(options,route){
 const {variant='official',source=root,prefs={},extra=[],dynamicTools=[],answer,prepare,config=[]}=options
 const folder=makeTrial('read-wire'),home=path.join(folder,'home'),cwd=path.join(folder,'workspace')
 fs.mkdirSync(home);fs.mkdirSync(cwd)
 const runtime=isolatedConfig(source,folder,variant,prefs)
 const ctl=new Compact(runtime,folder)
 const data={folder,cwd,home,runtime,ctl,received:0,errors:[],events:[]}
 if(prepare)prepare(data)
 let problem,bridge
 const frames=new Set()
 async function dispatch(payload,res,headers){
  const n=++data.received
  if(n>Math.min(192,options.fixtureBudget??50))throw Error('合成回环请求次数超限')
  const next=await route(payload,n,data,headers)
  reply(res,n,next,options.meter?.(n),options.transformations?.(n))
 }
 const service=http.createServer(async(req,res)=>{
  try{
   if(!req.url.endsWith('/responses')){res.writeHead(404);res.end();return}
   if(options.ws&&!options.acceptHttp)throw Error('WebSocket 断开后意外回退到 HTTP')
   const pieces=[];for await(const chunk of req)pieces.push(chunk)
   const body=Buffer.concat(pieces),payload=JSON.parse(req.headers['content-encoding']==='zstd'?zlib.zstdDecompressSync(body):body)
   if(options.ws&&!options.acceptHttp(payload))throw Error('主会话不应回退到 HTTP')
   await dispatch(payload,res,req.headers)
  }catch(e){problem??=e;res.writeHead(500);res.end()}
 })
 if(options.ws){
  // 仅转换模拟服务的响应封装。交给断言的请求是网络上收到的原始帧，不补历史。
  data.ws={connections:0,warm:0}
  service.on('upgrade',()=>data.ws.connections++)
  require('./wire-ws.cjs').websocket(service,(payload,emit)=>{
   if(payload.generate===false){
    const id='local_warm_'+(++data.ws.warm)
    const response={id,model:payload.model,object:'response',created_at:Math.floor(Date.now()/1000),output:[]}
    emit({type:'response.created',response:{...response,status:'in_progress'}})
    emit({type:'response.completed',response:{...response,status:'completed',usage:{input_tokens:0,output_tokens:0,total_tokens:0}}})
    return
   }
   dispatch(payload,{writeHead(){},end(){},write(line){emit(JSON.parse(line.split('\ndata: ')[1]))}},{}).catch(e=>{problem??=e})
  },frames,data.errors)
 }
 try{
  await new Promise(ok=>service.listen(0,'127.0.0.1',ok))
  fs.writeFileSync(path.join(home,'config.toml'),['model_provider="local"','model="'+model+'"','check_for_update_on_startup=false',
    'sandbox_mode="read-only"','approval_policy="on-request"',...config,
    '[model_providers.local]','name="本机隔离用例"','base_url="http://127.0.0.1:'+service.address().port+'/v1"',
    'wire_api="responses"','supports_websockets='+Boolean(options.ws),'request_max_retries=0','stream_max_retries=0',
    ...(options.remoteCompact?['[model_providers.local.capabilities]','remote_compaction="v2"']:[]),
    '[analytics]','enabled=false','[feedback]','enabled=false'].join('\n'))
  bridge=new Bridge(path.join(source,'engine/bin/codex.exe'),home,cwd,extra,{...await ctl.adapter(variant),loopbackOnly:!!options.ws})
  bridge.on('request',q=>{
   if(answer?.(q,bridge,data))return
   if(variant==='custom'&&ctl.answer(bridge,q))return
   data.errors.push('意外客户端请求：'+q.method+' '+(q.params?.tool||''))
   bridge.answer(q.id,null,'本地验收禁止执行此操作')
  })
  bridge.on('event',e=>{
   if(e.method==='error')data.errors.push(String(e.params.error?.message||'未知错误').slice(0,120))
   if(e.method==='turn/completed')data.events.push([e.params.threadId,e.params.turn.status])
  })
  await bridge.start()
  const started=await bridge.rpc('thread/start',{cwd,historyMode:'paginated',dynamicTools,...options.threadSettings})
  data.thread=started.thread.id
  if(options.started)await options.started(started,bridge)
  await bridge.rpc('turn/start',{threadId:data.thread,model,effort:'medium',...options.turnSettings,input:[{type:'text',text:options.prompt||'本地阅读验证，禁止联网。',text_elements:[]}]})
  const end=Date.now()+Math.max(40000,Math.min(120000,options.localDeadlineMs??40000))
  while(!problem&&!data.events.some(([id])=>id===data.thread)&&Date.now()<end)await delay(30)
  if(problem)throw problem
  assert.deepEqual(data.errors,[])
  const expected=options.expectInterrupted?'interrupted':'completed'
  assert.ok(data.events.some(([id,status])=>id===data.thread&&status===expected),
    options.expectInterrupted?'没有收到主请求被用户中断的事件':'没有收到完整主请求')
  if(options.afterTurn)await options.afterTurn(data,bridge)
  if(problem)throw problem
  assert.deepEqual(data.errors,[])
  return data
 }finally{
  bridge?.stop()
  for(let i=0;i<120&&bridge?.proc&&bridge.proc.exitCode==null;i++)await delay(40)
  ctl.close()
  for(const socket of frames)socket.destroy()
  service.closeAllConnections()
  await new Promise(done=>service.close(done))
 }
}
module.exports={play,output,model,delay,reply}
