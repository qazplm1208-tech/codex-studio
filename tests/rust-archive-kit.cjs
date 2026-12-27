'use strict'
// 只做进程编排、行协议收发和结果断言。投影、回读、权限与预算都由待验收的 Rust 程序处理。
const assert=require('node:assert/strict'),path=require('node:path'),fs=require('node:fs')
const cp=require('node:child_process'),crypto=require('node:crypto')
const tmp=path.join(__dirname,'.tmp')
const root=path.resolve(process.env.LC_RUN_ROOT||path.join(__dirname,'../dist/Codex-0.177.4'))
const program='desktop/resources/app/StudioArchive.exe'
const sha=value=>crypto.createHash('sha256').update(value).digest('hex')
const fileFor=variant=>variant==='official'?'codex-studio-native.exe':'codex-studio-app-server.exe'
function trialPath(folder){
 const candidate=fs.realpathSync(folder)
 const relative=path.relative(fs.realpathSync(tmp),candidate)
 assert.ok(relative&&relative!=='..'&&!relative.startsWith('..'+path.sep)&&!path.isAbsolute(relative),'只允许使用独立的测试目录')
 return candidate
}
function makeTrial(prefix){
 fs.mkdirSync(tmp,{recursive:true})
 return trialPath(fs.mkdtempSync(path.join(tmp,prefix+'-')))
}
// 只回收本进程在临时目录里创建的程序副本或硬链接。按文件标识复查，保留外部替换物和故障日志。
const owned=new Map()
function recordTestProgram(file){
 const target=trialPath(file),meta=fs.lstatSync(target,{bigint:true})
 assert.ok(meta.isFile()&&!meta.isSymbolicLink()&&path.extname(target)==='.exe')
 owned.set(target,[meta.dev,meta.ino])
}
process.once('exit',()=>{
 for(const [file,[dev,ino]] of owned){
   try{
     const st=fs.lstatSync(file,{bigint:true})
     if(st.dev===dev&&st.ino===ino&&st.isFile()&&!st.isSymbolicLink()&&trialPath(file)===file)fs.unlinkSync(file)
   }catch(e){
     if(e.code!=='ENOENT')console.warn('测试程序仍占用，已保留临时副本。')
   }
 }
})
function isolatedConfig(source,folder,variant,settings){
 // 试验开关只写到私有目录；引擎根据自己的位置读取配置。不要改动发行包或用户配置。
 const target=path.join(trialPath(folder),'runtime'),bin=path.join(target,'engine/bin')
 fs.mkdirSync(bin,{recursive:true})
 fs.mkdirSync(path.dirname(path.join(target,program)),{recursive:true})
 const files=[program,'desktop/resources/app/StudioRuntime.exe','engine/bin/'+fileFor(variant),'engine/bin/codex-code-mode-host.exe']
 for(const file of files){
   const src=path.join(source,file),dest=path.join(target,file)
   if((file.endsWith('codex-code-mode-host.exe')||file.endsWith('StudioRuntime.exe'))&&!fs.existsSync(src))continue
   try{fs.linkSync(src,dest)}
   catch(e){if(e.code!=='EXDEV')throw e;fs.copyFileSync(src,dest,fs.constants.COPYFILE_EXCL)}
   recordTestProgram(dest)
 }
 const opts=JSON.parse(fs.readFileSync(path.join(source,'live-compact.json'),'utf8').replace(/^\uFEFF/,''))
 fs.writeFileSync(path.join(target,'live-compact.json'),JSON.stringify({...opts,...settings}),{flag:'wx'})
 return target
}
function batch(exe,home,rows){
 const folder=trialPath(path.dirname(home))
 assert.equal(path.basename(home),'live-compact')
 fs.mkdirSync(home,{recursive:true});trialPath(home)
 const env={CODEX_STUDIO_LC_HOME:home,TEMP:folder,TMP:folder}
 for(const name of ['SystemRoot','ProgramFiles','USERPROFILE','LOCALAPPDATA'])env[name]=process.env[name]
 const p=cp.spawnSync(exe,[],{cwd:path.dirname(exe),env,encoding:'utf8',windowsHide:true,timeout:22000,maxBuffer:32*1024*1024,
  input:rows.map(row=>JSON.stringify(row)).join('\n')+'\n'})
 assert.equal(p.status,0,'本机归档进程异常退出：'+(p.error?.code||p.status))
 const result=p.stdout.trimEnd().split(/\r?\n/).map(raw=>JSON.parse(raw))
 assert.equal(result.length,rows.length,'归档应答行数不完整')
 return result
}
function unpack(result){
 if(result?.success!==true)throw Error('归档拒绝操作：'+String(result?.archive||result?.error||'未知错误').slice(0,100))
 return JSON.parse(result.archive.slice(result.archive.indexOf('\n')+1))
}
class Compact{
 constructor(source,folder){
  this.root=source
  this.exe=path.join(source,program)
  this.home=path.join(trialPath(folder),'live-compact')
  fs.mkdirSync(this.home,{recursive:true})
  this.vault=this
 }
 async adapter(variant){
  assert.ok(['official','custom'].includes(variant),'引擎类型无效')
  const exe=path.join(this.root,'engine/bin',fileFor(variant))
  for(const f of [exe,this.exe]){
   const info=fs.lstatSync(f)
   assert.ok(info.isFile()&&!info.isSymbolicLink(),'测试程序缺失或是链接')
  }
  return {exe,home:this.home}
 }
 call(q){
  const [answer]=batch(this.exe,this.home,[q])
  if(answer?.ok===false)throw Error(answer.error||'本机应答异常')
  return answer
 }
 status(thread){return this.call({type:'status',thread})}
 list(thread){return this.call({type:'list',thread})}
 action({id,kind}){return this.call({type:'control',thread:id,kind})}
 tool(thread,args){return unpack(this.call({type:'archive',thread,arguments:args}))}
 answer(bridge,q){
  if(q.method!=='item/tool/call'||q.params?.namespace!=null||q.params.tool!=='live_compact_context')return false
  const {success,archive}=this.call({type:'archive',thread:q.params.threadId,arguments:q.params.arguments})
  return bridge.answer(q.id,{success,contentItems:[{type:'inputText',text:archive}]})
 }
 close(){}
}
module.exports={Compact,root,program,batch,unpack,makeTrial,trialPath,isolatedConfig,sha,recordTestProgram}

