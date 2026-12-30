'use strict'
// 仅在选定的会话送审实际补丁。用户的自然语言约束是模型证据，不生成本地文件审批规则。
const {
 assert,variant,via,main,unrelated,initial,modified,third,unused,extra,body,
 userTask,papers,mode,run,one,mixed,scan,ok,decline,suggestion,
 input,tree,read,change,add,block,exec,patch,replace,
}=require('./thread-review-kit.cjs')
const baselines=process.argv.includes('--baseline')
const result={variant,via,groups:0,main:0,change:0,scope:0,progress:0,appeal:0,asks:0,totalBytes:0,failures:[]}
async function trial(label,options,expected,check){
  try{
    const sample=await run(options)
    assert.equal(sample.audit.progress+sample.audit.appeal,0,'不得额外触发进度或命令审查')
    for(const [k,v] of Object.entries(expected))assert.equal(sample.audit[k],v,label+' 请求数量异常：'+k)
    if(check)check(sample)
    result.groups++
    for(const k of Object.keys(sample.audit))result[k]+=sample.audit[k]
  }catch(e){
    result.failures.push(label+'：'+e.message.split('\n')[0].slice(0,133)+' '+(e.stack.split('\n').find(l=>l.includes('thread-review'))||'').split(':').slice(-2).join(':'))
  }
}
const no=()=>{throw Error('未启用或已被硬性限制时不应调用审查员')}
const expectBody=(d,next=initial)=>{assert.ok(read(d,main)===body.replace(initial,next));assert.equal(read(d,unrelated),papers[unrelated])}
const redirected='请只保留计时器的默认值更改。'
function valid(r){
 assert.equal(r.name,'change')
 assert.equal(r.data.tasks.includes(userTask)||r.data.tasks.some(s=>s.includes(userTask)),true,'缺少实际用户任务')
 assert.ok(r.data.changes.every((c,i)=>c.file===i+1&&c.path&&!c.path.includes(':')&&c.op==='update'))
 assert.ok(r.data.changes.some(c=>c.path===main&&c.diff.includes(initial)&&c.diff.includes(modified)))
}
async function mainTest(){
 await trial('默认不介入',{choice:'direct',review:no,steps({n,p,text,d}){
   assert.ok(!JSON.stringify(p).includes('studio_propose_scope'))
   if(n===1)return one()
   expectBody(d,modified)
 }},{change:0,scope:0,progress:0,main:2,asks:0})
 if(baselines)return
 await trial('阅读不触发额外调用',{review:no,steps({n}){
  if(n<5)return scan()
 }},{change:0,scope:0,progress:0,main:5,asks:0})
 let snapshot
 await trial('语义多改整批退回，精简后写入',{usage:true,
  steps({d,p,n,text,audit}){
    if(n===1){snapshot=tree(d);return scan()}
    if(n===2)return mixed()
    if(n===3){
      assert.equal(audit.change,1)
      assert.deepEqual(tree(d),snapshot,'审查退回时必须保持整批未写')
      assert.ok(text.includes(redirected)&&text.includes(unrelated),'缺少可执行的删减意见：'+text.slice(0,133))
      return one()
    }
    if(n===4){
      assert.equal(audit.change,2)
      assert.ok(text.includes(suggestion),'已许可但缺少可选建议：'+text.slice(0,136))
      expectBody(d,modified);return
    }
    throw Error('审查自动增加了主模型采样')
  },
  review(r){
    valid(r)
    assert.deepEqual(tree(r.d),snapshot,'审查时不应已修改本机文件')
    if(r.audit.change===1){
      assert.equal(r.data.changes.length,2)
      const target=r.data.changes.find(a=>a.path===unrelated)
      assert.ok(target&&target.diff.includes(extra))
      return decline(target.file,redirected)
    }
    assert.equal(r.data.changes.length,1)
    return ok(suggestion)
  }
 },{change:2,main:4,scope:0,asks:0})
 await trial('自然语言限制交给模型随真实补丁判断',{prompt:'仅修改：'+main+'\n'+userTask,steps({n,d,text}){
   if(n===1)return mixed()
   if(n===2){expectBody(d);assert.ok(text.includes(redirected));return one()}
   expectBody(d,modified)
 },review(r){
   valid(r)
   assert.ok(r.data.tasks.some(t=>t.includes('仅修改：'+main)))
   if(r.audit.change===1){
     assert.equal(r.data.changes.length,2,'不应由旧解析器先行拦下或剪掉文件')
     return decline(r.data.changes.find(f=>f.path===unrelated).file,redirected)
   }
   assert.equal(r.data.changes.length,1)
   assert.equal(r.data.changes[0].path,main)
   return ok()
 }},{change:2,scope:0,main:3})
 for(const [label,send] of [
  ['无效 JSON',()=>'{bad'],
  ['非法目标',()=>decline(23)],
  ['放行夹带额外属性',()=>({...ok(),ask:'过度授权'})],
  ['错误工具响应',()=>({rawAction:patch(block(add('other.txt','审查自己动手')),'direct')})],
  ['在审期间用户改动',r=>{replace(r.d,main,initial,third);return ok()}],
  ['在审期间切换开关',r=>{mode(r.d,'direct');return ok()}],
 ]){
   let original
   await trial(label,{review:r=>{
     assert.equal(r.name,'change')
     const reply=send(r)
     original=tree(r.d)
     return reply
   },steps({d,n,text}){
      if(n===1)return one()
      if(n===2){
        assert.ok(text.includes('改动保护')||text.includes('独立审查'),'没有给主代理阻断原因：'+text.slice(0,130))
        assert.deepEqual(tree(d),original,'无有效授权却执行了修改')
        return scan()
      }
      assert.equal(n,3)
      assert.deepEqual(tree(d),original)
   }},{change:1,main:3,scope:0,asks:0})
 }
 for(const k of ['B27','B28']){
  await trial('旧分项不再阻止模型补丁审查-'+k,{
   prefs:{studioRevisions:{[k]:false}},review(r){valid(r);return ok()},steps({n,d}){
     if(n===1)return one()
     expectBody(d,modified)
  }},{change:1,main:2,asks:0})
 }
 await trial('审查配置受损不可静默降级',{choice:'broken',review:no,steps({n,d,text}){
   if(n===1)return one()
   expectBody(d)
   assert.match(text,/审查|保护/,'未提供不可用的原因')
 }},{change:0,main:2})
 if(via==='direct'){
   await trial('原版转交给补丁工具的实际差异只审一次',{review:r=>{
     valid(r)
     return ok()
   },steps({n,d,text}){
     if(n===1)return one('shell')
     expectBody(d,modified)
   }},{change:1,main:2})
 }
}
mainTest().then(()=>{
 console.log('独立审查前置、驳回与恢复',JSON.stringify({...result,failures:result.failures.length}))
 for(const m of result.failures)console.error(m)
 if(result.failures.length)process.exitCode=1
}).catch(e=>{console.error('独立审查回环未完成',e.message.slice(0,165));process.exitCode=1})
