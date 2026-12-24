'use strict'
const path=require('node:path'),fs=require('node:fs'),http=require('node:http'),assert=require('node:assert/strict'),crypto=require('node:crypto'),zlib=require('node:zlib')
const runtime=process.env.LC_RUN_ROOT,ui=path.join(runtime,'desktop/resources/app'),lib=path.join(ui,'compact')
const {Bridge}=require('./test-bridge.cjs')
const cp=require(path.join(lib,'checkpoint.cjs')),history=require(path.join(lib,'history.cjs'))
const {requestedThread}=require(path.join(ui,'official.cjs'))
const tmp0=path.join(__dirname,'.tmp')
fs.mkdirSync(tmp0,{recursive:true})
const tmp=fs.mkdtempSync(path.join(tmp0,'resume-')),home=path.join(tmp,'home'),cwd=path.join(tmp,'blank'),directory=path.join(tmp,'live-compact')
for(const d of [home,cwd,path.join(home,'sessions')])fs.mkdirSync(d,{recursive:true})
for(const name of ['OPENAI_API_KEY','CODEX_API_KEY','CODEX_ACCESS_TOKEN','GH_TOKEN','GITHUB_TOKEN'])delete process.env[name]
let calls=0,bridge,vault
const host=http.createServer((req,res)=>{if(req.url.endsWith('/responses'))calls++;res.writeHead(404);res.end()})
const now=Date.now(),original=crypto.randomUUID(),sig=history.key('thread',original)
const marker='中断测试-旧线程-已核实',secret='sk-'+'z'.repeat(33)
const record={id:original,tid:sig,cwd,rollout_path:path.join(home,'sessions','rollout-'+original+'.jsonl'),title:'本机练习'}
function line(type,payload){return JSON.stringify({timestamp:new Date(now-5*3600*1000).toISOString(),type,payload})}
const event=(type,d={})=>line('event_msg',{type,...d})
const data=[line('session_meta',{id:original}),event('task_started'),event('item_completed',{item:{type:'UserMessage',content:[{type:'text',text:'本机任务 '+secret}]}}),
 event('plan_update',{plan:[{step:'备份',status:'completed'},{step:'检查',status:'pending'}]}),
 event('item_completed',{item:{type:'FileChange',status:'completed',changes:{'demo.rs':{}}}}),
 event('item_completed',{item:{type:'CommandExecution',command:'cargo test --quiet',status:'completed',exit_code:0}}),
 line('token_usage_record',{thread_id:original,usage:{input_tokens:320000,output_tokens:11}}),
 event('task_complete',{last_agent_message:marker}),
 event('task_started'),event('user_message',{message:'这是尚未完成的新要求'}),event('turn_aborted'),'{'].join('\n')
const compressed=zlib.zstdCompressSync(Buffer.from(data))
fs.writeFileSync(record.rollout_path+'.zst',compressed)
async function go(){
 await new Promise(ok=>host.listen(0,'127.0.0.1',ok))
 fs.writeFileSync(path.join(home,'config.toml'),['model_provider="local"','model="gpt-6.3-astra"','check_for_update_on_startup=false','approval_policy="on-request"','sandbox_mode="read-only"','[model_providers.local]','name="测试"','base_url="http://127.0.0.1:'+host.address().port+'/v1"','wire_api="responses"','supports_websockets=false','[analytics]','enabled=false'].join('\n'))
 vault=cp.store(directory)
 const snapshot=await cp.snapshot(home,record,vault)
 assert.equal(snapshot.state.interrupted,true)
 assert.equal(snapshot.invalid,1)
 assert.equal(cp.recommend(snapshot.state,{},now).suggestLight,true)
 assert.equal(cp.recommend({...snapshot.state,input:100},{},now).suggestLight,false)
 assert.equal(cp.recommend({...snapshot.state,at:now-60000},{},now).suggestLight,false)
 const note=cp.render(snapshot,{confirmed:true})
 const latest=cp.render(snapshot)
 for(const part of ['demo.rs','备份','检查','退出码 0',marker])assert.ok(note.includes(part))
 assert.ok(!note.includes(secret)&&!note.includes('尚未完成的新要求')&&latest.includes('尚未完成的新要求'))
 const locked=vault.get('SELECT body FROM studio_checkpoints WHERE thread=?',sig)
 assert.ok(!Buffer.from(locked.body).includes(Buffer.from(marker)))
 assert.ok((await cp.snapshot(home,{...record,rollout_path:record.rollout_path+'.gone'},vault)).cached)
 vault.close();vault=null
 const opts={root:runtime,home,directory,record,note}
 await assert.rejects(()=>cp.create(opts),/确认/)
 const id=await cp.create({...opts,confirm:true})
 assert.notEqual(id,original);assert.equal(requestedThread(['--studio-thread='+id]),id)
 assert.equal(requestedThread(['--studio-thread=../../不正确']),null)
 bridge=new Bridge(path.join(runtime,'engine/bin/codex.exe'),home,cwd,[])
 bridge.on('request',q=>bridge.answer(q.id,null,'禁止额外操作'))
 await bridge.start()
 const listing=await bridge.rpc('thread/list',{limit:30})
 assert.ok(listing.data.some(v=>v.id===id))
 const list=await bridge.rpc('thread/turns/list',{threadId:id,limit:10,sortDirection:'desc',itemsView:'full'})
 assert.equal(list.data.length,1)
 assert.ok(JSON.stringify(list.data[0]).includes(marker)&&!JSON.stringify(list).includes(secret))
 assert.deepEqual(fs.readFileSync(record.rollout_path+'.zst'),compressed)
 assert.equal(calls,0)
 console.log('本机续接通过：不改原会话，故障前已确认状态可选，笔记加密，重开后会话列表、分页记录均可读；模型调用 0。')
}
go().catch(e=>{console.error('续接验收失败：',e.message.slice(0,152),e.stack.split('\n').find(l=>l.includes('checkpoint-test.cjs'))?.slice(-125));process.exitCode=1}).finally(()=>{vault?.close();bridge?.stop();host.closeAllConnections();host.close()})
