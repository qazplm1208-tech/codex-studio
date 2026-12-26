'use strict'
// 限定在本次新建的测试目录。模拟两个版本交接、数据库占用及写入进程意外退出。
// 不终止任何外部进程，仅操作这里直接创建的临时归档服务。
const fs=require('node:fs'),path=require('node:path'),cp=require('node:child_process'),assert=require('node:assert/strict')
const {once}=require('node:events'),{DatabaseSync}=require('node:sqlite')
const {Lab,program,root,makeTrial,connection,sha,unpack}=require('./rust-archive-kit.cjs')
const oldRoot=process.env.LC_PREVIOUS_ROOT
const c7=oldRoot?require(path.join(path.resolve(oldRoot),'desktop/resources/app/compact/vault.cjs')):null
const lab=new Lab('recovery')
const delay=n=>new Promise(ok=>setTimeout(ok,n))
const sample=Array.from({length:160},(_,i)=>'测试表行 · '+i+' · 中英文 🐳 保留原始字节 '+i*1297).join('\n')
const meta=(i,body=sample,options={})=>({index:i,id:'result-'+i,name:'read_file',group:1,round:i+1,
 read:true,prefix:5000+2000*i,signature:sha(body).slice(0,32),source:sha('reader').slice(0,32),
 bytes:Buffer.byteLength(body),text:body,...options})
const before=meta(0),after=meta(1)
const task=(thread,rows=[before,after],options={})=>({type:'project',wire:2,thread,model:'gpt-6.3-astra',
  group:1,round:rows.length,total:70000,turn:'isolated',window:828400,budget:{v:1,anchor:null},rows,...options})
