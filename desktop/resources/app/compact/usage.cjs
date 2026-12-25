'use strict'
// 仅读本机用量；合并模式优先采用专用后台记录，补充历史中缺失的响应。
const fs=require('node:fs'),path=require('node:path'),os=require('node:os')
const {DatabaseSync}=require('node:sqlite')
const metrics=require('./cache-metrics.cjs')
const schema=['input','cached','write','output','reasoning','total']
const day=d=>[d.getFullYear(),String(d.getMonth()+1).padStart(2,'0'),String(d.getDate()).padStart(2,'0')].join('-')
const localTime=n=>day(new Date(n))+' '+new Date(n).toTimeString().slice(0,8)
const plain=f=>{const stat=fs.lstatSync(f,{throwIfNoEntry:false});return !!stat&&!stat.isSymbolicLink()}
const roleNames={main:'主会话',agent:'子代理',internal:'内部任务'}
const kinds={sample:'普通',compact:'前台压缩',background:'后台压缩',historical:'原生压缩'}
const templates={v2:'第二次精简',v1:'第一次精简',upstream:'上游',other:'其他或未知'}
const builds={official:'原版窗口',custom:'备用窗口',shared:'共享历史'}
const {index,resolveId,eachLine}=require('./history.cjs')
const {historical,safe,modelName}=require('./usage-history.cjs')
const usageHome=()=>path.join(process.env.LOCALAPPDATA,'CodexPinned-0.177.4','live-compact')
const codexHome=()=>process.env.CODEX_HOME||path.join(os.homedir(),'.codex')

function parse(args,now=new Date()){
 let days=1,date=day(now),from='',to='',mode=args.includes('--study')?'history':'native',thread='',build='',top=10,range=false
 let noIndex=false,study=false,json=false,turns=false,requests=false,issues=false,fallback=false,family=false
 const valid=s=>{if(!/^\d{4}-\d{2}-\d{2}$/.test(s)||day(new Date(s+'T00:00:00'))!==s)throw Error('日期格式为本地年-月-日');return s}
 const number=(s,max)=>{if(!/^\d+$/.test(s)||+s<1||+s>max)throw Error('数量应为 1 至 '+max+' 之间的整数');return +s}
 for(let i=0;i<args.length;i++){
  const a=args[i]
  if(a==='--json')json=true
  else if(a==='--no-index')noIndex=true
  else if(a==='--if-empty-history')fallback=true
  else if(['--native','--history','--merged'].includes(a))mode=a.slice(2)
  else if(a==='--study')study=true
  else if(a==='--turns')turns=true
  else if(a==='--requests')requests=true
  else if(a==='--issues')issues=true
  else if(a==='--family')family=true
  else if(a==='--top')top=number(args[++i],200)
  else if(a==='--build'){
   build=args[++i]||''
   if(!/^(?:history|upstream|c[1-9]\d*|\d+\.\d+\.\d+-c[1-9]\d*)$/.test(build))throw Error('构建筛选只支持 c 数字、完整版本、upstream 或 history')
  }else if(a==='--thread'){
   thread=args[++i]||''
   if(!/^[a-f0-9]{8,32}$/.test(thread))throw Error('请输入统计中的匿名会话编号')
  }else if(a==='--days'){days=number(args[++i],365);range=true}
  else if(a==='--date'){date=valid(args[++i]||'');range=true}
  else if(a==='--from')from=valid(args[++i]||'')
  else if(a==='--to')to=valid(args[++i]||'')
  else if(a==='--today'||a==='--yesterday'){
   const temp=new Date(now);temp.setDate(temp.getDate()-(a==='--yesterday'?1:0));date=day(temp);range=true
  }else throw Error('未知选项。使用 --help 查看时间、版本、会话和诊断筛选。')
 }
 if(study&&(thread||build))throw Error('分析新增片段不能限定单个会话或构建版本')
 if(study&&mode==='native')throw Error('分析新增片段需要读取历史，请使用 --history 或 --merged')
 if(family&&!thread)throw Error('连同子代理统计需要指定 --thread')
 if((from||to)&&(range||!from||!to))throw Error('自定义时间段需要成对使用 --from 和 --to，不能再指定其他日期')
 const end=new Date((to||date)+'T00:00:00');end.setDate(end.getDate()+1)
 let start=new Date(end)
 if(from){start=new Date(from+'T00:00:00');date=to}
 else start.setDate(start.getDate()-days)
 if(+end<=+start||+end-+start>365*86400000+7200000)throw Error('时间段须按先后顺序且不超过 365 天')
 return {start:+start,end:+end,since:day(start),until:date,mode,turns,thread,study,json,fallback,requests,issues,build,family,top,noIndex}
}
function empty(){return {请求:0,输入:0,缓存读取:0,缓存写入:0,未命中输入:0,输出:0,其中推理:0,合计:0,零命中:0,不完整响应:0}}
function add(a,x){
 a.请求++;a.输入+=x.input;a.缓存读取+=x.cached;a.缓存写入+=x.write
 a.未命中输入+=x.input-x.cached;a.输出+=x.output;a.其中推理+=x.reasoning;a.合计+=x.total
 if(x.input>0&&!x.cached)a.零命中++
 if(x.incomplete)a.不完整响应++
}
function finish(a){
 const avg=n=>a.请求?+(n/a.请求).toFixed(1):null
 return {...a,缓存命中率百分比:a.输入?+(100*a.缓存读取/a.输入).toFixed(4):null,
   平均每次输入:avg(a.输入),平均每次缓存读取:avg(a.缓存读取),平均每次未命中输入:avg(a.未命中输入),平均每次输出:avg(a.输出)}
}

