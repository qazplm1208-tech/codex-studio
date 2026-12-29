'use strict'
// 真实双服务、单机 Responses 回环和一次性工具屏障。报告只含预设名、采样档位和次数。
const fs=require('node:fs'),path=require('node:path'),http=require('node:http'),zlib=require('node:zlib')
const assert=require('node:assert/strict')
const {Bridge}=require('./test-bridge.cjs')
const {Compact,makeTrial,root,isolatedConfig}=require('./rust-archive-kit.cjs')
const {delay,reply}=require('./read-wire-kit.cjs')
const {websocket}=require('./wire-ws.cjs')
const has=f=>process.argv.includes('--'+f)
const variant=has('custom')?'custom':'official',ws=has('ws'),baseline=has('baseline')
const foreign=has('ordinary')||has('alias')
const negative=foreign||has('disabled')||has('unsupported')||has('non-desktop')
const a='gpt-6.3-astra',b='gpt-6.2-sol',priority='priority'
// 原版窗口在菜单切换时随 model、effort 一并回显这个已弃用的枚举。
const legacy={multiAgentMode:'explicitRequestOnly'}
const fixture={type:'function',name:'local_fence',description:'只在合成回环内放行一次',inputSchema:{type:'object',properties:{},additionalProperties:false},deferLoading:false}
const folder=makeTrial('step-settings'),home=path.join(folder,'home'),cwd=path.join(folder,'workspace')
fs.mkdirSync(home);fs.mkdirSync(cwd)
const program=isolatedConfig(root,folder,variant,{studioRevisions:{N01:false}})
const prefs=path.join(program,'live-compact.json'),ctl=new Compact(program,folder)
if(has('non-desktop'))delete process.env.CODEX_STUDIO_DESKTOP
else process.env.CODEX_STUDIO_DESKTOP='1'
const sockets=new Set()
const queue=[],tools=[],ends=[],warnings=[],frames=new Set(),errors=[],calls=new Set(),starts=[]
const report={variant,ws,baseline,negative,http:0,websocket:0,warm:0,warmChannels:[],edits:0,tools:0,answers:0,cancelled:0,samples:[]}
let bridge,serverSeq=0,thread,turn,prev,stage='开始',n=0
function accept(body,emit,end,channel){
 if(body.generate===false){
   if(ws)report.warmChannels.push(channel)
   const r={id:'local_warm_'+(++serverSeq),model:body.model,object:'response',created_at:Math.floor(Date.now()/1000),output:[]}
   emit({type:'response.created',response:{...r,status:'in_progress'}})
   emit({type:'response.completed',response:{...r,status:'completed',usage:{input_tokens:0,output_tokens:0,total_tokens:0}}})
   effective.set(r.id,body.reasoning?.effort);report.warm++;end();return
 }
 assert.ok(++n<96,'本机请求次数超限')
 const seq=++serverSeq
 let answered=false
 queue.push({seq,body,channel,send(tool){
   assert.ok(!answered,'禁止重复放行请求');answered=true
   reply({writeHead(){},end,write(line){
     const event=JSON.parse(line.split('\ndata: ')[1])
     if(event.response)event.response.model=body.model
     emit(event)
   }},seq,tool?{name:fixture.name}:body.input?.at(-1)?.type==='compaction_trigger'?{compact:true}:null)
 }})
}
const server=http.createServer(async(req,res)=>{
 if(req.socket.remoteAddress!=='127.0.0.1'||!req.url.endsWith('/responses')){res.writeHead(404);res.end();return}
 try{
  sockets.add(req.socket);report.http++
  const pieces=[];for await(const part of req)pieces.push(part)
  const buf=Buffer.concat(pieces),body=JSON.parse(req.headers['content-encoding']==='zstd'?zlib.zstdDecompressSync(buf):buf)
  res.writeHead(200,{'Content-Type':'text/event-stream','Cache-Control':'no-cache'})
  accept(body,e=>res.write('event: '+e.type+'\ndata: '+JSON.stringify(e)+'\n\n'),()=>res.end())
 }catch(e){errors.push('回环协议');res.destroy()}
})
if(ws)server.on('upgrade',(_,socket)=>sockets.add(socket))
else server.on('upgrade',(_,socket)=>socket.end('HTTP/1.1 426 Upgrade Required\r\nConnection: close\r\nContent-Length: 0\r\n\r\n'))
if(ws)websocket(server,(body,emit,channel)=>{report.websocket++;accept(body,emit,()=>{},channel)},frames,errors)
async function wait(predicate,name){
 const deadline=Date.now()+14000
 while(!predicate()&&!errors.length&&Date.now()<deadline)await delay(9)
 assert.ok(!errors.length&&predicate(),name+' 未到达或服务报错：'+errors.join('、'))
}
async function boot(){
 bridge=new Bridge(path.join(root,'engine/bin/codex.exe'),home,cwd,[],{...await ctl.adapter(variant),loopbackOnly:true})
 bridge.on('request',q=>{
   if(q.method==='item/tool/call'&&q.params.tool===fixture.name){tools.push(q);return}
   errors.push('意外请求');bridge.answer(q.id,null,'合成验收不可执行外部操作。')
 })
 bridge.on('event',e=>{
   if(e.method==='turn/started')starts.push(e.params.turn.id)
   if(e.method==='turn/completed')ends.push({id:e.params.turn.id,status:e.params.turn.status})
   if(e.method==='error')errors.push('引擎报错')
   if(e.method==='warning'){
     let m=String(e.params.message||'')
     if(m.includes('本轮'))warnings.push(m.includes('模型列表')?'model':m.includes('推理强度')?'effort':m.includes('速度')?'speed':'policy')
   }
 })
 await bridge.start()
}
async function stop(){
 if(!bridge)return
 bridge.stop()
 for(let i=0;i<130&&bridge.proc;i++)await delay(35)
 assert.ok(!bridge.proc,'旧服务尚未退出')
}
async function startThread(){
 const r=await bridge.rpc('thread/start',{cwd,historyMode:'paginated',threadSource:'user',model:a,serviceTier:null,
   approvalPolicy:'never',approvalsReviewer:'user',personality:'friendly',dynamicTools:[fixture]})
 return r.thread.id
}
async function start(label,params={}){
 stage=label;prev=null
 const r=await bridge.rpc('turn/start',{threadId:thread,summary:'none',...legacy,...params,input:[{type:'text',text:'只使用本地合成工具，禁止联网。',text_elements:[]}]})
 turn=r.turn.id
}
const initial={model:a,effort:'medium',serviceTier:null}
const comparable=body=>Object.fromEntries(['model','reasoning','service_tier','prompt_cache_key','prompt_cache_options',
 'instructions','tools','tool_choice','include','text','parallel_tool_calls','store','stream'].map(k=>[k,body[k]]))
