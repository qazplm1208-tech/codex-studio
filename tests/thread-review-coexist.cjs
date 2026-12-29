'use strict'
// 同一线程同时开启工具评价和范围代审：互不代授权限、互不借票，也不把内部审查当成工具调用。
const {assert,fs,path,variant,via,run,one,scan,main,initial,modified,body,read,marker,ok,input,proposal}=require('./thread-review-kit.cjs')
const vote=tool=>input({name:'studio_rate_tool',args:{tool,score:4,issue:'useful',improve:'keep'}})
const stats=(d)=>{
 const dir=path.join(d.ctl.home,'tool-reviews-v1')
 const f=path.join(dir,'totals.json')
 assert.equal(fs.realpathSync.native(f),f)
 const raw=fs.readFileSync(f,'utf8')
 for(const key of [d.thread,d.cwd,main,marker,'studio_scope','范围','studio_propose_scope','studio_rate_tool'])assert.ok(!raw.includes(key))
 const rows=JSON.parse(raw).rows
 return rows.map(r=>[r.tool,r.calls,r.scores.reduce((n,v)=>n+v,0)]).sort((a,b)=>a[0]-b[0])
}
async function test(){
 const {audit,d}=await run({choice:'agent',usage:true,prefs:{studioRevisions:{B29:true,N01:false}},
   steps({n,d,text,p}){
    if(n===1){assert.ok(JSON.stringify(p).includes('studio_rate_tool'));return scan()}
    if(n===2){assert.deepEqual(stats(d),[[3,1,0]]);return vote('studio_read')}
    if(n===3){assert.ok(text.includes('已记入本机'));return proposal([[main,'update']])}
    if(n===4){
      assert.deepEqual(stats(d),[[3,1,1]],'不应把范围提案或其内部审核记为另一个工具')
      return one()
    }
    if(n===5){
      assert.equal(read(d,main),body.replace(initial,modified))
      assert.deepEqual(stats(d),[[2,1,0],[3,1,1]])
      return vote('apply_patch')
    }
    if(n===6){
      assert.ok(text.includes('已记入本机'))
      assert.deepEqual(stats(d),[[2,1,1],[3,1,1]])
      return
    }
    throw Error('发生了非预期的额外调用')
   },
   review({p,name,data}){
     assert.ok(['scope','change'].includes(name))
     assert.ok(!JSON.stringify(data).includes('studio_rate_tool')&&!JSON.stringify(data).includes('tool-reviews-v1'))
     assert.ok(!JSON.stringify(p).includes('studio_propose_scope'))
     return ok()
   }
 })
 assert.deepEqual([audit.main,audit.asks,audit.change,audit.scope,audit.progress],[6,0,1,1,0])
 console.log('同轮评价、代审与匿名用量分离',JSON.stringify({variant,via,calls:stats(d),audit}))
}
test().catch(e=>{console.error('两种可选能力联调未通过',e.message.slice(0,142),e.stack.split('\n').filter(l=>l.includes('thread-review')).slice(0,3));process.exitCode=1})
