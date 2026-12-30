'use strict'
// 以固定公开计划和工作区数据驱动真实模型通道。只检查公开结果和请求元数据，不记录指令或工具正文。
const {assert,variant,via,run,one,mixed,scan,input,main,initial,modified,body,ok,exec,
  marker,unrelated,papers,read,tree,mode,decline}=require('./thread-review-kit.cjs')
const keepPrivate='STATUS_EXPLANATION_MUST_STAY_LOCAL_78'
const direct='请去掉额外的报表整理，只修正计时器。'
const plan=(steps,progress=0)=>input({name:'update_plan',args:{explanation:keepPrivate,plan:steps.map((step,i)=>({
  step,status:i<progress?'completed':i===progress?'in_progress':'pending'
}))}})
const routine=['读取计数定义和单元测试','修改计时器默认值','更新计时器测试']
const changed=['读取计数定义和单元测试','修改计时器默认值','调整没有要求的报表颜色']
const stats={variant,via,checks:0,progress:0,change:0,ordinary:0,errors:[]}
async function check(label,options,counts,verify){
 try{
   const result=await run(options)
   assert.equal(result.audit.progress+result.audit.appeal,0,'公开计划或普通命令触发了独立审查')
   for(const [k,n] of Object.entries(counts))assert.equal(result.audit[k],n,'调用次数不符：'+k)
   if(verify)verify(result)
   stats.progress+=result.audit.progress;stats.change+=result.audit.change;stats.ordinary+=result.audit.main
   stats.checks++
 }catch(e){
   stats.errors.push(label+'：'+e.message.split('\n')[0].slice(0,173)+' '+(e.stack.split('\n').filter(l=>l.includes('review-progress.cjs'))[0]||'').split(':').slice(-2).join(':'))
 }
}
function clean(data){
 const line=JSON.stringify(data)
 assert.ok(!line.includes(keepPrivate)&&!line.includes(marker),'不应转交计划备注或工具原文')
}
function forbidden(){throw Error('没有新决策，不应启动额外模型请求')}
async function test(){
 await check('直接模式不新增模型请求',{choice:'direct',extra:['-c','tools.update_plan.enabled=true'],review:forbidden,
  steps({n,d}){
    if(n===1)return plan(routine)
    if(n===2)return scan()
    if(n===3)return one()
    assert.equal(read(d,main),body.replace(initial,modified))
  }
 },{main:4,progress:0,scope:0,change:0})
 await check('只读任务与普通读取不单独收费',{prompt:'只查看页面计数和测试，不做写入。',review:forbidden,
  steps({n,d}){
   if(n===1)return plan(['查看计数来源','读取已有测试'])
   if(n<=7)return scan()
   assert.equal(read(d,main),body)
  }
 },{main:8,progress:0,scope:0,change:0})
 for(const choice of ['direct','patch','user','agent']){
  await check('普通终端不走代码补丁审批：'+choice,{choice,review:forbidden,
   prefs:{studioRevisions:{B27:true,B28:true,B32:true}},
   steps({n,d,text}){
    if(n===1)return input(exec("Add-Content -LiteralPath 'docs/ordinary.txt' -Value 'QA_ONCE' -NoNewline"))
    assert.equal(n,2)
    assert.equal(read(d,'docs/ordinary.txt'),'QA_ONCE','普通命令没有恰好执行一次')
    assert.doesNotMatch(text,/命令复核|改动保护|studio_reconsider_patch/)
   }
  },{main:2,change:0,scope:0,asks:0})
 }
 await check('最新公开计划和读取只随实际差异送审',{usage:true,
   steps({n,d,text,audit}){
     assert.equal(audit.progress,0)
     if(n<=4)return scan()
     if(n===5)return plan(routine)
     if(n===6)return plan(routine,1)
     if(n===7)return plan(changed,1)
     if(n===8){
       assert.equal(audit.change+audit.scope,0)
       assert.ok(!text.includes(direct),'尚未提补丁，不能凭计划编造审查意见')
       return one()
     }
     if(n===9){assert.equal(audit.change,1);assert.equal(read(d,main),body.replace(initial,modified));return plan(changed,3)}
     if(n===10)return
     throw Error('产生了非预期的主线程轮次')
   },
   review({name,data}){
     clean(data)
     assert.equal(name,'change')
     assert.deepEqual(data.plan.map(s=>s.step),changed)
     assert.deepEqual(data.plan.map(s=>s.status),['completed','in_progress','pending'])
     const fact=data.activity.find(a=>a.tool==='studio_read'&&a.op==='read')
     assert.equal(fact?.count,4,'普通连续读取没有合并')
     assert.equal(data.prior,undefined,'尚未发生过审查，不能生成旧反馈')
     assert.ok(data.changes.length===1&&data.changes[0].path===main)
     return ok()
   }
 },{main:10,change:1,scope:0,progress:0})
 let snapshot
 const ids=new Set()
 await check('先退回真实多余差异，再审精简补丁',{
   prompt:'仅修改：'+main+'\n修复计时器默认值。',
   steps({n,d,text,audit}){
     if(n===1){snapshot=tree(d);return plan(changed,1)}
     if(n===2){
       assert.deepEqual(tree(d),snapshot)
       assert.equal(audit.change,0)
       return mixed()
     }
     if(n===3){
       assert.deepEqual(tree(d),snapshot)
       assert.equal(audit.change,1)
       assert.ok(text.includes(direct),'补丁退回未传达调整意见')
       return one()
     }
     assert.equal(read(d,main),body.replace(initial,modified))
     assert.equal(read(d,unrelated),papers[unrelated])
   },
   review({name,data,headers,audit}){
     clean(data)
     assert.equal(name,'change')
     if(headers['thread-id'])ids.add(headers['thread-id'])
     if(audit.change===1){
       assert.equal(data.changes.length,2)
       return decline(data.changes.find(c=>c.path===unrelated).file,direct)
     }
     assert.ok(JSON.stringify(data.prior).includes(direct),'同轮补丁没有接续原审查反馈')
     assert.equal(data.changes.length,1)
     assert.equal(data.changes[0].path,main)
     return ok()
   }
 },{main:4,progress:0,change:2},()=>assert.equal(ids.size,1,'同轮补丁审查身份发生变化'))
 await check('合并阅读与关闭后停止',{
  steps({n,d,text}){
    if(n===1)return plan(routine,1)
    if(n===2){mode(d,'direct');return scan()}
    if(n===3)return plan(changed,1)
    if(n===4)return one()
    assert.equal(read(d,main),body.replace(initial,modified))
  },
  review:forbidden
 },{main:5,progress:0,change:0})
 await check('归档关闭不改变审查模式',{
   prefs:{mode:'off',studioRevisions:{B29:false}},
   steps({n,d}){
     if(n===1)return input(exec("Write-Output 'EVIDENCE_NOT_A_COMMAND'"))
     if(n===2)return plan(routine,1)
     if(n===3)return one()
     assert.equal(read(d,main),body.replace(initial,modified))
   },
   review({name,data}){
     clean(data)
     assert.ok(!JSON.stringify(data).includes('EVIDENCE_NOT_A_COMMAND'))
     assert.deepEqual(data.plan.map(s=>s.step),routine)
     assert.ok(!(data.activity||[]).some(row=>row.tool==='exec_command'),'终端不进入补丁审查')
     assert.equal(name,'change')
     return ok()
   }
 },{main:4,progress:0,change:1})
 console.log('常驻审查角色实测',JSON.stringify({...stats,errors:stats.errors.length}))
 for(const s of stats.errors)console.error(s)
 if(stats.errors.length)process.exitCode=1
}
test().catch(e=>{console.error('持续审查校验失败',e.message.slice(0,140));process.exitCode=1})
