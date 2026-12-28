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

// 以下测试只使用合成页签。状态对象一旦被访问就抛错，确保跨次打开从不保留筛选或输入。
test('F05 只记住当前窗口四个允许的页签及整数滚动位置，不读取会话、草稿或参数',()=>{
  const c={
    returnEnabled:true,active:()=>true,suspended:false,locked:false,openingThread:false,
    feedbackOrigin:false,reading:null,retryAction:null,$:()=>({open:false}),route:'home',
    state:new Proxy({}, {get(){throw Error('不能读取参数')}}),
    root:{activeElement:null,querySelector:()=>({scrollTop:691.6})}
  }
  const remember=controller('lastPlace',c)
  for(const view of ['home','cache','performance','settings']){
    c.route=view
    assert.deepEqual({...remember()},{view,top:692})
  }
  for(const view of ['feedback','resume','routes','swarm','computer','updates','preview','',undefined]){
    c.route=view
    assert.equal(remember(),undefined)
  }
  c.route='settings'
  for(const item of ['locked','suspended','feedbackOrigin','openingThread','reading','retryAction']){
    c[item]=true;assert.equal(remember(),undefined);c[item]=false
  }
  c.$=()=>({open:true})
  assert.equal(remember(),undefined)
  c.$=()=>({open:false})
  c.root.activeElement={matches:()=>true}
  assert.equal(remember(),undefined)
  c.root.activeElement=null
  c.returnEnabled=false
  assert.equal(remember(),undefined)
})
test('F02 窄窗缓存拆分按整串数字布局，不改读数或百分比',()=>{
  const arrange=controller('cacheAmounts',{})
  assert.match(source,/if\(enhanced && view==='cache'\)cacheAmounts\(main\)/)
  for(const value of ['0','222,178','123,456,789,012,345','9,223,372,036,854,775,807','18,446,744,073,709,551,615']){
    const classes=new Set(),styles=new Map()
    const item={textContent:value,style:{setProperty:(k,v)=>styles.set(k,v)}}
    const parts={classList:{add:name=>classes.add(name)},querySelectorAll:selector=>{
      assert.equal(selector,'strong')
      return [item]
    }}
    arrange({querySelector:selector=>selector==='.cache-parts'?parts:null})
    assert.equal(item.textContent,value)
    assert.ok(classes.has('cache-amounts'))
    assert.equal(classes.has('long-total'),value.length>20)
    assert.equal(styles.get('--amount-chars'),value.length>14?String(value.length):undefined)
  }
})
test('F05 与页内导航分开；无论 F02 开关，冷启归顶，同窗重开仅复用滚动位置',()=>{
  for(const enhanced of [false,true]){
    const c={enhanced,route:'',tabPlaces:new Map()}
    const position=controller('position',c)
    assert.equal(position('home',{}, {scrollTop:0}),0)
    assert.equal(position('performance',{}, {scrollTop:0},{view:'performance',top:317}),317)
    assert.equal(c.tabPlaces.size,0)
  }
})
test('F05 标记只会触发一次普通页面读取；失败、撤回和换页仍使用本次数据',async()=>{
  const events=[]
  const view=(returnEnabled)=>({
    enhanced:true,returnEnabled,feedbackEnabled:false,nav:'导航',actions:'操作',
    html:'本次读取',refreshMs:0
  })
  const common={remove(){},setAttribute(){},querySelector:()=>null,focus(){},childElementCount:1}
  const scroll={scrollTop:0}
  const c={
    main:common,host:common,root:{querySelector:()=>scroll,activeElement:null},
    reading:null,saves:{version:0,pending:new Map(),patches:new Map()},
    route:'',state:{},poll:null,paused:false,enhanced:true,feedbackEnabled:false,
    returnEnabled:true,returnEpoch:0,tabPlaces:new Map(),generation:0,active:()=>true,
    $:()=>common, layout(){},progress(){},clearProgress(){},clearTimeout(){},status(){},
    revealTab(){},schedule(){},fail(message){throw Error(message)},lastMarkup:'',
    readView:async(_,q)=>{events.push(q);return view(c.enabled)}
  }
  for(const enabled of [true,false]){
    c.enabled=enabled
    c.position=controller('position',c)
    const render=controller('render',c)
    c.route=''
    await render('performance',{},false,false,{view:'performance',top:411})
    assert.equal(c.route,enabled?'performance':'home')
    assert.equal(scroll.scrollTop,enabled?411:0)
    assert.deepEqual(JSON.parse(JSON.stringify(events.at(-1))),{view:'performance',state:{reuse:false},reopen:true})
  }
  assert.equal(events.length,2)
})

