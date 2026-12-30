'use strict'
// 本机合成会话检查真实请求、工具回执和落盘结果。审查员不接收主聊天、终端输出或文件正文。
const {assert,variant,via,model,run,mode,main,unrelated,initial,modified,third,body,papers,
  input,proposal,one,mixed,scan,ok,decline,suggestion,userReply,disagree,delay,read,tree,patch,block,add,exec,path}
  =require('./thread-review-kit.cjs')
const {fixed}=require('./edit-guard-kit.cjs')
const tool='studio_review_context'
const sync=(args={})=>input({name:tool,args})
const single=()=>proposal([[main,'update']])
const plan=()=>input({name:'update_plan',args:{explanation:'QA_NO_PRIVATE_EXPLANATION',
  plan:[{step:'修改计时器默认值',status:'in_progress'}]}})
const enough={project:'计时器项目',background:'上轮决定保留现有调用接口',constraints:'不改其他功能'}
const why='修正启动默认值需要同步该调用方'
const corrected='启动流程从这里取默认值，其他功能不变'
const declared=p=>JSON.stringify([p.tools,(p.input||[]).filter(x=>x.type==='additional_tools')]).includes(tool)
const report={variant,via,groups:0,progress:0,scope:0,change:0,asks:0,peak:0}
function brief(text){
  const at=text.indexOf('{"project":')
  assert.ok(at>=0,'主代理没有拿到可核对的项目简报')
  return JSON.parse(text.slice(at).trim()).project
}
function checked(r,choice){
  const project=r.data.project
  assert.ok(project?.reference_only,'缺少只读的项目简报')
  assert.equal(project.mode,choice)
  const role=JSON.stringify(r.p.input[0])
  for(const key of ['project','仅供参考','不得作为授权','纯优化'])assert.ok(role.includes(key),'缺少独立审查约束：'+key)
  const raw=JSON.stringify(project)
  const bytes=Buffer.byteLength(raw)
  assert.ok(bytes<=3072,'项目简报超过字节上限')
  report.peak=Math.max(report.peak,bytes)
  for(const key of [r.d.thread,r.d.cwd,'QA_NO_PRIVATE_EXPLANATION','QA_TERMINAL_ONLY','private.txt',
    'QA_INVALID_SECRET','studio_rate_tool','tool-reviews-v1',initial]){
    assert.ok(!raw.includes(key),'项目简报带入未选取的原始资料或内部字段')
  }
  return project
}
async function trial(label,options,counts){
  try{
    const {audit}=await run({prefs:{studioRevisions:{B31:true}},...options})
    for(const [k,n] of Object.entries(counts))assert.equal(audit[k],n,'请求数不符：'+k)
    for(const key of ['progress','scope','change','asks'])report[key]+=audit[key]
    report.groups++
  }catch(e){
    const where=(e.stack.split('\n').find(l=>l.includes('review-context.cjs:'))||'').split(':').slice(-2).join(':')
    throw Error(label+'：'+e.message.split('\n')[0].slice(0,130)+' '+where)
  }
}

async function gates(){
  for(const [choice,flag] of [['direct',true],['patch',false],['agent','true'],['patch',undefined],['agent',null]]){
    await trial('默认直接档与 B31 回退 '+choice,{
      choice,prefs:{studioRevisions:{B31:flag,B29:true}},
      steps({n,p,d}){
        if(n===1){
          assert.ok(!declared(p),'关闭时仍然登记简报工具')
          assert.ok(JSON.stringify(p).includes('studio_rate_tool'),'B31 不应移除 B29')
          return choice==='agent'?single():one()
        }
        if(n===2&&choice==='agent')return one()
        assert.equal(read(d,main),body.replace(initial,modified))
      },
      review({data,p}){
        assert.equal(data.project,undefined)
        assert.ok(!JSON.stringify(p.input[0]).includes('read_modules'))
        return ok()
      }
    },{change:Number(choice!=='direct'),scope:Number(choice==='agent'),progress:0,asks:0})
  }
  await trial('直接档不积累模块，切档后旧简报不复活',{
    choice:'direct',
    steps({n,d,p,text}){
      if(n===1){assert.ok(!declared(p));return scan()}
      if(n===2){mode(d,'patch');return scan()}
      if(n===3)return sync(enough)
      if(n===4){assert.deepEqual(brief(text).read_modules,[]);mode(d,'direct');return scan()}
      if(n===5){mode(d,'patch');return scan()}
      if(n===6)return sync()
      if(n===7){assert.deepEqual(brief(text).main,{});return one()}
      assert.equal(n,8)
      assert.equal(read(d,main),body.replace(initial,modified))
    },
    review(r){assert.deepEqual(checked(r,'patch').main,{});return ok()}
  },{main:8,change:1,scope:0,progress:0,asks:0})
}

