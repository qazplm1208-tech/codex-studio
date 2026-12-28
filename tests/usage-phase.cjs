'use strict'
// 合成 usage-v1 记录，仅在独立目录核对实际运行时的合并、筛选、CLI 和缓存页。
const assert=require('node:assert/strict')
const {Runtime,row,day}=require('./rust-runtime-kit.cjs')
const app=new Runtime('phase',{historyIndex:false,routeMonitor:false,autoProbe:false})
const at=+new Date('2026-12-22T10:30:00'),date=day(at),prior=day(at-86400000)
const secret='PRIVATE_FIXTURE_C20'
const actor='a'.repeat(32),main='1'.repeat(32)
const base={v:1,state:'none',reason:'none',count:0,saved:0,rewrite:0,carried:0,
 horizon:0,tier:1,backoff:0,mode:'base',observation:'missing',payback:'unknown'}
const applied={state:'projected',reason:'applied',count:4,saved:20000,rewrite:3000,carried:20000,horizon:6}
const pair={observation:'paired',beforeInput:100000,beforeCached:90000,payback:'pending'}
const child={role:'agent',thread:actor,client:'custom'}
function sample(n,phase,fields={}){
 const budget={v:1,local:91000,estimate:78000,added:100,idle:0,anchored:true}
 if(phase)budget.phase={...base,...phase}
 else Object.assign(budget,{checkpointCount:5,checkpointSaved:50000,checkpointRewrite:3500})
 return row(n,{at:at+n,input:80000,cached:71000,cacheReported:true,output:200,...fields,cache:{schema:1,budget}})
}
const one=sample(1,{...applied,...pair,path:secret,summary:secret})
const rows=[
 one,one,
 sample(2,{...pair,carried:19500}),
 // 回本标记出现在后续响应，不能误归为第二次压缩。
 sample(3,{...pair,carried:19000,payback:'reached',paybackStep:2}),
 sample(4,{state:'skipped',reason:'cost'}),
 sample(5,{state:'saved',reason:'short'}),
 sample(6,{state:'failed',reason:'unavailable'}),
 sample(7,{state:'skipped',reason:'protected'}),
 sample(8,null,{build:'0.177.4-c19'}),
 sample(9,{...applied,observation:'unreported',payback:'reached',paybackStep:3},
   {...child,cached:0,cacheReported:false}),
 sample(10,{...applied,...pair,payback:'reached',paybackStep:4},
   {...child,cached:0,cacheReported:undefined}),
 sample(11,{...applied,observation:'boundary',mode:'strict'},child),
 // 已提供的 0 是有效读数，输入已含缓存，不再加一遍。
 sample(12,{...applied,...pair,beforeInput:48000,beforeCached:47000},
   {...child,input:32000,cached:0,output:80}),
 sample(13,{state:'skipped',reason:'backoff',mode:'guarded',backoff:3},child),
 sample(14,{...applied,...pair},{role:'internal'}),
 sample(15,{...applied,...pair},{kind:'compact'}),
 sample(16,{state:'skipped',reason:'C:\\'+secret+'\\<script>'}),
 sample(17,{...applied,saved:1_000_000_001}),
 sample(18,{...applied,...pair,v:2})
]
app.save(rows,date)
const focus={period:'custom',from:date,to:date}
const report=(state={})=>app.query({...focus,...state}).缓存健康.压缩收益
const cache=(state={})=>app.call('studio_view',{view:'cache',state:{...focus,...state}}).html
const revision=(flag,id)=>JSON.parse(app.command(['revision',flag,id]))
function shortcut(html,present){
 const links=html.match(/id="phase-locate"/g)||[],targets=html.match(/id="phase-savings"/g)||[]
 assert.equal(links.length,Number(present),'定位动作不应缺失或重复')
 assert.equal(targets.length,links.length,'定位动作与收益标题不成对')
 if(!present)return
 const row=html.match(/<div class="line caption overview-line">([\s\S]*?)<\/div>/)?.[1]
 const button=row?.match(/<button ([^>]*id="phase-locate"[^>]*)>阶段收益<\/button>/)?.[1]
 assert.ok(button&&row.indexOf('总计')<row.indexOf('阶段收益'),'按钮应位于页首总计之后')
 assert.match(button,/type="button"/)
 assert.match(button,/aria-controls="phase-savings"/)
 assert.doesNotMatch(button,/href=|onclick=/)
 assert.deepEqual(JSON.parse(button.match(/data-bind="([^"]+)"/)[1].replaceAll('&quot;','"')),{locate:'phase'})
 assert.match(html,/<h3 id="phase-savings" tabindex="-1">阶段压缩收益（估算）<\/h3>/)
}
const r=report()
const {合计:all,主会话:m,子代理:a}=r
assert.deepEqual([all.已观察,all.未提供,all.记录异常],[12,1,3])
assert.deepEqual([m.未发生,m.已缩短,m.仅存笔记,m.跳过,m.失败],[2,1,1,2,1])
assert.deepEqual([m.缩短件数,m.估算少带Token,m.估算重建Token,m.携带预览请求,m.平均少带Token],
 [4,20000,3000,3,19500])
assert.deepEqual([a.已观察,a.已缩短,a.跳过,a.估算少带Token],[5,4,1,80000])
assert.deepEqual([all.已缩短,all.缩短件数,all.估算少带Token,all.估算重建Token],[5,20,100000,15000])
assert.deepEqual([all.配对.样本,all.配对.未提供缓存,all.配对.跨界,all.配对.缺样],[2,1,1,1])
assert.deepEqual([all.配对.前次输入,all.配对.本次输入,all.配对.前次缓存读取,all.配对.本次缓存读取],
 [148000,112000,137000,71000])
assert.deepEqual([all.配对.前次未命中,all.配对.本次未命中,all.配对.本次输出],[11000,41000,280])
assert.deepEqual([m.估算回本.首次回本,m.估算回本.平均跟踪请求,m.估算回本.跟踪中响应],[1,2,2])
assert.deepEqual([a.估算回本.首次回本,a.估算回本.平均跟踪请求,a.估算回本.缺样响应],[0,null,3])
assert.equal(all.原因.reduce((n,x)=>n+x.次数,0),5)
const cli=app.usage('--date',date,'--native','--requests')
assert.deepEqual(cli.缓存健康.压缩收益,r)
assert.equal(cli.忽略重复,1)
assert.ok(!JSON.stringify(cli).includes(secret),'任意错误文字、聊天或路径不能出现在用量报告')
assert.deepEqual(report({thread:actor.slice(0,12),family:false}).合计,a)
assert.deepEqual(report({thread:main.slice(0,12),family:false}).合计,m)
const html=cache()
shortcut(html,true)
shortcut(app.call('studio_view',{view:'home',state:focus}).html,false)
for(const s of ['阶段压缩收益（估算）','主会话：1 次','子代理：4 次','仅存笔记 1 次','跳过 3 次','失败 1 次',
 '保留近期内容或关键证据','预计节省不足以抵消重建成本','估算回本 1 次','2 组配对','112,000','41,000','输入已包含缓存读取','账单']){
 assert.ok(html.includes(s),'缺少诊断信息：'+s)
}
assert.ok(!html.includes(secret))
assert.ok(html.includes('<td>连续无收益，暂缓重试</td><td>0</td><td>1</td>'),'子代理跳过原因计入了主会话')
assert.ok(html.includes('<dt>主会话</dt><dd>估算回本 1 次</dd>'))
assert.ok(html.includes('<dt>子代理</dt><dd>仍在跟踪</dd>'))
assert.equal(cache({page:2}).split('阶段压缩收益（估算）')[1]?.split('</section>')[0],
 html.split('阶段压缩收益（估算）')[1]?.split('</section>')[0])
revision('off','B07')
assert.equal(cache(),html,'缓存页走完整报表时口径不应改变')
shortcut(cache(),true)
revision('on','B07')
const legacy=report({build:'c19'}).合计
assert.equal(legacy.未提供,1)
assert.equal(legacy.已缩短,null)
assert.equal(legacy.估算少带Token,null)
assert.equal(legacy.配对.前次输入,null)
assert.ok(cache({build:'c19'}).includes('未提供阶段记录'))
const disabled=revision('off','B14')
assert.ok(disabled.items.find(x=>x.id==='B20').enabled,'关闭观察不改写用户的反馈开关')
assert.deepEqual(report(),r,'关闭观察不得清除以前的证据')
assert.ok(cache().includes('观察已关闭，仅显示已有记录'))
assert.ok(!cache({build:'c19'}).includes('阶段压缩收益（估算）'))
for(const value of ['off','on']){
 revision(value,'B07')
 shortcut(cache(),true)
 shortcut(cache({build:'c19'}),false)
}
revision('on','B14')
assert.equal(cache(),html)
const older={from:prior,to:prior}
assert.ok(cache(older).includes('缺少观察样本'))
shortcut(cache(older),true)
app.save([sample(19,{}, {at:at-86400000})],prior)
assert.equal(report(older).合计.未发生,1)
assert.equal(report(older).合计.已缩短,0)
assert.ok(cache(older).includes('未发生新的阶段压缩'))
app.save([
 sample(20,{...applied,...pair,observation:'missing',payback:'reached',paybackStep:2},{at:at-86400000}),
 sample(21,{...applied,...pair,beforeCached:100001},{at:at-86400000}),
 sample(22,{...applied,...pair},{at:at-86400000,incomplete:true}),
 sample(23,{...applied,...pair},{at:at-86400000,route:{endStatus:'interrupted'}})
],prior)
const missing=report(older).合计
assert.equal(missing.配对.缺样,4)
assert.equal(missing.配对.本次缓存读取,null)
assert.equal(missing.估算回本.首次回本,null,'缺少可验证的回本样本，不得显示成零次')
assert.ok(cache(older).includes('缺少可配对样本'))
assert.ok(cache(older).includes('缺样，暂无法判断'))
console.log('B14 阶段收益：去重、主子分组、前后实测、未知缓存、首次回本、旧版缺样、隐私、过滤和独立回退通过。')