// 完整挂载、卸载、对话框和回答菜单走产品实际函数。只替换浏览器节点及本机传输。
function simulatedWindow(){
  const calls=[],jobs=new Set(),notices=[],windows=new Map(),documents=new Map()
  const delay=()=>new Promise(r=>setImmediate(r))
  function node(tag='div'){
    const handlers=new Map(), attrs={}
    const n={tag,isConnected:true,style:{},dataset:{},childElementCount:0,scrollTop:0,open:false,
      setAttribute(k,v){attrs[k]=v},getAttribute:k=>attrs[k],removeAttribute(k){delete attrs[k]},
      toggleAttribute(k,v){if(v)attrs[k]='';else delete attrs[k]},
      addEventListener(type,fn){handlers.set(type,fn)},fire(type,event){handlers.get(type)?.(event)},
      remove(){n.isConnected=false},append(item){n.child=item},closest:()=>null,matches:()=>false,
      querySelector:()=>null,querySelectorAll:()=>[],focus(){if(c.root)c.root.activeElement=n},
      showModal(){n.open=true},close(){n.open=false;n.onclose?.()},
      attachShadow(){
        const s=node('影子根'),scroll=node('滚动区')
        s.fields=new Map()
        s.querySelector=q=>q==='.shell'?scroll:null
        s.activeElement=null
        return s
      }}
    return n
  }
  const shell=node(),header=node(),entry=node()
  const c={calls,delay,jobs,notices,windows,documents,node,feedbackIcon:'<svg></svg>',
    saves:{version:0,pending:new Map(),patches:new Map(),errors:new Map(),running:0},
    document:{activeElement:node(),documentElement:node(),hidden:false,
      createElement:node,querySelector:()=>shell,getElementById:id=>id==='root'?header:undefined,
      addEventListener:(k,f)=>documents.set(k,f)},
    window:{addEventListener:(k,f)=>windows.set(k,f)},
    CSSStyleSheet:class{replaceSync(){}},requestAnimationFrame:fn=>{fn();return 1},
    AbortController,
    setTimeout(fn,ms){const q={fn,ms};jobs.add(q);return q},clearTimeout(q){jobs.delete(q)},
    suspended:false,attached:true,appearanceReady:true,host:null,root:null,main:null,anchor:null,
    returnEnabled:false,returnPlace:undefined,returnEpoch:0,panel:'panel',on:'page',entry,place:node(),
    pendingOpen:0,entryGuidance:false,entryWatch:null,positioned:'positioned',surface:null,
    pointerFocus:null,lastFocus:null,readings:[],generation:0,locked:false,paused:false,
    route:'',state:{},lastMarkup:'',openingThread:false,enhanced:false,retryAction:null,reading:null,
    poll:null,toastTimer:null,cancelDialog:null,abort:null,listPlace:null,priorPage:null,feedbackOrigin:false,feedbackEnabled:true,tabPlaces:new Map(),pack:{},enabled:true,
    active:()=>Boolean(c.host?.isConnected&&c.root&&c.main?.isConnected),
    $:id=>{
      if(!c.root)return
      if(!c.root.fields.has(id))c.root.fields.set(id,node(id))
      return c.root.fields.get(id)
    },
    setTheme(){},themeWatch:{observe(){},disconnect(){}},
    avoidOverlay(){},appearance:{render(){},saveGlass(){}},
    feedback:{detach(){},mount(from){notices.push(from?'回答入口':'反馈页')},back(){return false}},
    flush(){},layout(el,html){el.markup=html;el.childElementCount=1},
    fail(msg){throw Error(msg)},clearProgress(){},progress(){},status(){},revealTab(){},help(){},
    call:async(name,args)=>{
      calls.push({name,...JSON.parse(JSON.stringify(args))})
      assert.equal(name,'studio_view','不得自动执行实际动作')
      if(c.stall){const promise=c.stall;c.stall=null;await promise}
      return {html:'本次读取的 '+args.view,feedbackEnabled:true,returnEnabled:c.enabled,
        enhanced:true,refreshMs:args.view==='performance'?3000:0}
    }
  }
  for(const name of ['syncRevision','entryPreference','watchEntry','entryUnavailable','clearEntryWatch',
    'returnPreference','lastPlace','readView','position','cacheAmounts','render','enter','leave','back','schedule','ask','act','replyMenu']){
    c[name]=controller(name,c)
  }
  c.workspace=workspaceFixture(c)
  return c
}
test('阶段收益：原版点击和键盘都只滚动 Studio，避开吸顶导航并把焦点交给原卡标题',async()=>{
  const a=simulatedWindow()
  a.enter();await a.delay()
  await a.render('cache',{period:'month',page:3})
  const calls=a.calls.length,view=a.state
  const button=a.$('phase-locate'),title=a.$('phase-savings'),scroll=a.root.querySelector('.shell')
  button.dataset.bind=JSON.stringify({locate:'phase'})
  button.closest=q=>q.includes('button[data-bind]')?button:null
  a.main.contains=n=>n===title
  scroll.querySelector=q=>q==='header'?{getBoundingClientRect:()=>({bottom:147})}:null
  title.getBoundingClientRect=()=>({top:1680-scroll.scrollTop})
  let focused=0
  title.focus=options=>{assert.equal(options.preventScroll,true);focused++;a.root.activeElement=title}
  const click=(trusted,detail)=>a.root.fire('click',{target:button,isTrusted:trusted,detail,stopPropagation(){}})
  click(false,1)
  assert.equal(focused,0)
  for(const key of [null,'Enter',' ']){
    scroll.scrollTop=54
    if(key){
      // 浏览器在原生按钮上将未被拦截的键盘激活转换为 detail=0 的 click。
      a.root.fire('keydown',{target:button,isTrusted:true,key,preventDefault(){assert.fail('不应拦截原生按钮键盘激活')}})
    }
    click(true,key?0:1)
    await a.delay()
    assert.equal(scroll.scrollTop,1521)
    assert.equal(a.root.activeElement,title)
  }
  assert.equal(focused,3)
  a.main.contains=()=>false
  scroll.scrollTop=90
  click(true,1)
  await a.delay()
  assert.equal(scroll.scrollTop,90)
  assert.equal(focused,3)
  assert.equal(a.route,'cache')
  assert.equal(a.state,view)
  assert.equal(a.calls.length,calls,'定位不能刷新、调工具或更换原版路由')
  a.leave(true)
})
test('阶段收益：备用界面只调整本框架的文档位置，失效按钮不能改变滚动或发请求',async()=>{
  const script=fs.readFileSync(path.join(__dirname,'../crates/studio-rs/resources/host.js'),'utf8')
  const from=script.indexOf('async function run(node)'),to=script.indexOf("\ndocument.addEventListener('click'",from)
  assert.ok(from>0&&to>from)
  const scroll={scrollTop:67}
  const button={dataset:{bind:JSON.stringify({locate:'phase'})}}
  let focused=0
  const title={getBoundingClientRect:()=>({top:945-scroll.scrollTop}),
    focus(opts){assert.equal(opts.preventScroll,true);focused++}}
  const env={route:'cache',locked:false,closed:false,ready:true,
    $:id=>id==='phase-locate'?button:id==='phase-savings'?title:null,
    main:{contains:n=>n===title},document:{scrollingElement:scroll,
      querySelector:q=>q==='.shell>header'?{getBoundingClientRect:()=>({bottom:55})}:null},
    render:()=>assert.fail('不应重载页面'),call:()=>assert.fail('不应向宿主发消息')}
  const run=vm.runInNewContext('('+script.slice(from,to).trim()+')',env)
  await run(button)
  assert.equal(scroll.scrollTop,878)
  assert.equal(focused,1)
  scroll.scrollTop=17
  await run({...button})
  env.route='home'
  await run(button)
  assert.equal(scroll.scrollTop,17)
  assert.equal(focused,1)
})
test('F05 同窗从原版其他线程重开性能页，另一窗口冷启为用量，旧定时器不会继续读取',async()=>{
  const a=simulatedWindow(),b=simulatedWindow()
  a.enter();await a.delay()
  assert.equal(a.route,'home')
  await a.render('performance',{})
  a.root.querySelector('.shell').scrollTop=343.7
  assert.equal(a.jobs.size,1)
  const late=[...a.jobs][0]
  const side=a.node()
  const target={closest:q=>q==='#app-shell-sidebar'?side:q.includes('section-toggle')?null:side}
  a.documents.get('click')({isTrusted:true,target,composedPath:()=>[target]})
  assert.equal(a.active(),false)
  assert.equal(a.jobs.size,0)
  assert.deepEqual({...a.returnPlace},{view:'performance',top:344})
  assert.equal(a.tabPlaces.size,0)
  b.enter();await b.delay()
  assert.equal(b.route,'home');assert.equal(b.calls.length,1)
  late.fn()
  assert.equal(a.calls.length,2)
  a.enter();await a.delay();late.fn()
  assert.equal(a.route,'performance')
  assert.equal(a.root.querySelector('.shell').scrollTop,344)
  assert.equal(a.calls.length,3)
  assert.ok(a.calls[2].reopen)
  assert.deepEqual(a.calls[2].state,{reuse:false})
  a.leave(true);b.leave(true)
})
test('F05 换会话后不恢复筛选编号；取消确认和未完成对话框都不会重放动作',async()=>{
  const a=simulatedWindow()
  a.enter();await a.delay()
  await a.render('cache',{thread:'合成编号',period:'custom',from:'2000-01-01'})
  a.root.querySelector('.shell').scrollTop=476
  a.leave(true);a.enter();await a.delay()
  assert.deepEqual(a.calls.at(-1),{name:'studio_view',view:'cache',state:{reuse:false},reopen:true})
  const action={type:'button',dataset:{bind:JSON.stringify({call:'studio_route_scan',confirm:['演练','不启动测试','确认']})}}
  let dialog=a.act(action)
  a.$('deny').onclick({isTrusted:true})
  await dialog
  assert.equal(a.locked,false)
  a.leave(true);a.enter();await a.delay()
  assert.equal(a.route,'cache')
  dialog=a.act(action)
  assert.equal(a.$('confirm').open,true)
  a.leave(true);await dialog
  assert.equal(a.returnPlace,undefined)
  a.enter();await a.delay()
  assert.equal(a.route,'home')
  assert.ok(a.calls.every(row=>row.name==='studio_view'))
})
test('F05 原版回答菜单优先于已保存的位置，不读取回答，不自动进入查询或确认',async()=>{
  const a=simulatedWindow()
  a.enter();await a.delay()
  await a.render('settings',{})
  a.leave(false)
  assert.equal(a.returnPlace.view,'settings')
  const trigger=a.node(),menu=a.node(),sample=a.node()
  trigger.setAttribute('aria-controls','testmenu')
  trigger.setAttribute('aria-expanded','true')
  for(const key of ['textContent','innerText','outerHTML'])Object.defineProperty(trigger,key,{get(){throw Error('不能读取回答')}})
  trigger.closest=q=>q==='[data-app-shell-workspace-row]'?a.workspace.state.row:q.startsWith('#root main')?trigger:null
  menu.matches=()=>true
  menu.querySelector=q=>q==='[role=menuitem]'?sample:null
  a.document.getElementById=id=>id==='testmenu'?menu:null
  a.replyMenu({isTrusted:true,type:'pointerdown',button:0,target:trigger})
  menu.child.fire('click',{isTrusted:true,stopPropagation(){},preventDefault(){}})
  await a.delay()
  assert.equal(a.route,'feedback')
  assert.equal(a.returnPlace,undefined)
  assert.deepEqual(a.notices,['回答入口'])
  assert.deepEqual(a.calls.at(-1),{name:'studio_view',view:'feedback',state:{reuse:false}})
  a.leave(true);a.enter();await a.delay()
  assert.equal(a.route,'home')
})
test('F05 上次导航读取迟到、正在输入、切换开关或关闭页面，都不带回旧内容',async()=>{
  const a=simulatedWindow()
  a.enter();await a.delay()
  let resolve
  a.stall=new Promise(r=>{resolve=r})
  const old=a.render('settings',{})
  a.leave(false)
  assert.equal(a.returnPlace,undefined)
  a.enter();await a.delay()
  resolve();await old
  assert.equal(a.route,'home')
  await a.render('cache',{})
  a.root.activeElement={matches:()=>true}
  a.leave(true)
  assert.equal(a.returnPlace,undefined)
  a.enter();await a.delay();await a.render('settings',{})
  a.leave(true)
  a.enabled=false
  a.enter();await a.delay()
  assert.equal(a.route,'home')
  assert.equal(a.returnEnabled,false)
  a.leave(true)
  assert.equal(a.returnPlace,undefined)
})
test('F05 其他窗口关闭时立即丢弃落点，重新启用或旧请求迟到都不能带回来',async()=>{
  const a=simulatedWindow()
  a.enter();await a.delay();await a.render('settings',{})
  a.leave(true)
  assert.equal(a.returnPlace.view,'settings')
  a.returnPreference(false)
  assert.equal(a.returnPlace,undefined)
  a.returnPreference(true);a.enter();await a.delay()
  assert.equal(a.route,'home')
  await a.render('cache',{})
  a.leave(true)
  let unlock
  a.stall=new Promise(r=>{unlock=r})
  a.enter()
  a.returnPreference(false);a.returnPreference(true)
  unlock();await a.delay()
  assert.equal(a.route,'home')
  assert.equal(a.returnPlace,undefined)
})
test('F05 回答菜单发起的整次访问都是临时入口，普通入口中的手动切换才记住设置',async()=>{
  for(const temporary of [true,false]){
    const a=simulatedWindow()
    if(!temporary){a.enter();await a.delay()}
    a.feedbackOrigin=temporary
    if(temporary){a.enter('feedback');await a.delay()}
    else await a.render('feedback',{})
    await a.render('settings',{})
    await a.render('feedback',{})
    assert.equal(a.notices.at(-1),'反馈页')
    await a.render('settings',{})
    a.leave(true);a.enter();await a.delay()
    assert.equal(a.route,temporary?'home':'settings')
  }
})

