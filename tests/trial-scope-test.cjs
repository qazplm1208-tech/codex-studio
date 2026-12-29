'use strict'
// 所有对照均在私有试验目录，连“外部目标”也用本次生成的数据。
const {test}=require('node:test')
const assert=require('node:assert/strict')
const fs=require('node:fs'),path=require('node:path'),cp=require('node:child_process')
// 验收本身必须执行回收；调试保留开关只控制其他试验，不能令本用例失真。
delete process.env.STUDIO_KEEP_TEST_FIXTURES
delete process.env.STUDIO_TEST_SLOT
const {makeTrial,releaseTrial,recordTestProgram,withTestSlot}=require('./trial-scope.cjs')
const tmp=path.join(__dirname,'.tmp')
function run(source,env={},timeout=10000){
  return cp.spawnSync(process.execPath,['-e',
    'const {makeTrial}=require("./trial-scope.cjs"),fs=require("node:fs");'+source],{
    cwd:__dirname,env:{SystemRoot:process.env.SystemRoot,...env},encoding:'utf8',windowsHide:true,timeout})
}

for(const [name,end,code] of [['正常完成','',0],['异常退出','throw Error("模拟失败")',1],['主动中止','process.exit(130)',130]]){
  test(name+'只释放本进程创建的目录',()=>{
    const other=makeTrial('same-name')
    const r=run('const d=makeTrial("same-name");fs.writeFileSync(d+"/download.part","只供测试");console.log(d);'+end)
    assert.equal(r.status,code)
    assert.ok(r.stdout.trim().startsWith(tmp))
    assert.ok(!fs.existsSync(r.stdout.trim()))
    assert.ok(fs.existsSync(other))
    releaseTrial(other)
  })
}
test('套件能回收超时子进程留下的试验槽',()=>{
  let dir,slot
  const r=withTestSlot({},env=>{
    slot=path.join(tmp,env.STUDIO_TEST_SLOT.split('/')[0])
    const child=run('const d=makeTrial("timeout");fs.writeFileSync(d+"/first","模拟");console.log(d);setInterval(()=>{},1000)',env,1800)
    dir=child.stdout.trim()
    return child
  })
  assert.equal(r.error?.code,'ETIMEDOUT')
  assert.ok(dir.startsWith(slot+path.sep))
  assert.ok(!fs.existsSync(dir)&&!fs.existsSync(slot))
})
test('不接受伪造的目录名、父槽或旧目录',()=>{
  for(const name of ['','../foo','C:bar','a/b','..','a\\b'])assert.throws(()=>makeTrial(name))
  assert.throws(()=>releaseTrial(tmp),/非本次/)
  assert.notEqual(run('makeTrial("bad")',{STUDIO_TEST_SLOT:'../../elsewhere'}).status,0)
})
test('硬链接只释放本次名字；目录联接不能删除目标',()=>{
  const retained=makeTrial('retained')
  const disposable=makeTrial('use')
  const source=path.join(retained,'fixed.exe')
  const file=path.join(disposable,'copy.exe')
  fs.writeFileSync(source,'原有内容')
  fs.linkSync(source,file)
  recordTestProgram(file)
  fs.symlinkSync(retained,path.join(disposable,'shortcut'),'junction')
  releaseTrial(disposable)
  assert.equal(fs.readFileSync(source,'utf8'),'原有内容')
  assert.equal(fs.statSync(source).nlink,1)
  releaseTrial(retained)
})
test('试验目录被替换时停止，保留替代品',()=>{
  const a=makeTrial('identity'), b=makeTrial('identity-old')
  const owner=path.join(b,'original')
  fs.renameSync(a,owner)
  fs.mkdirSync(a)
  const f=path.join(a,'changed')
  fs.writeFileSync(f,'保留')
  assert.throws(()=>releaseTrial(a),/替换/)
  assert.equal(fs.readFileSync(f,'utf8'),'保留')
  fs.unlinkSync(f);fs.rmdirSync(a)
  releaseTrial(b)
})
test('登记的程序被换入时保留整组，不误删新文件',()=>{
  const a=makeTrial('swapped'),b=makeTrial('park')
  const exe=path.join(a,'test.exe')
  fs.writeFileSync(exe,'原文件')
  recordTestProgram(exe)
  fs.renameSync(exe,path.join(b,'before'))
  fs.writeFileSync(exe,'后来放入')
  assert.throws(()=>releaseTrial(a),/替换/)
  assert.equal(fs.readFileSync(exe,'utf8'),'后来放入')
  fs.unlinkSync(exe);fs.rmdirSync(a);releaseTrial(b)
})
