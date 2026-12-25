'use strict'
// 仅在 Studio 的 MCP 应用进程存活期间工作。按本机统计，进程间以 SQLite 短事务认领任务。
// 本地检查不会请求模型；额外抽测必须明确选择，且只允许订阅与内置合成题。
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto'),cp=require('node:child_process')
const {DatabaseSync}=require('node:sqlite')
const analysis=require('./route-analysis.cjs')
const {settings}=require('./settings.cjs')
const quota=require('./quota.cjs')
const revision='studio-tasks-v2'
const minute=60000,age=3*minute
const labels={quota:'额度保护状态变化，请刷新后重新确认。',config:'无法读取本机配置。',input:'抽测参数无效。',model:'未配置此抽测模型或推理强度。',subscription_only:'当前不是受支持的 ChatGPT 订阅通道，未使用 API。',
 login:'请先在原版窗口确认订阅登录状态。',policy:'当前策略不允许此请求。',limit:'订阅额度或服务频率受限。',timeout:'请求超时，不计为低分。',
 transport:'网络连接未完成，不计为低分。',unsupported:'所选模型或请求参数不可用。',routing:'无法确认订阅的工作区路由。',server:'服务暂时不可用。',
 runtime:'内置抽测组件无法启动。',interrupted:'抽测未完整返回，不计分。',format:'回答格式不完整，不计分。',incomplete:'没有完整响应，不计分。',
 changed:'选择已改变，请重新确认模型和强度。'}
