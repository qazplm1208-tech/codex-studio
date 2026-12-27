// 离线验证显示图的生命周期。这里不读取任何本机照片，也不接触真实原版页面。
'use strict'
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const dir = path.join(__dirname, '../crates/studio-rs/resources')
const css = fs.readFileSync(path.join(dir,'sidebar-appearance.css'),'utf8')
const source = fs.readFileSync(path.join(dir,'sidebar-appearance.js'),'utf8')
const setup = new vm.Script('(' + source + '\n)')
const idle = () => new Promise(resolve => setImmediate(resolve))
const blank = {enabled:false,available:false,hasImage:false}
const photo = {enabled:true,available:true,hasImage:true,kind:'image/jpeg',
  width:1440,height:900,bytes:3,previewUrl:'data:image/jpeg;base64,YWJj'}

function fixture(first = blank) {
  const mark = new Set(), owned = {name:'官方样式'}, made=[], released=[], sent=[]
  const features = {dark:false, result:first, fail:false}
  const document = {adoptedStyleSheets:[owned], documentElement:{
    setAttribute(k) { mark.add(k) },
    removeAttribute(k) { mark.delete(k) }
  }}
  let onTheme
  const runtime = {
    document, Blob, atob, Uint8Array,
    URL:{
      createObjectURL() { const id='blob:trial/'+made.length; made.push(id); return id },
      revokeObjectURL(id) { released.push(id) }
    },
    Image:class {
      async decode() {
        if (features.fail) throw Error('模拟解码失败')
        this.naturalWidth=features.result.width
        this.naturalHeight=features.result.height
      }
    },
    CSSStyleSheet:class {replaceSync(value){this.css=value}},
    MutationObserver:class {
      constructor(fn) {onTheme=fn}
      observe() {}
      disconnect() {onTheme=undefined}
    }
  }
  const ui=setup.runInNewContext(runtime)({
    css, dark:()=>features.dark, get:()=>null, mark:applied=>{features.applied=applied},
    send:async action=>{sent.push(action);return features.result}
  })
  return {ui, made, released, mark, sent, document, owned, features,
    async use(action,result) {features.result=result; await ui.update(action)},
    async theme(value) {features.dark=value; onTheme?.(); await idle()}
  }
}

test('默认无图片，未选择和已停用时不创建背景资源', async () => {
  for (const input of [blank,{...blank,hasImage:true,available:true}]) {
    const f=fixture(input)
    f.ui.start(); await idle(); f.ui.render()
    assert.deepEqual(f.sent,['state'])
    assert.equal(f.made.length,0)
    assert.equal(f.mark.size,0)
    assert.equal(f.document.adoptedStyleSheets[0],f.owned)
    f.ui.stop()
  }
})
test('启用、切换、取消、解码失败、移除：替换只在解码完成后发生，原版样式保持不动', async () => {
  const f=fixture()
  f.ui.start(); await idle()
  await f.use('choose',photo)
  assert.equal(f.features.applied,true)
  const live=f.document.adoptedStyleSheets[1]
  assert.ok(live.css.includes('blob:trial/0'))
  assert.doesNotMatch(live.css,/data:image|[A-Za-z]:\\|__ART__|__SIZE__/)
  await f.use('choose',{cancelled:true})
  assert.equal(f.made.length,1)
  f.features.fail=true
  await assert.rejects(f.use('choose',photo), /无法显示/)
  assert.equal(f.document.adoptedStyleSheets[1],live)
  assert.deepEqual(f.released,['blob:trial/1'])
  f.features.fail=false
  await f.use('choose',{...photo,width:720,height:420})
  assert.ok(f.document.adoptedStyleSheets[1].css.includes('min(720px,100vw,'))
  assert.equal(f.document.adoptedStyleSheets.length,2)
  await f.use('clear',blank)
  assert.equal(f.mark.size,0)
  assert.equal(f.document.adoptedStyleSheets.length,1)
  assert.equal(f.document.adoptedStyleSheets[0],f.owned)
  assert.deepEqual(f.released.sort(),f.made.slice().sort())
})
test('切去深色、关闭和退出都释放对象地址；重复浅色事件不重复读取', async () => {
  const f=fixture(photo)
  f.ui.start(); await idle()
  await f.theme(false)
  assert.equal(f.sent.length,1)
  await f.theme(true); await f.theme(true)
  assert.equal(f.mark.size,0)
  assert.equal(f.released.length,1)
  await f.theme(false)
  assert.equal(f.sent.length,2)
  await f.use('disable',{...blank,available:true,hasImage:true})
  assert.equal(f.released.length,2)
  await f.use('enable',photo)
  f.ui.stop()
  assert.deepEqual(f.released,f.made)
  assert.equal(f.mark.size,0)
})
test('不接收外部地址、超限数据、非 JPEG 或错误的尺寸',async()=>{
  const f=fixture()
  f.ui.start(); await idle()
  for (const extra of [{kind:'image/png'},{previewUrl:'https://example.invalid/i.jpg'},{bytes:0},{bytes:3*1024*1024},{width:-1},{height:3841}]) {
    await assert.rejects(f.use('choose',{...photo,...extra}),/无法显示/)
  }
  assert.equal(f.made.length,0)
})
