'use strict'
// 真正等待 75 秒边界，不用缩短产品超时的调试开关。只接收本机进程的新试验请求。
const {assert,variant,main,run,one,body,read,tree,ok,delay,proposal,userReply,disagree}=require('./thread-review-kit.cjs')
const choice=process.argv.includes('--agent')?'agent':'patch'
let sent=0,seen=0,snapshot
async function test(){
 const {d,audit}=await run({choice,localDeadlineMs:105000,steps({n,d,text}){
   if(n===1){snapshot=tree(d);return choice==='agent'?proposal([[main,'update']]):one()}
   if(n===2){
     if(choice==='patch'){seen=performance.now();assert.match(text,/审查|保护/)}
     assert.deepEqual(tree(d),snapshot)
     if(choice==='agent')return one()
     return
   }
   assert.equal(choice,'agent');assert.equal(n,3);assert.deepEqual(tree(d),snapshot)
 },answer(q,b){
   seen=performance.now()
   assert.equal(choice,'agent','实际补丁超时不得改走直接放行')
   assert.ok(q.params.questions[0].question.includes('未自动批准'))
   userReply(q,b,disagree)
 },async review(ctx){
    if(ctx.name==='progress')return {decision:'continue',detail:'',suggestion:''}
    assert.equal(ctx.name,choice==='agent'?'scope':'change')
    assert.equal(sent,0,'超时不应自动重复发送审查请求')
    sent=performance.now()
    await delay(77000)
    return ok()
 }})
 assert.ok(sent>0&&seen>sent)
 assert.ok(seen-sent>=73000&&seen-sent<99000,'没有在真实审查超时区间结束：'+Math.round(seen-sent))
 assert.equal(audit.change,choice==='agent'?0:1)
 assert.equal(audit.scope,choice==='agent'?1:0)
 assert.equal(audit.asks,choice==='agent'?1:0)
 assert.equal(read(d,main),body)
 console.log('审查超时保持原件',JSON.stringify({variant,choice,elapsedMs:Math.round(seen-sent),audit}))
}
test().catch(e=>{console.error('审查超时边界未过',e.message.slice(0,155));process.exitCode=1})
