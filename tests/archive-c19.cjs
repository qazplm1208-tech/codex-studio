'use strict'
// 只共用本次创建的隔离数据库。c19 → 本版 → c19 → 本版，不接触两个版本的用户资料。
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const {Lab,program,root,unpack,sha,recordTestProgram} = require('./rust-archive-kit.cjs')
const old = process.env.STUDIO_C19_ROOT
assert.ok(old,'请提供已核验的 c19 独立试用目录 STUDIO_C19_ROOT')
const version = JSON.parse(fs.readFileSync(path.join(old,path.dirname(program),'package.json'),'utf8')).version
assert.equal(version,'0.177.4-c19','跨版本验证必须使用 c19')
const lab = new Lab('archive-upgrade',root)
const now = lab.exe
const before = path.join(path.dirname(now),'c19.exe')
fs.copyFileSync(path.join(old,program),before,fs.constants.COPYFILE_EXCL)
recordTestProgram(before)
const thread = 'qa_archive_upgrade_029'
const prefs = {mode:'hybrid',midTurn:false,deduplicate:false,earlyPreview:true,ingressMinTokens:0}
const marker = 'SYNTH_PRIVATE_LABEL_2104'
const segment = '回读编号🌙'.repeat(13333)
const needle = marker+' 9007199254740993 0.0100 ms'
const original = i => '第'+i+'批\n'+segment+needle+'\n结束'+i
const ids = []
const source = i => sha('read-only-source-'+i).slice(0,32)
let verifiedPreview
const list = () => lab.request({type:'list',thread})

// 比较同一原件：从第 1 页开始，累加到模型第一次能看到完整证据为止。
async function toHit() {
  let offset = 1, column = 1, bytes = 0, seen = ''
  for (let pages=1; pages<=16; pages++) {
    const packet = await lab.request({type:'archive',thread,turn:'locator',
      arguments:{action:'read',target:ids[0],query:marker,offset,column}})
    const page = unpack(packet)
    bytes += Buffer.byteLength(packet.archive)
    seen += page.text.replace(/^L2  /,'')
    if (seen.includes(needle) || page.hit?.text.includes(needle)) {
      return {pages,bytes}
    }
    assert.ok(page.nextOffset && page.nextColumn>column,'查询在命中前中断')
    offset = page.nextOffset
    column = page.nextColumn
  }
  assert.fail('翻页仍未命中')
}
async function write(i) {
  const text = original(i)
  const row = {id:'record_'+i,index:0,group:1,round:1,name:'read_file',read:true,
    text,bytes:Buffer.byteLength(text),signature:sha(text).slice(0,32),prefix:124000,
    source:source(i),verified:lab.exe===now}
  const turn = 'turn_'+i
  await lab.request({type:'capture',thread,turn,rows:[row]})
  const packet = await lab.request({type:'project',wire:2,thread,turn,rows:[row],model:'gpt-6.3-astra',
    group:1,round:1,window:320000,total:180000,budget:{v:1,anchor:null}})
  assert.equal(packet.edits?.length,1,'应为新增的工具结果建立归档')
  if (lab.exe===now) verifiedPreview=packet.edits[0].text
  const saved = (await list()).find(a=>a.callId===row.id)
  assert.ok(saved?.ref)
  ids.push(saved.ref)
}
async function reopen(exe) {
  await lab.close()
  lab.exe = exe
  const live = exe === now
  lab.configure({...prefs,studioRevisions:{B11:false,B15:true,B16:true,B17:true}})
  const status = await lab.request({type:'status',thread})
  assert.equal(status.options.studioRevisions.B11,false)
  assert.equal(status.options.studioRevisions.B17,live ? true : undefined)
  assert.equal((await list()).length,ids.length,'升级或回退不应丢失已存记录')
  for (const [i,id] of ids.entries()) {
    assert.equal(await lab.raw(thread,id),original(i),'跨版分页回读必须保持完整')
    const args = {action:'read',target:id,query:marker}
    const page = unpack(await lab.request({type:'archive',thread,turn:'verify_'+i,arguments:args}))
    assert.equal(page.hit?.matchColumn,live ? segment.length+1 : undefined,'应使用当前程序的查询语义')
    if (live) assert.ok(page.hit.text.includes(needle))
    const other = await lab.request({type:'archive',thread:'qa_archive_upgrade_other',arguments:args})
    assert.equal(other.success,false,'历史记录不得跨线程')
  }
}
async function run() {
  try {
    await reopen(before)
    await write(0)
    const prior = await toHit()
    await reopen(now)
    const current = await toHit()
    assert.equal(current.pages,1)
    assert.ok(current.bytes<=2048,'只为定位远端命中，不应附带无关的整页行首')
    assert.ok(prior.pages>1 && current.bytes<prior.bytes)
    await write(1)
    await reopen(before)
    await write(2)
    await reopen(now)
    // 旧版可以完整读回新版原件，但只有新版按来源核验过的第二份预览有复用凭证。
    const probes=ids.map((_,i)=>({index:i,id:'record_'+i,name:'read_file',read:true,source:source(i),
      bytes:Buffer.byteLength(original(i)),signature:sha(original(i))}))
    const recovered=await lab.request({type:'replayReads',thread,wire:2,rows:probes})
    assert.deepEqual(recovered.edits,[{index:1,id:'record_1',text:verifiedPreview}])
    const last = await lab.request({type:'status',thread})
    assert.equal(last.stats.count,3)
    const seen = lab.query(db=>db.prepare('SELECT payload FROM archive').all())
    assert.equal(seen.length,3)
    assert.ok(seen.every(x=>!Buffer.from(x.payload).includes(Buffer.from(marker))),'原件必须保持加密')
    console.log('c19 → 本版 → c19 → 本版：三份合成原件逐字吻合、按版本回读、线程隔离通过。')
    console.log(JSON.stringify({命中列:segment.length+1,旧版:prior,本版:current,口径:'读到完整证据所需页数和 UTF-8 回执字节数'}))
  } finally {
    await lab.close()
  }
}
run().catch(err=>{console.error(err.stack);process.exitCode=1})
