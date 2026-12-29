// 真实运行时的匿名合成记录。既对照全部汇总，也验证原缓存页和排行入口，不读取用户历史。
'use strict'
const assert=require('node:assert/strict')
const fs=require('node:fs')
const path=require('node:path')
const crypto=require('node:crypto')
const {DatabaseSync}=require('node:sqlite')
const {Runtime,row,key}=require('./rust-runtime-kit.cjs')
const app=new Runtime('usage-spikes',{historyIndex:false,routeMonitor:false,autoProbe:false})
const date='2026-12-22',at=+new Date(date+'T10:30:00')
const scope={period:'custom',from:date,to:date}
const query=(extra={})=>app.query({...scope,detail:'issues',...extra})
const ui=(extra={},view='cache')=>app.call('studio_view',{view,state:{...scope,...extra}}).html
const section=html=>html.split('<h2>未命中输入拆分</h2>')[1].split('</section>')[0]
const spikes=data=>data.缓存健康.大额未命中
const revision=(id,on)=>app.command(['revision',on?'on':'off',id])
const brief=()=>app.command(['usage','--date',date,'--native','--brief','--json','--uncached','--top','4'])
function sample(n,missed,cache,extra={}){
  const cached=extra.cached??8000
  return row(n,{at:at+n,thread:key('thread','s'+n),cacheReported:true,
    input:cached+missed,cached,...extra,cache:cache?{schema:1,...cache}:undefined})
}
const sum=rows=>rows.reduce((n,x)=>n+x.input-x.cached,0)
const share=(n,d)=>d===0?null:+(n*100/d).toFixed(2)
const clean=(report,keys)=>Object.fromEntries(keys.map(k=>[k,report[k]]))
function verify(data,known,large){
  assert.equal(data.门槛,50000)
  assert.equal(data.有读数响应,known.length)
  assert.equal(data.已知未命中输入,sum(known))
  assert.equal(data.响应,large.length)
  assert.equal(data.未命中输入,sum(large))
  assert.equal(data.占已知未命中百分比,share(sum(large),sum(known)))
  assert.equal(data.场景.reduce((n,x)=>n+x.响应,0),large.length)
  assert.equal(data.场景.reduce((n,x)=>n+x.未命中输入,0),sum(large))
  for(const [i,x] of data.场景.entries()){
    assert.equal(x.占大额百分比,share(x.未命中输入,sum(large)))
    if(i)assert.ok(data.场景[i-1].未命中输入>=x.未命中输入)
  }
}

const paired=key('thread','相邻压缩')
const stable={change:'append',matchedItems:10,previousItems:10}
const secret='PRIVATE_f10_PATH_AND_LABEL'
const groups={
  '压缩请求':[
    sample(1,51000,{first:true},{kind:'compact'}),
    sample(2,60000,{windowChanged:true},{kind:'background'}),
    sample(3,61000,null,{thread:paired,kind:'historical'})],
  '压缩后首条':[
    sample(4,62000,null,{thread:paired}),
    sample(5,52000,{afterCompact:true,windowChanged:true,change:'tool_output'})],
  '首次观测或重开':[sample(6,50001,{first:true,windowChanged:true},{cached:0})],
  '上下文窗口变化':[
    sample(7,108000,{windowChanged:true,change:'tool_output',firstDiff:4}),
    sample(8,97000,{windowChanged:true,change:'model',modelChanged:true})],
  '完整前缀，旧段差额为主':[sample(9,68000,{...stable,previousInput:71000})],
  '完整前缀，增长为主':[sample(10,60000,{...stable,previousInput:8000})],
  '完整前缀，旧段与增长各半':[sample(11,64000,{...stable,previousInput:40000})],
  '首差为工具结果':[sample(12,67000,{change:'tool_output',firstDiff:2})],
  '其他前缀或参数变化':[sample(13,71000,{change:'user',firstDiff:13},{role:'agent'})],
  '未知':[
    sample(14,56000),sample(15,74000,{schema:77,change:secret,windowChanged:true}),
    sample(16,77000,{change:secret,path:secret},{cacheReported:undefined}),
    sample(17,69000,{...stable,previousInput:61000},{route:{endStatus:'failed'}})]
}
const large=Object.values(groups).flat()
const known=[...large,sample(18,49999),sample(19,50000),sample(20,0,null,{cached:102000})]
const missing=sample(21,80000,{first:true},{cacheReported:false,cached:0})
const legacy=sample(22,90000,{first:true},{cacheReported:undefined,cached:0})
app.save([...known,missing,legacy,large[0],large[1]],date)
const full=query(), report=spikes(full)
verify(report,known,large)
assert.equal(full.忽略重复,2)
assert.deepEqual(clean(report,['缺少缓存读数','未知缓存输入','旧版零值响应','旧版零值输入']),
  {缺少缓存读数:1,未知缓存输入:80000,旧版零值响应:1,旧版零值输入:90000})
