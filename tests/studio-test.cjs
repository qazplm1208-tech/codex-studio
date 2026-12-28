'use strict'
// 从空目录启动真实 Rust 服务。测试输入全部为合成数据，不向正式安装、账户或服务器发请求。
const {Runtime}=require('./rust-runtime-kit.cjs')
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path')
const crypto=require('node:crypto'),vm=require('node:vm')
const {DatabaseSync}=require('node:sqlite')
const lab=new Runtime('ui',{usageRetentionDays:18,keepRounds:9,unknown:{keep:true},autoProbe:false})
const init=lab.rpc('initialize',{protocolVersion:'2025-06-18'}),discovery=lab.rpc('server/discover')
assert.equal(init.protocolVersion,'2025-06-18')
assert.deepEqual(init.capabilities.experimental['openai/settings'],discovery.capabilities.extensions['openai/settings'])
const tools=lab.rpc('tools/list').tools,uri=lab.rpc('resources/list').resources[0].uri
assert.ok(tools.length>=22)
for(const tool of tools)assert.deepEqual(tool._meta.ui.visibility,['app'])
assert.equal(tools.find(x=>x.name==='studio_home')._meta.ui.resourceUri,uri)
const resource=lab.rpc('resources/read',{uri}).contents[0],html=resource.text
assert.deepEqual(resource._meta.ui.csp,{connectDomains:[],resourceDomains:[]})
const js=html.match(/<script>([\s\S]*?)<\/script>/)[1]
assert.ok(html.includes('sha256-'+crypto.createHash('sha256').update(js).digest('base64')))
new vm.Script(js)
assert.throws(()=>lab.rpc('resources/read',{uri:'file:///nonexistent'}))
assert.throws(()=>lab.rpc('unknown'))
const before=lab.settings()
assert.equal(before.usageRetentionDays,18);assert.equal(before.incrementalDiff,true)
for(const option of ['quietComputer','backgroundWeb','backgroundControls','taskMemory','earlyPreview','snapshotDelta','scopedAgents'])assert.equal(before[option],true,option)
assert.equal(before.backgroundIdleMinutes,5)
const view=()=>lab.call('studio_view',{view:'computer',state:{}}).html
assert.ok(view().includes('暂无选窗请求'))
assert.throws(()=>lab.call('studio_bind',{code:'00000000',target:'0'.repeat(64),interact:false,accept:true}))
assert.throws(()=>lab.call('studio_halt',{mode:'pause',accept:false}))
assert.throws(()=>lab.settings({backgroundIdleMinutes:0}))
lab.call('studio_halt',{mode:'pause',accept:true})
assert.ok(view().includes('恢复后台操作'))
lab.call('studio_halt',{mode:'resume',accept:true})
assert.ok(view().includes('暂停后台操作'))
const after=lab.settings({autoBackup:false,backupRetention:5,resumeIdleMinutes:55})
assert.equal(after.autoBackup,false);assert.equal(after.resumeIdleMinutes,55);assert.equal(after.backupRetention,5)
for(const set of [{},{autoProbe:'false'},{usageStats:1},{quotaFloor:300},{backupRetention:-1},{keepRounds:0},
  {mode:'off'},{usageRetentionDays:1.25},{probeModel:'file://invalid'},JSON.parse('{"__proto__":true}')])assert.throws(()=>lab.settings(set))
const actual=JSON.parse(fs.readFileSync(lab.prefs,'utf8'))
assert.equal(actual.keepRounds,9);assert.deepEqual(actual.unknown,{keep:true})
assert.equal(lab.call('studio_query',{view:'tasks'}).size,0)
for(const a of [{period:'custom',from:'2026-11-01',to:'2026-01-01'},{thread:'../../文件'},{view:'status',file:'../../'},
                 {period:'custom',from:'2025-01-01',to:'2026-01-01'}])assert.throws(()=>lab.query(a))
for(const [name,args] of [['studio_export',{backup:'../',accept:true}],['studio_rollback',{version:'0.177.4-c1',accept:false}],
 ['studio_clear_index',{accept:false}],['studio_check',{url:'file:///invalid'}],['studio_release_page',{url:'https://example.invalid'}],
 ['studio_probe_once',{accept:false}],['studio_view',{view:'updates',state:{path:{}}}],['studio_view',{view:'unlisted'}]])assert.throws(()=>lab.call(name,args))
const db=new DatabaseSync(path.join(lab.home,'state_5.sqlite')),id=crypto.randomUUID()
db.exec('CREATE TABLE threads(id TEXT PRIMARY KEY, rollout_path TEXT,source TEXT,created_at INTEGER,updated_at INTEGER,title TEXT,cwd TEXT)')
db.prepare('INSERT INTO threads VALUES (?,?,?,?,?,?,?)').run(id,path.join(lab.home,'sessions',id+'.jsonl'),'vscode',0,0,'验收 <script>44</script> & 引号 "单独"',lab.root)
db.close()
for(const [view,title]of Object.entries({home:'用量统计',cache:'缓存诊断',routes:'路由检测',resume:'接续任务',computer:'电脑操作',swarm:'蜂群协作',performance:'桌面性能',settings:'Studio 设置',updates:'更新和备份'})){
 const p=lab.call('studio_view',{view,state:{}})
 assert.ok(p.html.includes('<h1>'+title+'</h1>')&&!p.html.includes('暂时无法显示'),title)
 assert.ok(p.nav.includes('缓存诊断')&&p.actions.includes('Studio 设置'))
 if(view==='resume'){
   assert.ok(!p.html.includes('<script>')&&p.html.includes('&lt;script&gt;44&lt;/script&gt;'))
   assert.ok(!p.html.includes(id))
 }
 if(view==='settings')assert.equal((p.html.match(/class="row"/g)||[]).length,41)
}
const payload=Array.from({length:6},(_,i)=>({method:'tools/call',params:{name:'studio_query',arguments:{view:'usage'},_meta:{progressToken:i}}}))
const replies=lab.requests([...payload,{method:'ping'},{method:'tools/call',params:{name:'studio_settings_read'}}])
assert.ok(replies.slice(0,6).every(v=>v.总计.请求===0))
assert.equal(replies.at(-1).values.autoProbe,false)
const frame=JSON.stringify({method:'ping',id:'hello',jsonrpc:'2.0'})
const oversize=lab.command(['mcp'],'x'.repeat(82000)+'\n'+frame+'\n')
assert.equal(JSON.parse(oversize).id,'hello')
console.log('真实 MCP 通过：双协议、应用专用工具、设置校验、七页、转义、安全确认、并发与管道边界。')
