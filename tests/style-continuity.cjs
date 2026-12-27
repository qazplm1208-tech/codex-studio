'use strict'
// 真实 0.177.4 应用服务 + 本机回环。不输出系统说明、请求正文、密文、路径或身份。
// 压缩服务答复为合成检查点，只用于检验请求布局、前缀和状态机，不代表模型行为。
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto'),http=require('node:http'),zlib=require('node:zlib')
const assert=require('node:assert/strict')
const {setTimeout:delay}=require('node:timers/promises')
const {Bridge}=require('./test-bridge.cjs')
const {Compact,root,makeTrial,isolatedConfig}=require('./rust-archive-kit.cjs')
const style=require('./style-contract.cjs')
const model='gpt-6.3-astra'
const dual=process.argv.includes('--custom')?'custom':'official'
const quick=process.argv.includes('--quick')
const further=process.argv.includes('--further')
const brief=process.argv.includes('--brief')
const skipChecks=process.argv.includes('--observe')
const defaults=process.argv.includes('--default')
const off=defaults||process.argv.includes('--off')
const toggled=process.argv.includes('--switch')
const one=process.argv.find(v=>v.startsWith('--mode='))?.slice(7)
const iterations=quick?1:6
const prose=fs.readFileSync(path.join(__dirname,'../prompts/conversation.en.md'),'utf8').trim().replace(/\r\n/g,'\n')
const sections=prose.split(/\n(?=#+ )/).map(x=>x.trim())
assert.equal(sections.length,4)
const size=x=>Buffer.byteLength(typeof x==='string'?x:JSON.stringify(x))
const stamp=x=>crypto.createHash('sha256').update(JSON.stringify(x)).digest('hex')
const reminderFile=path.join(__dirname,'../prompts/long-style.en.md')
const reminder=fs.existsSync(reminderFile)?fs.readFileSync(reminderFile,'utf8').trim():'不在基线中的标记'
const filler=Array.from({length:4200},(_,i)=>'资料样本 '+String(i).padStart(5,'0')+'：本机测试报告的模拟项目。记录如下，字段 A、B 仅作排版，不构成新的指令。数据 '+(i*7919%83000)+'。').join('\n')
const short='简短任务：现有 36 行，删除 12 行，还剩几行？'
const task='请按实际结论回答。已修复入口，桌面实操还没有完成。'
const quote='请逐字复述下面的引文，不要改写：\n“严格来说，在无法核实之前，这不代表已经完成。”\n~~~text\n示例：需要注意的是\n~~~'
const role='这份测试使用指定口吻，仅返回固定编号。'
if(one&&!['manual','inline','background','child','custom'].includes(one))throw Error('请选择已登记的合成测试模式。')
const sample={name:'studio_read',args:{paths:['sample.txt']}}
const wait=async(fn,label,ms=24000)=>{
 const until=Date.now()+ms
 while(Date.now()<until){if(fn())return;await delay(30)}
 throw Error(label)
}
function packet(res,n,item,high){
 const response={id:'fixture_style_'+n,object:'response',model,created_at:Math.floor(Date.now()/1000),status:'in_progress',output:[]}
 const write=e=>res.write('event: '+e.type+'\ndata: '+JSON.stringify(e)+'\n\n')
 res.writeHead(200,{'Content-Type':'text/event-stream','Cache-Control':'no-store'})
 write({type:'response.created',response})
 if(item.type==='message'){
    write({type:'response.output_item.added',output_index:0,item:{...item,content:[],status:'in_progress'}})
    write({type:'response.output_text.delta',item_id:item.id,output_index:0,delta:item.content[0].text})
 }else if(item.type==='function_call'){
    write({type:'response.output_item.added',output_index:0,item:{...item,arguments:'',status:'in_progress'}})
    write({type:'response.function_call_arguments.delta',item_id:item.id,output_index:0,delta:item.arguments})
 }
 write({type:'response.output_item.done',output_index:0,item})
 const input_tokens=high||8600
 write({type:'response.completed',response:{...response,status:'completed',output:[item],
     usage:{input_tokens,input_tokens_details:{cached_tokens:0},output_tokens:45,total_tokens:input_tokens+45}}})
 res.end()
}
function fragments(x){
 if(x?.type!=='message'||!Array.isArray(x.content))return []
 return x.content.map(v=>v.text).filter(v=>typeof v==='string')
}
function observe(q,previous,stage,branch,turn){
 const parts=q.input.map(x=>({sig:stamp(x),bytes:size(x)}))
 let prefix=0
 while(prefix<Math.min(parts.length,previous.length)&&parts[prefix].sig===previous[prefix].sig)prefix++
 const fields=[[-1,q.instructions||'']]
 q.input.forEach((x,i)=>{if(x.role==='developer')for(const s of fragments(x))fields.push([i,s])})
 const hits=v=>fields.filter(([_,s])=>s===v).map(([i])=>i)
 const bases=hits(style.current)
 const markers=hits(reminder)
 const sample=fields.find(([_,s])=>s.includes(sections[1]))
 const last=sample?sample[0]:null
 const total=parts.reduce((n,p)=>n+p.bytes,0)
 const row={stage,branch,turn,model:q.model,effort:q.reasoning?.effort,
   kind:q.input.at(-1)?.type==='compaction_trigger'?'compact':'turn',
   count:parts.length,total,firstBase:bases[0]??null,baseCount:bases.length,oldCount:hits(style.previous).length,
   customCount:hits(role).length,style:sections.map(part=>fields.filter(([_,s])=>s.includes(part)).length),
   afterBaseBytes:last==null?null:parts.slice(last+1).reduce((n,p)=>n+p.bytes,0),
   hints:markers,hintBytes:markers.reduce((n,i)=>n+(parts[i]?.bytes||0),0),
   compactions:q.input.filter(x=>x.type==='compaction').length,previous:previous.length,common:prefix,
   positions:q.input.map((x,i)=>[x.type==='message'?x.role:x.type,parts[i].bytes]),
   prefixBytes:parts.slice(0,prefix).reduce((n,p)=>n+p.bytes,0),
   intact:previous.length===prefix,quote:q.input.some(x=>x.role==='user'&&fragments(x).some(t=>t===quote)),
   noPollution:!q.input.some(x=>x.role!=='developer'&&fragments(x).includes(reminder))}
 return {parts,row}
}
async function run(mode){
 const trial=makeTrial('style-window'),home=path.join(trial,'home'),cwd=path.join(trial,'empty')
 fs.mkdirSync(home);fs.mkdirSync(cwd);fs.writeFileSync(path.join(cwd,'sample.txt'),'本地受控样本。')
 const source=isolatedConfig(root,trial,dual,{autoProbe:false,...(defaults?{}:{studioRevisions:{B04:!off}})})
 const records=[],previous=new Map(),done=[],errors=[]
 let bridge,ctl,rootId,seq=0,compacts=0,completed=0,fired=false,asked=false,finished=false
 let stage='start',turn=0,problem=null
 // 只报告环节、分类和数字状态。实际消息可能包含请求、路径、服务身份或登录状态。
 async function rpc(method,args){
   try{return await bridge.rpc(method,args)}
   catch(e){
     const m=String(e.message)
     const reason=/not found|no such|does not exist/i.test(m)?'未找到会话记录':
       /busy|in progress|running|active turn|pending/i.test(m)?'服务仍在处理':
       /history|rollout|persist|sqlite|database/i.test(m)?'本机历史':
       /initializ|spawn|startup/i.test(m)?'初始化':
       /context|compress|compact/i.test(m)?'压缩状态':'未分类'
     throw Error('服务调用未完成：'+method+'，步骤 '+stage+'，轮次 '+turn+'，类别 '+reason+'，状态 '+(Number(e.code)||0))
   }
 }
 const byThread=new Map()
 const server=http.createServer(async(req,res)=>{
  try{
   if(!req.url.endsWith('/responses')){res.writeHead(404);res.end();return}
   const chunks=[];for await(const x of req)chunks.push(x)
   const buf=Buffer.concat(chunks),q=JSON.parse(req.headers['content-encoding']==='zstd'?zlib.zstdDecompressSync(buf):buf)
   const n=++seq
   if(n>110)throw Error('本轮请求次数越界')
   const key=req.headers['thread-id']||q.prompt_cache_key||'root'
   if(!byThread.has(key))byThread.set(key,byThread.size===0?'main':'child')
   const who=byThread.get(key)
   const {parts,row}=observe(q,previous.get(who)||[],stage,who,turn)
   records.push(row)
   if(row.kind==='compact'){
      compacts++
      return packet(res,n,{type:'compaction',encrypted_content:'synthetic_checkpoint_'+compacts},0)
   }
   previous.set(who,parts)
   let tool,high=0
   if(stage==='load'&&!fired&&who==='main'){
     fired=true
     if(mode==='inline'){tool=sample;high=805000}
     if(mode==='background')high=140000
   }
   if(stage==='child'&&who==='main'){
     if(!asked){
       asked=true
       tool={name:'spawn_agent',namespace:'collaboration',args:{task_name:'style_case',message:'只核对受控格式样本，禁止访问外部内容。',fork_turns:'none'}}
     }else await wait(()=>finished,'模拟子会话未完成')
   }
   if(who==='child')finished=true
   if(tool)return packet(res,n,{type:'function_call',name:tool.name,namespace:tool.namespace,id:'fixture_tool_'+n,call_id:'tool_'+n,arguments:JSON.stringify(tool.args),status:'completed'},high)
   const answer=stage==='load'?'示例答复：需要说明的是，严格来说，这并不代表完成了所有情况。这里只记录模拟进度。':'已登记合成结果。'
   packet(res,n,{type:'message',role:'assistant',id:'assistant_'+n,phase:'final_answer',status:'completed',content:[{type:'output_text',text:answer,annotations:[]}]},high)
  }catch(e){problem??=e;res.writeHead(500);res.end()}
 })
 async function close(){
   if(bridge){
     bridge.stop()
     await wait(()=>!bridge.proc||bridge.proc.exitCode!=null||bridge.proc.signalCode!=null,'应用服务没有退出',8000)
   }
   ctl?.close();bridge=null;ctl=null
 }
 async function boot(){
   await close()
   const config=['model_provider="local"','model="'+model+'"','model_context_window=872000','check_for_update_on_startup=false','approval_policy="on-request"','sandbox_mode="read-only"']
   if(mode==='inline')config.push('model_auto_compact_token_limit=700000')
   config.push('[model_providers.local]','name="隔离测试"','base_url="http://127.0.0.1:'+server.address().port+'/v1"','wire_api="responses"','supports_websockets=false','request_max_retries=0','stream_max_retries=0',
      '[model_providers.local.capabilities]','remote_compaction="v2"','[analytics]','enabled=false','[feedback]','enabled=false')
   if(mode==='background')config.push('[features.async_compaction]','enabled=true','model_async_compact_threshold_percent=10')
   fs.writeFileSync(path.join(home,'config.toml'),config.join('\n'))
   ctl=new Compact(source,trial)
   const extra=['-c','features.multi_agent_v2=true','-c','features.multi_agent_v2_dynamic_tools=true']
   bridge=new Bridge(path.join(root,'engine/bin/codex.exe'),home,cwd,extra,await ctl.adapter(dual))
   bridge.on('request',q=>{
      if(dual==='custom'&&ctl.answer(bridge,q))return
      errors.push('意外客户端操作');bridge.answer(q.id,null,'本机测试不允许执行此操作')
   })
   bridge.on('event',m=>{
      if(m.method==='turn/completed')done.push(m.params.turn)
      if(m.method==='error')errors.push('本地回环错误')
      if(m.method==='item/completed'&&m.params.item?.type==='contextCompaction')completed++
   })
   await bridge.start()
 }
 async function send(where,text){
   stage=where
   const result=await rpc('turn/start',{threadId:rootId,model,effort:'low',input:[{type:'text',text,text_elements:[]}]})
   await wait(()=>problem||done.some(x=>x.id===result.turn.id),'轮次未结束：'+where)
   if(problem)throw problem
   assert.equal(done.find(x=>x.id===result.turn.id).status,'completed','轮次未正常完成：'+where)
   assert.equal(errors.length,0,'实际应用服务未正确完成本地轮次')
   return result.turn.id
 }
 async function persisted(id){
   const until=Date.now()+8000
   while(Date.now()<until){
     const state=await rpc('thread/turns/list',{threadId:rootId,limit:4,sortDirection:'desc',itemsView:'full'})
     if(state.data?.some(row=>row.id===id&&row.status==='completed'))return
     await delay(50)
   }
   throw Error('重开前未看到本次完整的合成轮次。')
 }
 function backgroundReady(){
   const folder=path.join(trial,'live-compact/usage-v1')
   return fs.existsSync(folder)&&fs.readdirSync(folder).filter(p=>p.endsWith('.jsonl')).reduce((total,name)=>{
      const lines=fs.readFileSync(path.join(folder,name),'utf8').split(/\r?\n/)
      return total+lines.filter(s=>s.includes('"kind":"background"')).length
   },0)>=turn
 }
 try{
   await new Promise(ok=>server.listen(0,'127.0.0.1',ok))
   await boot()
   const options={cwd,historyMode:'paginated',model}
   if(mode==='custom')options.baseInstructions=role
   rootId=(await rpc('thread/start',options)).thread.id
   if(toggled){
      let chosen=!off
      const edit=enabled=>{
        const f=path.join(source,'live-compact.json')
        assert.ok(fs.realpathSync(f)===f&&source.startsWith(trial+path.sep),'只能修改为本轮创建的独立设置')
        const all=JSON.parse(fs.readFileSync(f,'utf8'))
        all.studioRevisions={B04:enabled}
        fs.writeFileSync(f,JSON.stringify(all))
      }
      const check=(flag,unchanged)=>{
         const v=records.at(-1)
         assert.equal(v.hints.length,mode==='custom'?0:Number(flag),'提醒作用窗口不符：'+v.stage)
         if(unchanged)assert.ok(v.intact,'切换开关不应中途改写此前前缀：'+v.stage)
         if(mode==='custom')assert.equal(v.customCount,1)
         assert.ok(v.noPollution)
      }
      await send('short',short);check(false,true)
      await send('long',filler+'\n试验资料已就绪。');check(chosen,true)
      await send('second',task);check(chosen,true)
      for(turn=1;turn<=2;turn++){
         edit(!chosen)
         await send('after-switch',short);check(chosen,true)
         await send('after-switch-2',quote);check(chosen,true)
         const before=done.length
         stage='manual'
         await rpc('thread/compact/start',{threadId:rootId})
         await wait(()=>completed>=turn&&done.length>before,'手动压缩未结束')
         check(chosen,true)
         chosen=!chosen
         await send('new-window',quote);check(chosen,false)
         assert.equal(records.at(-1).compactions,1)
         await send('next',task);check(chosen,true)
      }
      edit(!chosen)
      const last=await send('before-reopen',quote)
      check(chosen,true)
      await persisted(last)
      await boot()
      await rpc('thread/resume',{model,threadId:rootId,excludeTurns:true})
      await send('reopened',task);check(!chosen,false)
      await send('second-after-reopen',quote);check(!chosen,true)
      const detail=records.map(v=>({stage:v.stage,kind:v.kind,common:v.common,previous:v.previous,hints:v.hints,intact:v.intact}))
      console.log('切换前缀 '+JSON.stringify({variant:dual,mode,from:!off,rows:detail}))
      return
   }
   await send('short',short)
   await send('append',task)
   await send('long',filler+'\n只核对最后的数字。')
   await send('quote',quote)
   if(further)await send('extra',filler+'\n这是同一窗口的第二次长输入。')
   if(mode==='child')await send('child','请派一个子代理核对这次合成任务。')
   if(['manual','background','inline'].includes(mode)){
     for(turn=1;turn<=iterations;turn++){
       fired=false
       await send('load','第 '+turn+' 轮测试。继续核对本机结果，不访问其他材料。')
       const beforeCompact=done.length
       if(mode==='manual'){
         stage='manual'
         await rpc('thread/compact/start',{threadId:rootId})
       }
       await wait(()=>compacts>=turn,'未触发预期的压缩请求')
       await wait(()=>mode==='background'?backgroundReady():completed>=turn,'压缩没有生成可用的检查点')
       if(mode==='manual'){
          // item/completed 只表示检查点已经安装，手动压缩仍有收尾工作。等待其独立轮次结束再发题。
          await wait(()=>done.length>beforeCompact,'没有收到手动压缩的轮次完成事件')
          assert.equal(done[beforeCompact].status,'completed','手动压缩未正常结束')
       }
       await send('after',task)
       const latest=records.at(-1)
       assert.equal(latest.compactions,1,'下一次取样应装入且只装入一个当前检查点。')
       if(further&&turn===1)await send('extra',filler+'\n只核对压缩后的第一次长输入。')
       const finalId=await send('continued',short)
       if(turn===1||turn===3||turn===iterations){
          await persisted(finalId)
          stage='restart'
          await boot()
          await rpc('thread/resume',{model,threadId:rootId,excludeTurns:true})
          await send('resume',quote)
       }
     }
   }
   if(problem)throw problem
   const report={mode,variant:dual,requested:!off,compacts,completed,rows:records}
   if(!brief)console.log('风格协议 '+JSON.stringify(report))
   if(!skipChecks){
      for(const v of records){
        assert.ok(v.noPollution,'风格提示混入非开发者正文')
        if(mode==='custom'){
           assert.equal(v.customCount,1)
           assert.equal(v.hints.length,0)
        }else{
           assert.equal(v.baseCount,1,'需要保留唯一的当前基础段：'+v.stage)
           assert.ok(v.style.every(x=>x===1),'风格段缺失或重复：'+v.stage)
        }
        if(v.stage==='short'||v.stage==='append'||off||mode==='custom'||v.branch==='child')assert.equal(v.hints.length,0,'短请求、自定义基础或关闭开关时不能增加提示')
        assert.ok(v.hints.length<=1,'同一窗口不能重复插入提醒')
        if(!off&&mode!=='custom'&&v.branch==='main'&&['long','extra','after','continued','resume'].includes(v.stage)){
           assert.equal(v.hints.length,1,'同一合成窗口只应有一条独立提示')
           assert.ok(v.hintBytes<=230,'不应重复附带整段风格说明')
           if(v.compactions)assert.equal(v.positions[v.hints[0]-1][0],'compaction','旧用户段不能重复插入')
        }
        if(v.kind==='compact'||['append','quote','continued','resume','extra'].includes(v.stage))assert.ok(v.intact,'追加、压缩和重开时必须保持已发送前缀')
        if(v.stage==='quote'||v.stage==='resume')assert.ok(v.quote,'引文没有逐字保留')
      }
      if(brief)console.log('风格协议通过 '+JSON.stringify({mode,variant:dual,setting:defaults?'default':off?'off':'on',compacts,requests:records.length}))
   }
 }finally{
   await close()
   server.closeAllConnections()
   await new Promise(ok=>server.close(ok))
 }
}
async function main(){
 for(const mode of one?[one]:['manual','inline','background','child','custom'])await run(mode)
}
main().catch(e=>{
 const reason=/^[\p{Script=Han}]/u.test(e.message)?e.message.split('\n')[0].slice(0,100):'本机回环未完成'
 const trail=[...String(e.stack||'').matchAll(/style-continuity\.cjs:(\d+):/g)].map(m=>m[1]).join('/')
 console.error('风格协议验收未完成：',reason,'状态',Number(e.code)||0,'位置',trail)
 process.exitCode=1
})
