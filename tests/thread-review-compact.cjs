'use strict'
// 每组连续七个模拟服务端压缩检查点。只驱动本机引擎，不产生真实模型账单。
const {assert,variant,via,run,price,one,mixed,scan,input,main,initial,modified,body,ok,marker,
  unrelated,papers,read,tree,proposal,userReply,approved}=require('./thread-review-kit.cjs')
const script='请不要动报表，只修正计时器。'
const goal='仅修改：'+main+'\n修正计时器起始值，不改报表。'
const plan=()=>input({name:'update_plan',args:{explanation:'NOT_SHARED_DETAIL_345',plan:[
  {status:'in_progress',step:'修改计时器默认值'},{status:'pending',step:'整理报表颜色'}
]}})
const reads=32
async function suite(choice){
 const gate=choice==='user'||choice==='agent',active=choice!=='direct'
 let over=false,stage=0,compactions=0,prior=0,maxBytes=0,redirected=0,refused=0,memo=0,identities=new Set(),snapshot,readCount=0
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
     return scan()
   }
   switch(step-reads){
    case 1: assert.equal(compactions,4);return active?plan():scan()
    case 2:
      if(active){assert.ok(text.includes(script),'主代理未收到纠偏');redirected++}
      over=true;return scan()
    case 3:
      assert.equal(compactions,5)
      return gate?proposal([[main,'update']]):scan()
    case 4:
      assert.equal(audit.asks,choice==='user'?1:0);assert.equal(audit.scope,choice==='agent'?1:0)
      over=true;return scan()
    case 5:
      assert.equal(compactions,6)
      return mixed()
    case 6:
      assert.deepEqual(tree(d),snapshot,'越界混合差异不得部分落盘')
      assert.ok(text.includes('改动保护')||text.includes('范围'),'未解释拒绝原因')
      assert.equal(audit.change,0)
      refused++
      over=true;return scan()
    case 7:
      assert.equal(compactions,7);return one()
    case 8:
      assert.equal(read(d,main),body.replace(initial,modified))
      assert.equal(read(d,unrelated),papers[unrelated])
      assert.equal(audit.change,active?1:0)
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
   if(name==='progress'&&data.trigger==='plan'){
     readCount=data.activity.filter(a=>a.tool==='studio_read'&&a.op==='read').reduce((s,a)=>s+a.count,0)
     assert.equal(readCount,reads,'阅读聚合在压缩处断开')
     return {decision:'redirect',detail:script,suggestion:''}
   }
   assert.ok(JSON.stringify(data.prior||[]).includes(script),'压缩后丢了原审查纠偏')
   prior++
   if(name==='progress')return {decision:'continue',detail:'',suggestion:''}
   if(name==='scope'){assert.equal(choice,'agent');assert.equal(data.files[0].path,main);return ok()}
   assert.equal(name,'change');assert.equal(data.changes.length,1);assert.equal(data.changes[0].path,main)
   if(gate){assert.ok(data.scope.some(v=>v.path===main),'终审时丢了范围依据');memo++}
   return ok()
  },
  answer(q,b){assert.equal(choice,'user');userReply(q,b,approved)}
 })
 assert.equal(compactions,7)
 assert.equal(identities.size,Number(active),'同一轮的审查身份不应变化')
 assert.equal(stage,40)
 assert.equal(refused,1)
 assert.equal(memo,gate?1:0)
 assert.equal(redirected,active?1:0)
 assert.equal(audit.main,stage+compactions)
 assert.equal(audit.progress,active?2:0,'有效计划、越界各复核一次')
 return {choice,stage,compactions,refused,redirected,readCount,prior,memo,maxBytes,reviewIdentities:identities.size,audit}
}
;(async()=>{
 const suites=[]
 for(const choice of ['direct','patch','user','agent']){
  try{suites.push(await suite(choice))}
  catch(e){console.error('未通过',variant,via,choice,e.message.split('\n')[0].slice(0,138));process.exitCode=1;return}
 }
 console.log(JSON.stringify({variant,via,reads,suites}))
})()
