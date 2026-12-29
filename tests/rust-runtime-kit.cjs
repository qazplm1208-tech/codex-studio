'use strict'
// 所有资源都在 tests/.tmp 下，既不继承用户配置，也不共享数据库、会话和程序目录。
const fs=require('node:fs'),path=require('node:path'),cp=require('node:child_process')
const crypto=require('node:crypto'),assert=require('node:assert/strict')
const {makeTrial,root:payload,sha,recordTestProgram}=require('./rust-archive-kit.cjs')
const {DatabaseSync}=require('node:sqlite')
const day=x=>{const d=new Date(x);return [d.getFullYear(),d.getMonth()+1,d.getDate()].map(n=>String(n).padStart(2,'0')).join('-')}
const normalized=p=>path.resolve(p).replace(/^\\\\\?\\/,'').replace(/[\\/]+$/,'').toLowerCase()
const oldKey=id=>sha('studio-history-v1\n'+id).slice(0,32)
function key(type,value){
 // 与上游匿名编号协议一致的命名空间 UUID v5。只用于生成离线测试行。
 const namespace=Buffer.from('6ba7b8129dad11d180b400c04fd430c8','hex')
 const hash=crypto.createHash('sha1').update(namespace).update('studio1/'+type+'/'+value).digest().subarray(0,16)
 hash[6]=(hash[6]&15)|80
 hash[8]=(hash[8]&63)|128
 return hash.toString('hex')
}
const main='gpt-6.3-astra'
function row(n,opts={}){
 const input=opts.input??9000,output=opts.output??120
 return {v:1,at:Date.now()-120000+n,thread:'1'.repeat(32),turn:'2'.repeat(32),root:'3'.repeat(32),
  response:key('response','test-'+n),client:'official',role:'main',model:main,effort:'low',kind:'sample',
  input,cached:Math.min(input,7300),write:0,output,reasoning:Math.min(output,25),total:input+output,
  template:'v3',tier:'default',build:'0.177.4-c24',incomplete:false,...opts}
}
class Runtime{
 constructor(label,options={}){
   this.dir=makeTrial('runtime-'+label)
   this.root=path.join(this.dir,'本机 Studio')
   this.app=path.join(this.root,'desktop/resources/app')
   this.home=path.join(this.dir,'用户 甲','home')
   this.local=path.join(this.dir,'local')
   this.store=path.join(this.local,'CodexPinned-0.177.4')
   this.live=path.join(this.store,'live-compact')
   this.logs=path.join(this.live,'usage-v1')
   this.routes=path.join(this.live,'routing-v1',sha(normalized(this.home)).slice(0,24)+'.sqlite')
   this.cache=path.join(this.live,'query-cache','counts-rust-v2.sqlite')
   this.prefs=path.join(this.root,'live-compact.json')
   this.exe=path.join(this.app,'StudioRuntime.exe')
   for(const d of [this.logs,this.home,this.app])fs.mkdirSync(d,{recursive:true})
   const source=path.resolve(process.env.LC_RUNTIME_EXE||path.join(payload,'desktop/resources/app/StudioRuntime.exe'))
   assert.ok(fs.existsSync(source),'未找到 StudioRuntime.exe，请提供 LC_RUN_ROOT 或 LC_RUNTIME_EXE')
   fs.copyFileSync(source,this.exe,fs.constants.COPYFILE_EXCL)
   recordTestProgram(this.exe)
   fs.writeFileSync(this.prefs,JSON.stringify({usageStats:true,reduceIdleMemory:false,...options}),{flag:'wx'})
   const sys=process.env.SystemRoot
   this.env={SystemRoot:sys,WINDIR:sys,SystemDrive:path.parse(sys).root.slice(0,2),PATH:path.join(sys,'System32'),
     CODEX_HOME:this.home,CODEX_SQLITE_HOME:this.home,USERPROFILE:this.home,HOME:this.home,
     APPDATA:this.local,LOCALAPPDATA:this.local,TEMP:this.dir,TMP:this.dir,NO_PROXY:'127.0.0.1,localhost'}
 }
 command(args,input){
   const q=cp.spawnSync(this.exe,args,{env:this.env,cwd:this.root,windowsHide:true,timeout:20000,maxBuffer:20*1024*1024,encoding:'utf8',input})
   if(q.error||q.status!==0)throw Error((q.stderr||q.error?.code||'本机统计命令失败').trim().slice(0,166))
   assert.ok(!q.stderr,'统计运行时意外输出错误')
   return q.stdout.trim()
 }
 usage(...args){return JSON.parse(this.command(['usage','--json',...args]))}
 requests(frames){
   const body=frames.map((r,i)=>JSON.stringify({jsonrpc:'2.0',id:i+1,...r})).join('\n')+'\n'
   const out=this.command(['mcp'],body).split(/\r?\n/).map(l=>JSON.parse(l))
   assert.equal(out.length,frames.length,'本机服务的应答行数不正确')
   const packets=new Map(out.map(v=>[v.id,v]))
   return frames.map((_,i)=>{
    const r=packets.get(i+1)
    assert.ok(r?.jsonrpc==='2.0','本机服务没有返回完整应答')
    if(r.error)throw Error(r.error.message.slice(0,150))
    if(r.result?.isError)throw Error(r.result.content[0].text.slice(0,150))
    return r.result.structuredContent??r.result
   })
 }
 rpc(method,params={}){return this.requests([{method,params}])[0]}
 call(name,args={}){return this.rpc('tools/call',{name,arguments:args})}
 settings(set){return set?this.call('studio_settings_update',{set}).values:this.call('studio_settings_read').values}
 query(args={}){return this.call('studio_query',{view:'usage',...args})}
 route(args={},scan=false){return this.call(scan?'studio_route_scan':'studio_route_read',args)}
 routeDb(worker){
   assert.ok(fs.existsSync(this.routes),'未创建隔离路由索引')
   const db=new DatabaseSync(this.routes,{timeout:1000})
   try{return worker(db)}finally{db.close()}
 }
 mark(key){return this.routeDb(db=>JSON.parse(db.prepare('SELECT v FROM marks WHERE k=?').get(key)?.v??'null'))}
 setMark(key,value){this.routeDb(db=>db.prepare('INSERT OR REPLACE INTO marks(k,v) VALUES(?,?)').run(key,JSON.stringify(value)))}
 file(at=Date.now(),token='b'){
   const date=typeof at==='string'?at:day(at)
   return path.join(this.logs,'usage-'+date+'-'+token.repeat(32)+'.jsonl')
 }
 save(rows,at,append=false){
   fs.writeFileSync(this.file(at),rows.map(r=>JSON.stringify(r)).join('\n')+'\n',{flag:append?'a':'w'})
 }
 fixture(){
   // 这里从不复制或启动正式的抽测引擎。夹具仅会应答预设题号，不包含网络客户端。
   const bin=path.join(this.root,'engine/bin'),digest=path.join(this.app,'compact')
   fs.mkdirSync(bin,{recursive:true});fs.mkdirSync(digest,{recursive:true})
   const exe=path.join(bin,'codex-studio-native.exe')
   const compile=cp.spawnSync(process.env.RUSTC||'rustc.exe',[path.join(__dirname,'rust-probe-fixture.rs'),'--edition','2024','-C','strip=symbols','-o',exe],
      {cwd:this.dir,windowsHide:true,timeout:60000,encoding:'utf8'})
   if(compile.status!==0)throw Error('离线抽测夹具编译失败，请检查 rustc 和 MSVC 工具链。')
   fs.writeFileSync(path.join(digest,'native.sha256'),sha(fs.readFileSync(exe)),{flag:'wx'})
   this.marker=path.join(this.root,'.synthetic-probe')
   fs.writeFileSync(this.marker,'local-test',{flag:'wx'})
   return exe
 }
 // 初始化才启动 9.5 秒的正式时钟；测试副本仅持有离线夹具或完全没有抽测引擎。
 async clock(timeoutMs=11200){
   const child=cp.spawn(this.exe,['mcp'],{env:this.env,cwd:this.root,windowsHide:true,stdio:['pipe','pipe','pipe']})
   const exit=new Promise((ok,fail)=>{child.once('error',fail);child.once('exit',ok)})
   let response='',bad=''
   const ready=new Promise(ok=>child.stdout.on('data',v=>{
     response+=v
     if(response.includes('\n'))ok()
   }))
   child.stderr.on('data',v=>{bad+=v})
   child.stdin.on('error',()=>{})
   child.stdin.write(JSON.stringify({jsonrpc:'2.0',id:1,method:'initialize',params:{protocolVersion:'2025-11-25'}})+'\n')
   let timer
   try{
    // 从初始化成功开始计时。繁忙机器上进程创建和加载本身可能已超过首个检查窗口。
    await Promise.race([exit,ready,new Promise((_,fail)=>{
      timer=setTimeout(()=>fail(Error('时钟服务初始化超时')),20000)
    })])
    clearTimeout(timer)
    assert.equal(child.exitCode,null,'时钟服务初始化前已退出')
    assert.equal(JSON.parse(response).result.serverInfo.name,'codex-studio')
    await Promise.race([exit,new Promise(ok=>{timer=setTimeout(ok,timeoutMs)})])
    assert.equal(child.exitCode,null,'时钟服务提前退出')
    child.stdin.end()
    assert.equal(await exit,0)
    assert.equal(JSON.parse(response).result.serverInfo.name,'codex-studio')
    assert.equal(bad,'')
   }finally{
    clearTimeout(timer)
    if(child.exitCode==null)child.kill()
   }
 }
}
module.exports={Runtime,key,oldKey,normalized,row,day,main}
