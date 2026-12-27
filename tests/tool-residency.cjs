'use strict'
// 在私有临时目录启动真实服务。测试工具只报告自身 PID、处理目录发现，不能执行其他操作。
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const {setTimeout:delay}=require('node:timers/promises')
const {makeTrial,trialPath,root,isolatedConfig,Compact}=require('./rust-archive-kit.cjs')
const {Bridge}=require('./test-bridge.cjs')
function fixture(){
 const lab=trialPath(process.argv[3])
 assert.match(path.basename(lab),/^idle-bridge-[a-zA-Z0-9]{6}$/)
 const file=path.join(lab,'tool.pid')
 fs.writeFileSync(file,String(process.pid),{flag:'wx'})
 require('node:readline').createInterface({input:process.stdin}).on('line',line=>{
  const q=JSON.parse(line);if(q.id==null)return
  let result
  if(q.method==='initialize')result={protocolVersion:q.params.protocolVersion,capabilities:{tools:{}},serverInfo:{name:'idle_probe',version:'1'}}
  else if(q.method==='tools/list')result={tools:[{name:'noop',description:'离线在场验证',inputSchema:{type:'object',properties:{}}}]}
  else if(q.method==='ping')result={}
  process.stdout.write(JSON.stringify(result?{id:q.id,jsonrpc:'2.0',result}:{id:q.id,jsonrpc:'2.0',error:{code:-32601,message:'仅用于核对离线目录。'}})+'\n')
 })
}
async function probe(){
 const dir=makeTrial('idle-bridge'),home=path.join(dir,'home'),cwd=path.join(dir,'project')
 for(const p of [home,cwd])fs.mkdirSync(p)
 const file=path.join(dir,'tool.pid')
 const local=isolatedConfig(root,dir,'custom',{performanceMode:'light',recycleTools:true,autoProbe:false})
 const store=new Compact(local,dir)
 const cfg=['model_provider="local"','model="gpt-6.3-astra"','sandbox_mode="read-only"','approval_policy="on-request"','check_for_update_on_startup=false',
  '[model_providers.local]','name="回环"','base_url="http://127.0.0.1:9/v1"','wire_api="responses"','supports_websockets=false',
  '[mcp_servers.idle_probe]','command='+JSON.stringify(process.execPath),'args='+JSON.stringify([__filename,'--fixture',dir]),'required=true','startup_timeout_sec=8',
  '[analytics]','enabled=false','[feedback]','enabled=false']
 fs.writeFileSync(path.join(home,'config.toml'),cfg.join('\n'))
 const b=new Bridge(path.join(root,'engine/bin/codex.exe'),home,cwd,[],await store.adapter('custom'))
 const loaded=async id=>(await b.rpc('thread/loaded/list',{})).data.includes(id)
 const exists=pid=>{try{process.kill(pid,0);return true}catch(e){if(e.code==='ESRCH')return false;throw e}}
 try{
  await b.start()
  await b.rpc('thread/list',{limit:8,useStateDbOnly:true})
  await delay(300)
  assert.equal(fs.existsSync(file),false,'只浏览会话目录时不应创建工具')
  const id=(await b.rpc('thread/start',{cwd,historyMode:'paginated'})).thread.id
  for(let i=0;i<80&&!fs.existsSync(file);i++)await delay(100)
  assert.ok(fs.existsSync(file),'应用服务没有启动测试工具')
  const pid=Number(fs.readFileSync(file,'ascii'))
  assert.ok(Number.isSafeInteger(pid)&&pid>0&&exists(pid))
  assert.ok(await loaded(id))
  await delay(5900)
  assert.ok(await loaded(id)&&exists(pid),'仍有订阅时不应提前释放')
  const t=Date.now()
  const res=await b.rpc('thread/unsubscribe',{threadId:id})
  assert.equal(res.status,'unsubscribed')
  for(let i=0;i<130&&(await loaded(id)||exists(pid));i++)await delay(120)
  assert.ok(!await loaded(id),'释放订阅后空闲运行实例未卸载')
  assert.ok(!exists(pid),'已释放的工具进程仍然存在')
  assert.ok(Date.now()-t>=4600)
  console.log('浏览未启动 MCP；订阅期间 5.9 秒不误杀，释放订阅后仓库自己的空闲服务卸载并回收测试工具，耗时',Date.now()-t,'毫秒。')
 }finally{b.stop();store.close()}
}
if(process.argv[2]==='--fixture')fixture()
else probe().catch(e=>{console.error('空闲工具生命周期验证失败：',e.message.slice(0,174));process.exitCode=1})
