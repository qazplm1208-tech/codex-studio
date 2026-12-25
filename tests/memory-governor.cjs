'use strict'
// 不传入任何真实进程，验证门槛、窗口条件及冷却，不影响桌面。
const assert=require('node:assert/strict'),path=require('node:path')
const m=require(path.join(process.env.LC_RUN_ROOT,'desktop/resources/app/studio/memory.cjs'))
const cfg={usageStats:true,reduceIdleMemory:true},t=Date.now(),minute=60000
async function scenario(){
 let previous=null,low=false,quiet=false,visible=false
 const calls=[]
 const tick=m.manager({},now=>m.plan(previous,now,true),(_,result)=>{previous=result},{
   pressure:()=>low,silent:()=>quiet,
   execute:async(_,trim)=>{calls.push(trim);return visible?{state:'visible'}:trim?{state:'trimmed',trimmed:1,before:500000000,after:120000000}:{state:'hidden'}}
 })
 await tick(cfg,t)
 low=true;await tick(cfg,t+minute)
 quiet=true
 await tick({...cfg,reduceIdleMemory:false},t+2*minute)
 await tick({...cfg,usageStats:false},t+3*minute)
 assert.equal(calls.length,0)
 await tick(cfg,t+4*minute);await tick(cfg,t+5*minute)
 assert.deepEqual(calls,[false])
 low=false;await tick(cfg,t+6*minute)
 low=true;await tick(cfg,t+9*minute)
 assert.deepEqual(calls,[false,false])
 visible=true
 await tick(cfg,t+14*minute)
 assert.equal(previous.state,'visible')
 visible=false
 await tick(cfg,t+17*minute);await tick(cfg,t+24*minute)
 await tick(cfg,t+29*minute)
 assert.equal(previous.state,'trimmed');assert.equal(previous.trimmed,1)
 assert.equal(previous.before-previous.after,380000000)
 const amount=calls.length
 await tick(cfg,t+60*minute)
 assert.equal(calls.length,amount)
 await tick(cfg,t+74*minute)
 assert.equal(calls.at(-1),false)
 assert.equal(m.sanitize({state:'unsupported',before:-1,trimmed:999},t).state,'skip')
 console.log('内存策略通过：非低内存、活跃任务、可见及停用不整理；两次后台观察、压力解除复位、45 分钟冷却。')
}
scenario().catch(e=>{console.error('内存回收策略验证失败：',e.message.slice(0,160));process.exitCode=1})
