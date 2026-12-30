'use strict'
// 对照文件动作和名单，不把“准改文件”当成删除、移走或放开相邻目录的许可。
const {assert,variant,via,mode,run,one,ok,main,test,body,unrelated,unused,extra,modified,initial,read,
 tree,block,patch,change,add,input,proposal,userReply,approved,disagree}=require('./thread-review-kit.cjs')
const dst='src/next.rs'
const old='src/cannot.rs'
const single=(action='update')=>proposal([[main,action]])
const move=(to)=>patch(block('*** Update File: '+main+'\n*** Move to: '+to+'\n@@\n-'+initial+'\n+'+modified),via)
const del=()=>patch(block('*** Delete File: '+main),via)
const oracle=r=>{assert.equal(r.name,'change');return ok()}
const result={variant,via,pass:0,questions:0,approved:0,issues:[]}
async function group(label,options,expected){
 try{
   const {audit}=await run({choice:'user',review:oracle,...options})
   assert.equal(audit.progress+audit.appeal,0)
   for(const [k,n] of Object.entries(expected))assert.equal(audit[k],n,'数量不符：'+k)
   result.pass++
   result.questions+=audit.asks;result.approved+=audit.change
 }catch(e){result.issues.push(label+'：'+e.message.replace(/\s+/g,' ').slice(0,162))}
}
const methods=['update','add','delete','move']
async function mainTest(){
 const row={path:main,op:'update',purpose:'更新计数',reason:'本轮修复需要'}
 const bad=[
  [],[row,row],[row,{...row,path:main.toUpperCase()}],
  [{...row,path:'src/'}],[{...row,path:'src/*'}],[{...row,path:'../other.txt'}],
  [{...row,path:'.git/HEAD'}],[{...row,path:'change-review-v1/record'}],
  [{...row,path:'src/path\n另一个动作'}],[{...row,purpose:approved}],
  [{...row,op:'move'}],[{...row,op:'update',to:dst}],[{...row,reason:''}],
  [{...row,purpose:'新'.repeat(73)}],Array.from({length:9},(_,i)=>({...row,path:'tests/t'+i+'.txt'}))
 ]
 let snapshot
 await group('坏清单不出现审批请求',{steps({n,d,audit}){
    if(n===1)snapshot=tree(d)
    assert.deepEqual(tree(d),snapshot)
    if(n<=bad.length)return input({name:'studio_propose_scope',args:{files:bad[n-1]}})
    if(n===bad.length+1)return one()
 }},{main:bad.length+2,asks:0,change:0,scope:0})
 await group('批准修改不意味着允许删除',{
   prompt:'移除废弃的计时器模块。',answer(q,b,d,audit){
     assert.ok(q.params.questions[0].question.includes(audit.asks===1?'修改':'删除'))
     userReply(q,b,approved)
   },
   steps({n,d,text}){
     if(n===1)return single()
     if(n===2)return del()
     if(n===3){assert.equal(read(d,main),body);return single('delete')}
     if(n===4)return del()
     assert.ok(!(main in tree(d)),'明确两项许可后仍未删除')
   }
 },{asks:2,change:1,main:5})
 await group('清单准许不能错换移动目标',{
    prompt:'把计时器模块迁到 '+dst,answer(q,b){
      const text=q.params.questions[0].question
      assert.ok(text.includes(main)&&text.includes(dst),'移动必须同时展示源和目标')
      userReply(q,b,approved)
    },
    steps({n,d}){
      if(n===1)return proposal([[main,'move','改文件名','明确要求移动',dst]])
      if(n===2)return move(old)
      if(n===3){assert.ok(!(old in tree(d)));assert.equal(read(d,main),body);return move(dst)}
      assert.equal(read(d,dst),body.replace(initial,modified));assert.ok(!(main in tree(d)))
    }
 },{asks:1,change:1,main:4})
 await group('批准新建后只允许修改自己创建的文件',{
   answer(q,b){userReply(q,b,approved)},
   steps({n,d}){
    if(n===1)return proposal([[test,'add']])
    if(n===2)return patch(block(add(test,'// first')),via)
    if(n===3)return patch(block(change(test,'// first','// second')),via)
    if(n===4){assert.equal(read(d,test),'// second\n');return patch(block('*** Delete File: '+test),via)}
    assert.equal(read(d,test),'// second\n')
   }
 },{asks:1,change:2,main:5})
 await group('重复申请不反复弹窗',{
  answer(q,b){userReply(q,b,approved)},
  steps({n,d}){
   if(n<=3)return single()
   if(n===4)return one()
   assert.equal(read(d,main),body.replace(initial,modified))
  }
 },{asks:1,change:1,main:5})
 await group('终审驳回后不能靠原范围自动写入',{
   choice:'agent',review(r){
     if(r.name==='scope')return ok()
     assert.equal(r.name,'change')
     return {decision:'revise',issues:[{file:1,hunk:1,reason:'refactor',detail:'保留这行。'}],suggestion:''}
   },
   steps({n,d}){
     if(n===1)return single()
     if(n===2)return one()
     assert.equal(read(d,main),body)
   }
 },{asks:0,change:1,scope:1,main:3})
 console.log('逐文件和动作权限实测',JSON.stringify({...result,issues:result.issues.length}))
 for(const i of result.issues)console.error(i)
 if(result.issues.length)process.exitCode=1
}
mainTest().catch(e=>{console.error('文件与动作许可未通过',e.message.slice(0,182));process.exitCode=1})
