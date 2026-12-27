// 仅在启动器创建的独立脚本环境中运行。无图或停用时不创建样式表、图片或对象地址。
({send, css, get, mark, dark}) => {
  const attr = 'data-codex-studio-glass'
  const prefix = 'data:image/jpeg;base64,'
  let current, active = false, pending = false, session = 0, watcher
  let state = {enabled:false, available:false, hasImage:false}
  const render = () => {
    mark(Boolean(current))
    const control = get('revision-V01')
    if (!control) return
    const {enabled, available, hasImage, error} = state
    control.checked = control.defaultChecked = enabled
    control.disabled = pending
    control.dataset.bind = JSON.stringify({
      call:'studio_appearance',
      args:{action:enabled ? 'disable' : available ? 'enable' : 'choose'}
    })
    const select = get('appearance-choose')
    select.textContent = hasImage ? '更换图片…' : '选择图片…'
    select.disabled = pending
    const clear = get('appearance-clear')
    clear.hidden = !hasImage
    clear.disabled = pending
    get('appearance-info').textContent = error ||
      (enabled ? dark() ? '浅色背景已开启。深色模式保持原版。' : '正在使用本机图片。关闭后恢复原版，保留已选图片。'
        : available ? '当前使用原版外观。打开开关可恢复已选图片。'
          : hasImage ? '之前的背景无法读取，请更换或移除。'
            : '选择本机 JPG、PNG 或 WebP 后启用，仅在浅色模式下显示。')
  }
  function release() {
    if (!current) return
    document.adoptedStyleSheets = document.adoptedStyleSheets.filter(item => item !== current.sheet)
    document.documentElement.removeAttribute(attr)
    URL.revokeObjectURL(current.url)
    current = null
    mark(false)
  }
  async function display(data, version) {
    const {previewUrl, bytes, width, height} = data
    const invalid = '本机背景无法显示，请更换图片。'
    if (data.kind !== 'image/jpeg' || typeof previewUrl !== 'string' || !previewUrl.startsWith(prefix) ||
        !Number.isInteger(bytes) || bytes <= 0 || bytes > 2816 * 1024 ||
        ![width,height].every(n => Number.isInteger(n) && n > 0 && n <= 3840)) throw Error(invalid)
    const raw = atob(previewUrl.slice(prefix.length))
    if (raw.length !== bytes) throw Error(invalid)
    const decoded = new Uint8Array(bytes)
    for (let i = 0; i < bytes; i++) decoded[i] = raw.charCodeAt(i)
    const url = URL.createObjectURL(new Blob([decoded], {type:'image/jpeg'}))
    try {
      const image = new Image()
      image.src = url
      await image.decode()
      if (image.naturalWidth !== width || image.naturalHeight !== height) throw Error(invalid)
      if (!active || version !== session || dark()) return
      // 小图居中，以固有尺寸为上限；其他尺寸均按原比例覆盖，不固定成某一张图的长宽比。
      const small = width < 1024 && height < 768
      const size = small ? 'min(' + width + 'px,100vw,' + (100*width/height).toFixed(5) + 'vh) auto' : 'cover'
      const sheet = new CSSStyleSheet()
      sheet.replaceSync(css.replace('__ART__',url).replace('__SIZE__',size))
      const previous = current
      document.adoptedStyleSheets = [...document.adoptedStyleSheets.filter(item => item !== previous?.sheet), sheet]
      document.documentElement.setAttribute(attr, small ? 'small' : 'light')
      current = {sheet, url}
      if (previous) URL.revokeObjectURL(previous.url)
    } catch (_) {
      throw Error(invalid)
    } finally {
      if (current?.url !== url) URL.revokeObjectURL(url)
    }
  }
  async function update(action) {
    if (!active || !css) return {}
    if (pending) throw Error('正在处理背景，请稍候。')
    const version = session
    pending = true
    render()
    try {
      const data = await send(action)
      if (!active || version !== session || data.cancelled) return {}
      const enabled = data.enabled === true && data.available === true
      if (enabled && !dark()) await display(data, version)
      else release()
      if (!active || version !== session) return {}
      state = {
        enabled, available:data.available === true, hasImage:data.hasImage === true || data.available === true,
        error:action === 'state' && !enabled ? data.notice : ''
      }
      return {notice:data.notice}
    } finally {
      if (version === session) { pending=false; render() }
    }
  }
  function sync() {
    if (dark()) { release(); render() }
    else if (state.enabled && !current && !pending) load()
  }
  function load() {
    void update('state').catch(error => {
      if (!active) return
      release()
      state = {...state, enabled:false, error:error.message}
      render()
    })
  }
  function start() {
    if (active || !css) return
    active = true
    watcher = new MutationObserver(sync)
    watcher.observe(document.documentElement,{attributes:true,attributeFilter:['class','style','data-theme']})
    load()
  }
  function stop() {
    active = false
    session++
    pending = false
    watcher?.disconnect()
    release()
  }
  return {start, stop, update, render}
}
