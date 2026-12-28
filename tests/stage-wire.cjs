'use strict'
// 本地模型只回放固定协议。比较同样的工作副本，不把合成 usage 当作真实缓存或账单。
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path')
const {play,output,delay}=require('./read-wire-kit.cjs')
const variant=process.argv.includes('--custom')?'custom':'official'
const code=process.argv.includes('--code')
const ws=process.argv.includes('--ws')
const ask=args=>code?{exec:'text(await tools.live_compact_context('+JSON.stringify(args)+'))'}:{name:'live_compact_context',args}
const summary='本地样本已读；约束：只读；证据：第137行；未通过：空目录；下一步：复核尾部。'
const stage=(remaining='medium',extra={})=>({action:'checkpoint',summary,remaining,...extra})
const listed=p=>JSON.stringify([p.tools,p.input])
const body=v=>typeof v==='string'?v:v.map(item=>item.text||'').join('\n')
const report=p=>{
 const text=output(p).trim(),start=text.indexOf('\n{')
 assert.ok(start>=0,'没有收到归档的结构化回执：'+text.slice(0,138))
 return JSON.parse(text.slice(start+1))
}
const schema={type:'function',name:'read_file',description:'本地合成文件',deferLoading:false,
 inputSchema:{type:'object',properties:{n:{type:'integer'}},required:['n'],additionalProperties:false}}
const pages=hot=>Array.from({length:8},(_,n)=>Array.from({length:n<5||hot?301:15},(_,i)=>
 'pub fn page_'+n+'_line_'+(i+1)+'() -> usize { '+(n*10101+i)+' } // abcdefghijklmnopqrstuvwxyz0123456789').join('\n'))
