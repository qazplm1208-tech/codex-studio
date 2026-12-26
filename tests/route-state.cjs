'use strict'
// 真实 MCP、SQLite 和定时器。抽测进程是本次编译的独立 Rust 夹具，绝无账户与联网能力。
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const {Runtime,row,main:expected}=require('./rust-runtime-kit.cjs')
const t=new Runtime('routes'),lower='gpt-6-luna',minute=60000
const scan=(p={},manual=false)=>t.route({range:'1h',role:'all',...p},manual)
const check=(p={})=>t.call('studio_probe_once',{accept:true,model:expected,effort:'low',...p})
function classification(){
 const cases=[
   [{header:expected},'consistent'],[{body:expected},'echo'],[{connection:lower},'unknown'],
   [{body:expected+'-2026-11-21'},'snapshot'],[{header:lower,body:expected},'conflict'],
   [{header:lower},'lower'],[{body:'gpt-6.2-astra'},'different'],
   [{body:expected,reportedTier:'default'},'echo'],[{body:'记录外的非模型值'},'unknown'],
   [{header:expected,body:expected,conflict:true},'conflict'],
   [{header:'gpt-5-mini'},'lower','gpt-5'],[{header:'gpt-5'},'different','gpt-5-mini']
 ]
 const input=cases.map(([signal,,model],i)=>row(i,{tier:'priority',input:8000+i,model:model||expected,
   route:{v:1,firstTextMs:[3,4,5,6,20][i],...signal}}))
 t.save(input)
 const test=scan().report
 const list=test.recent.sort((a,b)=>a.input-b.input)
 assert.deepEqual(list.map(x=>x.observation),cases.map(x=>x[1]))
 assert.deepEqual(test.all.answer,{n:5,median:5,p95:20})
 assert.equal(list[4].suggestion,null)
 assert.equal(list[5].suggestion,'configured')
 assert.equal(list[7].tierChanged,true)
 assert.equal(list[7].mismatch,false)
 assert.equal(list[8].known,false)
 assert.equal(list[10].suggestion,'named');assert.equal(list[11].suggestion,null)
 assert.ok(!JSON.stringify(test).includes('记录外的非模型值'))
 const first=row(1,{input:233,cached:88,output:55,route:{v:1,body:expected,elapsedMs:200,firstTextMs:50}})
 const values=[first,first,row(2,{route:{v:1,body:lower}}),row(3,{route:{v:1,connection:lower}}),
   row(4,{role:'agent',route:first.route}),row(5,{kind:'compact',route:first.route}),row(6)]
 t.save(values)
 const r=scan({role:'main'},true)
 assert.equal(r.status.last.automatic,false)
 const q=r.report
 assert.deepEqual([q.all.total,q.all.known,q.all.mismatch,q.all.pct,q.all.lower,q.all.missing,q.old],[3,2,1,50,1,1,1])
 assert.ok(q.buckets.length>=12&&q.buckets[0].pct===null)
 assert.equal(q.all.answer.n,1)
 for(const role of ['agents','compaction'])assert.equal(scan({role}).report.all.total,1)
 const id=first.thread.slice(0,12)
 const other={...first,thread:'b'.repeat(32)}
 t.save([first,other]);assert.equal(scan({thread:id}).report.all.total,1)
 t.save([first,other,{...other,thread:id+'b'.repeat(20)}])
 assert.throws(()=>scan({thread:id}),/不唯一/)
 assert.throws(()=>scan({thread:'未知编号'}))
 t.save(values)
 return scan().report
}
function trend(){
 const now=Date.now()-24*minute
 const score=(v,i,seed=i)=>({seed,ok:true,grade:{score:v},at:now+i*minute})
 const list=Array.from({length:8},(_,i)=>score(100,i))
 function feed(trials){
  t.routeDb(db=>{
   db.exec('DELETE FROM samples')
   const insert=db.prepare('INSERT INTO samples(id,at,scheduled,model,effort,seed,version,reply) VALUES(?,?,?,?,?,?,?,?)')
   trials.forEach((x,i)=>insert.run('fixture-'+i,x.at,0,expected,'low',x.seed??i,'studio-tasks-v2',JSON.stringify(x)))
  })
  return scan().status.trend
 }
 const group=values=>feed(list.concat(values.map((v,i)=>score(v,i+10))))
 assert.equal(group([0,100,100,100]).state,'ceiling')
 assert.equal(group([25,50,50,25]).state,'drop')
 assert.equal(group([25]).state,'collecting')
 const repeated=feed(list.concat([score(10,18,0),{ok:false,at:now}]))
 assert.deepEqual([repeated.n,repeated.invalid,repeated.repeated],[8,1,1])
 const shape=(values,extra=1000)=>{
   const trials=[410,420,399,420,392,409,388,427,...values].map((n,i)=>({
     ...score(87.5,i),usage:{input:i<8?1000:extra,reasoning:n}
   }))
   const result=feed(trials)
   assert.notEqual(result.state,'drop')
   return result.reasoning.state
 }
 assert.equal(shape([824,781,833,806]),'more')
 assert.equal(shape([131,181,175,144]),'less')
 assert.equal(shape([990,410,426,401]),'similar')
 assert.equal(shape([null,0,815,880]),'unknown')
 assert.equal(shape([815,880,900]),'unknown')
 assert.equal(shape([824,781,833,806],1300),'unknown')
 t.routeDb(db=>db.exec('DELETE FROM samples'))
}
function due(){
 const active=t.mark('active')
 t.setMark('active',{...active,next:Date.now()-minute})
}
function calls(){
 const source=path.join(t.root,'.local-calls')
 return fs.existsSync(source)?fs.readFileSync(source,'utf8').trim().split(/\r?\n/).length:0
}
async function test(){
 const defaults=t.settings()
 assert.ok(!defaults.autoProbe&&defaults.routeMonitor)
 assert.equal(defaults.quotaFloor,10)
 assert.ok(t.rpc('tools/list').tools.every(v=>v._meta.ui.visibility.join(',')==='app'))
 const full=classification()
 trend()
 const binary=t.fixture()
 assert.throws(()=>check({accept:false}),/确认/)
 assert.throws(()=>check({model:lower}),/改变/)
 assert.throws(()=>check(),/额度/)
 assert.equal(calls(),0)
 t.settings({quotaFloor:0})
 assert.equal(check().grade.score,87.5);assert.equal(calls(),1)
 assert.throws(()=>check(),/刚结束|正在运行/)
 t.settings({autoProbe:true,probeEveryMinutes:30,probeDailyLimit:1})
 const next=scan().status.next
 assert.ok(next>Date.now()+29*minute)
 t.settings({...t.settings(),cacheDiagnostics:false})
 assert.equal(scan().status.next,next,'无关设置导致定时器重置')
 due()
 // 第一次手动试验不占自动额度。两个模拟窗口同一时刻到期，只能认领一次。
 t.routeDb(db=>db.exec('UPDATE samples SET at=at-20000'))
 await Promise.all([t.clock(),t.clock()])
 const one=scan().status
 assert.equal(calls(),2)
 assert.equal(one.today.scheduled,1)
 assert.equal(one.today.count,2)
 assert.equal(one.today.total,360)
 assert.ok(one.next>Date.now()+29*minute)
 const quick=t.mark('scheduled')
 for(const key of ['total','known','header','lower','conflict','mismatch','tierChanged'])assert.equal(quick[key],full.all[key])
 assert.equal(quick.automatic,true)
 assert.ok(!JSON.stringify(one).includes('SYNTHETIC_PRIVATE'))
 assert.ok(t.routeDb(db=>db.prepare('SELECT reply FROM samples').all().every(v=>!v.reply.includes('SYNTHETIC_PRIVATE'))))
 due();t.routeDb(db=>db.exec('UPDATE samples SET at=at-20000'))
 await t.clock()
 assert.equal(calls(),2,'每日自动次数保护无效')
 assert.equal(t.mark('scheduled').at,quick.at,'被动检查未遵守间隔')
 fs.writeFileSync(t.marker,'simulate-lower')
 const count=scan().status.trend.n
 assert.equal(check().grade.score,87.5)
 const odd=scan().status
 assert.equal(odd.samples[0].changed,'lower')
 assert.equal(odd.changed,1)
 assert.equal(odd.trend.n,count,'路由变更的样本不能混入能力分数')
 t.routeDb(db=>db.exec('UPDATE samples SET at=at-20000'))
 fs.writeFileSync(t.marker,'bad-shape')
 const invalid=check()
 assert.equal(invalid.ok,false)
 assert.equal(invalid.grade,null)
 assert.ok(invalid.notice.includes('不计分'))
 const badTrend=scan().status.trend
 assert.equal(badTrend.n,count,'格式不正确的响应不能降低平均分')
 assert.equal(badTrend.invalid,1)
 t.settings({routeMonitor:false})
 assert.equal(scan().status.enabled,false)
 assert.throws(()=>check(),/观测/)
 t.settings({usageStats:false,routeMonitor:true})
 assert.equal(scan().status.enabled,false)
 assert.equal(t.mark('active'),null)
 for(const v of [{probeDailyLimit:0},{probeEveryMinutes:29},{probeModel:'other'},{probeEffort:'invalid'}])assert.throws(()=>t.settings(v))
 assert.equal(calls(),4)
 assert.equal(fs.existsSync(binary),true)
 console.log('路由验收通过：标识分歧、握手隔离、模型和档位分组、推理量比较、被动时钟、双窗口互斥、每日限额及主动结果脱敏。')
}
test().catch(e=>{console.error('路由状态测试失败',e.message.slice(0,152),e.stack.split('\n').find(l=>l.includes('route-state'))?.slice(-87));process.exitCode=1})
