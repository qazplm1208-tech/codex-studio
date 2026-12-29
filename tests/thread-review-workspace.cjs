'use strict'
const {assert,variant,via,run,one,main,initial,modified,body,read,tree,add,block,patch,ok,proposal,userReply,approved,disagree}=require('./thread-review-kit.cjs')
const out={variant,via,cases:0,pass:0,blocked:0,failures:[]}
const restricted=process.argv.includes('--unelevated')
async function sample({noRepo,choice,create,refuse=false,approval='on-request'}){
 const target=create?'scope-check.txt':main
 const verdict=refuse?disagree:approved
 const id=[noRepo?'plain':'git',choice,create?'add':'update',approval,refuse?'decline':'allow'].join('-')
 let snapshot,receipt
 const std={sandbox:'workspace-write',approvalPolicy:approval,approvalsReviewer:'user'}
 const extra=variant==='custom'?['-c','features.prefer_mxc=true']:[]
 try{
 const {audit,d}=await run({choice,threadSettings:std,extra,noRepo,config:restricted?['[windows]','sandbox="unelevated"']:[],
  prompt:'请只更新目标计数和一份必要测试。',
  started(r,b,d){assert.equal(r.sandbox.type,'workspaceWrite');snapshot=tree(d)},
  steps({n,d,text}){
    if(n===1&&choice==='user')return proposal([[target,create?'add':'update']])
    if(n===(choice==='user'?2:1))return create?patch(block(add(target,'count=29')),via):one()
    receipt=text
  },
  answer(q,b){userReply(q,b,verdict)},
  review(r){
    if(r.name==='progress')return {decision:'continue',detail:'',suggestion:''}
    assert.equal(r.name,'change')
    assert.ok(!refuse)
    assert.equal(r.data.changes[0].path,target)
    return ok()
  }
 })
 if(refuse){assert.deepEqual(tree(d),snapshot);out.blocked++}
 else{
   assert.ok(tree(d)[target]!==snapshot[target],'没有写入：'+(receipt||'无回执').slice(0,160))
   assert.equal(read(d,target),create?'count=29\n':body.replace(initial,modified))
   out.pass++
 }
 assert.equal(audit.change,choice==='direct'||refuse?0:1)
 assert.equal(audit.asks,choice==='user'?1:0)
 out.cases++
 }catch(e){out.failures.push(id+': '+e.message.replace(/\s+/g,' ').slice(0,164))}
}
async function mainTest(){
 for(const choice of ['user','patch','direct']){
  for(const noRepo of [true,false])for(const create of [true,false])await sample({choice,noRepo,create})
 }
 await sample({choice:'user',noRepo:true,create:true,refuse:true})
 await sample({choice:'user',noRepo:true,create:true,approval:'never'})
 console.log('工作区访问的真实审查',JSON.stringify({...out,failures:out.failures.length}))
 for(const line of out.failures)console.error(line)
 if(out.failures.length)process.exitCode=1
}
mainTest().catch(e=>{console.error('工作区审查校验失败：',e.message.slice(0,215));process.exitCode=1})
