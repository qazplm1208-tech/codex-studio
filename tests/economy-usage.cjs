'use strict'
// 通过运行时、应用服务与渲染入口核对，不把原始历史总量混作实际新增量。
const assert=require('node:assert/strict')
const {Runtime,row}=require('./rust-runtime-kit.cjs')
const app=new Runtime('economy',{autoProbe:false})
const now=Date.now()-5000
const rows=[]
const sample=(n,cache,fields={})=>rows.push(row(n,{cache,at:now+n,thread:n.toString(16).repeat(32),...fields}))
const summary={schema:1,change:'append',first:false,prior:'sample',matchedItems:14,previousItems:14,previousInput:8000,
   tools:{code:{calls:60,results:60,bytes:12000000}},gapMs:2000,expectedRead:8000}
const fresh={bytes:12000,tools:{workspace:{calls:1,results:1,bytes:4700},code:{calls:1,results:1,bytes:5300}},
   parts:{tool_output:10000,tool_call:1200,user:800}}
const budget={v:1,local:19000,estimate:9010,added:1000,anchored:true,idle:0,protected:5,savedBytes:9331,joinedBytes:7024}
sample(1,{...summary,fresh,budget:{...budget,idle:3,idleBytes:40960,resumeMinutes:395}})
sample(2,{...summary,first:true,change:undefined,fresh},{input:32400,cached:0})
sample(3,{...summary,change:'tool_output',firstDiff:5,fresh},{role:'agent',input:36330,cached:331})
sample(4,{...summary,afterCompact:true,fresh},{input:8100,cached:100})
sample(5,{...summary,toolsChanged:true,fresh},{input:8100,cached:8000})
sample(6,{...summary},{input:21000,cached:18000,build:'0.177.4-c8'})
sample(7,{...summary,fresh:{...fresh,bytes:2}},{input:10000,cached:9999})
sample(8,{...summary,fresh:{...fresh,tools:{'<script>':{calls:1,results:1,bytes:20}}}})
sample(9,{...summary,fresh},{incomplete:true,input:999,cached:0})
sample(10,undefined,{input:100,cached:20,build:'0.177.4-c5'})
sample(11,{...summary,change:'same',fresh:{bytes:0,parts:{},tools:{}}},{role:'internal',input:8000,cached:8000})
sample(12,{...summary,fresh:{bytes:60,parts:{user:60},tools:{}}},{role:'agent'})
app.save([...rows,rows[0]])
const r=app.usage('--days','2','--requests')
const h=r.缓存健康,v=r.新增输入
assert.equal(r.总计.请求,12)
assert.deepEqual([h.长间隔评估,h.长间隔缩短请求,h.长间隔缩短字节,h.长间隔整理],[1,1,40960,3])
assert.deepEqual([h.压缩后可比,h.压缩后前两项一致],[1,1])
assert.equal(r.总计.缺少缓存读数,0)
assert.equal(r.总计.未知缓存输入,0)
assert.ok(r.按任务.every(x=>!('缺少缓存读数'in x)&&!('未知缓存输入'in x)))
assert.equal(r.按会话.length,12)
assert.equal(app.usage('--days','2','--top','2').按会话.length,12,'完整 JSON 不能因终端显示上限丢失会话')
const briefTable=app.command(['usage','--days','2','--top','2']).split('\n按会话\n')[1].split('\n\n')[0]
assert.equal(briefTable.trim().split('\n').length,2,'终端按设置的上限显示')
assert.equal(h.增长内未命中+h.原前缀差额+h.无法拆分,r.总计.未命中输入)
assert.equal(h.无法拆分明细.reduce((s,x)=>s+x.未命中输入,0),h.无法拆分)
assert.equal(h.无法拆分明细[0].场景,'工具结果变化')
assert.equal(h.无法拆分明细[0].未命中输入,35999)
assert.equal(r.未命中会话排行.length,5)
assert.equal(r.未命中会话排行[0].编号,'3'.repeat(12))
assert.equal(r.未命中会话排行[0].执行者,'子代理')
assert.equal(v.样本,3)
assert.equal(v.新增字节,12060)
assert.equal(v.工具结果字节,10000)
assert.equal(v.预览缩短字节,9331)
assert.equal(v.前缀保护请求,1)
assert.equal(v.受保护项次,5)
assert.equal(v.合并传输字节,7024)
assert.equal(v.按工具[0].工具,'代码执行')
assert.equal(v.按工具[1].工具,'工作区阅读')
assert.equal(v.按工具[0].新增结果字节,5300)
assert.ok(r.工具输入估算[0].输入结果字节>=12000000)
const display=(view,state={})=>app.call('studio_view',{view,state:{period:'week',...state}}).html
const html=display('cache')
for(const s of ['开销定位','新增工具结果','工作区阅读','工具结果变化','显示本机标题','长间隔续接','40.0 KiB','前两项一致：1 / 1 次'])assert.ok(html.includes(s),s)
assert.ok(!html.includes('<script>'))
const action=JSON.parse(html.match(/class="cost-link" data-bind="([^"]+)"/)[1].replaceAll('&quot;','"'))
assert.deepEqual(action,{to:'home',set:{period:'week',detail:'uncached',page:0,thread:'3'.repeat(12),family:false}})
assert.ok(display(action.to,action.set).includes('35,999'))
const tools=display('home',{detail:'tool'})
for(const label of ['仅看连续请求的新增部分','预览缩短正文','含历史重复','按新增内容类型查看'])assert.ok(tools.includes(label))
const old=app.query({period:'week',build:'0.177.4-c8'})
assert.equal(old.新增输入.样本,0)
assert.ok(display('cache',{build:'0.177.4-c8'}).includes('暂无可比记录'))
const initial=app.settings()
for(const k of ['cacheFirst','workspaceRead','subagentTools','briefAgentReports','stableCompactPrefix','idleTrim']){
 assert.equal(initial[k],true)
 assert.equal(app.settings({[k]:false})[k],false)
 assert.throws(()=>app.settings({[k]:1}))
}
console.log('新增输入、总量守恒、旧样本、前五会话和定位入口通过。')