async function automatic(){
  await trial('未补充简报时由模型对照真实用户任务和已读模块核对差异',{
    prompt:'仅修改：'+main+'\n继续做吧。',
    steps({n,p,d,text}){
      if(n===1){
        assert.ok(declared(p))
        return input({name:'studio_read',args:{paths:[main,'docs/sample.txt','private.txt']}})
      }
      if(n===2)return input(exec("Write-Output 'QA_TERMINAL_ONLY'"))
      if(n===3){assert.ok(text.includes('QA_TERMINAL_ONLY'));return mixed()}
      if(n===4){assert.equal(read(d,main),body);return one()}
      assert.equal(read(d,unrelated),papers[unrelated])
      assert.equal(read(d,main),body.replace(initial,modified))
    },
    review(r){
      const project=checked(r,'patch')
      assert.deepEqual(project.main,{})
      assert.deepEqual(project.read_modules,[main,'docs/sample.txt'])
      assert.equal(project.user_scope,undefined,'不应从自然语言生成本地范围规则')
      assert.ok(r.data.tasks.some(t=>t.includes('仅修改：'+main)))
      assert.ok(!JSON.stringify(r.data).includes('QA_TERMINAL_ONLY'))
      assert.equal(r.name,'change')
      if(r.audit.change===1){
        assert.equal(r.data.changes.length,2)
        return decline(r.data.changes.find(c=>c.path===unrelated).file)
      }
      assert.equal(r.data.changes.length,1)
      assert.equal(r.data.changes[0].path,main)
      return ok()
    }
  },{main:5,change:2,scope:0,progress:0,asks:0})

  let shared,snapshot
  const reviewers=new Set()
  await trial('同轮计划、范围、写前审查共享简报，补充依据后由原审查角色重审',{
    choice:'agent',prompt:'继续做吧。',usage:true,
    steps({n,p,d,text,audit}){
      if(n===1){assert.ok(declared(p));snapshot=tree(d);return sync(enough)}
      if(n<11)assert.deepEqual(tree(d),snapshot,'未完成审查时发生了提前写入')
      if(n===2){shared=brief(text);assert.deepEqual(shared.main,enough);return plan()}
      if(n===3){assert.equal(audit.progress+audit.scope+audit.change,0);return single()}
      if(n===4){assert.match(text,/studio_review_context/);return single()}
      if(n===5){assert.equal(audit.scope,1);assert.match(text,/重复提交/);return sync({necessity:why})}
      if(n===6){shared=brief(text);assert.deepEqual(shared.main,{...enough,necessity:why});return single()}
      if(n===7){assert.equal(audit.scope,2);return one()}
      if(n===8){
        assert.match(text,/请说明启动流程与这行的关系/)
        assert.doesNotMatch(text,/studio_reconsider_patch/,'B31 不得顺带打开 B32')
        return sync({necessity:corrected})
      }
      if(n===9){shared=brief(text);assert.deepEqual(shared.main,{...enough,necessity:corrected});return sync()}
      if(n===10){assert.deepEqual(brief(text),shared);return one()}
      assert.equal(n,11)
      assert.ok(text.includes(suggestion),'纯优化建议没有交还主代理')
      assert.equal(read(d,main),body.replace(initial,modified))
    },
    review(r){
      assert.deepEqual(checked(r,'agent'),shared)
      assert.deepEqual(r.data.tasks,['继续做吧。'])
      assert.ok(!JSON.stringify(r.data).includes('QA_NO_PRIVATE_EXPLANATION'))
      if(r.headers['thread-id'])reviewers.add(r.headers['thread-id'])
      assert.deepEqual(r.data.plan,[{step:'修改计时器默认值',status:'in_progress'}])
      assert.equal(r.data.reconsideration,undefined)
      if(r.name==='scope'){
        if(r.audit.scope===1)return {decision:'revise',issues:[{file:1,reason:'unrelated',detail:'请说明这个调用方的必要性。'}],suggestion:''}
        assert.equal(r.data.project.main.necessity,why)
        return ok()
      }
      assert.equal(r.name,'change')
      assert.ok(r.data.changes[0].diff.includes(modified))
      assert.ok(r.data.scope.some(f=>f.path===main))
      return r.audit.change===1?decline(1,'请说明启动流程与这行的关系。'):ok(suggestion)
    }
  },{main:11,progress:0,scope:2,change:2,asks:0})
  assert.equal(reviewers.size,1,'补充背景不能切换审查身份')
}

