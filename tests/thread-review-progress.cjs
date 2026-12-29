'use strict'
// 以固定公开计划和工作区数据驱动真实模型通道。只检查公开结果和请求元数据，不记录指令或工具正文。
const {assert,variant,via,run,one,mixed,scan,input,main,initial,modified,body,ok,exec,
  marker,unrelated,papers,read,tree,mode,model,delay}=require('./thread-review-kit.cjs')
const more=['-c','tools.update_plan.enabled=true']
const keepPrivate='STATUS_EXPLANATION_MUST_STAY_LOCAL_78'
const direct='请去掉额外的报表整理，只修正计时器。'
const plan=(steps,progress=0)=>input({name:'update_plan',args:{explanation:keepPrivate,plan:steps.map((step,i)=>({
  step,status:i<progress?'completed':i===progress?'in_progress':'pending'
}))}})
const routine=['读取计数定义和单元测试','修改计时器默认值','更新计时器测试']
const changed=['读取计数定义和单元测试','修改计时器默认值','调整没有要求的报表颜色']
const cont=()=>({decision:'continue',detail:'',suggestion:''})
const redirect=()=>({decision:'redirect',detail:direct,suggestion:''})
const stats={variant,via,checks:0,progress:0,change:0,ordinary:0,errors:[]}
async function check(label,options,counts,verify){
 try{
   const result=await run({...options,extra:more})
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
 await check('直接模式不新增模型请求',{choice:'direct',review:forbidden,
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
 const ids=new Set()
 await check('持续跟进计划与实际差异',{usage:true,
   steps({n,d,text,audit}){
     if(n<=4)return scan()
     if(n===5){assert.equal(audit.progress,0);return plan(routine)}
     if(n===6){assert.equal(audit.progress,1);return plan(routine,1)}
     if(n===7){assert.equal(audit.progress,1);return plan(changed,1)}
     if(n===8){
       assert.equal(audit.progress,2)
       assert.ok(text.includes(direct),'主代理没有收到可见纠偏：'+text.slice(0,95))
       return one()
     }
     if(n===9){assert.equal(audit.change,1);assert.equal(read(d,main),body.replace(initial,modified));return plan(changed,3)}
     if(n===10){assert.equal(audit.progress,2);return}
     throw Error('产生了非预期的主线程轮次')
   },
   review({name,data,audit,headers,p}){
     clean(data)
     const id=headers['thread-id']
     if(id)ids.add(id)
     if(name==='progress'){
       assert.equal(data.trigger,'plan')
       assert.ok(data.plan.some(s=>s.step.includes('修改计时器')))
       if(audit.progress===1){
         const read=data.activity.find(a=>a.tool==='studio_read'&&a.op==='read')
         assert.ok(read&&read.count===4,'普通连续读取没有合并')
         return cont()
       }
       assert.ok(data.plan.some(s=>s.step.includes('报表')))
       return redirect()
     }
     assert.equal(name,'change')
     assert.ok(JSON.stringify(data.prior||[]).includes(direct),'写前终审没有接续此前纠偏意见')
     assert.ok(data.changes.length===1&&data.changes[0].path===main)
     return ok()
   }
 },{main:10,change:1,scope:0,progress:2},()=>{
   assert.ok(ids.size<=1,'同一轮使用了不同的审查身份')
 })
 let snapshot
 await check('偏离时纠偏而不扩大授权',{
   prompt:'仅修改：'+main+'\n修复计时器默认值。',
   steps({n,d,text,audit}){
     if(n===1){snapshot=tree(d);return mixed()}
     if(n===2){
       assert.deepEqual(tree(d),snapshot)
       assert.equal(audit.change,0)
       assert.ok(text.includes(direct)&&text.includes('改动保护'),'硬拒绝与纠偏应同时保留：'+text.slice(0,124))
       return mixed()
     }
     if(n===3){assert.deepEqual(tree(d),snapshot);assert.equal(audit.progress,1);return one()}
     assert.equal(read(d,main),body.replace(initial,modified))
     assert.equal(read(d,unrelated),papers[unrelated])
   },
   review({name,data}){
     clean(data)
     if(name==='progress'){assert.equal(data.trigger,'drift');return redirect()}
     assert.equal(name,'change')
     assert.equal(data.changes.length,1)
     assert.equal(data.changes[0].path,main)
     return ok()
   }
 },{main:4,progress:1,change:1})
 await check('合并阅读与关闭后停止',{
  steps({n,d,text}){
    if(n===1)return plan(routine,1)
    if(n===2){mode(d,'direct');return scan()}
    if(n===3)return plan(changed,1)
    if(n===4)return one()
    assert.equal(read(d,main),body.replace(initial,modified))
  },
  review(r){assert.equal(r.name,'progress');return cont()}
 },{main:5,progress:1,change:0})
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
     if(name==='progress')return cont()
     assert.equal(name,'change')
     return ok()
   }
 },{main:4,progress:1,change:1})
 console.log('常驻审查角色实测',JSON.stringify({...stats,errors:stats.errors.length}))
 for(const s of stats.errors)console.error(s)
 if(stats.errors.length)process.exitCode=1
}
test().catch(e=>{console.error('持续审查校验失败',e.message.slice(0,140));process.exitCode=1})
