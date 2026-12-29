'use strict'
// 隔离的回环模型：只检查真实 App Server 发出的前缀，不把模拟 token 数当作线上命中率。
const fs=require('node:fs'),path=require('node:path'),http=require('node:http'),zlib=require('node:zlib')
const crypto=require('node:crypto'),assert=require('node:assert/strict')
const {Bridge}=require('./test-bridge.cjs')
const args=process.argv.slice(2),variant=args.includes('--custom')?'custom':'official'
const trigger=args.includes('--background')?'background':args.includes('--inline')?'inline':'manual'
const scenario=args.find(x=>x.startsWith('--history='))?.slice(10)||'upgrade'
const observe=args.includes('--observe'),onlyStock=scenario==='stock'
const style=require('./style-contract.cjs')
const fromC9=['c9','c9-cross','c9-custom','c9-text'].includes(scenario)
const root=path.resolve(process.env.LC_RUN_ROOT||path.join(__dirname,'../dist/Codex-0.177.4'))
const {Compact,isolatedConfig}=require('./rust-archive-kit.cjs')
const stableOff=args.includes('--stable-off'),replacement=args.includes('--changed-context')
const contextMark='只用新的合成开发者段验证旧段没有覆盖它。'
const model='gpt-6.3-astra'
const tick=ms=>new Promise(ok=>setTimeout(ok,ms))
const digest=v=>crypto.createHash('sha256').update(typeof v==='string'?v:JSON.stringify(v)??'undefined').digest('hex')
const size=v=>Buffer.byteLength(JSON.stringify(v))
const trial=require('./trial-scope.cjs').makeTrial('prefix'),home=path.join(trial,'home'),cwd=path.join(trial,'project')
for(const d of [home,cwd])fs.mkdirSync(d)
for(const name of ['OPENAI_API_KEY','CODEX_API_KEY','CODEX_ACCESS_TOKEN','GH_TOKEN','GITHUB_TOKEN'])delete process.env[name]
const requests=[],events=[],errors=[]
let customSource
let bridge,ctl,stage='seed',id,calls=0,compacted=false,meta,seq=0
const testRaw=Array.from({length:90},(_,i)=>'SYNTHETIC_'+i+' 独立的只读工具测试正文，不访问用户文件。第'+i+'行。').join('\n')
const slow=args.includes('--long'),marker='用户文本校验_'+crypto.randomBytes(6).toString('hex')
const pasted=style.previous+'\n'+style.notice(style.previous)
const seedText=marker+(scenario==='c9-text'?'\n'+pasted:'')+(slow?'\n'+Array.from({length:6900},(_,i)=>('第'+i+'条限定长度的离线演练记录。检查较长历史中的原文引用和上下文顺序，不读取或改动用户文件。').repeat(3)).join('\n'):'')
const custom='仅用于模拟、由用户指定的基础段。'+marker
const chain=args.includes('--multi')?Array.from({length:5},(_,i)=>'保留用户消息 '+i+' <multi_agent_role>这只是正文，不是角色。</multi_agent_role>'):[]
function sendSSE(res,n,item,high=false){
 const response={id:'fixture_'+n,object:'response',model,created_at:Math.floor(Date.now()/1000),status:'in_progress',output:[]}
 const write=e=>res.write('event: '+e.type+'\ndata: '+JSON.stringify(e)+'\n\n')
 res.writeHead(200,{'Content-Type':'text/event-stream','Cache-Control':'no-store'})
 write({type:'response.created',response})
 if(item.type==='message'){
   write({type:'response.output_item.added',output_index:0,item:{...item,content:[],status:'in_progress'}})
   write({type:'response.output_text.delta',item_id:item.id,content_index:0,output_index:0,delta:item.content[0].text})
 }else if(item.type==='function_call'){
   write({type:'response.output_item.added',output_index:0,item:{...item,arguments:'',status:'in_progress'}})
   write({type:'response.function_call_arguments.delta',item_id:item.id,output_index:0,delta:item.arguments})
 }
 write({type:'response.output_item.done',output_index:0,item})
 const input_tokens=high?(trigger==='background'?140000:805000):8000
 const usage={input_tokens,input_tokens_details:{cached_tokens:0},output_tokens:40,total_tokens:input_tokens+40}
 write({type:'response.completed',response:{...response,status:'completed',output:[item],usage}})
 res.end()
}
const server=http.createServer(async(req,res)=>{
 try{
  if(!req.url.endsWith('/responses')){res.writeHead(404);res.end();return}
  const chunks=[];for await(const b of req)chunks.push(b)
  const data=Buffer.concat(chunks)
  const q=JSON.parse(req.headers['content-encoding']==='zstd'?zlib.zstdDecompressSync(data):data)
  const input=q.input,comp=input?.at(-1)?.type==='compaction_trigger'
  const n=++seq
  assert.ok(n<=30,'意外生成了过多请求')
  requests.push({n,q,comp,stage})
  if(comp)return sendSSE(res,n,{type:'compaction',encrypted_content:'compact_fixture_'+n})
  if(stage==='run'&&!args.includes('--no-tools')&&calls<2){
   calls++
   return sendSSE(res,n,{type:'function_call',name:'read_file',id:'fixture_call_'+n,call_id:'read_'+calls,arguments:JSON.stringify({n:calls}),status:'completed'})
  }
  const high=stage==='run'&&trigger!=='manual'&&!requests.some(r=>r.comp)
  if(high&&trigger==='inline'){
    return sendSSE(res,n,{type:'function_call',name:'read_file',id:'fixture_call_'+n,call_id:'continue_once',arguments:JSON.stringify({n:3}),status:'completed'},true)
  }
  return sendSSE(res,n,{type:'message',role:'assistant',id:'a_'+n,phase:'final_answer',status:'completed',content:[{type:'output_text',text:'已完成第'+n+'次本地验证',annotations:[]}]},high)
 }catch(e){errors.push(e.name);res.writeHead(500);res.end()}
})
async function close(){
 if(bridge){
   const b=bridge;bridge=null;b.stop()
   for(let i=0;i<150&&b.proc&&b.proc.exitCode==null&&b.proc.signalCode==null;i++)await tick(60)
   assert.ok(!b.proc||b.proc.exitCode!=null||b.proc.signalCode!=null,'上个测试程序未退出')
 }
 ctl?.close();ctl=null
}
async function boot(kind){
 await close()
 const cfg=['model_provider="local"','model="'+model+'"','model_context_window=872000','check_for_update_on_startup=false','approval_policy="on-request"','sandbox_mode="read-only"']
 if(replacement&&kind==='current')cfg.push('developer_instructions='+JSON.stringify(contextMark))
 if(trigger==='inline')cfg.push('model_auto_compact_token_limit=700000')
 if(kind==='catalog'||kind==='first'){
  const c=JSON.parse(fs.readFileSync(process.env.TEST_CATALOG,'utf8')).models.find(x=>x.slug===model)
  if(kind==='first'){
   const s=fs.readFileSync(process.env.TEST_BASE,'utf8').replace(/^\uFEFF/,'')
   assert.equal(digest(s),'59f5788114af47961b07cded079de3b32a7fcbf57b2237454326da95eb451f2b')
   c.model_messages.instructions_template=s
  }
  const dest=path.join(home,'catalog.json');fs.writeFileSync(dest,JSON.stringify({models:[c]}))
  cfg.push('model_catalog_json='+JSON.stringify(dest))
 }
 cfg.push('[model_providers.local]','name="回环测试"','base_url="http://127.0.0.1:'+server.address().port+'/v1"','wire_api="responses"','supports_websockets=false','request_max_retries=0','stream_max_retries=0','[model_providers.local.capabilities]','remote_compaction="v2"','[analytics]','enabled=false','[feedback]','enabled=false')
 if(trigger==='background'&&(kind==='current'||onlyStock))cfg.push('[features.async_compaction]','enabled=true','model_async_compact_threshold_percent=10')
 fs.writeFileSync(path.join(home,'config.toml'),cfg.join('\n'))
 let adapter
 if(kind==='current'||kind==='previous'){
   let source=root
   // 这里的 read_file 是客户端构造的合成工具，专测旧版投影；B17 的真实操作对照在 compact-semantics 中。
   if(kind==='current'&&(stableOff||!args.includes('--no-tools'))){
     customSource??=isolatedConfig(root,trial,variant,{...(stableOff?{stableCompactPrefix:false}:{}),...(!args.includes('--no-tools')?{studioRevisions:{B17:false}}:{})})
     source=customSource
   }
   if(kind==='previous'&&scenario==='c11'){
    assert.ok(process.env.STUDIO_C11_ROOT,'需要独立的 c11 对照载荷')
    source=path.resolve(process.env.STUDIO_C11_ROOT)
    assert.equal(JSON.parse(fs.readFileSync(path.join(source,'desktop/resources/app/package.json'),'utf8')).version,'0.177.4-c11')
  }else if(kind==='previous'&&scenario==='c10'){
    assert.ok(process.env.STUDIO_C10_ROOT,'需要独立的 c10 对照载荷')
    source=path.resolve(process.env.STUDIO_C10_ROOT)
    assert.equal(JSON.parse(fs.readFileSync(path.join(source,'desktop/resources/app/package.json'),'utf8')).version,'0.177.4-c10')
   }else if(kind==='previous'){
    assert.ok(process.env.STUDIO_C9_ROOT,'跨版验证需要 STUDIO_C9_ROOT 指向独立 c9 程序')
    source=path.resolve(process.env.STUDIO_C9_ROOT)
    const meta=JSON.parse(fs.readFileSync(path.join(source,'desktop/resources/app/package.json'),'utf8').replace(/^\uFEFF/,''))
    assert.equal(meta.version,'0.177.4-c9','前一版必须是 c9')
   }
   ctl=new Compact(source,trial,()=>{})
   adapter=await ctl.adapter(variant)
   assert.ok(adapter,'无法启动测试版服务')
 }
 bridge=new Bridge(path.join(root,'engine/bin/codex.exe'),home,cwd,[],adapter)
 bridge.on('request',m=>{
  if(m.method==='item/tool/call'&&m.params.tool==='read_file'){
   return bridge.answer(m.id,{success:true,contentItems:[{type:'inputText',text:'Script completed\nWall time 0.03 seconds\nOutput:\n'},{type:'inputText',text:testRaw}]})
  }
  if(variant==='custom'&&ctl?.answer(bridge,m))return
  errors.push(m.method);bridge.answer(m.id,null,'测试只支持本地模拟读取')
 })
 bridge.on('event',m=>{
  if(m.method==='turn/completed')events.push(m.params.turn)
  if(m.method==='error')errors.push(m.params.error?.code||'返回错误')
  if(m.method==='item/completed'&&m.params.item?.type==='contextCompaction')compacted=true
 })
 await bridge.start()
}
async function turn(name,text){
 stage=name
 const t=await bridge.rpc('turn/start',{threadId:id,model,effort:'persistent',input:[{type:'text',text,text_elements:[]}]})
 for(let i=0;i<450&&!events.find(v=>v.id===t.turn.id);i++)await tick(65)
 assert.ok(events.find(v=>v.id===t.turn.id)?.status==='completed','本次测试轮次未完成')
}
function label(row){
 if(!row)return '缺少'
 return row.type==='message'?(row.internal_chat_message_metadata_passthrough?.content_item_kinds?.[0]||row.role):row.type
}
function effectiveTemplate(){
 if(scenario==='c9-custom')return style.previous
 return scenario==='custom'?custom:style.current
}
function compare(){
 const i=requests.findIndex(r=>r.comp)
 assert.ok(i>0,'未捕获压缩请求')
 assert.equal(requests[i-1].stage,'run','压缩发生在会话迁移之前')
 const x=requests[i-1].q,y=requests[i].q
 const a=x.input,b=y.input
 let j=0
 while(j<a.length&&j<b.length&&digest(a[j])===digest(b[j]))j++
 const controls=['model','instructions','tools','parallel_tool_calls','text','prompt_cache_key','prompt_cache_retention','prompt_cache_options']
 const changed=controls.filter(k=>digest(x[k])!==digest(y[k]))
 const tools=arr=>arr.filter(v=>['custom_tool_call_output','function_call_output'].includes(v.type))
 const refs=arr=>tools(arr).filter(v=>JSON.stringify(v).includes('[shadow:')).length
 const base=arr=>arr.find((v,i)=>label(v)==='model.base_instructions'||(v?.role==='developer'&&i===1&&arr[0]?.type==='additional_tools'))?.content?.[0]?.text
 const projectedBase=base(a),compactBase=base(b)
 const shape={入口:variant,历史:scenario,触发:trigger,普通项:a.length,压缩项:b.length,相同前缀项:j,首差:j===a.length?'无':label(a[j])+'/'+label(b[j]),
    指令字节:[Buffer.byteLength(projectedBase||''),Buffer.byteLength(compactBase||'')],预览数:[refs(a),refs(b)],控制项差异:changed,
    普通前缀字节:size(a),完全一致:j===a.length&&changed.length===0}
 console.log('实际请求前缀',JSON.stringify(shape))
 if(observe)return
 if(fromC9){
   const seed=requests.find(r=>r.stage===(scenario==='c9-cross'?'middle':'seed'))
   assert.ok(seed,'未收到 c9 请求')
   style.checkInput(seed.q.input,style.previous)
 }
 if(!onlyStock){
   const expected=effectiveTemplate()
   for(const row of requests.filter(r=>r.stage==='run'||r.comp||scenario==='fresh')){
     style.checkInput(row.q.input,expected)
     require('./workspace-contract.cjs').inspect(row.q.input)
     if(scenario==='c9-text'){
       const lines=row.q.input.filter(x=>x.type==='message'&&x.role==='user').flatMap(x=>x.content.map(c=>c.text))
       assert.equal(lines.filter(s=>s?.includes(pasted)).length,1,'用户粘贴的旧指令或完整通知被替换')
     }
   }
 }
 if(['upgrade','first','catalog','cross','c9','c9-cross','c9-text'].includes(scenario)){
   const old=base(requests[0].q.input)
   assert.ok(old&&projectedBase&&compactBase,'未覆盖增量工具下的旧基础段')
   assert.notEqual(digest(old),digest(projectedBase),'普通请求没有迁移旧基础段')
   assert.equal(digest(projectedBase),digest(compactBase),'压缩请求未采用相同的基础段')
 }
 if(scenario==='custom')assert.equal(digest(projectedBase),digest(base(requests[0].q.input)),'自定义指令被刷新')
 assert.ok(a.length>1&&b.length>a.length,'压缩请求应在历史后追加触发项')
 assert.ok(j===a.length,'压缩前缀与紧邻的普通请求不同，首差位于第 '+(j+1)+' 项')
 assert.equal(changed.length,0,'模型、工具或缓存设置与普通请求不同')
 assert.equal(b.at(-1)?.type,'compaction_trigger')
 assert.equal(b.filter(v=>v.type==='compaction_trigger').length,1)
 assert.ok(JSON.stringify(b).includes(marker),'失败：模拟用户指令丢失')
 if(!onlyStock&&!args.includes('--no-tools')){
   assert.ok(refs(a)>0,'未覆盖工具去重路径')
   assert.equal(refs(b),refs(a),'压缩请求不应还原已发出的工具预览或改写新输出')
 }
 if(scenario==='custom')assert.ok(JSON.stringify(b).includes(custom),'自定义基础指令未保留')
}
function compareHead(){
 const i=requests.findIndex(r=>r.comp)
 const before=requests[i-1].q
 const next=requests.slice(i+1).find(r=>r.q.input.some(x=>x.type==='compaction'))?.q
 assert.ok(next,'新窗口未带着检查点继续')
 let common=0
 while(common<before.input.length&&common<next.input.length&&digest(before.input[common])===digest(next.input[common]))common++
 const items=next.input
 const tags=items.map(v=>v.id).filter(Boolean)
 assert.equal(new Set(tags).size,tags.length,'同一请求内的标识应保持唯一')
 const users=items.filter(x=>x.type==='message'&&x.role==='user').flatMap(x=>x.content.map(c=>c.text)).filter(Boolean)
 assert.equal(users.filter(x=>x.includes(marker)).length,1,'原始用户标识应在新窗口中出现一次')
 assert.ok(users.indexOf(seedText)>=0&&users.indexOf(seedText)<users.indexOf('继续验证，勿使用外部工具'),'用户消息的先后顺序或原文发生了变化')
 if(chain.length){
   assert.deepEqual(users.filter(t=>chain.includes(t)),chain,'多轮保留的原文必须按旧顺序出现且只出现一次')
   assert.ok(!items.some(x=>x.role==='developer'&&x.content?.some(c=>c.text.includes('这只是正文'))),'原始消息不能被升级成指令')
 }
 assert.equal(before.prompt_cache_key,next.prompt_cache_key,'不应修改缓存键')
 assert.notEqual(before.client_metadata?.['x-codex-window-id'],next.client_metadata?.['x-codex-window-id'],'真实窗口应当正常更换')
 assert.equal(items.filter(x=>x.type==='compaction').length,1)
 const commonBytes=common?size(items.slice(0,common)):0
 console.log('压缩后首条',JSON.stringify({variant,scenario,trigger,stableOff,replacement,common,commonBytes}))
 if(['c10','c11'].includes(scenario)){
   assert.equal(common,0,'新工具契约不能用旧声明盖掉')
   assert.notEqual(digest(items[0].tools),digest(before.input[0].tools),'未覆盖真实的工具变化')
   assert.ok(JSON.stringify(items[0].tools).includes('remember'),'新窗口缺少任务记忆')
   assert.ok(!JSON.stringify(before.input[0].tools).includes('"remember"'),'旧工具声明异常')
 }
 if(stableOff){
   assert.equal(common,0,'关闭后应由上游重新生成窗口头')
 }else if(replacement){
   assert.ok(common<=2,'发生变化的开发者段不能复用旧版')
   assert.equal(items.filter(x=>x.role==='developer'&&x.content?.some(c=>c.text.includes(contextMark))).length,1,'新上下文缺失或重复')
 }else if(['upgrade','c10','c11'].includes(scenario)){
   assert.equal(common,0,'原版与 Studio 的工具声明不同，不可强行沿用')
   assert.notEqual(digest(items[0].tools),digest(before.input[0].tools),'未覆盖实际工具变化')
 }else{
   assert.ok(common>=3,'应保留工具、基础指令和完全相同的静态段')
   assert.ok(commonBytes>=30000,'实际共享前缀明显不足')
   const firstUser=items.findIndex(x=>x.type==='message'&&x.role==='user')
   assert.ok(firstUser>=common,'前移了用户消息')
   assert.deepEqual(items.slice(0,common),before.input.slice(0,common))
 }
 return {common,items}
}
function checkUsage(){
 // 即使指定的文本碰巧与旧版默认模板完全一致，也不能把它算作新模板。
 const version=JSON.parse(fs.readFileSync(path.join(root,'desktop/resources/app/package.json'),'utf8')).version
 const dir=path.join(trial,'live-compact/usage-v1')
 const rows=fs.readdirSync(dir).filter(f=>f.endsWith('.jsonl')).flatMap(f=>
   fs.readFileSync(path.join(dir,f),'utf8').split(/\r?\n/).filter(Boolean).map(s=>JSON.parse(s))
 ).filter(row=>row.build===version)
 const expected=scenario==='c9-custom'?'v2':scenario==='custom'?'other':'v3'
 assert.ok(rows.some(row=>row.kind==='sample'),'缺少新版响应计数')
 assert.deepEqual([...new Set(rows.map(row=>row.template))],[expected],'计数分组应对应会话使用的模板')
}
async function run(){
 await new Promise(ok=>server.listen(0,'127.0.0.1',ok))
 const initial=(scenario==='c11'||scenario==='c10'||(fromC9&&scenario!=='c9-cross'))?'previous':scenario==='fresh'?'current':scenario==='first'?'first':['catalog','cross'].includes(scenario)?'catalog':'stock'
 await boot(initial)
 const opt={cwd,historyMode:'paginated',model,dynamicTools:[{type:'function',name:'read_file',description:'读取固定合成样例',deferLoading:false,inputSchema:{type:'object',properties:{n:{type:'integer'}},additionalProperties:false,required:['n']}}]}
 if(scenario==='custom')opt.baseInstructions=custom
 if(scenario==='c9-custom')opt.baseInstructions=style.previous
 id=(await bridge.rpc('thread/start',opt)).thread.id
 await turn('seed',seedText)
 for(const user of chain)await turn('seed',user)
 if(scenario==='cross'||scenario==='c9-cross'){
   await boot(scenario==='cross'?'first':'previous');await bridge.rpc('thread/resume',{model,threadId:id,excludeTurns:true});await turn('middle','第一次迁移')
 }
 if(!onlyStock&&scenario!=='fresh'){
   await boot('current');await bridge.rpc('thread/resume',{model,threadId:id,excludeTurns:true})
 }
 await turn('run','继续验证，勿使用外部工具')
 if(trigger==='manual'){stage='manual';await bridge.rpc('thread/compact/start',{threadId:id})}
 for(let i=0;i<300&&!(trigger==='background'?requests.some(r=>r.comp):compacted);i++)await tick(50)
 compare()
 if(trigger==='background'&&args.includes('--check-head')){
   // 单独验证已被采纳的后台候选；先等完整的后台计数，再用下一轮正常输入触发安装。
   const dir=path.join(trial,'live-compact/usage-v1')
   let ready=false
   for(let i=0;i<140&&!ready;i++){
     ready=fs.existsSync(dir)&&fs.readdirSync(dir).some(f=>f.endsWith('.jsonl')&&fs.readFileSync(path.join(dir,f),'utf8').includes('"kind":"background"'))
     await tick(50)
   }
   assert.ok(ready,'未收到完整的后台候选')
 }
 if(trigger!=='background'||args.includes('--check-head')){
   await turn('after','确认可以继续原会话')
   assert.ok(requests.at(-1).q.input.some(i=>i.type==='compaction'),'下一次请求未安装压缩结果')
   if(!onlyStock&&!observe)style.checkInput(requests.at(-1).q.input,effectiveTemplate())
   if(args.includes('--check-head')){
      const {common,items}=compareHead()
      if(common>=2&&!replacement){
        await boot('current')
        await bridge.rpc('thread/resume',{model,threadId:id,excludeTurns:true})
        await turn('resumed','再次恢复后也保留窗口头。')
        const now=requests.at(-1).q.input
        assert.deepEqual(now.slice(0,common),items.slice(0,common),'重开后的持久化前缀不一致')
        assert.equal(now.filter(x=>x.type==='compaction').length,1)
        style.checkInput(now,effectiveTemplate())
        require('./workspace-contract.cjs').inspect(now)
      }
   }
 }
 if(!onlyStock&&!args.includes('--no-tools')){
   const raw=await bridge.rpc('thread/turns/list',{threadId:id,limit:10,sortDirection:'desc',itemsView:'full'})
   const outputs=raw.data.flatMap(t=>t.items).filter(m=>m.tool==='read_file')
   const original=outputs.filter(v=>JSON.stringify(v).includes('SYNTHETIC_88'))
   assert.ok(original.length>=2,'模型预览不应替换历史中的完整工具原文')
 }
 assert.ok(!errors.length,'意外错误 '+errors.join(',').slice(0,110))
 if(!onlyStock&&!observe)checkUsage()
}
run().catch(e=>{console.error('前缀验证失败：',e.message.slice(0,140),e.stack.split('\n')[1]?.slice(0,150),errors.slice(-2));process.exitCode=1}).finally(async()=>{await close();server.closeAllConnections();server.close()})
