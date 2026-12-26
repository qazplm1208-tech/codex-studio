'use strict'
require('node:fs').mkdirSync(require('node:path').join(__dirname,'.tmp'),{recursive:true})
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict'),crypto=require('node:crypto'),http=require('node:http'),zlib=require('node:zlib')
const {Bridge}=require('./test-bridge.cjs')
const style=require('./style-contract.cjs')
const root=path.resolve(process.env.LC_RUN_ROOT||path.resolve(__dirname,'../dist/Codex-0.177.4'))
const {Compact}=require('./rust-archive-kit.cjs')
const trial=fs.mkdtempSync(path.join(__dirname,'.tmp/demand-')),home=path.join(trial,'home'),cwd=path.join(trial,'cwd')
const name='studio-local-demo',sk=path.join(home,'skills',name,'SKILL.md')
fs.mkdirSync(path.dirname(sk),{recursive:true});fs.mkdirSync(cwd)
const marker='STUDIO_TEXT_'+crypto.randomUUID(),header='---\nname: '+name+'\ndescription: 只供本机验证目录和正文按选择加载\n---\n\n'
const body=marker+'\n'+Array.from({length:132},(_,i)=>'第 '+(i+1)+' 条是演示占位文字，仅供离线检查。').join('\n')
fs.writeFileSync(sk,header+body)
const measurements=[],done=[],problems=[]
let bridge,ctl,tid
const server=http.createServer(async(req,res)=>{
 try{
   const chunks=[];for await(const c of req)chunks.push(c)
   if(!req.url.endsWith('/responses')){res.writeHead(404);res.end();return}
   const bytes=Buffer.concat(chunks),p=JSON.parse(req.headers['content-encoding']==='zstd'?zlib.zstdDecompressSync(bytes):bytes)
   const n=measurements.length+1
   const txt=JSON.stringify(p.input)
   const types=(p.input||[]).filter(i=>i.type==='message').flatMap(i=>i.content.map(c=>c.text||''))
   style.checkInput(p.input)
   const fields={n,directory:txt.includes(name),active:txt.includes(marker),count:txt.split(marker).length-1,complete:types.some(t=>t.includes(body)),help:txt.includes('详细用法见 help'),fullHelp:txt.includes('长行按 nextOffset'),base:types.includes(style.current),role:types.filter(t=>t.includes(marker)).length}
   console.log('按需验证',JSON.stringify(fields))
   measurements.push(fields)
   const response={id:'local_skill_'+n,object:'response',model:'gpt-6.3-astra',created_at:Math.floor(Date.now()/1000),status:'in_progress',output:[]}
   const item={type:'message',role:'assistant',id:'msg_'+n,content:[],status:'in_progress',phase:'final_answer'}
   const put=e=>res.write('event: '+e.type+'\ndata: '+JSON.stringify(e)+'\n\n')
   res.writeHead(200,{'Content-Type':'text/event-stream','Cache-Control':'no-cache'})
   put({type:'response.created',response});put({type:'response.output_item.added',output_index:0,item})
   item.content=[{type:'output_text',text:'校验完成。',annotations:[]}];item.status='completed'
   put({type:'response.output_item.done',output_index:0,item})
   put({type:'response.completed',response:{...response,status:'completed',output:[item],usage:{input_tokens:1800,input_tokens_details:{cached_tokens:1500},output_tokens:20,total_tokens:1820}}})
   res.end()
 }catch(e){problems.push(e.message);res.writeHead(500);res.end()}
})
const sleep=t=>new Promise(r=>setTimeout(r,t))
async function run(){
 await new Promise(ok=>server.listen(0,'127.0.0.1',ok))
 fs.writeFileSync(path.join(home,'config.toml'),['model_provider="local"','model="gpt-6.3-astra"','check_for_update_on_startup=false','sandbox_mode="read-only"','approval_policy="on-request"','[model_providers.local]','name="模拟"','base_url="http://127.0.0.1:'+server.address().port+'/v1"','wire_api="responses"','supports_websockets=false','request_max_retries=0','stream_max_retries=0','[analytics]','enabled=false'].join('\n'))
 ctl=new Compact(root,trial,()=>{})
 const adapter=await ctl.adapter(process.argv.includes('--custom')?'custom':'official')
 assert.ok(adapter)
 bridge=new Bridge(path.join(root,'engine/bin/codex.exe'),home,cwd,[],adapter)
 bridge.on('request',q=>bridge.answer(q.id,null,'验证时不执行任何工具'))
 bridge.on('event',m=>{if(m.method==='error')problems.push(m.params.error?.message?.slice(0,100));if(m.method==='turn/completed')done.push(m.params.turn)})
 await bridge.start()
 for(const stage of ['normal','selected','fresh']){
    if(stage!=='selected')tid=(await bridge.rpc('thread/start',{cwd,historyMode:'paginated'})).thread.id
    const input=[{type:'text',text:'本机的第 '+stage+' 条测试',text_elements:[]}]
    if(stage==='selected')input.push({type:'skill',name,path:sk})
    const res=await bridge.rpc('turn/start',{threadId:tid,input,effort:'ultra'})
    for(let i=0;i<210&&!done.some(t=>t.id===res.turn.id);i++)await sleep(75)
    assert.ok(done.find(t=>t.id===res.turn.id)?.status==='completed','本地试验没有完成 '+problems.join('，').slice(0,125))
 }
 assert.deepEqual(measurements.map(x=>x.count),[0,1,0])
 assert.ok(measurements[0].directory&&measurements[1].complete&&!measurements.some(x=>x.fullHelp))
 assert.ok(measurements.every(x=>x.base))
 console.log('技能目录可见，选中时正文完整出现一次，新会话不继承。正文 UTF-8 字节',Buffer.byteLength(body))
}
run().catch(e=>{console.error('测试失败',e.message.slice(0,128),problems.slice(-2));process.exitCode=1}).finally(()=>{bridge?.stop();ctl?.close();server.closeAllConnections();server.close()})