// 持久进程可测热缓存、按需补发和其他窗口写入后的可见性；不替代归档实现。
function connection(exe,home){
 const folder=trialPath(path.dirname(home))
 assert.equal(path.basename(home),'live-compact')
 fs.mkdirSync(home,{recursive:true});trialPath(home)
 const env={CODEX_STUDIO_LC_HOME:home,TEMP:folder,TMP:folder}
 for(const name of ['SystemRoot','ProgramFiles','USERPROFILE','LOCALAPPDATA'])env[name]=process.env[name]
 const child=cp.spawn(exe,[],{cwd:path.dirname(exe),env,stdio:['pipe','pipe','pipe'],windowsHide:true})
 const stream=require('node:readline').createInterface({input:child.stdout,crlfDelay:Infinity})
 let current,errors='',closed=false
 const reject=message=>{
   if(!current)return
   const {timer,fail}=current;current=null;clearTimeout(timer);fail(Error(message))
 }
 const end=new Promise(done=>{
  child.once('close',()=>{closed=true;reject('独立归档进程提前退出');done()})
 })
 child.once('error',()=>reject('无法启动独立归档进程'))
 child.stdin.on('error',()=>reject('归档输入管道已经关闭'))
 child.stderr.on('data',buf=>{if(errors.length<1024)errors+=buf.toString('utf8')})
 stream.on('line',line=>{
   if(!current)return
   const {timer,ok,fail}=current;current=null;clearTimeout(timer)
   try{ok(JSON.parse(line))}catch{fail(Error('归档应答不是 JSON'))}
 })
 function send(row){
  return new Promise((ok,fail)=>{
   assert.ok(!closed&&current==null,'归档进程已退出或上次请求尚未完成')
   const timer=setTimeout(()=>{reject('等待归档应答超时');child.kill()},20000)
   current={ok,fail,timer}
   child.stdin.write(JSON.stringify(row)+'\n')
  })
 }
 async function stop(){
   if(!closed){
    const timer=setTimeout(()=>child.kill(),4000)
    child.stdin.end()
    await end
    clearTimeout(timer)
   }
   assert.equal(child.exitCode,0,'归档进程未干净退出')
   assert.ok(!errors.length,'归档在正常运行中意外写入标准错误')
 }
 return {child,send,stop}
}
class Lab extends Compact{
 constructor(prefix,source=root){
   const trial=makeTrial(prefix)
   super(source,trial)
   // 分离副本不加载应用根目录配置。测试可调选项只能影响临时 SQLite。
   const local=path.join(trial,'StudioArchive.exe')
   fs.copyFileSync(this.exe,local,fs.constants.COPYFILE_EXCL)
   recordTestProgram(local)
   this.exe=local
   this.sql=path.join(this.home,'history.sqlite')
 }
 request(row){
   if(!this.proc)this.proc=connection(this.exe,this.home)
   return this.proc.send(row)
 }
 configure(options){return this.call({type:'configure',options}).options}
 async close(){
   const active=this.proc
   this.proc=null
   if(active)await active.stop()
 }
 query(work){
   const {DatabaseSync}=require('node:sqlite')
   const store=new DatabaseSync(this.sql)
   try{return work(store)}finally{store.close()}
 }
 async raw(thread,target){
   let offset=1,column=1
   const lines=[]
   for(let page=0;page<2100;page++){
    const got=await this.request({type:'read',thread,target,offset,column,limit:200})
    assert.equal(got.error,undefined,'无法验证归档原文')
    for(const text of got.text.split('\n')){
      const m=/^L(\d+)  (.*)$/su.exec(text)
      assert.ok(m,'回读的页没有行号')
      const index=Number(m[1])-1
      assert.ok(index>=0&&index<=lines.length,'回读页跳过了部分行')
      lines[index]=(lines[index]||'')+m[2]
    }
    if(!got.nextOffset)return lines.join('\n')
    assert.ok(got.nextOffset>offset||(got.nextOffset===offset&&got.nextColumn>column),'续读位置没有前进')
    offset=got.nextOffset;column=got.nextColumn
   }
   throw Error('本地回读页数超过测试限制')
 }
}
module.exports.Lab=Lab
module.exports.connection=connection
