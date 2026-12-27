'use strict'
// 通过正式 0.177.4 应用服务核对：不为 Studio 注册市场或插件，用户自己的插件仍在。
// 不使用用户的 CODEX_HOME、凭据或第三方 MCP 服务，不启动图形化助手。
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path')
const http=require('node:http'),crypto=require('node:crypto'),vm=require('node:vm')
const {Bridge}=require('./test-bridge.cjs')
const {Runtime}=require('./rust-runtime-kit.cjs')
const root=path.resolve(process.env.LC_RUN_ROOT||path.join(__dirname,'../dist/Codex-0.177.4'))
const base=path.join(root,'desktop/resources/app'),version=require(path.join(base,'package.json')).version
const tmp=path.join(__dirname,'.tmp')
fs.mkdirSync(tmp,{recursive:true})
const sample=fs.mkdtempSync(path.join(tmp,'mcp-app-')),home=path.join(sample,'home'),cwd=path.join(sample,'workspace')
const local=path.join(sample,'Local'),lc=path.join(local,'CodexPinned-0.177.4/live-compact')
for(const p of [home,cwd,local,lc])fs.mkdirSync(p,{recursive:true})
for(const k of Object.keys(process.env))if(/^(CODEX_|OPENAI_|GH_TOKEN|GITHUB_TOKEN|CHATGPT_)/i.test(k))delete process.env[k]
process.env.LOCALAPPDATA=local
const exe=path.join(root,'engine/bin/codex-studio-native.exe')
const server='codex_studio_ui'
let calls=0,modelTools=false,bridge,requests=0
const host=http.createServer(async(req,res)=>{
 if(!req.url.endsWith('/responses')){res.writeHead(404);res.end();return}
 calls++
 const parts=[];for await(const chunk of req)parts.push(chunk)
 const buffer=Buffer.concat(parts)
 const data=req.headers['content-encoding']==='zstd'?require('node:zlib').zstdDecompressSync(buffer):buffer
 const body=data.toString('utf8')
 modelTools=/studio_view|studio_computer|studio_bind|studio_halt|studio_release_page|studio_settings_update|studio_settings_read|studio_continue|studio_home|studio_rollback|ui:\/\/codex-studio\//.test(body)
 const response={id:'st_usage',model:'gpt-6.3-astra',status:'in_progress',object:'response',created_at:Math.floor(Date.now()/1000),output:[]}
 const send=e=>res.write('event: '+e.type+'\ndata: '+JSON.stringify(e)+'\n\n')
 res.writeHead(200,{'Content-Type':'text/event-stream'})
 send({type:'response.created',response})
 const item={id:'local_ok',type:'message',role:'assistant',status:'completed',phase:'final_answer',content:[{type:'output_text',text:'本地通信已完成',annotations:[]}]}
 send({type:'response.output_item.done',output_index:0,item})
 send({type:'response.completed',response:{...response,output:[item],status:'completed',usage:{input_tokens:2381,input_tokens_details:{cached_tokens:2000},output_tokens:14,total_tokens:2395}}})
 res.end()
})
const pause=n=>new Promise(ok=>setTimeout(ok,n))
async function boot(active,disabled=false){
 if(active)process.env.CODEX_STUDIO_DESKTOP='1'
 else delete process.env.CODEX_STUDIO_DESKTOP
 const extra=['-c','features.plugins=true']
 const catalog=path.join(sample,'sample-market')
 extra.push('-c','marketplaces.sidebar-example={source_type="local",source='+JSON.stringify(catalog)+',auto_update=false}')
 if(disabled)extra.push('-c','plugins.codex-studio@studio-desktop.enabled=false')
 bridge=new Bridge(path.join(root,'engine/bin/codex.exe'),home,cwd,extra,{home:lc,exe})
 bridge.on('request',q=>{requests++;bridge.answer(q.id,null,'本机验收不授权外部操作。')})
 const invoke=bridge.rpc.bind(bridge)
 bridge.rpc=(m,p,n)=>{
    if(m==='initialize')p.capabilities.extensions={'io.modelcontextprotocol/ui':{mimeTypes:['text/html;profile=mcp-app']}}
    return invoke(m,p,n||40000)
 }
 await bridge.start()
}
async function inventory(threadId){
 const list=await bridge.rpc('mcpServerStatus/list',{detail:'full',limit:100,...(threadId?{threadId}:{})})
 return list.data.find(x=>x.name===server)
}
async function run(){
 await new Promise(ok=>host.listen(0,'127.0.0.1',ok))
 const config=['model_provider="local"','model="gpt-6.3-astra"','check_for_update_on_startup=false','approval_policy="on-request"','sandbox_mode="read-only"',
   '[model_providers.local]','name="本机验收"','base_url="http://127.0.0.1:'+host.address().port+'/v1"','wire_api="responses"','supports_websockets=false','[analytics]','enabled=false'].join('\n')
 fs.writeFileSync(path.join(home,'config.toml'),config)
 for(const legacy of ['查看今日用量.cmd','接续任务.cmd','更新和备份.cmd','StudioRollback.exe'])assert.ok(!fs.existsSync(path.join(root,legacy)),'不再发布旧的独立入口')
 const catalog=path.join(sample,'sample-market')
 const manifest=path.join(catalog,'.agents/plugins/marketplace.json')
 const other=path.join(catalog,'plugins/sample-helper/.codex-plugin/plugin.json')
 for(const f of [manifest,other])fs.mkdirSync(path.dirname(f),{recursive:true})
 fs.writeFileSync(manifest,JSON.stringify({name:'sidebar-example',interface:{displayName:'本机样本目录'},plugins:[{name:'sample-helper',source:{source:'local',path:'./plugins/sample-helper'},category:'Productivity',policy:{installation:'AVAILABLE',authentication:'ON_INSTALL'}}]}))
 fs.writeFileSync(other,JSON.stringify({name:'sample-helper',version:'1.0.0',description:'仅供原版插件目录回归验证。',interface:{displayName:'其他已配置插件',shortDescription:'原版目录测试'}}))
 const unmodified=fs.readFileSync(other)
 assert.ok(!fs.existsSync(path.join(base,'studio/registry')),'不应再有启动时自动登记的插件目录')
 await boot(false)
 assert.equal(await inventory(),undefined,'不应影响普通应用服务')
 const stopped=bridge.proc;bridge.stop()
 for(let i=0;i<65&&stopped.exitCode===null;i++)await pause(60)
 await boot(true,true)
 assert.equal(await inventory(),undefined,'应保留用户关闭插件的选项')
 const disabled=bridge.proc;bridge.stop()
 for(let i=0;i<65&&disabled.exitCode===null;i++)await pause(60)
 fs.writeFileSync(path.join(home,'config.toml'),config+'\n[plugins."codex-studio@studio-desktop"]\nenabled=false\n')
 await boot(true)
 assert.equal(await inventory(),undefined,'应尊重配置文件里的禁用设置')
 const inactive=bridge.proc;bridge.stop()
 for(let i=0;i<65&&inactive.exitCode===null;i++)await pause(60)
 fs.writeFileSync(path.join(home,'config.toml'),config)
 await boot(true)
 const plugins=await bridge.rpc('plugin/list',{marketplaceKinds:['local']})
 assert.ok(!plugins.marketplaces.some(m=>m.name==='studio-desktop'||m.plugins.some(q=>q.id==='codex-studio@studio-desktop')),'原版不应列出 Studio 插件')
 const own=plugins.marketplaces.find(m=>m.name==='sidebar-example')
 assert.ok(own?.plugins?.some(p=>p.id==='sample-helper@sidebar-example'),'其他本机插件应该照常可见')
 assert.ok((await bridge.rpc('plugin/read',{marketplacePath:own.path,pluginName:'sample-helper'})).plugin)
 assert.deepEqual(fs.readFileSync(other),unmodified,'用户插件的配置不得改变')
 assert.equal(await inventory(),undefined,'全局应用服务器不能挂载 Studio UI 服务')
 assert.equal(fs.existsSync(path.join(home,'plugins/cache/studio-desktop')),false,'不得写入用户的插件缓存')
 const {thread}=await bridge.rpc('thread/start',{cwd,historyMode:'paginated'})
 const threadId=thread.id
 assert.equal(await inventory(threadId),undefined,'单次会话也不应加载 Studio 插件')
 // 单独通过测试管道调用同一组本机操作，既不注册到 Codex，也不写到真实用户目录。
 const runtime=new Runtime('official-sidebar',{usageStats:true,reduceIdleMemory:true})
 runtime.env.CODEX_HOME=home;runtime.env.CODEX_SQLITE_HOME=home
 runtime.env.USERPROFILE=home;runtime.env.HOME=home;runtime.env.LOCALAPPDATA=local
 const call=async(name,args={})=>runtime.call(name,args)
 const spec=runtime.rpc('server/discover').capabilities.extensions['openai/settings']
 const tools=runtime.rpc('tools/list').tools
 const homeTool=tools.find(t=>t.name==='studio_home')
 assert.ok(homeTool&&tools.some(t=>t.name==='studio_view'))
 const {contents}=runtime.rpc('resources/read',{uri:homeTool._meta.ui.resourceUri})
 const html=contents[0].text
 assert.equal(contents[0].mimeType,'text/html;profile=mcp-app')
 assert.ok(html.includes('ui/initialize')&&html.includes('ui/notifications/tool-result')&&html.includes('studio_view')&&!html.includes('__STUDIO_'))
 const js=html.match(/<script>([\s\S]*?)<\/script>/)[1]
 new vm.Script(js)
 assert.ok(html.includes('sha256-'+crypto.createHash('sha256').update(js).digest('base64')))
 const view=await call('studio_view',{view:'home',state:{}})
 assert.ok(view.html.includes('缓存命中')&&view.nav.includes('缓存诊断')&&view.actions.includes('Studio 设置'))
 assert.ok(!js.includes('require(')&&!js.includes('fetch(')&&!js.includes('WebSocket('))
 const native=await call(spec.readTool)
 assert.equal(native.layout.length,7)
 assert.equal(Object.keys(native.values).length,41)
 assert.equal(native.values.dynamicBudget,true);assert.equal(native.values.idleTrim,true)
 assert.equal(native.values.stableCompactPrefix,true);assert.equal(native.values.briefAgentReports,true)
 assert.equal(native.values.quotaFloor,10);assert.equal(native.values.reduceIdleMemory,true)
 for(const group of native.layout){
  for(const item of group.items){
    if(item.kind==='tool')assert.equal(tools.find(t=>t.name===item.tool)._meta.ui.resourceUri,homeTool._meta.ui.resourceUri)
    else assert.ok(Object.hasOwn(native.values,item.property))
  }
 }
 assert.equal(native.values.performanceMode,'balanced')
 assert.equal(native.values.agentSwarm,true)
 for(const view of ['performance','swarm']){
   const part=await call('studio_view',{view,state:{}})
   assert.ok(part.nav.includes('蜂群') && part.nav.includes('性能'))
   assert.ok(part.html.includes(view==='swarm'?'蜂群协作':'桌面性能'))
 }
 assert.equal((await call('studio_home')).route,'home')
 assert.equal((await call('studio_usage')).route,'home')
 assert.equal((await call('studio_routes')).route,'routes')
 const emptyRoute=await call('studio_route_read',{role:'main',range:'24h'})
 assert.equal(emptyRoute.report.all.total,0)
 assert.equal(emptyRoute.status.scheduled,false)
 assert.equal(emptyRoute.status.allowance.blocked,true)
 await assert.rejects(call('studio_probe_once',{accept:true,model:'gpt-6.3-astra',effort:'low'}),/额度/)
 await assert.rejects(call('studio_probe_once',{accept:false,model:'gpt-6.3-astra',effort:'low'}))
 assert.equal((await call('studio_cache')).route,'cache')
 assert.equal((await call('studio_resume')).route,'resume')
 assert.equal((await call('studio_updates')).route,'updates')
 assert.equal((await call('studio_query',{view:'status'})).version,version)
 assert.equal((await call('studio_query',{view:'usage',period:'week'})).总计.请求,0)
 assert.equal(calls,0,'界面查询不应调用模型')
 let last
 bridge.on('event',m=>{if(m.method==='turn/completed')last=m.params.turn})
 const rsp=await bridge.rpc('turn/start',{threadId,model:'gpt-6.3-astra',input:[{type:'text',text:'仅验证本机能力',text_elements:[]}]})
 for(let i=0;i<250&&last?.id!==rsp.turn.id;i++)await pause(60)
 assert.equal(last?.status,'completed')
 assert.equal(calls,1)
 assert.equal(requests,0)
 assert.equal(modelTools,false,'应用专用工具不应进入模型请求')
 const route=await call('studio_route_scan',{range:'1h',role:'main'})
 assert.equal(route.report.all.total,1)
 assert.equal(route.report.recent[0].observation,'echo')
 assert.equal(route.report.recent[0].body,'gpt-6.3-astra')
 assert.equal(route.report.recent[0].header,null)
 assert.equal(route.report.all.first.n,1)
 assert.equal(route.report.all.duration.n,1)
 assert.equal(route.report.all.answer.n,0)
 const data=await call('studio_query',{view:'usage',period:'today',detail:'requests'})
 assert.equal(data.总计.请求,1);assert.equal(data.总计.输入,2381);assert.equal(data.总计.缓存读取,2000)
 assert.equal(data.records.items[0].版本,'Studio '+version)
 const usageThread=data.records.items[0].会话
 const filtered=await call('studio_route_read',{thread:usageThread,range:'1h',role:'all'})
 assert.equal(filtered.report.all.total,1)
 assert.equal(filtered.report.recent[0].thread,usageThread)
 await assert.rejects(call('studio_route_read',{thread:'编号无效'}))
 assert.equal(fs.readFileSync(path.join(home,'config.toml'),'utf8'),config)
 console.log('原版入口协议通过：无 Studio 插件，完整保留独立样本插件、7 组 41 项设置、被动路由与本机视图；界面调用模型 0 次，另一次本地回环中未暴露应用工具。')
}
run().catch(e=>{console.error('应用集成验收失败：',e.message.slice(0,210),e.stack.split('\n').find(l=>l.includes('menu-test.cjs'))?.slice(-85));process.exitCode=1})
 .finally(()=>{bridge?.stop();host.closeAllConnections();host.close()})
