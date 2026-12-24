'use strict'
// 在本地回环服务验证显式权限切换。唯一的实际命令只输出固定文本，不触碰用户目录。
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path')
const http=require('node:http'),zlib=require('node:zlib')
const {Bridge}=require('./test-bridge.cjs')
const root=process.env.LC_RUN_ROOT,tmp=path.join(__dirname,'.tmp')
fs.mkdirSync(tmp,{recursive:true})
const test=fs.mkdtempSync(path.join(tmp,'access-')),home=path.join(test,'home'),cwd=path.join(test,'workspace'),archive=path.join(test,'live-compact')
for(const f of [home,cwd,archive])fs.mkdirSync(f,{recursive:true})
for(const k of Object.keys(process.env))if(/^(OPENAI_|CODEX_|GH_TOKEN|GITHUB_TOKEN)/.test(k))delete process.env[k]
const exe=path.join(root,'engine/bin/codex-studio-native.exe')
const sleep=n=>new Promise(ok=>setTimeout(ok,n))
let rpc,count=0,ordinary=false,modelError,done=[],updates=[],calls=0
const logAccess=(tag,r)=>console.log(tag,JSON.stringify([r?.approvalPolicy,r?.approvalsReviewer,(r?.sandbox||r?.sandboxPolicy)?.type]))
const host=http.createServer(async(req,res)=>{
  if(!req.url.endsWith('/responses')){res.writeHead(404);res.end();return}
  try{
    const blocks=[];for await(const part of req)blocks.push(part)
    const buf=Buffer.concat(blocks),request=JSON.parse((req.headers['content-encoding']==='zstd'?zlib.zstdDecompressSync(buf):buf).toString())
    const n=++count
    const write=d=>res.write('event: '+d.type+'\ndata: '+JSON.stringify(d)+'\n\n')
    const response={id:'qa_full_'+n,object:'response',created_at:Math.floor(Date.now()/1000),model:'gpt-6.3-astra',status:'in_progress',output:[]}
    res.writeHead(200,{'Content-Type':'text/event-stream'})
    write({type:'response.created',response})
    let item
    if(n===1){
      const exposed=[...(request.tools||[]),...request.input.filter(v=>v.type==='additional_tools').flatMap(v=>v.tools||[])]
      const f=exposed.find(o=>o.name==='functions')
      const command="Write-Output ('STUDIO-ACCESS-' + (130 + 7))"
      const name=exposed.find(x=>['exec_command','shell_command'].includes(x.name))?.name
      if(name){
        const args=JSON.stringify(name==='exec_command'?{cmd:command}:{command})
        item={type:'function_call',name,id:'fn1',call_id:'local1',status:'in_progress',arguments:''}
        write({type:'response.output_item.added',output_index:0,item})
        write({type:'response.function_call_arguments.delta',item_id:item.id,output_index:0,delta:args})
        item.arguments=args;item.status='completed'
      }else{
        if(!f?.tools?.some(t=>t.name==='exec'))throw Error('没有找到代码模式的本机终端工具。')
        item={type:'custom_tool_call',name:'exec',namespace:'functions',id:'fn1',call_id:'local1',status:'in_progress',input:''}
        write({type:'response.output_item.added',output_index:0,item})
        item.input='text((await tools.exec_command('+JSON.stringify({cmd:command})+')).output)'
        write({type:'response.custom_tool_call_input.delta',item_id:item.id,output_index:0,delta:item.input})
        item.status='completed'
      }
    }else{
      ordinary=request.input.some(r=>['custom_tool_call_output','function_call_output'].includes(r.type)&&r.call_id==='local1'&&JSON.stringify(r.output).includes('STUDIO-ACCESS-137'))
      item={type:'message',role:'assistant',status:'completed',id:'qa_msg',phase:'final_answer',content:[{type:'output_text',text:'普通命令已完成',annotations:[]}]}
    }
    write({type:'response.output_item.done',output_index:0,item})
    write({type:'response.completed',response:{...response,status:'completed',output:[item],usage:{input_tokens:2100,output_tokens:11,total_tokens:2111}}})
  }catch(e){modelError=e.message.slice(0,96)}
  res.end()
})
async function boot(studio){
 if(studio)process.env.CODEX_STUDIO_DESKTOP='1';else delete process.env.CODEX_STUDIO_DESKTOP
 rpc=new Bridge(path.join(root,'engine/bin/codex.exe'),home,cwd,[],{exe,home:archive})
 rpc.on('request',q=>{calls++;rpc.answer(q.id,null,'测试不代替用户批准。')})
 rpc.on('event',m=>{
   if(m.method==='thread/settings/updated')updates.push(m.params.threadSettings)
   if(m.method==='turn/completed')done.push(m.params.turn)
 })
 await rpc.start()
}
async function stop(){
 const p=rpc.proc;rpc.stop()
 for(let i=0;i<90&&p&&p.exitCode===null;i++)await sleep(55)
}
function full(tag,r){
 logAccess(tag,r)
 assert.equal((r.sandbox||r.sandboxPolicy)?.type,'dangerFullAccess')
 assert.equal(r.approvalPolicy,'never')
 assert.equal(r.approvalsReviewer,'user')
}
async function update(threadId,args){
 const n=updates.length
 await rpc.rpc('thread/settings/update',{threadId,...args})
 for(let i=0;i<60&&updates.length<=n;i++)await sleep(50)
 assert.ok(updates.length>n,'应用服务未返回变更后的权限设置')
 return updates.at(-1)
}
async function run(){
 await new Promise(ok=>host.listen(0,'127.0.0.1',ok))
 const cfg=['model_provider="local"','model="gpt-6.3-astra"','approval_policy="on-request"','approvals_reviewer="user"','sandbox_mode="read-only"','check_for_update_on_startup=false',
  '[model_providers.local]','name="本机验收"','base_url="http://127.0.0.1:'+host.address().port+'/v1"','wire_api="responses"','supports_websockets=false',
  '[analytics]','enabled=false'].join('\n')
 fs.writeFileSync(path.join(home,'config.toml'),cfg)
 const explicit={sandbox:'danger-full-access',approvalPolicy:'on-request',approvalsReviewer:'auto_review'}
 const preset={sandboxPolicy:{type:'dangerFullAccess'},approvalPolicy:'on-request',approvalsReviewer:'auto_review'}
 const rest={sandboxPolicy:{type:'readOnly'},approvalPolicy:'on-request',approvalsReviewer:'user'}
 await boot(false)
 const standard=await rpc.rpc('thread/start',{cwd,sandbox:'danger-full-access',approvalPolicy:'on-request',approvalsReviewer:'user'})
 assert.equal(standard.approvalPolicy,'on-request','非 Studio 入口不应受影响')
 await stop();await boot(true)
 const selected=await rpc.rpc('thread/start',{cwd,...explicit})
 full('新建完全访问',selected)
 const threadId=selected.thread.id
 const read=await update(threadId,rest)
 logAccess('退出完全访问',read)
 assert.equal(read.approvalPolicy,'on-request');assert.equal(read.sandboxPolicy.type,'readOnly')
 full('内置完全访问配置',await update(threadId,{permissions:':danger-full-access',approvalPolicy:'on-request',approvalsReviewer:'auto_review'}))
 await update(threadId,rest)
 full('切换完全访问',await update(threadId,preset))
 await update(threadId,rest)
 const pos=updates.length
 const {turn}=await rpc.rpc('turn/start',{threadId,...preset,input:[{type:'text',text:'测试普通输出',text_elements:[]}]})
 for(let i=0;i<260&&!done.some(t=>t.id===turn.id)&&!modelError;i++)await sleep(65)
 if(modelError)throw Error(modelError)
 assert.ok(updates.length>pos,'新轮次没有返回实际的权限预设')
 full('当前轮次完全访问',updates.at(-1))
 assert.equal(done.find(t=>t.id===turn.id)?.status,'completed')
 assert.equal(calls,0,'普通命令不应请求人工或自动审批')
 assert.equal(count,2);assert.equal(ordinary,true,'未得到正常输出')
 await stop();await boot(true)
 const resume=await rpc.rpc('thread/resume',{threadId,...explicit,excludeTurns:true})
 full('恢复旧会话',resume)
 const fork=await rpc.rpc('thread/fork',{threadId,...explicit})
 full('分叉会话',fork)
 // 上游可能在初次启动终端时增加本次试验的项目记录。整份原配置和审批字段必须原样保留。
 const got=fs.readFileSync(path.join(home,'config.toml'),'utf8')
 assert.ok(got.startsWith(cfg))
 if(got!==cfg)assert.match(got.slice(cfg.length).trim(),/^\[projects\.[^\r\n]+\]\s*trust_level\s*=\s*"trusted"$/)
 assert.deepEqual(fs.readdirSync(cwd),[])
 console.log('完全访问预设通过：普通命令默认执行、无审批请求；退出后恢复按需确认，非桌面入口和全局审批配置不变。')
}
run().catch(e=>{console.error('权限验收失败：',e.message.slice(0,173),e.stack.split('\n').find(s=>s.includes('access-test'))?.slice(-88));process.exitCode=1})
 .finally(()=>{rpc?.stop();host.closeAllConnections();host.close()})
