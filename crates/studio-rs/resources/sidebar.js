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
  const shellStyle = new CSSStyleSheet()
  shellStyle.replaceSync([
    // 窄窗时原版将左右动作从中间工具栏拆出；只隔离内容标题行，系统标题栏保持可用。
    '#root[data-studio-open] header.shell-header-controls,#root[data-studio-open] header.shell-header-controls *{visibility:hidden!important;pointer-events:none!important}',
    '#root[data-studio-open] #app-shell-sidebar [data-app-action-sidebar-thread-row][aria-current=page]:not(:hover){background-color:transparent!important}',
    'main['+on+'] > :not(['+panel+']){visibility:hidden!important;pointer-events:none!important}',
    'main['+on+'] > ['+panel+']{position:absolute;inset:0;visibility:visible;overflow:hidden;isolation:isolate;z-index:3}',
    '#app-shell-sidebar button['+link+']{display:flex;align-items:center;width:100%;-webkit-app-region:no-drag}',
    // 原版首次挂载可能临时选中“新聊天”，它的选中背景不能随行高样式一起继承。
    '#app-shell-sidebar button['+link+'][aria-expanded=false]:not(:hover){background-color:transparent!important}',
    '#app-shell-sidebar button['+link+']:hover{background-color:var(--color-background-secondary-ghost-hover,color-mix(in srgb,currentColor 5%,transparent))}',
    '#app-shell-sidebar button['+link+'][aria-current="page"]{background-color:color-mix(in srgb,currentColor 6.4%,transparent)}',
    '#app-shell-sidebar button['+link+'] svg{flex:none;display:block}'
  ].join('\n'))
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, shellStyle]
  let entry, place, host, root, main, anchor, lastFocus, attached = false
  let pendingId = 0, generation = 0, poll, toastTimer, abort, cancelDialog
  let route = '', state = {}, lastMarkup = '', locked = false, paused = false, openingThread = false
  const held = new Map()
  const $ = id => root && root.getElementById(id)
  const active = () => Boolean(host && host.isConnected && root && main && main.isConnected)
  const call = (name, args) => new Promise((resolve, reject) => {
    if (!active() || held.size >= 8) return reject(Error('操作较多，请稍后重试。'))
    const id = ++pendingId
    const timer = setTimeout(() => {
      held.delete(id); reject(Error('本机操作超时，请重试。'))
    }, name === 'studio_view' ? 60000 : 1200000)
    held.set(id, {resolve, reject, timer})
    try { emit(JSON.stringify({id, name, args})) }
    catch (_) { clearTimeout(timer); held.delete(id); reject(Error('本机连接已关闭，请重新打开 Studio。')) }
  })
  const reply = message => {
    const item = held.get(message.id)
    if (!item) return
    clearTimeout(item.timer); held.delete(message.id)
    if (message.ok) item.resolve(message.data)
    else item.reject(Error(message.error || '本机操作没有完成。'))
  }
  Object.defineProperty(globalThis, pack.reply, {value: reply, configurable: false})
  const flush = () => {
    for (const q of held.values()) { clearTimeout(q.timer); q.reject(Error('Studio 页面已关闭。')) }
    held.clear()
  }
  const toast = text => {
    if (!text || !active()) return
    clearTimeout(toastTimer)
    $('toast').textContent = text; $('toast').hidden = false
    toastTimer = setTimeout(() => { if ($('toast')) $('toast').hidden = true }, 4300)
  }
  function ask([title, message, label]) {
    return new Promise(resolve => {
      const d = $('confirm')
      $('confirm-title').textContent = title
      $('confirm-detail').textContent = message
      $('allow').textContent = label || '确认'
      let done = false
      const finish = ok => {
        if (done) return
        done = true; cancelDialog = null
        if (d.open) d.close()
        resolve(ok)
      }
      cancelDialog = () => finish(false)
      $('deny').onclick = e => { if (e.isTrusted) finish(false) }
      $('allow').onclick = e => { if (e.isTrusted) finish(true) }
      d.oncancel = e => { e.preventDefault(); finish(false) }
      d.onclose = () => { if (!d.open) finish(false) }
      d.showModal()
    })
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
      if (locked || root.activeElement?.matches('input,select,textarea')) return schedule(ms, seq)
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
  async function render(view, next, silent = false, reuse = false) {
    if (!active()) return
    const seq = ++generation
    clearTimeout(poll); paused = false; main.setAttribute('aria-busy', 'true')
    try {
      const data = await call('studio_view', {view,state:{...next,reuse}})
      if (!active() || seq !== generation) return
      const changed = route !== view
      if (changed || !silent || data.html !== lastMarkup) {
        const openHelp = !changed && main.querySelector('.quiet-view details[open]')
        const focused = root.activeElement
        const key = focused?.id
        const scroll = root.querySelector('.shell')
        const top = scroll.scrollTop
        if (changed || !$('nav').childElementCount) {
          layout($('nav'),data.nav);layout($('actions'),data.actions)
          const chosen=$('nav').querySelector('[aria-current=page]')
          if (chosen) {
            const box=$('nav').getBoundingClientRect(), pos=chosen.getBoundingClientRect()
            if (pos.left<box.left||pos.right>box.right) $('nav').scrollLeft+=pos.left-box.left-10
          }
        }
        layout(main,data.html)
        if (view === 'settings' && data.revisions) {
          const revisions = document.createElement('div')
          layout(revisions, data.revisions)
          const title = main.querySelector('.title')
          if (title) title.after(revisions); else main.prepend(revisions)
        }
        if (key && $(key)) $(key).focus({preventScroll:true})
        if (openHelp) { const el=main.querySelector('.quiet-view details'); if(el) el.open=true }
        if (view === 'swarm') updateOrder()
        scroll.scrollTop = changed && !silent ? 0 : top
      }
      route = view; state = next; lastMarkup = data.refreshMs ? data.html : ''
      host.setAttribute('data-studio-route',view)
      schedule(data.refreshMs, seq)
    } catch (err) {
      if (!active() || seq !== generation) return
      if (route) toast(err.message); else fail(err.message)
    } finally {
      if (active() && seq === generation) main.setAttribute('aria-busy','false')
    }
  }
  function value(node) {
    return node.type==='checkbox' ? node.checked : node.type==='number' ? node.valueAsNumber : node.value.trim()
  }
  function updateOrder() {
    const size = $('swarm-size'), order = $('swarm-order')
    if (!size || !order) return
    const n = size.value.trim(), nested = $('swarm-nested').checked
    const good = /^[1-9][0-9]{0,19}$/.test(n) && BigInt(n) < 18446744073709551615n
    $('copy-swarm').disabled = !good
    order.textContent = good ? '[蜂群 并发=' + n + (nested ? ' 嵌套=允许' : '') + ']' : '请输入有效的并发数量'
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
    if (locked || !active() || !node || node.disabled) return
    if (node.id === 'copy-swarm') {
      const content = $('swarm-order').textContent
      try { await navigator.clipboard.writeText(content);toast('已复制，粘贴到下一条任务的第一行后再发送。') }
      catch (_) { toast('剪贴板不可用，请选中并复制旁边的指令。') }
      return
    }
    if (!node.dataset.bind) return
    const a = JSON.parse(node.dataset.bind)
    const patch = {...(a.set||{})}, args = a.args || {}
    const fields = a.input || a.setting ? [node.id] : (a.fields || [])
    for (const field of fields) {
      const n = $(field)
      if (!n?.reportValidity()) return
      if (a.setting) args.set = {[a.setting]:value(n)}
      else patch[a.input||field] = value(n)
    }
    if (!a.call && !a.confirm) return render(a.to||route,{...(a.to?{}:state),...patch},false,!!a.reuse)
    const view = host
    locked = true;node.disabled = true
    let pendingLabel
    try {
      if (a.confirm && (!a.setting || value(node)) && !await ask(a.confirm)) {
        if (node.type === 'checkbox') node.checked=node.defaultChecked
        return
      }
      if (host!==view || !active()) return
      if (a.call) {
        main.setAttribute('aria-busy','true')
        const opening = a.call === 'studio_open' || a.call === 'studio_continue'
        if (opening) {
          pendingLabel = node.textContent
          node.textContent = a.call === 'studio_continue' ? '正在创建…' : '正在打开…'
        }
        const result=await call(a.call,args)
        if (host!==view || !active()) return
        if (opening) {
          if (result.created) {
            // 写入已成功，后续重试只能再次打开，绝不能重复创建。
            pendingLabel = '打开已创建的会话'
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
      toast(err.message);if (a.setting || a.call === 'studio_revision') await render(route,state,true)
    } finally {
      if (pendingLabel !== undefined) node.textContent = pendingLabel
      if (host===view && active()) {locked=false;node.disabled=false;main.setAttribute('aria-busy','false')}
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
    const e=document.documentElement, s=getComputedStyle(e)
    const dark=e.classList.contains('dark') || e.dataset.theme==='dark' || s.colorScheme==='dark'
    host.dataset.theme=dark?'dark':'light'
    host.style.colorScheme=host.dataset.theme
  }
  const themeWatch=new MutationObserver(setTheme)
  function leave(refocus) {
    if (!host) return
    generation++; clearTimeout(poll);clearTimeout(toastTimer);paused=false
    cancelDialog?.();flush();themeWatch.disconnect();abort?.abort()
    if (anchor) anchor.removeAttribute(on)
    document.getElementById('root')?.removeAttribute('data-studio-open')
    if (entry) {entry.removeAttribute('aria-current');entry.setAttribute('aria-expanded','false')}
    host.remove()
    host=root=main=anchor=undefined;lastMarkup='';locked=false;openingThread=false;route='';state={}
    if (refocus) {
      const dest=lastFocus?.isConnected?lastFocus:entry
      if (dest?.isConnected) dest.focus({preventScroll:true})
    }
    lastFocus=null
  }
  function enter() {
    if (active()) return leave(true)
    if (host) leave(false)
    const slot = document.querySelector('#root main')
    if (!slot || !entry?.isConnected) return
    lastFocus=document.activeElement
    anchor=slot;host=document.createElement('section')
    host.setAttribute(panel,'');host.setAttribute('aria-label','Studio')
    root=host.attachShadow({mode:'closed'})
    const style=new CSSStyleSheet()
    style.replaceSync(pack.css)
    root.adoptedStyleSheets=[style]
    root.innerHTML=pack.html
    main=$('main')
    slot.append(host);slot.setAttribute(on,'')
    document.getElementById('root')?.setAttribute('data-studio-open','')
    entry.setAttribute('aria-current','page');entry.setAttribute('aria-expanded','true')
    setTheme();themeWatch.observe(document.documentElement,{attributes:true,attributeFilter:['class','style','data-theme']})
    abort=new AbortController()
    const signal=abort.signal
    $('return').addEventListener('click',e=>{if(e.isTrusted)leave(true)},{signal})
    root.addEventListener('click',e=>{
      e.stopPropagation()
      if (!e.isTrusted) return
      const n=e.target.closest?.('button[data-bind],#copy-swarm')
      if(n) void act(n)
    },{signal})
    root.addEventListener('input',e=>{if (e.isTrusted&&['swarm-size','swarm-nested'].includes(e.target.id))updateOrder()},{signal})
    root.addEventListener('change',e=>{if(e.isTrusted&&e.target.matches('[data-bind]'))void act(e.target)},{signal})
    root.addEventListener('keydown',e=>{
      if (!e.isTrusted || e.isComposing) return
      if (e.key==='Escape' && !$('confirm')?.open) {e.preventDefault();e.stopPropagation();leave(true);return}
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
      if(!e.isTrusted || e.isComposing || $('confirm')?.open)return
      if(e.key==='Escape'||(e.altKey&&e.key==='ArrowLeft')){e.preventDefault();e.stopImmediatePropagation();leave(true)}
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
    void render('home',{})
  }
  // 仅观察导航的结构变化。消息流和命令输出不在观察范围内。
  let scheduled=false
  const navWatch=new MutationObserver(()=>{
    if(entry?.isConnected && entry.parentElement===place && !entry.nextElementSibling && (!host||active()))return
    if(scheduled)return
    scheduled=true
    queueMicrotask(()=>{scheduled=false;mount()})
  })
  function mount() {
    navWatch.disconnect()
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
        const frame=document.querySelector('#root main')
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
      entry.className=sample.className
      entry.setAttribute(link,'');entry.setAttribute('aria-label','Studio')
      entry.setAttribute('aria-expanded',String(active()))
      if(active())entry.setAttribute('aria-current','page')
      const row=document.createElement('div')
      row.className='flex min-w-0 items-center gap-nav-row-content text-base flex-1'
      row.innerHTML='<svg width="16" height="16" viewBox="0 0 20 20" fill="none" aria-hidden="true" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.45"><path d="M2.2 6h3m4.6 0h8m-15.6 8h8m4.6 0h3"/><circle cx="7.5" cy="6" r="2.25"/><circle cx="12.5" cy="14" r="2.25"/></svg><span class="truncate">Studio</span>'
      entry.append(row)
      entry.addEventListener('click',e=>{
        if (!e.isTrusted) return
        e.preventDefault();e.stopPropagation();enter()
      })
    }
    if (entry.parentElement!==place || entry.nextElementSibling) place.append(entry)
    if(!attached) {
      attached=true
      emit(JSON.stringify({id:0,name:'mounted',args:{}}))
      const visibility=()=>emit(JSON.stringify({id:0,name:'visibility',args:{hidden:document.hidden}}))
      visibility()
      document.addEventListener('visibilitychange', visibility)
    }
    for(let n=place;n;n=n.parentElement)navWatch.observe(n,{childList:true})
    const area=document.querySelector('#root main')
    if(area)for(let n=area;n;n=n.parentElement)navWatch.observe(n,{childList:true})
  }
  if (document.documentElement) mount()
  else document.addEventListener('DOMContentLoaded',mount,{once:true})
  window.addEventListener('pagehide',()=>{leave(false);navWatch.disconnect()},{once:true})
  window.addEventListener('pageshow',e=>{if(e.persisted)mount()})
  return true
})()
