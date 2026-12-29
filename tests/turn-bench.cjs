'use strict'
// 对照真实应用服务的本地路径。合成 SSE 不模拟公网、排队、模型生成或计费。
// 每个工具轮都执行两次相同的模拟读取，不能通过省略工具调用来改善耗时。
const fs=require('node:fs'),path=require('node:path'),http=require('node:http')
const assert=require('node:assert/strict'),{performance}=require('node:perf_hooks'),zlib=require('node:zlib')
const {Bridge}=require('./test-bridge.cjs')
const {makeTrial,isolatedConfig,root:current}=require('./rust-archive-kit.cjs')
const model='gpt-6.3-astra',message='收到本机合成结果。'
const content=Array.from({length:240},(_,i)=>'独立工具样本 '+i.toString().padStart(4,'0')+' · 本次测试仅作回读与去重，测试内容不含项目文本。\n').join('')
function answer(res,id,tool){
 const response={id:'offline_'+id,object:'response',model,created_at:Math.floor(Date.now()/1000),status:'in_progress',output:[]}
 const push=e=>res.write('event: '+e.type+'\ndata: '+JSON.stringify(e)+'\n\n')
 res.writeHead(200,{'Content-Type':'text/event-stream','Cache-Control':'no-cache'})
 push({type:'response.created',response})
 const item=tool?{type:'function_call',id:'fn_'+id,call_id:'call_'+id,name:'read_file',status:'in_progress',arguments:''}:
   {type:'message',role:'assistant',id:'msg_'+id,content:[],status:'in_progress',phase:'final_answer'}
 push({type:'response.output_item.added',output_index:0,item})
 if(tool){
    item.arguments='{"number":1}'
    push({type:'response.function_call_arguments.delta',item_id:item.id,output_index:0,delta:item.arguments})
 }else{
    push({type:'response.output_text.delta',item_id:item.id,output_index:0,content_index:0,delta:message})
    item.content=[{type:'output_text',text:message,annotations:[]}]
 }
 item.status='completed'
 push({type:'response.output_item.done',output_index:0,item})
 const usage={input_tokens:41000,input_tokens_details:{cached_tokens:35000},output_tokens:240,output_tokens_details:{reasoning_tokens:110},total_tokens:41240}
 push({type:'response.completed',response:{...response,output:[item],status:'completed',usage}})
 res.end()
}
const delay=ms=>new Promise(ok=>setTimeout(ok,ms))
function stats(values){
 const data=values.slice().sort((a,b)=>a-b)
 const q=f=>+data[Math.ceil(f*data.length)-1].toFixed(2)
 return {p50:q(.5),p95:q(.95),n:data.length}
}
async function one(root,round){
 const sample=makeTrial('turn-bench'),home=path.join(sample,'home'),cwd=path.join(sample,'workspace'),lc=path.join(sample,'live-compact')
 for(const p of [home,cwd,lc])fs.mkdirSync(p)
 const version=JSON.parse(fs.readFileSync(path.join(root,'desktop/resources/app/package.json'),'utf8')).version
 assert.notEqual(JSON.parse(fs.readFileSync(path.join(root,'live-compact.json'),'utf8')).autoProbe,true)
 let turn,calls=0,toolCalls=0,previews=0,problems=[],lastSize=0,finalInputs=[]
 const server=http.createServer(async(req,res)=>{
   if(!req.url.endsWith('/responses')){res.writeHead(404);res.end();return}
   const chunks=[];for await(const bytes of req)chunks.push(bytes)
   const now=performance.now()
   if(!turn){res.writeHead(400);res.end();problems.push('未请求的模型调用');return}
   turn.arrivals.push(now-turn.start)
   const raw=Buffer.concat(chunks)
   const body=req.headers['content-encoding']==='zstd'?zlib.zstdDecompressSync(raw):raw
   if(body.includes('[shadow:repeat:'))previews++
   lastSize=body.length
  if(calls===69)finalInputs=JSON.parse(body).input
   const callTool=turn.tool&&turn.arrivals.length<=2
   answer(res,++calls,callTool)
 })
 await new Promise(ok=>server.listen(0,'127.0.0.1',ok))
 fs.writeFileSync(path.join(home,'config.toml'),[
  'model_provider="bench"','model="'+model+'"','sandbox_mode="read-only"','approval_policy="on-request"','check_for_update_on_startup=false',
  '[model_providers.bench]','name="本地合成用例"','base_url="http://127.0.0.1:'+server.address().port+'/v1"',
  'wire_api="responses"','supports_websockets=false','request_max_retries=0','stream_max_retries=0',
  '[analytics]','enabled=false','[feedback]','enabled=false'].join('\n'))
 // 这里的 read_file 是客户端构造的合成工具，专测旧版投影；B17 的真实操作对照在 compact-semantics 中。
 const service=root===current?isolatedConfig(root,sample,'official',{studioRevisions:{B17:false}}):root
 const bridge=new Bridge(path.join(root,'engine/bin/codex.exe'),home,cwd,[],{exe:path.join(service,'engine/bin/codex-studio-native.exe'),home:lc})
 bridge.on('request',q=>{
   if(q.method==='item/tool/call'&&q.params.tool==='read_file'){
     toolCalls++
     bridge.answer(q.id,{success:true,contentItems:[{type:'inputText',text:content}]})
   }else{problems.push(q.method);bridge.answer(q.id,null,'测试仅允许本机合成读取。')}
 })
 bridge.on('event',e=>{
   if(!turn)return
   if(e.method==='item/agentMessage/delta'&&turn.first==null)turn.first=performance.now()-turn.start
   if(e.method==='error')problems.push('服务错误')
   if(e.method==='turn/completed')turn.resolve(e.params.turn)
 })
 try{
   const start=performance.now();await bridge.start()
   const dynamicTools=[{type:'function',name:'read_file',description:'读取一份固定合成文本',inputSchema:{type:'object',properties:{number:{type:'integer'}},required:['number'],additionalProperties:false},deferLoading:false}]
   const {thread}=await bridge.rpc('thread/start',{cwd,historyMode:'paginated',dynamicTools})
   const setup=performance.now()-start
   const send=async(tool,i)=>{
      let timeout
      const done=new Promise((resolve,reject)=>{
        turn={tool,start:performance.now(),arrivals:[],resolve}
        timeout=setTimeout(()=>reject(Error('完整轮次超过时限')),30000)
      })
      try{
        const call=bridge.rpc('turn/start',{threadId:thread.id,model,effort:'high',input:[{type:'text',text:'合成回环验收 '+i,text_elements:[]}]})
        const [result,complete]=await Promise.all([call,done])
        const elapsed=performance.now()-turn.start
        assert.equal(complete.id,result.turn.id);assert.equal(complete.status,'completed')
        assert.equal(turn.arrivals.length,tool?3:1)
        assert.ok(turn.first!=null,'没有收到首段文本')
        const record={submit:turn.arrivals[0],first:turn.first,done:elapsed}
        turn=null
        return record
      }finally{clearTimeout(timeout)}
   }
   const cold=await send(false,0)
   const text=[],withTool=[]
   for(let i=0;i<21;i++)text.push(await send(false,i+1))
   const seed=await send(true,22)
   for(let i=0;i<15;i++)withTool.push(await send(true,i+23))
   assert.deepEqual(problems,[]);assert.equal(toolCalls,32);assert.equal(calls,70);assert.ok(previews>0,'未观察到真实归档预览')
   if(version==='0.177.4-c23'){
   const last=finalInputs.filter(x=>x.type==='function_call_output').map(x=>JSON.stringify(x.output))
   assert.equal(last.length,32)
   assert.ok(last[0].includes('[shadow:ingress:'),'首次读取应有可回读预览')
   assert.equal(last.filter(x=>x.includes('[shadow:repeat:')).length,31,'完全相同的读取不应反复发同一份预览')
   assert.equal(new Set(last.map(t=>t.match(/\[shadow:([^\]]+)\]/)?.[1])).size,32,'每次执行都应有独立的原文引用')
  }
  const measure=data=>Object.fromEntries(['submit','first','done'].map(k=>[k,stats(data.map(x=>x[k]))]))
   console.log(JSON.stringify({version,round,scenario:'合成同名工具 · B17 兼容路径',setup:+setup.toFixed(2),cold,seed,text:measure(text),withTool:measure(withTool),
     toolBytes:Buffer.byteLength(content),calls,toolCalls,previews,lastSize}))
 }finally{
   const proc=bridge.proc;bridge.stop()
   for(let i=0;proc&&proc.exitCode==null&&i<120;i++)await delay(50)
   server.closeAllConnections();server.close()
 }
}
async function run(){
 const old=process.env.LC_PREVIOUS_ROOT
 assert.ok(old&&path.isAbsolute(old),'需要 c7 对照版本的完整路径。')
 const rounds=Math.max(1,Math.min(10,Number(process.env.STUDIO_BENCH_ROUNDS||3)))
 for(let i=0;i<rounds;i++)for(const root of i%2?[current,old]:[old,current])await one(root,i)
}
run().catch(e=>{console.error('本机响应基准失败：',e.message.slice(0,160),e.stack.split('\n')[1]?.slice(-78));process.exitCode=1})
