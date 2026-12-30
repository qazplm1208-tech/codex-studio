// 只在启动器这次创建的原版主框架的独立脚本环境内运行。
// 不读取会话正文、用户输入、账号、凭据或站点存储。宿主页面不能通过 postMessage 调用本机操作。
(() => {
  'use strict'
  if (top !== self || location.protocol !== 'app:' || location.host !== '-' || location.pathname !== '/index.html') return false
  const pack = __STUDIO_PAYLOAD__
  if (typeof globalThis[pack.reply] === 'function') return true
  const emit = globalThis[pack.binding]
  if (typeof emit !== 'function') return false
  const link = 'data-codex-studio-entry', panel = 'data-codex-studio-view'
  const on = 'data-codex-studio-active'
  const positioned = 'data-codex-studio-positioned'
  const shellStyle = new CSSStyleSheet()
  shellStyle.replaceSync([
    // 窄窗时原版将左右动作从中间工具栏拆出；只隔离内容标题行，系统标题栏保持可用。
    '#root[data-studio-open] header.shell-header-controls,#root[data-studio-open] header.shell-header-controls *{visibility:hidden!important;pointer-events:none!important}',
    '#root[data-studio-open] #app-shell-sidebar [data-app-action-sidebar-thread-row][aria-current=page]:not(:hover){background-color:transparent!important}',
    // 新聊天使用固定区的按钮，不属于会话行。只消除同组非悬停的重复选中底色。
    '#root[data-studio-open] #app-shell-sidebar .gap-nav-row-gap:has(> button['+link+'][data-studio-guidance][aria-expanded=true]) button.sidebar-item[aria-current=page]:not(['+link+']):not(:hover){background-color:transparent!important}',
    '#root ['+positioned+']{position:relative!important}',
    '#root ['+on+'] > :not(['+panel+']){visibility:hidden!important;pointer-events:none!important}',
    '#root ['+panel+']{position:absolute;inset:0;visibility:visible;overflow:hidden;isolation:isolate;z-index:3;opacity:0}',
    '#root ['+on+'] > ['+panel+']{opacity:1}',
    '#app-shell-sidebar button['+link+']{display:flex;align-items:center;width:100%;-webkit-app-region:no-drag}',
    // 原版首次挂载可能临时选中“新聊天”，它的选中背景不能随行高样式一起继承。
    '#app-shell-sidebar button['+link+'][aria-expanded=false]:not(:hover){background-color:transparent!important}',
    '#app-shell-sidebar button['+link+']:hover{background-color:var(--color-background-secondary-ghost-hover,color-mix(in srgb,currentColor 5%,transparent))}',
    '#app-shell-sidebar button['+link+'][aria-current="page"]{background-color:color-mix(in srgb,currentColor 6.4%,transparent)}',
    '#app-shell-sidebar button['+link+'] svg{flex:none;display:block}',
    '[role=menu] button[data-codex-studio-feedback-item]{width:100%;text-align:start;-webkit-app-region:no-drag}',
    '[role=menu] button[data-codex-studio-feedback-item]:is(:hover,:focus-visible){background:var(--color-background-secondary-ghost-hover)}'
  ].join('\n'))
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, shellStyle]
  let entry, place, host, root, main, anchor, lastFocus, attached = false
  let pendingOpen=0, surface, entryWatch, entryGuidance=pack.entryGuidance===true
  let pendingId = 0, generation = 0, poll, toastTimer, abort, cancelDialog
  let route = '', state = {}, lastMarkup = '', locked = false, paused = false, openingThread = false
  let enhanced = false, progressTimer, slowTimer, retryAction, reading, pointerFocus, listPlace
  let suspended = false, appearanceReady = false, reviewRail
  const tabPlaces = new Map()
  // 只保留本窗口的单项值，不把表单、页面或控件引用交给后台保存。
  const saves = {pending:new Map(), patches:new Map(), errors:new Map(), version:0, running:0, slow:false, timer:null}
  let returnEnabled=false, returnPlace, returnEpoch=0
  function returnPreference(enabled){
    returnEpoch++
    returnEnabled=enabled===true
    returnPlace=undefined
    syncRevision('F05',returnEnabled)
  }
  function syncRevision(id,enabled,checked=saves.pending.get('revision-'+id)?.wanted ?? enabled){
    const input=$('revision-'+id)
    if(input?.dataset.bind){
      const action=JSON.parse(input.dataset.bind)
      action.args.enabled=!checked
      input.dataset.bind=JSON.stringify(action)
      input.defaultChecked=enabled
      input.checked=checked
    }
  }
  function entryPreference(enabled){
    entryGuidance=enabled===true
    if(!entryGuidance)clearEntryWatch()
    host?.toggleAttribute('data-studio-guidance',entryGuidance)
    entry?.toggleAttribute('data-studio-guidance',entryGuidance)
    syncRevision('F06',entryGuidance)
  }
  // 只在本窗口内记住四个只读落点及整数位置。绝不复用上一次的参数或页面内容。
  function lastPlace(){
    if(!returnEnabled || !active() || locked || suspended || openingThread || feedbackOrigin || reading ||
       retryAction || $('confirm')?.open || !['home','cache','performance','settings'].includes(route))return
    if(root.activeElement?.matches('textarea,input:not([type=range]):not([type=checkbox])'))return
    const y=root.querySelector('.shell').scrollTop
    return {view:route,top:Number.isFinite(y)?Math.max(0,Math.min(1000000,Math.round(y))):0}
  }
  const held = new Map()
  const $ = id => root && root.getElementById(id)
  const active = () => Boolean(host && host.isConnected && root && main && main.isConnected)
  const glassRevision=(name,args)=>name==='studio_revision' && ['V02','V03','F04'].includes(args.id)
  const call = (name, args, saving = false) => new Promise((resolve, reject) => {
    const appearanceAction = name==='studio_appearance' || name==='studio_glass' || glassRevision(name,args)
    const windowAction=appearanceAction || name==='studio_thread_review' || (name==='studio_revision' && ['F05','F06'].includes(args.id))
    if (windowAction && (!attached || !appearanceReady || suspended)) return reject(Error('请在原版主窗口中设置。'))
    if (saving && (!attached || suspended)) return reject(Error('Studio 窗口已关闭。'))
    const persistent = windowAction || saving
    if ((!active() && !persistent) || held.size >= 8) return reject(Error('操作较多，请稍后重试。'))
    const id = ++pendingId
    const timer = setTimeout(() => {
      held.delete(id)
      reject(saving ? uncertainSave() : Error('本机操作超时，请重试。'))
    }, name === 'studio_view' || name==='studio_thread_review' || (name === 'studio_appearance' && args.action === 'state') ? 60000 : 1200000)
    held.set(id, {resolve, reject, timer, persistent, windowAction, saving})
    try { emit(JSON.stringify({id, name, args})) }
    catch (_) { clearTimeout(timer); held.delete(id); reject(Error('本机连接已关闭，请重新打开 Studio。')) }
  })
  const reply = message => {
    if (message.id === 0 && typeof message.entryGuidance==='boolean') {
      if(appearanceReady && !suspended)receivePreference('F06',message.entryGuidance)
      return
    }
    if (message.id === 0 && typeof message.returnEnabled==='boolean') {
      if(appearanceReady && !suspended)receivePreference('F05',message.returnEnabled)
      return
    }
    if (message.id === 0 && message.glass) {
      if (appearanceReady && !suspended) appearance.glassChanged(message)
      return
    }
    if (message.id === 0 && message.appearanceChanged === true) {
      if (appearanceReady && !suspended) appearance.changed()
      return
    }
    const item = held.get(message.id)
    if (!item) return
    clearTimeout(item.timer); held.delete(message.id)
    if (message.ok) item.resolve(message.data)
    else item.reject(Error(message.error || '本机操作没有完成。'))
  }
  Object.defineProperty(globalThis, pack.reply, {value: reply, configurable: false})
  const flush = (target = 'view') => {
    for (const [id, q] of held) {
      if ((target === 'view' && q.persistent) || (target === 'appearance' && !q.windowAction)) continue
      clearTimeout(q.timer); q.reject(q.saving ? uncertainSave() : Error('Studio 页面已关闭。'));held.delete(id)
    }
  }
  function isDark() {
    const el=document.documentElement
    return el.classList.contains('dark') || el.dataset.theme==='dark' || getComputedStyle(el).colorScheme==='dark'
  }
  const appearance = (
    __STUDIO_APPEARANCE__
  )({
    css:pack.backgroundCss, get:$, dark:isDark, filterRevisions:updateRevisionState,
    syncRevision:(id,enabled)=>rememberSetting('revision-'+id,enabled),
    send:action=>call('studio_appearance',{action}),
    storeGlass:args=>call('studio_glass',args),
    mark:applied=>host?.toggleAttribute('data-studio-glass',applied)
  })
  const feedback = (
    __STUDIO_FEEDBACK__
  )({get:$,request:args=>{
    if (['send','lookup','result'].includes(args.action) &&
        (saves.pending.has('revision-N01') || saves.pending.has('revision-F03'))) {
      return Promise.reject(Error('反馈设置正在保存，请稍后重试。'))
    }
    if (['reviews','reviewToggle','reviewDraft','clearReviews'].includes(args.action) &&
        (saves.pending.has('revision-B29') || saves.pending.has('revision-F03'))) {
      return Promise.reject(Error('工具评价设置正在保存，请稍后重试。'))
    }
    if (args.action==='reviewToggle') {
      // 用户可能在回执到达前已回到设置页。只更新已确认的 B29，不覆盖该页较新的操作。
      const key='revision-B29', stamp=saves.version
      return call('studio_feedback',args).then(data=>{
        if (data?.enabled===args.enabled && !saves.pending.has(key) && !(saves.patches.get(key)?.version>stamp)) {
          rememberSetting(key,data.enabled)
        }
        return data
      })
    }
    return call('studio_feedback',args)
  },ask,toast:(...args)=>toast(...args)})
  let feedbackEnabled=pack.feedbackEnabled, feedbackOrigin=false, priorPage
  const feedbackIcon='<svg width="16" height="16" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5.5 3h9a3 3 0 0 1 3 3v6a3 3 0 0 1-3 3H9l-4 2.5V15a3 3 0 0 1-2.5-3V6a3 3 0 0 1 3-3Z"/><path d="M6.5 7.3h7m-7 3.5h4.5"/></svg>'
  function registerAppearance() {
    if (!attached || suspended || !pack.backgroundCss) return
    // 官方 Windows 主壳标识为 electron。登记还要求已经挂载原版导航，启动器排除 Dot 与 Skydive。
    const ready = top === self && location.protocol === 'app:' && location.host === '-' &&
      location.pathname === '/index.html' && document.documentElement.dataset.codexWindowType === 'electron' &&
      !!document.querySelector('#root [data-app-shell-frame]')
    if (ready === appearanceReady) return
    appearanceReady = ready
    emit(JSON.stringify({id:0,name:'appearance_ready',args:{active:ready}}))
    if (ready) appearance.start()
    else {
      appearance.stop()
      flush('appearance')
    }
  }
  const windowType = new MutationObserver(()=>{registerAppearance();reviewRail?.sync()})
  function visibility() {
    if (suspended || !attached) return
    emit(JSON.stringify({id:0,name:'visibility',args:{hidden:document.hidden}}))
    if (appearanceReady) appearance.sync()
  }
  function announce() {
    emit(JSON.stringify({id:0,name:'mounted',args:{}}))
    if (pack.backgroundCss) {
      windowType.observe(document.documentElement,{attributes:true,attributeFilter:['data-codex-window-type']})
      registerAppearance()
      reviewRail?.sync()
    }
    visibility()
  }
  // 只响应用户在原版“最终回答”操作栏中打开的菜单。通过 aria-controls 精确关联；
  // 不读取或复制回答、标题、用户输入，也不观察聊天内容的变化。
  function replyMenu(event) {
    if (!event.isTrusted || !feedbackEnabled || saves.pending.has('revision-F03') || !appearanceReady || suspended || active()) return
    if (event.type==='pointerdown' ? event.button!==0 : event.repeat || !['Enter',' ','ArrowDown'].includes(event.key)) return
    const trigger=event.target.closest?.('#root main [data-local-conversation-final-assistant] .turn-action-controls[data-markdown-copy] button[aria-haspopup="menu"]')
    if (!trigger) return
    let frames=0
    function attach(){
      if (!trigger.isConnected || !feedbackEnabled || !appearanceReady || suspended || active()) return
      const id=trigger.getAttribute('aria-controls')
      const menu=id && document.getElementById(id)
      if (trigger.getAttribute('aria-expanded')!=='true' || !menu?.matches?.('[role=menu][data-radix-menu-content][data-state=open]')) {
        if (++frames<8) requestAnimationFrame(attach)
        return
      }
      const sample=menu.querySelector('[role=menuitem]')
      if (!sample || menu.querySelector('[data-codex-studio-feedback-item]'))return
      const button=document.createElement('button')
      button.type='button'
      button.className=sample.className
      button.setAttribute('role','menuitem')
      button.setAttribute('data-codex-studio-feedback-item','')
      button.setAttribute('aria-label','反馈给 Studio')
      button.title='只打开反馈页，不附带回答内容。'
      button.innerHTML='<span class="flex min-w-0 items-center gap-2 text-base">'+feedbackIcon+'反馈给 Studio</span>'
      button.addEventListener('click',e=>{
        if(!e.isTrusted || !button.isConnected || !feedbackEnabled || !appearanceReady ||
          suspended || active() || trigger.getAttribute('aria-controls')!==id) return
        e.preventDefault();e.stopPropagation()
        // 收栏时原入口不可见：先核对工作区，不可用时保留本条菜单动作供重试。
        if(entryGuidance && !entry?.getClientRects().length){
          pointerFocus=trigger;feedbackOrigin=true
          enter('feedback',0,button)
          return
        }
        // 原版会在焦点归还给触发按钮时收起菜单，不模拟点击其余项目。
        trigger.focus({preventScroll:true})
        requestAnimationFrame(()=>{
          if (suspended || active() || !feedbackEnabled || !appearanceReady)return
          pointerFocus=trigger
          feedbackOrigin=true
          enter('feedback')
        })
      })
      menu.append(button)
    }
    requestAnimationFrame(attach)
  }
  const toast = (text,ms=4300) => {
    if (!text || !active()) return
    clearTimeout(toastTimer)
    $('toast').textContent = text; $('toast').hidden = false
    toastTimer = setTimeout(() => { if ($('toast')) $('toast').hidden = true }, ms)
  }
  function clearProgress() {
    clearTimeout(progressTimer); clearTimeout(slowTimer)
    const p=$('progress')
    if (!p) return
    p.hidden=!saves.pending.size
    if (!p.hidden) p.textContent=p.title=saves.slow ? '保存设置尚未收到确认，请稍候。' : '正在保存设置…'
  }
  function progress(label, action = false) {
    clearProgress()
    if (!enhanced) return
    const show = message => {
      const p = $('progress')
      if (!p) return
      p.textContent = p.title = message
      p.hidden = false
    }
    progressTimer = setTimeout(() => show(label), 260)
    slowTimer = setTimeout(() => show(action ? '仍在处理，返回后操作会继续。' : '仍在读取，可切换页面。'), 9000)
  }
  function status(message = '', retry) {
    retryAction = retry
    const bar = $('status-line')
    if (!bar) return
    // 设置可能在下一次点击前返回失败。复用顶栏的空闲空间，不在开关上方插入新行。
    const issue=!message && saves.errors.size>0
    if (bar.hasAttribute('data-settings-error')!==issue) {
      bar.toggleAttribute('data-settings-error',issue)
      if (issue) $('actions').before(bar)
      else $('actions').parentElement.after(bar)
    }
    if (issue) message=Array.from(saves.errors.values()).join(' ')
    const text=$('status-text')
    if (text.textContent!==message) text.textContent=message
    if (issue) text.title=message
    else text.removeAttribute('title')
    $('retry').hidden = !retry
    bar.hidden = !message
  }
  function revealTab() {
    const nav = $('nav'), chosen = nav?.querySelector('[aria-current=page]')
    if (!chosen || !nav.clientWidth) return
    const box = nav.getBoundingClientRect(), pos = chosen.getBoundingClientRect()
    if (pos.left < box.left) nav.scrollLeft += pos.left - box.left - 10
    else if (pos.right > box.right) nav.scrollLeft += pos.right - box.right + 10
  }
  // 首次运行的原版引导会浮在主区左上角。只给真正挡住返回按钮的浮层让位，
  // 不读取气泡内容，不模拟关闭，不写入原版引导状态。
  function avoidOverlay(signal) {
    let obstacle, frame = 0
    const check = () => {
      frame = 0
      if (signal.aborted) return
      if (!active() || (!document.hidden && !$('confirm')?.open && !workspaceTarget(host))) return leave(false)
      const rect = host.getBoundingClientRect()
      const node = document.elementFromPoint(rect.left + 24, rect.top + 23)
      let match, offset = 0
      for (let n=node; n && !anchor.contains(n) && !n.contains(anchor); n=n.parentElement) {
        const b = n.getBoundingClientRect()
        if (b.width >= 120 && b.height >= 36 && b.height <= 142 && b.top <= rect.top + 14 &&
            b.left <= rect.left + 12 && b.bottom > rect.top + 24) {
          match = n
          offset = Math.ceil(b.bottom - rect.top + 4)
        }
      }
      if (obstacle !== match) {
        if (obstacle) resize.unobserve(obstacle)
        obstacle = match
        if (obstacle) resize.observe(obstacle)
      }
      host.style.paddingBlockStart = offset ? offset + 'px' : ''
    }
    const request = () => {if (!frame) frame = requestAnimationFrame(check)}
    const resize = new ResizeObserver(entries => {
      if (entries.some(entry => entry.target === $('nav'))) revealTab()
      request()
    })
    resize.observe(host)
    resize.observe($('nav'))
    const portals = new MutationObserver(request)
    portals.observe(document.body,{childList:true})
    for(let n=surface;n && !n.hasAttribute('data-app-shell-frame');n=n.parentElement){
      portals.observe(n,{childList:true,attributes:true,attributeFilter:['hidden','inert','aria-hidden','class','style']})
    }
    document.addEventListener('click',request,{capture:true,signal})
    document.addEventListener('visibilitychange',request,{signal})
    signal.addEventListener('abort',()=>{
      resize.disconnect();portals.disconnect();cancelAnimationFrame(frame)
    },{once:true})
    check()
  }
  function ask([title, message, label], find=$) {
    return new Promise(resolve => {
      const d = find('confirm')
      find('confirm-title').textContent = title
      find('confirm-detail').textContent = message
      find('allow').textContent = label || '确认'
      let done = false
      const finish = ok => {
        if (done) return
        done = true; cancelDialog = null
        if (d.open) d.close()
        resolve(ok)
      }
      cancelDialog = () => finish(false)
      find('deny').onclick = e => { if (e.isTrusted) finish(false) }
      find('allow').onclick = e => { if (e.isTrusted) finish(true) }
      d.oncancel = e => { e.preventDefault(); finish(false) }
      d.onclose = () => { if (!d.open) finish(false) }
      d.showModal()
    })
  }
  // 右键菜单可在没有打开 Studio 页面时使用。只临时挂载原确认控件，不切换当前会话。
  async function confirmThreadProtection(menu,details,signal) {
    if (cancelDialog || signal.aborted) return false
    const wrap=document.createElement('span'), template=document.createElement('template')
    wrap.style.cssText='position:absolute;width:0;height:0;overflow:visible'
    wrap.dataset.theme=isDark()?'dark':'light'
    wrap.style.colorScheme=wrap.dataset.theme
    const inner=wrap.attachShadow({mode:'closed'}), sheet=new CSSStyleSheet()
    sheet.replaceSync(pack.css)
    inner.adoptedStyleSheets=[sheet]
    template.innerHTML=pack.html
    inner.append(template.content.querySelector('#confirm'))
    // 原菜单会吞掉 Tab。只在确认框的两个按钮间切换，不让按住 Enter 的重复信号代替确认。
    inner.addEventListener('keydown',e=>{
      if (!e.isTrusted || e.isComposing || e.altKey || e.ctrlKey || e.metaKey) return
      e.stopPropagation()
      if (e.key==='Tab') {
        e.preventDefault()
        inner.getElementById(inner.activeElement?.id==='deny'?'allow':'deny').focus()
      } else if (e.repeat && (e.key==='Enter' || e.key===' ')) e.preventDefault()
    })
    menu.append(wrap)
    const result=ask(details,key=>inner.getElementById(key)), cancel=cancelDialog
    signal.addEventListener('abort',cancel,{once:true})
    try {return await result}
    finally {signal.removeEventListener('abort',cancel);wrap.remove()}
  }
  // 页面结构来源固定为本机模板，外部值在生成时已按文本转义；这里再次限制可嵌入节点。
  function layout(dest, html) {
    const block = document.createElement('template')
    block.innerHTML = html
    if (block.content.querySelector('script,object,iframe,embed,link,style,base,meta,form,foreignObject,img,video,audio')) throw Error('页面结构不正确。')
    for (const el of block.content.querySelectorAll('*')) {
      for (const attr of el.attributes) if (/^on|^(src|href|xlink:href|formaction|srcdoc)$/i.test(attr.name)) throw Error('页面包含未支持的链接或操作。')
    }
    dest.replaceChildren(block.content)
  }
  function schedule(ms, seq) {
    clearTimeout(poll)
    if (!ms || !active()) return
    if (document.hidden) { paused = true; return }
    poll = setTimeout(() => {
      if (!active() || seq !== generation) return
      if (document.hidden) { paused = true; return }
      if (locked || root.activeElement?.matches('input,select,textarea,[data-tip]')) return schedule(ms, seq)
      void render(route, state, true)
    }, Math.max(1000,ms))
  }
  function fail(message) {
    const box = document.createElement('div'), b = document.createElement('button')
    box.className = 'empty'; box.textContent = message
    b.className = 'btn'; b.type = 'button'; b.textContent = '重试'
    b.onclick = e => { if (e.isTrusted) void render(route || 'home', state) }
    box.append(b); main.replaceChildren(box)
  }
  // 原版自带的标题、输入区和滚动容器不重建；只记录当前面板内的列表位置和筛选。
  function position(view, next, scroll, revisit) {
    const top = scroll.scrollTop
    if(!route && revisit)return revisit.top
    if (!enhanced) return route === view ? top : 0
    if (route && route !== view) tabPlaces.set(route, {state, top})
    if (revisit) return revisit.top
    if (route !== view) return 0
    if (view !== 'resume') return top
    const listKey = s => JSON.stringify([s.search || '', s.page || 0])
    if (!state.thread && next.thread) listPlace = {key:listKey(state), top}
    if (state.thread && !next.thread) return listPlace?.key === listKey(next) ? listPlace.top : 0
    if (state.thread !== next.thread || state.confirmed !== next.confirmed || listKey(state) !== listKey(next)) return 0
    return top
  }
  function back() {
    if (route==='feedback' && feedback.back()) return
    if (route==='feedback' && priorPage && !locked) {
      const previous=priorPage
      priorPage=null
      void render(previous.route,previous.state,false,false,previous)
    } else if (enhanced && route === 'resume' && state.thread && !locked) {
      void render('resume', {...state, thread:'', confirmed:false})
    } else leave(true)
  }
  // 同一时刻只向读队列提交一个请求。连点相同页复用结果，切页时只保留最后的目标。
  async function readView(seq, args, stamp) {
    const key = JSON.stringify(args)
    if (reading?.key === key) return reading.promise
    if (reading) {
      try { await reading.promise } catch (_) {}
      if (seq !== generation || !active()) return
    }
    const request = {key, stamp, promise:call('studio_view', args)}
    reading = request
    try { return await request.promise }
    finally { if (reading === request) reading = null }
  }
  async function render(view, next, silent = false, reuse = false, revisit) {
    if (!active()) return
    const seq = ++generation
    clearTimeout(poll); paused = false; main.setAttribute('aria-busy', 'true')
    if (!silent) { status(); progress('正在读取本机数据…') }
    try {
      const reopening=!route && Boolean(revisit), epoch=returnEpoch
      const query={view,state:{...next,reuse}}
      if(reopening)query.reopen=true
      // 重复点击可能共用一份早于保存回执发出的读请求。
      const stamp=reading?.stamp ?? saves.version
      const data = await readView(seq,query,stamp)
      if (!active() || seq !== generation) return
      const later=id=>saves.patches.get('revision-'+id)?.version>stamp
      if (epoch===returnEpoch && !later('F05'))returnEnabled=data.returnEnabled===true
      if(reopening && data.returnEnabled!==true){view='home';revisit=undefined}
      else if(reopening && epoch!==returnEpoch)return render('home',{})
      if (!later('F02')) enhanced = data.enhanced === true
      const feedbackChanged=feedbackEnabled!==data.feedbackEnabled
      if (!later('F03')) feedbackEnabled=data.feedbackEnabled===true
      if (!enhanced) { tabPlaces.clear(); listPlace = null }
      const changed = route !== view
      if (changed || !silent || data.html !== lastMarkup) {
        const openHelp = !changed && main.querySelector('.quiet-view details[open]')
        const focused = root.activeElement
        const key = focused?.id
        const scroll = root.querySelector('.shell')
        const top = position(view, next, scroll, revisit)
        const navFocused = focused?.closest('nav') || focused?.closest('#actions')
        const fromPreview = enhanced && !changed && view === 'resume' && state.thread && !next.thread
        const toPreview = enhanced && !changed && view === 'resume' && next.thread && !state.thread
        const paging = enhanced && !changed && view === 'resume' && focused?.closest('.pager,.task-pages')
        if (changed || feedbackChanged || !$('nav').childElementCount) {
          layout($('nav'),data.nav);layout($('actions'),data.actions)
          if(!feedbackEnabled || !appearanceReady)$('feedback-entry')?.remove()
          else if(later('F03')) syncFeedbackEntry(saves.patches.get('revision-F03').entry)
          revealTab()
        }
        if (route==='feedback'){
          const leftPage=changed || !feedbackEnabled || !appearanceReady
          feedback.detach(false,leftPage)
        }
        if (view==='feedback' && changed && route)priorPage={route,state,top:scroll.scrollTop}
        if (changed && view!=='feedback')priorPage=null
        // 只在同一次设置页重绘时接回筛选。它不进 state、页签落点或任何宿主请求。
        const keepFilter=!changed && view==='settings' && $('revision-query') &&
          {query:$('revision-query').value,changed:$('revision-changed').checked}
        layout(main,data.html)
        if(enhanced && view==='cache')cacheAmounts(main)
        // 回答菜单发起的整次访问不记落点；期间从其他页手动再进反馈，仍按普通表单提示。
        if (view==='feedback' && feedbackEnabled && appearanceReady)feedback.mount(feedbackOrigin && !priorPage)
        const backLabel = view==='feedback' && priorPage ? '返回上一个 Studio 页面' : enhanced && view === 'resume' && next.thread ? '返回接续任务列表' : '返回原页面'
        $('return').setAttribute('aria-label',backLabel)
        $('return').title = backLabel + ' (Esc)'
        if (view === 'settings') {
          if (data.revisions) {
            const revisions = document.createElement('div')
            layout(revisions, data.revisions)
            const title = main.querySelector('.title')
            if (title) title.after(revisions); else main.prepend(revisions)
          }
          for (const [id,change] of saves.patches) {
            if (change.version>stamp) reflectSetting(id,change.saved)
            else saves.patches.delete(id)
          }
          for (const [id,change] of saves.pending) reflectSetting(id,change.saved,change.wanted)
          appearance.render()
          if (keepFilter && $('revision-query')) {
            $('revision-query').value=keepFilter.query
            $('revision-changed').checked=keepFilter.changed
          }
          if (data.revisions) updateRevisionState()
        }
        let target = key ? $(key) : null
        // 设置齿轮重建后，F02 关闭时也把焦点留在原按钮，便于再按 Enter 定位。
        if (navFocused && changed && (enhanced || (view==='settings' && $('revision-filter')))) {
          target = $('nav').querySelector('[aria-current=page]') || $('actions').querySelector('.current,[aria-current=page]')
        }
        if (toPreview) target = main.querySelector('.taskbar button')
        if (paging) {
          const buttons = main.querySelectorAll('.task-pages button')
          const sameDirection = buttons[focused.matches(':first-child') ? 0 : 1]
          target = sameDirection?.disabled ? main.querySelector('.task-pages span') : sameDirection
        }
        if (fromPreview) {
          target = Array.from(main.querySelectorAll('.tasks button[data-bind]')).find(n =>
            JSON.parse(n.dataset.bind).set?.thread === state.thread)
        }
        target?.focus({preventScroll:true})
        if (openHelp) { const el=main.querySelector('.quiet-view details'); if(el) el.open=true }
        if (view === 'swarm') updateOrder()
        scroll.scrollTop = top
      }
      route = view; state = next; lastMarkup = data.refreshMs ? data.html : ''
      host.setAttribute('data-studio-route',view)
      schedule(data.refreshMs, seq)
    } catch (err) {
      if (!active() || seq !== generation) return
      if (!route) fail(err.message)
      else if (enhanced) status(err.message, () => render(view, next, false, reuse, revisit))
      else toast(err.message)
    } finally {
      if (active() && seq === generation) {clearProgress(); main.setAttribute('aria-busy','false')}
    }
  }
  function value(node) {
    return node.type==='checkbox' ? node.checked : node.type==='number' ? node.valueAsNumber : node.value.trim()
  }
  function cacheAmounts(container){
    const parts=container.querySelector('.cache-parts')
    if(!parts)return
    parts.classList.add('cache-amounts')
    // 只量 Studio 自己生成的数字长度；较长的完整数值优先独占一行。
    for(const amount of parts.querySelectorAll('strong')){
      const length=amount.textContent.length
      if(length>14)amount.style.setProperty('--amount-chars',String(length))
      if(length>20)parts.classList.add('long-total')
    }
  }
  function validThread(field) {
    const id = field.value.trim().toLowerCase()
    const error = $('thread-error')
    const problem = !id || /^[a-f\d]{8,32}$/.test(id) ? '' :
      /^[a-f\d]+$/.test(id) ? '编号需要 8–32 位，当前为 ' + id.length + ' 位。' :
      '请输入匿名编号，例如 ab12cd34ef56。不能使用会话标题、空格或连字符。'
    if (error) { error.textContent=problem; error.hidden=!problem }
    field.setAttribute('aria-invalid', String(Boolean(problem)))
    if (problem) field.focus()
    else field.value = id
    return !problem
  }
  function updateOrder() {
    const size = $('swarm-size'), order = $('swarm-order')
    if (!size || !order) return
    const n = size.value.trim(), nested = $('swarm-nested').checked
    const good = /^[1-9][0-9]{0,19}$/.test(n) && BigInt(n) < 18446744073709551615n
    $('copy-swarm').disabled = !good
    order.textContent = good ? '[蜂群 并发=' + n + (nested ? ' 嵌套=允许' : '') + ']' : '请输入有效的并发数量'
  }
  function syncFeedbackEntry(html) {
    if (!active()) return
    if (!feedbackEnabled || !appearanceReady) return $('feedback-entry')?.remove()
    if ($('feedback-entry')) return
    // 独立回退后端时，旧回执没有按钮模板；沿用回答菜单的反馈图标与固定导航动作。
    if (!html) {
      const button=document.createElement('button')
      button.id=button.className='feedback-entry'
      button.type='button'
      button.title='反馈与建议'
      button.setAttribute('aria-label',button.title)
      button.dataset.bind=JSON.stringify({to:'feedback'})
      button.innerHTML=feedbackIcon+'<span>反馈与建议</span>'
      return $('actions').prepend(button)
    }
    const part=document.createElement('div')
    layout(part,html)
    const button=part.querySelector('button#feedback-entry')
    if (button) $('actions').prepend(button)
  }
  // 旧配置的默认勾选不等于引擎已获准记录。只有此项自己的成功回执才能替代读页时的判断。
  function implicitUsage(rule) {
    return rule.usageRecorded===false && $('usageStats')?.defaultChecked===true && !saves.patches.has('usageStats')
  }
  // 模板只声明依赖关系。用本页最后确认的值判断，不能把排队中的操作或另一项的整份回执当作结果。
  function revisionHint(slot,enabled) {
    if (!enabled && slot.hidden) return
    const id=slot.closest('[data-revision]').dataset.revision, control=$('revision-'+id)
    if (!control) return
    const rule=JSON.parse(slot.dataset.dependencies)
    const off=key=>$(key)?.defaultChecked===false
    const keys=rule.keys.filter(off)
    let paths=rule.paths?.map(path=>path.filter(off)) || []
    if (paths.some(path=>!path.length)) paths=[]
    let blocked=rule.blocked || ''
    const implicit=implicitUsage(rule)
    if (implicit) blocked+='旧配置未明确开启用量记录，开关当前显示默认值。'
    const visible=enabled && control.defaultChecked && (blocked || keys.length || paths.length) &&
      (!rule.appearance || ($('appearance-settings')?.hidden===false && !$('revision-V01')?.disabled))
    const signature=visible ? JSON.stringify([blocked,keys,paths]) : ''
    // 其他开关保存或主题同步时，保留原定位按钮及其键盘焦点。
    if ((slot.dataset.state || '')===signature) return
    slot.dataset.state=signature
    slot.hidden=!visible
    slot.replaceChildren()
    control.setAttribute('aria-describedby','revision-tip-'+id+(visible?' '+slot.id:''))
    if (!visible) return
    function links(items,separator,prefix='') {
      items.forEach((key,index)=>{
        const input=$(key), button=document.createElement('button')
        const label=input.getAttribute('aria-label')
        const code=key.startsWith('revision-') ? key.slice(9) : ''
        button.type='button'
        button.className='link'
        button.dataset.dependency=key
        // 窄窗不挤占右侧开关；悬停和读屏仍给出完整设置名。
        button.textContent=prefix+(code || (key==='subagentTools'?'子代理工具':label))
        button.setAttribute('aria-label','定位 '+(code?code+' · ':'')+label)
        button.title=button.getAttribute('aria-label')+'，不更改开关'
        if (index) slot.append(separator)
        slot.append(button)
      })
    }
    if (!rule.appearance) slot.append(rule.status || '已开启，暂未生效。')
    if (blocked) slot.append(blocked)
    if (implicit) {
      links(['usageStats'],'','查看')
      slot.append('（只定位，手动切换才会保存）。')
    }
    if (keys.length) {
      slot.append(rule.appearance?'定位：':'定位未开启项：')
      links(keys,'、')
      slot.append('。')
    }
    if (paths.length) {
      slot.append('至少需要一条阶段路径：')
      paths.forEach((path,index)=>{
        if (index) slot.append(' 或 ')
        links(path,' + ')
      })
      slot.append('。')
    }
  }
  function updateRevisionState() {
    const gate=$('revision-F08'), list=$('revision-list')
    if (gate && list) {
      const focus=root.activeElement
      const pin=focus?.type==='checkbox' ? focus.getBoundingClientRect().top : null
      if (!gate.defaultChecked) delete list.dataset.located
      for (const slot of list.querySelectorAll('[data-dependencies]')) revisionHint(slot,gate.defaultChecked)
      if (pin!==null) root.querySelector('.shell').scrollTop+=focus.getBoundingClientRect().top-pin
    }
    filterRevisions()
  }
  function filterRevisions(resetLocation=false) {
    const bar=$('revision-filter'), gate=$('revision-F07')
    if (!bar || !gate) return
    const list=$('revision-list')
    const query=$('revision-query'), changed=$('revision-changed'), count=$('revision-count')
    // defaultChecked 是最后一次确认的值；出厂值另由每行的 data-default 提供。
    const enabled=gate.defaultChecked || (saves.pending.has(gate.id) && !bar.hidden)
    const gear=$('actions')?.querySelector('button.iconbtn.current')
    if (gear) gear.title=enabled ? 'Studio 设置（按 Enter 定位分项筛选）' : 'Studio 设置（按 Enter 定位 F07 恢复开关）'
    const focus=root.activeElement
    const pin=!enabled && !bar.hidden && focus===gate ? gate.getBoundingClientRect().top : null
    if (resetLocation || !enabled) delete list.dataset.located
    if (!enabled) {
      query.value=''
      changed.checked=false
      if (bar.hidden) return
    }
    bar.hidden=count.hidden=!enabled
    $('revision-clear').disabled=!query.value && !changed.checked
    const words=query.value.normalize('NFKC').toLowerCase().split(/\s+/).filter(Boolean)
    const locations=$('setting-locations')
    if (locations) settingLocations(locations,enabled && !changed.checked ? words : [],resetLocation)
    let shown=0, total=0, lostFocus=false, extra=''
    for (const row of list.querySelectorAll('[data-revision]')) {
      const id=row.dataset.revision, input=$('revision-'+id)
      // V01 在列表中只有快捷入口；外观不可用时，筛选也不能将它重新显示。
      const available=id!=='V01' || $('appearance-settings')?.hidden===false
      const value=row.dataset.default
      const modified=input && (value==='true' || value==='false') && String(input.defaultChecked)!==value
      const alias=id==='V01' ? input?.getAttribute('aria-label') || '' : ''
      // 不把新增的依赖提示和临时定位链接混入原来的搜索词。
      const tip=words.length && $('revision-tip-'+id)
      const label=tip && input ? id+' · '+input.getAttribute('aria-label')+tip.textContent : row.textContent
      const text=words.length && (label+' '+alias).normalize('NFKC').toLowerCase()
      // 完整编号只查编号本身，避免把说明里提到的依赖项也列出来。
      const match=words.every(word=>/^[a-z]\d+$/.test(word) ? id.toLowerCase().startsWith(word) : text.includes(word))
      const show=available && match && (!changed.checked || modified)
      const located=available && list.dataset.located===id
      if (available) total++
      if (show) shown++
      else if (located) extra=' · 另显示 '+id
      else if (row.contains(focus)) lostFocus=true
      row.hidden=!show && !located
    }
    const summary=!shown && locations?.hidden===false ? '分项 0 / '+total+' 项' :
      !shown ? (changed.checked && !words.length ? '没有非默认项' : '没有匹配项') :
      changed.checked || words.length ? shown+' / '+total+' 项' : '共 '+total+' 项'
    if (count.textContent!==summary+extra) count.textContent=summary+extra
    // 还原默认值后不把键盘焦点转交给相邻开关；关闭筛选自身时保持该开关在原位置。
    if (lostFocus && enabled) query.focus()
    if (!enabled && bar.contains(focus)) gate.focus()
    if (pin!==null) root.querySelector('.shell').scrollTop+=gate.getBoundingClientRect().top-pin
  }
  function clearRevisionFilter() {
    const query=$('revision-query'), changed=$('revision-changed')
    if (!query || $('revision-filter').hidden || (!query.value && !changed.checked)) return false
    query.value=''
    changed.checked=false
    filterRevisions(true)
    query.focus()
    return true
  }
  function settingLocations(box,words,reset) {
    const candidates=[]
    if ($('revision-F09')?.defaultChecked && words.length && !words.some(word=>/^[a-z]\d+$/.test(word))) {
      // 只读模板标记的标题、组名和固定别名，不读字段值、描述、路径或下拉选项。
      const phrase=words.join(' ')
      for (const label of main.querySelectorAll('label[data-setting-alias]')) {
        const name=label.textContent, group=label.closest('section')?.querySelector('h2')?.textContent
        if (!name || !group || !label.htmlFor) continue
        const title=name.normalize('NFKC').toLowerCase(), section=group.normalize('NFKC').toLowerCase()
        const aliases=label.dataset.settingAlias.split(' ')
        if (!words.every(w=>title.includes(w) || section.includes(w) || aliases.includes(w))) continue
        const rank=title===phrase ? 0 : aliases.includes(phrase) ? 1 : title.includes(phrase) ? 2 : 3
        candidates.push({id:label.htmlFor,name,group,rank})
      }
    }
    if (reset || !candidates.length) $('setting-return')?.remove()
    if (reset || candidates.length<=3) delete box.dataset.expanded
    if (!candidates.length) {
      box.hidden=true
      box.replaceChildren()
      return
    }
    candidates.sort((a,b)=>a.rank-b.rank)
    const expanded=box.dataset.expanded==='true'
    const top=expanded ? candidates : candidates.slice(0,3)
    const direct=top.length===1 || (top[0].rank<2 && top[0].rank!==top[1].rank)
    const signature=[direct,candidates.length,...top.map(item=>item.id)].join(':')
    if (!box.hidden && box.dataset.options===signature) return
    box.dataset.options=signature
    box.dataset.direct=String(direct)
    box.hidden=false
    box.replaceChildren(top.length===1?'设置位置 · Enter 定位':direct?'设置位置 · Enter 定位首项':'设置位置 · Enter 选择')
    for (const item of top) {
      const button=document.createElement('button')
      button.type='button'
      button.className='link'
      button.dataset.settingTarget=item.id
      button.textContent=item.name
      button.title=item.group+' · '+item.name+'（只定位，不更改）'
      button.setAttribute('aria-label','定位 '+item.group+' · '+item.name)
      box.append(button)
    }
    if (candidates.length>3) {
      const more=document.createElement('button')
      more.id='setting-more'
      more.type='button'
      more.className='link'
      more.textContent=expanded?'收起':'显示其余 '+(candidates.length-3)+' 项'
      more.title='在搜索框按 ↓ 定位此按钮'
      more.setAttribute('aria-expanded',String(expanded))
      box.append(more)
    }
  }
  function toggleSettingLocations(button) {
    const box=$('setting-locations')
    if (!box || box.hidden || !box.contains(button) || !$('revision-F09')?.defaultChecked ||
        locked || reading || suspended || $('confirm')?.open) return
    const expand=box.dataset.expanded!=='true'
    box.dataset.expanded=String(expand)
    filterRevisions()
    // 展开后直接接着前三项往下走；收起后仍停在同一动作上。
    focusSetting(expand ? box.querySelectorAll('button[data-setting-target]')[3] : $('setting-more'))
  }
  function locateSetting(button) {
    const box=$('setting-locations')
    if (!box || box.hidden || !box.contains(button) || !$('revision-F09')?.defaultChecked ||
        locked || reading || suspended || $('confirm')?.open) return false
    const next=$(button.dataset.settingTarget)
    if (!next || next.disabled || !main.contains(next) || !['checkbox','number','select-one'].includes(next.type)) return false
    const row=next.closest('.row'), label=row?.querySelector('label[data-setting-alias]')
    if (!label || label.htmlFor!==next.id || label.textContent!==button.textContent) return false
    $('setting-return')?.remove()
    const back=document.createElement('button')
    back.id='setting-return'
    back.type='button'
    back.className='link'
    back.dataset.settingFrom=next.id
    back.textContent=next.dataset.settingDraft ? '返回搜索（暂不保存）' : '返回搜索结果'
    back.title='按 Shift+Tab 选中返回按钮，再按 Enter 返回搜索结果'
    row.firstElementChild.append(back)
    if (focusSetting(next)) return true
    back.remove()
    return false
  }
  // 仅在当前设置齿轮或有普通设置匹配的搜索框中响应 Enter。模糊命中先聚焦候选，不代选。
  function focusRevisionFilter(e) {
    if (e.defaultPrevented || e.repeat || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey ||
        locked || reading || suspended || document.hidden || $('confirm')?.open || root.activeElement!==e.target) return false
    const bar=$('revision-filter'), box=$('setting-locations')
    if (!bar) return false
    if (e.key==='ArrowDown') {
      if (e.target!==$('revision-query') || box?.hidden!==false || !focusSetting($('setting-more'))) return false
    } else if (e.target===$('revision-query') && box?.hidden===false) {
      const first=box.querySelector('button[data-setting-target]')
      if (!first || !(box.dataset.direct==='true' ? locateSetting(first) : focusSetting(first))) return false
    } else if (e.target!==$('actions')?.querySelector('button.iconbtn.current') ||
               !focusSetting($(bar.hidden ? 'revision-F07' : 'revision-query'),!bar.hidden)) return false
    e.preventDefault();e.stopPropagation()
    return true
  }
  function focusSetting(next,select=false) {
    if (!next || next.disabled || !main.contains(next) || next.closest('[hidden],[inert]')) return false
    const from=root.activeElement, back=$('setting-return')
    // 数字框失焦会同步触发 change。只有经临时返回入口离开时保留本页草稿，不代为提交。
    const draft=from?.type==='number' && from.id===back?.dataset.settingFrom && (next===back || next===$('revision-query'))
    if (draft) from.dataset.returning='true'
    try {next.focus({preventScroll:true})}
    finally {if (draft) delete from.dataset.returning}
    if (root.activeElement!==next) return false
    if (select) next.select()
    // 焦点仍在开关上时，滚轮也可能已将它移出视口。只滚动 Studio，避开固定导航。
    const shell=root.querySelector('.shell'), rect=next.getBoundingClientRect()
    const top=shell.querySelector('header').getBoundingClientRect().bottom, bottom=shell.getBoundingClientRect().bottom
    if (rect.top<top+4 || rect.bottom>bottom-4) shell.scrollTop+=(rect.top+rect.bottom-top-bottom)/2
    return true
  }
  function locateDependency(button) {
    if (!$('revision-F08')?.defaultChecked || locked || reading || suspended || $('confirm')?.open ||
        !main.contains(button) || button.closest('[hidden],[inert]')) return
    const slot=button.closest('[data-dependencies]')
    if (!slot) return
    const target=$(button.dataset.dependency)
    if (!target || !main.contains(target) || target.type!=='checkbox' || target.disabled) return
    const rule=JSON.parse(slot.dataset.dependencies)
    if (target.defaultChecked && !(target.id==='usageStats' && implicitUsage(rule))) return
    if (!rule.keys.includes(target.id) && !rule.paths?.some(path=>path.includes(target.id))) return
    if (target.id==='revision-V01') return appearance.locate()
    // 不清空原筛选，也不把另显的依赖算作命中。重新输入、清除或关闭提示时取消另显。
    const list=$('revision-list'), row=target.closest('[data-revision]')
    if (row?.hidden) list.dataset.located=row.dataset.revision
    else if (row?.dataset.revision!==list.dataset.located) delete list.dataset.located
    filterRevisions()
    focusSetting(target)
  }
  function reflectSetting(id,saved,wanted=saved,previous) {
    const input=$(id)
    if (!input?.dataset.bind || !main.contains(input)) return
    if (saves.pending.has(id)) input.setAttribute('aria-busy','true')
    else input.removeAttribute('aria-busy')
    if (id.startsWith('revision-')) {
      syncRevision(id.slice(9),saved,wanted)
    } else if (input.type==='checkbox') {
      input.defaultChecked=saved
      input.checked=wanted
    } else if (input.type==='number') {
      // 上一次的回执不能打断正在输入、尚未触发 change 的下一串数字。
      const draft=previous!==undefined && value(input)!==previous
      input.defaultValue=String(saved)
      if (!draft && value(input)!==wanted) input.value=String(wanted)
    } else {
      for (const option of input.options) option.defaultSelected=option.value===saved
      input.value=wanted
    }
    if (input.type==='checkbox' && !saves.pending.has(id)) updateRevisionState()
  }
  function rememberSetting(id,saved,entry,previous) {
    const next=saves.pending.get(id)
    if (next) next.saved=saved
    saves.patches.set(id,{version:++saves.version,saved,entry})
    if (active() && route==='settings') {
      reflectSetting(id,saved,next?.wanted,previous)
      if (saved && id.startsWith('revision-') && $('revision-needs-'+id.slice(9))?.hidden===false) {
        return id.slice(9)+' 已保存为开启，依赖条件尚未满足。'
      }
    }
  }
  function receivePreference(id,enabled) {
    if (id==='F05') returnPreference(enabled)
    else entryPreference(enabled)
    rememberSetting('revision-'+id,enabled)
  }
  function showSaving() {
    if (!saves.pending.size) {
      clearTimeout(saves.timer)
      saves.timer=null
      saves.slow=false
    } else if (!saves.timer) {
      saves.timer=setTimeout(()=>{
        saves.slow=true
        if (active() && !locked && !reading) clearProgress()
      },5000)
    }
    if (!active()) return
    if (!locked && !reading) clearProgress()
    const bar=$('status-line')
    if (bar.hidden || bar.hasAttribute('data-settings-error')) status()
  }
  function uncertainSave() {
    return Object.assign(Error('保存结果未确认，请重新打开设置核对。'),{uncertain:true})
  }
  // 设置最多占四个在途名额。每个键仅发送一个请求，后续操作覆盖该键尚未发出的目标。
  function drainSettings() {
    if (suspended) return
    for (const change of saves.pending.values()) {
      if (saves.running>=4) break
      if (change.busy) continue
      change.busy=true
      saves.running++
      void writeSetting(change)
    }
  }
  async function writeSetting(change) {
    const {id,revision,wanted,sequence}=change
    const args=revision ? {id:revision,enabled:wanted} : {set:{[id]:wanted}}
    let result, error
    try {
      if (revision==='V02' && !wanted) await appearance.saveGlass()
      if (saves.pending.get(id)!==change) return
      result=await call(change.call,args,true)
      const saved=revision ? result?.items?.find(row=>row.id===revision)?.enabled : result?.values?.[id]
      if (saved!==wanted) throw uncertainSave()
    } catch (err) {
      error=err
    } finally {
      change.busy=false
      saves.running--
    }
    if (saves.pending.get(id)!==change) return
    const done=sequence===change.sequence || (!error && change.wanted===wanted)
    if (done) saves.pending.delete(id)
    let notice
    if (error) {
      if (done) {
        saves.errors.set(id,change.label+'：'+(error.uncertain ? '' : '未保存。')+error.message)
        if (active() && route==='settings') reflectSetting(id,change.saved,change.saved,wanted)
      }
    } else {
      notice=rememberSetting(id,wanted,result.feedbackEntry,wanted)
      if (revision==='F02') {
        enhanced=wanted
        if (!enhanced) {tabPlaces.clear();listPlace=null}
      } else if (revision==='F03') {
        feedbackEnabled=wanted
        syncFeedbackEntry(result.feedbackEntry)
      } else if (revision==='F05') returnPreference(wanted)
      else if (revision==='F06') entryPreference(wanted)
      if (glassRevision(change.call,args)) notice=appearance.glassChanged(result,args)
    }
    showSaving()
    if (done && !error && !saves.pending.size && !saves.errors.size && route==='settings') {
      const message=notice || result.notice || change.notice
      toast(message,message==='设置已保存。' ? 1400 : 4300)
    }
    drainSettings()
  }
  async function editSetting(node,action) {
    const id=node.id, revision=action.call==='studio_revision' ? action.args?.id : null
    if (!id || $(id)!==node || !main.contains(node) || !node.reportValidity()) return
    if (action.call==='studio_revision') {
      if (!revision || id!=='revision-'+revision || node.type!=='checkbox') return
    } else if (action.setting!==id || !['checkbox','number','select-one'].includes(node.type)) return
    const wanted=value(node)
    let prompt=revision==='F01' ? !wanted && (action.confirm || action.confirmOff) : wanted && action.confirm
    if (revision==='F01' && !wanted && !prompt) {
      // 旧模板在入口关闭时仅提供恢复命令；重新开启后仍要完整确认才能再次关闭。
      const recovery=node.closest('.settings')?.nextElementSibling?.textContent
      if (recovery) prompt=['关闭左侧的 Studio 入口？','完全退出应用和托盘再打开后，此设置页也会隐藏。\n'+recovery,'关闭入口']
    }
    if (!prompt && ((revision==='F01' && !wanted) || (wanted && (revision==='B29' || ['autoProbe','idleTrim'].includes(id))))) {
      node.checked=saves.pending.get(id)?.wanted ?? node.defaultChecked
      toast('缺少确认说明，请重新打开设置。')
      return
    }
    if (prompt) {
      const allow=await ask(prompt)
      if (!active() || route!=='settings' || $(id)!==node || reading) return
      if (!allow) {
        node.checked=saves.pending.get(id)?.wanted ?? node.defaultChecked
        return
      }
    }
    let change=saves.pending.get(id)
    if (!change) {
      const saved=node.type==='checkbox' ? node.defaultChecked : node.type==='number' ? Number(node.defaultValue) :
        Array.from(node.options).find(option=>option.defaultSelected)?.value
      change={id,revision,saved,sequence:0,call:action.call,notice:action.notice,label:node.getAttribute('aria-label') || id}
      saves.pending.set(id,change)
    }
    change.wanted=wanted
    change.sequence++
    saves.errors.delete(id)
    $('toast').hidden=true
    reflectSetting(id,change.saved,wanted)
    showSaving()
    drainSettings()
  }
  // 仅匹配本机为此次点击解析的完整编号。原版用 local: 前缀，不能通过标题或相邻行猜测。
  async function openLocalThread(result, view) {
    const id = result.localThreadId
    if (typeof id !== 'string' || !/^[\da-f]{8}(?:-[\da-f]{4}){3}-[\da-f]{12}$/i.test(id)) {
      throw Error('未能确认本机会话编号，请刷新后重试。')
    }
    const selector = '#app-shell-sidebar nav[role=navigation] [data-app-action-sidebar-thread-row]' +
      '[data-app-action-sidebar-thread-host-id="local"][data-app-action-sidebar-thread-kind="local"]' +
      '[data-app-action-sidebar-thread-id="local:' + id.toLowerCase() + '"]'
    const find = () => document.querySelector(selector)
    const selected = row => row?.getAttribute('aria-current') === 'page' &&
      row.getAttribute('data-app-action-sidebar-thread-active') === 'true'
    const valid = () => view === host && active()
    const until = async (read, ms) => {
      const end = performance.now() + ms
      do {
        if (!valid()) return
        const found = read()
        if (found) return found
        await new Promise(done => setTimeout(done, 50))
      } while (performance.now() < end)
    }
    openingThread = true
    try {
      const row = await until(find, result.created ? 2500 : 500)
      if (!valid()) return
      if (!row || row.closest('[inert],[aria-disabled="true"]')) {
        throw Error('原版侧栏中暂时找不到此会话。请展开侧栏和对应分组后重试，或用原版搜索打开。')
      }
      if (!selected(row)) row.click()
      if (await until(() => selected(find()), 3200)) {
        if (valid()) leave(false)
      } else if (valid()) {
        throw Error('原版窗口未切换到指定会话。请重试，或从左侧栏直接打开。')
      }
    } finally {
      if (host === view) openingThread = false
    }
  }
  async function act(node) {
    if (!active() || !node || node.disabled) return
    if (locked) {
      if (node.type === 'checkbox') node.checked = saves.pending.get(node.id)?.wanted ?? node.defaultChecked
      if (enhanced) toast('上一次操作仍在进行，请稍候。')
      return
    }
    if (node.id === 'copy-swarm') {
      const content = $('swarm-order').textContent
      try { await navigator.clipboard.writeText(content);toast('已复制，粘贴到下一条任务的第一行后再发送。') }
      catch (_) { toast('剪贴板不可用，请选中并复制旁边的指令。') }
      return
    }
    if (!node.dataset.bind) return
    const a = JSON.parse(node.dataset.bind)
    if (a.locate==='phase') {
      // 原生按钮同时响应键盘和点击。只滚动 Studio 的容器，避开吸顶导航，不动原版页面。
      const target=$('phase-savings'),scroll=root.querySelector('.shell')
      if (route!=='cache'||node!==$('phase-locate')||!scroll||!target||!main.contains(target)) return
      const top=scroll.querySelector('header')?.getBoundingClientRect().bottom ?? scroll.getBoundingClientRect().top
      scroll.scrollTop=Math.max(0,scroll.scrollTop+target.getBoundingClientRect().top-top-12)
      target.focus({preventScroll:true})
      return
    }
    if (reading && a.call) {
      if (node.type === 'checkbox') node.checked = saves.pending.get(node.id)?.wanted ?? node.defaultChecked
      toast('页面正在加载，请稍后重试。')
      return
    }
    if (a.to==='feedback' && saves.pending.has('revision-F03')) return toast('反馈设置正在保存，请稍后重试。')
    if (route==='settings' && ['studio_settings_update','studio_revision'].includes(a.call)) {
      return editSetting(node,a)
    }
    if (a.call==='studio_revision') return
    const patch = {...(a.set||{})}, args = a.args || {}
    const fields = a.input || a.setting ? [node.id] : (a.fields || [])
    for (const field of fields) {
      const n = $(field)
      if (n?.hasAttribute('data-thread-format') && !validThread(n)) return
      if (!n?.reportValidity()) return
      if (a.setting) args.set = {[a.setting]:value(n)}
      else patch[a.input||field] = value(n)
    }
    if (!a.call && !a.confirm) {
      const place = enhanced && a.to !== route && node.closest('#nav') ? tabPlaces.get(a.to) : null
      return render(a.to||route, place?.state || {...(a.to?{}:state),...patch}, false, !!a.reuse, place)
    }
    const view = host
    status()
    locked = true;node.disabled = true
    let pendingLabel, created = false
    try {
      if (a.confirm && (!a.setting || value(node)) && !await ask(a.confirm)) {
        if (node.type === 'checkbox') node.checked=node.defaultChecked
        return
      }
      if (host!==view || !active()) return
      if (a.call) {
        main.setAttribute('aria-busy','true')
        progress('正在处理本机操作…',true)
        const opening = a.call === 'studio_open' || a.call === 'studio_continue'
        if (opening) {
          pendingLabel = node.textContent
          node.textContent = a.call === 'studio_continue' ? '正在创建…' : '正在打开…'
        }
        const result=a.call === 'studio_appearance' ? await appearance.update(args.action) : await call(a.call,args)
        if (host!==view || !active()) return
        if (a.call === 'studio_appearance') {
          toast(result.notice)
          return
        }
        if (opening) {
          if (result.created) {
            // 写入已成功，后续重试只能再次打开，绝不能重复创建。
            pendingLabel = '打开已创建的会话'
            created = true
            node.dataset.bind = JSON.stringify({call:'studio_open',args:{thread:result.thread},pass:true})
            node.textContent = '正在打开…'
          }
          try { await openLocalThread(result, view) }
          catch (err) { throw Error((result.created ? '新会话已创建。' : '') + err.message) }
          return
        }
        toast(result.notice||a.notice)
      }
      if (!a.pass) await render(a.to||route,{...(a.to?{}:state),...patch},false,!!a.reuse)
    } catch (err) {
      if (host!==view || !active()) return
      if (node.type === 'checkbox') node.checked=node.defaultChecked
      if (a.call === 'studio_appearance') {
        status(err.message)
      } else if (enhanced && ['studio_open','studio_continue'].includes(a.call)) {
        status(err.message, a.call === 'studio_open' || created ? () => act(node) : null)
      } else toast(err.message)
      if (a.setting) await render(route,state,true)
    } finally {
      if (pendingLabel !== undefined) node.textContent = pendingLabel
      if (host===view && active()) {clearProgress();locked=false;node.disabled=false;main.setAttribute('aria-busy','false')}
    }
  }
  function help(e) {
    const point = e.target.closest?.('[data-tip]')
    if (!point) return
    const hint = point.closest('.interval-view')?.querySelector('.plot-tip') || $('chart-tip')
    if (hint) hint.textContent=point.dataset.tip
  }
  function setTheme() {
    if (!host) return
    host.dataset.theme=isDark()?'dark':'light'
    host.style.colorScheme=host.dataset.theme
  }
  const themeWatch=new MutationObserver(setTheme)
  // 从当前工作区内的真实命中点向上找官方主表面。保活页和辅助 main 可能排在它之前；
  // display:contents 祖先本身没有盒子，不代表它下面的工作区不可见。
  function workspaceTarget(mounted){
    const rowSelector='[data-app-shell-workspace-row]'
    // 收栏时入口仍可能在文档中，但已移出工作区。回答菜单以触发按钮所属页面为准。
    const origin=mounted || (feedbackOrigin && pointerFocus?.isConnected ? pointerFocus : entry)
    const visible=n=>n.checkVisibility({opacityProperty:true,visibilityProperty:true})
    const frameSelector='[data-app-shell-frame]', inactive='[hidden],[inert],[aria-hidden=true]'
    let row=origin?.closest(rowSelector)
    if(!row && !mounted){
      // 侧栏也可能与工作区并列。只在入口所属的框架内寻找唯一可点到的工作区。
      const frame=origin?.closest(frameSelector)
      if(!frame)return
      for(const candidate of frame.querySelectorAll(rowSelector)){
        if(candidate.closest(frameSelector)!==frame || candidate.closest(inactive) || !visible(candidate))continue
        const b=candidate.getBoundingClientRect()
        const hit=document.elementFromPoint(b.left+b.width*.65,b.top+b.height*.48)
        if(!candidate.contains(hit))continue
        if(row)return
        row=candidate
      }
    }
    if(!row?.isConnected || !row.closest(frameSelector))return
    const blocked=n=>{
      const hidden=n.closest(inactive)
      return hidden && row.contains(hidden)
    }
    // 打开后只跟踪原挂载链，不因滚动、侧栏动画或临时菜单盖住点击点就撤掉页面。
    if(mounted)return anchor.contains(surface) && mounted.offsetParent===anchor && visible(mounted) &&
      !blocked(surface) && mounted.clientWidth>0 && mounted.clientHeight>0
    const area=row.getBoundingClientRect()
    const side=(origin.closest('#app-shell-sidebar') || row.querySelector('#app-shell-sidebar'))?.getBoundingClientRect()
    const left=Math.max(area.left,side?.right || area.left)
    const width=area.right-left, y=area.top+area.height*.48
    if(width<64 || area.height<80)return
    const fits=n=>{
      const r=n.getBoundingClientRect()
      return Math.abs(r.left-left)<=4 && Math.abs(r.right-area.right)<=4 &&
        Math.abs(r.top-area.top)<=4 && Math.abs(r.bottom-area.bottom)<=4
    }
    const point=x=>document.elementFromPoint(left+width*x,y)
    const hit=point(.36)
    const page=hit?.closest('[data-app-shell-main-surface]') || hit?.closest('[data-app-shell-main-pane]')
    if(!page || page.closest(rowSelector)!==row || blocked(page))return
    // 主表面可能只是聊天分栏或没有自己的盒子。只沿这条链上溯到包住右栏的实体容器。
    let slot=page
    while(slot && slot!==row && !fits(slot))slot=slot.parentElement
    if(!slot || slot===row || (entry && slot.contains(entry)) || !visible(slot))return
    const section=document.createElement('section')
    section.setAttribute(panel,'')
    if(getComputedStyle(slot).position==='static')slot.setAttribute(positioned,'')
    slot.append(section)
    // 临时面板透明但可命中。两个区域都能点到它，才隐藏原内容、切换标题和左侧选中态。
    if(section.offsetParent===slot && fits(section) && point(.36)===section && point(.90)===section)return {slot,section,page}
    section.remove()
    slot.removeAttribute(positioned)
  }
  // 仅在一次挂载失败后的短暂重试期监听用户离开。正常点击不增设监听或延迟。
  function clearEntryWatch(){
    entryWatch?.abort()
    entryWatch=null
  }
  function watchEntry(button){
    if(!entryGuidance || entryWatch)return
    entryWatch=new AbortController()
    const options={signal:entryWatch.signal,capture:true}
    const cancel=e=>{
      if(e.isTrusted && (e.key==='Escape' || !e.composedPath().includes(button)))leave(false)
    }
    document.addEventListener('pointerdown',cancel,options)
    document.addEventListener('keydown',cancel,options)
    document.addEventListener('visibilitychange',cancel,options)
  }
  function entryUnavailable(menuItem){
    const button=menuItem || entry
    if(!button?.isConnected)return clearEntryWatch()
    const title=button.title
    button.title='工作区尚未就绪，请稍后重试。'
    if(!entryGuidance)return
    const label=button.querySelector('span')
    const text=menuItem ? label?.lastChild : label
    if(!text || !entryWatch)return clearEntryWatch()
    // 复用原按钮和原生键盘行为，不覆盖正文，不新增焦点，不改变侧栏行高。
    button.setAttribute('aria-label','Studio，工作区未就绪，重试')
    text.textContent='Studio · 未就绪，重试'
    if(label.scrollWidth>label.clientWidth)text.textContent='Studio · 重试'
    const timer=setTimeout(clearEntryWatch,6000)
    entryWatch.signal.addEventListener('abort',()=>{
      clearTimeout(timer)
      text.textContent=menuItem?'反馈给 Studio':'Studio'
      button.setAttribute('aria-label',text.textContent)
      if(menuItem)button.title=title
      else button.removeAttribute('title')
    },{once:true})
  }
  function leave(refocus) {
    clearEntryWatch()
    if(pendingOpen){clearTimeout(pendingOpen);pendingOpen=0;pointerFocus=null;feedbackOrigin=false}
    if (!host) return
    returnPlace=lastPlace()
    void appearance.saveGlass()
    generation++; clearTimeout(poll);clearTimeout(toastTimer);paused=false
    cancelDialog?.();flush();clearProgress();themeWatch.disconnect();abort?.abort()
    feedback.detach()
    retryAction=reading=listPlace=pointerFocus=priorPage=null;tabPlaces.clear();enhanced=feedbackOrigin=false
    if (anchor) {anchor.removeAttribute(on);anchor.removeAttribute(positioned)}
    document.getElementById('root')?.removeAttribute('data-studio-open')
    if (entry) {entry.removeAttribute('aria-current');entry.setAttribute('aria-expanded','false')}
    host.remove()
    host=root=main=anchor=surface=undefined;lastMarkup='';locked=false;openingThread=false;route='';state={}
    if (refocus) {
      const dest=lastFocus?.isConnected?lastFocus:entry
      if (dest?.isConnected) dest.focus({preventScroll:true})
    }
    lastFocus=null
  }
  function enter(first='home',attempt=0,menuItem) {
    if(pendingOpen)return leave(false)
    if (active()) return leave(true)
    if (host) leave(false)
    if(!attempt)clearEntryWatch()
    if (suspended || (!entry?.isConnected && first!=='feedback') ||
        (menuItem && (!menuItem.isConnected || !pointerFocus?.isConnected))){
      pointerFocus=null;feedbackOrigin=false;clearEntryWatch();return
    }
    const target=workspaceTarget()
    if(!target){
      watchEntry(menuItem||entry)
      if(attempt<6)pendingOpen=setTimeout(()=>{pendingOpen=0;enter(first,attempt+1,menuItem)},60)
      else{
        feedbackOrigin=false;pointerFocus=null
        entryUnavailable(menuItem)
      }
      return
    }
    clearEntryWatch()
    if(menuItem)pointerFocus.focus({preventScroll:true})
    const {slot,section}=target
    entry?.removeAttribute('title')
    lastFocus=pointerFocus?.isConnected ? pointerFocus : document.activeElement
    pointerFocus=null
    anchor=slot;host=section;surface=target.page
    host.setAttribute('aria-label','Studio')
    if(entryGuidance)host.setAttribute('data-studio-guidance','')
    root=host.attachShadow({mode:'closed'})
    const style=new CSSStyleSheet()
    style.replaceSync(pack.css)
    root.adoptedStyleSheets=[style]
    root.innerHTML=pack.html
    main=$('main')
    slot.setAttribute(on,'')
    document.getElementById('root')?.setAttribute('data-studio-open','')
    entry?.setAttribute('aria-current','page');entry?.setAttribute('aria-expanded','true')
    setTheme();appearance.render();themeWatch.observe(document.documentElement,{attributes:true,attributeFilter:['class','style','data-theme']})
    abort=new AbortController()
    const signal=abort.signal
    avoidOverlay(signal)
    if(!active())return
    $('return').addEventListener('click',e=>{if(e.isTrusted)back()},{signal})
    $('dismiss').addEventListener('click',e=>{
      if(!e.isTrusted)return
      if($('status-line').hasAttribute('data-settings-error'))saves.errors.clear()
      status()
    },{signal})
    $('retry').addEventListener('click',e=>{if(e.isTrusted&&!locked)void retryAction?.()},{signal})
    root.addEventListener('click',e=>{
      e.stopPropagation()
      if (!e.isTrusted) return
      if (route==='settings' && e.target.id==='setting-more') return toggleSettingLocations(e.target)
      if (route==='settings' && e.target.dataset.settingTarget) return locateSetting(e.target)
      if (route==='settings' && e.target===$('setting-return')) {
        const from=$(e.target.dataset.settingFrom)
        if (focusSetting($('revision-query'),true)) {
          e.target.remove()
          if (from?.dataset.settingDraft) toast('数值未保存，草稿只保留在当前设置页。')
        }
        return
      }
      if (route==='settings' && e.target.dataset.dependency) return locateDependency(e.target)
      if (route==='settings' && e.target.id==='revision-clear') return clearRevisionFilter()
      if(e.target.id==='glass-reset'){appearance.adjust(e.target);void appearance.saveGlass();return}
      const feedbackButton=e.target.closest?.('button[data-feedback]')
      if (feedbackButton && route==='feedback') {void feedback.perform(feedbackButton);return}
      if (e.target.closest?.('#appearance-locate')) { appearance.locate(); return }
      const n=e.target.closest?.('button[data-bind],#copy-swarm')
      if(n) void act(n)
    },{signal})
    root.addEventListener('pointerdown',e=>{
      if (e.isTrusted && route==='settings' && e.button===0 && e.target===$('setting-return') &&
          root.activeElement?.type==='number' && root.activeElement.id===e.target.dataset.settingFrom) e.preventDefault()
    },{signal})
    root.addEventListener('input',e=>{
      if (!e.isTrusted) return
      if (route==='settings' && e.target.type==='number' && e.target.id===$('setting-return')?.dataset.settingFrom) {
        e.target.dataset.settingDraft='true'
        $('setting-return').textContent='返回搜索（暂不保存）'
      }
      if (route==='settings' && ['revision-query','revision-changed'].includes(e.target.id)) return filterRevisions(true)
      if(e.target.hasAttribute('data-glass-tune')){appearance.adjust(e.target);return}
      if (route==='feedback'){feedback.input(e.target);return}
      if (['swarm-size','swarm-nested'].includes(e.target.id)) updateOrder()
      if (e.target.hasAttribute('data-thread-format')) {
        e.target.removeAttribute('aria-invalid')
        $('thread-error').hidden=true
      }
    },{signal})
    root.addEventListener('change',e=>{
      if (!e.isTrusted)return
      if (route==='settings' && e.target.type==='number') {
        if (e.target.dataset.returning) return
        delete e.target.dataset.settingDraft
        const back=$('setting-return')
        if (back?.dataset.settingFrom===e.target.id) back.textContent='返回搜索结果'
      }
      if(e.target.hasAttribute('data-glass-tune')){void appearance.saveGlass();return}
      if (route==='feedback'){feedback.input(e.target);return}
      if(e.target.matches('[data-bind]'))void act(e.target)
    },{signal})
    root.addEventListener('keydown',e=>{
      if (!e.isTrusted || e.isComposing || (route==='settings' && e.keyCode===229)) return
      if (route==='settings' && e.key==='Enter' && e.repeat && $('setting-locations')?.hidden===false &&
          (e.target.id==='revision-query' || e.target.id==='setting-more' || e.target.dataset.settingTarget ||
           e.target.id===$('setting-return')?.dataset.settingFrom)) {
        e.preventDefault();e.stopPropagation();return
      }
      if (route==='settings' && e.key==='Tab' && e.shiftKey && !e.altKey && !e.ctrlKey && !e.metaKey &&
          e.target.type==='number' && e.target.id===$('setting-return')?.dataset.settingFrom && focusSetting($('setting-return'))) {
        e.preventDefault();e.stopPropagation();return
      }
      if (route==='settings' && (e.key==='Enter' || e.key==='ArrowDown') && focusRevisionFilter(e)) return
      if(route==='feedback' && e.key==='Enter' && e.target.id==='feedback-code'){
        e.preventDefault();e.stopPropagation()
        if(!e.repeat)void feedback.perform($('feedback-query'))
        return
      }
      if (e.key==='Escape' && !$('confirm')?.open) {e.preventDefault();e.stopPropagation();back();return}
      if (e.key==='Enter' && e.target.dataset.enter) {e.preventDefault();void act($(e.target.dataset.enter))}
      const pt=e.target.closest?.('[data-tip]')
      if (pt&&['ArrowLeft','ArrowRight'].includes(e.key)) {e.preventDefault();(e.key==='ArrowLeft'?pt.previousElementSibling:pt.nextElementSibling)?.focus()}
      if(e.target.matches('input,textarea,select') && !e.ctrlKey && !e.metaKey)e.stopPropagation()
    },{signal})
    root.addEventListener('pointerover',help,{signal});root.addEventListener('focusin',help,{signal})
    document.addEventListener('visibilitychange',()=>{
      if (document.hidden) { if (poll) paused=true;clearTimeout(poll) }
      else if (paused && route && !locked)void render(route,state,true)
    },{signal})
    document.addEventListener('keydown',e=>{
      if(!e.isTrusted || e.isComposing || (route==='settings' && e.keyCode===229) || $('confirm')?.open ||
          e.target?.closest?.('[data-studio-thread-menu]'))return
      if(e.key==='Escape' && route==='settings' && root.activeElement?.closest('#revision-list') &&
         $('revision-filter')?.hidden===false && (e.repeat || clearRevisionFilter())){
        e.preventDefault();e.stopImmediatePropagation();return
      }
      if(e.key==='Escape'||(e.altKey&&e.key==='ArrowLeft')){e.preventDefault();e.stopImmediatePropagation();back()}
      else if((e.ctrlKey||e.metaKey)&&['n','k',','].includes(e.key.toLowerCase()))leave(false)
    },{signal,capture:true})
    document.addEventListener('click',e=>{
      if(!e.isTrusted||e.composedPath().includes(host)||e.composedPath().includes(entry))return
      // 缩放、折叠侧栏和展开项目不应结束当前页面。只在选中其他内容时返回。
      const side=e.target.closest?.('#app-shell-sidebar')
      if (side && !e.target.closest?.('[data-app-action-sidebar-section-toggle]') &&
          e.target.closest?.('a,button,[role=button],[role=menuitem],[role=tab],[data-app-action-sidebar-thread-row]')) leave(false)
    },{signal,capture:true})
    const onNavigate=()=>{if(!openingThread)leave(false)}
    window.addEventListener('popstate',onNavigate,{signal})
    window.addEventListener('hashchange',onNavigate,{signal})
    $('return').focus({preventScroll:true})
    const savedPlace=first==='home' && returnEnabled?returnPlace:null
    returnPlace=undefined
    void render(savedPlace?.view || first,{},false,false,savedPlace)
  }
  // 仅观察导航的结构变化。消息流和命令输出不在观察范围内。
  let scheduled=false
  const navWatch=new MutationObserver(()=>{
    if(appearanceReady)appearance.reconnect()
    if(entry?.isConnected && entry.parentElement===place && !entry.nextElementSibling && (!host||active()))return
    if(scheduled)return
    scheduled=true
    queueMicrotask(()=>{scheduled=false;mount()})
  })
  function mount() {
    navWatch.disconnect()
    if (suspended) return
    if(host && !active())leave(false)
    const sidebar=document.querySelector('#app-shell-sidebar')
    const nav=sidebar?.querySelector('nav[role=navigation]')
    // “新聊天”位于固定区；其后的插件等操作在可滚动区。按结构取样，避免依赖哈希类或中文标题。
    const sampleSelector='button.sidebar-item:not(['+link+'])'
    const groups=nav ? Array.from(nav.querySelectorAll('.gap-nav-row-gap')).filter(g=>
      !g.closest('[role=dialog],[data-app-action-sidebar-thread-row]') && !g.querySelector('[data-app-action-sidebar-thread-row]')
    ) : []
    const group=groups.find(g=>g.parentElement?.parentElement===nav && g.querySelector(sampleSelector))
      || groups.find(g=>g.querySelector(':scope > '+sampleSelector))
    if (!group) {
      if (entry) entry.remove()
      entry=place=undefined
      // 侧栏可在窗口变窄时整个卸载。主区域仍存在就保持原页面与未完成操作。
      const target=nav||sidebar||document.getElementById('root')||document.documentElement
      // 初始挂载后即使折叠侧栏也不能扫描正文事件树。只追踪原有框架层级。
      if(!attached||nav||sidebar)navWatch.observe(target,{childList:true,subtree:true})
      else {
        const frame=anchor || document.querySelector('#root [data-app-shell-workspace-row]')
        for(let n=frame||target;n;n=n.parentElement)navWatch.observe(n,{childList:true})
      }
      for(let n=target.parentElement;n;n=n.parentElement)navWatch.observe(n,{childList:true})
      return
    }
    if (entry && place!==group) entry.remove()
    place=group
    if (!entry?.isConnected) {
      const sample=place.querySelector(sampleSelector)
      if (!sample) return
      entry=document.createElement('button')
      entry.type='button'
      if(entryGuidance)entry.setAttribute('data-studio-guidance','')
      entry.className=sample.className
      entry.setAttribute(link,'');entry.setAttribute('aria-label','Studio')
      entry.setAttribute('aria-expanded',String(active()))
      if(active())entry.setAttribute('aria-current','page')
      const row=document.createElement('div')
      row.className='flex min-w-0 items-center gap-nav-row-content text-base flex-1'
      row.innerHTML='<svg width="16" height="16" viewBox="0 0 20 20" fill="none" aria-hidden="true" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.45"><path d="M2.2 6h3m4.6 0h8m-15.6 8h8m4.6 0h3"/><circle cx="7.5" cy="6" r="2.25"/><circle cx="12.5" cy="14" r="2.25"/></svg><span class="truncate" aria-live="polite" aria-atomic="true">Studio</span>'
      entry.append(row)
      entry.addEventListener('pointerdown', e => {
        if (!e.isTrusted || host || e.button !== 0) return
        // 只保留用于焦点归还的元素引用，不读取原版编辑器文字或选择区。
        const from=document.activeElement
        pointerFocus=from?.closest?.('#root main') ? from : null
      })
      entry.addEventListener('click',e=>{
        if (!e.isTrusted) return
        e.preventDefault();e.stopPropagation();enter()
      })
    }
    if (entry.parentElement!==place || entry.nextElementSibling) place.append(entry)
    if(!attached) {
      attached=true
      announce()
      document.addEventListener('visibilitychange', visibility)
    }
    for(let n=place;n;n=n.parentElement)navWatch.observe(n,{childList:true})
    const area=anchor || entry.closest('[data-app-shell-workspace-row]')
    if(area)for(let n=area;n;n=n.parentElement)navWatch.observe(n,{childList:true})
  }
  if (document.documentElement) mount()
  else document.addEventListener('DOMContentLoaded',mount,{once:true})
  document.addEventListener('pointerdown',replyMenu,{capture:true,passive:true})
  document.addEventListener('keydown',replyMenu,{capture:true,passive:true})
  const reviewReady=()=>attached && appearanceReady && !suspended && !document.hidden &&
    document.documentElement.dataset.codexWindowType==='electron'
  const reviewRequest=args=>call('studio_thread_review',args)
  /* STUDIO_REVIEW_RAIL */
  if (typeof installReviewRail==='function' && pack.backgroundCss) reviewRail=installReviewRail({
    ready:()=>reviewReady() && !active(), request:reviewRequest, dark:isDark
  })
  /* STUDIO_THREAD_REVIEW */
  if (typeof installThreadProtection==='function') installThreadProtection({
    ready:reviewReady,request:reviewRequest,changed:thread=>reviewRail?.changed(thread),
    confirm:confirmThreadProtection,cancel:()=>cancelDialog?.()
  })
  window.addEventListener('pagehide',()=>{
    suspended=true; appearanceReady=false;returnPlace=undefined;returnEnabled=false;returnEpoch++
    if (saves.pending.size) saves.errors.set('interrupted','离开窗口时有设置尚未确认，请重新核对。')
    saves.pending.clear()
    saves.patches.clear()
    showSaving()
    leave(false);feedback.detach(true);appearance.stop();flush('all');navWatch.disconnect();windowType.disconnect()
    if (attached) emit(JSON.stringify({id:0,name:'suspended',args:{}}))
  })
  window.addEventListener('pageshow',e=>{
    if (!e.persisted) return
    suspended=false
    if (attached) announce()
    mount()
  })
  return true
})()
