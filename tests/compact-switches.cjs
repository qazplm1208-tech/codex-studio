'use strict'
// 让真实设置运行时和常驻归档进程共用一份试验配置。只在测试目录创建合成原件，不启动模型。
const assert = require('node:assert/strict')
const path = require('node:path')
const fs = require('node:fs')
const {Runtime} = require('./rust-runtime-kit.cjs')
const {root, program, sha, unpack, connection, recordTestProgram} = require('./rust-archive-kit.cjs')
const {reviewed} = require('../scripts/check-compact.cjs')

async function run() {
  const ctx = new Runtime('compact-revisions', {
    mode: 'hybrid', midTurn: false, deduplicate: false, earlyPreview: true,
    studioRevisions: {B11:false, B13:false, X99:{value:'未识别的旧设置'}}
  })
  const original = JSON.parse(fs.readFileSync(ctx.prefs, 'utf8'))
  const exe = path.join(ctx.root, program)
  fs.copyFileSync(path.join(root, program), exe, fs.constants.COPYFILE_EXCL)
  recordTestProgram(exe)
  const thread = 'switch_local_301'
  const turn = 'synthetic_turn_one'
  let host = connection(exe, ctx.live)
  const status = () => host.send({type:'status',thread})
  const invoke = (args,extra={}) => host.send({type:'archive',thread,turn,arguments:args,...extra})
  const tool = async args => unpack(await invoke(args))
  const active = new Set()
  async function toggle(id,on) {
    ctx.command(['revision',on ? 'on':'off',id])
    if (on) active.delete(id)
    else active.add(id)
    const settings = (await status()).options.studioRevisions
    assert.equal(settings.B11,false)
    for (const key of ['B14','B15','B16','B17','B18','B19','B20','B23','B24']) {
      assert.equal(settings[key],!active.has(key),'常驻归档未正确热切换 '+key)
    }
    const stored = JSON.parse(fs.readFileSync(ctx.prefs,'utf8')).studioRevisions
    assert.equal(stored.B13,false,'旧版等待偏好被覆盖')
    assert.deepEqual(stored.X99,original.studioRevisions.X99)
  }
  try {
    const initial = await status()
    assert.equal('v'+initial.version.upstreamReviewed,reviewed.tag)
    assert.equal(initial.version.active,initial.version.bundled)
    for (const id of ['B14','B15','B16','B17','B18','B19','B20','B23','B24']) await toggle(id,false)
    for (const id of ['B19','B15','B20','B24','B17','B23','B18','B16','B14']) await toggle(id,true)
    const query = 'QA_Needle_Marker_007'
    const prefix = '明文回读合成行🪐'.repeat(3050)
    const raw = '合成首行\n'+prefix+query+' 值=0.0100 ms\n末行'
    const row = {id:'read_probe_01',index:0,name:'read_file',read:true,group:1,round:1,
      text:raw,prefix:100000,signature:sha(raw).slice(0,32),bytes:Buffer.byteLength(raw)}
    await host.send({type:'capture',thread,turn,rows:[row]})
    const project = await host.send({type:'project',thread,turn,model:'gpt-6.3-astra',group:1,round:1,
      total:155000,window:210000,wire:2,budget:{v:1,anchor:null},rows:[row]})
    assert.equal(project.edits?.length,1,'没有建立可独立回查的入站归档')
    const ref = (await tool({action:'list'})).items[0].ref
    // 模拟已成功完成的压缩；专用回环测试另验引擎何时实际发包。
    const pick = {type:'evidence',wire:2,thread,turn:sha('test window'),
      rows:[{name:row.name,id:row.id,bytes:row.bytes,source:sha(raw),read:true}]}
    assert.equal((await host.send(pick)).saved,1)
    assert.equal((await host.send(pick)).saved,0,'重复事件不应重复建立索引')
    const list = await tool({action:'list'})
    const proof = list.evidence?.[0]?.ref
    assert.match(proof,/^proof:[0-9a-f]{32}$/)
    const normal = await tool({action:'read',target:ref,query})
    const direct = await tool({action:'read',target:proof,query})
    assert.deepEqual(direct.hit,normal.hit)
    assert.equal(direct.hit.line,2)
    assert.equal(direct.hit.matchColumn,prefix.length+1)
    assert.ok(direct.hit.text.includes(query+' 值=0.0100 ms'))
    assert.ok(direct.hit.text.length+direct.text.length<=12000)
    const counters = await status()
    assert.equal(counters.economicReads,1,'两个别名不应把同一来源计两次')
    assert.equal(counters.reads,2,'每次实际回读都必须使阶段快照失效')
    await toggle('B15',false)
    assert.equal((await tool({action:'read',target:proof,query})).hit,undefined)
    await toggle('B19',false)
    assert.equal((await invoke({action:'read',target:proof})).success,false)
    assert.equal((await tool({action:'list'})).evidence,undefined)
    await toggle('B15',true)
    assert.equal((await tool({action:'read',target:ref,query})).hit.matchColumn,prefix.length+1)
    await host.stop()
    host = connection(exe,ctx.live)
    assert.equal((await invoke({action:'read',target:proof})).success,false,'重开后绕过了已关闭的回查开关')
    await toggle('B19',true)
    assert.equal((await invoke({action:'read',target:proof},{thread:'switch_other_302'})).success,false)
    assert.equal((await invoke({action:'read',target:proof},{agent:true})).success,false)
    assert.deepEqual((await tool({action:'read',target:proof,query})).hit,normal.hit)
    assert.deepEqual(JSON.parse(fs.readFileSync(ctx.prefs,'utf8')),original)
    console.log('通过：九项热切换、旧偏好、跨开关和重开回查、同一来源计一次、线程隔离。')
  } finally {
    await host.stop()
  }
}
run().catch(err=>{console.error(err.stack);process.exitCode=1})
