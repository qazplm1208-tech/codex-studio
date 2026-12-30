'use strict'
// 真实服务的主对话走 WebSocket，内部审查单走 HTTP。验证主会话从未接到审查的响应编号或原始结论。
const {assert,variant,via,main,body,initial,modified,third,read,one,run,ok,scan,proposal,userReply,approved}=require('./thread-review-kit.cjs')
const report={variant,via,groups:[],errors:[]}
async function check(choice){
 let last=0,key,delta=0,full=0
 const reviewer=choice!=='direct',scoped=choice==='agent'||choice==='user'
 const calls=scoped?[scan(),proposal([[main,'update']]),one(),one(via,modified,third),scan()]:[scan(),one(),one(via,modified,third),scan()]
 const {audit,d}=await run({choice,usage:true,ws:true,
   answer(q,b){assert.equal(choice,'user');userReply(q,b,approved)},
   review(r){
     assert.ok(r.name==='change'||choice==='agent'&&r.name==='scope','不应产生额外审查请求')
     return ok()
   },
   steps({n,seq,p}){
     assert.equal(p.type,'response.create')
     if(n===1){key=p.prompt_cache_key;assert.ok(key)}
     if(p.prompt_cache_key)assert.equal(p.prompt_cache_key,key)
     if(p.previous_response_id){
       assert.equal(p.previous_response_id,'local_reader_'+last,'错误续接了审查员的响应')
       delta++
     }else full++
     const content=JSON.stringify(p.input)
     assert.ok(!content.includes('STUDIO_CHANGE_REVIEW_V1')&&!content.includes('STUDIO_SCOPE_REVIEW_V1'))
     last=seq
     return calls[n-1]
   }
 })
 assert.equal(read(d,main),body.replace(initial,third))
 assert.equal(audit.change,reviewer?2:0)
 assert.equal(audit.scope,choice==='agent'?1:0)
 assert.equal(audit.asks,choice==='user'?1:0)
 assert.equal(d.ws.connections,1,'内部审查不应造成主对话重连')
 assert.equal(audit.main,calls.length+1)
 assert.equal(delta,calls.length,'主对话应保持原有增量路径')
 report.groups.push({mode:choice,connections:d.ws.connections,delta,full,reviews:audit.change+audit.scope})
}
async function mainTest(){
 for(const choice of ['direct','patch','user','agent']){
   try{await check(choice)}
   catch(e){report.errors.push(choice+'：'+e.message.slice(0,120).replace(/\s+/g,' ')+' '+e.stack.split('\n').filter(l=>l.includes('thread-review-ws.cjs')).slice(0,1).map(x=>x.split(':').slice(-2).join(':')).join(''))}
 }
 console.log('主会话增量与审查 HTTP 分离',JSON.stringify(report))
 if(report.errors.length)process.exitCode=1
}
mainTest().catch(e=>{console.error('增量续接检验失败',e.message.slice(0,156));process.exitCode=1})