assert.equal(full.总计.未命中输入,report.已知未命中输入+legacy.input,'不能改写原报表的兼容口径')
assert.equal(full.总计.缓存命中率百分比,null)
for(const [label,rows] of Object.entries(groups)){
  const part=report.场景.find(x=>x.场景===label)
  assert.deepEqual([part?.响应,part?.未命中输入],[rows.length,sum(rows)],label)
}
const win=report.场景.find(x=>x.场景==='上下文窗口变化')
assert.deepEqual(win.其中首差为工具结果,{响应:1,未命中输入:108000})
assert.equal(report.场景.filter(x=>'其中首差为工具结果' in x).length,1)
assert.deepEqual(spikes(app.usage('--date',date,'--native','--uncached','--top','2')),report)
const html=ui(), panel=section(html)
for(const part of ['大额未命中占比','超过 50,000 Token',report.占已知未命中百分比+'%',
  '90,000 个输入 Token','首处差异是工具结果','不与上方拆分相加','不能据此判断缓存过期']){
  assert.ok(panel.includes(part),'原卡缺少：'+part)
}
assert.ok(!JSON.stringify(report).includes(secret) && !html.includes(secret))
assert.ok(!JSON.stringify(report).includes(paired.slice(0,12)),'集中度不得携带会话级样本')
assert.equal((html.match(/id="usage-spikes"/g)||[]).length,1)
assert.ok(!ui({},'home').includes('id="usage-spikes"'))
const before=brief()
assert.ok(!before.includes('大额未命中'),'简报不附加场景分组')
revision('B07',false)
assert.equal(ui(),html,'缓存页完整路径和按页路径必须一致')
revision('F10',false)
const off=query()
assert.ok(!('大额未命中' in off.缓存健康))
const old={...full.缓存健康}
delete old.大额未命中
assert.deepEqual(off.缓存健康,old)
assert.deepEqual(off.总计,full.总计)
assert.equal(brief(),before,'简报应逐字兼容')
assert.ok(!ui().includes('id="usage-spikes"'))
revision('B07',true)
assert.ok(!ui().includes('id="usage-spikes"'))
revision('F10',true)
assert.equal(ui(),html)

// 原排行保留旧零值；大额占比把可判定的分母写在同一处，展开原响应仍可辨别门槛两侧。
const mixed=[sample(41,99999,{first:true}),sample(42,50001,{first:true}),sample(43,50000),sample(44,50000),
  sample(45,300000,null,{cacheReported:undefined,cached:0})]
app.save(mixed,date)
assert.equal(query().总计.未命中输入,550000)
const mixedPage=section(ui())
assert.match(mixedPage,/仅看有明确读数的 4 条响应：2 条单次未命中超过 50,000 Token/)
assert.match(mixedPage,/150,000 \/ 250,000 Token（<strong>60%<\/strong>）/)
assert.ok(mixedPage.includes('查看全部响应排行（含旧记录）'))
assert.ok(mixedPage.includes('<td>首次观测或重开</td><td>2</td><td>150,000</td>'))
const allRows=ui({detail:'uncached'},'home')
for(const exact of ['300,000','50,001','50,000']) {
  assert.ok(allRows.includes('<dt>未命中输入</dt><dd>'+exact+'</dd>'),'原排行展开应显示准确数值：'+exact)
}

