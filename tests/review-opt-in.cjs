'use strict'
// 分别检验会话开关和两个功能开关。即使旧版配置缺字段，升级也不能创建会话许可。
const {assert,variant,via,run,body,main,initial,modified,one,read,tree,exec,input,ok,proposal,userReply,approved,fs,path}=require('./thread-review-kit.cjs')
const {git}=require('./edit-guard-kit.cjs')
const schema=p=>JSON.stringify([p.tools||[],p.input.filter(x=>x.type==='additional_tools')])
const query='git -C . branch -a'
const ticket=/review_id=[0-9a-f]{24}\b/ // 旧命令回执不得出现
const configs=[
 {name:'默认',revisions:undefined},
 {name:'旧版',revisions:{B29:false,B30:true}},
 {name:'旧版保护开启',revisions:{B27:true,B28:true}},
 {name:'旧版保护关闭',revisions:{B27:false,B28:false,B31:true,B32:true}},
 {name:'明确关闭',revisions:{B31:false,B32:false}},
 {name:'错误的字段',revisions:{B31:'true',B32:1}},
 {name:'仅简报',revisions:{B31:true}},
 {name:'仅复核',revisions:{B32:true}},
 {name:'两项显式开启',revisions:{B31:true,B32:true}}
]
const results=[]
async function sample(choice,{name,revisions}){
 const active=choice!=='direct'
 const brief=active&&revisions?.B31===true
 let prior,head,work,settings
 const {audit}=await run({choice,prefs:{studioRevisions:revisions},usage:true,
  prompt:'核对本地计时器的工作分支，调整初值。保留其他项目。',
  started(_,b,d){
   head=git(d,'branch','--show-current').trim()
   prior=tree(d);work=path.join(d.runtime,'live-compact.json')
   settings=fs.readFileSync(work,'utf8')
  },
  steps({n,p,d,audit,text}){
   if(n<3)assert.deepEqual(tree(d),prior)
   if(n===1){
    const before=schema(p)
    assert.equal(before.includes('studio_review_context'),brief)
    assert.ok(!before.includes('review_reason')&&!before.includes('review_id'))
    assert.equal(before.includes('studio_propose_scope'),['user','agent'].includes(choice))
    return input(exec(query))
   }
   if(n===2){
    assert.equal(audit.appeal,0)
    assert.ok(!ticket.test(text)&&!text.includes('改动保护'))
    assert.ok(text.includes('* '+head),'普通命令应只执行原版权限检查')
    assert.ok(!schema(p).includes('studio_reconsider_patch'),'命令不会发布补丁重审入口')
    if(choice==='user'||choice==='agent')return proposal([[main,'update']])
    return one()
   }
   if(n===3&&(choice==='user'||choice==='agent'))return one()
   assert.equal(read(d,main),body.replace(initial,modified))
   assert.equal(fs.readFileSync(work,'utf8'),settings)
   if(!active)assert.equal(fs.existsSync(path.join(d.ctl.home,'change-review-v1')),false,'直接档不应留下审查偏好')
  },
  answer(q,b){assert.equal(choice,'user');userReply(q,b,approved)},
  review({data,name}){
    assert.ok(active)
    assert.notEqual(name,'appeal','没有主代理申请，不应自动复核')
    assert.equal(Boolean(data.project),brief)
    if(brief)assert.ok(data.project.reference_only)
    return ok()
  }
 })
 assert.equal(audit.appeal+audit.progress,0)
 assert.equal(audit.change,Number(active))
 assert.equal(audit.scope,Number(choice==='agent'))
 assert.equal(audit.asks,Number(choice==='user'))
 results.push({name,choice,brief,extraRequests:audit.appeal,review:audit.change})
}
;(async()=>{
 for(const options of configs)for(const choice of ['direct','patch']){
   try{await sample(choice,options)}
   catch(err){throw Error(options.name+' / '+choice+'：'+err.message)}
 }
 for(const choice of ['user','agent'])await sample(choice,configs[0])
 console.log('会话独立审查与显式开关',JSON.stringify({variant,via,groups:results.length,direct:results.filter(r=>r.choice==='direct').length,
   active:results.filter(r=>r.choice!=='direct').length,auto:results.reduce((n,r)=>n+r.extraRequests,0)}))
})().catch(e=>{console.error('默认关闭验收未通过',e.message.split('\n').slice(0,3).join(' ').slice(0,145));process.exitCode=1})
