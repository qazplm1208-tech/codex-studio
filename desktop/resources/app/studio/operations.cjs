'use strict'
// 界面请求只能选择本机已有会话、日期或快照编号。路径、进程名和发布来源均在本机确定。
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto')
const {settings}=require('./settings.cjs')
const release=require('../studio-release.cjs')
const need=(ok,text)=>{if(!ok)throw Error(text)}
const plainText=s=>typeof s==='string'?s.replace(/[\x00-\x1f\x7f-\x9f]/g,' ').slice(0,180):''
const useful=(s,n)=>typeof s==='string'&&s.length<=n&&!s.includes('\0')
const homeDir=ctx=>path.join(ctx.store,'live-compact')
function json(file,max=24000){
 try{
   const st=fs.lstatSync(file)
   if(!st.isFile()||st.isSymbolicLink()||st.size>max)return {}
   return JSON.parse(fs.readFileSync(file,'utf8').replace(/^\uFEFF/,''))||{}
 }catch{return {}}
}
function current(ctx){
 const marker=json(path.join(ctx.root,'.codex-studio-install.json'),8*1024*1024)
 const valid=marker.product==='CodexStudio.Windows.x64.01774'&&marker.root?.toLowerCase()===ctx.root.toLowerCase()
 const official=json(path.join(ctx.root,'app/studio-version.json'))
 const hold=json(path.join(ctx.root,'update-hold.json'))
 const last=json(path.join(ctx.store,'official-source/last-check.json'))
 const cache=json(path.join(ctx.store,'official-source/latest.json'))
 const state=release.lastStatus(ctx.store)
 const ver=s=>/^[0-9.]{1,24}(?:-c\d{1,5})?$/.test(s)?s:null
 return {version:ctx.version,official:ver(official.version),cached:ver(cache.version),checked:last.success||null,note:plainText(last.note),
   previous:valid?ver(marker.rollbackVersion):null,paused:ver(hold.version),reason:plainText(hold.reason),
   latest:ver(state.latest),lastCheck:state.checked||null,lastSuccess:state.lastSuccess||null,
   result:plainText(state.result),error:plainText(state.reason),newer:!!(ver(state.latest)&&release.newer(state.latest)),
   job:require('./jobs.cjs').current(ctx),values:settings(ctx.root).values}
}
function id(s){
 need(typeof s==='string'&&/^[0-9a-f]{8,32}$/.test(s),'请选择有效的会话。')
 return s
}
function chunk(xs,page=0,n=16){
 const size=xs.length,total=Math.ceil(size/n)
 const index=Math.min(Math.max(0,page),Math.max(0,total-1))
 return {items:xs.slice(index*n,index*n+n),index,total,size}
}
async function usage(ctx,a){
 const u=require('../compact/usage.cjs')
 const presets={today:['--today'],yesterday:['--yesterday'],week:['--days','7'],month:['--days','30']}
 const args=['--merged','--top','20']
 const key=a.period||'today'
 if(key==='custom'&&useful(a.from,10)&&useful(a.to,10))args.push('--from',a.from,'--to',a.to)
 else if(Object.hasOwn(presets,key))args.push(...presets[key])
 else throw Error('请选择有效的日期范围。')
 if(a.build)args.push('--build',a.build)
 if(a.thread){args.push('--thread',id(a.thread));if(a.family)args.push('--family')}
 const detail=a.detail||'overview'
 need(['overview','issues','requests','threads','turns','tasks','agents','models','builds','quota'].includes(detail),'请选择有效的视图。')
 if(detail==='issues'||detail==='quota')args.push('--issues')
 if(detail==='requests')args.push('--requests')
 if(detail==='turns')args.push('--turns')
 const opts=u.parse(args)
 if(opts.requests)opts.requestPage=a.page||0
 const report=await u.collect(opts,homeDir(ctx),ctx.home)
 const sample={issues:report.缓存异常,requests:report.逐响应,threads:report.按会话,turns:report.按轮次?.reverse(),
     tasks:report.按任务,agents:report.按子代理,models:report.按推理强度,builds:report.按版本,quota:report.额度历史?.reverse()}[detail]
 const values=settings(ctx.root).values
 const result={detail,records:report.响应分页||chunk(sample||[],a.page),缓存健康:report.缓存健康,
   allowance:require('./quota.cjs').current(ctx,values),resumeEnabled:values.checkpointResume,largeInput:values.resumeMinTokens}
 if(key==='today'&&!a.thread&&!a.build)result.routeHint=require('./routes.cjs').brief(ctx)
 for(const k of ['开始日期','结束日期','最后响应时间戳','统计覆盖','会话数','任务轮数','用户轮次及子任务轮次','总计','压缩合计','压缩后首条',
    '单次响应均值','本地上下文估算','历史加速','异常数','忽略异常','无法读取的文件','额度观测数'])result[k]=report[k]
 for(const k of ['按请求类型','按执行者','按模型','按推理强度','按版本','按服务档位','按会话','按子代理',
    '按主会话归集','按任务','工具输入估算','缓存异常','额度快照','零命中压缩样本'])result[k]=(report[k]||[]).slice(0,12)
 result.按日期=(report.按日期||[]).map(x=>({日期:x.日期,输入:x.输入,输出:x.输出,未命中输入:x.未命中输入,缓存读取:x.缓存读取,请求:x.请求}))
 return result
}
function records(ctx){
 const cp=require('../compact/checkpoint.cjs')
 if(!fs.existsSync(path.join(ctx.sqlite,'state_5.sqlite')))return {rows:[]}
 return cp.records(ctx.home,ctx.sqlite)
}
async function list(ctx,a){
 const cp=require('../compact/checkpoint.cjs'),text=(a.search||'').trim().toLowerCase()
 const items=records(ctx).rows.map(r=>({full:r.tid,thread:r.tid.slice(0,12),title:cp.clean(r.name||r.title||path.basename(r.cwd||'')||'未命名',102),
   time:(r.updated_at||0)*1000})).filter(r=>!text||r.thread.includes(text)||r.title.toLowerCase().includes(text))
 const page=chunk(items,a.page,12),values=settings(ctx.root).values
 const allowance=await require('./resume-plan.cjs').annotate(ctx,values,page.items)
 return {...page,enabled:values.checkpointResume,allowance}
}
function select(ctx,a){
 const key=id(a.thread),rows=records(ctx).rows.filter(r=>r.tid.startsWith(key))
 need(rows.length===1,'未找到唯一的本机会话。请刷新列表再选择。')
 return rows[0]
}
async function preview(ctx,a,record){
 const cp=require('../compact/checkpoint.cjs')
 const values=settings(ctx.root).values
 need(values.checkpointResume,'精简续接已关闭，仍可完整打开原会话。')
 let db,data
 try{
   try{db=cp.store(homeDir(ctx))}catch{}
   data=await cp.snapshot(ctx.home,record,db)
 }finally{db?.close()}
 const state=data.state,advice=cp.recommend(state,values)
 const allowance=require('./quota.cjs').current(ctx,values)
 const previous=!!(state.interrupted&&data.lastConfirmed)
 need(!a.confirmed||previous,'没有可用的上次完整记录。')
 const note=cp.render(data,{confirmed:!!a.confirmed})
 const digest=crypto.createHash('sha256').update(record.tid+'\0'+note).digest('hex')
 return {thread:record.tid.slice(0,12),note,digest,allowance,noteBytes:Buffer.byteLength(note),confirmed:!!a.confirmed,previous,
   input:state.input||0,at:state.at,interrupted:state.interrupted,cached:!!data.cached,...advice}
}
async function reopen(ctx,a,create){
 const cp=require('../compact/checkpoint.cjs'),record=select(ctx,a)
 let target=record.id
 if(create){
   need(a.accept===true,'请先预览并确认精简笔记。')
   const p=await preview(ctx,a,record)
   need(p.digest===a.digest,'原会话有新进度，请重新预览笔记。')
   target=await cp.create({root:ctx.root,home:ctx.home,directory:homeDir(ctx),record,note:p.note,confirm:true})
 }
 const open=ctx.open||cp.open
 const label=require('../compact/history.cjs').key('thread',target).slice(0,12)
 try{await open(ctx.root,target,ctx.home)}
 catch{if(create)return {created:true,opened:false,thread:label};throw Error('未能打开原会话。')}
 return {created:create,opened:true,thread:label}
}
function snapshots(ctx,a,mode){
 const backup=require('../backup.cjs'),dir=backup.location(ctx.root,ctx.local)
 if(mode==='list')return {items:backup.inspect(ctx.root,dir).slice(0,12)}
 need(typeof a.backup==='string'&&/^[0-9]{13}-[a-f0-9]{12}$/.test(a.backup),'请选择有效的备份。')
 if(mode==='export')need(a.accept===true,'导出明文备份需要确认。')
 return backup.inspect(ctx.root,dir,a.backup,mode)
}
async function execute(ctx,name,a){
 switch(name){
  case 'studio_route_scan':
  case 'studio_route_read':return require('./routes.cjs').scan(ctx,a,name==='studio_route_scan')
  case 'studio_probe_once':return require('./routes.cjs').probe(ctx,a)
  case 'studio_clear_index':
   need(a.accept===true,'请确认仅清理本机用量索引。')
   return require('../compact/history-index.cjs').clear(homeDir(ctx))
  case 'studio_query':
   switch(a.view){
    case 'usage':return require('./report-worker.cjs').usage(ctx,a)
    case 'tasks':return list(ctx,a)
    case 'preview':return preview(ctx,a,select(ctx,a))
    case 'status':return current(ctx)
    case 'snapshots':return snapshots(ctx,a,'list')
    case 'verify':return snapshots(ctx,a,'verify')
   }
   break
  case 'studio_open':return reopen(ctx,a,false)
  case 'studio_continue':return reopen(ctx,a,true)
  case 'studio_export':return snapshots(ctx,a,'export')
  case 'studio_check':return require('./jobs.cjs').start(ctx,'check')
  case 'studio_upgrade':
  case 'studio_rollback':{
   const status=current(ctx),upgrade=name==='studio_upgrade'
   need(a.accept===true,'版本操作需要先确认。')
   need(!!a.version&&a.version===(upgrade?status.latest:status.previous)&&(!upgrade||status.newer),'版本信息已变化，请刷新后确认。')
   return require('./jobs.cjs').start(ctx,upgrade?'download':'rollback',a.version)
  }
  case 'studio_cancel':return require('./jobs.cjs').cancel(ctx,a.id)
 }
 throw Error('不支持此操作。')
}
module.exports={execute,current,usage,chunk}
