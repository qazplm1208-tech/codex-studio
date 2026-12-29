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
const page=(view,detail)=>lab.call('studio_view',{view,state:{...period,detail}}).html
const count=(data)=>{
 const total=data.总计,seen=data.审查用量
 assert.equal(total.请求,7)
 assert.equal(total.输入,70000)
 assert.equal(total.合计,73500)
 assert.equal(seen.请求,3)
 assert.equal(seen.输入,30000)
 assert.equal(seen.缓存读取,22500)
 assert.equal(seen.未命中输入,7500)
 assert.equal(seen.输出,1500)
 assert.equal(seen.合计,31500)
 for(const phase of ['进展判断','范围审核','补丁审查'])assert.equal(seen[phase],1)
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
count(query())
count(query({detail:'issues'}))
for(const view of ['cache','home']){
 for(const detail of view==='cache'?['issues']:['models','agents','builds']){
   const text=page(view,detail)
   assert.equal(text.split('id="review-usage"').length,2,'页面缺审查拆分或重复：'+view+'/'+detail)
   assert.ok(text.includes('其中审查代理 3 次')&&text.includes('进展 1 · 范围 1 · 补丁 1'))
   assert.ok(text.includes('输入 30,000 · 未命中 7,500 · 输出 1,500'))
 }
}
lab.save([base(10,{reviewKind:'progress',cached:0,cacheReported:false})],date,true)
const missing=query()
assert.equal(missing.审查用量.缺少缓存读数,1)
assert.ok(page('home','models').includes('缓存明细不全'))
const second='2026-12-23'
lab.save([base(11,{at:at+86400000,role:'main'})],second)
assert.equal(query({from:second,to:second}).审查用量,undefined)
console.log('审查用量：进展、范围、补丁拆分、重复响应、未知来源、缺失读数与日期边界全部通过')
