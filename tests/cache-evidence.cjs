'use strict'
// 模拟四种上游计量：未给明细、空明细、明确零读取和有缓存读取。关闭路由也要分清。
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path')
const {play}=require('./read-wire-kit.cjs')
const {Runtime}=require('./rust-runtime-kit.cjs')
const variant=process.argv.includes('--custom')?'custom':'official'
function meter(n){
 const input=18000+n*200
 return {input_tokens:input,output_tokens:20,total_tokens:input+20,
     input_tokens_details:[undefined,null,{cached_tokens:0},{cached_tokens:17408}][n-1]}
}
function transformations(n){
  const removed=reason=>({type:'reasoning',id:'private-test-marker',action:'removed',reason})
  return [undefined,null,[],[removed('prefix_mismatch'),removed('prefix_mismatch'),removed('turn_boundary'),removed('model_mismatch'),
    removed('private-other-label'),{type:'message',action:'removed'},{type:'reasoning',action:'changed'},null]][n-1]
}
async function check(watch,diagnose){
 const state=await play({variant,prefs:{routeMonitor:watch,cacheDiagnostics:diagnose},meter,transformations,
    prepare(d){fs.writeFileSync(path.join(d.cwd,'text.txt'),'测量无关的合成工具结果。'.repeat(2))}},
   (_,n)=>n<4?{name:'studio_read',args:{paths:['text.txt']}}:null)
 const folder=path.join(state.folder,'live-compact/usage-v1')
 const events=fs.readdirSync(folder).filter(f=>f.endsWith('.jsonl')).flatMap(f=>
   fs.readFileSync(path.join(folder,f),'utf8').trim().split(/\r?\n/).filter(Boolean).map(JSON.parse))
 events.sort((a,b)=>a.input-b.input)
 assert.equal(events.length,4)
 assert.deepEqual(events.map(o=>o.cacheReported),[false,false,true,true])
 assert.deepEqual(events.map(o=>o.cached),[0,0,0,17408])
 assert.ok(events.every(o=>!!o.route===watch&&!!o.cache===diagnose),'开关关闭时不得额外记录路由或指纹')
 assert.ok(!JSON.stringify(events).includes('private-'),'未过滤服务端的私有内容')
assert.ok(!events.some(o=>o.route?.reasoningRemoved),'推理移除不属于路由元数据')
if(diagnose){
  assert.deepEqual(events.map(o=>o.cache?.reasoningRemoved),[undefined,undefined,{prefix:0,model:0,boundary:0,other:0},{prefix:2,model:1,boundary:1,other:1}])
}
const t=new Runtime('measure-cache')
 t.save(events)
 const report=t.usage('--days','2','--requests')
 const a=report.总计
const removal=report.缓存健康.推理移除
assert.equal(removal.未报告请求,diagnose?2:4)
assert.equal(removal.涉及请求,diagnose?1:null)
assert.equal(removal.明细?.前缀不符,diagnose?2:undefined)
assert.equal(removal.明细?.移除条目,diagnose?5:undefined)
assert.deepEqual(t.usage('--days','2','--brief').推理移除,removal)
assert.equal(report.逐响应.filter(x=>x.推理移除?.移除条目===0).length,diagnose?1:0)
 assert.equal(a.缓存命中率百分比,null,'缺少字段不得补零，也不能缩小命中率的分母')
 assert.equal(a.缺少缓存读数,2)
 assert.equal(a.未知缓存输入,18200+18400)
 assert.equal(a.零命中,1)
 assert.equal(a.未命中输入,18600+18800-17408)
 assert.equal(a.输入,a.缓存读取+a.未命中输入+a.未知缓存输入)
 const missing=report.逐响应.filter(x=>x.未命中输入==null)
 assert.equal(missing.length,2)
 assert.ok(missing.every(x=>x.缓存读取==null&&x.异常===false&&x.命中率百分比==null))
 assert.equal(report.缓存异常.filter(v=>v.缓存读取===0).length,1)
 assert.deepEqual(t.usage('--days','2','--uncached','--top','2').逐响应.map(x=>x.未命中输入),[18600,1392])
 assert.equal(t.usage('--days','2','--brief').总计.未知缓存输入,a.未知缓存输入)
 const page=t.call('studio_view',{view:'cache',state:{period:'week'}})
 assert.ok(page.html.includes('2 条响应没有缓存明细')&&page.html.includes('36,600'))
 assert.ok(page.html.includes('推理条目移除')&&page.html.includes(diagnose?'前缀不符':'没有可用报告'))
if(watch){
    const route=t.route({range:'24h',role:'all'}).report
    assert.equal(route.all.total,4)
 }
 console.log('计量回环通过',JSON.stringify({variant,watch,diagnose,n:a.请求,unknown:a.缺少缓存读数,zero:a.零命中}))
}
async function main(){
 await check(true,true)
 await check(false,true)
 await check(true,false)
  await check(false,false)
}
main().catch(e=>{console.error('缓存计数回环失败',e.message.slice(0,195),e.stack.split('\n').filter(s=>s.includes('cache-evidence')).join('\n').slice(0,210));process.exitCode=1})
