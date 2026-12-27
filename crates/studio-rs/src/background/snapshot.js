// 仅在本次独立 Edge 的隔离脚本环境里执行。模型提供的是结构化参数，不能指定脚本、选择器或进程。
function studioPage(args) {
  const text = (s, n = 180) => String(s || '').replace(/\s+/g, ' ').trim().slice(0, n)
  const fail = error => ({error})
  if (!['http:', 'https:'].includes(location.protocol)) return fail('只支持 HTTP(S) 文档。')
  if (!document.body || document.readyState === 'loading') return {pending: true}
  const protectedArea = /password|passwd|one.time|verification.code|security.code|cvv|credit.card|payment|otp\b|secret.key|access.token|api.key|验证码|口令|密码|支付|银行卡|登录凭证|密钥/i
  const sensitive = e => e.matches('input[type=password],input[type=file],input[type=hidden],[autocomplete*=password i],[autocomplete^=cc-],[autocomplete=one-time-code]')
    || protectedArea.test([e.id,e.getAttribute('name'),e.getAttribute('autocomplete'),e.placeholder,e.getAttribute('aria-label')].join(' '))
  const visible = el => {
    const r = el.getBoundingClientRect()
    if (r.width < 1 || r.height < 1 || r.bottom <= 0 || r.right <= 0 || r.left >= innerWidth || r.top >= innerHeight) return false
    const s = getComputedStyle(el)
    return s.display !== 'none' && s.visibility === 'visible' && s.opacity !== '0'
  }
  const selectors = 'button,a[href],input,textarea,select,summary,[role=button],[role=checkbox],[role=radio],[role=tab],[role=link],[aria-expanded]'
  const state = globalThis.__studioState ||= {seq:0,ids:new WeakMap(),fields:new WeakMap(),tag:crypto.getRandomValues(new Uint32Array(2)).join('-')}
  const role = el => text(el.getAttribute('role'),40) || (el.tagName==='INPUT' ? el.type : el.localName)
  const label = el => text(el.getAttribute('aria-label') || el.labels?.[0]?.innerText || el.placeholder ||
    (el.tagName==='SELECT'?'':el.innerText) || el.title || el.name || el.id)
  const forbidden = /^(?:delete|remove account|purchase|pay now|confirm transfer|sign in|log in|authorize|allow access|pay|buy|删除|支付|付款|转账|购买|下单|注销|登录|授权|允许访问)(\s|$)/i
  const controls = []
  let truncated = false, blocked = !!document.querySelector('iframe,frame,object,embed,input[type=password],input[type=file],input[autocomplete^=cc-],input[autocomplete=one-time-code]')
  const nodes = document.querySelectorAll(selectors)
  if (nodes.length>4000) truncated=true
  for (let i=0;i<Math.min(nodes.length,4000);i++) {
    const el = nodes[i]
    if (!visible(el)) continue
    if (sensitive(el) || protectedArea.test(label(el))) {blocked = true;continue}
    if (controls.length>=96) {truncated=true;break}
    if (!state.ids.has(el)) state.ids.set(el,'w'+(++state.seq))
    const item = {id:state.ids.get(el),role:role(el),label:label(el)}
    if (el.matches(':disabled,[aria-disabled=true],[readonly],[inert]') || el.closest('[inert]') || forbidden.test(item.label)) item.disabled=true
    if (el.matches('a[href]')) {
      try {
        const u = new URL(el.href,location.href)
        if (!['http:','https:'].includes(u.protocol)||u.username||u.password||el.hasAttribute('download')) item.disabled=true
        else {
          item.destination=u.origin+u.pathname.slice(0,120)
          const prior=state.fields.get(el)
          if(!prior||prior.raw!==u.href)state.fields.set(el,{raw:u.href,version:(prior?.version||0)+1})
          item.linkVersion=state.fields.get(el).version
        }
      } catch { item.disabled=true }
    }
    if(el.matches('input[type=checkbox],input[type=radio]'))item.checked=!!el.checked
    else if(el.hasAttribute('aria-checked'))item.checked=text(el.getAttribute('aria-checked'),8)
    if(el.hasAttribute('aria-expanded'))item.expanded=text(el.getAttribute('aria-expanded'),8)
    if(el.matches('select')){item.options=Array.from(el.options).slice(0,20).map(o=>text(o.label,60));item.selected=text(el.selectedOptions[0]?.label,80)}
    if(el.matches('textarea,input') && ['textarea','text','search','email','number','url','tel'].includes(el.type)){
      item.length=el.value.length
      if(item.length>8192)item.disabled=true
      else {
        const prior=state.fields.get(el)
        if(!prior||prior.raw!==el.value)state.fields.set(el,{raw:el.value,version:(prior?.version||0)+1})
        item.version=state.fields.get(el).version
      }
    }
    controls.push([el,item])
  }
  if (args.action==='inspect') {
    const lines=[]
    let size=0
    const tree=document.createTreeWalker(document.body,NodeFilter.SHOW_TEXT)
    for (let i=0;tree.nextNode();i++) {
      if(i>7000 || size>=7600 || lines.length>=100){truncated=true;break}
      const node=tree.currentNode,el=node.parentElement
      if(!el||el.closest('script,style,noscript,option,input,textarea,template,[aria-hidden=true],[hidden]'))continue
      const value=text(node.nodeValue,250)
      if(!value||protectedArea.test(value)||!visible(el)||lines[lines.length-1]===value)continue
      lines.push(value);size+=value.length
    }
    return {doc:state.tag,origin:location.origin,title:text(document.title,140),lines,controls:controls.map(v=>v[1]),
      scroll:Math.round(scrollY),height:document.documentElement.scrollHeight,blocked,truncated}
  }
  if(args.doc!==state.tag)return fail('目标文档已切换，未执行操作。')
  if(args.action==='scroll'){
    window.scrollBy({top:Number(args.value),behavior:'instant'})
    return {done:true}
  }
  const pair=controls.find(v=>v[1].id===args.id)
  if(!pair || args.doc!==state.tag)return fail('窗口或控件已变化，请重新读取。')
  const [el,item]=pair
  if(item.disabled || el.ownerDocument!==document || !el.isConnected || label(el)!==args.label || role(el)!==args.role || (item.destination||'')!==(args.destination||'') || (item.linkVersion||0)!==(args.linkVersion||0) || (item.version||0)!==(args.version||0))
    return fail('控件身份变化或不可用，请重新读取。')
  const area=el.getBoundingClientRect()
  if(args.action==='clip'){
    const left=Math.max(0,area.left-16),top=Math.max(0,area.top-16)
    return {x:left+scrollX,y:top+scrollY,width:Math.min(innerWidth,area.right+16)-left,
      height:Math.min(innerHeight,area.bottom+16)-top,scale:1}
  }
  const point=document.elementFromPoint((Math.max(0,area.left)+Math.min(innerWidth,area.right))/2,
    (Math.max(0,area.top)+Math.min(innerHeight,area.bottom))/2)
  if(!point||!el.contains(point))return fail('目标被遮挡，请刷新或调整页面。')
  if(el.closest('form')?.querySelector('input[type=password],input[type=file],input[autocomplete^=cc-],input[autocomplete=one-time-code]'))return fail('登录、支付和文件选择需要用户接管。')
  if(args.action==='click') {
    const form=el.form
    if(form){
      const u=new URL(el.hasAttribute('formaction')?el.formAction:form.action,location.href)
      const target=el.formTarget||form.target
      if(!['http:','https:'].includes(u.protocol)||u.username||u.password||(target&&target!=='_self'))return fail('不支持此表单的跳转方式。')
    }
    if(el.closest('a[target]')&&el.closest('a[target]').target!=='_self')return fail('请用 open 显式打开新页面，不切换到其他窗口。')
    if(el.matches('input[type=image],input[type=button],input[type=submit],input[type=reset],button,a[href],summary,[role=button],[role=tab],[role=link]'))el.click()
    else return fail('请按控件类型使用 fill、select 或 check。')
  } else if(args.action==='check'){
    if(!el.matches('input[type=checkbox],input[type=radio],[role=checkbox],[role=radio]'))return fail('目标不是可勾选控件。')
    if(!['true','false'].includes(String(item.checked)))return fail('无法确认当前勾选状态。')
    const want=args.value==='true'
    if(String(item.checked)!==String(want))el.click()
  } else if(args.action==='fill'){
    if(!el.matches('input,textarea')||!['text','search','textarea','email','number','url','tel'].includes(el.type)||sensitive(el))return fail('不支持此输入类型。')
    const proto=el.tagName==='TEXTAREA'?HTMLTextAreaElement.prototype:HTMLInputElement.prototype
    Object.getOwnPropertyDescriptor(proto,'value').set.call(el,args.value)
    el.dispatchEvent(new Event('input',{bubbles:true}));el.dispatchEvent(new Event('change',{bubbles:true}))
    if(el.value!==args.value)return fail('页面没有接受完整内容，请核对状态。')
  } else if(args.action==='select'){
    if(!el.matches('select'))return fail('目标不是下拉列表。')
    const opts=Array.from(el.options).filter(o=>!o.disabled&&(o.label===args.value||o.value===args.value))
    if(opts.length!==1)return fail('未找到唯一的选项。')
    el.value=opts[0].value
    el.dispatchEvent(new Event('input',{bubbles:true}));el.dispatchEvent(new Event('change',{bubbles:true}))
  } else if(args.action==='expand'){
    if(!el.hasAttribute('aria-expanded'))return fail('控件不支持展开或收起。')
    if(item.expanded!==args.value)el.click()
  } else return fail('页面不接受该操作。')
  return {done:true}
}