const toolNames={read:'读取与检索',shell:'终端',code:'代码执行',edit:'编辑',web:'网络',archive:'归档回读',agent:'子代理',search:'工具查询',image:'图像',mcp:'MCP',other:'其他工具'}
const causes={model:'模型',format:'格式或并行设置',base:'基础指令',tools:'工具定义',developer:'开发者指令',tool_output:'工具结果',tool_call:'工具调用',user:'用户输入',checkpoint:'压缩检查点',shorter:'输入缩短',message:'消息',reasoning:'推理项',trigger:'压缩触发',same:'相同',append:'仅追加'}
const known=(o,k,otherwise='未知')=>Object.hasOwn(o,k)?o[k]:otherwise
const small=n=>Number.isSafeInteger(n)&&n>=0?n:null
const digest=s=>typeof s==='string'&&/^[a-f0-9]{16}$/.test(s)?s:null
const isId=v=>typeof v==='string'&&/^[a-f0-9]{32}$/.test(v)
const round=n=>+n.toFixed(2)
const isNative=x=>x.client!=='shared'
const versionLabel=x=>isNative(x)?'Studio '+safe(x.build):x.template==='upstream'?'上游模板（未证实构建）':x.template==='other'?'共享历史（未知构建）':'历史精简模板（未证实构建）'
function buildFilter(x,build){
 if(!build)return true
 if(build==='history')return !isNative(x)
 if(build==='upstream')return !isNative(x)&&x.template==='upstream'
 return isNative(x)&&(x.build===build||(build[0]==='c'&&safe(x.build).endsWith('-'+build)))
}
const severity=(x,v)=>x.input>0&&(!x.cached||(x.kind!=='sample'&&x.cached<x.input*.8)||(v?.expectedRead>4096&&x.cached<v.expectedRead*.5))
function describe(x,prev){
 const c=x.cache?.schema===1?x.cache:null
 const gap=small(c?.gapMs)??(prev&&x.at>=prev.at?x.at-prev.at:null)
 const after=c?.afterCompact===true||(!c&&prev?.kind==='compact')||(!c&&prev?.kind==='historical')
 const signs=[]
 const finish=metrics.ending(x)
 if(finish==='interrupted')signs.push('可继续的流中断')
 if(finish==='unknown')signs.push('结束标记未确认')
 if(finish==='failed')signs.push('响应未完成')
 if(after)signs.push('压缩后的首条')
 if(c?.modelChanged)signs.push('模型变化')
 if(c?.tierChanged)signs.push('服务档位变化')
 if(c?.effortChanged)signs.push('推理强度变化')
 if(c?.baseChanged)signs.push('基础段变化')
 if(c?.toolsChanged)signs.push('工具集合变化')
 if(c?.windowChanged)signs.push('上下文窗口切换')
 if(c?.routeChanged)signs.push('缓存键或保留设置变化')
 if(gap>=3600000)signs.push('请求间隔较长')
 if(c?.first)signs.push('本进程首次观测')
 if(!c)signs.push('未记录请求指纹')
 const equal=!!c&&['same','append'].includes(c.change)
 const category=known(causes,c?.change,'无基线')
 const where=small(c?.firstDiff)
 let reason=where!=null?(where===0?'输入前的控制参数变化':'输入第 '+where+' 项：'+category):equal?'已有前缀一致':c?'本进程尚无基线':'只有用量记录'
 if(equal&&severity(x,c))reason+='；仅凭客户端不能确定未命中的原因'
 return {时间:localTime(x.at),会话:x.thread.slice(0,12),轮次:x.turn.slice(0,12),响应:x.response.slice(0,12),版本:versionLabel(x),类型:kinds[x.kind],
   模型:modelName(x.model),强度:safe(x.effort),档位:safe(x.tier),输入:x.input,缓存读取:x.cached,未命中输入:x.input-x.cached,输出:x.output,合计:x.total,
   命中率百分比:x.input?round(x.cached*100/x.input):null,未命中拆分:metrics.split(x,c),上下文校准:metrics.budget(x),流状态:finish,
   已实测前缀:!!c,请求间隔毫秒:gap,间隔来源:small(c?.gapMs)!=null?'上次响应至请求':gap!=null?'两次响应间隔':'未知',
   基础段指纹:digest(c?.baseSig),工具指纹:digest(c?.toolsSig),之前项数:small(c?.previousItems),连续一致项数:small(c?.matchedItems),首差项:where,
   首差类别:category,压缩后首条:!!after,预估复用:small(c?.expectedRead),判断:reason,迹象:signs,异常:severity(x,c)}
}
function stats(options,catalog){
 const choices={native:'Studio 后台用量',history:'共享目录历史记录（不含未写入历史的后台用量）',merged:'后台与共享历史交叉核对（相同响应只计一次）'}
 const summary={读取来源:choices[options.mode],开始日期:options.since,结束日期:options.until,忽略重复:0,忽略异常:0,无法读取的文件:0}
 const coverage={候选会话:0,可读会话:0,压缩文件:0,不可读会话:0,部分可读会话:0,有用量会话:0,可读率百分比:null,后台独有:0,历史独有:0,两边均有:0,计数冲突:0}
 const health=metrics.meter()
 const seen=new Map(),snapshots=new Map(),parents=new Map(catalog?.parents||[])
 const identify=(id)=>{
   const chain=new Set()
   while(parents.has(id)&&chain.size<64&&!chain.has(id)){chain.add(id);id=parents.get(id)}
   return id
 }
 const matches=tid=>!options.thread||tid.startsWith(options.thread)||(options.family&&identify(tid).startsWith(options.thread))
 const limit=snap=>{
   const k=[snap.limit,snap.mode,snap.minutes,snap.reset,snap.used].join('/')
   if((snapshots.get(k)?.at??0)<snap.at)snapshots.set(k,snap)
 }
 let serial=0
 const record=x=>{
   if(!x||x.v!==1||!Number.isSafeInteger(x.at)||!schema.every(k=>Number.isSafeInteger(x[k])&&x[k]>=0)||x.cached>x.input
      ||!isId(x.thread)||!isId(x.turn)||!isId(x.response)||!Object.hasOwn(roleNames,x.role)||!Object.hasOwn(kinds,x.kind)){
     summary.忽略异常++;return
   }
   if(x.at<options.start||x.at>=options.end)return
   if(isId(x.cache?.parent)&&!parents.has(x.thread))parents.set(x.thread,x.cache.parent)
   let rows=seen.get(x.thread)
   if(!rows){rows=new Map();seen.set(x.thread,rows)}
   const old=rows.get(x.response)
   if(!old){rows.set(x.response,{entry:x,shared:!isNative(x),native:isNative(x),conflict:false,order:serial++});return}
   summary.忽略重复++
   if(schema.some(field=>x[field]!==old.entry[field]))old.conflict=true
   if(!isNative(x))old.shared=true
   else if(!old.native){old.entry=x;old.native=true}
 }
 // 按会话归并后立即释放逐响应记录；相同总量的分组仍按首条时间和原输入顺序排列。
 const first=new WeakMap()
 let at=0,seq=0
 const orderByTime=(a,b)=>a.at-b.at||a.order-b.order
 const group=(table,k)=>{
    let value=table.get(k)
    if(!value){value=empty();table.set(k,value);first.set(value,{at,order:seq})}
    else{
       const old=first.get(value)
       if(at<old.at||(at===old.at&&seq<old.order)){old.at=at;old.order=seq}
    }
    return value
 }
 const table=(m,key)=>[...m].sort(([,a],[,b])=>b.合计-a.合计||orderByTime(first.get(a),first.get(b)))
   .map(([label,v])=>({[key]:label,...finish(v)}))
 const top=options.issues?500:10
 const important=(a,b)=>b.item.未命中输入-a.item.未命中输入||orderByTime(a,b)
 const paged=Number.isSafeInteger(options.requestPage)&&options.requestPage>=0
 const pageSize=16,requestLimit=paged?(options.requestPage+1)*pageSize:Infinity
 const newest=(a,b)=>orderByTime(b,a)
  const all=empty(),comp=empty(),groups=new Map(),threads=new Map(),turns=new Map(),dates=new Map(),models=new Map(),byRole=new Map()
  const buildsMap=new Map(),speed=new Map(),modelTotals=new Map(),efforts=new Map(),taskMap=new Map(),families=new Map(),tools=new Map()
  const details=[],problems=[],after=empty(),lost=[]
  const ct={后台独有:0,历史独有:0,两边均有:0,计数冲突:0}
  let diag=0,totalAfter=0,beforeComp=0,issues=0
 const flush=tid=>{
  const rows=seen.get(tid)
  if(!rows)return
  seen.delete(tid)
  if(!matches(tid))return
  let prior
  const parent=identify(tid)
  const selected=[...rows.values()].sort((a,b)=>a.entry.at-b.entry.at||a.order-b.order)
  for(const {entry:x,native,shared,conflict,order} of selected){
    if(!buildFilter(x,options.build))continue
    at=x.at;seq=order
    if(native&&shared)ct.两边均有++
    else if(native)ct.后台独有++
    else ct.历史独有++
    if(conflict)ct.计数冲突++
    summary.最后响应时间戳=Math.max(summary.最后响应时间戳||0,x.at)
    const role=roleNames[x.role],kind=kinds[x.kind],client=known(builds,x.client)
    const effort=safe(x.effort),tier=safe(x.tier),model=modelName(x.model)
    const label=[client,safe(x.build),known(templates,x.template),model,effort,tier].join(' · ')
    add(all,x)
    if(x.kind!=='sample')add(comp,x)
    add(group(groups,kind),x);add(group(byRole,role),x);add(group(models,label),x)
    add(group(speed,tier==='priority'||tier==='fast'?'Fast 加速':tier==='default'||tier==='standard'?'普通':tier==='unknown'?'未知':tier),x)
    add(group(modelTotals,model),x)
    add(group(buildsMap,versionLabel(x)),x);add(group(efforts,model+' · '+effort),x)
    add(group(dates,day(new Date(x.at))),x)
    const s=group(threads,x.thread)
    add(s,x);s.身份=role;s.根会话=parent.slice(0,12)
    const fam=group(families,parent);add(fam,x)
    fam.子代理请求=(fam.子代理请求||0)+(x.role==='agent'?1:0)
    const t=group(turns,x.thread+'/'+x.turn);add(t,x);if(options.turns)t.最后响应=localTime(x.at)
    const task=group(taskMap,parent+'/'+(isId(x.root)?x.root:x.turn));add(task,x)
    task.子代理请求=(task.子代理请求||0)+(x.role==='agent'?1:0)
    const c=x.cache?.schema===1?x.cache:null
    health.record(x,c,prior)
    if(c){
      diag++
      for(const [name,val] of Object.entries(c.tools||{})){
        if(!Object.hasOwn(toolNames,name)||!val||!['calls','results','bytes'].every(k=>small(val[k])!=null))continue
        if(!tools.has(name))tools.set(name,{工具:toolNames[name],请求数:0,调用出现次数:0,结果出现次数:0,输入结果字节:0})
        const r=tools.get(name);r.请求数++;r.调用出现次数+=val.calls;r.结果出现次数+=val.results;r.输入结果字节+=val.bytes
      }
    }
    if(x.kind==='sample'&&((c&&c.afterCompact)||(!c&&['compact','historical'].includes(prior?.kind)))){
      add(after,x)
      if(prior&&['compact','historical'].includes(prior.kind)){
        totalAfter+=x.input;beforeComp+=prior.input
      }
    }
    if(x.kind!=='sample'){
      if(x.input>0&&x.cached===0)lost.push({at,order,item:{时间:localTime(x.at),会话:x.thread.slice(0,12),输入:x.input,类别:kind}})
    }
    const problem=severity(x,c)
    if(problem)issues++
    if(options.requests||problem){
      const item=describe(x,prior)
      const ref={at,order,item}
      if(problem){
        problems.push(ref)
        if(problems.length>2*top){problems.sort(important);problems.length=top}
      }
      if(options.requests){
        details.push(ref)
        if(details.length>2*requestLimit){details.sort(newest);details.length=requestLimit}
      }
    }
    if(x.kind!=='background')prior=x
  }
 }
 const report=()=>{
  for(const tid of seen.keys())flush(tid)
  const snap=Array.from(snapshots.values()).sort((a,b)=>a.at-b.at)
  const sessions=table(threads,'编号').map(row=>({...row,编号:row.编号.slice(0,12)}))
  const turnsOf=map=>table(map,'id').map(({id,...v})=>{
   const [session,turn]=id.split('/')
   return {会话:session.slice(0,12),轮次:turn.slice(0,12),...v}
  })
  const windows=new Map()
  for(const q of snap){
    const key=q.limit+'/'+q.mode+'/'+q.minutes
    const t=windows.get(key)
    windows.set(key,{额度组:q.limit,窗口分钟:q.minutes,窗口:q.mode,最早已用百分比:t?.重置毫秒===q.reset?t.最早已用百分比:q.used,已用百分比:q.used,剩余百分比:q.remaining,重置毫秒:q.reset,重置时间:q.reset?localTime(q.reset):null,记录时间:localTime(q.at)})
  }
  const ret={...summary,缓存健康:health.report(),统计覆盖:{...coverage,...ct,有前缀诊断的请求:diag},会话数:threads.size,用户轮次及子任务轮次:turns.size,任务轮数:taskMap.size,总计:finish(all),压缩合计:finish(comp),
    按请求类型:table(groups,'类型'),按执行者:table(byRole,'执行者'),按模型与强度:table(models,'窗口及构建_指令_模型_强度_服务档位'),按日期:table(dates,'日期').sort((a,b)=>a.日期.localeCompare(b.日期)),
    按版本:table(buildsMap,'版本'),按模型:table(modelTotals,'模型'),按服务档位:table(speed,'档位'),按推理强度:table(efforts,'模型与强度'),按会话:sessions,
    按子代理:sessions.filter(x=>x.身份===roleNames.agent),按主会话归集:table(families,'编号').map(v=>({...v,编号:v.编号.slice(0,12)})),按任务:turnsOf(taskMap),
    单次响应均值:{输入:all.请求?round(all.输入/all.请求):null,未命中:all.请求?round(all.未命中输入/all.请求):null,输出:all.请求?round(all.输出/all.请求):null},
    压缩后首条:{...finish(after),压缩前总输入:beforeComp,配对后总输入:totalAfter,输入缩短比例百分比:beforeComp?round((1-totalAfter/beforeComp)*100):null},
    工具输入估算:[...tools.values()].map(x=>({...x,估算Token:Math.ceil(x.输入结果字节/4)})).sort((a,b)=>b.输入结果字节-a.输入结果字节),
    异常数:issues,缓存异常:problems.sort(important).slice(0,top).map(x=>x.item),
    额度快照:[...windows.values()],额度观测数:snap.length,显示上限:options.top||10,模式:options.mode,筛选版本:options.build||null}
  if(lost.length)ret.零命中压缩样本=lost.sort((a,b)=>b.item.输入-a.item.输入||orderByTime(a,b)).slice(0,10).map(x=>x.item)
  if(options.turns)ret.按轮次=turnsOf(turns).sort((a,b)=>a.最后响应.localeCompare(b.最后响应))
  if(options.requests&&paged){
    const size=all.请求,total=Math.ceil(size/pageSize),index=Math.min(options.requestPage,Math.max(0,total-1))
    ret.响应分页={items:details.sort(newest).slice(index*pageSize,(index+1)*pageSize).map(x=>x.item),size,total,index}
  }else if(options.requests)ret.逐响应=details.sort(orderByTime).map(x=>x.item)
  if(options.issues)ret.额度历史=snap.map(q=>({时间:localTime(q.at),额度组:q.limit,窗口:q.mode,分钟:q.minutes,已用百分比:q.used,剩余百分比:q.remaining,重置时间:q.reset?localTime(q.reset):null}))
  return ret
 }
 return {record,report,summary,coverage,matches,limit,flush}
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
    try{const over=await eachLine(p,l=>{try{agg.record(JSON.parse(l))}catch{agg.summary.忽略异常++}});agg.summary.忽略异常+=over}catch{agg.summary.无法读取的文件++}
 }
}
function archiveStats(home,opt){
 const target=path.join(home,'history.sqlite')
 if(!plain(home)||!plain(target)||opt.thread||opt.build)return
 let d
 try{
   d=new DatabaseSync(target,{readOnly:true})
   d.exec('PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; PRAGMA busy_timeout=300;')
   const rows=d.prepare('SELECT kindOrigin AS kind, COUNT(*) AS n, SUM(beforeCount) AS b, SUM(afterCount) AS a FROM archive WHERE ts>=? AND ts<? GROUP BY kindOrigin').all(opt.start,opt.end)
   const summary={本地归档条数:0,按当前预览估算缩短Token:0,完全重复:0,连续重叠:0,增量:0,阶段折叠:0}
   for(const x of rows){
     summary.本地归档条数+=x.n
     summary.按当前预览估算缩短Token+=Math.max(0,x.b-x.a)
     if(x.kind==='repeat')summary.完全重复+=x.n
     if(x.kind==='overlap')summary.连续重叠+=x.n
     if(x.kind==='delta')summary.增量+=x.n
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
 let catalog=null
 const sqlite=source===codexHome()&&process.env.CODEX_SQLITE_HOME?process.env.CODEX_SQLITE_HOME:source
 if(options.mode!=='native'||options.thread||options.family){
   try{catalog=index(source,sqlite)}catch(e){
    if(options.mode==='history')throw e
   }
 }
 const opt={...options,thread:resolveId(catalog,options.thread)}
 const a=stats(opt,catalog)
 if(opt.mode!=='history')await localUsage(home,opt,a)
 if(opt.mode!=='native'){
   if(catalog){
      const cache=require('./history-index.cjs').create(home,catalog,opt)
      try{await historical(catalog,opt,a,cache)}
      finally{if(cache)a.summary.历史加速=cache.close()}
   }else {a.coverage.索引不可用=true;a.summary.无法读取的文件++}
 }
 const r=a.report()
 if(opt.mode!=='history'&&!opt.thread&&!opt.build)r.本地上下文估算=archiveStats(home,opt)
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
  lines.push('','## '+name,'','| 分组 | 请求 | 输入 | 命中率 | 未命中 | 输出 | 总 Token |','| --- | ---: | ---: | ---: | ---: | ---: | ---: |')
  for(const row of data)lines.push('| '+[label(row),N(row.请求),N(row.输入),P(row.缓存命中率百分比),N(row.未命中输入),N(row.输出),N(row.合计)].join(' | ')+' |')
 }
 if(!t.请求)lines.push('', '当前范围没有可核对的逐响应记录，不代表没有消耗。'+(r.模式==='native'?'查看共享历史可加 --merged。':''))

 const c=r.统计覆盖,top=r.显示上限
 if(r.模式!=='native'){
   lines.push('',c.索引不可用?'历史索引不可用；仅列出可核实的后台用量。':
    '历史文件覆盖：'+c.可读会话+'/'+c.候选会话+'（'+P(c.可读率百分比)+'，含 '+c.压缩文件+' 份 Zstandard）。部分可读 '+c.部分可读会话+'，含用量 '+c.有用量会话+'。')
 }
 if(r.模式==='merged')lines.push('双方重合 '+c.两边均有+'，仅后台 '+c.后台独有+'，仅历史 '+c.历史独有+'，计数冲突 '+c.计数冲突+'（优先后台）。')
 if(r.历史加速)lines.push('本机历史索引复用 '+r.历史加速.命中+' 份，重新读取 '+r.历史加速.重读+' 份。')
 lines.push('每次响应平均：输入 '+N(r.单次响应均值.输入||0)+'，未命中 '+N(r.单次响应均值.未命中||0)+'，输出 '+N(r.单次响应均值.输出||0)+'。')
 block('请求类型',r.按请求类型,x=>x.类型)
 const a0=r.压缩后首条
 if(a0.请求)lines.push('压缩后的首条普通请求 '+a0.请求+' 次，平均输入 '+N(a0.输入/a0.请求)+'，与可配对的压缩输入相比缩短 '+P(a0.输入缩短比例百分比)+'。')
 block('版本对比（未证实的构建不猜测版本号）',r.按版本,x=>x.版本)
 block('加速与普通',r.按服务档位,x=>x.档位)
 block('模型总量',r.按模型,x=>x.模型)
 if(r.按推理强度.length){
   lines.push('','## 模型与推理强度（单次响应均值，命中率按输入加权）','',
     '| 模型与强度 | 请求 | 平均输入 | 平均缓存读取 | 命中率 | 平均未命中 | 平均输出 |','| --- | ---: | ---: | ---: | ---: | ---: | ---: |')
   for(const v of r.按推理强度)lines.push('| '+[v.模型与强度,N(v.请求),N(v.平均每次输入),N(v.平均每次缓存读取),P(v.缓存命中率百分比),N(v.平均每次未命中输入),N(v.平均每次输出)].join(' | ')+' |')
 }
 block('主会话与子代理',r.按执行者,x=>x.执行者)
 block('窗口、构建、指令、模型、强度和服务档位',r.按模型与强度,x=>x.窗口及构建_指令_模型_强度_服务档位)
 if(r.按日期.length>1)block('按日期',r.按日期,x=>x.日期)
 block('会话总量排名（输入与输出合计）',r.按会话.slice(0,top),x=>x.编号+' '+x.身份)
 block('子代理用量明细',r.按子代理.slice(0,top),x=>x.编号+' → 根会话 '+x.根会话)
 block('主会话及其子代理合计',r.按主会话归集.slice(0,top),x=>x.编号+' · 子代理 '+x.子代理请求+' 次')
 block('按根任务归集（含子任务）',r.按任务.slice(0,top),x=>x.会话+' / '+x.轮次+' · 子代理 '+x.子代理请求+' 次')
 if(r.工具输入估算.length){
   lines.push('','## 工具结果占用估算（重复发送的结果逐次计入）','','| 类别 | 出现请求 | 结果出现 | 字节 | 粗估 Token |','|---|---:|---:|---:|---:|')
   for(const row of r.工具输入估算)lines.push('| '+[row.工具,N(row.请求数),N(row.结果出现次数),N(row.输入结果字节),N(row.估算Token)].join(' | ')+' |')
   lines.push('仅统计启用诊断后的逻辑请求。按序列化字节数除以 4 粗估，不是新增消耗或计费明细。')
 }
 lines.push('','## 服务端额度快照')
 if(!r.额度快照.length)lines.push('当前范围没有可核对的额度快照，不代表额度为零。')
 for(const x of r.额度快照)lines.push('- '+x.记录时间+' · '+x.额度组+' · '+x.窗口分钟+' 分钟，剩余 '+P(x.剩余百分比)+'，重置 '+(x.重置时间||'未知'))
 if(r.额度历史?.length)for(const x of r.额度历史.slice(-top))lines.push('  - '+x.时间+' · '+x.额度组+' '+x.分钟+' 分钟，剩余 '+P(x.剩余百分比))
 lines.push('','## 缓存诊断','已记录请求前缀 '+c.有前缀诊断的请求+' 条；零命中或异常偏低 '+r.异常数+' 条。')
 for(const x of (r.逐响应||r.缓存异常)){
   const flags=x.迹象.join('、')
   const context=x.之前项数==null?'':' · 前缀 '+x.连续一致项数+'/'+x.之前项数
   const model=' · '+x.模型+' / '+x.强度+' / '+x.档位
   lines.push('- '+x.时间+' · '+x.会话+' / '+x.响应+' · '+x.类型+' · 输入 '+N(x.输入)+' · 未命中 '+N(x.未命中输入)+' · 实读 '+N(x.缓存读取)+
     ' · 可复用估计 '+(x.预估复用==null?'未知':N(x.预估复用))+' · '+x.判断+context+model+(flags?' · '+flags:'')+
     (x.请求间隔毫秒==null?'':' · '+x.间隔来源+' '+N(x.请求间隔毫秒/1000)+' 秒'))
 }
 lines.push('预估来自逻辑请求共同前缀及上次输入量，不表示服务端一定保留或采用。')
 if(r.按轮次)block('逐轮明细',r.按轮次,x=>x.最后响应+' '+x.会话+' / '+x.轮次)
 if(r.零命中压缩样本?.length){
   lines.push('','## 零命中的压缩请求','')
   for(const x of r.零命中压缩样本)lines.push('- '+x.时间+' · '+x.会话+' · '+x.类别+' · 输入 '+N(x.输入))
 }
 const review=r.缓存健康
 if(review?.完整前缀){
   lines.push('','## 前缀对照',N(review.完整前缀)+' 条可拆分。估计增长内未命中 '+N(review.增长内未命中)+'，原前缀差额 '+N(review.原前缀差额)+'，其他无法拆分 '+N(review.无法拆分)+'。差额不等于缓存过期。')
   if(review.已校准)lines.push('实测校准 '+N(review.已校准)+' 条，输入加权绝对误差 '+P(review.原加权误差)+' → '+P(review.校准加权误差)+'。')
   for(const [label,series] of [['同前缀',review.沿用],['重开',review.重开]]){
     for(const point of series)if(point.样本)lines.push('- '+label+' · '+point.时段+'：'+N(point.样本)+' 次，零命中 '+N(point.零命中)+' 次，输入命中率 '+P(point.输入命中率)+'。')
   }
 }
 const a=r.本地上下文估算
 if(a)lines.push('','## Studio 本地处理','',a.异常||('本地归档 '+N(a.本地归档条数)+' 条，其中完全重复 '+N(a.完全重复)+' 条，连续重叠 '+N(a.连续重叠)+' 条，增量 '+N(a.增量)+' 条。阶段折叠 '+N(a.阶段折叠)+' 次。按归档估算缩短 '+N(a.按当前预览估算缩短Token)+' Token。'),...(a.本地处理次数?['','本地进程间少传 '+N(a.本地管道少传字节)+' 字节，前缀保护跳过 '+N(a.因前缀保护跳过次数)+' 次，生成 '+N(a.诊断预览)+' 份诊断预览。']:[]))
 if(r.指令增量研究){
  lines.push('','## 已记录的新增指令片段','', '按历史新增片段计量，不含后续请求复用，不代表实际计费。','')
  for(const x of r.指令增量研究)lines.push('- '+x.类别+' · '+N(x.新增次数)+' 次 · '+N(x.字节数)+' 字节')
 }
lines.push('','命中率按缓存读取量除以输入总量计算。缓存写入与推理不重复加总。本地缩短量不等同于账单节省。')
 if(r.读取来源.startsWith('共享'))lines.push('历史模式只识别已记录的压缩和响应，无法还原未写入历史的后台请求。档位和指令分组取历史中可核实的状态。')
 if(r.忽略重复||r.忽略异常||r.无法读取的文件)lines.push('跳过重复 '+r.忽略重复+' 项，异常 '+r.忽略异常+' 项，无法读取 '+r.无法读取的文件+' 个文件。')
 return lines.join('\n')
}

module.exports={parse,stats,collect,present,archiveStats,describe,localUsage}
const help='用量：--today / --yesterday / --days 7 / --days 30 / --date YYYY-MM-DD / --from YYYY-MM-DD --to YYYY-MM-DD；--merged / --history / --native；--thread 匿名编号 [--family]、--build c7、--turns、--requests、--issues、--study、--top 10、--no-index、--json。'
if(require.main===module)(async()=>{
 const args=process.argv.slice(2)
 if(args.includes('--help')){console.log(help);return}
 const opts=parse(args)
 let report=await collect(opts)
 if(opts.fallback&&opts.mode==='native'&&!opts.thread&&!report.总计.请求){
   report=await collect({...opts,mode:'history'})
   report.读取来源='共享目录历史记录（本时间段无后台统计）'
 }
 console.log(opts.json?JSON.stringify(report,null,2):present(report))
})().catch(e=>{console.error(/^[\u4e00-\u9fff]/.test(e.message)?e.message:'统计暂时不可用，请检查本地数据目录。');process.exitCode=1})