// 临界值、无读数、可判定但全命中、只有明确零值，不能互相替代。
for(const [rows,expected,tip] of [
  [[missing,legacy],[], '没有可确认的缓存读数'],
  [[known.at(-1)],[known.at(-1)],'占比不适用'],
  [[sample(31,50000,null,{cached:0})],null,'0%'],
  [[sample(32,50001,null,{cached:0})],null,'100%']
]){
  app.save(rows,date)
  const valid=expected||rows
  const result=spikes(query())
  verify(result,valid,valid.filter(x=>x.input-x.cached>50000))
  const page=section(ui())
  assert.ok(page.includes(tip) && !/NaN|Infinity/.test(page))
  if(!sum(valid))assert.ok(!page.includes('id="spike-responses"'))
}

// 超过异常明细 500 条上限，另有大额但并非“异常”的响应，不得只从当前页或异常排行取数。
const batch=Array.from({length:557},(_,i)=>sample(1000+i,51000+i,{first:true},
  {cached:i<530?0:77000,build:i%2?'0.177.4-c22':'0.177.4-c23'}))
app.save([...batch,batch[509]],date)
const many=spikes(query())
verify(many,batch,batch)
assert.equal(query().异常数,530)
const first=section(ui())
for(const b07 of [true,false]){
  revision('B07',b07)
  for(const [detail,page] of [['issues',1],['issues',31],['uncached',10],['requests',0]]){
    assert.equal(section(ui({detail,page})),first)
    assert.deepEqual(spikes(query({detail,page})),many)
  }
}
revision('B07',true)
const subset=batch.filter(x=>x.build.endsWith('-c22'))
verify(spikes(query({build:'c22'})),subset,subset)
assert.equal(spikes(query({build:'c19'})).占已知未命中百分比,null)

// 共享历史的显式零值可计量；相同响应优先选后台，子代理筛选和排行跳转保持原口径。
const id=crypto.randomUUID(), thread=key('thread',id), child=key('thread','worker')
const folder=path.join(app.home,'sessions'), history=path.join(folder,'shared.jsonl')
fs.mkdirSync(folder)
const db=new DatabaseSync(path.join(app.home,'state_5.sqlite'))
db.exec('CREATE TABLE threads(id TEXT PRIMARY KEY,rollout_path TEXT,title TEXT,created_at INTEGER,updated_at INTEGER)')
db.prepare('INSERT INTO threads VALUES(?,?,?,?,?)').run(id,history,secret,at/1000-500,at/1000+500)
db.close()
const stamp=(type,payload,n)=>JSON.stringify({timestamp:new Date(at+n).toISOString(),type,payload})
const record=(n,input)=>stamp('token_usage_record',{thread_id:id,turn_id:'t-'+n,response_id:'test-'+n,
  model:'example',usage:{input_tokens:input,cached_input_tokens:0,output_tokens:10,total_tokens:input+10}},n)
fs.writeFileSync(history,[stamp('session_meta',{id},0),record(701,210000),record(702,90000)].join('\n')+'\n',{flag:'wx'})
const mainRow=sample(701,70001,{first:true},{thread})
const childRow=sample(703,110000,{parent:thread,first:true},{thread:child,role:'agent'})
app.save([mainRow,childRow],date)
const family={thread:thread.slice(0,12),family:true}
const merged=query(family)
assert.equal(merged.忽略重复,1)
assert.equal(spikes(merged).未命中输入,270001)
assert.equal(spikes(merged).旧版零值响应,0)
assert.equal(spikes(query({...family,family:false})).未命中输入,160001)
assert.equal(spikes(query({...family,build:'history'})).未命中输入,90000)
// 用当前合成记录的版本筛选，避免升版后从空结果中查找排行入口。
const selected={...scope,...family,build:mainRow.build.split('-').at(-1)}
assert.match(selected.build,/^c\d+$/)
const action=JSON.parse(ui({...selected,page:9}).match(/id="spike-responses" data-bind="([^"]+)"/)[1].replaceAll('&quot;','"'))
assert.deepEqual(action,{to:'home',set:{...selected,detail:'uncached',page:0}})
const ranked=app.call('studio_view',{view:action.to,state:action.set}).html
assert.ok(!ranked.includes(secret) && !ranked.includes(id))
assert.deepEqual(app.query(action.set).records.items.map(x=>x.未命中输入),[110000,70001])
console.log('F10：严格大于 5 万、一次归类、缺失与旧零值、去重和筛选、557 条跨页、B07/F10 回退、简报兼容及匿名排行通过。')
