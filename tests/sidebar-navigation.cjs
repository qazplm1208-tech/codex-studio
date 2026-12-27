// 只用模拟的原版导航行测试本机跳转判定；真实窗口另在隔离桌面上验收。
'use strict'
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')

const source = fs.readFileSync(path.join(__dirname, '../crates/studio-rs/resources/sidebar.js'), 'utf8')
const begin = source.indexOf('async function openLocalThread(')
const end = source.indexOf('async function act(', begin)
assert.ok(begin > 0 && end > begin, '找不到官方窗口跳转函数')
const navigate = new vm.Script('(' + source.slice(begin, end).trim() + ')')
const uuid = '01a20000-5100-7000-8000-111110000001'
const route = {localThreadId: uuid}

function shell({shown = true, marked = false, active = false, disabled = false, onClick, onTimer} = {}) {
  const model = {shown, marked, active, clicks: 0, closed: 0, now: 0, selectors: []}
  const row = {
    getAttribute(name) {
      if (name === 'aria-current') return model.marked ? 'page' : null
      if (name === 'data-app-action-sidebar-thread-active') return String(model.active)
      throw Error('跳转不应读取其他属性：' + name)
    },
    closest() { return disabled ? row : null },
    click() { model.clicks++; onClick?.(model) }
  }
  const view = {}
  const context = {
    host: view, openingThread: false,
    active: () => context.host === view,
    leave() { model.closed++; context.host = null },
    document: {querySelector(sel) {
      model.selectors.push(sel)
      assert.match(sel, /^#app-shell-sidebar nav\[role=navigation\] /)
      assert.ok(sel.includes('[data-app-action-sidebar-thread-host-id="local"]'))
      assert.ok(sel.includes('[data-app-action-sidebar-thread-kind="local"]'))
      assert.ok(sel.includes('[data-app-action-sidebar-thread-id="local:' + uuid + '"]'))
      return model.shown ? row : null
    }},
    performance: {now: () => model.now},
    setTimeout(fn, ms) {
      model.now += ms
      assert.ok(model.now < 10000, '跳转必须有时限')
      onTimer?.(model, context)
      fn()
    }
  }
  const open = navigate.runInNewContext(context)
  return {model, go: (result = route) => open(result, view)}
}

test('已在目标会话时不重复点击', async () => {
  const {go, model} = shell({marked: true, active: true})
  await go()
  assert.equal(model.closed, 1)
  assert.equal(model.clicks, 0)
})
test('原版确认选中和激活后才退出 Studio', async () => {
  const {go, model} = shell({
    onClick(m) { m.marked = true },
    onTimer(m) { if (m.now >= 150) m.active = true }
  })
  await go()
  assert.equal(model.now, 150)
  assert.equal(model.closed, 1)
  assert.equal(model.clicks, 1)
})
test('不以原先的进程启动回执替代本地编号校验', async () => {
  const {go, model} = shell()
  for (const localThreadId of [undefined, '', 'abc', uuid + '"]', 'local:' + uuid, 'remote:' + uuid]) {
    await assert.rejects(go({opened: true, localThreadId}), /会话编号/)
  }
  assert.equal(model.closed, 0)
  assert.equal(model.selectors.length, 0)
})
test('列表缺席、不可用、单项高亮、点击无效果都须留在当前页', async () => {
  for (const args of [{shown:false}, {disabled:true}, {marked:true}, {active:true}, {}]) {
    const {go, model} = shell(args)
    await assert.rejects(go(), /侧栏|未切换/)
    assert.equal(model.closed, 0)
    assert.equal(model.clicks, args.shown === false || args.disabled ? 0 : 1)
  }
})
test('新会话可以等待原版刷新，关闭页面时中止后续点击', async () => {
  const p = shell({
    shown: false,
    onTimer(m) { if (m.now >= 900) m.shown = true },
    onClick(m) { m.marked = m.active = true }
  })
  await p.go({...route, created:true})
  assert.equal(p.model.closed, 1)
  assert.equal(p.model.clicks, 1)
  const q = shell({shown:false, onTimer(m, context) { m.shown = true; context.host = {} }})
  await q.go()
  assert.equal(q.model.clicks, 0)
  assert.equal(q.model.closed, 0)
})

// 测试真实脚本中的状态处理，不在产品里增加调试对象或测试专用调用。
function controller(name, context) {
  const start = source.indexOf('function ' + name + '(')
  const finish = source.indexOf('\n  }', start)
  assert.ok(start > 0 && finish > start, '找不到状态逻辑：' + name)
  const async = source.slice(start - 6, start) === 'async ' ? 'async ' : ''
  return vm.runInNewContext('(' + async + source.slice(start, finish + 4) + ')', context)
}

test('预览归顶，返回恢复列表锚点，不把第 2 页的位置套到其他页或搜索', () => {
  const list = {search:'测试', page:1}
  const preview = {...list, thread:'abcdef123456', confirmed:false}
  const c = {enhanced:true, route:'resume', state:list, tabPlaces:new Map()}
  const position = controller('position', c)
  assert.equal(position('resume',preview,{scrollTop:713.5}),0)
  c.state = preview
  assert.equal(position('resume',{...preview,confirmed:true},{scrollTop:260}),0)
  assert.equal(position('resume',list,{scrollTop:0}),713.5)
  assert.equal(position('resume',{page:2,search:list.search},{scrollTop:550}),0)
  assert.equal(position('resume',{page:1,search:'其他'},{scrollTop:500}),0)
  assert.equal(position('performance',{}, {scrollTop:246}),0)
  const target = c.tabPlaces.get('resume')
  c.route='performance'; c.state={}
  assert.equal(position('resume',preview,{scrollTop:870},target),246)
  c.enhanced=false
  assert.equal(position('resume',preview,{scrollTop:870},target),0)
})
test('退回时先回预览列表，再回原版页面', () => {
  const events=[]
  const c = {
    enhanced:true,locked:false,route:'resume',state:{thread:'abcd1234',confirmed:true,page:1},
    render(view,state) { events.push(view); c.state=state },
    leave(focus) { events.push(focus) }
  }
  const back = controller('back',c)
  back()
  assert.equal(c.state.thread,'')
  assert.equal(c.state.confirmed,false)
  assert.equal(c.state.page,1)
  back()
  assert.deepEqual(events,['resume',true])
})
test('快速访问多个页面只提交当前页和最后的目标，重复点击复用请求',async()=>{
  const calls=[]
  let accept
  const c = {
    reading:null,generation:1,active:()=>true,
    call(name,args) {
      assert.equal(name,'studio_view')
      calls.push(args.view)
      if (calls.length === 1) return new Promise(resolve=>{accept=resolve})
      return Promise.resolve(args.view)
    }
  }
  const read=controller('readView',c)
  const a = read(1,{view:'home'})
  const b = read(++c.generation,{view:'home'})
  const abandoned = read(++c.generation,{view:'performance'})
  const latest = read(++c.generation,{view:'resume'})
  accept('home')
  assert.deepEqual(await Promise.all([a,b,abandoned,latest]),['home','home',undefined,'resume'])
  assert.deepEqual(calls,['home','resume'])
  assert.equal(c.reading,null)
})
test('匿名编号支持首尾空格和大小写，拒绝多余字符、过短或不合法的编号',()=>{
  const error={}
  const valid=controller('validThread',{$:id=>id==='thread-error' ? error : null})
  for (const [input,ok] of [['',true],[' 12Ab56CD ',true],['d'.repeat(32),true],['随便输入',false],['abcd123',false],['F'.repeat(33),false],['01234567-89',false]]) {
    const field={value:input,setAttribute(k,v){this[k]=v},focus(){this.focused=true}}
    assert.equal(valid(field),ok)
    assert.equal(field.value,ok ? input.trim().toLowerCase() : input)
    assert.equal(field['aria-invalid'],String(!ok))
    assert.equal(error.hidden,ok)
    if (!ok) {
      assert.equal(field.focused,true)
      assert.match(error.textContent,/编号/)
    }
  }
})
