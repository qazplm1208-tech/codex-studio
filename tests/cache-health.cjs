'use strict'
// 使用虚构的计量行，通过 c8 进程验证缓存拆分，不联网、不读取真实会话。
const assert=require('node:assert/strict')
const {Runtime,row,main}=require('./rust-runtime-kit.cjs')
const t=new Runtime('cache-health'),time=Date.now()-60000
const stamp={schema:1,at:time,first:false,prior:'sample',change:'append',matchedItems:40,previousItems:40,
  previousInput:24000,expectedRead:24000,gapMs:180000}
const route={v:1,body:main,completed:true,endStatus:'completed'}
const sample=(i,update={},extra={})=>row(i,{at:time+i,input:24150,cached:23965,output:110,route,cache:{...stamp,...update},...extra})
const results=rows=>{t.save(rows);return t.usage('--days','2','--requests')}
function test(){
 const wrong=[{modelChanged:true},{routeChanged:true},{effortChanged:true},{toolsChanged:true},{baseChanged:true},{tierChanged:true},
  {first:true},{matchedItems:39},{change:'tools'},{previousInput:50000},{windowChanged:true},{afterCompact:true}]
 const trial=results([sample(0),sample(1,{},{cached:0}),sample(2,{},{cached:24100}),sample(3,{previousInput:undefined}),
    ...wrong.map((delta,i)=>sample(4+i,delta)),sample(30,{},{incomplete:true})])
 const values=trial.逐响应.map(x=>x.未命中拆分)
 assert.equal(values.length,5+wrong.length)
 assert.deepEqual(values[0],{前次输入:24000,净增长:150,增长内未命中:150,原前缀差额:35})
 assert.equal(values[1].原前缀差额,24000)
 assert.deepEqual(values[2],{前次输入:24000,净增长:150,增长内未命中:50,原前缀差额:0})
 assert.deepEqual(values[3],values[0])
 assert.ok(values.slice(4).every(v=>v===null),'没有稳定前缀时错误拆分了缓存')
 for(const q of trial.逐响应)if(q.未命中拆分){
   assert.equal(q.未命中拆分.原前缀差额+q.未命中拆分.增长内未命中,q.未命中输入)
 }
 const meter=results([sample(1,{},{at:time-7200000}),sample(2,{},{kind:'compact',thread:'f'.repeat(32),at:time-7199999}),
    sample(3,{first:true,change:undefined,gapMs:undefined,at:time+2},{cached:0}),
    sample(4,{gapMs:21600000},{cached:0}),sample(5,{gapMs:60000,afterCompact:true})])
 const h=meter.缓存健康
 assert.equal(h.稳定样本,2);assert.equal(h.原前缀差额,24070)
 assert.equal(h.增长内未命中,450);assert.equal(h.无法拆分,24150+185)
 assert.equal(h.重开[5].样本,1);assert.equal(h.重开[5].前缀复用率,null)
 assert.equal(h.沿用[0].输入命中率,null);assert.equal(h.沿用[1].前缀复用率,99.854)
 assert.equal(h.沿用[6].输入命中率,0)
 assert.equal(h.原前缀差额+h.增长内未命中+h.无法拆分,meter.总计.未命中输入)
 const calibrated=results([sample(8,{budget:{v:1,local:39000,estimate:24120,anchored:true,added:120,idle:0}})])
 assert.ok(calibrated.逐响应[0].上下文校准.校准)
 assert.ok(calibrated.缓存健康.校准加权误差<calibrated.缓存健康.原加权误差)
 const variants=[{endStatus:'completed'},{endStatus:'interrupted',completed:false},{endStatus:'incomplete',completed:false},
   {endStatus:'failed',completed:false},{endStatus:undefined,completed:false},{endStatus:'unobserved',completed:false},
   {endStatus:'completed',completed:false},{endStatus:'unobserved',completed:true}]
 const flows=variants.map((v,i)=>sample(100+i,{},{route:{...route,...v}}))
 const seen=results([...flows,...flows])
 assert.deepEqual(seen.逐响应.map(v=>v.流状态),['completed','interrupted','failed','failed','unknown','unknown','unknown','unknown'])
 const view=t.route().report
 assert.deepEqual([view.all.total,view.all.interrupted,view.all.unavailable,view.all.unknownEnd,view.flows.length],[8,1,2,4,7])
 assert.equal(view.events,0)
 console.log('缓存健康通过：新增与旧段归因守恒、压缩单列、重开分组、区间边界、缺样留空、校准误差、中断与失败分离。')
}
try{test()}catch(e){console.error('缓存健康验收失败：',e.message.slice(0,150),e.stack.split('\n').find(s=>s.includes('cache-health'))?.slice(-99));process.exitCode=1}
