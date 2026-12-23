'use strict'
// 只读本地统计文件。历史模式单独解析原生用量记录，两种来源不会混算。
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto'),readline=require('node:readline'),os=require('node:os')
const {DatabaseSync}=require('node:sqlite')
const schema=['input','cached','write','output','reasoning','total']
const day=d=>[d.getFullYear(),String(d.getMonth()+1).padStart(2,'0'),String(d.getDate()).padStart(2,'0')].join('-')
const localTime=n=>day(new Date(n))+' '+new Date(n).toTimeString().slice(0,8)
const plain=f=>{const stat=fs.lstatSync(f,{throwIfNoEntry:false});return !!stat&&!stat.isSymbolicLink()}
const roleNames={main:'主会话',agent:'子代理',internal:'内部任务'}
const kinds={sample:'普通',compact:'前台压缩',background:'后台压缩',historical:'原生压缩'}
const templates={v2:'第二次精简',v1:'第一次精简',upstream:'上游',other:'其他或未知'}
const builds={official:'原版窗口',custom:'备用窗口',shared:'共享历史'}
const anon=s=>crypto.createHash('sha256').update('studio-history-v1\n'+String(s)).digest('hex').slice(0,32)
const safe=s=>typeof s==='string'&&/^[a-zA-Z0-9._-]{1,80}$/.test(s)?s:'other'
const publicModel=s=>/^(?:gpt-|o[134](?:-|$)|codex-)[a-zA-Z0-9._-]{0,70}$/.test(s||'')?s:'custom-'+anon(s).slice(0,10)
const usageHome=()=>path.join(process.env.LOCALAPPDATA,'CodexPinned-0.177.4','live-compact')
const codexHome=()=>process.env.CODEX_HOME||path.join(os.homedir(),'.codex')
const hashes={
 'cb99fb31391617fa07b43aa0f928b5d1416b1381':'upstream','4b1ce7945a8b0cc984a79d9be1ddca0a190bd090':'upstream',
 d7688c2ffe8b568d166fd51858d924d6b8250ae7:'v1',c0b13825e3b62aed86dfbe7ebdae4d566744ad70:'v2'
}
function parse(args,now=new Date()){
 let days=1,date=day(now),mode='native',json=false,turns=false,study=false,thread='',fallback=false
 for(let i=0;i<args.length;i++){
  const a=args[i]
  if(a==='--json')json=true
  else if(a==='--if-empty-history')fallback=true
  else if(a==='--history')mode='history'
  else if(a==='--study'){mode='history';study=true}
  else if(a==='--turns')turns=true
  else if(a==='--thread'){
   thread=args[++i]||''
   if(!/^[a-f0-9]{8,32}$/.test(thread))throw Error('请输入统计中的匿名会话编号')
  }else if(a==='--days'){
   days=Number(args[++i])
   if(!Number.isSafeInteger(days)||days<1||days>365)throw Error('天数应为 1 至 365 的整数')
  }else if(a==='--date'){
   date=args[++i]||''
   if(!/^\d{4}-\d{2}-\d{2}$/.test(date)||day(new Date(date+'T00:00:00'))!==date)throw Error('日期请使用有效的本地日期，如 2026-12-23')
  }else throw Error('支持 --date、--days、--turns、--thread、--history、--study 和 --json')
 }
 if(study&&thread)throw Error('按需加载研究按全部会话统计，请移除 --thread')
 const end=new Date(date+'T00:00:00');end.setDate(end.getDate()+1)
 const start=new Date(end);start.setDate(start.getDate()-days)
 return {start:+start,end:+end,since:day(start),until:date,mode,turns,thread,study,json,fallback}
}
function empty(){return {请求:0,输入:0,缓存读取:0,缓存写入:0,未命中输入:0,输出:0,其中推理:0,合计:0,零命中:0,不完整响应:0}}
function add(a,x){
 a.请求++;a.输入+=x.input;a.缓存读取+=x.cached;a.缓存写入+=x.write
 a.未命中输入+=x.input-x.cached;a.输出+=x.output;a.其中推理+=x.reasoning;a.合计+=x.total
 if(x.input>0&&!x.cached)a.零命中++
 if(x.incomplete)a.不完整响应++
}
function finish(a){return {...a,缓存命中率百分比:a.输入?+(100*a.缓存读取/a.输入).toFixed(4):null,平均每次未命中输入:a.请求?+(a.未命中输入/a.请求).toFixed(1):null}}
function stats(options){
 const seen=new Set(),all=empty(),comp=empty(),groups=new Map(),threads=new Map(),turns=new Map(),dates=new Map(),models=new Map(),byRole=new Map()
 const summary={读取来源:options.mode==='history'?'共享目录历史记录（单独统计，可能包含其他客户端）':'新版 Studio 后台用量',开始日期:options.since,结束日期:options.until,忽略重复:0,忽略异常:0,无法读取的文件:0}
 function group(m,k){if(!m.has(k))m.set(k,empty());return m.get(k)}
 const materialize=(m,key)=>[...m].map(([label,v])=>({[key]:label,...finish(v)})).sort((a,b)=>b.输入-a.输入)
 const record=x=>{
  if(!x||x.v!==1||!Number.isSafeInteger(x.at)||!schema.every(k=>Number.isSafeInteger(x[k])&&x[k]>=0)
    ||x.cached>x.input||!['thread','turn','response'].every(k=>typeof x[k]==='string'&&/^[0-9a-f]{32}$/.test(x[k]))
    ||!Object.hasOwn(roleNames,x.role)||!Object.hasOwn(kinds,x.kind)) {summary.忽略异常++;return}
  if(x.at<options.start||x.at>=options.end||!x.thread.startsWith(options.thread))return
  const id=x.thread+'/'+x.response
  if(seen.has(id)){summary.忽略重复++;return}
  seen.add(id)
  summary.最后响应时间戳=Math.max(summary.最后响应时间戳||0,x.at)
  const role=roleNames[x.role],kind=kinds[x.kind],client=Object.hasOwn(builds,x.client)?builds[x.client]:'未知'
  const model=safe(x.model),effort=safe(x.effort),tier=safe(x.tier)
  const template=Object.hasOwn(templates,x.template)?templates[x.template]:'未知'
  const label=[client,safe(x.build),template,model,effort,tier].join(' · ')
  add(all,x);if(x.kind!=='sample')add(comp,x)
  add(group(groups,kind),x);add(group(byRole,role),x);add(group(models,label),x)
  add(group(dates,day(new Date(x.at))),x)
  const s=group(threads,x.thread);add(s,x);s.身份=role
  const t=group(turns,x.thread+'/'+x.turn);add(t,x);t.最后响应=Math.max(x.at,t.最后响应||0)
  if(x.kind!=='sample'&&x.input>0&&x.cached===0){
    const list=summary.零命中压缩样本??=[]
    list.push({时间:localTime(x.at),会话:x.thread.slice(0,12),输入:x.input,类别:kind})
    list.sort((a,b)=>b.输入-a.输入);if(list.length>10)list.pop()
  }
 }
 const report=()=>{
   const ret={...summary,会话数:threads.size,用户轮次及子任务轮次:turns.size,总计:finish(all),压缩合计:finish(comp),
    按请求类型:materialize(groups,'类型'),按执行者:materialize(byRole,'执行者'),按模型与强度:materialize(models,'窗口及构建_指令_模型_强度_服务档位'),按日期:materialize(dates,'日期').sort((a,b)=>a.日期.localeCompare(b.日期)),
    按会话:materialize(threads,'编号').map(row=>({...row,编号:row.编号.slice(0,12)}))}
   if(options.turns)ret.按轮次=[...turns].map(([label,o])=>{const [session,turn]=label.split('/');return {会话:session.slice(0,12),轮次:turn.slice(0,12),...finish(o),最后响应:localTime(o.最后响应)}}).sort((a,b)=>a.最后响应.localeCompare(b.最后响应))
   return ret
 }
 return {record,report,summary}
}
async function eachLine(file,accept){
 const stream=fs.createReadStream(file,{encoding:'utf8',highWaterMark:256*1024})
 const lines=readline.createInterface({input:stream,crlfDelay:Infinity})
 try{for await(const line of lines){if(line)accept(line)}}finally{lines.close();stream.destroy()}
}
async function localUsage(home,options,agg){
 const folder=path.join(home,'usage-v1')
 if(!plain(home)||!plain(folder))return
 for(const f of fs.readdirSync(folder)){
    const k=f.match(/^usage-(\d{4}-\d{2}-\d{2})-([a-f0-9]{32})\.jsonl$/)
    if(!k)continue
    const ms=Date.parse(k[1]+'T00:00:00')
    if(ms<options.start-86400000||ms>=options.end+86400000)continue
    const p=path.join(folder,f)
    if(!plain(p)||!fs.statSync(p).isFile())continue
    try{await eachLine(p,l=>{try{agg.record(JSON.parse(l))}catch{agg.summary.忽略异常++}})}catch{agg.summary.无法读取的文件++}
 }
}
function historyInfo(home){
 const file=path.join(home,'state_5.sqlite')
 if(!plain(file))throw Error('未找到本地历史库')
 const d=new DatabaseSync(file,{readOnly:true})
 d.exec('PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; PRAGMA busy_timeout=500;')
 return d
}
function studyBlock(s,k,n){
 const a=s[k]??={新增次数:0,字节数:0}
 a.新增次数++;a.字节数+=n
}
const facets={'host_skills.instructions':'技能目录','tools.deferred_namespaces':'延迟工具目录','tools.incremental_update':'增量工具说明','model.base_instructions':'基础指令','model.instructions':'模型切换与指令更新','persistent_mode.instructions':'持久模式说明','persistent_mode.turn_budget':'持久模式预算','current_time.reminder':'时间提醒','exec.command_sessions':'命令会话状态','memories.instructions':'记忆索引','permissions.instructions':'权限说明','multi_agent.role_instructions':'代理角色说明','multi_agent.mode_instructions':'代理模式说明'}
async function historical(home,options,agg){
 const database=historyInfo(home)
 let list
 try{list=database.prepare('SELECT id,rollout_path,source,cli_version FROM threads WHERE updated_at>=? AND created_at<?').all(Math.floor(options.start/1000),Math.ceil(options.end/1000))}finally{database.close()}
 // 旧会话有时保存 Windows 扩展路径，统一解析后的命名空间再判断根目录。
 const canonical=p=>process.platform==='win32'?path.toNamespacedPath(p).toLowerCase():p
 const roots=['sessions','archived_sessions'].map(k=>path.join(home,k)).filter(plain).map(p=>canonical(fs.realpathSync.native(p))+path.sep)
 const study=Object.create(null)
 for(const row of list){
  const tid=anon(row.id)
  if(!tid.startsWith(options.thread))continue
  if(!row.rollout_path||!plain(row.rollout_path)){agg.summary.无法读取的文件++;continue}
  let file
  try{file=fs.realpathSync.native(row.rollout_path)}catch{agg.summary.无法读取的文件++;continue}
  if(!file.endsWith('.jsonl')||!roots.some(p=>canonical(file).startsWith(p))){agg.summary.无法读取的文件++;continue}
  const role=/subagent/i.test(row.source)?'agent':/internal/i.test(row.source)?'internal':'main'
  const turns=new Map(),compacts=new Set(),records=[]
  let template='other'
  try{await eachLine(file,line=>{
    const heading=line.slice(0,120)
    if(!/"type"\s*:\s*"(token_usage_record|turn_context|compacted|world_state)"/.test(heading)
     &&!(options.study&&/"type"\s*:\s*"response_item"/.test(heading)&&line.includes('"developer"')))return
    try{
     const record=JSON.parse(line),v=record.payload,at=Date.parse(record.timestamp)
     if(!Number.isFinite(at)||at>=options.end)return
     if(record.type==='world_state'){
       const m=v.state?.model
       if(m?.instructions)template=hashes[m.instructions]||'other'
       else if(typeof m==='string')template='other'
       return
     }
     if(record.type==='turn_context'){turns.set(v.turn_id,safe(v.effort));return}
     if(record.type==='compacted'){if(v.compaction_response_id)compacts.add(anon(v.compaction_response_id));return}
     if(at<options.start)return
     if(record.type==='response_item'&&options.study&&v.role==='developer'){
       if(v.type==='additional_tools'){studyBlock(study,'工具定义',Buffer.byteLength(JSON.stringify(v.tools||[])));return}
       const keys=v.internal_chat_message_metadata_passthrough?.content_item_kinds||[]
       for(let i=0;i<keys.length;i++){
          const cat=Object.hasOwn(facets,keys[i])?facets[keys[i]]:'其他开发者片段'
          const text=v.content?.[i]?.text
          if(typeof text==='string')studyBlock(study,cat,Buffer.byteLength(text))
       }
       return
     }
     if(record.type!=='token_usage_record'||v.thread_id!==row.id||!v.response_id||!v.turn_id)return
     const u=v.usage
     if(!u)return
     records.push({v:1,at,client:'shared',build:'history',thread:tid,turn:anon(v.turn_id),response:anon(v.response_id),role,kind:'sample',model:publicModel(v.model),effort:turns.get(v.turn_id)||'unknown',tier:'unknown',template,
       input:u.input_tokens,cached:u.cached_input_tokens,write:u.cache_write_input_tokens||0,output:u.output_tokens,reasoning:u.reasoning_output_tokens||0,total:u.total_tokens})
    }catch{agg.summary.忽略异常++}
  })}catch{agg.summary.无法读取的文件++}
  for(const entry of records){if(compacts.has(entry.response))entry.kind='historical';agg.record(entry)}
 }
 if(options.study)agg.summary.指令增量研究=Object.entries(study).map(([类别,o])=>({类别,...o})).sort((a,b)=>b.字节数-a.字节数)
}
function archiveStats(home,opt){
 const target=path.join(home,'history.sqlite')
 if(!plain(home)||!plain(target)||opt.thread)return
 let d
 try{
   d=new DatabaseSync(target,{readOnly:true})
   d.exec('PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; PRAGMA busy_timeout=300;')
   const rows=d.prepare('SELECT kindOrigin AS kind, COUNT(*) AS n, SUM(beforeCount) AS b, SUM(afterCount) AS a FROM archive WHERE ts>=? AND ts<? GROUP BY kindOrigin').all(opt.start,opt.end)
   const summary={本地归档条数:0,按当前预览估算缩短Token:0,完全重复:0,连续重叠:0,阶段折叠:0}
   for(const x of rows){
     summary.本地归档条数+=x.n
     summary.按当前预览估算缩短Token+=Math.max(0,x.b-x.a)
     if(x.kind==='repeat')summary.完全重复+=x.n
     if(x.kind==='overlap')summary.连续重叠+=x.n
   }
   summary.阶段折叠=d.prepare('SELECT COUNT(*) n FROM folds WHERE ts>=? AND ts<?').get(opt.start,opt.end).n
   if(d.prepare("SELECT 1 FROM sqlite_master WHERE type='table' AND name='local_usage_v1'").get()){
    const v=d.prepare('SELECT SUM(projections) p,SUM(bytes) b,SUM(reused) r,SUM(blocked) k,SUM(diagnostics) d,SUM(reloaded) f FROM local_usage_v1 WHERE day>=? AND day<=?').get(opt.since,opt.until)
    Object.assign(summary,{本地处理次数:v.p||0,可复用正文总字节:v.b||0,本地管道少传字节:v.r||0,因前缀保护跳过次数:v.k||0,诊断预览:v.d||0,重新补交历史正文次数:v.f||0})
   }
   return summary
 }catch{return {异常:'归档统计暂不可读，模型用量仍可用'}}finally{d?.close()}
}
async function collect(options,home=usageHome(),source=codexHome()){
 const a=stats(options)
 if(options.mode==='history')await historical(source,options,a)
 else await localUsage(home,options,a)
 const r=a.report()
 if(options.mode==='native'&&!options.thread)r.本地上下文估算=archiveStats(home,options)
 return r
}
const N=n=>Number(n).toLocaleString('zh-CN',{maximumFractionDigits:1})
const P=n=>n==null?'无样本':Number(n).toFixed(2)+'%'
function present(r){
 const t=r.总计
 const lines=['# Codex Studio 用量 · '+r.开始日期+(r.开始日期===r.结束日期?'':' 至 '+r.结束日期),'',r.读取来源,
  ...(r.最后响应时间戳?['最后响应时间 '+localTime(r.最后响应时间戳)]:[]),'',
  N(t.请求)+' 次响应，'+N(r.会话数)+' 条会话，'+N(r.用户轮次及子任务轮次)+' 轮。输入缓存命中率 '+P(t.缓存命中率百分比)+'。','',
  '| 输入 | 缓存读取 | 未命中 | 缓存写入 | 输出 | 其中推理 |','| ---: | ---: | ---: | ---: | ---: | ---: |',
  '| '+[t.输入,t.缓存读取,t.未命中输入,t.缓存写入,t.输出,t.其中推理].map(N).join(' | ')+' |']
 function block(name,data,label){
  if(!data.length)return
  lines.push('','## '+name,'','| 分组 | 请求 | 输入 | 命中率 | 未命中 | 输出 |','| --- | ---: | ---: | ---: | ---: | ---: |')
  for(const row of data)lines.push('| '+[label(row),N(row.请求),N(row.输入),P(row.缓存命中率百分比),N(row.未命中输入),N(row.输出)].join(' | ')+' |')
 }
 if(!t.请求)lines.push('', '当前范围没有已记录的响应。新版统计从重新启动 Studio 后开始，查升级前的共享历史可加 --history。')
 block('请求类型',r.按请求类型,x=>x.类型)
 block('主会话与子代理',r.按执行者,x=>x.执行者)
 block('窗口、构建、指令、模型、强度和服务档位',r.按模型与强度,x=>x.窗口及构建_指令_模型_强度_服务档位)
 if(r.按日期.length>1)block('按日期',r.按日期,x=>x.日期)
 block('按输入量排序的前十个会话',r.按会话.slice(0,10),x=>x.编号+' '+x.身份)
 if(r.按轮次)block('逐轮明细',r.按轮次,x=>x.最后响应+' '+x.会话+' / '+x.轮次)
 if(r.零命中压缩样本?.length){
   lines.push('','## 零命中的压缩请求','')
   for(const x of r.零命中压缩样本)lines.push('- '+x.时间+' · '+x.会话+' · '+x.类别+' · 输入 '+N(x.输入))
 }
 const a=r.本地上下文估算
 if(a)lines.push('','## Studio 本地处理','',a.异常||('本地归档 '+N(a.本地归档条数)+' 条，其中完全重复 '+N(a.完全重复)+' 条，连续重叠 '+N(a.连续重叠)+' 条。阶段折叠 '+N(a.阶段折叠)+' 次。按归档估算缩短 '+N(a.按当前预览估算缩短Token)+' Token。'),...(a.本地处理次数?['','本地进程间少传 '+N(a.本地管道少传字节)+' 字节，前缀保护跳过 '+N(a.因前缀保护跳过次数)+' 次，生成 '+N(a.诊断预览)+' 份诊断预览。']:[]))
 if(r.指令增量研究){
  lines.push('','## 已记录的新增指令片段','', '按历史新增片段计量，不含后续请求复用，不代表实际计费。','')
  for(const x of r.指令增量研究)lines.push('- '+x.类别+' · '+N(x.新增次数)+' 次 · '+N(x.字节数)+' 字节')
 }
 lines.push('','命中率按缓存读取量除以输入总量计算。缓存写入与推理不重复加总。本地缩短量不等同于账单节省。')
 if(r.读取来源.startsWith('共享'))lines.push('历史模式只识别已记录的压缩和响应，无法还原未写入历史的后台请求。档位和指令分组取历史中可核实的状态。')
 if(r.忽略重复||r.忽略异常||r.无法读取的文件)lines.push('跳过重复 '+r.忽略重复+' 项，异常 '+r.忽略异常+' 项，无法读取 '+r.无法读取的文件+' 个文件。')
 return lines.join('\n')
}
module.exports={parse,stats,collect,present,archiveStats}
if(require.main===module)(async()=>{
 const opts=parse(process.argv.slice(2))
 let report=await collect(opts)
 if(opts.fallback&&opts.mode==='native'&&!opts.thread&&!report.总计.请求){
   report=await collect({...opts,mode:'history'})
   report.读取来源='共享目录历史记录（新版 Studio 暂无统计，可能包含其他客户端）'
 }
 console.log(opts.json?JSON.stringify(report,null,2):present(report))
})().catch(e=>{console.error(/^[\u4e00-\u9fff]/.test(e.message)?e.message:'统计暂时不可用，请检查本地数据目录。');process.exitCode=1})
