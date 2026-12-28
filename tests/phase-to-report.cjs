'use strict'
// 端到端核对：使用与双端回环完全相同的响应记录。没有补字段、换时间戳或重造阶段回执。
const assert = require('node:assert/strict')
const {Runtime,day} = require('./rust-runtime-kit.cjs')
const variant = process.argv.includes('--custom') ? 'custom' : 'official'
const phase = row => row.cache?.budget?.phase
const sum = (rows,fn) => rows.reduce((total,x)=>total+fn(x),0)
const checked = new Set()

async function after({variant,scenario,rows}) {
  const app = new Runtime('phase-bridge',{historyIndex:false,autoProbe:false})
  const samples = rows.filter(x=>x.kind==='sample' && (x.role==='main'||x.role==='agent'))
  assert.ok(samples.length>0,'没有收到回环服务的普通响应')
  assert.ok(samples.every(x=>x.client===variant),'回环服务的客户端标识不符')
  const days = Object.groupBy(rows,row=>day(row.at))
  const dates = Object.keys(days).sort()
  for (const d of dates) app.save(days[d],d)
  const focus = {period:'custom',from:dates[0],to:dates.at(-1)}
  const report = app.query(focus).缓存健康.压缩收益
  for (const [title,role] of [['合计',null],['主会话','main'],['子代理','agent']]) {
    const raw = samples.filter(x=>!role||x.role===role)
    const unique = [...new Map(raw.map(x=>[x.response,x])).values()]
    const recorded = unique.filter(phase)
    const m = report[title]
    const label = variant+' '+scenario+' '+title
    assert.equal(m.记录异常,0,label+'：实际引擎回执被界面判为异常')
    assert.equal(m.已观察,recorded.length,label+'：观察请求数错误')
    assert.equal(m.未提供,unique.length-recorded.length,label+'：未提供和未发生混淆')
    if (!recorded.length) {
      assert.equal(m.已缩短,null,label+'：无数据不能显示压缩次数为零')
      continue
    }
    for (const [state,key] of Object.entries({none:'未发生',saved:'仅存笔记',skipped:'跳过',failed:'失败',projected:'已缩短'})) {
      assert.equal(m[key],recorded.filter(r=>phase(r).state===state).length,label+'：'+key+'次数错误')
    }
    const shrunk = recorded.filter(r=>phase(r).state==='projected')
    const paired = shrunk.filter(r=>phase(r).observation==='paired'&&r.cacheReported===true)
    assert.equal(m.缩短件数,sum(shrunk,r=>phase(r).count),label+'：重复计入旧预览')
    assert.equal(m.估算少带Token,shrunk.length?sum(shrunk,r=>phase(r).saved):null)
    assert.equal(m.估算重建Token,shrunk.length?sum(shrunk,r=>phase(r).rewrite):null)
    assert.equal(m.配对.样本,paired.length,label+'：跨域或无缓存读数的响应不应对账')
    if (paired.length) {
      assert.equal(m.配对.本次输入,sum(paired,r=>r.input))
      assert.equal(m.配对.本次未命中,sum(paired,r=>r.input-r.cached))
      assert.equal(m.配对.前次未命中,sum(paired,r=>phase(r).beforeInput-phase(r).beforeCached))
    }
    const recovered = recorded.filter(r=>phase(r).payback==='reached')
    assert.equal(m.估算回本.首次回本??0,recovered.length,label+'：估算回本应按首次标记计数')
  }
  const html = app.call('studio_view',{view:'cache',state:focus}).html
  if (report.合计.已观察>0) {
    assert.ok(html.includes('阶段压缩收益（估算）'),'缓存页没有实际阶段数据')
    assert.ok(html.includes('主会话：'),'缓存页缺少主会话行')
  }
  if (scenario==='active') assert.ok(report.主会话.已缩短>0,'没有贯通真实阶段压缩到诊断页的正例')
  if (scenario==='b14Off') assert.equal(report.合计.已观察,0)
  checked.add(scenario)
}

module.exports={after}
if (require.main===module) require('./stage-economics.cjs').run({variant,after}).then(()=>{
  assert.ok(checked.has('active') && checked.has('b14Off'),'没有同时验证 B14 开和关')
  console.log('同批真实回执与缓存诊断逐项一致：'+variant+'，'+checked.size+' 个场景。')
}).catch(err=>{console.error(err.stack);process.exitCode=1})
