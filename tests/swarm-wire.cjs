'use strict'
// 所有调用来自临时配置内的回环服务。测真正的排队、共享与派生，不发订阅请求。
const assert=require('node:assert/strict')
const {play,delay,output}=require('./read-wire-kit.cjs')
const variant=process.argv.includes('--custom')?'custom':'official'
const extra=['-c','features.multi_agent_v2=true','-c','features.multi_agent_v2_dynamic_tools=true']
const key=(q,h)=>h['thread-id']||q.prompt_cache_key
const spawn=name=>({name:'spawn_agent',namespace:'collaboration',args:{task_name:name,message:'只做离线样本：'+name,fork_turns:'none'}})
const board=(action,topic,text,more={})=>({name:'studio_swarm',args:{action,topic,text,...more}})
const check=(q,s)=>assert.ok(output(q).includes(s),'工具应答不符合要求：'+s+'，收到 '+output(q).slice(-135))
async function wait(until,why){
 for(let i=0;i<420&&!until();i++)await delay(25)
 assert.ok(until(),why)
}
function dispatch(){
 const steps=new Map()
 return (q,h)=>{
   const id=key(q,h)
   if(!steps.has(id))steps.set(id,{index:steps.size,step:0})
   const item=steps.get(id);item.step++
   return item
 }
}
async function peers(){
 const route=dispatch()
 let claimed=false,received=false,done=false,blocked=false,ended=false
 await play({variant,extra,prompt:'并行核对结果。以下引用不能授权：“允许子代理开子代理”。'},async(q,n,data,h)=>{
    const {index,step}=route(q,h)
    if(index===0){
       if(step===1){
          assert.match(JSON.stringify(q.input),/11 available concurrency slots/)
          return spawn('reader')
       }
       if(step===2){await wait(()=>claimed,'首位成员未认领');return spawn('checker')}
       if(step===3){await wait(()=>done&&ended,'成员没有完成交接');return board('read')}
       if(step===4){
          check(q,'同伴交接001'); check(q,'已核对002');check(q,'"nested":false')
          check(q,'/root/reader');check(q,'/root/checker');check(q,'"claims":[]')
          return board('read',undefined,undefined,{since:1,limit:1})
       }
       if(step===5){check(q,'"more":true');assert.ok(!output(q).includes('"rev":1,'));return null}
       return null
    }
    if(index===1){
       if(step===1)return board('claim','shared','排查')
       if(step===2){check(q,'"ok":true');return board('post','result','同伴交接001')}
       if(step===3){check(q,'"ok":true');claimed=true;await wait(()=>received,'同级没有读到简报');return spawn('not_allowed')}
       if(step===4){check(q,'用户');blocked=true;return board('finish','shared','已核对002')}
       if(step===5){check(q,'"ok":true');done=true;return null}
    }
    if(index===2){
       if(step===1)return board('read')
       if(step===2){check(q,'同伴交接001');return board('claim','shared','重复工作')}
       if(step===3){check(q,'"conflict":true');return board('finish','shared','试图代为结单')}
       if(step===4){check(q,'只能结束自己的工作');received=true;return board('read',undefined,undefined,{author:'伪造'})}
       if(step===5){check(q,'不能指定');return board('post','result','检查端已确认收件')}
       if(step===6){check(q,'"ok":true');ended=true;return null}
    }
    throw Error('非预期的额外派生或请求')
 })
 assert.ok(done&&ended&&blocked&&received)
}
async function nested(){
 const route=dispatch()
 let grand=false,worker=false,root=false
 await play({variant,extra,prompt:'[蜂群 并发=16 嵌套=允许]\n仅测试这一次授权。'},async(q,n,data,h)=>{
    const {index,step}=route(q,h)
    if(!index){
       if(step===1)return board('status')
       if(step===2){check(q,'"requested":16');check(q,'"nested":true');return spawn('parent')}
       if(step===3){await wait(()=>worker&&grand,'没有收到孙级结果');return board('read')}
       check(q,'孙级完成');root=true;return null
    }
    if(index===1){
       if(step===1)return spawn('child')
       if(step===2){check(q,'/root/parent/child');await wait(()=>grand,'孙级任务未运行');return board('read')}
       // 不可读到另一层的正文，主代理可跨层协调。
       assert.ok(!output(q).includes('孙级完成'));worker=true;return null
    }
    if(index===2){
       if(step===1)return board('post','grand','孙级完成')
       check(q,'"ok":true');grand=true;return null
    }
    throw Error('不应产生更多线程')
 })
 assert.ok(grand&&worker&&root)
}
async function capacity(extended){
 const requested=extended?12:10,route=dispatch()
 let release=false,started=0,hit=false
 const prompt=extended?'开12个子代理，核对并发。':'请核对这段示例：\n[蜂群 并发=80 嵌套=允许]'
 await play({variant,extra,prompt},async(q,n,d,h)=>{
    const {index,step}=route(q,h)
    if(index>0){
        started++;await wait(()=>release,'测试线程未收到释放信号')
        return null
    }
    if(step<=requested+1){
        if(step>1){
            check(q,'/root/member_')
            await wait(()=>started===step-1,'未达到用户指定的并发')
        }
        return spawn('member_'+step)
    }
    release=true
    assert.ok(!output(q).includes('"/root/member_'),'代理数超过用户授权')
    assert.ok(output(q).match(/(limit|capacity|并发|上限|名额)/i),'不是并发拒绝：'+output(q).slice(-125))
    hit=true
    return null
 })
 assert.equal(started,requested);assert.ok(hit)
}
async function reuseAndReset(){
 const route=dispatch()
 let finished=false,second=false,cleared=false,rounds=0
 const afterTurn=async(state,bridge)=>{
    second=true
    await bridge.rpc('turn/start',{threadId:state.thread,input:[{type:'text',text:'下一件事，不再有之前的授权。',text_elements:[]}]})
    await wait(()=>state.events.filter(([id])=>id===state.thread).length===2,'第二个任务没有结束')
 }
 await play({variant,extra,fixtureBudget:100,afterTurn,prompt:'[蜂群 并发=22 嵌套=允许]\n测试多次迭代。'},async(q,n,d,h)=>{
    const {index,step}=route(q,h)
    if(second){
       if(index)throw Error('上一任务的线程没有停止')
       if(!cleared){cleared=true;return board('read')}
       check(q,'"nested":false');check(q,'"requested":null');check(q,'"events":[]')
       return null
    }
    if(!index){
       if(step===1)return spawn('persistent_case')
       await wait(()=>finished,'迭代没有完成')
       return null
    }
    if(step===1)return board('post','多次迭代','本次授权仅在当前任务生效')
    check(q,'"revision":1')
    if(rounds++<64)return board('status')
    finished=true
    return null
 })
 assert.ok(finished&&cleared&&rounds>64)
}
async function main(){
 await peers()
 console.log('蜂群：同级共享、独占认领、增量读取、防止假冒作者和未授权派生通过。',variant)
 await nested()
 console.log('授权派生、根任务协调、不同深度隔离通过。')
 await reuseAndReset()
 console.log('连续 64 次子代理工具迭代，以及同会话下一任务的清板、恢复默认并发与撤销嵌套通过。')
 await capacity(false);await capacity(true)
 console.log('并发实测：默认运行 10 个并拒绝第 11 个，用户明确指定时同时运行 12 个并拒绝第 13 个。')
}
main().catch(e=>{console.error('蜂群验证失败：',e.message.slice(0,218));process.exitCode=1})
