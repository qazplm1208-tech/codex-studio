'use strict'
// 审查是已统计子代理的子集：按同一范围去重，不给普通子代理贴标签，也不能再加到账本总数里。
const assert=require('node:assert/strict')
const {Runtime,row,key}=require('./rust-runtime-kit.cjs')
const lab=new Runtime('review-usage',{historyIndex:false,routeMonitor:false,autoProbe:false})
const date='2026-12-22',at=+new Date(date+'T12:00:00')
const period={period:'custom',from:date,to:date}
const base=(n,opts)=>row(n,{at:at+n,thread:key('thread','author-'+n),turn:key('turn','turn-'+n),
 input:10000,cached:7500,output:500,total:10500,role:'agent',cacheReported:true,...opts})
const query=(args={})=>lab.query({...period,...args})
const page=(view,detail,filters={})=>lab.call('studio_view',{view,state:{...period,detail,...filters}}).html
const count=(data)=>{
 const total=data.总计,seen=data.审查用量
 assert.equal(total.请求,8)
 assert.equal(total.输入,72000)
 assert.equal(total.合计,75600)
 assert.equal(seen.请求,4)
 assert.equal(seen.输入,32000)
 assert.equal(seen.缓存读取,22800)
 assert.equal(seen.未命中输入,9200)
 assert.equal(seen.输出,1600)
 assert.equal(seen.合计,33600)
 for(const phase of ['进展判断','范围审核','补丁审查','拦截复核'])assert.equal(seen[phase],1)
 assert.doesNotMatch(JSON.stringify(data),/私密复核理由/)
}
const old=[
 base(1,{role:'main',reviewKind:'change'}),base(2,{}),base(3,{reviewKind:'future'}),
 base(4,{kind:'compact',reviewKind:'scope'}),
]
lab.save(old,date)
assert.equal(query().审查用量,undefined)
assert.ok(!page('home','models').includes('review-usage'))
const events=['progress','scope','change'].map((reviewKind,i)=>base(i+5,{reviewKind}))
lab.save([...events,events[1]],date,true)
const legacy=query()
assert.equal(legacy.审查用量.请求,3)
assert.equal(legacy.审查用量.拦截复核,0)
assert.equal(legacy.总计.请求,7)
const parentThread=old[0].thread
const appeal=base(8,{reviewKind:'appeal',input:2000,cached:300,output:100,total:2100,
 parentThread,reviewReason:'私密复核理由'})
lab.save([appeal,appeal],date,true)
count(query())
count(query({detail:'issues'}))
const family={thread:parentThread.slice(0,12),family:true}
const linked=query(family)
assert.equal(linked.总计.请求,2)
assert.equal(linked.审查用量.请求,1)
assert.equal(linked.审查用量.拦截复核,1)
assert.equal(linked.统计覆盖.有前缀诊断的请求,0)
assert.equal(query({...family,family:false}).审查用量,undefined)
assert.match(page('home','models',family),/其中审查代理 1 次.*进展 0 · 范围 0 · 补丁 0 · 复核 1/)
assert.ok(!page('home','models',{...family,family:false}).includes('review-usage'))
for(const view of ['cache','home']){
 for(const detail of view==='cache'?['issues']:['models','agents','builds']){
   const text=page(view,detail)
   assert.equal(text.split('id="review-usage"').length,2,'页面缺审查拆分或重复：'+view+'/'+detail)
   assert.ok(text.includes('其中审查代理 4 次')&&text.includes('进展 1 · 范围 1 · 补丁 1 · 复核 1'))
   assert.ok(text.includes('输入 32,000 · 未命中 9,200 · 输出 1,600'))
   assert.doesNotMatch(text,/私密复核理由/)
 }
}
lab.save([base(10,{reviewKind:'appeal',cached:0,cacheReported:false})],date,true)
const missing=query()
assert.equal(missing.审查用量.缺少缓存读数,1)
assert.equal(missing.审查用量.拦截复核,2)
assert.ok(page('home','models').includes('缓存明细不全'))
const second='2026-12-23'
const next={from:second,to:second}
lab.save([{role:'main'},{role:'internal'},{kind:'background'},{client:'shared'},{reviewKind:'future'},{reviewKind:undefined}]
 .map((opts,i)=>base(11+i,{at:at+86400000+i,parentThread,reviewKind:'appeal',...opts})),second)
assert.equal(query(next).审查用量,undefined)
assert.equal(query({...next,...family}).总计.请求,0)
// 四种审查可跨日独立关联；缺失、截短、非字符串等父键只影响归属，不丢失或重复计量。
const kinds=['progress','scope','change','appeal']
const linkedRows=kinds.map((reviewKind,i)=>base(20+i,{at:at+86400010+i,reviewKind,parentThread}))
const unlinked=[undefined,parentThread.slice(0,12),parentThread.toUpperCase(),42]
 .map((parentThread,i)=>base(30+i,{at:at+86400020+i,reviewKind:'appeal',parentThread}))
lab.save([...linkedRows,...unlinked,linkedRows[3]],second,true)
const selected=query({...next,...family})
assert.equal(selected.总计.请求,4)
assert.equal(selected.审查用量.请求,4)
assert.equal(query(next).审查用量.请求,8)
console.log('审查用量：进展、范围、补丁、复核拆分，响应去重、匿名、会话与日期筛选、缺失读数和旧记录全部通过')
