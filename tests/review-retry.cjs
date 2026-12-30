'use strict'
// 隔离复现：仅把本轮唯一合成文件设成只读。原版询问前后均核对同一个文件。
const {assert,path,fs,variant,main,body,initial,modified,one,ok,mode,read}=require('./thread-review-kit.cjs')
const {play,output}=require('./read-wire-kit.cjs')
const {toolBinary,seed}=require('./edit-guard-kit.cjs')
const {trialPath}=require('./rust-archive-kit.cjs')
async function exercise(test){
 let sample,d,model=0,asked=0,mainCalls=0,last='',diff='// 外部已编辑\n'
 function known(){
   return fs.realpathSync.native(sample)===sample&&trialPath(sample)===sample&&fs.lstatSync(sample).nlink===1
 }
 try{
  await play({variant,threadSettings:{sandbox:'workspace-write',approvalPolicy:'on-request',approvalsReviewer:'user'},
   config:['[windows]','sandbox="unelevated"'],extra:variant==='custom'?['-c','features.prefer_mxc=true']:[],
   prompt:'仅将本次合成计时器样本中的数字改为二十九。',prefs:{mode:'hybrid',autoProbe:false,usageStats:false,studioRevisions:{B31:false,B32:false}},
   prepare(x){d=x;toolBinary(d);seed(d,main,body);sample=path.join(d.cwd,main);assert.ok(known());fs.chmodSync(sample,0o444)},
   started(t){assert.equal(t.sandbox.type,'workspaceWrite');mode(d,'patch')},
   answer(q,b){
    if(q.method!=='item/fileChange/requestApproval'||model!==1||asked!==0||q.params.threadId!==d.thread||!known()||read(d,main)!==body)return false
    asked++
    fs.chmodSync(sample,0o644)
    if(test==='drift')fs.writeFileSync(sample,diff)
    if(test==='off')mode(d,'direct')
    b.answer(q.id,{decision:test==='deny'?'decline':'accept'})
    return true
   }
   },(p,n)=>{
     const row=p.input?.find(q=>q.role==='developer')
     if(JSON.stringify(row||{}).includes('STUDIO_CHANGE_REVIEW_V1')){
       model++
       assert.ok(known())
       return {say:JSON.stringify({...ok('建议覆盖计时器下界'),basis:'合成计时器任务',reason:'只有初始值变更'})}
     }
     mainCalls++
     if(mainCalls===1)return one()
     last=output(p)
   })
   assert.ok(known())
   const changed=read(d,main)===body.replace(initial,modified)
   const preserved=read(d,main)===(test==='drift'?diff:body)
   console.log(JSON.stringify({variant,test,mainCalls,model,asked,changed,preserved,failure:last.includes('Failed to write file'),note:last.includes('建议覆盖计时器下界')}))
   assert.equal(mainCalls,2,'预期只提交一份真实补丁')
   assert.equal(asked,1,'未正确复现原生权限重试')
   assert.equal(model,1,'同一补丁重试不应重复调用独立审查模型')
   if(test==='accept'){assert.ok(changed);assert.ok(last.includes('建议覆盖计时器下界'))}
   else assert.ok(preserved,'拒绝、原件改动、关闭审查都不应沿用旧结论')
 }finally{if(sample&&fs.existsSync(sample)&&known())fs.chmodSync(sample,0o644)}
}
;(async()=>{process.env.CODEX_STUDIO_DESKTOP='1';for(const name of ['accept','deny','drift','off'])await exercise(name)})().catch(e=>{console.error(e.message.slice(0,125));process.exitCode=1})
