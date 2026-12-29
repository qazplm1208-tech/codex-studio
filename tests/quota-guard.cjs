'use strict'
// 所有额度快照均为虚构值。隔离目录里只有本次编译的离线夹具，不含正式引擎或用户账户。
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const {Runtime,key,normalized,main:model}=require('./rust-runtime-kit.cjs')
const t=new Runtime('quota'),minute=60000,day=1440*minute,now=Date.now()
const scope=key('home',normalized(t.home))
const win=(used,minutes=10080,reset=now+4*day)=>({kind:'primary',minutes,used,reset})
const snap=(at,...windows)=>({scope,at,windows})
const record=(quota,append=false)=>t.save([{v:1,quota}],now,append)
const state=()=>t.route().status
const grade=()=>state().allowance
const ask=(extra={})=>t.call('studio_probe_once',{accept:true,model,effort:'low',...extra})
function calls(){
 const pathToCalls=path.join(t.root,'.local-calls')
 return fs.existsSync(pathToCalls)?fs.readFileSync(pathToCalls,'utf8').trim().split(/\r?\n/).length:0
}
function due(){t.setMark('active',{...t.mark('active'),next:Date.now()-minute})}
async function check(){
 t.fixture()
 const initial=grade()
 assert.ok(initial.blocked&&!initial.low&&initial.current===null)
 assert.throws(()=>ask(),/额度/)
 assert.throws(()=>ask({quotaAck:'low'}),/额度/)
 record(snap(now,win(7),{...win(97,300),kind:'secondary'}))
 const standalone=grade()
 assert.ok(standalone.low&&standalone.blocked)
 assert.equal(standalone.current.left,3)
 assert.equal(standalone.windows.length,2)
 record(snap(now,win(90)));assert.equal(grade().blocked,true)
 record(snap(now,win(89)));assert.equal(grade().blocked,false)
 for(const q of [snap(now,win(20,300,now-minute)),snap(now+4*minute,win(5)),snap(now-day-1,win(0)),
  snap(now,win(-1)),snap(now,win(101)),snap(now,win(22,0)),snap(now-10*minute,win(10,5)),
  {...snap(now,win(30)),scope:key('home',normalized(path.join(t.home,'other')))}]){
   record(q);assert.equal(grade().current,null)
 }
 t.settings({autoProbe:true,probeEveryMinutes:30,probeDailyLimit:3})
 record(snap(now-2*minute,win(96)))
 assert.throws(()=>ask(),/额度/)
 assert.throws(()=>ask({quotaAck:'unknown'}),/额度/)
 assert.equal(calls(),0)
 due();await t.clock()
 assert.ok(t.mark('active').next>Date.now(),'低额度时必须实际处理到期任务，不能把未启动误判为保护成功')
 const low=state()
 assert.equal(low.allowance.current.left,4)
 assert.ok(low.allowance.blocked&&low.scheduled);assert.equal(low.today.count,0)
 assert.equal(calls(),0,'低额度时钟唤起了抽测')
 assert.ok(ask({quotaAck:'low'}).ok)
 assert.equal(calls(),1)
 assert.equal(state().today.scheduled,0)
 record(snap(now-minute,win(30)),true)
 fs.appendFileSync(t.file(now),'{"unfinished"')
 t.routeDb(db=>db.exec('UPDATE samples SET at=at-20000'))
 due();await t.clock()
 assert.ok(t.mark('active').next>Date.now(),'额度恢复后未处理到期任务')
 assert.equal(calls(),2)
 const resumed=state()
 assert.equal(resumed.today.count,2);assert.equal(resumed.today.scheduled,1)
 assert.equal(resumed.allowance.blocked,false);assert.equal(resumed.allowance.current.left,70)
 assert.equal(resumed.today.total,360)
 t.settings({usageStats:false});assert.equal(t.query().allowance.current,null)
 t.settings({quotaFloor:0});assert.equal(t.query().allowance.blocked,false)
 for(const quotaFloor of [101,-1,0.5,'5'])assert.throws(()=>t.settings({quotaFloor}))
 console.log('额度验收通过：缺失、过期、跨目录、次要窗口、临界值和双重确认；保护期间不自动抽测，有新读数后恢复，手动不占自动次数。')
}
check().catch(e=>{console.error('额度验收失败：',e.message.slice(0,144),e.stack.split('\n').find(s=>s.includes('quota-guard'))?.slice(-96));process.exitCode=1})