function workspaceFixture(c) {
  const row=c.node(),box=c.node(),page=c.node('main'),pane=c.node(),entry=c.entry
  const state={row,box,page,pane,entry}
  const rect=(left,right,top=36,bottom=816)=>({left,right,top,bottom,width:right-left,height:bottom-top})
  const full=rect(260,1280)
  row.getBoundingClientRect=()=>rect(0,1280)
  row.closest=q=>q==='[data-app-shell-frame]'?row:null
  const side={getBoundingClientRect:()=>rect(0,260)}
  row.querySelector=q=>q==='#app-shell-sidebar'?side:null
  row.contains=()=>true
  page.parentElement=box;box.parentElement=row
  for (const n of [box,page]){
    n.getBoundingClientRect=()=>n===page&&state.pageBox?state.pageBox:full
    n.checkVisibility=()=>!state.invisible
    n.contains=child=>child===n || (n===box && child===page)
    n.append=section=>{
      section.offsetParent=state.displaced?row:n
      section.getBoundingClientRect=()=>state.displaced?row.getBoundingClientRect():full
      section.clientWidth=full.width;section.clientHeight=full.height
      section.checkVisibility=()=>true
      section.closest=entry.closest
      state.section=section
    }
  }
  entry.closest=page.closest=q=>q==='[data-app-shell-workspace-row]'?row:state.inactive?page:null
  pane.closest=q=>q==='[data-app-shell-main-surface]'&&!state.noSurface?page:
    q==='[data-app-shell-main-pane]'?page:null
  c.document.elementFromPoint=x=>{
    if(state.obstruction && x>1000)return null
    return state.section?.isConnected?state.section:pane
  }
  c.getComputedStyle=n=>({position:n===box?'static':'relative'})
  c.workspaceTarget=controller('workspaceTarget',c)
  return {state,rect}
}
test('Studio 按可见工作区挂载，跳过占位 main，主面板无盒或只占左栏时使用共同上级',async()=>{
  for(const shape of ['完整','无盒','分栏','只标主面板']){
    const c=simulatedWindow()
    const {state,rect}=c.workspace
    c.document.querySelector=()=>{throw Error('不能把文档中的首个 main 当作活动工作区')}
    if(shape==='无盒')state.pageBox=rect(0,0,0,0)
    if(shape==='分栏')state.pageBox=rect(260,880)
    if(shape==='只标主面板')state.noSurface=true
    c.enter();await c.delay()
    const parent=['无盒','分栏'].includes(shape)
    assert.equal(c.anchor,parent?state.box:state.page)
    assert.equal(state.box.getAttribute(c.positioned),parent?'':undefined)
    assert.equal(c.entry.getAttribute('aria-expanded'),'true')
    state.obstruction=true
    assert.equal(c.workspaceTarget(c.host),true,'临时遮罩不影响打开的页面')
    state.inactive=true
    assert.equal(c.workspaceTarget(c.host),false)
    c.leave(false)
    assert.equal(state.box.getAttribute(c.positioned),undefined)
    assert.equal(c.entry.getAttribute('aria-expanded'),'false')
  }
})
test('宿主错位、未激活、不可见或右栏不能点击时不选中、不藏标题、不启动请求',()=>{
  for(const key of ['displaced','inactive','invisible','obstruction']){
    const c=simulatedWindow()
    const {state,rect}=c.workspace
    state[key]=true;state.pageBox=rect(0,0,0,0)
    c.enter()
    for(let i=0;i<10&&c.jobs.size;i++){
      const job=[...c.jobs][0]
      c.jobs.delete(job);job.fn()
    }
    assert.equal(c.jobs.size,0)
    assert.equal(c.host,null)
    assert.equal(c.calls.length,0)
    assert.notEqual(c.entry.getAttribute('aria-expanded'),'true')
    assert.equal(c.document.getElementById('root').getAttribute('data-studio-open'),undefined)
    assert.equal(state.box.getAttribute(c.positioned),undefined)
    assert.notEqual(state.section?.isConnected,true)
  }
})
test('延迟出现的工作区可重试，第二次点击取消，折叠侧栏时可从回答的按钮进入',async()=>{
  const c=simulatedWindow()
  const {state}=c.workspace
  state.obstruction=true
  c.enter();c.enter()
  assert.equal(c.jobs.size,0)
  assert.equal(c.calls.length,0)
  c.entry=c.node('已收起但未卸载的入口')
  c.entry.closest=()=>{throw Error('不能让隐藏入口替代当前回答的工作区')}
  c.feedbackOrigin=true;c.pointerFocus=state.entry
  c.enter('feedback')
  assert.equal(c.calls.length,0)
  state.obstruction=false
  const job=[...c.jobs][0]
  c.jobs.delete(job);job.fn()
  await c.delay()
  assert.equal(c.route,'feedback')
  c.leave(false)
})
test('侧栏移出工作区时只采用同一框架内唯一可点到的原生区域，拒绝二义和跨框架',async()=>{
  for(const mode of ['唯一','重叠保活','异框架','二义','无主面板']){
    const c=simulatedWindow()
    const {state}=c.workspace
    const {entry,row,pane}=state
    const frame=c.node()
    entry.closest=q=>q==='[data-app-shell-frame]'?frame:null
    row.closest=q=>q==='[data-app-shell-frame]'?(mode==='异框架'?c.node():frame):null
    row.checkVisibility=()=>true
    if(mode==='无主面板')pane.closest=()=>null
    const extra={...row,contains:()=>mode==='二义'}
    frame.querySelectorAll=q=>{
      assert.equal(q,'[data-app-shell-workspace-row]')
      return mode==='唯一'?[row]:[extra,row]
    }
    c.enter();await c.delay()
    assert.equal(c.active(),mode==='唯一'||mode==='重叠保活')
    assert.equal(c.calls.length,c.active()?1:0)
    c.leave(false)
  }
})


