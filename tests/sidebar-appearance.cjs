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

function fixture(first = blank, controls = {}) {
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
        const {width,height}=features.result
        await features.beforeDecode
        if (features.fail) throw Error('模拟解码失败')
        this.naturalWidth=width
        this.naturalHeight=height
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
    css, dark:()=>features.dark, get:id=>controls[id] ?? null, mark:applied=>{features.applied=applied},
    send:async action=>{
      sent.push(action)
      if (features.send) return features.send(action)
      return features.result
    }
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

test('其他主窗口快速换图再清除，旧解码不能盖回旧图',async()=>{
  const f=fixture(photo)
  let unblock
  f.features.beforeDecode=new Promise(resolve=>{unblock=resolve})
  f.ui.start()
  await idle()
  assert.equal(f.made.length,1)
  assert.equal(f.mark.size,0)
  f.ui.changed()
  assert.deepEqual(f.released,f.made,'不必等旧解码返回才释放临时资源')
  f.features.result=blank
  f.ui.changed()
  await idle()
  assert.equal(f.mark.size,0)
  assert.equal(f.document.adoptedStyleSheets.length,1)
  assert.deepEqual(f.released,f.made)
  assert.deepEqual(f.sent,['state','state'])
  unblock();await idle()
  assert.deepEqual(f.released,f.made,'迟到的解码不会重复销毁或重新安装')
})
test('其他窗口关闭背景，当前窗口即使隐藏也立即释放，重新可见才复读状态',async()=>{
  const f=fixture(photo)
  f.ui.start(); await idle()
  assert.equal(f.mark.size,1)
  f.document.hidden=true
  f.features.result=blank
  f.ui.changed()
  assert.equal(f.mark.size,0)
  assert.equal(f.released.length,1)
  assert.deepEqual(f.sent,['state'])
  f.document.hidden=false
  f.ui.sync(); await idle()
  assert.deepEqual(f.sent,['state','state'])
  assert.equal(f.made.length,1)
})
test('深色启动和收到通知时不预载图片，恢复浅色时读取一次最新状态',async()=>{
  const f=fixture(photo)
  f.features.dark=true
  f.ui.start();f.ui.changed();await idle()
  assert.deepEqual(f.sent,[])
  assert.equal(f.made.length,0)
  await f.theme(false)
  assert.deepEqual(f.sent,['state'])
  assert.equal(f.made.length,1)
  assert.equal(f.mark.size,1)
})
test('过期页面的读取或错误迟到，不影响重新挂载的页面',async()=>{
  for (const fail of [false,true]) {
    const f=fixture(photo)
    let unlock
    f.features.send=()=>new Promise((resolve,reject)=>{
      unlock=()=>fail ? reject(Error('旧读取失败')) : resolve(blank)
    })
    f.ui.start()
    f.ui.stop()
    f.features.send=null
    f.ui.start()
    await idle()
    const display=f.document.adoptedStyleSheets[1]
    assert.ok(display)
    unlock();await idle()
    assert.equal(f.document.adoptedStyleSheets[1],display)
    assert.equal(f.released.length,0)
  }
})
test('只在当前原版主框架登记外观通道',()=>{
  const code=fs.readFileSync(path.join(dir,'sidebar.js'),'utf8')
  const start=code.indexOf('function registerAppearance()')
  const end=code.indexOf('const windowType =',start)
  assert.ok(start>0 && end>start)
  const register=new vm.Script('('+code.slice(start,end)+')')
  const callbacks=[]
  const win={}
  const context={
    top:win,self:win,attached:true,suspended:false,appearanceReady:false,pack:{backgroundCss:'样式'},
    location:{protocol:'app:',host:'-',pathname:'/index.html'},
    document:{documentElement:{dataset:{codexWindowType:'electron'}},querySelector:()=>true},
    appearance:{start(){ callbacks.push('挂载') },stop(){ callbacks.push('移除') }},
    emit(message){ callbacks.push(JSON.parse(message).args.active) },flush(){}
  }
  const link=register.runInNewContext(context)
  for (const kind of ['dot','skydive','dialog','detached',undefined]) {
    context.document.documentElement.dataset.codexWindowType=kind
    link()
  }
  context.document.documentElement.dataset.codexWindowType='electron'
  context.top={};link()
  context.top=win;context.location.protocol='https:';link()
  context.location.protocol='app:';context.suspended=true;link()
  context.suspended=false;context.attached=false;link()
  assert.deepEqual(callbacks,[])
  context.attached=true;link();link()
  context.document.documentElement.dataset.codexWindowType='dot';link()
  assert.deepEqual(callbacks,[true,'挂载',false,'移除'])
})

test('外观和分项回退共用一个真实开关，定位只滚动 Studio，不触发任何写入',async()=>{
  const scroller={scrollTop:856}
  const input={dataset:{},focus(options){this.options=options}}
  const controls={
    'revision-V01':input,'appearance-settings':{hidden:true,closest:()=>scroller},
    'appearance-summary':{hidden:true},'appearance-state':{},'appearance-info':{},
    'appearance-choose':{},'appearance-clear':{}
  }
  const f=fixture(blank,controls)
  f.ui.start();await idle()
  assert.equal(controls['appearance-settings'].hidden,false)
  assert.equal(controls['appearance-summary'].hidden,false)
  assert.equal(input.checked,false)
  assert.equal(JSON.parse(input.dataset.bind).args.action,'choose')
  assert.equal(controls['appearance-clear'].hidden,true)
  f.ui.locate()
  assert.equal(scroller.scrollTop,0)
  assert.equal(input.options.preventScroll,true)
  assert.deepEqual(f.sent,['state'])
  await f.use('choose',photo)
  assert.equal(input.checked,true)
  assert.equal(controls['appearance-state'].textContent,'已启用')
  assert.equal(JSON.parse(input.dataset.bind).args.action,'disable')
  await f.use('disable',{...blank,available:true,hasImage:true})
  assert.equal(input.checked,false)
  assert.match(controls['appearance-state'].textContent,/已关闭/)
  assert.equal(JSON.parse(input.dataset.bind).args.action,'enable')
  assert.equal(controls['appearance-clear'].hidden,false)
  await f.use('clear',blank)
  assert.equal(controls['appearance-clear'].hidden,true)
  f.ui.stop()
  assert.equal(controls['appearance-settings'].hidden,true)
  assert.equal(controls['appearance-summary'].hidden,true)
})
