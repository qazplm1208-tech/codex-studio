// 仅给原版已打开的本地会话菜单增加一个入口。不读标题、聊天内容或账号，不从当前会话推断目标。
function installThreadProtection({ready,request,confirm,cancel,changed}) {
  const rowSelector='#root #app-shell-sidebar nav[role=navigation] [data-app-action-sidebar-thread-row]'
  const menuSelector='[role=menu][data-radix-menu-content][data-state=open]'
  const modes=[
    ['direct','直接实现','默认 · 无审查调用','使用原版权限设置，不调用独立审查代理。'],
    ['patch','代理审查补丁','不先报范围','不要求事先申报文件范围。'],
    ['agent','代理代审范围和补丁','','AI 先列文件和理由，由审查代理核对范围和实际补丁。每轮重新核对，新增文件需补报；不得越权。拿不准或超时交给你确认，不自动放行。'],
    ['user','我定范围，代理审补丁','','AI 先列文件和理由，等你确认后才能写入。授权仅当轮有效，新增文件需补报。审查代理仍会核对实际补丁。']
  ]
  const ongoing='仅对这条会话生效。独立代理在写入前核对代码补丁，不审查终端命令或普通计划。审查会额外消耗本会话的模型用量。'
  const blocked='即使选择了“帮我批准”，需要权限时仍由原版询问你。审查不可用时阻止本次写入。\n在右侧摘要展开“改动审查”可查看记录。开启“写入前等我确认”后，请在那里同意或退回。'
  const unavailable='审查暂不可用，可切回直接实现。'
  const optionKeys=new WeakMap()
  let current,serial=0
  function identity(row) {
    if (!row?.isConnected || !row.matches(rowSelector) || !row.getClientRects().length ||
        row.getAttribute('data-app-action-sidebar-thread-host-id')!=='local' ||
        row.getAttribute('data-app-action-sidebar-thread-kind')!=='local' ||
        row.getAttribute('data-sidebar-thread-actions-disabled')==='true' ||
        row.closest('[hidden],[inert],[aria-disabled=true]')) return
    const key=row.getAttribute('data-app-action-sidebar-thread-id')
    const id=/^local:([0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12})$/.exec(key)?.[1]
    if (id && /[1-9a-f]/.test(id)) return id
  }
  function stop(view=current) {
    if (!view || current!==view) return
    current=undefined
    view.watch?.disconnect()
    view.life.abort()
    view.sub?.remove()
    view.button?.remove()
    view.menu?.removeAttribute('data-studio-thread-menu')
  }
  function valid(view) {
    if (view!==current || !ready() || identity(view.row)!==view.thread ||
        !view.menu?.isConnected || !view.menu.matches(menuSelector) ||
        (view.button && view.button.parentElement!==view.menu) ||
        (view.sub && view.sub.parentElement!==view.menu)) return false
    const open=document.querySelectorAll(rowSelector+'[data-context-menu-open]')
    return open.length===1 && open[0]===view.row
  }
  function verified(view,data) {
    return data?.thread===view.thread && modes.some(([value])=>value===data.mode) &&
      typeof data.revision==='string' && !!data.revision && typeof data.available==='boolean'
  }
  function focus(node,box) {
    node.focus({preventScroll:true})
    const r=node.getBoundingClientRect(), clip=box.getBoundingClientRect()
    if (r.top<clip.top) box.scrollTop+=r.top-clip.top-4
    else if (r.bottom>clip.bottom) box.scrollTop+=r.bottom-clip.bottom+4
  }
  function closeSub(view,back) {
    if (!view.sub) return
    view.sub.remove()
    view.sub=undefined
    view.button.setAttribute('aria-expanded','false')
    view.button.removeAttribute('aria-controls')
    view.button.dataset.state='closed'
    if (back && valid(view)) focus(view.button,view.menu)
  }
  function arrange(view) {
    if (!view.sub || !valid(view)) return
    // 使用原生浮层避开原菜单的滚动裁剪，屏幕边缘优先换边，极窄时限制在可见区域内。
    const button=view.button.getBoundingClientRect(), menu=view.menu.getBoundingClientRect()
    const {width,height}=view.sub.getBoundingClientRect()
    const left=menu.right+width+10<=innerWidth ? menu.right+3 : menu.left-width-3
    view.sub.style.left=Math.max(6,Math.min(left,innerWidth-width-6))+'px'
    view.sub.style.top=Math.max(6,Math.min(button.top-5,innerHeight-height-6))+'px'
  }
  function item(view,label,role,icon) {
    // 只借用原控件的样式类，不克隆原项目的标识、快捷键或事件。
    const node=document.createElement('div')
    node.setAttribute('role',role)
    node.className=view.sample.className
    node.tabIndex=-1
    node.innerHTML='<span class="flex w-full items-center gap-1.5"><span class="inline-flex flex-none items-center justify-center size-(--icon-leading-size)">'+icon+
      '</span><span class="truncate"></span><span class="ms-auto shrink-0 ps-2 text-xs whitespace-nowrap text-codex-description"></span></span>'
    node.firstElementChild.children[1].textContent=label
    node.addEventListener('pointermove',e=>{
      if (e.isTrusted && !view.busy && e.pointerType!=='touch' && node.getAttribute('aria-disabled')!=='true' &&
          document.activeElement!==node && valid(view)) node.focus({preventScroll:true})
    })
    return node
  }
  function describe(view,status) {
    const selected=modes.find(([key])=>key===status.mode)
    const name=['直接实现','审查补丁','代理代审','我定范围'][modes.indexOf(selected)]
    view.status=status
    view.button.firstElementChild.lastElementChild.textContent=name+' ›'
    view.button.setAttribute('aria-label','改动审查，当前：'+selected[1])
    view.button.title=status.available ? selected[1]+'。'+selected[3] : unavailable
  }
  function openSub(view) {
    if (view.busy || view.sub || !valid(view)) return
    const sub=document.createElement('div')
    sub.id='studio-thread-modes-'+(++serial)
    sub.className=view.menu.className
    sub.setAttribute('role','menu')
    sub.setAttribute('aria-label','改动审查')
    sub.setAttribute('popover','manual')
    sub.style.cssText='position:fixed;inset:auto;margin:0;border:0;max-height:calc(100vh - 12px);max-width:calc(100vw - 12px)'
    for (const [key,label,hint,detail] of modes) {
      const selected=view.status.mode===key, disabled=key!=='direct' && !view.status.available
      const option=item(view,label,'menuitemradio',selected?'✓':'')
      optionKeys.set(option,key)
      option.dataset.studioThreadMode=key
      option.setAttribute('aria-checked',String(selected))
      option.setAttribute('aria-disabled',String(disabled))
      option.firstElementChild.lastElementChild.textContent=disabled?'暂不可用':hint
      option.title=disabled ? unavailable : detail
      sub.append(option)
    }
    view.menu.append(sub)
    view.sub=sub
    view.button.dataset.state='open'
    view.button.setAttribute('aria-expanded','true')
    view.button.setAttribute('aria-controls',sub.id)
    sub.showPopover()
    arrange(view)
    const choices=availableItems(sub)
    focus(choices.find(n=>n.getAttribute('aria-checked')==='true') || choices[0],sub)
  }
  function availableItems(box,origin) {
    // 保存失效时焦点仍在已禁用的入口。只把它作为离开的起点，不能从别处再走回来。
    return Array.from(box.children).filter(n=>(n===origin || n.matches('[role^=menuitem]:not([aria-disabled=true]):not([data-disabled])')) && n.getClientRects().length)
  }
  async function choose(view,option) {
    if (view.busy || !valid(view) || option.parentElement!==view.sub) return
    const mode=optionKeys.get(option), selection=modes.find(([key])=>key===mode)
    if (!selection || mode!==option.dataset.studioThreadMode || (mode!=='direct' && !view.status.available)) return
    if (view.status.mode===mode) return closeSub(view,true)
    const {thread,status}=view
    view.busy=true
    try {
      if (mode!=='direct') {
        view.confirming=true
        const allowed=await confirm(view.menu,['开启“'+selection[1]+'”？',ongoing+'\n'+selection[3]+'\n'+blocked,'确认开启'],view.life.signal)
        view.confirming=false
        if (!allowed) return closeSub(view,true)
      }
      if (!valid(view) || !view.sub?.isConnected || option.parentElement!==view.sub) return
      const result=await request({action:'set',thread,mode,revision:status.revision,accept:true})
      if (verified(view,result) && result.mode===mode) changed?.(thread)
      if (!valid(view)) return
      if (!verified(view,result) || result.mode!==mode) throw Error('未确认改动审查设置。')
      describe(view,result)
      closeSub(view,true)
      view.busy=false
    } catch (_) {
      if (!valid(view)) return
      closeSub(view,true)
      view.button.firstElementChild.lastElementChild.textContent='请重开'
      view.button.title='未确认设置，重新打开此会话的菜单后再核对。'
      view.button.setAttribute('aria-label','改动审查，'+view.button.title)
      view.button.setAttribute('aria-disabled','true')
    } finally {
      view.confirming=false
      if (!view.button?.hasAttribute('aria-disabled')) view.busy=false
    }
  }
  function keydown(view,e) {
    if (!e.isTrusted || e.isComposing || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey || !valid(view)) return
    const {menu,button,sub}=view
    const target=e.target.closest?.('[role^=menuitem]')
    const consume=()=>{e.preventDefault();e.stopImmediatePropagation()}
    if (view.confirming) {
      if (e.key==='Escape') { consume();cancel() }
      return
    }
    if (!button || !target || !menu.contains(target)) return
    const child=sub && target.parentElement===sub
    if (child && (e.key==='Escape' || e.key==='ArrowLeft')) {consume();closeSub(view,true);return}
    if (target===button && ['Enter',' ','ArrowRight'].includes(e.key)) {
      consume();if (!e.repeat) openSub(view);return
    }
    if (child && ['Enter',' '].includes(e.key)) {
      consume();if (!e.repeat) void choose(view,target);return
    }
    if (!['ArrowDown','ArrowUp','Home','End'].includes(e.key)) return
    const box=child?sub:menu, list=availableItems(box,target===button?button:null), at=list.indexOf(target)
    // 不可用时，鼠标仍能让已禁用的单选项获得焦点。方向键回到唯一可选的“直接实现”。
    if (child && at<0 && list.length) {consume();focus(list[0],box);return}
    if (at<0) return
    const idx=e.key==='Home'?0:e.key==='End'?list.length-1:(at+(e.key==='ArrowUp'?-1:1)+list.length)%list.length
    // 原来的菜单项之间完全交还给 Radix，只接管经过本入口的那一步和自己的四个选项。
    if (child || target===button || list[idx]===button) {
      consume();if (!child) closeSub(view,false)
      focus(list[idx],box)
    }
  }
  async function attach(view) {
    const {menu,thread,life:{signal}}=view
    const sample=menu.querySelector(':scope > [role=menuitem]:not([aria-haspopup]):not([aria-disabled=true])')
    if (!sample || typeof menu.showPopover!=='function') return stop(view)
    view.watch=new MutationObserver(()=>{
      if (!valid(view) || (view.button && !view.button.isConnected)) stop(view)
    })
    view.watch.observe(view.row,{attributes:true,attributeFilter:['data-context-menu-open','data-app-action-sidebar-thread-id','data-app-action-sidebar-thread-host-id','data-app-action-sidebar-thread-kind','data-sidebar-thread-actions-disabled']})
    view.watch.observe(menu,{attributes:true,attributeFilter:['data-state'],childList:true})
    view.watch.observe(document.body,{childList:true})
    view.watch.observe(view.row.parentElement,{childList:true})
    const result=await request({action:'status',thread})
    if (!valid(view) || !verified(view,result) || !sample.isConnected) return stop(view)
    view.sample=sample
    const icon='<svg width="16" height="16" viewBox="0 0 20 20" stroke="currentColor" fill="none" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M10 2 3.5 5v4.5c0 4 2.6 6.5 6.5 8.5 3.9-2 6.5-4.5 6.5-8.5V5L10 2ZM7.3 9.7l1.9 2 3.7-4"/></svg>'
    const button=view.button=item(view,'改动审查','menuitem',icon)
    button.setAttribute('data-studio-thread-review','')
    button.setAttribute('aria-haspopup','menu')
    button.setAttribute('aria-expanded','false')
    menu.setAttribute('data-studio-thread-menu','')
    describe(view,result)
    const separators=menu.querySelectorAll(':scope > [role=separator]')
    menu.insertBefore(button,separators[separators.length-1]||null)
    menu.addEventListener('click',e=>{
      if (!e.isTrusted || view.busy || !valid(view)) return
      const target=e.target.closest?.('[role^=menuitem]')
      if (!target || (target!==button && target.parentElement!==view.sub)) return
      e.preventDefault();e.stopPropagation()
      if (target===button) view.sub?closeSub(view,true):openSub(view)
      else void choose(view,target)
    },{signal})
    menu.addEventListener('focusin',e=>{
      if (view.sub && !view.busy && e.target!==button && !view.sub.contains(e.target)) closeSub(view,false)
    },{signal})
    menu.addEventListener('scroll',()=>arrange(view),{signal,passive:true})
    window.addEventListener('resize',()=>arrange(view),{signal})
  }
  function context(event) {
    if (!event.isTrusted) return
    stop()
    if (!ready() || event.defaultPrevented) return
    const row=event.target.closest?.(rowSelector), thread=identity(row)
    if (!thread || document.querySelectorAll(rowSelector+'[data-app-action-sidebar-thread-selected=true]').length>1) return
    const prior=new Set(document.querySelectorAll(menuSelector))
    const view=current={row,thread,life:new AbortController()}
    const options={signal:view.life.signal,capture:true}
    document.addEventListener('keydown',e=>keydown(view,e),options)
    document.addEventListener('pointerdown',e=>{
      if (e.isTrusted && !view.menu?.contains(e.target)) stop(view)
    },options)
    let frames=0
    function find() {
      if (current!==view || !ready() || identity(row)!==thread) return stop(view)
      const fresh=Array.from(document.querySelectorAll(menuSelector)).filter(el=>!prior.has(el))
      if (fresh.length===1 && fresh[0].contains(document.activeElement) && row.hasAttribute('data-context-menu-open')) {
        view.menu=fresh[0]
        if (!valid(view)) return stop(view)
        void attach(view).catch(()=>stop(view))
      } else if (++frames<12) requestAnimationFrame(find)
      else stop(view)
    }
    requestAnimationFrame(find)
  }
  document.addEventListener('contextmenu',context,{capture:true,passive:true})
  document.addEventListener('visibilitychange',()=>{if(document.hidden)stop()})
  window.addEventListener('pagehide',()=>stop())
}