{
 const {DatabaseSync}=require('node:sqlite'),{key}=require('./rust-runtime-kit.cjs'),path=require('node:path')
 const id='00000000-0000-4000-b000-000000000173',thread=key('thread',id)
 const sql=new DatabaseSync(path.join(app.home,'state_5.sqlite'))
 sql.exec('CREATE TABLE threads(id TEXT PRIMARY KEY,rollout_path TEXT,title TEXT,name TEXT)')
 sql.prepare('INSERT INTO threads VALUES (?,?,?,?)').run(id,null,'普通标题','只在本机 <b>样本</b>')
 sql.close()
 const series=Array.from({length:193},(_,i)=>row(i,{at:now+i,thread,input:9999,cached:9999-(i*79%193),cache:{...summary,fresh,budget}}))
 app.save(series)
 const req={period:'week',thread:thread.slice(0,12),family:false,detail:'uncached'}
 const pages=[]
 for(let i=0;i<13;i++){
   const result=app.query({...req,page:i})
   assert.equal(result.records.total,13)
   assert.equal(result.records.index,i)
   pages.push(...result.records.items)
 }
 assert.deepEqual(pages.map(x=>x.未命中输入),Array.from({length:193},(_,j)=>192-j),'第八页前后未命中降序断裂')
 const high=app.usage('--days','2','--uncached','--top','4')
 const mini=app.usage('--days','2','--brief','--uncached','--top','4')
 assert.deepEqual(high.逐响应.map(x=>x.未命中输入),[192,191,190,189])
 assert.deepEqual(mini.逐响应.map(x=>x.未命中输入),[192,191,190,189])
 for(const [k,n] of Object.entries(mini.总计))assert.deepEqual(n,high.总计[k])
 assert.equal(mini.新增输入.工具结果字节,high.新增输入.工具结果字节)
 assert.ok(Buffer.byteLength(JSON.stringify(mini))<3200)
 assert.ok(!('按轮次' in mini)&&!('按模型与强度' in mini))
 assert.ok(app.command(['usage','--days','2','--brief']).includes('用量简报'))
 assert.equal(pages[0].本次新增.预览缩短字节,9331)
 assert.equal(pages[0].本次新增.工作区阅读结果字节,4700)
 assert.ok(!JSON.stringify(pages).includes('只在本机'))
 assert.ok(!display('cache').includes('只在本机'))
 const visible=display('cache',{showTitles:true})
 assert.ok(visible.includes('只在本机 &lt;b&gt;样本&lt;/b&gt;')&&!visible.includes('只在本机 <b>'))
 assert.ok(!display('cache',{showTitles:false}).includes('只在本机'))
 assert.ok(!JSON.stringify(app.usage('--days','2')).includes('只在本机'))
 console.log('193 条的跨页排序、逐笔新增、标题选择与转义检查通过。')
}

{
 const unknown={...summary,fresh,budget}
 const noData=[row(701,{input:5000,cached:0,cache:unknown,cacheReported:false,at:now,kind:'compact'}),
   row(702,{input:10000,cached:0,cache:summary,cacheReported:false,at:now+1}),
   row(703,{input:10600,cached:0,cache:summary,cacheReported:true,at:now+2}),
   row(704,{input:11000,cached:10000,cache:summary,cacheReported:true,at:now+3})]
 app.save(noData)
 const report=app.usage('--days','2','--requests')
 const total=report.总计
 assert.equal(total.零命中,1)
 assert.equal(total.未知缓存输入,15000)
 assert.equal(report.按会话[0].未知缓存输入,15000)
 assert.equal(total.输入,total.缓存读取+total.未命中输入+total.未知缓存输入)
 assert.equal(total.未命中输入,11600)
 assert.equal(total.缓存命中率百分比,null)
 assert.equal(report.缓存健康.增长内未命中+report.缓存健康.原前缀差额+report.缓存健康.无法拆分,total.未命中输入)
 assert.equal(report.缓存异常.length,1)
 assert.equal(report.压缩合计.零命中,0)
 assert.ok(!report.零命中压缩样本?.length)
 assert.ok(report.逐响应.filter(x=>x.命中率百分比===null).every(x=>x.异常===false&&x.未命中输入===null))
 assert.ok(display('cache').includes('2 条响应没有缓存明细'))
 assert.ok(!app.usage('--days','2','--brief').缓存异常)
 console.log('缺数据与已报零值分开，总输入不变。')
}
