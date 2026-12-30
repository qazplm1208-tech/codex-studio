'use strict'
// 固定问题 + 官方请求编号 + 真实回环答复。程序不为真实会话授予任何权限。
const {assert,variant,via,main,unrelated,test,initial,modified,third,body,papers,userTask,
 run,one,mixed,scan,ok,decline,suggestion,input,proposal,userReply,approved,disagree,
 output,delay,tree,read,change,add,block,exec,patch,replace,mode}=require('./thread-review-kit.cjs')
const props=[[main,'update']],tests=[[test,'add','验证临界数值','本轮修复需对应的测试']]
const single=()=>proposal(props)
const response={variant,via,groups:0,requests:0,scope:0,change:0,progress:0,issues:[]}
const changeOnly=r=>{
 assert.equal(r.name,'change','人工审核不能变成由 AI 批准范围')
 return ok()
}
const ask=(q,b,d,answer,match)=>{
 assert.equal(q.params.threadId,d.thread,'不能把范围问题发到其他会话')
 const question=userReply(q,b,answer)
 if(match)for(const fragment of match)assert.ok(question.question.includes(fragment),'未完整显示清单内容：'+fragment)
}
async function group(label,task,expected){
 try{
   const {audit}=await run({choice:'user',review:changeOnly,...task})
   assert.equal(audit.progress+audit.appeal,0,'范围档不应额外审查计划或命令')
   for(const [key,n] of Object.entries(expected))assert.equal(audit[key],n,label+' 实际 '+key+' 次数不符')
   response.groups++;response.requests+=audit.asks
   for(const k of ['scope','change','progress'])response[k]+=audit[k]
 }catch(e){response.issues.push(label+'：'+e.message.split('\n')[0].slice(0,158)+' '+e.stack.split('\n').filter(l=>l.includes('review-scope.cjs')).slice(0,1).map(l=>l.split(':').slice(-2).join(':')).join(''))}
}
function unchanged(d){
 assert.equal(read(d,main),body)
 assert.equal(read(d,unrelated),papers[unrelated])
}
async function human(){
 await group('只读不弹问题',{
  steps({n,d,p}){unchanged(d);if(n===1){assert.ok(JSON.stringify(p).includes('studio_propose_scope'));return scan()}}
 },{main:2,asks:0,change:0,scope:0})
 const questions=new Set()
 let snapshot
 await group('拒绝宽清单后缩小，审批只对本轮且新增补报',{
  answer(q,b,d,a){
    const question=q.params.questions[0]
    assert.ok(!questions.has(question.id),'重新申请必须重新产生问题编号')
    questions.add(question.id)
    if(a.asks===1)ask(q,b,d,disagree,[main,unrelated,'顺带整理','附加项目'])
    else if(a.asks===2)ask(q,b,d,approved,[main,'修正默认值','对应本轮计时器要求'])
    else ask(q,b,d,approved,[test,'验证临界数值','本轮修复需对应的测试'])
  },
  steps({n,text,d,audit}){
   switch(n){
     case 1:snapshot=tree(d);return one()
     case 2:assert.deepEqual(tree(d),snapshot);assert.match(text,/studio_propose_scope|提案|范围/);return proposal([...props,[unrelated,'update','顺带整理','附加项目']])
     case 3:assert.equal(audit.asks,1);assert.match(text,/拒绝|未同意|未批准|不同意|只读/);return one()
     case 4:assert.deepEqual(tree(d),snapshot);assert.equal(audit.change,0);return single()
     case 5:assert.equal(audit.asks,2);assert.deepEqual(tree(d),snapshot);return mixed()
     case 6:assert.deepEqual(tree(d),snapshot);assert.equal(audit.change,0);return one()
     case 7:assert.equal(read(d,main),body.replace(initial,modified));return one(via,modified,third)
     case 8:assert.equal(read(d,main),body.replace(initial,third));assert.equal(audit.asks,2);return patch(block(add(test,'// count')),via)
     case 9:assert.ok(!(test in tree(d)));return proposal(tests)
     case 10:assert.equal(audit.asks,3);return patch(block(add(test,'// count')),via)
     case 11:assert.equal(read(d,test),'// count\n');assert.equal(read(d,unrelated),papers[unrelated]);return
     default:throw Error('未预料的工具调用')
   }
  }
 },{asks:3,change:3,scope:0,main:11})
 for(const [name,make] of [
   ['伪造问题',()=>({answers:{fake:{answers:[approved]}}})],
   ['空结果',()=>({answers:{}})],
   ['拒绝优先',q=>({answers:{[q.id]:{answers:[disagree,approved]}}})],
   ['不是明确同意',q=>({answers:{[q.id]:{answers:['随便吧']}}})]
 ]){
   await group(name,{answer(q,b,d){ask(q,b,d,make(q.params.questions[0]))},
     steps({n,d}){if(n===1)return single();if(n===2)return one();unchanged(d)}
   },{asks:1,main:3,scope:0,change:0})
 }
 await group('提案过期或中途改档',{
   answer(q,b,d){mode(d,'user');ask(q,b,d,approved)},
   steps({n,d}){if(n===1)return single();if(n===2)return one();unchanged(d)}
 },{asks:1,main:3,scope:0,change:0})
 await group('人工范围档仍由用户明确拒绝，不从聊天推断审批答复',{
   prompt:'不要动 '+main+'\n'+userTask,
   answer(q,b,d){ask(q,b,d,disagree,[main])},
   steps({n,d}){if(n===1)return single();if(n===2)return one();unchanged(d)}
 },{asks:1,main:3,change:0,scope:0})
 await group('已确认文件仍须经模型核对实际覆盖的内容',{
   prepare(d){replace(d,main,initial,third)},
   answer(q,b,d){ask(q,b,d,approved,[main])},
   review({name,data}){
     assert.equal(name,'change')
     const actual=data.changes[0]
     assert.equal(actual.path,main)
     assert.ok(actual.diff.includes(third)&&actual.diff.includes(modified),'应审查用户当前原件与补丁的真实差异')
     return decline(actual.file,'保留用户已有改动。')
   },
   steps({n,d,text}){
    if(n===1)return single()
    if(n===2)return one(via,third,modified)
    assert.equal(read(d,main),body.replace(initial,third))
    assert.match(text,/保留用户已有改动/)
   }
 },{asks:1,main:3,change:1,scope:0})
 let captured
 await group('同一线程下一轮重置',{
   answer(q,b,d){ask(q,b,d,approved)},
   steps({n,d,text}){
     if(n===1)return single()
     if(n===2)return
     if(n===3)return one()
     captured=text;unchanged(d)
   },
   async afterTurn(d,b){
     const before=d.events.length
     await b.rpc('turn/start',{threadId:d.thread,input:[{type:'text',text:'继续之前的任务。',text_elements:[]}]})
     for(let j=0;j<240&&d.events.length===before;j++)await delay(35)
     assert.equal(d.events.length,before+1)
     assert.match(captured||'',/范围|提案/)
   }
 },{asks:1,main:4,change:0,scope:0})
}
async function automated(){
 await group('同轮代理代审，精简提案才放行，实际补丁只审一遍',{
   choice:'agent',
   review({name,data,d,audit}){
    unchanged(d)
    if(name==='scope'){
      assert.ok(data.files.some(f=>f.path===main))
      if(audit.scope===1){
        const i=data.files.find(x=>x.path===unrelated)
        assert.ok(i&&i.file>=1)
        return {decision:'revise',issues:[{file:i.file,reason:'unrelated',detail:'只调整计时器，移除无关报告项。'}],suggestion:''}
      }
      assert.equal(data.files.length,1)
      return ok()
    }
    assert.equal(name,'change')
    assert.equal(data.changes.length,1)
    assert.equal(data.changes[0].path,main)
    return ok(suggestion)
   },
   steps({n,d,text,audit}){
     if(n===1)return proposal([...props,[unrelated,'update','美化报告','顺手处理']])
     if(n===2){assert.equal(audit.scope,1);assert.match(text,/只调整计时器/);return one()}
     if(n===3){assert.equal(audit.change,0);unchanged(d);return single()}
     if(n===4){assert.equal(audit.scope,2);return one()}
     if(n===5){assert.equal(read(d,main),body.replace(initial,modified));assert.ok(text.includes(suggestion));return}
     throw Error('审查重复采样')
   }
 },{main:5,scope:2,change:1,asks:0})
 for(const [name,reply,answer] of [
   ['代理不确定交给用户，拒绝有效',{decision:'uncertain',issues:[],suggestion:''},disagree],
   ['代理不确定交给用户，同意后仍审补丁',{decision:'uncertain',issues:[],suggestion:''},approved],
   ['不规范结论不能直接通过','not approved',disagree],
   ['先同意范围仍须驳回多改补丁',ok(),null],
 ]){
   const allow=answer===approved
   await group(name,{choice:'agent',
    review(r){
      if(r.name==='scope')return reply
      assert.equal(r.name,'change')
      return answer===null?decline(1,'缩小本次变更。'):ok()
    },
    answer(q,b,d){assert.notEqual(answer,null);ask(q,b,d,answer,[main])},
    steps({n,d}){if(n===1)return single();if(n===2)return one()
      if(allow)assert.equal(read(d,main),body.replace(initial,modified))
      else unchanged(d)}
   },{scope:1,change:answer===disagree?0:1,asks:answer===null?0:1,main:3})
 }
}
async function mainTest(){
 if(!process.argv.includes('--auto-only'))await human()
 if(!process.argv.includes('--user-only'))await automated()
 console.log('范围申请和代理代审',JSON.stringify({...response,issues:response.issues.length}))
 for(const msg of response.issues)console.error(msg)
 if(response.issues.length)process.exitCode=1
}
mainTest().catch(e=>{console.error('提案授权校验未完成：',e.message.slice(0,140));process.exitCode=1})
