'use strict'
// 标识偏离、能力变化、延迟波动是三类不同的观测。禁止用速度、成本或模型自述推断身份。
const path=require('node:path')
const {ending}=require('../compact/cache-metrics.cjs')
const HOUR=3600000,DAY=24*HOUR
const ranges={'1h':[HOUR,24],'6h':[6*HOUR,24],'24h':[DAY,24],'7d':[7*DAY,28],'30d':[30*DAY,30]}
const model=s=>typeof s==='string'&&/^(?:gpt-|codex-|o[134](?:-|$))[a-z0-9_.-]{0,66}$/i.test(s)?s.toLowerCase():null
const tier=s=>['default','standard','priority','fast','auto','flex','ultrafast','scale'].includes(s)?s:null
const kind=s=>['sample','compact','background'].includes(s)?s:null
const id=s=>typeof s==='string'&&/^[0-9a-f]{32}$/.test(s)
const time=n=>Number.isSafeInteger(n)&&n>=0&&n<=86400000?n:null
const speed=t=>t==='priority'||t==='fast'||t==='ultrafast'
const divide=(n,d)=>d?Math.round(1000*n/d)/10:null
const diff=(a,b)=>!!a&&!!b&&a!==b&&!alias(a,b)
function alias(a,b){
 if(!a||!b)return false
 const day=/-20\d\d-(?:0[1-9]|1[012])-(?:0[1-9]|[12]\d|3[01])$/
 return a===b||a.replace(day,'')===b||b.replace(day,'')===a
}
function lower(expected,reported,options={}){
 if(!diff(expected,reported))return null
 if(options.lowerModel&&options.lowerModel!=='none'&&options.lowerModel!==options.probeModel&&
    alias(expected,options.probeModel)&&alias(reported,options.lowerModel))return 'configured'
 const family=s=>s.match(/^(gpt-\d+(?:\.\d+)?)(?:-(mini|nano))?(?:-20\d\d-\d\d-\d\d)?$/)
 const a=family(expected),b=family(reported)
 if(a&&b&&a[1]===b[1]){
   const rank=t=>t==='nano'?0:t==='mini'?1:2
   if(rank(b[2])<rank(a[2]))return 'named'
 }
 return null
}
function classify(sample,options={}){
 const s=sample.route?.v===1?sample.route:{}
 const expected=model(s.requested)||model(sample.model)
 const header=model(s.header),body=model(s.body)
 const reported=header||body
 const connection=model(s.connection)
 const conflict=s.conflict===true||diff(header,body)
 const source=header?'header':body?'body':connection?'connection':'missing'
 const known=!!(expected&&reported)
 const mismatch=!!(known&&diff(expected,reported))
 const suggestion=known&&!conflict&&mismatch?lower(expected,reported,options):null
 const observation=conflict?'conflict':!known?'unknown':suggestion?'lower':mismatch?'different':
    expected!==reported?'snapshot':header?'consistent':'echo'
 const req=tier(s.requestedTier)||tier(sample.tier),actual=tier(s.reportedTier)
 return {expected,reported,header,body,connection,source,known,mismatch,suggestion,observation,
   conflict,requestedTier:req,reportedTier:actual,
   tierChanged:!!(req&&actual&&!['auto','default','standard'].includes(req)&&!['auto'].includes(actual)&&
     req!==actual&&(!speed(req)||!speed(actual))),
   firstEventMs:time(s.firstEventMs),firstOutputMs:time(s.firstOutputMs),firstTextMs:time(s.firstTextMs),
   elapsedMs:time(s.elapsedMs)??time(s.durationMs),durationMs:time(s.durationMs),
   transport:['http','ws'].includes(s.transport)?s.transport:null,
   reused:s.reused===true,attempts:Number.isInteger(s.attempts)?Math.min(100,Math.max(1,s.attempts)):null}
}
function distribution(values,sorted=false){
 if(!values.length)return {n:0,median:null,p95:null}
 const a=sorted?values:values.slice().sort((a,b)=>a-b)
 const m=a.length>>1
 return {n:a.length,median:a.length%2?a[m]:Math.round((a[m-1]+a[m])/2),p95:a[Math.ceil(a.length*.95)-1]}
}
const avg=xs=>xs.length?xs.reduce((a,b)=>a+b,0)/xs.length:null
const variance=(xs,m)=>xs.reduce((a,x)=>a+(x-m)**2,0)/Math.max(1,xs.length-1)
const round=n=>n==null?null:Math.round(n*10)/10
// 按整次抽测计算变动，不把同题多个答案冒充独立样本。异常和无效格式永远不计零分。
// 只对可比的合成题观察推理用量形态；速度、用量变化都不算模型身份或降档证据。
function reasoningShift(unique){
 const basis=unique.slice(-28,-4),now=unique.slice(-4)
 const valid=xs=>xs.map(x=>x.usage?.reasoning).filter(n=>Number.isFinite(n)&&n>0)
 const a=valid(basis),b=valid(now)
 const previous=distribution(a).median,recent=distribution(b).median
 if(a.length<8||now.length<4||b.length<3||!previous)return {state:'unknown',previous,recent}
 const before=distribution(basis.map(x=>x.usage?.input).filter(n=>Number.isFinite(n)&&n>0)).median
 const after=distribution(now.map(x=>x.usage?.input).filter(n=>Number.isFinite(n)&&n>0)).median
 if(!before||!after||Math.abs(after/before-1)>.15)return {state:'unknown',previous,recent}
 const mad=distribution(a.map(n=>Math.abs(n-previous))).median
 const gap=Math.max(80,4*mad,.5*previous)
 const high=b.filter(n=>n-previous>=gap).length,low=b.filter(n=>previous-n>=gap).length
 const state=high>=3&&recent>=1.65*previous?'more':low>=3&&recent<=.55*previous?'less':'similar'
 return {state,previous,recent,change:round((recent/previous-1)*100)}
}
function trend(series){
 const sorted=series.slice().sort((a,b)=>a.at-b.at)
 const valid=sorted.filter(x=>x.ok&&x.grade&&Number.isFinite(x.grade.score)&&x.grade.score>=0&&x.grade.score<=100)
 const seen=new Set(),unique=[]
 for(const item of valid){if(!seen.has(item.seed)){seen.add(item.seed);unique.push(item)}}
 const all=unique.map(r=>r.grade.score)
 const base=all.slice(-28,-4),recent=all.slice(-4)
 const baseline=avg(base),mean=avg(recent)
 const err=base.length>=8?Math.sqrt(variance(base,baseline)/base.length+variance(recent,mean)/recent.length):null
 const guard=err==null?null:Math.max(20,2.5*err)
 const below=recent.filter(v=>baseline!=null&&v<=baseline-12.5).length
 const alert=guard!=null&&baseline-mean>=guard&&below>=3
 return {events:series.length,reasoning:reasoningShift(unique),n:unique.length,invalid:series.length-valid.length,repeated:valid.length-unique.length,
   baseline:round(baseline),recent:round(mean),delta:baseline==null||mean==null?null:round(mean-baseline),
   threshold:round(guard),baseN:base.length,recentN:recent.length,
   state:guard==null?'collecting':alert?'drop':baseline>=98?'ceiling':'stable'}
}
function bucket(at){
 return {at,total:0,known:0,header:0,echo:0,missing:0,conflict:0,mismatch:0,lower:0,headerMismatch:0,
  tierChanged:0,ordinary:0,unavailable:0,interrupted:0,unknownEnd:0,first:[],answer:[],duration:[],output:[],input:0,read:0,out:0}
}
function count(b,p){
 b.total++
 if(p.known)b.known++
 else b.missing++
 if(p.known&&p.source==='header')b.header++
 if(p.known&&p.source==='body')b.echo++
 if(p.conflict)b.conflict++
 if(p.mismatch)b.mismatch++
 if(p.mismatch&&p.source==='header')b.headerMismatch++
 if(p.suggestion)b.lower++
 if(p.tierChanged)b.tierChanged++
}
function consume(b,p){
 count(b,p)
 if(p.kind==='sample')b.ordinary++
 if(p.finish==='failed')b.unavailable++
 if(p.finish==='interrupted')b.interrupted++
 if(p.finish==='unknown')b.unknownEnd++
 if(p.firstEventMs!==null)b.first.push(p.firstEventMs)
 if(p.firstTextMs!==null)b.answer.push(p.firstTextMs)
 if(p.firstOutputMs!==null)b.output.push(p.firstOutputMs)
 if(p.elapsedMs!==null)b.duration.push(p.elapsedMs)
 b.input+=p.input;b.read+=p.cached;b.out+=p.tokens
}
function describe(b){
 const {first,answer,duration,output,...counts}=b
 return {...counts,pct:divide(counts.mismatch,counts.known),lowerPct:divide(counts.lower,counts.known),
   first:distribution(first),answer:distribution(answer),duration:distribution(duration),output:distribution(output)}
}
function collector(opts,range,now=Date.now(),filter={},countsOnly=false){
 if(!Object.hasOwn(ranges,range))throw Error('未知的路由检测时间段。')
 if(filter.thread!=null&&!/^[a-f0-9]{8,32}$/.test(filter.thread))throw Error('请选择有效的匿名会话编号。')
 let focus=null,ambiguous=false
 const [period,slots]=ranges[range],start=now-period,width=period/slots
 const bins=countsOnly?[]:Array.from({length:slots},(_,i)=>bucket(Math.round(start+i*width)))
 const all=bucket(start),models=new Map(),roles=new Map(),slices=[],issues=[],flows=[],seen=new Set()
 let old=0,bad=0,skipped=0,events=0,newest=0
 function keep(list,data){
   list.push(data)
   if(list.length>240){list.sort((a,b)=>b.at-a.at);list.length=120}
 }
 function read(x){
   if(!x||!Number.isSafeInteger(x.at)||x.at<start||x.at>now)return
   if(!id(x.thread)||!id(x.response)||!kind(x.kind)||!['main','agent','internal'].includes(x.role)||
     ![x.input,x.cached,x.output].every(n=>Number.isSafeInteger(n)&&n>=0)||x.cached>x.input){bad++;return}
   if(filter.thread){
     if(!x.thread.startsWith(filter.thread)){skipped++;return}
     if(focus&&focus!==x.thread){ambiguous=true;return}
     focus=x.thread
   }
   if(filter.role==='agents'&&x.role!=='agent'||filter.role==='main'&&(x.role!=='main'||x.kind!=='sample')||
     filter.role==='compaction'&&x.kind==='sample'){skipped++;return}
   if(!x.route||x.route.v!==1){old++;return}
   const r=classify(x,opts)
   if(filter.model&&filter.model!==r.expected){skipped++;return}
   const key=x.thread+x.response
   if(seen.has(key))return
   seen.add(key)
   // 定时核对不建详情表、不复制折线图样本，也不对首字和总耗时反复排序。
   if(countsOnly){count(all,r);return}
   const p={...r,at:x.at,thread:x.thread.slice(0,12),response:x.response.slice(0,12),
     role:x.role,kind:x.kind,input:x.input,cached:x.cached,tokens:x.output,incomplete:!!x.incomplete,finish:ending(x),
     effort:['none','minimal','low','medium','high','xhigh','max','ultra','persistent'].includes(x.effort)?x.effort:null}
   newest=Math.max(x.at,newest)
   keep(slices,p)
   if(['interrupted','failed','unknown'].includes(p.finish))keep(flows,p)
   if(p.mismatch||p.conflict||p.tierChanged){events++;keep(issues,p)}
   consume(all,p);consume(bins[Math.min(slots-1,Math.floor((p.at-start)/width))],p)
   const modelKey=r.expected||'未标明'
   let m=models.get(modelKey)
   if(!m){m=bucket(start);models.set(modelKey,m)}
   consume(m,p)
   const group=x.kind==='sample'?x.role:x.kind
   let byRole=roles.get(group)
   if(!byRole){byRole=bucket(start);roles.set(group,byRole)}
   consume(byRole,p)
 }
 const finish=()=>{
   if(ambiguous)throw Error('匿名会话编号不唯一，请换用更长的编号。')
   if(countsOnly)return {range,start,now,all:describe(all),old,bad,skipped}
   const last=list=>list.sort((a,b)=>b.at-a.at).slice(0,80)
   const group=map=>Array.from(map,([label,row])=>({label,...describe(row)})).sort((a,b)=>b.total-a.total).slice(0,32)
   return {range,start,now,newest,all:describe(all),buckets:bins.map(describe),models:group(models),roles:group(roles),
     recent:last(slices),issues:last(issues),flows:last(flows),events,old,bad,skipped}
 }
 return {read,finish,start,end:now+1}
}
async function inspect(ctx,settings,params,now=Date.now(),countsOnly=false){
 const {localUsage}=require('../compact/usage.cjs')
 const feeds=collector(settings,params.range||'24h',now,params,countsOnly)
 const summary={忽略异常:0,无法读取的文件:0}
 await localUsage(path.join(ctx.store,'live-compact'),feeds,{record:feeds.read,summary})
 const out=feeds.finish()
 out.unread=summary.无法读取的文件
 out.bad+=summary.忽略异常
 return out
}
module.exports={inspect,collector,classify,model,tier,ranges,alias,distribution,trend,DAY,HOUR}
