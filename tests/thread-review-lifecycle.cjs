'use strict'
// 即使程序内部已轮到审查模型，也必须响应停止、换档和并行任务；不创建真实付费会话。
const {assert,variant,via,run,one,scan,main,initial,modified,third,body,userTask,unrelated,
  read,tree,mode,ok,proposal,userReply,approved,delay,model,patch,change,block}=require('./thread-review-kit.cjs')
const report={variant,via,ok:0,issues:[]}
const again='请把上一次的数字加一。'
async function scenario(label,test){
 try{await test();report.ok++}catch(e){
   report.issues.push(label+'：'+e.message.split('\n')[0].slice(0,144)+' '+e.stack.split('\n').filter(l=>l.includes('thread-review-lifecycle.cjs')).slice(0,1).map(l=>l.split(':').slice(-2).join(':')).join(''))
 }
}
async function cancel(choice){
 let id,stopping,initialTree
 const stop=(b,d)=>{
   assert.ok(id,'没有真实轮次可取消')
   stopping=b.rpc('turn/interrupt',{threadId:d.thread,turnId:id})
   return stopping
 }
 const {d,audit}=await run({choice,interrupt:true,
   started(t,b,d){initialTree=tree(d);b.on('event',e=>{if(e.method==='turn/started')id=e.params.turn.id})},
   answer(q,b,d){assert.equal(choice,'user');void stop(b,d)},
   steps({n}){assert.equal(n,1);return choice==='patch'?one():proposal([[main,'update']])},
   async review(r){
     assert.equal(r.name,choice==='patch'?'change':'scope')
     await stop(r.bridge,r.d)
     return ok()
   }
 })
 assert.ok(stopping)
 await stopping
 assert.equal(audit.asks,choice==='user'?1:0)
 assert.equal(audit.change,choice==='patch'?1:0)
 assert.equal(audit.scope,choice==='agent'?1:0)
 assert.deepEqual(tree(d),initialTree,'取消后仍执行了补丁')
}
async function stopAfterReview(){
 let second=false,failed
 const summary=[]
 const {audit,d}=await run({steps({n,text}){
  if(n===1)return one()
  if(n===2){assert.ok(!text.includes('改动保护'));return}
  if(n===3)return one(via,modified,third)
  assert.equal(n,4)
  assert.ok(!text.includes('改动保护'))
 },review(r){
   try{
      assert.equal(r.name,'change')
      assert.ok(r.data.tasks.some(s=>s.includes(second?again:userTask)))
      if(second)assert.ok(!JSON.stringify(r.data).includes('前序建议只属上一轮'),'上一轮审查意见不能作新授权')
      summary.push({turn:second,n:r.data.changes.length})
      return ok(second?'':'前序建议只属上一轮')
   }catch(e){failed=e;throw e}
 },async afterTurn(d,b){
   const before=d.events.length
   second=true
   await b.rpc('turn/start',{threadId:d.thread,model,effort:'medium',input:[{type:'text',text:again,text_elements:[]}]})
   for(let i=0;!failed&&d.events.length===before&&i<450;i++)await delay(30)
   if(failed)throw failed
   assert.deepEqual(d.events.at(-1),[d.thread,'completed'])
   assert.equal(d.events.length,before+1)
 }})
 assert.deepEqual(summary,[{turn:false,n:1},{turn:true,n:1}])
 assert.equal(audit.change,2)
 assert.equal(read(d,main),body.replace(initial,third))
}
async function switchInTurn(){
 const {audit,d}=await run({choice:'direct',review(r){
  if(r.name==='progress')return {decision:'continue',detail:'',suggestion:''}
  assert.equal(r.name,'change')
  return ok()
 },steps({n,text,d}){
  if(n===1)return scan()
  if(n===2){mode(d,'patch');return one()}
  if(n===3){assert.ok(!text.includes('改动保护'));mode(d,'direct');return one(via,modified,third)}
  assert.equal(n,4)
 }})
 assert.equal(audit.change,1)
 assert.equal(read(d,main),body.replace(initial,third))
}
async function correction(){
 let turn
 const {d,audit}=await run({started(_,b){b.on('event',e=>{if(e.method==='turn/started')turn=e.params.turn.id})},
  steps({n,d,text}){
    if(n===1)return one()
    assert.equal(n,2)
    assert.equal(read(d,main),body,'新限制已被接收，旧任务不应再写入')
  },
  async review({bridge,d,name}){
    if(name==='progress')return {decision:'continue',detail:'',suggestion:''}
    assert.equal(name,'change')
    await bridge.rpc('turn/steer',{threadId:d.thread,expectedTurnId:turn,
      input:[{type:'text',text:'先只读，不要改代码。',text_elements:[]}]})
    return ok()
  }
 })
 assert.equal(audit.change,1)
 assert.equal(read(d,main),body)
}
async function sharedRoot(){
 const extra=['-c','features.multi_agent_v2=true','-c','features.multi_agent_v2_dynamic_tools=true']
 const sides=new Map()
 let done=false,childError
 const {d,audit}=await run({choice:'user',extra,
   steps:async({p,text,d,headers})=>{
      try{
       const id=headers['thread-id']||p.prompt_cache_key
       assert.ok(id)
       if(!sides.has(id))sides.set(id,{index:sides.size,n:0})
       const state=sides.get(id),step=++state.n
       if(state.index===0){
         if(step===1)return proposal([[main,'update']])
         if(step===2)return {name:'spawn_agent',namespace:'collaboration',args:{task_name:'safe',fork_turns:'none',
           message:'合成样本：请只处理已获准的项目。'}}
         if(step===3){
           for(let i=0;!childError&&!done&&i<700;i++)await delay(30)
           if(childError)throw childError
           assert.ok(done,'子代理没有完成边界测试：'+text.slice(0,80));return
         }
       }else if(state.index===1){
         if(step===1)return proposal([[unrelated,'update']])
         if(step===2)return patch(block(change(unrelated,'const LIMIT: u8 = 7;','const LIMIT: u8 = 8;')),via)
         if(step===3){
           assert.equal(read(d,unrelated),'const LIMIT: u8 = 7;\n')
           return one()
         }
         if(step===4){
           assert.equal(read(d,main),body.replace(initial,modified),'已授权的子代理未完成必要改动：'+text.slice(0,95))
           done=true;return
         }
       }
       throw Error('派生数量或调用顺序异常')
      }catch(e){childError=e;throw e}
   },
   answer(q,b,d){
     assert.equal(q.params.threadId,d.thread,'不允许由子代理发起授权提案')
     userReply(q,b,approved)
   },
   review(r){
     if(r.name==='progress')return {decision:'continue',detail:'',suggestion:''}
     assert.equal(r.name,'change')
     assert.ok(r.data.tasks.some(s=>s.includes(userTask)))
     assert.ok(!JSON.stringify(r.data.tasks).includes('合成样本：请只处理'))
     return ok()
   }
 })
 assert.equal(audit.asks,1)
 assert.equal(audit.change,1)
 assert.equal(sides.size,2)
 assert.ok(done)
}
async function mainTest(){
 for(const k of ['patch','user','agent'])await scenario(k+' 中途取消',()=>cancel(k))
 await scenario('跨轮重建',stopAfterReview)
 await scenario('同轮开关',switchInTurn)
 await scenario('审查时插入用户收窄',correction)
 await scenario('派生继承但无权替用户同意',sharedRoot)
 console.log('审查生命周期',JSON.stringify({...report,issues:report.issues.length}))
 report.issues.forEach(m=>console.error(m))
 if(report.issues.length)process.exitCode=1
}
mainTest().catch(e=>{console.error('审查生命周期未通过',e.message.slice(0,133));process.exitCode=1})
