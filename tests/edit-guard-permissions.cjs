'use strict'
// B27 的授权叠加在原生权限内。关闭保护的对照仍不得放宽原沙盒或代答审批。
const assert=require('node:assert/strict')
const {exercise,change,block,patch,repo,read,replace}=require('./edit-guard-kit.cjs')
const variant=process.argv.includes('--custom')?'custom':'official'
const main='src/main.txt',other='docs/sample.txt'
const from='original',to='new',leaf='sample',user='draft'
const base=leaf+'\n\n// body\n'+from+'\n'
const report=[]
async function run(sandbox,enabled=true){
 const scoped=enabled?'仅修改：'+main:'核对样本'
 const readonly=sandbox==='read-only',t={variant,sandbox,enabled,actions:0,writes:0,protected:0,restricted:0}
 const sample=base.replace(leaf,user)
 function test(label,file,old,write,expected){
  return {label,tool:patch(block(change(file,old,write))),assert({d,text,guard,changed}){
   if(readonly){
     assert.equal(changed.length,0,label+' 获得了只读以外的权限')
     assert.ok(/read.only|sandbox|approval|只读|权限|改动保护/i.test(text),label+' 只读没有可见的限制理由')
     t.restricted++
   }else if(expected){
     assert.ok(!guard,label+' 不应拒绝：'+text.slice(0,130))
     assert.deepEqual(changed,[file],label+' 未能写入：'+text.slice(0,130))
     assert.equal(read(d,file),sample.replace(from,to))
     t.writes++
   }else{
     assert.ok(guard,label+' 未收到独立限制理由：'+text.slice(0,130))
     assert.deepEqual(changed,[],label+' 发生了越界写入')
     t.protected++
   }
   assert.ok(read(d,main).startsWith(user))
   assert.equal(read(d,other),base)
  }}
 }
 const {out}=await exercise({variant,prefs:{studioRevisions:{B27:enabled,B28:enabled}},prompt:scoped,
   threadSettings:{sandbox,approvalPolicy:'never',approvalsReviewer:'user'},
   extra:variant==='custom'&&sandbox==='workspace-write'?['-c','features.prefer_mxc=true']:[],
   started:r=>{
     assert.equal(r.sandbox.type,readonly?'readOnly':sandbox==='workspace-write'?'workspaceWrite':'dangerFullAccess')
     assert.equal(r.approvalPolicy,'never')
     assert.equal(r.approvalsReviewer,'user')
   },
   prepare(d){repo(d,{[main]:base,[other]:base});replace(d,main,leaf,user)},
   answer(q,b){t.actions++;b.answer(q.id,null,'本测试不授予额外权限');return true},
   steps:[
     ...(enabled?[test('范围之外',other,from,to,false),test('已有修改',main,user,leaf,false)]:[]),
     test('允许的非重叠行',main,from,to,true),
   ]
 })
 assert.equal(t.actions,0)
 assert.equal(t.writes,readonly?0:1)
 assert.equal(t.protected,readonly||!enabled?0:2)
 t.count=out.length
 report.push(t)
}
async function mainTest(){
 for(const box of ['workspace-write','read-only','danger-full-access'])
   for(const enabled of [false,true])await run(box,enabled)
 console.log('原生权限与改动范围叠加实测',JSON.stringify({variant,modes:report.length,writes:report.reduce((n,t)=>n+t.writes,0),
   scope:report.reduce((n,t)=>n+t.protected,0),readOnly:report.reduce((n,t)=>n+t.restricted,0),actions:report.reduce((n,t)=>n+t.actions,0)}))
}
mainTest().catch(e=>{console.error('沙盒边界校验失败：',e.message.slice(0,260));process.exitCode=1})