const number=n=>Number.isSafeInteger(n)&&n>=0&&n<2**44?n:null
function verifyFolder(dir){
 for(let item=path.resolve(dir);;item=path.dirname(item)){
   const st=fs.lstatSync(item,{throwIfNoEntry:false})
   if(st&&(!st.isDirectory()||st.isSymbolicLink()))throw Error('路由记录位置不可用。')
   if(item===path.dirname(item))break
 }
}
function use(ctx,change){
 const dir=path.join(ctx.store,'live-compact','routing-v1')
 verifyFolder(dir)
 fs.mkdirSync(dir,{recursive:true})
 const key=crypto.createHash('sha256').update(path.resolve(ctx.home).toLowerCase()).digest('hex').slice(0,24)
 const file=path.join(dir,key+'.sqlite')
 for(const suffix of ['','-wal','-shm','-journal']){
   const st=fs.lstatSync(file+suffix,{throwIfNoEntry:false})
   if(st&&(!st.isFile()||st.isSymbolicLink()||st.nlink!==1))throw Error('路由数据文件不受支持。')
 }
 const db=new DatabaseSync(file)
 try{
   db.exec('PRAGMA trusted_schema=OFF; PRAGMA busy_timeout=800; PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;'+
    'CREATE TABLE IF NOT EXISTS marks(k TEXT PRIMARY KEY,v TEXT NOT NULL) WITHOUT ROWID;'+
    'CREATE TABLE IF NOT EXISTS samples(id TEXT PRIMARY KEY,at INTEGER NOT NULL,scheduled INTEGER NOT NULL,model TEXT NOT NULL,effort TEXT NOT NULL,seed INTEGER NOT NULL,version TEXT NOT NULL,reply TEXT) WITHOUT ROWID;'+
    'CREATE INDEX IF NOT EXISTS samples_date ON samples(at)')
   return change(db)
 }finally{db.close()}
}
function read(db,k){
 const row=db.prepare('SELECT v FROM marks WHERE k=?').get(k)
 try{return row?JSON.parse(row.v):null}catch{return null}
}
function set(db,k,value){
 db.prepare('INSERT OR REPLACE INTO marks(k,v) VALUES(?,?)').run(k,JSON.stringify(value))
}
function transaction(ctx,f){
 return use(ctx,db=>{
   db.exec('BEGIN IMMEDIATE')
   try{const value=f(db);db.exec('COMMIT');return value}
   catch(e){try{db.exec('ROLLBACK')}catch{}throw e}
 })
}
const cfg=ctx=>settings(ctx.root).values
const dayStart=t=>+new Date(new Date(t).setHours(0,0,0,0))
const tickKey=s=>[s.probeModel,s.probeEffort,s.probeEveryMinutes].join('/')
const canWatch=s=>s.usageStats&&s.routeMonitor
function brief(ctx,s=cfg(ctx),now=Date.now()){
 if(!canWatch(s)||!fs.existsSync(path.join(ctx.store,'live-compact','routing-v1')))return null
 try{
   return use(ctx,db=>{
     const latest=read(db,'scheduled')
     if(!latest?.at||latest.at>now||now-latest.at>analysis.DAY)return null
     const record={at:latest.at}
     for(const k of ['known','total','header','lower','conflict','mismatch','tierChanged']){
       record[k]=number(latest[k])||0
     }
     return record
   })
 }catch{return null}
}
function compactRoute(v){
 if(!v||v.v!==1)return null
 const r={v:1}
 for(const k of ['requested','header','body','connection'])r[k]=analysis.model(v[k])
 for(const k of ['reportedTier','requestedTier'])r[k]=analysis.tier(v[k])
 for(const k of ['firstEventMs','firstOutputMs','firstTextMs','elapsedMs','durationMs','attempts','streams'])r[k]=number(v[k])
 r.conflict=v.conflict===true;r.completed=v.completed===true;r.reused=v.reused===true
 r.endStatus=['completed','failed','incomplete','interrupted','unobserved'].includes(v.endStatus)?v.endStatus:null
 r.transport=v.transport==='ws'?'ws':v.transport==='http'?'http':null
 return r
}
function safeResult(x,run){
 if(!x?.ok||x.sent!==true||x.seed!==run.seed||x.model!==run.model||x.effort!==run.effort||x.revision!==revision)
    return {ok:false,reason:Object.hasOwn(labels,x?.reason)?x.reason:'interrupted'}
 const u=x.usage
 const usage=u&&['input','output','cached','reasoning','total'].every(k=>number(u[k])!==null)&&u.cached<=u.input?
   {input:u.input,output:u.output,cached:u.cached,reasoning:u.reasoning,total:u.total}:null
 const g=x.grade
 const correct=g?.blocks?.length===4&&Array.isArray(g.blocks)&&g.blocks.every(n=>[0,1,2].includes(n))?g.blocks.reduce((a,b)=>a+b,0):null
 const grade=correct===null?null:{correct,max:8,score:correct*12.5,blocks:g.blocks}
 return {ok:true,grade,reason:grade?null:'format',usage,route:compactRoute(x.route)}
}
function sample(r,now){
 let value
 try{value=r.reply?JSON.parse(r.reply):null}catch{}
 const ok=!!value&&value.ok===true
 return {at:r.at,scheduled:!!r.scheduled,seed:r.seed,model:r.model,effort:r.effort,ok,
   grade:ok?value.grade:null,usage:ok?value.usage:null,route:ok?value.route:null,
   reason:value?labels[value.reason]||null:r.at<=now-age?labels.interrupted:'正在抽测…'}
}
function trim(db,now,s){
 db.prepare('UPDATE samples SET reply=? WHERE reply IS NULL AND at<=?').run('{"ok":false,"reason":"interrupted"}',now-age)
 db.prepare('DELETE FROM samples WHERE at<?').run(now-s.usageRetentionDays*analysis.DAY)
 db.prepare('DELETE FROM samples WHERE id IN (SELECT id FROM samples ORDER BY at DESC LIMIT -1 OFFSET 4096)').run()
}
function summary(ctx,s=cfg(ctx),now=Date.now()){
 const allowance=quota.current(ctx,s,now)
 return use(ctx,db=>{
   const rows=db.prepare('SELECT at,scheduled,model,effort,seed,reply FROM samples WHERE at>=? AND version=? ORDER BY at DESC LIMIT 4096')
     .all(now-s.usageRetentionDays*analysis.DAY,revision)
   const recent=rows.filter(r=>r.model===s.probeModel&&r.effort===s.probeEffort).map(r=>{
     const entry=sample(r,now)
     const flag=analysis.classify(entry,s)
     // 明确换标或冲突的样本单独标记。不能将它们悄悄算进原型号的历史基线。
     if(entry.ok&&(flag.mismatch||flag.conflict))entry.changed=flag.observation
     return entry
   })
   const total={count:0,scheduled:0,input:0,read:0,output:0,total:0}
   const today=dayStart(now)
   for(const r of rows){
     if(r.at<today)break
     total.count++
     if(r.scheduled)total.scheduled++
     if(!r.reply)continue
     const value=sample(r,now)
     if(value.usage){
       total.input+=value.usage.input;total.read+=value.usage.cached
       total.output+=value.usage.output;total.total+=value.usage.total
     }
   }
   const last=read(db,'scan'),passive=read(db,'scheduled')
   const current=read(db,'active')
   const running=rows.some(r=>!r.reply&&r.at>now-age)
   const next=s.autoProbe&&canWatch(s)&&current?.key===tickKey(s)?current.next:null
   return {last,allowance,enabled:canWatch(s),nextScan:canWatch(s)&&passive?.at?passive.at+s.routeIntervalMinutes*minute:null,
     interval:s.routeIntervalMinutes,model:s.probeModel,effort:s.probeEffort,lowerModel:s.lowerModel,scheduled:s.autoProbe&&canWatch(s),
     every:s.probeEveryMinutes,dailyLimit:s.probeDailyLimit,next,running,today:total,trend:analysis.trend(recent.filter(r=>!r.changed&&r.reason!=='正在抽测…')),
     changed:recent.filter(r=>r.changed).length,
     samples:recent.slice(0,96),revision,others:rows.length-recent.length}
 })
}
function engine(ctx,run){
 return new Promise((resolve,reject)=>{
   const file=path.join(ctx.root,'engine/bin/codex-studio-native.exe')
   const digest=path.join(ctx.root,'desktop/resources/app/compact/native.sha256')
   const bad=()=>reject(Error('订阅抽测组件未通过本机校验。'))
   if(!fs.lstatSync(file).isFile()||!fs.lstatSync(digest).isFile())return bad()
   const hash=crypto.createHash('sha256')
   const source=fs.createReadStream(file)
   source.on('data',b=>hash.update(b))
   source.once('error',bad)
   source.once('end',()=>{
     try{
       if(hash.digest('hex')!==fs.readFileSync(digest,'ascii').trim())return bad()
       const current=cfg(ctx)
       if(!canWatch(current)||(run.scheduled&&!current.autoProbe)||current.probeModel!==run.model||current.probeEffort!==run.effort){
         resolve({ok:false,reason:'changed'});return
       }
       // 校验大文件期间用户可能切换账号、关闭自动抽测或进入低额度状态。
       if(!quota.allows(quota.current(ctx,current),run.scheduled,run.quotaAck)){
         resolve({ok:false,reason:'quota'});return
       }
       const env={CODEX_HOME:ctx.home}
       for(const k of ['USERPROFILE','SystemRoot','WINDIR','SystemDrive','LOCALAPPDATA','APPDATA','PROGRAMFILES','PROGRAMDATA','USERNAME','TEMP','TMP','HOMEDRIVE','HOMEPATH']){
         if(process.env[k])env[k]=process.env[k]
       }
       env.PATH=path.join(env.SystemRoot,'System32')
       // 不传递任何外部凭据、代理密钥、项目内容或可覆盖推理服务地址的环境变量。
       const child=cp.spawn(file,['studio-quality-check'],{cwd:ctx.root,env,windowsHide:true,stdio:['pipe','pipe','ignore']})
       let raw=''
       const timer=setTimeout(()=>child.kill(),123000)
       child.stdout.on('data',b=>{if(raw.length<16384)raw+=b.toString('utf8')})
       child.once('error',()=>{clearTimeout(timer);bad()})
       child.once('close',status=>{
         clearTimeout(timer)
         try{if(!status&&raw.length<16384){resolve(JSON.parse(raw));return}}catch{}
         resolve({ok:false,reason:'runtime'})
       })
       child.stdin.on('error',()=>{})
       child.stdin.end(JSON.stringify({mode:'run',consent:'subscription-synthetic-v1',seed:run.seed,model:run.model,effort:run.effort}))
     }catch{bad()}
   })
 })
}
function reserve(ctx,s,scheduled,now){
 return transaction(ctx,db=>{
   trim(db,now,s)
   const start=dayStart(now),id=crypto.randomBytes(14).toString('hex')
   if(scheduled){
     const armed=read(db,'active')
     if(!s.autoProbe){
       if(armed)set(db,'active',null)
       return null
     }
     const key=tickKey(s),next=now+s.probeEveryMinutes*minute
     if(armed?.key!==key||!Number.isSafeInteger(armed.next)){set(db,'active',{key,next});return null}
     if(now<armed.next)return null
     set(db,'active',{key,next})
     const count=db.prepare('SELECT COUNT(*) AS n FROM samples WHERE scheduled=1 AND at>=?').get(start).n
     if(count>=s.probeDailyLimit)return null
     // 未发送的跳过不占用当日次数。下一周期重新核对，不追补。
     if(quota.current(ctx,s,now).blocked)return null
   }
   const busy=db.prepare('SELECT 1 FROM samples WHERE reply IS NULL OR at>? LIMIT 1').get(now-15000)
   if(busy){if(scheduled)return null;throw Error('已有抽测在进行或刚结束，请稍后再试。')}
   const run={id,seed:crypto.randomInt(0,2**32),model:s.probeModel,effort:s.probeEffort,scheduled}
   db.prepare('INSERT INTO samples(id,at,scheduled,model,effort,seed,version) VALUES (?,?,?,?,?,?,?)').run(
      run.id,now,scheduled?1:0,run.model,run.effort,run.seed,revision)
   return run
 })
}
async function probe(ctx,params={},scheduled=false,now=Date.now()){
 const s=cfg(ctx)
 if(!canWatch(s)){if(scheduled)return;throw Error('请先开启后台用量统计和路由观测。')}
 if(!scheduled){
   if(params.accept!==true)throw Error('主动抽测需要先确认订阅用量。')
   if(params.model!==s.probeModel||params.effort!==s.probeEffort)throw Error(labels.changed)
   const guard=quota.current(ctx,s,now)
   if(!quota.allows(guard,false,params.quotaAck))throw Error(quota.warning(guard)+' 手动抽测前请确认本次用量。')
 }
 const run=reserve(ctx,s,scheduled,now)
 if(!run)return
 run.quotaAck=params.quotaAck
 let reply
 try{
   const fresh=cfg(ctx)
   if(!canWatch(fresh)||(scheduled&&!fresh.autoProbe)||tickKey(s)!==tickKey(fresh))reply={ok:false,reason:'changed'}
   else if(!quota.allows(quota.current(ctx,fresh,now),scheduled,run.quotaAck))reply={ok:false,reason:'quota'}
   else reply=safeResult(await (ctx.probe||engine)(ctx,run),run)
 }catch{reply={ok:false,reason:'runtime'}}
 const latest=cfg(ctx)
 transaction(ctx,db=>{
    if(!canWatch(latest))db.prepare('DELETE FROM samples WHERE id=?').run(run.id)
    else db.prepare('UPDATE samples SET reply=? WHERE id=?').run(JSON.stringify(reply),run.id)
 })
 return {ok:reply.ok,grade:reply.grade,reason:labels[reply.reason]||null,usage:reply.usage}
}
async function scan(ctx,params={},manual=false,now=Date.now()){
 const s=cfg(ctx)
 if(!canWatch(s))return {status:{enabled:false},report:null}
 const report=await analysis.inspect(ctx,s,params,now)
 if(manual)transaction(ctx,db=>{
   const a=report.all
   set(db,'scan',{at:now,total:a.total,known:a.known,mismatch:a.mismatch,conflict:a.conflict,lower:a.lower,
     role:params.role||'all',range:report.range,model:params.model||null,automatic:false})
 })
 return {status:summary(ctx,s,now),report}
}
async function periodic(ctx,now=Date.now()){
 const s=cfg(ctx)
 if(!canWatch(s))return
 const owner=crypto.randomBytes(10).toString('hex')
 const due=transaction(ctx,db=>{
   const last=read(db,'scheduled')
   if(last&&last.at<=now&&now-last.at<s.routeIntervalMinutes*minute)return false
   const lease=read(db,'lock')
   if(lease&&lease.until>now&&lease.until<now+4*minute)return false
   set(db,'lock',{owner,until:now+age})
   trim(db,now,s)
   return true
 })
 if(due){
   try{
     const report=await analysis.inspect(ctx,s,{range:'24h',role:'all'},now,true)
     const a=report.all
     const meta={at:now,total:a.total,known:a.known,header:a.header,mismatch:a.mismatch,conflict:a.conflict,lower:a.lower,tierChanged:a.tierChanged,range:report.range,role:'all',automatic:true}
     if(canWatch(cfg(ctx)))transaction(ctx,db=>{
       if(read(db,'lock')?.owner!==owner)return
       set(db,'scheduled',meta)
       if((read(db,'scan')?.at||0)<=now)set(db,'scan',meta)
     })
   }finally{transaction(ctx,db=>{if(read(db,'lock')?.owner===owner)set(db,'lock',null)})}
 }
 if(s.autoProbe)await probe(ctx,{},true,now)
 else if(due)transaction(ctx,db=>{if(read(db,'active'))set(db,'active',null)})
}
function rearm(ctx,changed){
 if(!['autoProbe','probeEveryMinutes','probeEffort','probeModel','usageStats','routeMonitor'].some(k=>Object.hasOwn(changed,k)))return
 const s=cfg(ctx)
 if(!canWatch(s)||!s.autoProbe){
   if(fs.existsSync(path.join(ctx.store,'live-compact','routing-v1')))transaction(ctx,db=>set(db,'active',null))
   return
 }
 transaction(ctx,db=>set(db,'active',{key:tickKey(s),next:Date.now()+s.probeEveryMinutes*minute}))
}
function memoryStatus(ctx){
 try{
   if(!fs.existsSync(path.join(ctx.store,'live-compact','routing-v1')))return null
   return use(ctx,db=>{
     const value=read(db,'memoryLast')
     return value?.state==='trimmed'&&number(value.at)?require('./memory.cjs').sanitize(value,value.at):null
   })
 }catch{return null}
}
function memoryManager(ctx){
 const memory=require('./memory.cjs')
 const claim=now=>transaction(ctx,db=>{
   const last=read(db,'memoryState')
   if(last?.until>now&&last.until<=now+30000)return null
   const next=memory.plan(last,now,true)
   if(!next)return null
   const owner=crypto.randomBytes(10).toString('hex')
   set(db,'memoryState',{...last,owner,until:now+30000})
   return {owner,...next}
 })
 const save=(slot,value)=>transaction(ctx,db=>{
   if(read(db,'memoryState')?.owner!==slot.owner)return
   set(db,'memoryState',value)
   if(value.state==='trimmed')set(db,'memoryLast',value)
 })
 return memory.manager(ctx,claim,save)
}
function start(ctx){
 const memory=memoryManager(ctx)
 let stopped=false,timer=null
 const schedule=ms=>{if(!stopped){timer=setTimeout(tick,ms);timer.unref?.()}}
 const tick=async()=>{
   try{if(!stopped)void memory(cfg(ctx)).catch(()=>{})}catch{}
   try{await periodic(ctx)}catch{}finally{schedule(60000)}
 }
 schedule(9500)
 return ()=>{stopped=true;clearTimeout(timer)}
}
module.exports={revision,rearm,memoryStatus,probe,scan,brief,summary,periodic,start,labels,engine,safeResult}