const capture=(thread,rows=[after])=>({type:'capture',thread,rows})
function invoke(folder,input){
 const tmp=path.dirname(folder)
 const env={CODEX_STUDIO_LC_HOME:folder,USERPROFILE:tmp,LOCALAPPDATA:tmp,TEMP:tmp,TMP:tmp}
 for(const key of ['SystemRoot','ProgramFiles','WINDIR'])env[key]=process.env[key]
 return cp.spawnSync(path.join(root,program),[],{input,cwd:tmp,env,encoding:'utf8',windowsHide:true,timeout:16000,maxBuffer:1024*1024})
}
async function concurrent(){
 const stress=process.argv.includes('--stress'),passes=stress?40:3,parallel=stress?8:6
 for(let run=0;run<passes;run++){
  const place=run?path.join(makeTrial('init'),'live-compact'):lab.home
  const peers=Array.from({length:parallel},()=>connection(lab.exe,place))
  try{
   await Promise.all(peers.map(async p=>assert.equal((await p.send({type:'health'})).protocol,2)))
   if(run)continue
   const targets=['concurrent','mixed-1','mixed-2','concurrent','mixed-1','concurrent','mixed-1','mixed-2'].slice(0,parallel)
   const results=await Promise.all(peers.map(async (p,i)=>{
     const thread=targets[i]
     for(let turn=0;turn<9;turn++){
       await p.send(capture(thread))
       const output=await p.send(task(thread))
       assert.equal(output.edits?.length,1,'相同会话的竞争写入丢失预览')
       const get=await p.send({type:'archive',thread,arguments:{action:'read',target:after.id+'#L8'}})
       assert.ok(unpack(get).text.includes('测试表行 · 7'))
       if(turn===8)return output
     }
   }))
   assert.deepEqual(results[0],results[5])
   for(const id of new Set(targets)){
     const n=targets.filter(v=>v===id).length
     const status=lab.status(id)
     assert.equal(status.stats.count,1)
     assert.equal(status.reads,n*9)
     assert.equal(await lab.raw(id,after.id),sample)
   }
   assert.equal(lab.query(db=>db.prepare('PRAGMA quick_check').get().quick_check),'ok')
  }finally{
   await Promise.all(peers.map(p=>p.stop()))
  }
 }
 console.log('并发验证：'+passes+' 次各 '+parallel+' 个进程从空目录启动；'+parallel*9+' 次投影回读，3 个会话各仅一份归档，计数一致。')
}
async function legacy(){
 if(!c7)return
 const old=new c7.Vault(lab.home)
 const id='cross_version',ref='ingress:0123456789abcdeffedc'
 const body='001 开头\r\n'+sample+'\r\n最后一行 🚚',visible=body.slice(0,410)+'……'+body.slice(-410)
 try{
  old.configure({mode:'hybrid',usageStats:true,keepRounds:11,ingressMinTokens:64000,midTurn:false})
  old.ensure(id)
  old.atomic(()=>old.write(id,{id:'legacy',name:'read_file',raw:body,text:visible,digest:sha(visible)},'ingress','历史预览',ref))
  const state=await lab.request({type:'status',thread:id})
  assert.equal(state.options.keepRounds,11);assert.equal(state.options.midTurn,false)
  assert.equal(await lab.raw(id,ref),body.replace(/\r\n/g,'\n'))
  const first=meta(0,visible,{id:'legacy'})
  assert.equal((await lab.request(task(id,[first]))).edits[0].text,'历史预览')
  await lab.request(capture(id))
  const result=await lab.request(task(id,[before,after]))
  assert.ok(result.edits[0].text.includes('[shadow:repeat:'))
  assert.equal(old.lookup(id,after.id,sha(sample)).raw,sample)
  old.control(id,'pause')
  assert.deepEqual(await lab.request(task(id)),{})
  await lab.request({type:'control',thread:id,kind:'resume'})
  assert.equal(!!old.state(id).paused,false)
  lab.configure({keepRounds:3,ingressMinTokens:0,midTurn:true})
  assert.equal(old.settings().keepRounds,3)
  assert.equal(old.lookup(id,'legacy',sha(visible)).raw,body)
 }finally{old.close()}
 console.log('c7 和 Rust 同时打开合成历史，跨版读取完整原始字节、预览、暂停和旧选项通过。')
}
async function occupied(){
 assert.equal(invoke(lab.home,JSON.stringify({type:'health'})+'\n').status,0)
 await lab.request({type:'health'})
 const db=new DatabaseSync(lab.sql)
 try{
  db.exec('BEGIN IMMEDIATE')
  await lab.request(capture('lockcase'))
  const start=performance.now()
  assert.deepEqual(await lab.request(task('lockcase')),{})
  const busy=performance.now()-start
  assert.ok(busy<3400,'占用导致归档超过引擎超时预算')
  assert.equal((await lab.request({type:'list',thread:'lockcase'})).length,0)
  const opened=invoke(lab.home,JSON.stringify({type:'read',thread:'concurrent',target:after.id,limit:1})+'\n')
  assert.equal(opened.status,0,'只读窗口不应因其他窗口的写锁而退出')
  assert.ok(JSON.parse(opened.stdout).text?.includes('测试表行'),'首读相同配置不应额外申请锁')
  assert.ok((await lab.request({type:'read',thread:'concurrent',target:after.id,limit:1})).text.includes('测试表行'))
  db.exec('ROLLBACK')
  await lab.request(capture('lockcase'))
  assert.equal((await lab.request(task('lockcase'))).edits.length,1)
  console.log('写锁验证：占用时不生成无原件的缩写，仍能读旧记录，释放后恢复。等待毫秒',Math.round(busy))
 }finally{db.close()}
}
async function crash(){
 const processUnderTest=connection(lab.exe,lab.home)
 const observer=new DatabaseSync(lab.sql)
 let interrupted=false
 try{
   observer.exec('PRAGMA busy_timeout=0')
   assert.ok((await processUnderTest.send({type:'health'})).ok)
   const large=meta(0,'合成回滚验证 🐳 '.repeat(460000))
   const finished=once(processUnderTest.child,'close')
   const pending=processUnderTest.send(task('powerloss',[large],{wire:1})).then(()=>true,()=>false)
   const stopAt=Date.now()+4000
   while(Date.now()<stopAt){
     await delay(2)
     try{observer.exec('BEGIN IMMEDIATE;ROLLBACK')}
     catch(e){
       if(e.errcode!==5)throw e
       // 第二连接已经观测到实写事务。这里只中止这一份由测试创建的子进程。
       interrupted=processUnderTest.child.kill()
       break
     }
   }
   if(!interrupted)await processUnderTest.stop()
   assert.equal(await pending,false,'应在归档提交前观察到写锁')
   await finished
   assert.ok(interrupted,'没有触发预期的异常退出')
   assert.equal(observer.prepare('PRAGMA quick_check').get().quick_check,'ok')
   assert.equal(observer.prepare("SELECT count(*) n FROM archive WHERE thread='powerloss'").get().n,0)
   assert.equal(await lab.raw('concurrent',after.id),sample)
   await lab.close()
   await lab.request(capture('powerloss'))
   assert.equal((await lab.request(task('powerloss'))).edits.length,1)
 }finally{
   if(!interrupted&&processUnderTest.child.exitCode===null)processUnderTest.child.kill()
   observer.close()
 }
 console.log('异常退出验证：写锁期间终止本次临时服务，SQLite 回滚后旧记录完整，重开新写成功。')
}

