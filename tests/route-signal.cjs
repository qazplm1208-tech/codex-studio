'use strict'
// 真正的应用服务只连接本机模拟端点。握手字段故意与回包不同，确认不会误用于后续请求。
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path'),http=require('node:http')
const crypto=require('node:crypto'),zlib=require('node:zlib')
const {Bridge}=require('./test-bridge.cjs')
const root=process.env.LC_RUN_ROOT
const analysis=require(path.join(root,'desktop/resources/app/studio/route-analysis.cjs'))
const socketMode=process.argv.includes('--ws'),tmp=path.join(__dirname,'.tmp')
fs.mkdirSync(tmp,{recursive:true})
const work=fs.mkdtempSync(path.join(tmp,'route-wire-'))
const home=path.join(work,'home'),cwd=path.join(work,'project'),store=path.join(work,'local'),lc=path.join(store,'live-compact')
for(const d of [home,cwd,store,lc])fs.mkdirSync(d,{recursive:true})
for(const k of Object.keys(process.env))if(/^(CODEX_|OPENAI_|CHATGPT_|GITHUB_TOKEN|GH_TOKEN)/i.test(k))delete process.env[k]
process.env.LOCALAPPDATA=path.join(work,'appdata')
const target='gpt-6.3-astra',alt='gpt-6-luna',hint='gpt-6.2-sol',marker='SYNTHETIC_ONLY_NOT_IN_LOG_'+crypto.randomUUID()
const wait=n=>new Promise(resolve=>setTimeout(resolve,n))
const frames=new Set(),errors=[],done=[]
let serverId=0,total=0,wsCount=0,httpCount=0
function reply(payload,emit){
 const warm=payload.generate===false
 const n=warm?-1:++total
 const r={id:'response_local_'+(++serverId),object:'response',created_at:Math.floor(Date.now()/1000),status:'in_progress',output:[],
   ...(n===3?{}:{model:n===2||n===4?alt:target}),service_tier:'default',
   ...(n===1||n===4?{headers:{'openai-model':target}}:{})}
 emit({type:'response.created',response:r})
 const item={type:'message',id:'item_'+serverId,role:'assistant',status:'completed',phase:'final_answer',content:[{type:'output_text',text:'测试通过',annotations:[]}]}
 const usage={input_tokens:8123+n,input_tokens_details:{cached_tokens:7654},output_tokens:90,total_tokens:8213+n}
 if(!warm){
   emit({type:'response.output_item.added',output_index:0,item:{...item,status:'in_progress',content:[]}})
   emit({type:'response.output_text.delta',output_index:0,item_id:item.id,content_index:0,delta:'测试通过'})
   emit({type:'response.output_item.done',output_index:0,item})
 }
 if(n===5){
   emit({type:'response.incomplete',response:{...r,status:'incomplete',incomplete_details:{reason:'interrupted'},usage,output:[item]}})
 }else emit({type:'response.completed',response:{...r,status:'completed',usage,output:warm?[]:[item]}})
}
const server=http.createServer(async(req,res)=>{
 if(!req.url.endsWith('/responses')){res.writeHead(404);res.end();return}
 try{
   httpCount++
   const data=[];for await(const c of req)data.push(c)
   const buf=Buffer.concat(data)
   const body=JSON.parse((req.headers['content-encoding']==='zstd'?zlib.zstdDecompressSync(buf):buf).toString('utf8'))
   res.writeHead(200,{'Content-Type':'text/event-stream',...(total===0?{'openai-model':target}:{})})
   reply(body,x=>res.write('event: '+x.type+'\ndata: '+JSON.stringify(x)+'\n\n'));res.end()
 }catch(e){errors.push(e.message.slice(0,90));res.end()}
})
// 测试用标准 WebSocket 文本帧。上限 8 MiB，不接受非回环连接或任何外部请求。
function send(socket,type,body){
 const bytes=Buffer.from(body),large=bytes.length>=126
 assert.ok(bytes.length<65536)
 const head=large?Buffer.from([128|type,126,bytes.length>>8,bytes.length&255]):Buffer.from([128|type,bytes.length])
 socket.write(Buffer.concat([head,bytes]))
}
server.on('upgrade',(req,socket,head)=>{
 if(!socketMode||socket.remoteAddress!=='127.0.0.1'||!req.url.endsWith('/responses')){socket.destroy();return}
 frames.add(socket);socket.on('error',()=>{});socket.once('close',()=>frames.delete(socket))
 const accept=crypto.createHash('sha1').update(req.headers['sec-websocket-key']+'258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest('base64')
 socket.write('HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: '+accept+'\r\nopenai-model: '+hint+'\r\n\r\n')
 let remaining=head,segments=[]
 socket.on('data',chunk=>{
   try{
    remaining=Buffer.concat([remaining,chunk])
    while(remaining.length>=2){
      const opcode=remaining[0]&15,last=!!(remaining[0]&128),mask=remaining[1]&128
      let length=remaining[1]&127,offset=2
      if(length===126){if(remaining.length<4)return;length=remaining.readUInt16BE(2);offset=4}
      else if(length===127){if(remaining.length<10)return;length=Number(remaining.readBigUInt64BE(2));offset=10}
      assert.ok(mask&&length<=8*1024*1024)
      if(remaining.length<offset+length+4)return
      const key=remaining.subarray(offset,offset+4)
      offset+=4
      const part=Buffer.from(remaining.subarray(offset,offset+length))
      for(let i=0;i<part.length;i++)part[i]^=key[i%4]
      remaining=remaining.subarray(offset+length)
      if(opcode===8){socket.end();return}
      if(opcode===9){send(socket,10,part);continue}
      if(opcode===10)continue
      segments.push(part);if(!last)continue
      const text=Buffer.concat(segments).toString('utf8');segments=[]
      const body=JSON.parse(text)
      if(body.type!=='response.create')continue
      wsCount++;reply(body,d=>send(socket,1,JSON.stringify(d)))
    }
   }catch(e){errors.push(e.name);socket.destroy()}
 })
})
const bridge=new Bridge(path.join(root,'engine/bin/codex.exe'),home,cwd,[],
 {home:lc,exe:path.join(root,'engine/bin/codex-studio-native.exe')})
bridge.on('event',m=>{if(m.method==='turn/completed')done.push(m.params.turn)})
bridge.on('request',q=>bridge.answer(q.id,null,'仅测试本机回包'))
async function run(){
 await new Promise(ok=>server.listen(0,'127.0.0.1',ok))
 fs.writeFileSync(path.join(home,'config.toml'),['model_provider="local"','model="'+target+'"','check_for_update_on_startup=false',
  'sandbox_mode="read-only"','approval_policy="on-request"','[model_providers.local]','name="验收"','base_url="http://127.0.0.1:'+server.address().port+'/v1"',
  'wire_api="responses"','supports_websockets='+String(socketMode),'stream_max_retries=0','request_max_retries=0','[analytics]','enabled=false'].join('\n'))
 await bridge.start()
 const x=await bridge.rpc('thread/start',{cwd,historyMode:'paginated'}),threadId=x.thread.id
 for(let i=0;i<4;i++){
  const n=await bridge.rpc('turn/start',{threadId,input:[{type:'text',text:marker+' '+i,text_elements:[]}]})
  for(let j=0;j<240&&!done.some(v=>v.id===n.turn.id);j++)await wait(55)
  assert.equal(done.find(v=>v.id===n.turn.id)?.status,'completed')
 }
 assert.equal(total,4)
 assert.equal(errors.length,0)
 if(socketMode){assert.ok(wsCount>=4);assert.equal(httpCount,0)}
 else{assert.equal(wsCount,0);assert.equal(httpCount,4)}
 const r=await analysis.inspect({store},{probeModel:target,lowerModel:alt},{range:'1h',role:'all'})
 assert.equal(r.all.total,4)
 const samples=r.recent.slice().sort((a,b)=>a.input-b.input)
 const tags=samples.map(v=>v.observation)
 console.log('链路',socketMode?'WebSocket':'HTTP','样本分类',tags.join(' / '))
 assert.deepEqual(tags,['consistent','lower','unknown','conflict'])
 assert.ok(samples.every(x=>x.transport===(socketMode?'ws':'http')))
 assert.ok(samples.every(x=>x.firstTextMs!==null&&x.firstTextMs<=x.durationMs))
 assert.equal(r.all.known,3);assert.equal(r.all.headerMismatch,0)
 assert.equal(r.all.mismatch,1);assert.equal(r.all.lower,1);assert.equal(r.all.conflict,1)
 assert.equal(r.all.pct,33.3);assert.equal(r.all.missing,1)
 if(socketMode){assert.ok(samples.some(v=>v.connection===hint));assert.ok(samples.some(v=>v.reused))}
 // 上游可把 interrupted 映射为要求继续的已计量响应，不能当成真正失败，也不能算正常完成。
 const interrupted=await bridge.rpc('turn/start',{threadId,input:[{type:'text',text:marker+' 继续',text_elements:[]}]})
 for(let j=0;j<240&&!done.some(v=>v.id===interrupted.turn.id);j++)await wait(55)
 assert.equal(done.find(v=>v.id===interrupted.turn.id)?.status,'completed')
 const resumed=await analysis.inspect({store},{probeModel:target,lowerModel:alt},{range:'1h',role:'all'})
 assert.equal(resumed.all.interrupted,1)
 assert.equal(resumed.all.unknownEnd,0);assert.equal(resumed.all.unavailable,0)
 assert.equal(resumed.flows.length,1);assert.equal(resumed.flows[0].finish,'interrupted')
 assert.equal(resumed.all.total,total);assert.ok(total>=5&&total<=6)
 assert.equal(errors.length,0)
 console.log('真实流中断分类通过：',socketMode?'WebSocket':'HTTP','中断 1 条，未失败，本机累计',total)
 const dir=path.join(lc,'usage-v1')
 for(const f of fs.readdirSync(dir)){
  const data=fs.readFileSync(path.join(dir,f),'utf8')
  for(const privateText of [marker,home,threadId,'response_local_','测试通过'])assert.ok(!data.includes(privateText))
 }
 console.log((socketMode?'WebSocket':'HTTP')+' 逐响应观测通过：一致、变更、缺报、冲突、时延与内容隔离。')
}
run().catch(e=>{console.error('路由验收失败',e.message.slice(0,152),e.stack.split('\n').find(x=>x.includes('route-signal'))?.slice(-83),errors.slice(-1));process.exitCode=1})
.finally(()=>{bridge.stop();for(const s of frames)s.destroy();server.closeAllConnections();server.close()})