const effective=new Map()
async function next(expected,choice,tier=null,seq){
 await wait(()=>queue.length>0,'模型采样')
 const x=queue.shift(),p=x.body
 assert.ok(starts.includes(turn),'请求不属于当前用户轮')
 const delta=!!p.previous_response_id,prior=prev?.body
 const attrs=p.input.filter(i=>i.type==='configuration_update').map(i=>i.reasoning?.effort)
 const level=attrs.at(-1)??(delta?effective.get(p.previous_response_id):undefined)??p.reasoning?.effort
 effective.set('local_reader_'+x.seq,level)
 const suffix=prior&&!delta?p.input.slice(prior.input.length):p.input
 const appended=suffix.filter(i=>i.type==='configuration_update').map(i=>i.reasoning?.effort)
 const key=typeof p.prompt_cache_key==='string'&&p.prompt_cache_key.length>0
 const same=prior?JSON.stringify(comparable(p))===JSON.stringify(comparable(prior)):null
 const prefix=prior&&!delta?prior.input.every((item,i)=>JSON.stringify(item)===JSON.stringify(p.input[i])):null
 const record={stage,turn:starts.indexOf(turn)+1,model:p.model,tier:p.service_tier??null,pin:p.reasoning?.effort,level,
    delta,key,same,prefix,append:appended,items:p.input.length,bytes:Buffer.byteLength(JSON.stringify(p.input)),
    extraMessages:suffix.filter(i=>i.type==='message').length,connections:sockets.size,channel:x.channel}
 report.samples.push(record)
 assert.equal(record.model,expected,'模型不符')
 assert.equal(record.level,choice,'生效强度不符')
 assert.equal(record.tier,tier,'服务档位不符')
 assert.ok(key,'缺少提示缓存键')
 if(prior){
   assert.ok(same,'本轮内改变了请求属性、工具、模型或缓存键')
   assert.ok(!suffix.some(i=>i.type==='additional_tools'),'已有轮次内不能替换工具表')
   if(ws){
     assert.ok(delta&&p.previous_response_id==='local_reader_'+prev.seq,'切换后未继续使用前一个响应')
     // 另一个线程可能在此刻完成独立预热。检查本轮两次采样实际收到帧的连接，
     // 而不是整个回环服务器曾经接入过的连接数。即使总数不变也不能换到已有的另一条。
     assert.ok(Number.isSafeInteger(x.channel)&&x.channel>0,'缺少接收此帧的连接标识')
     assert.equal(x.channel,prev.channel,'轮内重新建立或切换了连接')
   }else assert.equal(prefix,true,'既有输入前缀被改写')
   const expectedEdits=level===prev.level?[]:[level]
   assert.deepEqual(appended,expectedEdits,'未按实际变更追加唯一配置项')
 }
 if(seq!==undefined){
   const outputs=p.input.filter(i=>i.type==='function_call_output'&&i.call_id==='readcall_'+seq)
   assert.equal(outputs.length,1,'上一步工具结果丢失或重复')
   assert.ok(JSON.stringify(outputs).includes('local-ok-'+seq),'工具结果内容不符')
 }
 x.level=level;prev=x
 return x
}
async function barrier(x){
 x.send(true)
 await wait(()=>tools.length>0,'合成工具')
 const q=tools.shift()
 assert.ok(q.params.threadId===thread&&q.params.turnId===turn,'工具属于另一轮')
 assert.ok(!calls.has(q.params.callId)&&q.params.callId==='readcall_'+x.seq,'工具呼叫丢失或重复')
 calls.add(q.params.callId);report.tools++
 return ()=>{
   assert.ok(bridge.answer(q.id,{success:true,contentItems:[{type:'inputText',text:'local-ok-'+x.seq}]}))
   report.answers++
 }
}
async function finish(x){
 x.send(false)
 await wait(()=>ends.some(r=>r.id===turn),'用户轮完成')
 assert.ok(ends.some(r=>r.id===turn&&r.status==='completed'),'当前轮未正常完成')
}
async function edit(fields,id=thread){
 report.edits++
 await bridge.rpc('thread/settings/update',{threadId:id,...fields},6500)
}
function toggle(enabled){
 const cfg=JSON.parse(fs.readFileSync(prefs,'utf8'))
 cfg.studioRevisions.B10=enabled
 fs.writeFileSync(prefs,JSON.stringify(cfg))
}
async function follow(x,values,expected,level,tier=null){
 const release=await barrier(x)
 for(const v of values)await edit(v)
 release()
 return next(expected,level,tier,x.seq)
}
const active=!baseline&&!negative
async function desktopMenu(){
 thread=await startThread()
 await start('原版菜单',{...initial})
 let x=await next(a,'medium')
 x=await follow(x,[{model:a,effort:'high',...legacy}],a,active?'high':'medium')
 x=await follow(x,[{model:a,effort:'medium',...legacy}],a,'medium')
 x=await follow(x,[{model:b,effort:'medium',...legacy},{model:b,effort:'high',...legacy}],a,'medium')
 await finish(x)
 await start('原版菜单的新模型')
 await finish(await next(b,'high'))
}
async function handoff(){
 thread=await startThread()
 await start('在途与工具',{...initial})
 let x=await next(a,'medium')
 await edit({model:a,effort:'high'})
 ;(await barrier(x))()
 x=await next(a,active?'high':'medium',null,x.seq)
 x=await follow(x,[{model:a,effort:'medium',serviceTier:null}],a,'medium')
 for(const effort of ['low','medium','high','xhigh','max','medium']){
    x=await follow(x,[{effort}],a,active?effort:'medium')
 }
 const release=await barrier(x)
 await Promise.all(['low','high','medium','xhigh','low','high'].map(effort=>edit({effort})))
 release()
 x=await next(a,active?'high':'medium',null,x.seq)
 x=await follow(x,[{},{effort:null},{model:null},{model:a,effort:'high'}],a,x.level)
 x=await follow(x,[{model:b,effort:'low'}],a,x.level)
 x=await follow(x,[{effort:'medium'},{model:b,effort:'high'}],a,x.level)
 x=await follow(x,[{effort:'xhigh'}],a,x.level)
 await finish(x)
 await start('换模型的下一轮')
 await finish(await next(b,'xhigh'))
 await start('取消前的并发边界',{...initial})
 x=await next(a,'medium')
 await edit({effort:'low'})
 await finish(x)
 await start('没有后续采样')
 await finish(await next(a,'low'))
}
async function tiers(){
 await start('速度延后',{...initial})
 let x=await next(a,'medium')
 x=await follow(x,[{serviceTier:priority}],a,'medium')
 x=await follow(x,[{model:a,effort:'high',serviceTier:priority}],a,'medium')
 await finish(x)
 await start('同档回显')
 x=await next(a,'high',priority)
 x=await follow(x,[{model:a,effort:'medium',serviceTier:priority}],a,active?'medium':'high',priority)
 x=await follow(x,[{model:a,effort:'low'}],a,active?'low':'high',priority)
 x=await follow(x,[{effort:'high',serviceTier:null}],a,x.level,priority)
 x=await follow(x,[{effort:'medium'}],a,x.level,priority)
 await finish(x)
 await start('取消加速的下一轮')
 await finish(await next(a,'medium'))
 await start('本轮单独指定速度',{...initial,serviceTierForTurn:priority})
 x=await next(a,'medium',priority)
 x=await follow(x,[{effort:'low'}],a,'medium',priority)
 await finish(x)
 await start('单次速度不延续')
 await finish(await next(a,'low'))
}
async function modes(){
 await start('普通进入持续',{...initial})
 let x=await next(a,'medium')
 x=await follow(x,[{model:a,effort:'persistent'}],a,'medium')
 await finish(x)
 await start('持续退出和重入')
 x=await next(a,'disabled')
 for(const [effort,result] of [['medium','medium'],['high','high'],['persistent','disabled'],['medium','medium']]){
   x=await follow(x,[{model:a,effort}],a,active?result:'disabled')
 }
 await finish(x)
 await start('普通进入多代理',{...initial})
 x=await next(a,'medium')
 x=await follow(x,[{model:a,effort:'ultra'}],a,'medium')
 await finish(x)
 await start('退出多代理模式')
 x=await next(a,'xhigh')
 x=await follow(x,[{effort:'medium'}],a,active?'medium':'xhigh')
 await finish(x)
}
async function scope(){
 const overlapWarm=ws&&has('overlap-warm')
 let other=overlapWarm?null:await startThread()
 await start('跨会话',{...initial})
 let x=await next(a,'medium')
 let release=await barrier(x)
 if(overlapWarm){
   // 让新会话特意在旧会话等工具时预热，稳定重现「总连接数变化但旧会话未重连」。
   const before=report.warmChannels.length
   const prior=sockets.size
   other=await startThread()
   await wait(()=>report.warmChannels.length>before,'新会话的独立预热')
   const channel=report.warmChannels.at(-1)
   assert.ok(Number.isSafeInteger(channel)&&channel!==x.channel&&sockets.size>prior,'没有真正交错两条连接')
   report.overlap={active:x.channel,prewarm:channel,before:prior,after:sockets.size}
 }
 // 不应通过全局实验直接开放轮次改写；原生接口仍按旧设置拒绝。
 await assert.rejects(bridge.rpc('turn/settings/update',{threadId:thread,turnId:turn,effort:'high'}),
    e=>e.code===-32600&&e.message.includes('step_model_switching'))
 await edit({model:b,effort:'high',serviceTier:priority},other)
 release()
 x=await next(a,'medium',null,x.seq)
 // 同一菜单的回显不等于允许改审批、改摘要或扩大委派。
 for(const extra of [{approvalPolicy:'never'},{summary:'auto'},{multiAgentMode:'proactive'},{multiAgentMode:{custom:'本机合成'}}]){
   x=await follow(x,[{model:a,effort:'high',...legacy,...extra}],a,'medium')
 }
 await finish(x)
 thread=other
 await start('非运行目标')
 await finish(await next(b,'high',priority))
 await start('独立回退',{...initial})
 x=await next(a,'medium')
 toggle(false)
 x=await follow(x,[{effort:'high'}],a,'medium')
 toggle(true)
 x=await follow(x,[{effort:'low'}],a,active?'low':'medium')
 toggle(false)
 x=await follow(x,[{effort:'high'}],a,x.level)
 await finish(x)
 toggle(true)
 await start('保留线程偏好')
 await finish(await next(a,'high'))
 await start('未知型号及不支持的强度',{...initial})
 x=await next(a,'medium')
 x=await follow(x,[{model:'unknown-local-fixture',effort:'high'}],a,'medium')
 x=await follow(x,[{model:a,effort:'low'}],a,'medium')
 x=await follow(x,[{effort:'future-local-unknown'}],a,'medium')
 x=await follow(x,[{model:b,effort:'persistent'}],a,'medium')
 await edit({model:a,effort:'medium',serviceTier:null})
 await finish(x)
}
async function cancelResume(){
 await start('工具中断',{...initial})
 const x=await next(a,'medium')
 await barrier(x)
 await edit({model:a,effort:'high'})
 const count=n
 await bridge.rpc('turn/interrupt',{threadId:thread,turnId:turn})
 await wait(()=>ends.some(r=>r.id===turn&&r.status==='interrupted'),'取消')
 assert.equal(count,n,'取消后旧采样被重发')
 report.cancelled++
 await start('取消后的新轮')
 await finish(await next(a,'high'))
 stage='压缩';prev=null
 const before=starts.length
 await bridge.rpc('thread/compact/start',{threadId:thread})
 await wait(()=>starts.length===before+1,'独立压缩开始')
 turn=starts.at(-1)
 await wait(()=>queue.length>0,'压缩请求')
 const compact=queue.shift()
 compact.send(false)
 await wait(()=>ends.some(r=>r.id===turn&&r.status==='completed'),'压缩完成')
 await start('压缩之后')
 let y=await next(a,'high')
 y=await follow(y,[{model:a,effort:'medium'}],a,active?'medium':'high')
 await finish(y)
 await stop();await boot()
 await bridge.rpc('thread/resume',{threadId:thread,excludeTurns:true})
 await start('重开后')
 y=await next(a,'medium')
 // 已恢复的动态工具仅在同线程可用。
 y=await follow(y,[{model:a,effort:'high'}],a,active?'high':'medium')
 await finish(y)
}
async function alternatives(){
 thread=await startThread()
 const name=has('unsupported')?'gpt-5.6-sol':a
 await start('原生条件不满足',{model:name,effort:'medium',serviceTier:null})
 let x=await next(name,'medium')
 x=await follow(x,[{model:name,effort:'high'}],name,'medium')
 await finish(x)
 await start('退回原版时机')
 await finish(await next(name,'high'))
}
async function run(){
 await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve))
 const url='http://127.0.0.1:'+server.address().port+'/v1'
 fs.writeFileSync(path.join(home,'config.toml'),['model="'+a+'"','check_for_update_on_startup=false','cli_auth_credentials_store="ephemeral"',
  'sandbox_mode="read-only"',...(has('menu')?['model_reasoning_effort="medium"']:[]),'approval_policy="never"',...(has('disabled')?['features.reasoning_effort_override=false']:[]),
  'chatgpt_base_url="http://127.0.0.1:9"',...(foreign?['model_provider="local"','[model_providers.local]','name="'+(has('ordinary')?'本机普通':'OpenAI')+'"','requires_openai_auth=false','base_url="'+url+'"','wire_api="responses"','supports_websockets='+ws,'request_max_retries=0','stream_max_retries=0']:['model_provider="openai"','openai_base_url="'+url+'"']),
  '[feedback]','enabled=false','[analytics]','enabled=false'].join('\n'))
 await boot()
 if(negative)await alternatives()
 else{await desktopMenu();await handoff();await tiers();await modes();await scope();await cancelResume()}
 assert.equal(queue.length+tools.length+errors.length,0,'存在多余的请求、工具或错误')
 assert.equal(starts.length,ends.length,'用户轮次未闭合')
 assert.equal(starts.length,new Set(starts).size,'出现重复的用户轮次')
 assert.equal(report.tools,report.answers+report.cancelled,'工具响应次数不符')
 assert.equal(ws?report.http:report.websocket,0,'协议意外回落')
 assert.equal(n,report.samples.length+(negative?0:1),'意外的模型请求次数')
 const summary={...report,turns:starts.length,warnings,passed:true}
 if(has('json'))console.log(JSON.stringify(summary))
 else console.log('本轮强度：'+variant+' / '+(ws?'WS':'HTTP')+'，'+starts.length+' 轮，'+n+' 次模型请求，'+report.tools+' 次工具，'+report.edits+' 份设置，逐次核验通过。')
}

run().catch(e=>{
 console.error(JSON.stringify({...report,stage,failed:String(e.message).split('\n')[0].slice(0,124),line:String(e.stack).match(/cache-step\.cjs:(\d+)/)?.[1],warnings,passed:false}))
 process.exitCode=1
}).finally(async()=>{
 await stop();ctl.close()
 for(const s of frames)s.destroy()
 server.closeAllConnections()
 await new Promise(resolve=>server.close(resolve))
})
