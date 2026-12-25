'use strict'
// 不读取账户，不调用引擎。只用隔离的匿名快照和计时器替代答题函数。
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const root=process.env.LC_RUN_ROOT,folder=path.join(root,'desktop/resources/app/studio')
const quota=require(path.join(folder,'quota.cjs')),routes=require(path.join(folder,'routes.cjs'))
const {change,settings}=require(path.join(folder,'settings.cjs'))
const {advice}=require(path.join(folder,'resume-plan.cjs'))
const temp=path.join(__dirname,'.tmp');fs.mkdirSync(temp,{recursive:true})
const dir=fs.mkdtempSync(path.join(temp,'quota-')),store=path.join(dir,'data'),home=path.join(dir,'chat')
const usage=path.join(store,'live-compact/usage-v1')
fs.mkdirSync(usage,{recursive:true});fs.mkdirSync(home)
fs.writeFileSync(path.join(dir,'live-compact.json'),'{"usageStats":true,"autoProbe":true,"probeEveryMinutes":30,"probeDailyLimit":3}')
const ctx={store,home,root:dir},s=settings(dir).values,minute=60000,t=+new Date(2026,3,8,10,0,0),day=1440*minute
const file=path.join(usage,'usage-2026-04-08-'+'b'.repeat(32)+'.jsonl')
const win=(used,minutes=10080,reset=t+4*day)=>({kind:'primary',minutes,used,reset})
const snap=(at,...windows)=>({scope:quota.scope(home),at,windows})
const record=(q)=>fs.appendFileSync(file,JSON.stringify({v:1,quota:q})+'\n')
let count=0
ctx.probe=async(_,q)=>{
 count++
 return {ok:true,sent:true,model:q.model,effort:q.effort,seed:q.seed,revision:routes.revision,
   usage:{input:710,cached:0,output:285,reasoning:230,total:995},grade:{blocks:[2,2,1,2]},route:{v:1,body:q.model,completed:true}}
}
async function main(){
 const standalone=quota.evaluate([snap(t,win(7),{...win(97,300),kind:'secondary'})],10,t+1)
 assert.ok(standalone.low&&standalone.blocked)
 assert.equal(standalone.current.left,3)
 assert.equal(quota.evaluate([snap(t,win(90))],10,t+1).blocked,true)
 assert.equal(quota.evaluate([snap(t,win(89))],10,t+1).blocked,false)
 for(const q of [snap(t,win(20,300,t+minute)),snap(t+4*minute,win(5)),snap(t-day,win(0)),snap(t,win(-1)),snap(t,win(22,0))]){
   assert.equal(quota.evaluate([q],10,t+2*minute).current,null)
 }
 const stale=quota.current(ctx,s,t)
 assert.equal(stale.blocked,true);assert.equal(quota.ack(stale),'unknown')
 record({...snap(t,win(0)),scope:quota.scope(path.join(home,'other'))})
 assert.equal(quota.current(ctx,s,t).current,null)
 await routes.periodic(ctx,t)
 await routes.periodic(ctx,t+30*minute)
 assert.equal(count,0)
 record(snap(t+31*minute,win(96)))
 const manual={accept:true,model:s.probeModel,effort:s.probeEffort}
 await assert.rejects(routes.probe(ctx,manual,false,t+34*minute),/额度/)
 await assert.rejects(routes.probe(ctx,{...manual,quotaAck:'unknown'},false,t+34*minute),/额度/)
 assert.equal(count,0)
 await routes.periodic(ctx,t+60*minute)
 const low=routes.summary(ctx,s,t+61*minute)
 assert.equal(low.allowance.current.left,4)
 assert.ok(low.allowance.blocked&&low.scheduled);assert.equal(low.today.count,0)
 assert.equal(advice({input:430000,at:t},s,low.allowance,t+40*minute).expensive,true)
 assert.equal(advice({input:430000,at:t},s,low.allowance,t+40*minute).suggestLight,false)
 assert.equal(advice({input:430000,at:t},s,low.allowance,t+4*60*minute).suggestLight,true)
 await routes.probe(ctx,{...manual,quotaAck:'low'},false,t+61*minute)
 assert.equal(count,1)
 record(snap(t+62*minute,win(30)))
 fs.appendFileSync(file,'{"unfinished"')
 await routes.periodic(ctx,t+91*minute)
 assert.equal(count,2)
 const resumed=routes.summary(ctx,s,t+92*minute)
 assert.equal(resumed.today.count,2);assert.equal(resumed.today.scheduled,1)
 assert.equal(resumed.allowance.blocked,false)
 assert.equal(resumed.today.total,1990)
 await routes.periodic(ctx,t+day+100*minute)
 assert.equal(count,2)
 assert.equal(quota.current(ctx,{...s,quotaFloor:0},t+2*day).blocked,false)
 assert.throws(()=>change(dir,{quotaFloor:101}))
 assert.throws(()=>change(dir,{quotaFloor:-1}))
 console.log('保护线通过：无快照、跨目录、临界值、次要窗口、过期、低额度均阻止定时抽测；补充健康读数后恢复，手动确认不占自动次数。')
}
main().catch(e=>{console.error('额度验收失败：',e.message.slice(0,144),e.stack.split('\n').find(s=>s.includes('quota-guard'))?.slice(-96));process.exitCode=1})