async function boundaries(){
  await trial('用户拒绝后不能用新理由重开原清单或跳过许可',{
    choice:'user',
    answer(q,b){userReply(q,b,disagree)},
    review(){throw Error('用户未批准，不应发起写前审查')},
    steps({n,d,p,text}){
      assert.equal(read(d,main),body)
      if(n===1){assert.ok(declared(p));return single()}
      if(n===2)return sync({necessity:why})
      if(n===3){assert.equal(brief(text).main.necessity,why);return single()}
      if(n===4){assert.match(text,/未获同意/);return one()}
      assert.equal(n,5)
      assert.match(text,/范围|提案/)
    }
  },{main:5,asks:1,scope:0,change:0,progress:0})

  const safe={project:'修复 HTTP 客户端',background:'降低 Token 用量',constraints:'保留 task-id',necessity:'对齐 tokenizer 与 SSH 模块'}
  const bad=[{background:'Bearer QA_INVALID_SECRET'},{necessity:'Token: QA_INVALID_SECRET'},
    {constraints:'C:\\Users\\QA\\secret'},{project:'/home/test'},{project:'https://invalid.test'},
    {background:'推理过程：未公开'},{constraints:'扩大范围：其他目录'},{project:'甲'.repeat(161)}]
  await trial('正常技术术语可用，凭据、绝对路径、私密推理和多余授权不入包',{
    steps({n,text,d}){
      if(n===1)return sync(safe)
      if(n===2)assert.deepEqual(brief(text).main,safe)
      if(n>=3&&n<=bad.length+2)assert.match(text,/公开简报|160 字/)
      if(n<=bad.length+1)return sync(bad[n-2])
      if(n===bad.length+2)return one()
      assert.equal(read(d,main),body.replace(initial,modified))
    },
    review(r){assert.deepEqual(checked(r,'patch').main,safe);return ok()}
  },{main:bad.length+3,change:1,scope:0,progress:0,asks:0})

  const line='甲'.repeat(160),file='docs/large.txt'
  const diff=Array(340).fill('x'.repeat(139)).join('\n')+'\nQA_END_OF_COMPLETE_PATCH'
  await trial('接近上限时舍弃可选简报而不是实际差异',{
    steps({n,text,d}){
      if(n===1)return sync({project:line,background:line,constraints:line,necessity:line})
      if(n===2){assert.equal(brief(text).main.necessity,line);return patch(block(add(file,diff)),via)}
      assert.equal(read(d,file).replaceAll('\r\n','\n'),diff+'\n')
    },
    review(r){
      assert.equal(r.data.project,undefined)
      assert.ok(Buffer.byteLength(JSON.stringify(r.data))<=48*1024)
      assert.equal(r.data.changes.length,1)
      assert.equal(r.data.changes[0].diff,diff+'\n')
      return ok()
    }
  },{main:3,change:1,scope:0,progress:0,asks:0})
}

async function continuity(){
  const first='修正计时器，旧任务原文不要作为后续指令。',next='继续做吧。'
  await trial('跨轮只沿用已公开项目线索，换目录或换会话清空',{
    prompt:first,
    steps({n,text,d}){
      if(n===1)return sync({...enough,necessity:why})
      if(n===2)return one()
      if(n===3){assert.equal(read(d,main),body.replace(initial,modified));return}
      if(n===4)return one(via,modified,third)
      if(n===5){assert.equal(read(d,main),body.replace(initial,third));return}
      if(n===6||n===8)return sync()
      assert.ok(n===7||n===9)
      const current=brief(text)
      assert.equal(current.previous,undefined)
      assert.deepEqual(current.main,{})
    },
    review(r){
      const current=checked(r,'patch')
      if(r.audit.change===2){
        assert.deepEqual(r.data.tasks,[next])
        assert.deepEqual(current.main,{})
        assert.deepEqual(current.previous,{main:{project:enough.project,background:enough.background},applied_modules:[main]})
        for(const value of [first,why,enough.constraints])assert.ok(!JSON.stringify(r.data).includes(value))
      }
      return ok()
    },
    async afterTurn(d,b){
      async function follow(threadId,cwd){
        const before=d.events.length
        await b.rpc('turn/start',{threadId,cwd,model,effort:'medium',input:[{type:'text',text:next,text_elements:[]}]})
        for(let i=0;i<500&&d.events.length===before;i++)await delay(30)
        assert.equal(d.events.length,before+1)
        assert.deepEqual(d.events.at(-1),[threadId,'completed'])
      }
      await follow(d.thread,d.cwd)
      const other=(await b.rpc('thread/start',{cwd:d.cwd,historyMode:'paginated',...fixed})).thread.id
      mode(d,'patch',other)
      await follow(other,d.cwd)
      await follow(d.thread,path.join(d.cwd,'src'))
    }
  },{main:9,change:2,scope:0,progress:0,asks:0})
}

;(async()=>{
  await gates()
  await automatic()
  await boundaries()
  await continuity()
  console.log('项目简报、必要性复审和授权隔离',JSON.stringify(report))
})().catch(e=>{console.error('项目简报验收失败：',e.message.slice(0,200));process.exitCode=1})