function delayedEntry(){
  const c=simulatedWindow(),label=c.node('span')
  label.textContent='Studio'
  c.entry.setAttribute('aria-label','Studio')
  c.entry.querySelector=q=>q==='span'?label:null
  c.workspace.state.obstruction=true
  c.entryPreference(true)
  function next(ms){
    const job=[...c.jobs][0]
    assert.equal(job?.ms,ms)
    c.jobs.delete(job)
    job.fn()
  }
  function expireAttempts(){
    for(let i=0;i<6;i++)next(60)
  }
  return {c,label,next,expireAttempts}
}
test('F06 异常时原地提示重试，不切换标题、不抢焦点；点原按钮即可进入',async()=>{
  const {c,label,expireAttempts}=delayedEntry(),focus=c.document.activeElement
  c.enter();expireAttempts()
  assert.match(label.textContent,/未就绪.*重试/)
  assert.match(c.entry.getAttribute('aria-label'),/工作区未就绪/)
  assert.equal(c.entry.getAttribute('aria-current'),undefined)
  assert.equal(c.document.getElementById('root').getAttribute('data-studio-open'),undefined)
  assert.equal(c.document.activeElement,focus)
  assert.equal(c.calls.length,0)
  c.workspace.state.obstruction=false
  c.enter();await c.delay()
  assert.equal(label.textContent,'Studio')
  assert.equal(c.entry.getAttribute('aria-label'),'Studio')
  assert.equal(c.root.activeElement,c.$('return'))
  assert.equal(c.route,'home')
  assert.equal(c.calls.length,1)
  assert.equal(c.jobs.size,0)
  c.leave(false)
})
test('F06 临时遮挡消失后只开一次，重复点击、切到聊天、Esc 或切后台可打断重试',async()=>{
  const {c,label,next}=delayedEntry()
  c.enter();next(60)
  assert.equal(label.textContent,'Studio')
  c.workspace.state.obstruction=false
  next(60);await c.delay()
  assert.equal(c.calls.length,1)
  assert.equal(c.entryWatch,null)
  c.leave(true)
  for(const action of ['click','pointerdown','visibilitychange','keydown']){
    const {c,label}=delayedEntry()
    c.enter()
    if(action==='click')c.enter()
    else c.documents.get(action)({isTrusted:true,key:action==='keydown'?'Escape':'',composedPath:()=>[]})
    assert.equal(c.jobs.size,0)
    assert.equal(c.calls.length,0)
    assert.equal(c.entryWatch,null)
    assert.equal(label.textContent,'Studio')
  }
})
test('F06 提示到期或关闭分项即清除。关闭后仍有 c15 的安全判定，窄窗读数布局单独恢复',async()=>{
  for(const mode of ['自动清除','关闭分项']){
    const {c,label,next,expireAttempts}=delayedEntry()
    label.scrollWidth=133;label.clientWidth=95
    c.enter();expireAttempts()
    assert.equal(label.textContent,'Studio · 重试')
    if(mode==='自动清除')next(6000)
    c.entryPreference(false)
    assert.equal(c.jobs.size,0)
    assert.equal(label.textContent,'Studio')
    c.enter();expireAttempts()
    assert.equal(label.textContent,'Studio')
    assert.equal(c.calls.length,0)
    assert.match(c.entry.title,/未就绪/)
    c.workspace.state.obstruction=false
    c.enter();await c.delay()
    assert.equal(c.host.getAttribute('data-studio-guidance'),undefined)
    c.entryPreference(true)
    assert.equal(c.host.getAttribute('data-studio-guidance'),'')
    c.entryPreference(false)
    assert.equal(c.host.getAttribute('data-studio-guidance'),undefined)
    c.leave(false)
  }
})


