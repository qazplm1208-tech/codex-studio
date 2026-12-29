'use strict'
// 只在 Runtime 自建的空白试装内读取页面。不发起任何浏览器、账号、选窗或键鼠操作。
const assert=require('node:assert/strict')
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto')
const {Runtime}=require('./rust-runtime-kit.cjs')
const {recordTestProgram}=require('./rust-archive-kit.cjs')
const fresh=(label,settings={})=>new Runtime('computer-'+label,{
  quietComputer:true,backgroundWeb:true,backgroundControls:true,
  autoProbe:false,historyIndex:false,...settings
})
function view(trial){
  const {html}=trial.call('studio_view',{view:'computer',state:{}})
  const columns=[...html.matchAll(/<div class="stat"><span class="label">([^<]+)<\/span><strong>([^<]*)<\/strong><small>([^<]*)<\/small><\/div>/gu)]
  assert.deepEqual(columns.map(c=>c[1]),['Codex 内置浏览器','临时 Edge','指定后台窗口'])
  assert.match(columns[1][3],/不共享登录/)
  assert.doesNotMatch(columns[0][2],/已连接|已就绪|可用|已授权/)
  assert.doesNotMatch(html,/全部暂停|工具可以使用|网页不继承日常浏览器|允许前台工具|已登录|代填密码/)
  assert.ok(!html.includes('studio_bind'),'普通状态页不得包含待授权目标')
  return {html,access:columns[0][2],edge:columns[1][2],desk:columns[2][2]}
}

// 没有官方程序目录和受核验的内置通道。普通 Edge 存在也不能推断当前会话已接通。
const lab=fresh('legacy')
const prior=view(lab)
assert.equal(prior.access,'已拦截')
assert.equal(prior.desk,'未授权')
assert.match(prior.html,/不打扰工作已开启。桌面、真实键鼠和外部浏览器的前台操作仍受限/)
assert.match(prior.html,/尚未核验此官方版本或运行组件/)
assert.match(prior.html,/暂停后台操作只影响临时 Edge 和指定后台窗口/)
assert.ok(prior.html.includes('暂无选窗请求'))
lab.call('studio_halt',{mode:'pause',accept:true})
const paused=view(lab)
assert.equal(paused.access,prior.access)
assert.equal(paused.edge,'已暂停')
assert.equal(paused.desk,'已暂停')
assert.match(paused.html,/恢复后台操作/)
assert.match(paused.html,/窗口授权已撤销.*内置网页不受影响/)
lab.call('studio_halt',{mode:'resume',accept:true})
assert.equal(view(lab).html,prior.html)

lab.settings({backgroundWeb:false})
const noEdge=view(lab)
assert.equal(noEdge.access,prior.access)
assert.equal(noEdge.edge,'已关闭')
assert.equal(noEdge.desk,prior.desk)
lab.settings({backgroundControls:false})
assert.equal(view(lab).desk,'已关闭')
for (const enabled of [false,true,'无效设置']) {
  const t=fresh('guard',{studioRevisions:{B09:enabled}})
  const {access,html}=view(t)
  assert.equal(access,'已拦截','仅打开开关不代表安装环境已经通过核验')
  if(enabled===true)assert.match(html,/尚未核验此官方版本或运行组件/)
  else assert.match(html,/未开启.*无法确认当前配置/)
}
assert.equal(view(fresh('malformed',{quietComputer:'无效设置'})).access,'已拦截')

// 只检查另一份无工具的合成配置如何措辞；不关闭现有程序中的保护。
const original=view(fresh('stock',{quietComputer:false}))
assert.equal(original.access,'原版权限')
assert.match(original.html,/不打扰工作已关闭/)
assert.match(original.html,/不代表已获授权.*新开对话/)
assert.doesNotMatch(original.html,/桌面、真实键鼠和外部浏览器的前台操作仍受限/)

// 两个官方组件长度相同，版本、原包摘要、组件摘要必须属于同一行。
const releases=[
  ['26.1218.6710.0','d98ac5f5b85e76103f81706838c31a6efb944c6ae358f1cfad10b2970bbdf912','82f677499795b69f6c2e00f6421229901bfbb972ef2aa46a05f8a7bfdaf24f8c'],
  ['26.1218.14179.0','616b57398349bc3585363302bf6033517cb80a796fa4b2ee545b9415c12f2fd4','1746c6eb93fce7b777249ad3085890ec73d55d5c9ca4b7dcf0e23759ad6edda0']
]
const size=28991280
function component(trial,source){
  const dir=path.join(trial.root,'app/resources/cua_node/bin'),file=path.join(dir,'node_repl.exe')
  fs.mkdirSync(dir,{recursive:true})
  if(source)fs.copyFileSync(source,file,fs.constants.COPYFILE_EXCL)
  else fs.writeFileSync(file,'仅用作长度与摘要反例',{flag:'wx'})
  recordTestProgram(file)
  return file
}
function inspect(trial,version,sha256,source='official-msix-x64'){
  const before=fs.readFileSync(trial.prefs)
  fs.writeFileSync(path.join(trial.root,'app/studio-version.json'),JSON.stringify({source,version,sha256}))
  const result=view(trial)
  assert.deepEqual(fs.readFileSync(trial.prefs),before,'核验版本不能改写 B09 或其他设置')
  return result
}
function blocked(result){
  assert.equal(result.access,'已拦截')
  assert.match(result.html,/尚未核验此官方版本或运行组件/)
}
const wrong=fresh('node'),file=component(wrong)
blocked(inspect(wrong,releases[1][0],releases[1][1]))
fs.truncateSync(file,size)
for(const [version,sha] of releases)blocked(inspect(wrong,version,sha))

// 可选参数只接收已核验后单独提取的两份文件。作为二进制数据读取，绝不启动该组件。
const option=process.argv.indexOf('--verified-nodes')
if(option!==-1){
  const folder=process.argv[option+1]
  assert.ok(folder&&path.isAbsolute(folder),'请指定已核验组件夹具的绝对目录')
  for(const [v,packageSha,digest] of releases){
    const src=path.join(folder,v+'.node.bin'),stat=fs.lstatSync(src)
    assert.ok(stat.isFile()&&!stat.isSymbolicLink()&&stat.size===size)
    assert.equal(crypto.hash('sha256',fs.readFileSync(src)),digest,'组件夹具摘要不匹配')
    const trial=fresh('identity')
    component(trial,src)
    for(const [version] of releases)for(const [origin,sha] of releases){
      const result=inspect(trial,version,sha)
      if(version===v&&origin===v){
        assert.equal(result.access,'仅限网页')
        assert.match(result.html,/需当前会话支持/)
        assert.equal(result.desk,prior.desk)
        assert.equal(result.edge,prior.edge)
      }else blocked(result)
    }
    blocked(inspect(trial,'unknown',packageSha))
    blocked(inspect(trial,v,packageSha,'other'))
    const held=fresh('disabled',{studioRevisions:{B09:false}})
    component(held,src)
    const result=inspect(held,v,packageSha)
    assert.equal(result.access,'已拦截')
    assert.match(result.html,/未开启.*无法确认当前配置/)
  }
  console.log('B09 两份官方组件：2 组原配、6 组交叉、未知来源和版本、关闭例外及设置不变均通过。')
}
console.log('电脑操作页通过：缺少内置通道、配置异常与原版权限明确区分；临时 Edge 和指定窗口暂停、恢复、关闭互不冒充。')