async function malformed(){
 const home=path.join(makeTrial('wire-errors'),'live-compact')
 const probe=JSON.stringify({type:'health'})
 const rows='{"type":"project","thread":"dense","rows":['+'{},'.repeat(180000)+'{}]}'
 const controls='{"type":"configure","options":['+'0,'.repeat(180000)+'0]}'
 const huge='{"type":"configure","options":{"ignored":"'+'x'.repeat(24*1024*1024)+'"}}'
 const res=invoke(home,[rows,controls,'{"type":','[',huge,probe].join('\n')+'\n')
 assert.equal(res.status,0)
 assert.equal(res.stderr,'')
 const replies=res.stdout.trimEnd().split(/\r?\n/).map(x=>JSON.parse(x))
 assert.deepEqual(replies.slice(0,5),[{},{},{},{},{}])
 assert.equal(replies[5]?.protocol,2)
 const dense=Array.from({length:16000},(_,i)=>({id:'block-'+i,text:'t'.repeat(1024)}))
 const started=performance.now()
 await lab.request(capture('blocks',dense))
 const elapsed=performance.now()-started
 assert.ok(elapsed<3000,'批量抓取超过引擎时间预算')
 assert.equal((await lab.request({type:'health'})).native,true)
 const first=meta(0,'t'.repeat(1024),{id:'base'})
 const recent=meta(1,first.text,{id:'block-15999'})
 const known=await lab.request(task('blocks',[first,recent]))
 assert.ok(known.edits[0]?.text.includes('repeat'),'最近提交的分段未被保留')
 const bad=task('bad-byte',[{...first,bytes:2}])
 assert.deepEqual(await lab.request(bad),{})
 assert.deepEqual(await lab.request(task('same-id',[first,{...first,index:1}])),{})
 assert.deepEqual(await lab.request(task('wrong-position',[{...first,index:4}])),{})
 assert.deepEqual(await lab.request(task('../not-a-thread',[first])),{})
 assert.equal(lab.status('bad-byte').stats.count,0)
 console.log('异常输入验证：稠密数组、超长行、同名冲突及格式错误均保留原文，随后正常应答。16,000 段抓取毫秒',Math.round(elapsed))
}
async function damaged(){
 const target='concurrent'
 const original=lab.query(db=>db.prepare('SELECT payload FROM archive WHERE thread=? AND callId=?').get(target,after.id).payload)
 lab.query(db=>db.prepare('UPDATE state SET last=? WHERE thread=?').run(JSON.stringify({noise:'x'.repeat(70000)}),target))
 assert.deepEqual(await lab.request(task(target)),{})
 assert.equal(await lab.raw(target,after.id),sample,'损坏的状态不可影响原文')
 // 超过 64 MiB 解压限额和压缩冗余上限的单记录必须拒绝，不能替换或跳过。
 lab.query(db=>db.prepare('UPDATE archive SET payload=zeroblob(67174401) WHERE thread=? AND callId=?').run(target,after.id))
 try{
   assert.deepEqual(await lab.request(task(target)),{})
   assert.equal((await lab.request({type:'read',thread:target,target:after.id})).ok,false)
   assert.equal((await lab.request({type:'find',thread:target,query:'行'})).ok,false)
   assert.equal((await lab.request({type:'health'})).protocol,2)
 }finally{
   lab.query(db=>db.prepare('UPDATE archive SET payload=? WHERE thread=? AND callId=?').run(original,target,after.id))
 }
 assert.equal(await lab.raw(target,after.id),sample)
 await lab.close()
 lab.query(db=>db.exec('VACUUM'))
 console.log('损坏状态和超大密文不会当作新记录覆盖，服务未崩溃，恢复原件后可精确回读。')
}
function safePaths(){
 const read=JSON.stringify({type:'health'})+'\n'
 for(const name of ['archive.key','history.sqlite','history.sqlite-wal']){
   const temp=path.join(makeTrial('inaccessible'),'live-compact')
   fs.mkdirSync(path.join(temp,name),{recursive:true})
   const result=invoke(temp,read)
   assert.equal(result.status,1,'特殊位置必须停止写入并正常报错')
   assert.ok(!result.stderr.includes(temp))
   assert.ok(fs.statSync(path.join(temp,name)).isDirectory())
 }
 const folder=makeTrial('junction'),other=path.join(folder,'separate')
 fs.mkdirSync(other)
 const redirected=path.join(folder,'live-compact')
 fs.symlinkSync(other,redirected,'junction')
 try{
   assert.equal(invoke(redirected,read).status,1)
   assert.deepEqual(fs.readdirSync(other),[],'遇到目录重解析点不应在目标中写入')
 }finally{
   if(fs.lstatSync(redirected).isSymbolicLink()&&fs.realpathSync(redirected)===fs.realpathSync(other))fs.unlinkSync(redirected)
 }
 const noKey=path.join(makeTrial('missing-key'),'live-compact')
 fs.mkdirSync(noKey)
 const db=path.join(noKey,'history.sqlite')
 fs.writeFileSync(db,'旧版数据库仅供测试')
 assert.equal(invoke(noKey,read).status,1)
 assert.equal(fs.readFileSync(db,'utf8'),'旧版数据库仅供测试')
 assert.ok(!fs.existsSync(path.join(noKey,'archive.key')))
 const restricted=path.join(makeTrial('readonly'),'live-compact')
 assert.equal(invoke(restricted,read).status,0)
 const file=path.join(restricted,'history.sqlite')
 const prior=sha(fs.readFileSync(file))
 fs.chmodSync(file,0o444)
 try{
   const request=[capture('readonly'),task('readonly')].map(q=>JSON.stringify(q)).join('\n')+'\n'
   const reply=invoke(restricted,request)
   assert.ok(reply.status===1||(reply.status===0&&!reply.stdout.includes('[shadow:')))
   assert.equal(sha(fs.readFileSync(file)),prior)
 }finally{fs.chmodSync(file,0o666)}
 assert.equal(invoke(restricted,read).status,0)
 const sealed=path.join(restricted,'archive.key')
 const valid=fs.readFileSync(sealed)
 try{
   fs.writeFileSync(sealed,valid.subarray(0,9))
   assert.equal(invoke(restricted,read).status,1,'损坏的临时密钥不应自动替换')
   assert.equal(fs.statSync(sealed).size,9)
 }finally{fs.writeFileSync(sealed,valid);valid.fill(0)}
 assert.equal(invoke(restricted,read).status,0)
 console.log('访问受限验证：目录占位、密钥缺失、数据库只读，均不覆盖原件，恢复权限后可读。')
}
async function all(){
 await concurrent()
 await legacy()
 await occupied()
 await crash()
 await malformed()
 await damaged()
 safePaths()
}
all().catch(e=>{
 console.error('归档恢复验证失败：',e.message.slice(0,147),e.stack.split('\n').find(s=>s.includes('rust-archive-recovery'))?.slice(-99))
 process.exitCode=1
}).finally(()=>lab.close())
