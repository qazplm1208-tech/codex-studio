'use strict'
// 只用数值和模型类别测试归因，不包含聊天内容。
const path=require('node:path'),assert=require('node:assert/strict')
const folder=path.join(process.env.LC_RUN_ROOT,'desktop/resources/app')
const {meter,split,ending,budget}=require(path.join(folder,'compact/cache-metrics.cjs'))
const {collector}=require(path.join(folder,'studio/route-analysis.cjs'))
const time=Date.now(),stamp={schema:1,at:time,first:false,prior:'sample',change:'append',matchedItems:40,previousItems:40,
  previousInput:24000,expectedRead:24000,gapMs:180000}
const row={at:time,thread:'1'.repeat(32),turn:'2'.repeat(32),response:'3'.repeat(32),kind:'sample',role:'main',model:'gpt-6.3-astra',
  input:24150,cached:23965,output:110,route:{v:1,body:'gpt-6.3-astra',completed:true,endStatus:'completed'}}
const base=split(row,stamp)
assert.deepEqual(base,{前次输入:24000,净增长:150,增长内未命中:150,原前缀差额:35})
assert.equal(split({...row,cached:0},stamp).原前缀差额,24000)
assert.deepEqual(split({...row,cached:24100},stamp),{前次输入:24000,净增长:150,增长内未命中:50,原前缀差额:0})
assert.deepEqual(split(row,{...stamp,previousInput:undefined}),base)
for(const mismatch of [{modelChanged:true},{routeChanged:true},{effortChanged:true},{toolsChanged:true},{baseChanged:true},{tierChanged:true},
  {first:true},{matchedItems:39},{change:'tools'},{previousInput:50000},{windowChanged:true},{afterCompact:true}]){
 assert.equal(split(row,{...stamp,...mismatch}),null)
}
const test=meter()
test.record(row,stamp)
test.record({...row,kind:'compact'},stamp,row)
test.record({...row,cached:0},{...stamp,first:true,change:undefined,gapMs:undefined},{...row,at:time-7200000})
test.record({...row,cached:0},{...stamp,gapMs:21600000},row)
test.record(row,{...stamp,gapMs:60000,afterCompact:true},row)
const summary=test.report()
assert.equal(summary.稳定样本,2)
assert.equal(summary.原前缀差额,24070)
assert.equal(summary.增长内未命中,450)
assert.equal(summary.无法拆分,24150+185)
assert.equal(summary.重开[5].样本,1);assert.equal(summary.重开[5].前缀复用率,null)
assert.equal(summary.沿用[0].输入命中率,null)
assert.equal(summary.沿用[1].前缀复用率,99.854)
assert.equal(summary.沿用[6].输入命中率,0)
const op=meter()
const request={...row,cache:{...stamp,budget:{v:1,local:39000,estimate:24120,anchored:true,added:120,idle:0}}}
assert.ok(budget(request)?.校准)
op.record(request,request.cache)
assert.ok(op.report().校准加权误差<op.report().原加权误差)
assert.equal(ending({route:{endStatus:'unobserved',completed:true}}),'unknown')
assert.equal(ending({route:{endStatus:'completed',completed:false}}),'unknown')
const feed=collector({},'24h',time)
const variants=[{endStatus:'completed'},{endStatus:'interrupted',completed:false},{endStatus:'incomplete',completed:false},
 {endStatus:'failed',completed:false},{endStatus:undefined,completed:false},{endStatus:'unobserved',completed:false}]
for(let i=0;i<variants.length;i++){
 const x={...row,response:String(i).repeat(32),route:{...row.route,...variants[i]}}
 assert.equal(ending(x),['completed','interrupted','failed','failed','unknown','unknown'][i])
 feed.read(x);feed.read(x)
}
const view=feed.finish()
assert.deepEqual([view.all.total,view.all.interrupted,view.all.unavailable,view.all.unknownEnd,view.flows.length],[6,1,2,2,5])
assert.equal(view.events,0)
console.log('缓存健康通过：新增与旧段归因守恒、压缩单列、重开分组、区间边界、缺样留空、流中断与失败分离。')
