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
