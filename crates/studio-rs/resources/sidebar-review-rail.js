// 仅在原版主窗口的停靠摘要内展示已开启的改动审查。会话正文、输入框和账号都不是数据源。
function installReviewRail({ready,request,dark}) {
  const main='#root main[data-app-shell-main-surface]'
  const aside='aside[data-app-shell-focus-area][data-resize-at-start]'
  const summary='[data-summary-panel-variant="summary"][data-summary-panel-density]'
  const viewport='[data-radix-scroll-area-viewport]'
  const nav='#root #app-shell-sidebar nav[role=navigation]'
  const attr='data-app-action-sidebar-thread-'
  const row='['+attr+'row][aria-current=page]'
  const hidden='[hidden],[inert],[aria-hidden=true]'
  const modes=['patch','agent','user']
  const labels={checking:'审查中',waiting:'待你确认',approved:'审查通过',rejected:'已退回',
    uncertain:'未能确认',cancelled:'已取消',corrected:'已纠正',confirmed:'你已确认'}
  const correctable=['checking','waiting','approved','rejected','uncertain','confirmed']
  const drafts=new Map(), collapsed=new Set()
  let focused=typeof document.hasFocus!=='function' || document.hasFocus()
  let current, frame, sheet

  // 与原版跳转使用相同的本地行身份。只接受同一窗口唯一激活的会话和唯一可见的停靠摘要。
  function target() {
    if (!ready() || document.hidden) return
    const rows=document.querySelectorAll(nav+' '+row)
    if (rows.length!==1) return
    const active=rows[0]
    if (active.closest(hidden+', [aria-disabled=true]') || active.getAttribute(attr+'active')!=='true' ||
        active.getAttribute(attr+'host-id')!=='local' || active.getAttribute(attr+'kind')!=='local' ||
        active.getAttribute('data-sidebar-thread-actions-disabled')==='true') return
    const thread=/^local:([0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12})$/.exec(active.getAttribute(attr+'id'))?.[1]
    if (!thread || !/[1-9a-f]/.test(thread)) return
    const shell=active.closest('[data-app-shell-frame]')
    if (!shell) return
    const docks=Array.from(document.querySelectorAll(main+' '+aside+' '+summary+' '+viewport)).filter(n=>
      n.closest('[data-app-shell-frame]')===shell && !n.closest(hidden) && n.getClientRects().length &&
      n.checkVisibility({visibilityProperty:true}))
    if (docks.length!==1) return
    const area=docks[0], list=area.querySelector(':scope > div > div')
    if (!list || !list.matches('.flex.flex-col')) return
    return {thread,area,list}
  }
  function live(v) {
    if (v!==current || (v.host && (!v.host.isConnected || v.host.parentElement!==v.list))) return false
    const here=target()
    return here?.thread===v.thread && here.list===v.list
  }
  function valid(data,thread) {
    if (data?.thread!==thread || !modes.includes(data.mode) || data.available!==true ||
        typeof data.revision!=='string' || !/^review:[0-9a-f]{32}$/.test(data.revision) ||
        typeof data.wait!=='boolean' || !Array.isArray(data.items) || data.items.length>32) return false
    const seen=new Set()
    for (const x of data.items) {
      if (typeof x?.id!=='string' || !/^[0-9a-f]{32}$/.test(x.id) || seen.has(x.id) ||
          !['change','scope'].includes(x.kind) || typeof x.state!=='string' || !Object.hasOwn(labels,x.state) ||
          (x.state==='waiting' && (!data.wait || x.kind!=='change')) ||
          (x.state==='confirmed' && x.kind!=='change') ||
          !Number.isSafeInteger(x.at) || x.at<=0 || x.at>8640000000000000 ||
          !['basis','reason','suggestion','feedback'].every(k=>typeof x[k]==='string') ||
          !Array.isArray(x.targets) || x.targets.length>12 || x.targets.some(p=>typeof p!=='string')) return false
      seen.add(x.id)
    }
    return true
  }
  function element(tag,cls,text) {
    const n=document.createElement(tag)
    if (cls) n.className=cls
    if (text) n.textContent=text
    return n
  }
  function button(v,label,cls,click) {
    const b=element('button',cls,label)
    b.type='button'
    b.addEventListener('click',e=>{
      if (!e.isTrusted || e.defaultPrevented || b.disabled || !b.isConnected ||
          !v.root.contains(b) || !live(v)) return
      e.stopPropagation()
      click()
    })
    return b
  }
  function theme(v) {
    if (!v.host) return
    v.host.style.colorScheme=dark()?'dark':'light'
  }
  function style() {
    if (sheet) return sheet
    sheet=new CSSStyleSheet()
    sheet.replaceSync([
      ':host{display:block;flex:none;min-width:0;isolation:isolate;position:relative;container-type:inline-size;--muted:var(--color-text-secondary,color-mix(in srgb,currentColor 68%,transparent));--line:color-mix(in srgb,currentColor 14%,transparent);--hover:color-mix(in srgb,currentColor 6%,transparent);--accent:light-dark(#2357b5,#9cbeff);--warn:light-dark(#945312,#ffbf77);font-family:inherit;font-size:var(--text-sm,13px);line-height:1.5;color:inherit;text-align:start;-webkit-app-region:no-drag}',
      '*{box-sizing:border-box;min-width:0;overflow-wrap:anywhere} [hidden]{display:none!important}',
      'button,textarea{font:inherit;color:inherit;text-align:inherit;background:none;border:none;margin:0;padding:0;border-radius:8px}',
      'button{cursor:pointer;min-height:26px;padding:3px 8px;line-height:1.35}button:hover:not(:disabled){background:var(--hover)}button:disabled{cursor:default;opacity:.46}',
      ':focus-visible{outline:2px solid var(--accent);outline-offset:1px}',
      '.bar,.tools,.pager,.actions,.option{display:flex;align-items:center;gap:6px}.bar{padding-inline:16px;min-height:28px;color:var(--muted);position:relative}.disclose::before{content:"";position:absolute;inset:0}',
      '.disclose{flex:1;display:flex;align-items:center;gap:6px;padding:2px 4px}.disclose::after{content:"";width:5px;height:5px;flex:none;border:solid currentColor;border-width:0 1.4px 1.4px 0;transform:rotate(45deg);margin:-2px 3px 0 1px}.disclose[aria-expanded=false]::after{transform:rotate(-45deg);margin-top:0}',
      '.badge{font-size:.93em;margin-inline-start:auto;pointer-events:none}.badge[data-state=waiting],.warn{color:var(--warn)}.badge[data-state=confirmed],.badge[data-state=approved]{color:var(--accent)}',
      '.body{padding:3px 20px 8px;display:grid;gap:8px}.option{width:100%;justify-content:space-between;padding-inline:0}',
      '.option::after{content:"";width:26px;height:16px;flex:none;border-radius:99px;background:radial-gradient(circle at 8px 50%,light-dark(white,#1d2027) 5px,transparent 6px),color-mix(in srgb,currentColor 32%,transparent)}',
      '.option[aria-checked=true]::after{background:radial-gradient(circle at 18px 50%,light-dark(white,#1d2027) 5px,transparent 6px),var(--accent)}',
      '.tools,.actions,.pager{flex-wrap:wrap}.tools{justify-content:space-between;color:var(--muted);font-size:.93em}.pager{gap:2px}.pager button{padding-inline:5px}.tools .help{font-size:inherit;color:inherit}',
      '.note,.help{margin:0;font-size:.93em}.help{color:var(--muted)}.record,.edit,.fields,.confirm{display:grid;gap:7px}.fields{user-select:text;cursor:text}.line{margin:0;white-space:pre-wrap;unicode-bidi:plaintext}.key{color:var(--muted);margin-inline-end:.65em}',
      '.actions{justify-content:flex-end}.actions button{border:1px solid var(--line)}.link{color:var(--accent);padding-inline:0;justify-self:start}.actions .primary{background:light-dark(#25272b,#f2f3f4);color:light-dark(white,#181a20);border-color:transparent}.actions .primary:hover:not(:disabled){background:light-dark(#414449,#d9dce1)}',
      'textarea{width:100%;resize:vertical;min-height:54px;max-height:180px;background:color-mix(in srgb,currentColor 3%,transparent);border:1px solid var(--line);padding:7px 9px;user-select:text;cursor:text}textarea::placeholder{color:var(--muted)}',
      '@container(max-width:240px){.bar{padding-inline:8px;gap:3px}.body{padding-inline:12px}.tools{gap:3px}.disclose{gap:3px}.option{align-items:flex-start}.actions button{flex:auto;text-align:center}}',
      '@media(forced-colors:active){.option::after{border:1px solid ButtonText;content:"关";width:auto;height:auto;padding-inline:5px}.option[aria-checked=true]::after{content:"开"}}'
    ].join('\n'))
    return sheet
  }

  function inform(v,text='',warn=false) {
    v.note.hidden=!text
    v.note.textContent=text
    v.note.className=warn?'note warn':'note'
  }
  function renderHeader(v) {
    const pending=v.data.items.findLast(x=>x.state==='waiting')
    const top=pending || v.data.items.at(-1)
    const label=v.stale?'待刷新':top?labels[top.state]:'暂无记录'
    if (v.badge.textContent!==label) v.badge.textContent=label
    v.badge.dataset.state=v.stale?'':top?.state || ''
    v.jump.hidden=!pending || pending.id===v.item?.id
    v.wait.setAttribute('aria-checked',String(v.data.wait))
    v.wait.disabled=v.saving || v.stale || !v.ask.hidden
    v.waitHint.hidden=!v.data.wait || !!pending
    v.refresh.disabled=v.saving
    v.confirm.disabled=v.saving || v.stale
    v.cancel.disabled=v.saving
  }
  function mount(v) {
    v.host=element('section')
    v.host.setAttribute('data-studio-review-rail','')
    v.root=v.host.attachShadow({mode:'closed'})
    v.root.adoptedStyleSheets=[style()]
    theme(v)
    const bar=element('header','bar')
    v.body=element('div','body')
    v.body.id='review-panel'
    v.body.hidden=collapsed.has(v.thread)
    v.disclose=button(v,'改动审查','disclose',()=>{
      v.body.hidden=!v.body.hidden
      v.disclose.setAttribute('aria-expanded',String(!v.body.hidden))
      if (v.body.hidden) {collapsed.add(v.thread);scheduleRead(v)}
      else {collapsed.delete(v.thread);void refresh(v)}
    })
    v.disclose.setAttribute('aria-controls',v.body.id)
    v.disclose.setAttribute('aria-expanded',String(!v.body.hidden))
    v.badge=element('span','badge')
    v.badge.id='review-status'
    v.badge.setAttribute('role','status')
    v.disclose.setAttribute('aria-describedby',v.badge.id)
    bar.append(v.disclose,v.badge)
    v.wait=button(v,'写入前等我确认','option',()=>{
      if (v.data.items.some(x=>['checking','waiting'].includes(x.state))) {
        v.ask.hidden=false
        v.controls?.update()
        renderHeader(v)
        v.cancel.focus({preventScroll:true})
      } else void submit(v,'wait')
    })
    v.wait.setAttribute('role','switch')
    v.waitHint=element('p','help','补丁通过审查后，请在这里同意或退回。')
    v.ask=element('div','confirm')
    v.ask.hidden=true
    const choices=element('div','actions')
    v.cancel=button(v,'返回','',()=>{
      v.ask.hidden=true
      v.controls?.update()
      renderHeader(v)
      v.wait.focus({preventScroll:true})
    })
    v.confirm=button(v,'确认切换','',()=>void submit(v,'wait'))
    choices.append(v.cancel,v.confirm)
    v.ask.append(element('p','note warn','切换会取消当前未完成的审查或确认，不会放行写入。'),choices)
    v.note=element('p','note')
    v.note.setAttribute('role','status')
    v.note.hidden=true
    const tools=element('div','tools')
    v.position=element('span')
    const pager=element('div','pager')
    v.older=button(v,'上一条','',()=>select(v,v.index-1))
    v.newer=button(v,'下一条','',()=>select(v,v.index+1))
    v.refresh=button(v,'刷新','refresh',()=>void refresh(v))
    pager.append(v.older,v.newer,v.refresh)
    tools.append(v.position,pager)
    v.jump=button(v,'查看待确认项','link',()=>select(v,v.data.items.findLastIndex(x=>x.state==='waiting')))
    v.record=element('div','record')
    v.body.append(v.wait,v.waitHint,v.ask,v.note,v.jump,tools,v.record)
    v.root.append(bar,v.body)
    v.list.prepend(v.host)
    // 卷出摘要滚动区时暂停，回到可见区域再读取。隐藏窗口和关闭摘要还会断开观察。
    if (typeof IntersectionObserver==='function') {
      v.visibility=new IntersectionObserver(entries=>{
        if (v!==current || !v.host) return
        const seen=entries.at(-1)?.isIntersecting===true
        if (v.seen===seen) return
        v.seen=seen
        if (!seen) stopTimer(v)
        else if (!v.body.hidden || v.data.wait) void refresh(v)
      },{root:v.area})
      v.visibility.observe(v.host)
    }
  }
  function select(v,index) {
    if (v.saving || !v.data.items[index]) return
    if (!v.stale) inform(v)
    v.pinned=true
    render(v,index)
  }
  // 每张票单独绑定操作控件，轮询切换目标时不把旧按钮就地改成新票的“同意”。
  function drawItem(v,item) {
    const key=v.thread+':'+item.id
    const previous=v.controls?.key===key && v.root.activeElement===v.controls.input ? v.controls.input : null
    const body=element('div','record')
    const info=element('div','tools')
    const time=new Date(item.at)
    const pad=n=>String(n).padStart(2,'0')
    info.append(element('span','',item.kind==='change'?'代码补丁':'文件范围'),
      element('span','',pad(time.getMonth()+1)+'/'+pad(time.getDate())+' '+pad(time.getHours())+':'+pad(time.getMinutes())))
    const fields=element('div','fields')
    // 只展示固定公开字段。文件名、建议、已提交的纠正都按纯文本处理。
    const verdict=item.state==='waiting'?'审查通过，待你确认写入':labels[item.state]
    for (const [label,value] of [['涉及',item.targets.join('、')],['依据',item.basis],['结论',verdict],
        ['理由',item.reason],['建议',item.suggestion],['你的纠正',item.feedback]]) {
      if (!value.trim()) continue
      const line=element('p','line')
      line.append(element('span','key',label),element('span','',value.replace(/[\u202a-\u202e\u2066-\u2069]/g,'')))
      fields.append(line)
    }
    body.append(info,fields)
    v.record.replaceChildren(body)
    v.controls=undefined
    const waiting=item.state==='waiting', allowed=correctable.includes(item.state)
    const draft=drafts.get(key)
    if (!allowed && !draft) return
    const input=element('textarea')
    input.rows=2
    input.spellcheck=false
    input.setAttribute('autocomplete','off')
    input.setAttribute('aria-label','纠正意见')
    input.placeholder=waiting?'退回时可说明哪里需要改':'说明审查哪里有误，应该怎么改'
    input.value=draft || ''
    const hint=element('p','help')
    const count=element('span','help')
    const actions=element('div','actions')
    const edit=element('div','edit')
    const open=button(v,'纠正此项','link',()=>{
      edit.hidden=false
      open.hidden=true
      input.focus()
    })
    const close=button(v,'收起','',()=>{
      edit.hidden=true
      open.hidden=false
      open.focus({preventScroll:true})
    })
    const send=button(v,'提交纠正',waiting?'':'primary',()=>{
      if (v.controls?.input===input) void submit(v,waiting?'reject':'correct',input.value.trim())
    })
    const approve=button(v,'同意写入','primary',()=>{
      if (v.controls?.input===input && !input.value.trim()) void submit(v,'approve')
    })
    if (waiting) actions.append(send,approve)
    else if (allowed) actions.append(close,send)
    const foot=element('div','tools')
    foot.append(count,actions)
    edit.append(input,hint,foot)
    edit.hidden=!waiting && !draft
    open.hidden=!edit.hidden
    body.append(open,edit)
    const update=()=>{
      const feedback=input.value.trim(), size=Array.from(feedback).length
      count.textContent=size+' / 500'
      const busy=v.saving || v.stale || !v.ask.hidden
      input.readOnly=!allowed || v.saving
      input.setAttribute('aria-invalid',String(size>500))
      send.textContent=waiting?(feedback?'退回并纠正':'退回'):'提交纠正'
      send.disabled=busy || !allowed || size>500 || (!waiting && !feedback)
      approve.disabled=busy || !waiting || !!feedback
      open.disabled=busy
      hint.className=size>500?'note warn':'help'
      hint.textContent=!allowed?'这条记录已结束。保留了未发送的草稿，可复制。':
        size>500?'纠正意见请控制在 500 字以内。':
        waiting?(feedback?'退回并纠正后，其他未决项也需重新审查。':'同意只针对这一次写入，不代替原版权限确认。'):
        '纠正用于本会话后续审查，未决项需重审。已写入的改动不会撤销。'
    }
    input.addEventListener('input',e=>{
      if (!e.isTrusted || v.controls?.input!==input || !allowed || input.readOnly) return
      if (input.value) drafts.set(key,input.value)
      else drafts.delete(key)
      update()
    })
    // 输入法、粘贴与回车仅在自己的编辑框内处理，不把键盘事件传给聊天编辑器。
    input.addEventListener('keydown',e=>e.stopPropagation())
    v.controls={key,input,edit,update}
    update()
    if (previous && draft && allowed) {
      input.focus({preventScroll:true})
      input.setSelectionRange(previous.selectionStart,previous.selectionEnd)
    }
  }
  function render(v,index) {
    const {items}=v.data, item=items[index]
    v.index=index
    v.position.textContent=items.length?'审查记录 '+(index+1)+' / '+items.length:'审查记录'
    v.older.hidden=v.newer.hidden=items.length<2
    v.older.disabled=v.saving || index<1
    v.newer.disabled=v.saving || index>=items.length-1
    const stamp=JSON.stringify([v.data.revision,item])
    if (stamp!==v.stamp) {
      v.stamp=stamp
      v.item=item
      if (item) drawItem(v,item)
      else {
        v.controls=undefined
        v.record.replaceChildren(element('p','help','还没有审查记录。提交范围或代码补丁后会显示在这里。'))
      }
    } else v.controls?.update()
    renderHeader(v)
  }

  function show(v,data) {
    if (data?.thread===v.thread && data.mode==='direct' && data.revision==='off') {
      detach(v)
      return
    }
    if (!valid(data,v.thread)) throw Error('无法核实这条会话的审查状态。')
    if (!v.host) mount(v)
    const previous=v.item
    const same=v.data?.revision===data.revision
    const keep=v.pinned || v.controls?.edit.hidden===false && (v.controls.input.value || v.root.activeElement===v.controls.input)
    let index=keep && previous ? data.items.findIndex(x=>x.id===previous.id) : -1
    if (!same) v.ask.hidden=true
    if (index<0) {
      v.pinned=false
      index=data.items.findLastIndex(x=>x.state==='waiting')
      if (index<0) index=data.items.length-1
    }
    if (v.stale || !same || previous?.id!==data.items[index]?.id || previous?.state!==data.items[index]?.state) inform(v)
    v.stale=false
    v.data=data
    render(v,index)
    scheduleRead(v)
  }
  function stopTimer(v) {
    clearTimeout(v.timer)
    v.timer=undefined
  }
  function scheduleRead(v) {
    stopTimer(v)
    if (v!==current || !v.host || !v.seen || !focused || (v.body.hidden && !v.data.wait) ||
        v.saving || v.stale || !ready()) return
    // 等待确认时，即使用户折叠了正文也低频更新可见的待办标记。窗口失焦即暂停。
    const pending=v.data.items.some(x=>x.state==='waiting' || x.state==='checking')
    v.timer=setTimeout(()=>void refresh(v),v.body.hidden?8000:pending || v.data.wait?2000:7000)
  }
  function failure(v,message) {
    if (!v.host) return
    stopTimer(v)
    v.stale=true
    v.ask.hidden=true
    inform(v,message,true)
    render(v,v.index)
  }
  async function refresh(v) {
    if (!live(v)) {schedule();return}
    if (v.saving || v.loading) return
    stopTimer(v)
    const serial=++v.serial
    v.loading=true
    try {
      const data=await request({action:'rail',thread:v.thread})
      if (serial===v.serial && live(v)) show(v,data)
    } catch (_) {
      if (serial===v.serial && live(v)) failure(v,'审查状态未更新，请刷新后再试。')
    } finally {
      if (serial===v.serial) v.loading=false
    }
  }
  async function submit(v,action,feedback='') {
    if (v.saving || v.stale || (action!=='wait' && !v.ask.hidden) || !live(v)) return
    const {thread,data:{revision},item}=v
    const args={action,thread,revision,accept:true}
    if (action==='wait') {
      args.enabled=!v.data.wait
    } else {
      if (!item || !correctable.includes(item.state) || Array.from(feedback).length>500 ||
          (action==='correct' ? !feedback : item.state!=='waiting')) return
      args.id=item.id
      if (feedback) args.feedback=feedback
    }
    // 用户操作优先于正在返回的只读刷新。响应丢失时保留草稿，不自动重放任何决定。
    const serial=++v.serial
    v.loading=false
    v.saving=true
    v.ask.hidden=true
    stopTimer(v)
    inform(v,'正在提交…')
    render(v,v.index)
    try {
      const result=await request(args)
      if (serial!==v.serial || !live(v)) return
      if (!valid(result,thread) || result.mode!==v.data.mode) throw Error('审查会话已变化。')
      if (action==='wait') {
        if (result.wait!==args.enabled || result.revision===revision) throw Error('未确认等待设置。')
      } else {
        const expected={correct:'corrected',approve:'confirmed',reject:'rejected'}[action]
        if (result.revision!==revision || result.items.find(x=>x.id===args.id)?.state!==expected) {
          throw Error('未确认这次操作。')
        }
        if (feedback && v.controls?.input.value.trim()===feedback) drafts.delete(v.controls.key)
        v.pinned=true
      }
      v.saving=false
      show(v,result)
      inform(v,action==='wait'?(result.wait?'已开启写入前确认。':'已关闭写入前确认。'):
        action==='approve'?'已同意这次写入。':action==='reject'?(feedback?'已退回并提交纠正。':'已退回。'):'已提交纠正。')
    } catch (_) {
      if (serial!==v.serial || !live(v)) return
      v.saving=false
      failure(v,feedback?'未确认提交结果。已保留草稿，请刷新后核对。不要粘贴凭据、命令或补丁。':'未确认操作结果，请刷新后核对。')
    }
  }
  function detach(v) {
    stopTimer(v)
    v.visibility?.disconnect()
    v.host?.remove()
    v.serial++
    v.host=v.data=v.controls=v.item=v.stamp=undefined
    v.saving=v.loading=v.stale=false
  }

  // 仅观察导航标记和停靠栏的挂载链，不扫描聊天消息、输出或编辑器节点。
  const observer=new MutationObserver(schedule)
  function watch() {
    observer.disconnect()
    if (document.hidden) return
    const base=document.getElementById('root')
    if (!base) return
    observer.observe(base,{childList:true,attributes:true,attributeFilter:['data-studio-open']})
    if (!ready()) return
    observer.observe(document.documentElement,{attributes:true,attributeFilter:['data-theme','class','data-codex-window-type']})
    const paths=new Set()
    function track(node) {
      for (let n=node;n && n!==base;n=n.parentElement) {
        if (paths.has(n)) break
        paths.add(n)
        observer.observe(n,{childList:true,attributes:true,attributeFilter:['hidden','aria-hidden','inert',
          'data-summary-panel-variant','data-summary-panel-density','data-state','aria-expanded','aria-pressed']})
      }
    }
    const navigation=document.querySelector(nav)
    if (navigation) {
      track(navigation.parentElement)
      observer.observe(navigation,{childList:true,subtree:true,attributes:true,attributeFilter:[
        'aria-current',attr+'active',attr+'host-id',attr+'kind',attr+'id','data-sidebar-thread-actions-disabled','hidden','inert'
      ]})
    }
    for (const n of document.querySelectorAll(main+', '+main+' '+aside+', '+main+' '+aside+' '+summary+
        ', '+main+' '+aside+' '+summary+' '+viewport+', #root button[data-thread-summary-panel-toggle]')) track(n)
    if (current?.list) track(current.list)
  }
  function sync(force=false) {
    const here=target()
    if (current && (!here || current.thread!==here.thread || current.list!==here.list ||
        current.host && (!current.host.isConnected || current.host.parentElement!==here.list))) {
      detach(current)
      current=undefined
    }
    if (here && !current) {
      current={...here,serial:0,seen:true,saving:false,loading:false,stale:false}
      force=true
    }
    watch()
    if (current) {
      theme(current)
      if (force) void refresh(current)
    }
  }
  function schedule() {
    if (frame || document.hidden) return
    frame=requestAnimationFrame(()=>{frame=undefined;sync()})
  }
  function suspend() {
    observer.disconnect()
    if (frame) cancelAnimationFrame(frame)
    frame=undefined
    if (current) detach(current)
    current=undefined
  }
  function changed(thread) {
    if (current?.thread!==thread) return
    detach(current)
    current=undefined
    sync()
  }
  document.addEventListener('visibilitychange',()=>document.hidden?suspend():sync())
  window.addEventListener('pagehide',suspend)
  window.addEventListener('pageshow',schedule)
  window.addEventListener('blur',()=>{focused=false;if(current)stopTimer(current)})
  window.addEventListener('focus',()=>{focused=true;sync(true)})
  window.addEventListener('resize',schedule)
  document.addEventListener('click',e=>{
    if (e.isTrusted && e.target.closest?.('button[data-thread-summary-panel-toggle]')) schedule()
  },{capture:true,passive:true})
  document.addEventListener('transitionend',e=>{
    if (e.target.closest?.(aside)) schedule()
  },{capture:true,passive:true})
  sync()
  return {sync,changed}
}
