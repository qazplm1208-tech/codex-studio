// 仅在启动器创建的独立脚本环境中运行。无图或停用时不创建样式表、图片或对象地址。
({send, css, get, mark, dark}) => {
  const attr = 'data-codex-studio-glass'
  const prefix = 'data:image/jpeg;base64,'
  let current, active = false, pending = false, session = 0, watcher, cancelDecode
  let revision = 0, stale = true
  let state = {enabled:false, available:false, hasImage:false}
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
    const control = get('revision-V01')
    if (!control) return
    get('appearance-settings').hidden = !active
    get('appearance-summary').hidden = !active
    if (!active) return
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
      error ? '背景暂时不可用' : enabled ? dark() ? '已启用 · 当前为原版深色' : '已启用' : '已关闭 · 原版外观'
    get('appearance-info').textContent = error ||
      (enabled ? dark() ? '浅色背景已开启。深色模式保持原版。' : '正在使用本机图片。关闭后恢复原版，保留已选图片。'
        : available ? '当前使用原版外观。打开开关可恢复已选图片。'
          : hasImage ? '之前的背景无法读取，请更换或移除。'
            : '选择本机 JPG、PNG 或 WebP 后启用，仅在浅色模式下显示。')
  }
  function release() {
    cancelDecode?.()
    if (!current) return
    document.adoptedStyleSheets = document.adoptedStyleSheets.filter(item => item !== current.sheet)
    document.documentElement.removeAttribute(attr)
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
      sheet.replaceSync(css.replace('__ART__',url).replace('__SIZE__',size))
      const previous = current
      document.adoptedStyleSheets = [...document.adoptedStyleSheets.filter(item => item !== previous?.sheet), sheet]
      document.documentElement.setAttribute(attr, small ? 'small' : 'light')
      current = {sheet, url}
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
    const page = session, version = revision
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
      if (enabled && !document.hidden && !dark()) await display(data, fresh)
      else release()
      if (!fresh()) return {}
      state = {
        enabled, available:data.available === true, hasImage:data.hasImage === true || data.available === true,
        error:action === 'state' && !enabled ? data.notice : ''
      }
      completed = true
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
  return {start, stop, update, render:sync, sync, changed, locate}
}