const source=pages(false)
const prompt='只读本机合成工作量，保留前缀和最新三步。\n'+'0123456789ABCDEF'.repeat(24000)
const extra=['-c','features.multi_agent_v2=true','-c','features.multi_agent_v2_dynamic_tools=true']
const answer=docs=>(q,b)=>{
 if(q.method!=='item/tool/call'||q.params.tool!=='read_file')return false
 return b.answer(q.id,{success:true,contentItems:[{type:'inputText',text:docs[q.params.arguments.n]}]})
}
async function projection(remaining,scenario='normal'){
 const hot=scenario==='hot',guard=scenario==='guard'
 const docs=hot?pages(true):source.slice()
 if(guard){
  // 一份确有未决项，另一份只有相似的程序标识符，不能把整批一同折叠或一同豁免。
  const tagged=(n,label)=>docs[n].split('\n').map((line,i)=>i===136?line+' '+label:line).join('\n')
  docs[0]=tagged(0,'REC_06_051 TODO_ARCHIVE_29: verify base evidence before correction.')
  docs[1]=tagged(1,'TodoListPanel todoCount pending_jobs notFIXME_ARCHIVE')
 }
 const shouldFold=remaining==='long'&&!hot
 const calls=[],frames=[],before=[]
 let original,refs,point,firstBytes,nextBytes,decision,key
 const receipts=await play({variant,prompt,ws,config:['model_context_window=872000','model_auto_compact_token_limit=700000'],
  // 这里只重放 c19 的动态 read_file 固定工件，不把同名第三方工具当作内置读取。
  // B17 默认开启的内置命令全链路另见 stage-economics.cjs。
  prefs:{studioRevisions:{B17:false}},
  dynamicTools:[schema],meter:n=>({input_tokens:90000+n*700,input_tokens_details:{cached_tokens:0},output_tokens:36,total_tokens:90036+n*700}),
  prepare(d){fs.writeFileSync(path.join(d.cwd,'下一步.txt'),'NEXT_STAGE_MARKER',{flag:'wx'})},
  answer(q,b){
   if(q.method==='item/tool/call'&&q.params.tool==='read_file')calls.push(q.params.arguments.n)
   return answer(docs)(q,b)
  }
 },(p,n,d)=>{
  if(ws){
   const bytes=Buffer.byteLength(JSON.stringify(p.input))
   const delta=!!p.previous_response_id
   if(n===1){key=p.prompt_cache_key;assert.ok(key)}
   assert.equal(p.prompt_cache_key,key,'同轮不能更换缓存键')
   const rebuild=n===10&&shouldFold
   if(n>1&&!rebuild){
    assert.equal(p.previous_response_id,'local_reader_'+(n-1),'预期复用紧邻的上一帧：'+n)
    assert.equal(p.input.length,1,'增量帧重新携带了历史：'+n)
    assert.equal(p.input[0].call_id,'readcall_'+(n-1),'增量帧的工具结果归属错误')
    assert.ok(['function_call_output','custom_tool_call_output'].includes(p.input[0].type))
   }else{
    assert.ok(!delta&&p.input.some(x=>x.role==='user'&&x.content.some(c=>c.text?.includes(prompt))),
      '首帧或重建帧缺少完整用户前缀')
    if(rebuild){
     // 历史调用和结果均须保留一份。重发历史与重新执行工具是两件不同的事。
     for(let id=1;id<=8;id++){
      const pair=p.input.filter(x=>x.call_id==='readcall_'+id).map(x=>x.type)
      assert.deepEqual(pair,['function_call','function_call_output'])
     }
    }
   }
   frames.push({delta,bytes})
  }
  if(n===1){
   assert.match(listed(p),/换阶段时随下个工具用 checkpoint/)
   assert.ok(listed(p).includes('remaining')&&listed(p).includes('long'))
  }
  const received=p.input.filter(x=>x.type==='function_call_output'&&/^readcall_[1-8]$/.test(x.call_id)).map(x=>body(x.output))
  if(ws&&n<=9)before.push(...received)
  const results=ws&&n<=9?before:received
  if(n<=8)return {name:'read_file',args:{n:n-1}}
  if(n===9){
   assert.equal(results.length,8)
   assert.ok(results.every((text,i)=>text.includes(docs[i])),'样本在交接前已被其他策略缩写或截断')
   original=results;firstBytes=Buffer.byteLength(JSON.stringify(p))
   if(code){
    // 一个模型动作内完成阶段记录和新工作的阅读，后者不属于上个阶段。
    return {exec:'const mark=await tools.live_compact_context('+JSON.stringify(stage(remaining))+');'+
     'const next=await tools.studio_read({paths:["下一步.txt"]});'+
     'if(!JSON.stringify(next).includes("NEXT_STAGE_MARKER"))throw Error("未读到新工作");text(mark)'}
   }
   return ask(stage(remaining))
  }
  if(n===10){
   point=report(p)
   assert.match(point.id,/^memo:[a-f0-9]{32}$/)
   assert.equal(point.pending,remaining==='long')
   nextBytes=Buffer.byteLength(JSON.stringify(p))
   if(!ws||shouldFold){
    assert.deepEqual(results.slice(-3),original.slice(-3),'最近三步不得折叠')
    assert.ok(p.input.some(x=>x.role==='user'&&x.content.some(c=>c.text?.includes(prompt))),'用户原文被截断')
   }
   refs=results.map((text,i)=>({i,id:text.match(/\[shadow:([^\]]+)\]/)?.[1]})).filter(r=>r.id)
   if(!shouldFold){
    if(!ws)assert.deepEqual(results,original,hot?'重建后缀过长时应放弃折叠':'临近收尾不应重建缓存前缀')
    if(hot)decision=d.ctl.status(d.thread).last.checkpoint
    return ws?ask({action:'notes',target:point.id}):null
   }
   assert.ok(refs.length>0&&(ws||firstBytes-nextBytes>12000),'长上下文的有收益候选没有折叠')
   if(guard){
    assert.ok(results[0]===original[0]&&results[0].includes('TODO_ARCHIVE_29:'),'中段带编号的未决项被折叠')
    assert.ok(refs.some(r=>r.i===1),'普通标识符被误判为未决项')
   }
   for(const {i} of refs)assert.ok(results[i].includes(point.id)&&!results[i].includes(summary),'工作预览只应含回读引用')
   return ask({action:'notes',target:point.id})
  }
  if(n===11){
   const card=report(p).items[0]
   assert.equal(card.summary,summary)
   assert.equal(card.checkpoint,true)
   assert.equal(card.agent,false)
   if(!shouldFold){assert.ok(!card.ids?.length);return null}
   assert.ok(refs.some(r=>card.ids.includes(r.id)),'笔记没有关联原件')
   return ask({action:'read',target:refs[0].id+'#L137-L139'})
  }
  assert.equal(n,12)
  assert.ok(output(p).includes(docs[refs[0].i].split('\n')[136]),'未能回读已折叠的中段')
 })
 assert.deepEqual(calls,[0,1,2,3,4,5,6,7],'旧工具被重做、漏做或顺序改变')
 let trace
 if(ws){
   assert.equal(receipts.ws.connections,1,'同轮意外重新连接')
   const full=frames.flatMap((x,i)=>x.delta?[]:[i+1])
   assert.deepEqual(full,shouldFold?[1,10]:[1])
   trace={full,deltas:frames.length-full.length,reads:calls.length,atStage:frames[9].bytes,next:frames[10].bytes}
 }
 const dir=path.join(receipts.folder,'live-compact/usage-v1')
 const log=fs.readdirSync(dir).filter(x=>x.endsWith('.jsonl')).map(x=>fs.readFileSync(path.join(dir,x),'utf8')).join('\n')
 assert.ok(!log.includes(summary)&&!log.includes('page_0_line_137'),'计量记录不能保存笔记或工具正文')
 const counted=log.split(/\r?\n/).filter(Boolean).map(JSON.parse).map(x=>x.cache?.budget).filter(x=>x?.checkpointCount)
 assert.equal(counted.length,remaining==='long'&&!hot?1:0,'折叠回执丢失或重复计量')
 if(hot){
   const cost=decision
   assert.ok(cost.candidateSaved>=12000&&cost.candidateRewrite>0,'应有足量的旧材料可省，不能以无候选代替成本测试')
   assert.equal(cost.count,0)
   assert.match(cost.reason,/重建/)
   return {remaining,folded:0,candidateSaved:cost.candidateSaved,candidateRewrite:cost.candidateRewrite,trace}
 }
 if(counted.length){
   assert.equal(counted[0].checkpointCount,refs.length)
   assert.ok(counted[0].checkpointSaved>0&&counted[0].checkpointRewrite>=0)
 }
 return ws?{remaining,folded:refs.length,trace}:{remaining,folded:refs.length,firstBytes,nextBytes}
}
async function plan(){
 const steps=[{step:'本机检查',status:'completed'},{step:'复查',status:'in_progress'}]
 const update=(extra={},plan=steps)=>{
  const args={plan,...extra}
  return code?{exec:'const x=await tools.update_plan('+JSON.stringify(args)+');text(x.checkpoint||x)'}:{name:'update_plan',args}
 }
 const plans=[]
 let memo
 const state=await play({variant,extra:['-c','tools.update_plan.enabled=true'],
  started(_,b){b.on('event',e=>{if(e.method==='turn/plan/updated')plans.push(e.params)})}
 },(p,n)=>{
  if(n===1){assert.match(listed(p),/代替单独 checkpoint/);return update()}
  if(n===2){assert.match(output(p),code?/\{\}/:/^Plan updated$/);return update({checkpoint:summary,remaining:'short'})}
  if(n===3){memo=report(p);assert.equal(memo.pending,false);return update({checkpoint:summary.repeat(24)})}
  if(n===4){assert.match(output(p),/阶段笔记未保存/);return update({checkpoint:'尚无完成项'},[steps[1]])}
  if(n===5){assert.match(output(p),/没有已完成/);return ask({action:'notes'})}
  if(n===6){
   const cards=report(p)
   assert.equal(cards.total,1)
   assert.equal(cards.items[0].id,memo.id)
   return ask(stage('long',{target:memo.id,summary:'更正前一项；仍只读。'}))
  }
  if(n===7){assert.equal(report(p).pending,false);return ask(stage('long',{agent:true,turn:'伪造',ids:['伪造']}))}
  if(n===8){assert.ok(!output(p).includes('memo:'));return ask({action:'notes'})}
  assert.equal(n,9)
  assert.equal(report(p).total,1)
 })
 assert.equal(state.received,9)
 assert.equal(plans.length,4,'笔记错误不应阻止有效计划或令事件重复')
 assert.ok(plans.every(x=>!('checkpoint'in x)&&!('remaining'in x)),'不把阶段参数带入原生计划事件')
}
async function gates(){
 for(const prefs of [{studioRevisions:{B11:false}},{midTurn:false},{taskMemory:false},{mode:'classic'}]){
  await play({variant,prefs,extra:['-c','tools.update_plan.enabled=true']},(p,n)=>{
   if(n===1){
    assert.doesNotMatch(listed(p),/换阶段时随下个工具用 checkpoint|代替单独 checkpoint/)
    assert.ok(listed(p).includes('update_plan'))
    return ask(stage('long'))
   }
   assert.match(output(p),/未开启|关闭|未启用/)
  })
 }
 // 使用已经声明过 checkpoint 的窗口。分项回退应阻止新增，但保留原有证据。
 let id
 const state=await play({variant,fixtureBudget:4},(p,n,d)=>{
  if(n===1)return ask(stage('short'))
  if(n===2){
   id=report(p).id
   const file=path.join(d.runtime,'live-compact.json')
   const cfg=JSON.parse(fs.readFileSync(file,'utf8'))
   cfg.studioRevisions={...cfg.studioRevisions,B11:false}
   fs.writeFileSync(file,JSON.stringify(cfg))
   return ask(stage('long',{summary:'关闭后的新笔记不应写入。'}))
  }
  if(n===3){assert.match(output(p),/未开启/);return ask({action:'notes'})}
  const result=report(p)
  assert.equal(result.total,1)
  assert.equal(result.items[0].id,id)
  assert.equal(result.items[0].summary,summary)
 })
 assert.equal(state.received,4)
}
async function child(fork,budget){
 let parent,master=0,worker=0,done=false,own
 const marker='仅根线程的合成材料：AZ_KITE_842'
 const prefs={studioRevisions:{B11:false,B12:budget}}
 await play({variant,extra,prefs,prompt:marker},async(p,n,d,h)=>{
  const branch=h['session-id']||h['thread-id']||p.prompt_cache_key
  if(n===1){parent=branch;assert.ok(parent)}
  const child=branch!==parent||Object.values(h).some(v=>String(v).includes('collab_spawn'))
  if(!child){
   if(++master===1){
    assert.doesNotMatch(listed(p),/换阶段时随下个工具用 checkpoint/)
    return {name:'spawn_agent',namespace:'collaboration',args:{task_name:'isolated',message:'独立合成检查，只读，证据在本线程。',fork_turns:fork}}
   }
   if(master===2){
    for(let i=0;i<220&&!done;i++)await delay(50)
    assert.ok(done,'没有收到隔离子任务的结果')
    return ask({action:'notes'})
   }
   if(master===3)assert.equal(report(p).total,0,'主线程不得自动读入子任务笔记')
   return null
  }
  try{
   if(++worker===1){
    assert.equal(JSON.stringify(p.input).includes(marker),fork==='all','显式继承方式被修改')
    return ask(stage('short',{summary:'子线程自己验证完成。'}))
   }
   if(!budget){assert.match(output(p),/未开启/);done=true;return null}
   if(worker===2){own=report(p).id;return ask(stage('medium',{summary:'字'.repeat(241)}))}
   if(worker===3){assert.ok(!output(p).includes('memo:'));return ask({action:'notes',target:own})}
   const card=report(p).items[0]
   assert.equal(card.agent,true)
   assert.equal(card.checkpoint,true)
   assert.equal(card.summary,'子线程自己验证完成。')
   done=true
   return null
  }catch(e){done=true;throw e}
 })
 assert.ok(master>=3&&worker>=(budget?4:2))
}
// 同一子会话先继承一份长结果，再自己读到相同文本。只允许后者参与子预算。
async function ownership(){
 let parent,master=0,worker=0,done=false,original,ref
 // 只关闭旧动态样例的来源判定，保留 B12 的继承边界与原件断言。
 const prefs={studioRevisions:{B11:false,B12:true,B17:false}}
 const audit=await play({variant,extra,prefs,prompt,answer:answer(source),dynamicTools:[schema],
  config:['model_context_window=872000','model_auto_compact_token_limit=700000'],
  meter:()=>({input_tokens:63000,input_tokens_details:{cached_tokens:0},output_tokens:36,total_tokens:63036})
 },async(p,n,d,h)=>{
  const branch=h['session-id']||h['thread-id']||p.prompt_cache_key
  if(n===1){parent=branch;assert.ok(parent)}
  const child=branch!==parent||Object.values(h).some(v=>String(v).includes('collab_spawn'))
  const first=p.input.find(x=>x.type==='function_call_output'&&x.call_id==='readcall_1')
  if(!child){
   if(++master===1)return {name:'read_file',args:{n:0}}
   if(master===2){
    original=first
    assert.ok(body(first.output).includes(source[0]))
    return {name:'spawn_agent',namespace:'collaboration',args:{task_name:'full',message:'只读验证合成材料。',fork_turns:'all'}}
   }
   if(master===3){
    for(let i=0;i<330&&!done;i++)await delay(50)
    assert.ok(done&&ref,'子代理未返回本线程的折叠编号')
    return ask({action:'read',target:ref+'#L137'})
   }
   if(master===4)assert.match(output(p),/未找到对应原文/,'主线程不应取得子线程归档')
   return null
  }
  try{
   assert.deepEqual(first,original,'子代理改动了继承的父线程输入')
   if(++worker<=8)return {name:'read_file',args:{n:worker-1}}
   if(worker===9)return ask(stage('long'))
   if(worker===10){
    assert.equal(report(p).pending,true)
    const owned=p.input.filter(x=>x.type==='function_call_output'&&x.call_id!=='readcall_1')
    const folded=owned.map(x=>body(x.output)).filter(s=>s.includes('[shadow:checkpoint:'))
    assert.ok(folded.length>0,'子任务在独立预算下未产生有效折叠')
    ref=folded[0].match(/\[shadow:([^\]]+)\]/)[1]
    return ask({action:'read',target:ref+'#L137'})
   }
   assert.ok(output(p).includes('line_137()'),'子线程必须能回读自己的原文')
   done=true
   return null
  }catch(e){done=true;throw e}
 })
 assert.ok(master>=4&&worker>=11)
 const dir=path.join(audit.folder,'live-compact/usage-v1')
 const rows=fs.readdirSync(dir).filter(x=>x.endsWith('.jsonl')).flatMap(x=>
   fs.readFileSync(path.join(dir,x),'utf8').trim().split(/\r?\n/).filter(Boolean).map(JSON.parse))
 const changes=rows.filter(r=>r.cache?.budget?.phase?.state==='projected')
 assert.equal(changes.length,1,'一次子线程缩短只能登记一次')
 assert.equal(changes[0].role,'agent','子线程的缩短被计入了主会话')
 assert.equal(changes[0].cache.budget.phase.count,changes[0].cache.budget.checkpointCount)
 assert.ok(!rows.some(r=>r.role==='main'&&r.cache?.budget?.phase),'主会话关闭 B11 时不能借用子线程的阶段数据')
}
async function run(){
 const folded=await projection('long')
 const hot=await projection('long','hot')
 const guard=await projection('long','guard')
 const short=await projection('short')
 if(ws){console.log('同轮 WebSocket 阶段重建和增量续接通过',JSON.stringify({variant,code,folded,short,hot,guard}));return}
 await plan()
 if(!code){await gates();await child('all',true);await child('none',true);await child('none',false);await ownership()}
 console.log('阶段交接、成本门槛、原文回读和计划附带验证通过',JSON.stringify({variant,code,folded,short,hot,guard}))
}
run().catch(e=>{console.error('阶段交接验证失败',e.message.slice(0,215),e.stack.split('\n').filter(s=>s.includes('stage-wire')).join('\n').slice(0,360));process.exitCode=1})
