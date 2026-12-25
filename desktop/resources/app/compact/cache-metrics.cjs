'use strict'
// 客户端只知道逻辑输入总量、服务端报告的缓存读取和前缀形状。增量拆分是估计，不是计费明细。
const int=n=>Number.isSafeInteger(n)&&n>=0&&n<2**43
const pct=(a,b)=>b?+(100*a/b).toFixed(3):null
function ending(x){
 const s=x.route?.endStatus
 if(s==='interrupted')return 'interrupted'
 if(s==='failed'||s==='incomplete'||x.incomplete===true)return 'failed'
 if(s==='unobserved'||s==='completed'&&x.route?.completed===false)return 'unknown'
 if(s==='completed'||x.route?.completed===true)return 'completed'
 if(x.route?.completed===false)return 'unknown'
 return 'untracked'
}
function split(x,c){
 if(!c||c.schema!==1||c.first||c.afterCompact||!['append','same'].includes(c.change)||
    c.modelChanged||c.baseChanged||c.toolsChanged||c.windowChanged||c.routeChanged||c.tierChanged||c.effortChanged||
    !int(c.matchedItems)||c.matchedItems!==c.previousItems||c.previousItems===0||x.incomplete||
    !int(x.cached)||!int(x.input)||x.cached>x.input)return null
 // c6 在完全匹配时的 expectedRead 等于上次输入；老的部分估计不能用于反推。
 const prior=c.previousInput??c.expectedRead
 if(!int(prior)||!prior||prior>x.input)return null
 const growth=x.input-prior,miss=x.input-x.cached
 const prefix=Math.max(0,prior-x.cached)
 return {前次输入:prior,净增长:growth,增长内未命中:miss-prefix,原前缀差额:prefix}
}
function budget(x){
 const b=x.cache?.budget
 if(!b||b.v!==1||![b.local,b.estimate,b.added,b.idle].every(int)||!b.local||!b.estimate||!x.input)return null
 return {原估算:b.local,当前估算:b.estimate,校准:b.anchored===true,新增估计:b.added,长间隔整理:b.idle}
}
const limits=[60000,600000,1800000,3600000,7200000,21600000,Infinity]
const names=['<1 分','1–10 分','10–30 分','30–60 分','1–2 小时','2–6 小时','≥6 小时']
function bins(){
 return names.map((label,i)=>({时段:label,起点:i?limits[i-1]:0,样本:0,零命中:0,输入:0,读取:0,旧段:0,差额:0}))
}
function add(buckets,gap,x,delta){
 const b=buckets[limits.findIndex(t=>gap<t)]
 b.样本++;b.输入+=x.input;b.读取+=x.cached
 if(x.cached===0)b.零命中++
 if(delta){b.旧段+=delta.前次输入;b.差额+=delta.原前缀差额}
}
const finish=rows=>rows.map(r=>({...r,输入命中率:pct(r.读取,r.输入),零命中率:pct(r.零命中,r.样本),前缀复用率:pct(r.旧段-r.差额,r.旧段)}))
function meter(){
 const stable=bins(),restart=bins()
 let elapsed=0,forecast=0,rawError=0,error=0,denom=0,idle=0
 const s={完整前缀:0,原前缀差额:0,净增长:0,增长内未命中:0,无法拆分:0,新基线:0,切换:0,中断:0,未完成:0,未确认:0,未观测:0,已结束:0}
 function record(x,c,prev){
   const status=ending(x)
   s[({completed:'已结束',interrupted:'中断',failed:'未完成',unknown:'未确认',untracked:'未观测'})[status]]++
   const delta=split(x,c)
   if(delta){
     s.完整前缀++;s.净增长+=delta.净增长;s.增长内未命中+=delta.增长内未命中;s.原前缀差额+=delta.原前缀差额
   }else s.无法拆分+=x.input-x.cached
   const p=budget(x)
   if(p){
     idle+=p.长间隔整理
     if(p.校准){
       forecast++;denom+=x.input
       rawError+=Math.abs(p.原估算-x.input)
       error+=Math.abs(p.当前估算-x.input)
     }
   }
   if(!c||x.kind!=='sample'||x.role!=='main'||!x.input||x.incomplete||c.afterCompact||status==='interrupted')return
   if(delta&&int(c.gapMs)){
      add(stable,c.gapMs,x,delta)
      elapsed++
   }else if(c.first){
      // 重开时没有上一进程的形状，只展示同会话的真实用量，不声称旧前缀仍相同。
      if(prev?.kind==='sample'&&!prev.incomplete&&prev.model===x.model&&int(c.at)&&c.at>=prev.at){
        add(restart,c.at-prev.at,x,null)
      }else s.新基线++
   }else s.切换++
 }
 function report(){
   return {...s,稳定样本:elapsed,沿用:finish(stable),重开:finish(restart),已校准:forecast,
     原加权误差:pct(rawError,denom),校准加权误差:pct(error,denom),长间隔整理:idle}
 }
 return {record,report}
}
module.exports={split,budget,meter,ending}
