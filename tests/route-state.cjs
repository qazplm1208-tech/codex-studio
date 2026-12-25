'use strict'
// 时钟和付费入口使用仿真实现，避免在测试套件消耗真实额度。
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const base=process.env.LC_RUN_ROOT||path.resolve(__dirname,'..'),ui=path.join(base,'desktop/resources/app/studio')
const server=require(path.join(ui,'server.cjs')),routes=require(path.join(ui,'routes.cjs')),a=require(path.join(ui,'route-analysis.cjs'))
const {change,settings}=require(path.join(ui,'settings.cjs'))
const area=path.join(__dirname,'.tmp')
fs.mkdirSync(area,{recursive:true})
const dir=fs.mkdtempSync(path.join(area,'route-check-'))
const root=path.join(dir,'Codex Studio'),store=path.join(dir,'local'),home=path.join(dir,'empty')
for(const p of [root,home,store])fs.mkdirSync(p)
fs.writeFileSync(path.join(root,'live-compact.json'),'{"usageStats":true}')
const defaults=settings(root).values
const min=60000,t0=+new Date(2026,6,4,9,10,0)
const expected='gpt-6.3-astra',alternate='gpt-6-luna',opts={probeModel:expected,lowerModel:alternate}
const ctx={root,store,home,version:server.version,sqlite:home}
const rate=(data,prefs=opts)=>a.classify({model:expected,tier:'priority',route:{v:1,...data}},prefs)
const sample=(score,i,seed=i)=>({seed,ok:true,grade:{score},at:t0+i*min})
let probeCount=0
ctx.probe=async(c,run)=>{
 probeCount++
 return {ok:true,sent:true,model:run.model,effort:run.effort,seed:run.seed,revision:routes.revision,grade:{blocks:[2,2,2,1]},
   usage:{input:100,cached:10,output:80,reasoning:25,total:180},route:{v:1,body:run.model,headers:{private:'不得保存'},text:'不得保存'},raw:'不得保存'}
}
async function test(){
 assert.equal(defaults.autoProbe,false)
 assert.equal(defaults.routeMonitor,true)
 assert.equal(rate({header:expected}).observation,'consistent')
 assert.equal(rate({body:expected}).observation,'echo')
 assert.equal(rate({connection:alternate}).observation,'unknown')
 assert.equal(rate({body:expected+'-2026-11-21'}).observation,'snapshot')
 assert.equal(rate({header:alternate,body:expected}).observation,'conflict')
 assert.equal(rate({header:alternate,body:expected}).suggestion,null)
 assert.equal(rate({header:alternate}).observation,'lower')
 assert.equal(rate({body:alternate},{}).observation,'different')
 assert.equal(rate({body:expected,reportedTier:'default'}).tierChanged,true)
 assert.equal(rate({body:expected,reportedTier:'default'}).mismatch,false)
 assert.equal(rate({body:'记录外的非模型值'}).known,false)
 assert.equal(rate({header:expected,body:expected,conflict:true}).observation,'conflict')
 assert.equal(a.classify({model:'gpt-5',route:{v:1,header:'gpt-5-mini'}}).suggestion,'named')
 assert.equal(a.classify({model:'gpt-5-mini',route:{v:1,header:'gpt-5'}}).suggestion,null)
 const list=Array.from({length:8},(_,i)=>sample(100,i))
 const group=values=>a.trend(list.concat(values.map((v,i)=>sample(v,i+10))))
 assert.equal(group([0,100,100,100]).state,'ceiling')
 assert.equal(group([25,50,50,25]).state,'drop')
 assert.equal(group([25]).state,'collecting')
 assert.equal(a.trend(list.concat([sample(10,18,0),{ok:false,at:t0}])).n,8)
 assert.equal(a.trend(list.concat([sample(10,18,0),{ok:false,at:t0}])).invalid,1)
 // 分数相同、推理量倍增或减半，只提示开销变化，不作为模型或能力判定。
 const shape=(values,extra=1000)=>{
   const trials=[410,420,399,420,392,409,388,427,...values].map((n,i)=>({
     ...sample(87.5,i),usage:{input:i<8?1000:extra,reasoning:n}
   }))
   const result=a.trend(trials)
   assert.notEqual(result.state,'drop')
   return result.reasoning.state
 }
 assert.equal(shape([824,781,833,806]),'more')
 assert.equal(shape([131,181,175,144]),'less')
 assert.equal(shape([990,410,426,401]),'similar')
 assert.equal(shape([null,0,815,880]),'unknown')
 assert.equal(shape([815,880,900]),'unknown')
 assert.equal(shape([824,781,833,806],1300),'unknown')
 assert.deepEqual(a.distribution([3,4,5,6,20]),{n:5,median:5,p95:20})
 const pipe=a.collector(opts,'1h',t0,{role:'main'})
 const row={role:'main',kind:'sample',at:t0-55,thread:'1'.repeat(32),response:'2'.repeat(32),
   model:expected,input:233,cached:88,output:55,route:{v:1,body:expected,elapsedMs:200,firstTextMs:50}}
 pipe.read(row);pipe.read(row)
 pipe.read({...row,response:'3'.repeat(32),route:{v:1,body:alternate}})
 pipe.read({...row,response:'4'.repeat(32),route:{v:1,connection:alternate}})
 pipe.read({...row,response:'5'.repeat(32),role:'agent'})
 pipe.read({...row,response:'6'.repeat(32),kind:'compact'})
 pipe.read({...row,response:'7'.repeat(32),route:undefined})
 const result=pipe.finish()
 assert.deepEqual([result.all.total,result.all.known,result.all.mismatch,result.all.pct,result.all.lower,result.all.missing,result.old],[3,2,1,50,1,1,1])
 assert.ok(result.buckets.length>=12&&result.buckets[0].pct===null)
 assert.equal(result.all.answer.n,1)
 const focus=a.collector(opts,'1h',t0,{thread:'1'.repeat(12)})
 focus.read(row);focus.read({...row,thread:'b'.repeat(32)})
 assert.equal(focus.finish().all.total,1)
 focus.read({...row,thread:'1'.repeat(12)+'b'.repeat(20)})
 assert.throws(()=>focus.finish(),/编号不唯一/)
 assert.throws(()=>a.collector(opts,'1h',t0,{thread:'未知编号'}))
 const simple=a.collector(opts,'1h',t0,{role:'main'},true)
 for(const event of [row,row,{...row,response:'3'.repeat(32),route:{v:1,body:alternate}},
     {...row,response:'4'.repeat(32),route:{v:1,connection:alternate}}])simple.read(event)
 const quick=simple.finish()
 for(const key of ['total','known','missing','lower','header','echo','mismatch','conflict','tierChanged']){
   assert.equal(quick.all[key],result.all[key])
 }
 assert.equal(quick.recent,undefined)
 await Promise.all([routes.periodic(ctx,t0),routes.periodic(ctx,t0+500)])
 assert.equal(routes.summary(ctx,defaults,t0).last.at,t0)
 await routes.periodic(ctx,t0+10*min)
 assert.equal(routes.summary(ctx,defaults,t0+10*min).last.at,t0)
 await routes.periodic(ctx,t0+15*min)
 assert.equal(routes.summary(ctx,defaults,t0+15*min).last.at,t0+15*min)
 assert.equal(probeCount,0)
 await assert.rejects(routes.probe(ctx,{accept:false},false,t0))
 await assert.rejects(routes.probe(ctx,{accept:true,model:alternate,effort:'low'},false,t0))
 assert.equal(probeCount,0)
 await assert.rejects(routes.probe(ctx,{accept:true,model:expected,effort:'low'},false,t0+17*min),/额度/)
 // 其余断言测试计时与互斥，额度保护的独立用例另行运行。
 assert.equal(defaults.quotaFloor,10)
 change(root,{quotaFloor:0})
 const m=await routes.probe(ctx,{accept:true,model:expected,effort:'low'},false,t0+17*min)
 assert.equal(m.grade.score,87.5);assert.equal(probeCount,1)
 await assert.rejects(routes.probe(ctx,{accept:true,model:expected,effort:'low'},false,t0+17*min+1000))
 change(root,{autoProbe:true,probeEveryMinutes:30,probeDailyLimit:2})
 const start=t0+20*min
 await routes.periodic(ctx,start)
 assert.equal(probeCount,1)
 await Promise.all([routes.periodic(ctx,start+30*min),routes.periodic(ctx,start+30*min)])
 assert.equal(probeCount,2)
 await routes.periodic(ctx,start+60*min)
 await routes.periodic(ctx,start+90*min)
 assert.equal(probeCount,3)
 const s=routes.summary(ctx,settings(root).values,start+91*min)
 assert.equal(s.today.scheduled,2);assert.equal(s.today.count,3);assert.equal(s.today.total,540)
 assert.ok(!JSON.stringify(s).includes('不得保存'))
 // 多个设置界面同时存在时，无关项保存或整表原值回写不应改变已认领的计时。
 const previous=routes.summary(ctx,settings(root).values,start+91*min).next
 await server.call(ctx,'studio_settings_update',{set:{...settings(root).values,cacheDiagnostics:false}})
 assert.equal(routes.summary(ctx,settings(root).values,start+91*min).next,previous)
 const other=(where,run)=>Promise.resolve({ok:true,sent:true,model:run.model,effort:run.effort,seed:run.seed,
   revision:routes.revision,grade:{blocks:[2,2,2,2]},route:{v:1,header:alternate}})
 const replay={...ctx,probe:other}
 const odd=await routes.probe(replay,{accept:true,model:expected,effort:'low'},false,start+92*min)
 assert.equal(odd.grade.score,100)
 const before=routes.summary(ctx,settings(root).values,start+93*min)
 assert.equal(before.samples[0].changed,'lower')
 assert.equal(before.changed,1)
 assert.equal(before.trend.n,s.trend.n)
 change(root,{routeMonitor:false})
 await routes.periodic(ctx,start+26*a.HOUR)
 assert.equal(probeCount,3)
 await assert.rejects(routes.probe(ctx,{accept:true,model:expected,effort:'low'},false,start+26*a.HOUR))
 change(root,{usageStats:false,routeMonitor:true})
 await routes.periodic(ctx,start+27*a.HOUR)
 assert.equal(probeCount,3)
 for(const value of [{probeDailyLimit:0},{probeEveryMinutes:29},{probeModel:'other'},{probeEffort:'invalid'}]){
    assert.throws(()=>change(root,value))
 }
 assert.ok(server.tools.every(t=>t._meta.ui.visibility.join(',')==='app'))
 console.log('路由策略通过：回显、握手隔离、冲突、子代理/压缩分组、快慢档、缺测断点、连续低分、推理量分离、定时去重、自动额度上限与停用。')
}
test().catch(e=>{console.error('路由状态测试失败',e.message.slice(0,150),e.stack.split('\n').find(l=>l.includes('route-state'))?.slice(-85));process.exitCode=1})