test('F06 收栏时仅替换菜单内 Studio 自己的文本，关闭菜单后误开和晚到重试均被取消',async()=>{
  const {c,expireAttempts}=delayedEntry()
  const original=c.node('回答的菜单按钮'),item=c.node('Studio 菜单动作')
  const text={textContent:'反馈给 Studio'}
  item.querySelector=()=>({lastChild:text,clientWidth:158,scrollWidth:134})
  item.title='只打开反馈页，不附带回答内容。'
  original.closest=q=>q==='[data-app-shell-workspace-row]'?c.workspace.state.row:null
  c.feedbackOrigin=true;c.pointerFocus=original
  c.enter('feedback',0,item)
  expireAttempts()
  assert.equal(text.textContent,'Studio · 未就绪，重试')
  assert.equal(c.calls.length,0)
  assert.equal(c.entry.getAttribute('aria-label'),'Studio')
  c.documents.get('pointerdown')({isTrusted:true,composedPath:()=>[original]})
  assert.equal(c.jobs.size,0)
  assert.equal(text.textContent,'反馈给 Studio')
  assert.equal(item.title,'只打开反馈页，不附带回答内容。')
  c.feedbackOrigin=true;c.pointerFocus=original
  c.enter('feedback',0,item)
  item.remove()
  c.workspace.state.obstruction=false
  const retry=[...c.jobs][0]
  c.jobs.delete(retry);retry.fn()
  assert.equal(c.calls.length,0)
  assert.equal(c.jobs.size,0)
  assert.equal(c.entryWatch,null)
})
