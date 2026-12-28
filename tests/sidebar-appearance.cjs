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
  const features = {dark:false, result:first, fail:false, stored:[]}
  const document = {adoptedStyleSheets:[owned],querySelector:()=>features.footer ?? null, documentElement:{
    setAttribute(k) { mark.add(k) },
    toggleAttribute(k,v) { if(v)mark.add(k);else mark.delete(k) },
    removeAttribute(k) { mark.delete(k) }
  }}
  let onTheme
  const runtime = {
    document, Blob, atob, Uint8Array, setTimeout, clearTimeout,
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
    CSSStyleSheet:class {
      replaceSync(value){
        this.css=value
        const rules=new Map()
        this.cssRules=[{style:{
          getPropertyValue:k=>rules.get(k), setProperty:(k,v)=>rules.set(k,v), removeProperty:k=>rules.delete(k)
        }}]
      }
    },
    ResizeObserver:class {
      constructor(fn){this.fn=fn}
      observe(node){node.notify=this.fn;this.node=node}
      disconnect(){this.node.notify=null}
    },
    MutationObserver:class {
      constructor(fn) {onTheme=fn}
      observe() {}
      disconnect() {onTheme=undefined}
    }
  }
  const ui=setup.runInNewContext(runtime)({
    css, dark:()=>features.dark, get:id=>controls[id] ?? null, mark:applied=>{features.applied=applied},
    storeGlass:async input=>{
      features.stored.push({...input})
      if(features.save)return features.save(input)
      return {saved:true}
    },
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

test('摘要玻璃仅覆盖原版停靠摘要栏，含独立标题高度；吸顶背衬只处理摘要区分组',()=>{
  const pane=':root[data-codex-studio-glass] #root main[data-app-shell-main-surface] aside[data-app-shell-focus-area][data-resize-at-start]'
  const summary='[data-summary-panel-variant][data-summary-panel-density]'
  const layer=pane+':has('+summary+')::before'
  const heading=pane+' '+summary+' [data-radix-scroll-area-viewport] section > header.sticky'
  const selectors=css.split(/\r?\n/).filter(s=>s.includes(summary) || s.includes('header.sticky'))
  assert.deepEqual(selectors,[layer+' {',heading+' {'])
  const backdrop=css.split(layer+' {')[1].split('}')[0]
  const sidebar=css.split('#app-shell-sidebar {')[1].split('}')[0].replaceAll('!important','')
  for(const property of ['background:var(--studio-glass);','backdrop-filter:blur(12px) saturate(122%);']){
    assert.ok(sidebar.includes(property) && backdrop.includes(property))
  }
  // 实际主框架的 frame-top-offset 为 0；摘要上方另有 46px 的原版标题栏。
  assert.match(backdrop,/inset:calc\(-1 \* var\(--app-shell-header-height,46px\)\) 0 0;/)
  assert.match(backdrop,/pointer-events:none;/)
  assert.match(backdrop,/z-index:-1;/)
  const sticky=css.split(heading+' {')[1].split(/\r?\n}/)[0]
  assert.match(sticky,/--app-shell-panel-background:transparent;/)
  assert.match(sticky,/@container scroll-state\(stuck:top\)\s*{\s*&::before\s*{[^}]*backdrop-filter:blur\(10px\)/)
  assert.doesNotMatch(sticky,/overflow:|position:|pointer-events:|\bbutton\b/)
})

function tuned(transparency=42,blur=13,enabled=true) {
  return {...photo,glassEnabled:enabled,glass:{enabled,transparency,blur}}
}
function sliders(){
  const controls={'reading-glass':{hidden:true},'glass-state':{},'glass-reset':{},
    'revision-V02':{dataset:{bind:JSON.stringify({call:'studio_revision',args:{id:'V02',enabled:false}})}}}
  for (const key of ['transparency','blur']) {
    controls['glass-'+key]={dataset:{glassTune:key},value:'',
      get valueAsNumber(){return +this.value},setAttribute(name,value){this[name]=value}}
    controls['glass-'+key+'-label']={}
  }
  return controls
}
test('V02 调节只改底色：默认 42/13，0% 解释不透明，极值和重置均可保存',async()=>{
  const controls=sliders(), f=fixture(tuned(),controls)
  f.ui.start();await idle()
  const style=f.document.adoptedStyleSheets[1].cssRules[0].style
  const t=controls['glass-transparency'],b=controls['glass-blur']
  assert.ok(f.mark.has('data-studio-reading')&&!f.mark.has('data-reading-custom'))
  assert.equal(t.value,'42')
  assert.equal(b['aria-valuetext'],'13 px')
  assert.equal(controls['glass-reset'].disabled,true)
  t.value='0';f.ui.adjust(t)
  assert.equal(style.getPropertyValue('--studio-veil'),'1')
  assert.match(controls['glass-state'].textContent,/完全不透明/)
  b.value='36';f.ui.adjust(b);await f.ui.saveGlass()
  assert.deepEqual(f.features.stored,[{transparency:0,blur:36}])
  assert.match(controls['glass-state'].textContent,/完全不透明/)
  t.value='100';f.ui.adjust(t);b.value='0';f.ui.adjust(b)
  assert.equal(style.getPropertyValue('--studio-veil'),'0')
  assert.equal(style.getPropertyValue('--studio-reading-blur'),'0px')
  assert.doesNotMatch(controls['glass-state'].textContent,/完全不透明/)
  assert.ok(f.mark.has('data-reading-shield')&&f.mark.has('data-reading-custom'))
  await f.ui.saveGlass()
  f.ui.adjust(controls['glass-reset']);await f.ui.saveGlass()
  assert.deepEqual(f.features.stored.at(-1),{transparency:42,blur:13})
  assert.ok(!f.mark.has('data-reading-shield')&&!f.mark.has('data-reading-custom'))
  assert.equal(f.made.length,1)
  f.ui.stop()
  assert.equal(f.mark.size,0)
  assert.ok(controls['reading-glass'].hidden)
})
test('V02 独立回退保留 V01 选图，重新启用恢复参数；仅同步数值，不重载图片',async()=>{
  const controls=sliders(), f=fixture(tuned(75,6),controls)
  f.ui.start();await idle()
  const sheet=f.document.adoptedStyleSheets[1]
  assert.equal(controls['glass-blur'].value,'6')
  f.ui.glassChanged(tuned(42,13,false))
  assert.equal(controls['reading-glass'].hidden,true)
  assert.deepEqual([...f.mark],['data-codex-studio-glass'])
  assert.equal(JSON.parse(controls['revision-V02'].dataset.bind).args.enabled,true)
  f.ui.glassChanged(tuned(75,6))
  assert.equal(controls['glass-transparency'].value,'75')
  assert.equal(controls['glass-blur'].value,'6')
  assert.ok(!controls['reading-glass'].hidden)
  assert.equal(f.document.adoptedStyleSheets[1],sheet)
  f.ui.glassChanged(tuned(75,37))
  assert.equal(controls['glass-blur'].value,'6')
  assert.deepEqual(f.sent,['state'])
  assert.deepEqual(f.released,[])
})
test('V02 较早的读取不能覆盖另一主窗口保存的新读数',async()=>{
  const controls=sliders(),f=fixture(tuned(),controls)
  let release
  f.features.send=()=>new Promise(resolve=>{release=resolve})
  f.ui.start()
  f.ui.glassChanged(tuned(75,6))
  release(tuned())
  await idle()
  assert.equal(controls['glass-transparency'].value,'75')
  assert.equal(controls['glass-blur'].value,'6')
  assert.equal(f.made.length,1)
})
test('V03 不切换图片，紧邻默认读数仍有过渡，完全透明且无模糊时不额外加雾', async()=>{
  const controls=sliders()
  controls['revision-V03']={dataset:{bind:JSON.stringify({call:'studio_revision',args:{id:'V03',enabled:false}})}}
  const soft=(t,b)=>({...tuned(t,b),softEdgeEnabled:true})
  const f=fixture(soft(42,13),controls)
  f.ui.start();await idle()
  const style=f.document.adoptedStyleSheets[1].cssRules[0].style
  const amount=()=>Number(style.getPropertyValue('--studio-edge-strength'))
  assert.ok(f.mark.has('data-studio-soft-edge')&&!f.mark.has('data-reading-custom'))
  for(const [t,b] of [[43,13],[42,14],[41,13],[42,12]]){
    f.ui.glassChanged(soft(t,b))
    assert.equal(amount(),1)
    assert.ok(f.mark.has('data-studio-soft-edge') && f.mark.has('data-reading-custom'))
  }
  f.ui.glassChanged(soft(75,6))
  assert.ok(amount()>0 && amount()<1)
  f.ui.glassChanged(soft(100,0))
  assert.ok(!f.mark.has('data-studio-soft-edge'))
  assert.equal(controls['revision-V03'].checked,true)
  f.ui.glassChanged({...tuned(75,6),softEdgeEnabled:false})
  assert.ok(f.mark.has('data-studio-reading')&&!f.mark.has('data-studio-soft-edge'))
  assert.equal(controls['revision-V03'].checked,false)
  assert.equal(controls['glass-transparency'].value,'75')
  assert.equal(controls['glass-blur'].value,'6')
  f.ui.glassChanged(soft(75,6))
  f.ui.glassChanged({...tuned(42,13,false),softEdgeEnabled:false})
  assert.equal(controls['revision-V03'].checked,true)
  assert.ok(!f.mark.has('data-studio-reading')&&!f.mark.has('data-studio-soft-edge'))
  assert.equal(f.made.length,1)
  assert.deepEqual(f.sent,['state'])
})
test('V02 快速调节时合并后续保存，保存失败回到最近一次实际存值',async()=>{
  const controls=sliders(),f=fixture(tuned(),controls)
  f.ui.start();await idle()
  let release
  f.features.save=()=>new Promise(resolve=>{release=resolve})
  const t=controls['glass-transparency']
  t.value='58';f.ui.adjust(t)
  const first=f.ui.saveGlass()
  await idle()
  for(const n of [55,73,75]){t.value=String(n);f.ui.adjust(t);void f.ui.saveGlass()}
  assert.equal(f.features.stored.length,1)
  f.features.save=null
  release({saved:true});await first;await idle()
  assert.deepEqual(f.features.stored,[{transparency:58,blur:13},{transparency:75,blur:13}])
  f.features.save=()=>{throw Error('演练失败')}
  t.value='66';f.ui.adjust(t);await f.ui.saveGlass()
  assert.equal(t.value,'75')
  assert.match(controls['glass-state'].textContent,/未保存/)
})
test('F04 可独立回退，不依赖 V02/V03，不保留无图或深色窗口的布局标记',async()=>{
  const controls=sliders()
  controls['revision-F04']={dataset:{bind:JSON.stringify({call:'studio_revision',args:{id:'F04',enabled:false}})}}
  const wide={...tuned(42,13,false),readingWidthEnabled:true}
  const f=fixture(wide,controls)
  f.ui.start();await idle()
  assert.ok(f.mark.has('data-studio-width') && !f.mark.has('data-studio-reading'))
  f.ui.glassChanged({...tuned(75,6),readingWidthEnabled:false,softEdgeEnabled:true})
  assert.ok(!f.mark.has('data-studio-width') && f.mark.has('data-studio-soft-edge'))
  assert.equal(controls['revision-F04'].checked,false)
  f.ui.glassChanged({...tuned(75,6),readingWidthEnabled:true,softEdgeEnabled:true})
  assert.ok(f.mark.has('data-studio-width') && f.mark.has('data-studio-soft-edge'))
  assert.equal(controls['glass-transparency'].value,'75')
  assert.equal(f.made.length,1)
  await f.theme(true);assert.equal(f.mark.size,0)
  await f.theme(false);assert.ok(f.mark.has('data-studio-width'))
  await f.use('clear',{...blank,readingWidthEnabled:true})
  assert.equal(f.mark.size,0)
})
test('F04 读取样式中的宽度下限，放宽窗口不能缩小输入框，原批准构图保持不变',()=>{
  const match=css.match(/data-studio-width\] #root\s*{\s*--studio-wall-space:clamp\(0px,calc\(100vw - (\d+)px\),([\d.]+)vw\);[\s\S]*?--studio-art-side:min\(var\(--studio-wall-space\),max\(0px,100% - (\d+)px\)\)/)
  assert.ok(match)
  const [total,ratio,main]=match.slice(1).map(Number)
  const space=(w,sidebar)=>Math.min(Math.max(0,w-total),w*ratio/100,Math.max(0,w-sidebar-main))
  for(const sidebar of [0,201,260,310,440]){
    let previous=0
    for(let w=580;w<=2180;w++){
      const content=w-sidebar-space(w,sidebar)
      assert.ok(content>=previous)
      previous=content
    }
  }
  assert.equal(space(1280,260),352)
  assert.equal(space(1280,260+2/3),352)
  assert.equal(space(809,260),0)
  assert.equal(space(640,0),0)
})
test('依赖暂未满足时只换说明，区分 V03 实际效果与偏好，不影响独立的 F04',async()=>{
  const controls=sliders()
  const saved={readingWidthEnabled:true,softEdgeEnabled:true,softEdgeSelected:true}
  const state={...tuned(),...saved}
  const disabled={...state,...blank,available:true,hasImage:true}
  const ids=['V02','V03','F04']
  for(const id of ids){
    controls['revision-'+id]={checked:true,defaultChecked:true,dataset:{bind:JSON.stringify({call:'studio_revision',args:{id,enabled:false}})}}
    controls['revision-tip-'+id]={textContent:'原有说明 '+id}
  }
  const tip=id=>controls['revision-tip-'+id].textContent
  const f=fixture({...state,...blank},controls)
  f.ui.start();await idle()
  for(const id of ids)assert.equal(tip(id),'已保留选择，在“外观”中选择图片后生效。')
  await f.use('choose',state)
  for(const id of ids)assert.equal(tip(id),'原有说明 '+id)
  const legacy={...tuned(42,13,false),readingWidthEnabled:true,softEdgeEnabled:false,softEdgeSelected:true}
  const paused=f.ui.glassChanged(legacy,{id:'V03',enabled:true})
  assert.equal(controls['revision-V03'].checked,true)
  assert.equal(tip('V03'),'已保留选择，开启“浅色背景衔接与调节”后生效。')
  assert.equal(paused,tip('V03'))
  assert.equal(f.ui.glassChanged(legacy,{id:'F04',enabled:true}),'')
  assert.equal(tip('F04'),'原有说明 F04')
  assert.equal(tip('V02'),'原有说明 V02')
  f.ui.glassChanged({...legacy,softEdgeSelected:false})
  assert.equal(controls['revision-V03'].checked,false)
  assert.equal(tip('V03'),'原有说明 V03')
  f.ui.glassChanged(legacy)
  await f.use('disable',{...disabled,glassEnabled:false,softEdgeEnabled:false})
  assert.match(tip('V03'),/浅色玻璃背景.*浅色背景衔接与调节/)
  assert.equal(tip('F04'),'已保留选择，重新开启“浅色玻璃背景”后生效。')
  assert.equal(f.ui.glassChanged(legacy,{id:'F04',enabled:true}),tip('F04'))
  await f.use('enable',state)
  f.ui.glassChanged(state)
  await f.theme(true)
  for(const id of ids)assert.equal(tip(id),'已保留选择，切回浅色模式后生效。')
  assert.equal(f.ui.glassChanged(state,{id:'V02',enabled:true}),tip('V02'))
  const choice=await f.ui.update('choose')
  assert.equal(choice.notice,tip('V02'))
  await f.theme(false)
  for(const id of ids)assert.equal(tip(id),'原有说明 '+id)
  assert.deepEqual(f.features.stored,[])
})
test('真实分项点击在 V02 关闭时不会误报 V03 生效，正常关闭及独立 F04 沿用原提示',async()=>{
  const sidebar=fs.readFileSync(path.join(dir,'sidebar.js'),'utf8')
  const helper=sidebar.match(/const glassRevision=[^\n]+/)[0]
  const save=sidebar.slice(sidebar.indexOf('async function writeSetting('),sidebar.indexOf('\n  async function editSetting('))
  const controls=sliders(), messages=[]
  const base={...tuned(42,13,false),softEdgeEnabled:false,readingWidthEnabled:true}
  const f=fixture(base,controls)
  f.ui.start();await idle()
  const saves={pending:new Map(),errors:new Map(),running:0}
  const write=new vm.Script('(()=>{'+helper+'\nreturn ('+save+')})()').runInNewContext({
    saves,route:'settings',showSaving(){},drainSettings(){},rememberSetting(){},appearance:f.ui,
    toast:label=>messages.push(label),
    call:async(name,args)=>{
      assert.equal(name,'studio_revision')
      return {...base,items:[args],softEdgeSelected:args.enabled,notice:args.id+(args.enabled?' 已启用。':' 已关闭。')}
    }
  })
  for(const [id,enabled] of [['V03',true],['V03',false],['F04',true]]){
    const node={dataset:{bind:JSON.stringify({call:'studio_revision',args:{id,enabled},pass:true})}}
    controls['revision-'+id]=node
    controls['revision-tip-'+id]={textContent:'分项原说明'}
    const change={id:'revision-'+id,call:'studio_revision',revision:id,wanted:enabled,sequence:1}
    saves.pending.set(change.id,change)
    saves.running++
    await write(change)
    if(id==='V03' && enabled)assert.equal(controls['revision-tip-V03'].textContent,messages[0])
  }
  assert.deepEqual(messages,['已保留选择，开启“浅色背景衔接与调节”后生效。','V03 已关闭。','F04 已启用。'])
})
test('V02 输入区增高时阅读渐隐同步上移，更换输入区或停用时释放旧观察器',async()=>{
  const f=fixture(tuned(75,6))
  const footer={isConnected:true,height:125,getBoundingClientRect(){return {height:this.height}}}
  f.features.footer=footer
  f.ui.start();await idle()
  const value=()=>f.document.adoptedStyleSheets[1].cssRules[0].style.getPropertyValue('--studio-reading-footer')
  assert.equal(value(),'125px')
  footer.height=170;footer.notify()
  assert.equal(value(),'170px')
  footer.isConnected=false
  f.features.footer={...footer,isConnected:true,height:128}
  f.ui.reconnect()
  assert.equal(footer.notify,null)
  assert.equal(value(),'128px')
  f.ui.stop()
  assert.equal(f.features.footer.notify,null)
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
// 模拟用户尚未关掉选图框。此时同一次启动的其他主框架仍可能发来失效通知。
function pendingPicker(f){
  let reply
  const gate=new Promise(resolve=>{reply=resolve})
  f.features.send=action=>action==='choose'?gate:f.features.result
  const request=f.ui.update('choose')
  assert.equal(f.sent.at(-1),'choose')
  return async (cancelled={cancelled:true})=>{
    reply(cancelled)
    const result=await request
    assert.deepEqual(Object.keys(result),[],'取消不应产生成功通知或携带显示图')
    await idle()
  }
}
test('B06 仅返回取消标记：不补读、不解码、不替换图或更改滑杆',async()=>{
  for(const initial of [blank,tuned(75,6)]){
    const controls=sliders(),f=fixture(initial,controls)
    f.ui.start();await idle()
    const sheet=f.document.adoptedStyleSheets[1]
    const cancel=pendingPicker(f)
    f.features.fail=true
    await cancel()
    assert.deepEqual(f.sent,['state','choose'])
    assert.equal(f.document.adoptedStyleSheets[1],sheet)
    assert.equal(f.features.applied,initial.enabled)
    assert.equal(f.made.length,initial.enabled?1:0)
    assert.deepEqual(f.released,[])
    assert.deepEqual(f.features.stored,[])
    if(initial.enabled){
      assert.equal(controls['glass-transparency'].value,'75')
      assert.equal(controls['glass-blur'].value,'6')
      assert.equal(controls['glass-blur'].disabled,false)
    }
    f.ui.stop()
    assert.deepEqual(f.released,f.made)
  }
})
test('B06 另一窗口换图或清图后，迟到的裸取消及旧式取消都只能重读一次最新状态',async()=>{
  for(const next of [blank,{...photo,width:720,height:420}]){
    for(const reply of [{cancelled:true},{...photo,cancelled:true}]){
      const f=fixture(photo)
      f.ui.start();await idle()
      const cancel=pendingPicker(f)
      f.features.result=next
      f.ui.changed()
      assert.deepEqual(f.released,['blob:trial/0'])
      assert.equal(f.document.adoptedStyleSheets.length,1)
      await cancel(reply)
      assert.deepEqual(f.sent,['state','choose','state'])
      assert.equal(f.features.applied,next.enabled)
      assert.equal(f.made.length,next.enabled?2:1)
      assert.equal(f.document.adoptedStyleSheets.length,next.enabled?2:1)
      if(next.enabled){
        const live=f.document.adoptedStyleSheets[1].css
        assert.ok(live.includes('blob:trial/1') && live.includes('min(720px,100vw,'))
        assert.ok(!live.includes('blob:trial/0'))
      }
      f.ui.stop()
      assert.deepEqual(f.released,f.made)
    }
  }
})
test('B06 取消迟到：深色和隐藏时不回盖，退出不唤醒，重挂载不被旧请求覆盖',async()=>{
  for(const mode of ['深色','隐藏','退出','重挂载']){
    const f=fixture(photo)
    f.ui.start();await idle()
    const cancel=pendingPicker(f)
    f.features.result={...photo,width:720,height:420}
    if(mode==='隐藏'){f.document.hidden=true;f.ui.sync();f.ui.changed()}
    if(mode==='深色'){await f.theme(true);f.ui.changed()}
    if(mode==='退出'||mode==='重挂载')f.ui.stop()
    if(mode==='重挂载'){f.ui.start();await idle()}
    const before=f.document.adoptedStyleSheets[1]
    await cancel()
    assert.equal(f.document.adoptedStyleSheets[1],before)
    assert.deepEqual(f.released,['blob:trial/0'])
    if(mode!=='重挂载'){
      assert.equal(f.mark.size,0)
      assert.equal(f.made.length,1)
      assert.deepEqual(f.sent,['state','choose'])
    }
    if(mode==='深色')await f.theme(false)
    if(mode==='隐藏'){f.document.hidden=false;f.ui.sync();await idle()}
    if(mode!=='退出'){
      assert.deepEqual(f.sent,['state','choose','state'])
      assert.ok(f.document.adoptedStyleSheets[1].css.includes('min(720px,100vw,'))
      assert.equal(f.made.length,2)
    }
    f.ui.stop()
    assert.deepEqual(f.released,f.made)
  }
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
