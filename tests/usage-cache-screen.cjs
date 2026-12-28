'use strict'
// 仅在临时目录用合成日志验证 B07，不依赖任何已登录账户、网络或现用窗口。
const assert=require('node:assert/strict')
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto')
const {DatabaseSync}=require('node:sqlite')
const {Runtime,row,key,normalized,day}=require('./rust-runtime-kit.cjs')
const app=new Runtime('cache-page',{historyIndex:false,routeMonitor:false,autoProbe:false})
const at=+new Date('2026-12-22T00:00:00'),date=day(at),prior=day(at-1)
const ids=Array.from({length:4},()=>crypto.randomUUID())
const keys=ids.map(id=>key('thread',id))
const sessions=path.join(app.home,'sessions')
fs.mkdirSync(sessions)
const db=new DatabaseSync(path.join(app.home,'state_5.sqlite'))
db.exec('CREATE TABLE threads(id TEXT PRIMARY KEY,rollout_path TEXT,title TEXT,created_at INTEGER,updated_at INTEGER,attached_thread_parent_id TEXT)')
const history=path.join(sessions,'sample.jsonl')
const store=(id,i)=>db.prepare('INSERT INTO threads VALUES(?,?,?,?,?,?)').run(id,path.join(sessions,i?'record-'+i+'.jsonl':'sample.jsonl'),'缓存样本 <b>&'+i,at/1000-300,at/1000+600,i===1?ids[0]:null)
ids.forEach(store)
const event=(type,payload,n)=>JSON.stringify({timestamp:new Date(at+n).toISOString(),type,payload})
for(const [i,id]of ids.entries()){
 const first=event('session_meta',{id},-100)
 fs.writeFileSync(i?path.join(sessions,'record-'+i+'.jsonl'):history,first+'\n',{flag:'wx'})
}
fs.appendFileSync(history,[
 event('event_msg',{type:'token_count',rate_limits:{limit_id:'codex',primary:{used_percent:71,window_minutes:300}}},0),
 ...Array.from({length:19},(_,i)=>event('token_usage_record',{
   thread_id:ids[0],response_id:'shared-'+i,turn_id:'shared-turn-'+i,model:'example',
   usage:{input_tokens:27000+i,cached_input_tokens:0,output_tokens:100,total_tokens:27100+i}
 },90000+i))
].join('\n')+'\n')
const rows=[]
for(let i=0;i<1012;i++){
 const rec=row(i,{thread:keys[i%4],turn:key('turn','t'+i),root:key('turn','g'+(i>>2)),at:at+i,
    input:24000+(i*19)%1717,cached:i%3?0:13,kind:i%23?'sample':'compact',role:i%4===1?'agent':'main',
    model:'example-'+i%9,build:'0.177.4-c'+(i%15+1),cache:{schema:1,change:'append',expectedRead:23000,gapMs:18000,tools:{workspace:{calls:2,results:2,bytes:984}}}})
 if(i%31===1){rec.cached=0;rec.cacheReported=false}
 if(i%13===0)rec.route={endStatus:'interrupted'}
 rows.push(rec)
 if(i%89===0)rows.push({...rec,output:37})
}
// 加入早一毫秒的记录、跨日志日界线、半行和额度不足。额度保护的时间窗口以当前时间为准。
app.save(rows,date)
app.save([row(1500,{at:at-1,cached:0}),row(1501,{at:at+95000,cached:0})],prior)
fs.appendFileSync(app.file(date),'{"v":1,"partial"\n')
const now=Date.now()
const quota=used=>row(8800,{at:now-5000,quota:{scope:key('home',normalized(app.home)),at:now-5000,windows:[{kind:'primary',minutes:10080,used,reset:now+86400000}]}})
const hintFile=app.file(now,'c')
const writeQuota=used=>fs.writeFileSync(hintFile,JSON.stringify(quota(used))+'\n')
writeQuota(97)
const focus={period:'custom',from:date,to:date}
const views=[{},...['models','speed','type','model','builds','quota','tool','overview','requests','turns','uncached','agents','threads','tasks'].map(detail=>({detail})),
 ...[0,1,2,8,13,30,31,32,1000].map(page=>({detail:'issues',page})),
 {thread:keys[0].slice(0,12)},{thread:keys[0].slice(0,12),family:false},{build:'c13'},{build:'history'},{showTitles:true},
 {from:prior,to:prior},{from:prior,to:date},{from:'2026-12-18',to:'2026-12-18'}]
const page=(state,view='cache')=>{
 const answer=app.call('studio_view',{view,state})
 assert.ok(!answer.html.includes('暂时无法显示'))
 assert.ok(ids.every(id=>!answer.html.includes(id)),'页面不应泄露真实编号')
 return answer.html
}
const digest=v=>crypto.hash('sha256',typeof v==='string'?v:JSON.stringify(v))
function compare(){
 const html=views.map(s=>page({...focus,...s}))
 assert.ok(!html[0].includes('缓存样本'))
 assert.ok(html[views.findIndex(s=>s.showTitles)].includes('缓存样本 &lt;b&gt;&amp;'))
 assert.ok(html[0].includes('暂停自动抽测'))
 assert.equal(html[views.findIndex(s=>s.page===31)],html[views.findIndex(s=>s.page===1000)],'超过末页应回到最后一页')
 return [
   ...html.map(digest),digest(page(focus,'home')),digest(page({...focus,detail:'issues'},'home')),
   digest(app.query({...focus,detail:'issues'})),digest(app.command(['usage','--date',date,'--merged','--json','--issues'])),
   digest(app.command(['usage','--date',date,'--native','--brief']))
 ]
}
const rev=(value,name='B07')=>app.command(['revision',value,name])
rev('off')
const before=compare()
rev('on')
const after=compare()
assert.deepEqual(after,before,'B07 前后页面或导出发生变化')
rev('off','B02')
assert.equal(digest(page(focus)),after[0])
rev('on','B02')
writeQuota(37)
assert.ok(!page(focus).includes('暂停自动抽测'),'额度保护必须重新计算')
const initial=page(focus)
db.prepare('UPDATE threads SET title=?').run('另一次合成标题')
assert.ok(page({...focus,showTitles:true}).includes('另一次合成标题'))
assert.equal(page(focus),initial)
db.close()
const source=app.file(date),original=fs.readFileSync(source)
const clock=fs.statSync(source)
const replace=Buffer.from(original.toString().replace('"input":24000','"input":33000'))
assert.equal(replace.length,original.length)
fs.writeFileSync(source,replace);fs.utimesSync(source,clock.atime,clock.mtime)
assert.notEqual(page(focus),initial,'同长度覆盖必须立即生效')
fs.writeFileSync(source,original)
assert.equal(page(focus),initial)
app.save([row(5151,{thread:keys[0],at:at+130000,input:80000,cached:0})],date,true)
assert.notEqual(page(focus),initial,'新增记录必须立即生效')
fs.unlinkSync(source)
assert.notEqual(page(focus),initial,'删除文件不能复用上一页')
fs.writeFileSync(source,original)
assert.equal(page(focus),initial)
const calls=[0,1,31,32].map(page=>({method:'tools/call',params:{name:'studio_view',arguments:{view:'cache',state:{...focus,page}}}}))
const run=app.requests(calls)
for(const [i,r] of run.entries())assert.equal(r.html,page(calls[i].params.arguments.state),'同进程排队页码必须独立')
console.log('B07：'+views.length+' 组缓存页、用量页、查询和 CLI 导出一致，日界线、匿名标题、额度、同长覆盖、追加、删除以及并行排队页码通过。')
