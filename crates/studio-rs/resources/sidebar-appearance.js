// 仅在启动器创建的独立脚本环境中运行。无图或停用时不创建样式表、图片或对象地址。
({send, storeGlass, css, get, mark, dark, syncRevision, filterRevisions}) => {
  const attr = 'data-codex-studio-glass'
  const prefix = 'data:image/jpeg;base64,'
  let current, active = false, pending = false, session = 0, watcher, cancelDecode
  let revision = 0, stale = true
  let state = {enabled:false, available:false, hasImage:false}
  const defaults = Object.freeze({transparency:42,blur:13})
  const normalTips=new WeakMap()
  const opaqueHint='背景完全不透明，调高透明度后才能看到模糊效果。'
  const normalHint='只调整聊天正文底色，左右方向键可微调。'
  let values = {...defaults}, saved = {...defaults}, glassEnabled = false, softEdgeEnabled = false
  let pendingSave, dirty=false, saveTimer, version=0, glassEpoch=0, readingWidthEnabled=false
  let observedFooter, footerWatcher, adjusted=false
  function measureFooter() {
    if (!current || !adjusted) return
    if (!observedFooter?.isConnected) {watchFooter();return}
    const height=Math.ceil(observedFooter.getBoundingClientRect().height)
    if (height>0 && height<900) current.sheet.cssRules[0].style.setProperty('--studio-reading-footer',height+'px')
  }
  function reconnect() {
    if (adjusted && !observedFooter?.isConnected)watchFooter()
  }
  function watchFooter() {
    // 仅观察输入框所在底栏的尺寸，不读取编辑器。它增高时，阅读区的渐隐也同步上移。
    const next=document.querySelector('#root main[data-app-shell-main-surface] [data-thread-scroll-footer]')
    if (next===observedFooter) return
    footerWatcher?.disconnect()
    observedFooter=next
    if (next) {
      footerWatcher=new ResizeObserver(measureFooter)
      footerWatcher.observe(next)
      measureFooter()
    }
  }
  function resetLayers() {
    if (!adjusted) return
    footerWatcher?.disconnect()
    observedFooter=footerWatcher=null
    for (const key of ['data-studio-reading','data-reading-custom','data-reading-shield','data-studio-soft-edge'])document.documentElement.removeAttribute(key)
    adjusted=false
  }
  function reflect(){
    const imageVisible=Boolean(active && current && !dark())
    if(current)document.documentElement.toggleAttribute('data-studio-width',imageVisible && readingWidthEnabled)
    const visible=imageVisible && glassEnabled
    const fallback=values.transparency===defaults.transparency && values.blur===defaults.blur
    if (visible) {
      adjusted=true
      const style=current.sheet.cssRules[0].style
      document.documentElement.toggleAttribute('data-studio-reading',true)
      document.documentElement.toggleAttribute('data-reading-custom',!fallback)
      // 以较强的雾色或模糊为准；完全透明、无模糊时不额外铺一层。
      const edge=Math.min(1,Math.max((100-values.transparency)/(100-defaults.transparency),values.blur/defaults.blur))
      document.documentElement.toggleAttribute('data-studio-soft-edge',softEdgeEnabled && edge>0)
      if(softEdgeEnabled && !fallback)style.setProperty('--studio-edge-strength',String(edge))
      else style.removeProperty('--studio-edge-strength')
      watchFooter()
      style.setProperty('--studio-veil',String((100-values.transparency)/100))
      style.setProperty('--studio-reading-blur',values.blur+'px')
      const strength=Math.max(0,(values.transparency-56)/44)
      document.documentElement.toggleAttribute('data-reading-shield',strength>0)
      if(strength>0) {
        const rgba='rgb(255 255 255 / '+strength+')'
        style.setProperty('--studio-reading-shadow',[1,1,2,2,3,4].map(n=>'0 0 '+n+'px '+rgba).join(','))
      } else style.removeProperty('--studio-reading-shadow')
    } else resetLayers()
    const box=get('reading-glass')
    if(!box) return
    box.hidden=!visible
    const stateText=get('glass-state')
    if(values.transparency===0) stateText.textContent=opaqueHint
    else if(stateText.textContent===opaqueHint) stateText.textContent=normalHint
    for (const key of ['transparency','blur']){
      const input=get('glass-'+key)
      if(input.valueAsNumber!==values[key])input.value=String(values[key])
      input.disabled=!visible || pending
      const caption=values[key]+(key==='blur'?' px':'%')
      input.setAttribute('aria-valuetext',caption)
      get('glass-'+key+'-label').textContent=caption
    }
    get('glass-reset').disabled=!visible || pending || fallback
  }
  function readGlass(data) {
    const row=data?.glass
    if(!row || !Number.isInteger(row.transparency) || row.transparency<0 || row.transparency>100 ||
       !Number.isInteger(row.blur) || row.blur<0 || row.blur>36 ||
       typeof data.glassEnabled!=='boolean')return false
    glassEpoch++
    glassEnabled=data.glassEnabled
    softEdgeEnabled=glassEnabled && data.softEdgeEnabled===true
    readingWidthEnabled=data.readingWidthEnabled===true
    if(!glassEnabled){
      clearTimeout(saveTimer)
      version++
      dirty=false
      values={...defaults}
    } else if (!dirty && !pendingSave) values={transparency:row.transparency,blur:row.blur}
    saved=glassEnabled ? {transparency:row.transparency,blur:row.blur} : {...defaults}
    reflect()
    return true
  }
  function glassStatus(label) {
    const status=get('glass-state')
    if(status)status.textContent=values.transparency===0?opaqueHint:label
  }
  function saveGlass(){
    clearTimeout(saveTimer)
    if (!active || !glassEnabled || !dirty || pendingSave) return pendingSave
    const snapshot={...values}, epoch=version
    dirty=false
    pendingSave=Promise.resolve().then(()=>storeGlass(snapshot)).then(result=>{
      if(epoch!==version)return
      if(result.saved!==true)throw Error('未保存当前值。')
      glassEpoch++
      saved=snapshot
      if(!dirty)glassStatus('已保存在本机，左右方向键可微调。')
    }).catch(()=>{
      if(epoch!==version || dirty)return
      values={...saved}
      reflect()
      glassStatus('未保存，已恢复上次设置。')
    }).finally(()=>{
      pendingSave=null
      if(dirty)void saveGlass()
    })
    return pendingSave
  }
  function adjust(input){
    if(!active || !current || !glassEnabled || dark() || pending)return
    if(input===get('glass-reset'))values={...defaults}
    else if(input===get('glass-blur') || input===get('glass-transparency')){
      const key=input.dataset.glassTune, value=input.valueAsNumber
      if(!['transparency','blur'].includes(key) || !Number.isInteger(value) || value<0 || value>(key==='blur'?36:100))return
      values[key]=value
    } else return
    dirty=true
    reflect()
    clearTimeout(saveTimer)
    saveTimer=setTimeout(saveGlass,180)
  }
  function showRevision(id,enabled){
    if(syncRevision)return syncRevision(id,enabled)
    const input=get('revision-'+id)
    if (input?.dataset.bind) {
      const action=JSON.parse(input.dataset.bind)
      action.args.enabled=!enabled
      input.dataset.bind=JSON.stringify(action)
      input.checked=input.defaultChecked=enabled
    }
  }
  // 分项说明和点击后的提示必须表达同一个生效条件，不能把已记住的偏好误报成已生效。
  function pausedReason(id){
    const need=[]
    if(!state.enabled && id!=='V01'){
      need.push(state.available?'重新开启“浅色玻璃背景”':state.hasImage?'更换可用图片':'在“外观”中选择图片')
    }
    if(id==='V03' && !glassEnabled)need.push('开启“浅色背景衔接与调节”')
    if(state.enabled && dark())need.push('切回浅色模式')
    return need.length?'已保留选择，'+need.join('并')+'后生效。':''
  }
  function explainDependencies(){
    if(!active || pending || stale)return
    for(const id of ['V02','V03','F04']){
      const tip=get('revision-tip-'+id), control=get('revision-'+id)
      if(!tip || !control || control.getAttribute?.('aria-busy')==='true')continue
      const label=control.checked && pausedReason(id)
      if(label){
        if(!normalTips.has(tip))normalTips.set(tip,tip.textContent)
        if(tip.textContent!==label)tip.textContent=label
      }else if(normalTips.has(tip)){
        tip.textContent=normalTips.get(tip)
        normalTips.delete(tip)
      }
    }
  }
  function glassChanged(data,change){
    if (!active || !readGlass(data))return
    showRevision('V02',glassEnabled)
    // V02 关闭时 V03 的生效值是 false，不能用它覆盖用户保存的独立偏好。
    if(typeof data.softEdgeSelected==='boolean')showRevision('V03',data.softEdgeSelected)
    else if(glassEnabled)showRevision('V03',softEdgeEnabled)
    showRevision('F04',readingWidthEnabled)
    explainDependencies()
    if(change?.enabled===true)return pausedReason(change.id)
  }
  const render = () => {
    // 原版默认状态无需监听主题；有已选背景、正在换图或尚待恢复时才观察根节点。
    if (active && (pending || stale || state.enabled)) {
      if (!watcher) {
        watcher = new MutationObserver(sync)
        watcher.observe(document.documentElement,{attributes:true,attributeFilter:['class','style','data-theme']})
      }
    } else if (watcher) {
      watcher.disconnect()
      watcher = null
    }
    mark(Boolean(current))
    reflect()
    explainDependencies()
    const control = get('revision-V01')
    if (!control) return
    get('appearance-settings').hidden = !active
    get('appearance-summary').hidden = !active
    if (!active) return filterRevisions?.()
    const {enabled, available, hasImage, error} = state
    control.checked = control.defaultChecked = enabled
    control.disabled = pending || stale
    control.dataset.bind = JSON.stringify({
      call:'studio_appearance',
      args:{action:enabled ? 'disable' : available ? 'enable' : 'choose'}
    })
    const select = get('appearance-choose')
    select.textContent = hasImage ? '更换图片…' : '选择图片…'
    select.disabled = pending || stale
    const clear = get('appearance-clear')
    clear.hidden = !hasImage
    clear.disabled = pending || stale
    get('appearance-state').textContent = pending || stale ? '正在更新…' :
      error ? '背景暂时不可用' : enabled ? pausedReason('V01') || '已启用' : '已关闭 · 原版外观'
    get('appearance-info').textContent = error ||
      (enabled ? dark() ? '已保留本机图片。切回浅色模式后生效。' : current?.small ? '小图按原比例居中显示。关闭后保留已选图片。' : '正在使用本机图片。关闭后恢复原版，保留已选图片。'
        : available ? '当前使用原版外观。打开开关可恢复已选图片。'
          : hasImage ? '之前的背景无法读取，请更换或移除。'
            : '选择本机 JPG、PNG 或 WebP 后启用，仅在浅色模式下显示。')
    filterRevisions?.()
  }
  function release() {
    cancelDecode?.()
    resetLayers()
    if (!current) return
    document.adoptedStyleSheets = document.adoptedStyleSheets.filter(item => item !== current.sheet)
    document.documentElement.removeAttribute(attr)
    document.documentElement.removeAttribute('data-studio-width')
    URL.revokeObjectURL(current.url)
    current = null
    mark(false)
  }
  async function display(data, fresh) {
    const {previewUrl, bytes, width, height} = data
    const invalid = '本机背景无法显示，请更换图片。'
    if (data.kind !== 'image/jpeg' || typeof previewUrl !== 'string' || !previewUrl.startsWith(prefix) ||
        !Number.isInteger(bytes) || bytes <= 0 || bytes > 2816 * 1024 ||
        ![width,height].every(n => Number.isInteger(n) && n > 0 && n <= 3840)) throw Error(invalid)
    let raw
    try { raw = atob(previewUrl.slice(prefix.length)) }
    catch (_) { throw Error(invalid) }
    if (raw.length !== bytes) throw Error(invalid)
    const decoded = new Uint8Array(bytes)
    for (let i = 0; i < bytes; i++) decoded[i] = raw.charCodeAt(i)
    const url = URL.createObjectURL(new Blob([decoded], {type:'image/jpeg'}))
    let cancel, cancelled = false
    try {
      const image = new Image()
      const interrupted = new Promise(resolve => {
        cancel = () => {
          if (cancelled) return
          cancelled = true
          image.removeAttribute?.('src')
          URL.revokeObjectURL(url)
          resolve()
        }
      })
      cancelDecode = cancel
      image.src = url
      await Promise.race([image.decode(), interrupted])
      if (cancelled) return
      if (image.naturalWidth !== width || image.naturalHeight !== height) throw Error(invalid)
      if (!fresh() || document.hidden || dark()) return
      // 小图居中，以固有尺寸为上限；其他尺寸均按原比例覆盖，不固定成某一张图的长宽比。
      const small = Math.max(width,height) <= 1024
      const size = small ? 'min(' + width + 'px,100vw,' + (100*width/height).toFixed(5) + 'vh) auto' : 'cover'
      const sheet = new CSSStyleSheet()
      sheet.replaceSync(css.replaceAll('__ART__',url).replace('__SIZE__',size))
      const previous = current
      document.adoptedStyleSheets = [...document.adoptedStyleSheets.filter(item => item !== previous?.sheet), sheet]
      document.documentElement.setAttribute(attr, small ? 'small' : 'light')
      current = {sheet, url, small}
      if (previous) URL.revokeObjectURL(previous.url)
    } catch (_) {
      if (!cancelled) throw Error(invalid)
    } finally {
      if (cancelDecode === cancel) cancelDecode = null
      if (!cancelled && current?.url !== url) URL.revokeObjectURL(url)
    }
  }
  async function update(action) {
    if (!active || !css) return {}
    if (pending) throw Error('正在处理背景，请稍候。')
    const page = session, version = revision, beforeGlass=glassEpoch
    const fresh = () => active && page === session && version === revision
    let completed = false
    pending = true
    if (action === 'state') stale = false
    render()
    try {
      const data = await send(action)
      if (!fresh()) return {}
      if (data.cancelled) { completed = true; return {} }
      const enabled = data.enabled === true && data.available === true
      // 其他窗口的调节通知可能早于本次图片读取完成。旧读数不得覆盖已经保存的新值。
      if(beforeGlass===glassEpoch)readGlass(data)
      if (enabled && !document.hidden && !dark()) await display(data, fresh)
      else release()
      if (!fresh()) return {}
      state = {
        enabled, available:data.available === true, hasImage:data.hasImage === true || data.available === true,
        error:action === 'state' && !enabled ? data.notice : ''
      }
      completed = true
      if(enabled && dark()){
        const warning=data.notice?.includes('无法') ? data.notice : ''
        return {notice:pausedReason('V01')+warning}
      }
      return {notice:data.notice}
    } catch (error) {
      if (!fresh()) return {}
      throw error
    } finally {
      if (page === session) {
        pending = false
        if (stale || completed) sync()
        else render()
      }
    }
  }
  function sync() {
    if (!active) { render(); return }
    const plain = dark()
    if (plain) release()
    // 暗色和隐藏窗口不预载显示图。暗色下主动打开设置时才读取选图状态。
    const need = stale ? !plain || get('revision-V01') : !plain && state.enabled && !current
    if (!pending && !document.hidden && need) load()
    else render()
  }
  function changed() {
    if (!active) return
    // 本次启动的另一主框架已完成写入。迟到的旧回复、旧解码和错误都不能覆盖新状态。
    revision++
    stale = true
    release()
    sync()
  }
  function load() {
    const page = session, version = revision
    void update('state').catch(error => {
      if (!active || page !== session || version !== revision) return
      release()
      state = {...state, enabled:false, error:error.message}
      render()
    })
  }
  function start() {
    if (active || !css) return
    active = true
    stale = true
    sync()
  }
  function stop() {
    clearTimeout(saveTimer)
    version++
    dirty=false
    active = false
    session++
    pending = false
    stale = true
    release()
    render()
  }
  function locate() {
    const panel = get('appearance-settings')
    if (!active || !panel || panel.hidden) return
    const control = get('revision-V01')
    const scroll = panel.closest('.shell')
    if (scroll) scroll.scrollTop = 0
    const next = control?.disabled ? panel : control
    next?.focus({preventScroll:true})
  }
  return {start, stop, update, render:sync, sync, changed, locate, glassChanged, adjust, saveGlass, reconnect}
}
