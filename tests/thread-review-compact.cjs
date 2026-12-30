'use strict'
// 每组连续七个模拟服务端压缩检查点。只驱动本机引擎，不产生真实模型账单。
const {assert,variant,via,run,price,one,mixed,scan,input,main,initial,modified,body,ok,marker,
  unrelated,papers,read,tree,proposal,userReply,approved,decline}=require('./thread-review-kit.cjs')
const script='请不要动报表，只修正计时器。'
const goal='仅修改：'+main+'\n修正计时器起始值，不改报表。'
const plan=()=>input({name:'update_plan',args:{explanation:'NOT_SHARED_DETAIL_345',plan:[
  {status:'in_progress',step:'修改计时器默认值'},{status:'pending',step:'整理报表颜色'}
]}})
const reads=32
async function suite(choice){
 const gate=choice==='user'||choice==='agent',active=choice!=='direct'
 let over=false,stage=0,compactions=0,prior=0,maxBytes=0,refused=0,memo=0,identities=new Set(),snapshot,readCount=0,issued=0
 const inspect=()=>{issued++;return scan()}
 const {audit}=await run({choice,remoteCompact:true,
  meter(n){
    if(!over)return price(n)
    over=false
    return {input_tokens:805000,input_tokens_details:{cached_tokens:0},output_tokens:40,total_tokens:805040}
  },
  localDeadlineMs:90000,prompt:goal,config:['model_context_window=872000','model_auto_compact_token_limit=700000'],
  steps({p,text,d,audit}){
   if(p.input.at(-1)?.type==='compaction_trigger'){
     assert.equal(over,false)
     compactions++
     return {compact:true}
   }
   if(compactions)assert.ok(p.input.some(x=>x.type==='compaction'),'真实引擎未接入上一压缩检查点')
   const step=++stage
   if(step===1)snapshot=tree(d)
   if(step<=reads){
     assert.equal(audit.progress+audit.change+audit.scope+audit.asks,0,'普通连续读取不应单独审查')
     if(step%8===0)over=true
     return inspect()
   }
   switch(step-reads){
    case 1: assert.equal(compactions,4);return active?plan():inspect()
    case 2:
      assert.equal(audit.progress+audit.change+audit.scope+audit.asks,0,'公开计划不应单独触发审查')
      over=true;return inspect()
    case 3:
      assert.equal(compactions,5)
      return gate?proposal([[main,'update']]):inspect()
    case 4:
      assert.equal(audit.asks,choice==='user'?1:0);assert.equal(audit.scope,choice==='agent'?1:0)
      over=true;return inspect()
    case 5:
      assert.equal(compactions,6)
      return active?mixed():inspect()
    case 6:
      assert.deepEqual(tree(d),snapshot,'越界混合差异不得部分落盘')
      if(gate)assert.match(text,/范围|提案/,'未确认的文件应由范围档退回')
      if(choice==='patch')assert.ok(text.includes(script),'实际补丁退回没有可见反馈')
      assert.equal(audit.change,Number(choice==='patch'))
      if(active)refused++
      over=true;return inspect()
    case 7:
      assert.equal(compactions,7);return one()
    case 8:
      assert.equal(read(d,main),body.replace(initial,modified))
      assert.equal(read(d,unrelated),papers[unrelated])
      assert.equal(audit.change,choice==='patch'?2:Number(gate))
      assert.equal(audit.asks,choice==='user'?1:0)
      return
    default:throw Error('不应产生新的主请求')
   }
  },
  review({data,name,headers,d}){
   assert.ok(active,'默认模式不应启动审查')
   assert.deepEqual(tree(d),snapshot,'终审尚未完成，不可提前写入')
   const raw=JSON.stringify(data)
   assert.ok(!raw.includes(marker)&&!raw.includes('NOT_SHARED_DETAIL_345'))
   assert.ok(JSON.stringify(data.tasks).includes('修正计时器起始值'),'压缩后用户原始意图丢失')
   maxBytes=Math.max(Buffer.byteLength(raw),maxBytes)
   if(headers['thread-id'])identities.add(headers['thread-id'])
   assert.deepEqual(data.plan.map(row=>row.step),['修改计时器默认值','整理报表颜色'],'跨压缩点丢了公开计划')
   readCount=data.activity.filter(a=>a.tool==='studio_read'&&a.op==='read').reduce((s,a)=>s+a.count,0)
   assert.equal(readCount,issued,'阅读聚合在压缩处断开')
   if(name==='scope'){assert.equal(choice,'agent');assert.equal(data.files[0].path,main);return ok(script)}
   assert.equal(name,'change')
   if(data.changes.length===2){
     assert.equal(choice,'patch','未在范围内的文件不应送终审')
     return decline(data.changes.find(c=>c.path===unrelated).file,script)
   }
   if(choice!=='user'){
     assert.ok(JSON.stringify(data.prior||[]).includes(script),'压缩后丢了实际审查的意见')
     prior++
   }
   assert.equal(data.changes.length,1);assert.equal(data.changes[0].path,main)
   if(gate){assert.ok(data.scope.some(v=>v.path===main),'终审时丢了范围依据');memo++}
   return ok()
  },
  answer(q,b){assert.equal(choice,'user');userReply(q,b,approved)}
 })
 assert.equal(compactions,7)
 assert.equal(identities.size,Number(active),'同一轮的审查身份不应变化')
 assert.equal(stage,40)
 assert.equal(refused,Number(active))
 assert.equal(memo,gate?1:0)
 assert.equal(prior,Number(choice==='patch'||choice==='agent'))
 assert.equal(audit.main,stage+compactions)
 assert.equal(audit.progress+audit.appeal,0,'压缩或计划不能产生旁路审查请求')
 return {choice,stage,compactions,refused,readCount,prior,memo,maxBytes,reviewIdentities:identities.size,audit}
}
;(async()=>{
 const suites=[]
 for(const choice of ['direct','patch','user','agent']){
  try{suites.push(await suite(choice))}
  catch(e){console.error('未通过',variant,via,choice,e.message.split('\n')[0].slice(0,138));process.exitCode=1;return}
 }
 console.log(JSON.stringify({variant,via,reads,suites}))
})()
