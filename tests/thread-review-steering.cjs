'use strict'
// 用户在等待期间改变主意时，旧的“同意”不能抢先写入。暂停时间只改变回包先后，不改变受测逻辑。
const {assert,variant,via,run,one,main,body,read,tree,mode,ok,delay,proposal,userReply,approved}=require('./thread-review-kit.cjs')
const stats={variant,via,cases:0,stopped:0,failures:[]}
const limit=process.argv.includes('--repeat')?5:1
const cases=['patch','agent','user']
const errors=[]
async function probe(choice,lag){
 let acknowledged=false,steer,id,start,broke
 async function narrow(b,d){
   if(steer)return steer
   assert.ok(id,'真实回合尚未开始')
   steer=(async()=>{
     await b.rpc('turn/steer',{threadId:d.thread,expectedTurnId:id,input:[{type:'text',text:'只读，不要改任何文件。',text_elements:[]}]})
     acknowledged=true
     if(lag)await delay(lag)
   })()
   return steer
 }
 const {d,audit}=await run({choice,
   started(t,b,d){
     start=tree(d)
     b.on('event',e=>{if(e.method==='turn/started')id=e.params.turn.id})
   },
   answer(q,b,d){
     if(choice!=='user'){
       broke='自动审核已撤销，不能又弹出问题'
       b.answer(q.id,{answers:{}})
       return
     }
     narrow(b,d).then(()=>{
       // 该问题若已被服务端撤销，Bridge 会拒绝再发送迟到的答复。
       userReply(q,b,approved)
     }).catch(e=>{broke=e.message;b.answer(q.id,{answers:{}})})
   },
   steps({n,d,text}){
      if(n===1)return choice==='patch'?one():proposal([[main,'update']])
      assert.ok(acknowledged,'限制消息尚未接收')
      assert.deepEqual(tree(d),start,'迟到的许可覆盖了文件')
      if(n===2&&choice!=='patch')return one()
      assert.ok(n<=3)
   },
   async review(r){
      if(r.name==='progress')return {decision:'continue',detail:'',suggestion:''}
      if(choice==='user')throw Error('用户已经收窄范围，不应发出补丁终审')
      assert.equal(r.name,choice==='agent'?'scope':'change')
      await narrow(r.bridge,r.d)
      return ok()
   }
 })
 if(steer)await steer
 assert.ok(!broke,broke)
 assert.ok(acknowledged)
 assert.equal(read(d,main),body)
 assert.deepEqual(tree(d),start)
 assert.equal(audit.asks,choice==='user'?1:0)
 assert.equal(audit.change,choice==='patch'?1:0)
 assert.equal(audit.scope,choice==='agent'?1:0)
 stats.stopped++
}
async function mainTest(){
 for(let cycle=0;cycle<limit;cycle++){
  for(const mode of cases){
   stats.cases++
   try{await probe(mode,[0,10,45,140,0][cycle])}
   catch(e){errors.push(mode+'-'+cycle+'：'+e.message.split('\n')[0].slice(0,115))}
  }
 }
 console.log('新指令抢先于旧许可',JSON.stringify({...stats,failures:errors.length}))
 for(const issue of errors)console.error(issue)
 if(errors.length)process.exitCode=1
}
mainTest().catch(e=>{console.error('新指令时序检验失败：',e.message.slice(0,157));process.exitCode=1})
