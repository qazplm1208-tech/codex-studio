'use strict'
// 在同一条合成历史上对照原始笔记、页面摘录、关闭后的样式和离线快照，不创建真实会话。
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const {randomUUID}=require('node:crypto')
const {DatabaseSync}=require('node:sqlite')
const {Runtime}=require('./rust-runtime-kit.cjs')
const app=new Runtime('preview')
const id=randomUUID()
const dir=path.join(app.home,'sessions'),file=path.join(dir,id+'.jsonl')
fs.mkdirSync(dir)
const now=Date.now()
const data=[
 {type:'session_meta',payload:{id}},
 ...[
   {type:'task_started'},
   {type:'user_message',message:'复核\r\n| 标题 | 数字 |\n| 示例 | 42 |\nhttps://example.invalid/demo 密码=禁止展示'},
   {type:'task_complete',last_agent_message:'结果如下：\n~~~rust\nlet a = 42;\n~~~\n只当纯文本 <script>提示</script>。'},
   {type:'task_started'},
   {type:'user_message',message:'等待输入\n内容：'+'样'.repeat(850)+'不应返回末尾'},
   {type:'turn_aborted'}
 ].map((payload,i)=>({timestamp:new Date(now+i-10000).toISOString(),type:'event_msg',payload}))
]
const original=data.map(v=>JSON.stringify(v)).join('\n')+'\n'
fs.writeFileSync(file,original,{flag:'wx'})
const db=new DatabaseSync(path.join(app.home,'state_5.sqlite'))
db.exec('CREATE TABLE threads(id TEXT PRIMARY KEY,rollout_path TEXT,source TEXT,created_at INTEGER,updated_at INTEGER,title TEXT,cwd TEXT)')
db.prepare('INSERT INTO threads VALUES (?,?,?,?,?,?,?)').run(id,file,'vscode',0,Math.floor(now/1000),'合成练习',app.root)
db.close()
const thread=app.call('studio_query',{view:'tasks'}).items[0].thread
assert.match(thread,/^[0-9a-f]{12}$/)
const toggle=action=>JSON.parse(app.command(['revision',action,'F02']))
const note=(source,confirmed)=>source.call('studio_query',{view:'preview',thread,confirmed})
const page=(source,confirmed)=>source.call('studio_view',{view:'resume',state:{thread,confirmed}}).html
const extract=html=>html.match(/<pre class="note-body">([\s\S]*?)<\/pre>/)?.[1]
const oldRoot=process.env.STUDIO_C13_ROOT
let old
if(oldRoot){
 const dir=path.join(oldRoot,'desktop/resources/app')
 assert.equal(JSON.parse(fs.readFileSync(path.join(dir,'package.json'),'utf8')).version,'0.177.4-c13')
 const previous=process.env.LC_RUNTIME_EXE
 try{
   process.env.LC_RUNTIME_EXE=path.join(dir,'StudioRuntime.exe')
   old=new Runtime('preview-c13')
   old.env.CODEX_HOME=old.env.CODEX_SQLITE_HOME=app.home
 }finally{
   if(previous)process.env.LC_RUNTIME_EXE=previous;else delete process.env.LC_RUNTIME_EXE
 }
}
for(const confirmed of [false,true]){
 const request=note(app,confirmed)
 assert.equal(request.notePreview,undefined)
 assert.equal(request.noteBytes,Buffer.byteLength(request.note))
 assert.ok(!JSON.stringify(request).includes(id))
 const shown=page(app,confirmed)
 assert.ok(shown.includes('note-layout')&&shown.includes('note-block'))
 assert.ok(shown.includes('&lt;script&gt;提示&lt;/script&gt;'))
 assert.ok(!shown.includes('不应返回末尾')&&!shown.includes('禁止展示')&&!shown.includes('example.invalid'))
 assert.equal(shown.includes('摘录已截短'),!confirmed)
 assert.ok(shown.includes(request.digest),'显示增强不得改变笔记签收摘要。')
 toggle('off')
 const legacy=page(app,confirmed)
 assert.ok(!legacy.includes('note-layout')&&!legacy.includes('摘录已截短'))
 assert.equal(extract(legacy),request.note.replaceAll('<','&lt;').replaceAll('>','&gt;'))
 if(old){
   const prior=note(old,confirmed)
   for(const key of ['note','noteBytes','digest'])assert.equal(prior[key],request[key])
   assert.equal(extract(page(old,confirmed)),extract(legacy),'回退后应逐字恢复原摘录。')
 }
 toggle('on')
 assert.equal(page(app,confirmed),shown)
}
assert.equal(fs.readFileSync(file,'utf8'),original)
fs.renameSync(file,file+'.fixture')
for(const confirmed of [false,true]){
 const cached=note(app,confirmed)
 assert.equal(cached.cached,true)
 const displayed=page(app,confirmed)
 assert.ok(extract(displayed)&&!displayed.includes('note-layout'))
 toggle('off')
 assert.equal(extract(page(app,confirmed)),extract(displayed))
 toggle('on')
}
console.log('F02 预览：当前与上次完整笔记、段落、删节、脱敏、摘要、离线快照和关闭后恢复通过。'+(old?' 已与 c13 逐字对照。':''))
