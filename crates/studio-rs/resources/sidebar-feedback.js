// 反馈区只使用自己的封闭控件。正文、临时诊断、查询码都不写进路由、通用页面参数或日志。
({get, request, ask, toast}) => {
  const by = id => get('feedback-'+id)
  const kinds = {style:'回答风格',performance:'卡顿或内存',usage:'用量',interface:'界面与安装',feature:'功能建议',other:'其他',bug:'问题报告'}
  const diagnosticLabels = {version:'版本信息',performance:'CPU 与内存',usage:'用量汇总'}
  const diagnostics = Object.keys(diagnosticLabels)
  const stages = {received:'已收到',reviewing:'审核中',working:'处理中',resolved:'已解决',open:'仍有问题',closed:'已关闭',pending:'待确认'}
  const original = () => ({kind:'other',body:''})
  function studio(data){
    if(data?.product!=='studio')throw Error('未能确认反馈属于 Codex Studio，请核对产品后重试。')
    return data
  }
  const validCode = code => typeof code==='string' && /^FB1-[A-Za-z0-9_-]{43}$/.test(code)
  const time = n => Number.isFinite(n) && n>0 ? new Date(n).toLocaleString('zh-CN',{hour12:false}) : ''
  let panel, view='edit', busy=false, stored=false, source=false
  let text=original(), checked=[], service, preview, receipt, receiptCode, saved, extent
  let previousDraft=false, initialHelp
  const live = here => Boolean(here && here===panel && here.isConnected && by('panel')===here)
  const set = (name, value) => { if (by(name)) by(name).textContent=value || '' }
  const hide = (name, value) => { if(by(name)) by(name).hidden=value }
  function inputHelp(){
    set('input-help',previousDraft?'这是之前未提交的草稿，未附带当前回答。诊断需重新勾选。':
      source?'来自回答菜单，未附带回答原文。你可以自行粘贴少量文字，预览时会在本机处理常见敏感信息。':initialHelp)
  }
  function note(message, danger=false) {
    const box=by('notice')
    if (!box) return
    box.hidden=!message
    box.classList.toggle('warning',danger)
    box.textContent=message || ''
    if (message && danger) box.focus()
  }
  function readForm(){
    if (!live(panel)) return
    text={kind:by('kind').value,body:by('body').value}
    checked=diagnostics.filter(key=>by(key).checked)
    if(previousDraft && !text.body.trim()){previousDraft=false;inputHelp()}
    set('count',Array.from(text.body).length+' / 4000')
  }
  function fillForm(){
    by('kind').value=Object.hasOwn(kinds,text.kind) ? text.kind : 'other'
    by('body').value=text.body
    for(const key of diagnostics) by(key).checked=checked.includes(key)
    readForm()
  }
  function controls(){
    if(!live(panel))return
    const connected=service?.configured===true
    const valid=Boolean(preview && !preview.blocked)
    for(const b of panel.querySelectorAll('[data-feedback]')){
      const name=b.dataset.feedback
      b.disabled=busy || (name==='send' && (!connected||!valid)) ||
        (['copy','export'].includes(name) && !valid) ||
        (['lookup','resolved','open'].includes(name) && !connected)
    }
    for(const input of panel.querySelectorAll('input,select,textarea'))input.disabled=busy
    hide('restore',!stored)
    hide('clear',!stored)
    hide('copy',!valid)
    hide('export',!valid)
    hide('send',!valid)
    set('service',!service ? '正在读取本机反馈设置…' :
      service.networkDisabled ? '反馈联网已关闭。可保存本机草稿、预览和导出，重新开启不会自动补发。' :
      connected ? '反馈中心：'+(service.serviceLabel||'Studio')+'。仅在你确认提交后发送反馈，保留 90 天。' :
      '未配置反馈服务。可保存本机草稿、复制或导出 Markdown。当前未发送，也不会自动补发。')
  }
  function resetReceipt(){
    receipt=receiptCode=undefined
    hide('receipt',true)
    for(const id of ['message','receipt-title','receipt-time','issue'])set(id,'')
  }
  function clearPreview(){
    extent?.disconnect()
    extent=preview=undefined
    for(const name of ['redaction','category','markdown','extra-label','extra-values'])set(name,'')
    hide('extra',true);hide('overflow',true)
  }
  function showPreview(data){
    if(!Object.hasOwn(kinds,data.kind) || typeof data.title!=='string' || !data.body || typeof data.body!=='string' ||
       typeof data.markdown!=='string' || !data.markdown)throw Error('未能生成完整预览。')
    clearPreview()
    // 只展示后端返回的脱敏副本。不把输入框原文、诊断原值或预览里的 Markdown 当作 HTML。
    let body=data.body
    if(checked.length) {
      const split=body.lastIndexOf('\n\n')
      const extra=body.slice(split+2)
      if(split<1 || extra.split('\n').length!==checked.length)throw Error('未能核对所选诊断，请返回修改后重新预览。')
      body=body.slice(0,split)
      set('extra-label','附在正文末尾：'+checked.map(key=>diagnosticLabels[key]).join('、'))
      set('extra-values',extra)
      hide('extra',false)
    }
    const title=data.title===body.split('\n',1)[0]?'正文首行同时作为标题':'标题：'+data.title
    set('category','类型：'+kinds[data.kind]+' · '+title)
    set('markdown',body)
    by('markdown').scrollTop=0
    preview=Object.freeze(data)
  }
  function watchPreview(){
    const body=by('markdown')
    const scroll=panel.closest('.shell')
    const header=scroll?.querySelector?.(':scope > header')
    const heading=by('preview-title')?.parentElement
    const extra=by('extra')
    let positioned=0, moved=false
    function measure(){
      if(!live(panel) || view!=='view' || body!==by('markdown'))return
      hide('overflow',body.scrollHeight<=body.clientHeight+1)
      if(!header || !heading || extra.hidden || moved)return
      // 只移动 Studio 内层滚动区。窄窗尽量让诊断值和返回按钮同屏；用户滚过后尊重当前位置。
      if(Math.abs(scroll.scrollTop-positioned)>1){moved=true;return}
      const needed=scroll.scrollTop+extra.getBoundingClientRect().bottom-scroll.getBoundingClientRect().bottom+8
      const limit=scroll.scrollTop+heading.getBoundingClientRect().top-header.getBoundingClientRect().bottom-8
      const target=Math.max(0,Math.min(needed,limit))
      if(Math.abs(target-scroll.scrollTop)>1)scroll.scrollTop=target
      positioned=scroll.scrollTop
    }
    measure()
    extent=new ResizeObserver(measure)
    extent.observe(body)
    if(header && !extra.hidden){extent.observe(scroll);extent.observe(extra)}
  }
  function switchPage(next){
    view=next
    for (const key of ['edit','view','lookup']) hide(key,key!==view)
    const lookup=view==='lookup'
    set('switch',lookup?'写反馈':'查询进度')
    by('switch').dataset.feedback=lookup?'edit':'lookup-page'
    if (next!=='view')clearPreview()
    if (!lookup) {
      by('code').value=''
      by('code').type='password'
      set('show-code','显示')
      resetReceipt()
    }
    if (view==='edit') fillForm()
    note('')
    controls()
    const scroll=panel.closest('.shell')
    if(scroll)scroll.scrollTop=0
    if(next==='view')watchPreview()
    const title=by(lookup?'query-title':view==='view'?'preview-title':'title')
    title?.focus({preventScroll:true})
  }
  function makeButton(title,action,id){
    const b=document.createElement('button')
    b.type='button';b.textContent=title;b.className=action==='forget'?'link':'btn'
    b.dataset.feedback=action
    // id 只关联本机凭条；查询码不放在 DOM 属性中。
    b.dataset.receipt=id
    return b
  }
  function receipts(items){
    const container=by('receipts')
    container.replaceChildren()
    for(const row of Array.isArray(items)?items:[]){
      if (!row || typeof row.id!=='string'||validCode(row.id) || row.id.length>100) continue
      const block=document.createElement('div'), label=document.createElement('span'), actions=document.createElement('div')
      block.className='row';label.className='muted';actions.className='line'
      const at=time(row.at)
      label.textContent=[stages[row.status]||'待确认',at && '本机保存于 '+at,row.id].filter(Boolean).join(' · ')
      actions.append(makeButton('填入查询码','reveal',row.id),makeButton('删除…','forget',row.id))
      block.append(label,actions);container.append(block)
    }
    hide('list-title',container.childElementCount===0)
  }
  function renderReceipt(data,code){
    if(!Object.hasOwn(stages,data.status) || !data.id || !validCode(code))throw Error('未取得完整的反馈进度。')
    receipt=data.id;receiptCode=code
    set('receipt-title','Codex Studio · '+stages[data.status]+' · '+data.id)
    const updated=time(data.updatedAt)
    set('receipt-time',updated && '进度更新于 '+updated)
    set('message',data.message || (data.status==='pending'?'尚未收到提交确认。请用查询码主动核对，不会自动补发。':'维护者暂未补充进展。'))
    const issue=typeof data.issueUrl==='string' && /^https:\/\/github\.com\/qazplm1208-tech\/codex-studio\/issues\/[1-9]\d*$/.test(data.issueUrl)?data.issueUrl:''
    set('issue',issue?'公开 Issue：'+issue:'')
    hide('issue',!issue)
    hide('receipt',false)
    for (const name of ['open','resolved']) {
      const b=panel.querySelector('[data-feedback="'+name+'"]')
      b.hidden=data.status==='pending' || data.status===name
    }
  }
  function showCode(code){
    if (!validCode(code))throw Error('本机没有完整查询码。')
    by('code').value=code
    by('code').type='password'
    set('show-code','显示')
  }
  function sealed(action){
    if (!preview || preview.blocked || !preview.digest)throw Error('请先生成并核对完整预览。')
    if (action==='send' && (!service?.configured || preview.configured!==true))throw Error('未配置反馈服务。这份反馈未发送。')
    const {kind,title,body,digest}=preview
    return {action,kind,title,body,digest,accept:true}
  }
  async function perform(button){
    const here=panel
    if (!live(here) || busy || button?.disabled)return
    const action=button?.dataset.feedback || 'status'
    const id=button?.dataset.receipt
    const call=async args=>{
      if (!live(here)) throw Error('反馈页已关闭。')
      // 锁住重复点击和向用户显示“正在提交”是两件事。只有确认后进入真实请求才提示忙碌。
      const progress=args.action==='send'?'正在提交反馈…':'正在处理，请稍候…'
      const timer=setTimeout(()=>{if(live(here))note(progress)},args.action==='send'?0:550)
      here.setAttribute('aria-busy','true')
      try {
        const data=await request(args)
        if (!live(here))throw Error('反馈页已关闭。')
        return data
      } finally {
        clearTimeout(timer)
        if(live(here)){
          here.setAttribute('aria-busy','false')
          if(by('notice').textContent===progress)note('')
        }
      }
    }
    const confirm=async details=>await ask(details) && live(here)
    const refresh=async()=>{
      const data=studio(await call({action:'status'}))
      service={configured:data.configured===true,serviceLabel:data.serviceLabel,networkDisabled:data.networkDisabled===true}
      stored=data.hasDraft===true
      receipts(data.receipts?.filter(row=>!row?.product || row.product==='studio'))
    }
    const updateList=async()=>{
      try{await refresh()}catch(_){if(live(here))toast('本地记录列表暂未刷新。')}
    }
    if (view==='edit')readForm()
    busy=true;controls();note('')
    try {
      switch(action) {
        case 'status':
          await refresh()
          note('')
          break
        case 'save': {
          if(!text.body.trim())throw Error('请先写一句反馈内容。')
          if(stored && !saved && !await confirm(['替换本机草稿？','你已有一份草稿。保存后会替换它，诊断项目不随草稿保存。','替换草稿']))return
          const data=await call({action,kind:text.kind,body:text.body})
          saved={...text};stored=true
          note(data.notice||'草稿已保存在本机，未发送。')
          break
        }
        case 'draft': {
          if(text.body.trim() && (!saved||text.body!==saved.body||text.kind!==saved.kind) &&
            !await confirm(['恢复本机草稿？','将替换当前编辑区的文字和类型，并取消诊断勾选。','恢复草稿']))return
          const data=await call({action})
          if(data.empty){stored=false;throw Error('没有可恢复的本机草稿。')}
          text={body:data.body||'',kind:data.kind||'other'}
          saved={...text};checked=[];previousDraft=true;inputHelp();fillForm()
          note('已恢复本机草稿，未发送。附加诊断需重新勾选。')
          break
        }
        case 'clear': {
          if(!await confirm(['删除本机草稿？','只删除本机保存的草稿。当前编辑区及已提交的反馈不变。','删除草稿']))return
          await call({action,accept:true})
          saved=undefined;stored=false
          note('已删除本机草稿。')
          break
        }
        case 'preview': {
          let body=text.body.trim()
          if(!body)throw Error('请先写一句反馈内容。')
          if(checked.length) {
            const extra=await call({action:'diagnostics',items:[...checked]})
            if(!extra.text)throw Error('未取得所选诊断信息，请重新预览。')
            body+='\n\n'+extra.text
          }
          if(Array.from(body).length>4000)throw Error('合并诊断后超过 4000 字，请缩短文字或取消部分诊断。')
          const result=studio(await call({action,kind:text.kind,body}))
          showPreview(result)
          service={configured:result.configured===true,serviceLabel:result.serviceLabel,networkDisabled:result.networkDisabled===true}
          set('redaction',result.notice || (result.body===body?'请核对下方完整内容。':'本机已隐藏部分敏感信息。需要调整时请返回修改。'))
          switchPage('view')
          if (result.blocked) note('这份内容仍含可能敏感的信息。请返回修改或仅保存本机草稿。',true)
          break
        }
        case 'edit':switchPage('edit');break
        case 'lookup-page':switchPage('lookup');break
        case 'copy': {
          sealed('copy')
          try { await navigator.clipboard.writeText(preview.markdown); if(live(here))note('已复制完整预览，未发送。') }
          catch(_){throw Error('剪贴板不可用，请手动选择并复制预览内容。')}
          break
        }
        case 'export': {
          const data=await call(sealed('export'))
          if(!data.cancelled && !data.exported)throw Error('尚未确认文件已导出。')
          note(data.notice||(data.exported?'已导出 Markdown，未发送。':'已取消导出。'))
          break
        }
        case 'send': {
          const record=sealed(action)
          if(!await confirm(['确认提交私有反馈？','将预览内容作为 Codex Studio 反馈发送至'+(service.serviceLabel||'反馈中心')+'。仅维护者可见，不会自动创建公开 Issue。','确认提交']))return
          const data=await call(record)
          if(data.sent!==true){
            if(data.pending===true){
              await updateList()
              if(live(here))note('尚未收到提交确认。请到“查询进度”查看本机保存的待确认凭码，系统不会自动补发。',true)
              return
            }
            throw Error(data.notice||'未收到提交确认。请保留草稿或导出，不会自动重试。')
          }
          studio(data)
          if(!data.id||!validCode(data.code))throw Error('服务已确认收件，但未取到完整查询码。请查看本机凭条。')
          text=original();checked=[];saved=undefined;fillForm()
          switchPage('lookup')
          showCode(data.code)
          renderReceipt({...data,status:data.status||'received'},data.code)
          await updateList()
          if(live(here))note(data.notice||'已提交私有反馈。请保存查询码，不要将它公开。')
          break
        }
        case 'show-code':
          by('code').type=by('code').type==='password'?'text':'password'
          set('show-code',by('code').type==='password'?'显示':'隐藏')
          break
        case 'reveal': {
          const data=await call({action,id})
          if(data.id!==id)throw Error('查询凭条已变化，请刷新后重试。')
          resetReceipt();showCode(data.code)
          note('已填入本机查询码。点击“查询进度”后才会联网。')
          break
        }
        case 'forget': {
          if(!await confirm(['删除本机查询码？','这只移除本机凭条，不删除服务端反馈。未另行保存时将无法凭码查询。','删除查询码']))return
          const data=await call({action,id,accept:true})
          if(!data.forgotten||data.id!==id)throw Error('未确认凭条已删除，请刷新后查看。')
          resetReceipt();by('code').value=''
          await updateList()
          if(live(here))note('本机查询码已移除。')
          break
        }
        case 'lookup': {
          const code=by('code').value.trim()
          if(!service?.configured)throw Error('未配置反馈服务，无法在线查询。')
          if(!validCode(code))throw Error('请输入以 FB1- 开头的完整查询码。')
          resetReceipt()
          renderReceipt(studio(await call({action,code})),code)
          note('')
          break
        }
        case 'copy-code':
          if(!receiptCode||by('code').value.trim()!==receiptCode)throw Error('请先查询这条反馈。')
          try{await navigator.clipboard.writeText(receiptCode);if(live(here))note('已复制查询码。')}
          catch(_){throw Error('剪贴板不可用，请手动选择查询码。')}
          break
        case 'open':
        case 'resolved': {
          if(!service?.configured || !receipt || !receiptCode || by('code').value.trim()!==receiptCode)throw Error('请先查询这条反馈。')
          const done=action==='resolved'
          if(!await confirm([done?'确认已经解决？':'确认仍有问题？','维护者会看到本次处理结果。',done?'已解决':'仍有问题']))return
          const data=studio(await call({action:'result',code:receiptCode,result:action,accept:true}))
          if(data.id!==receipt)throw Error('进度记录已变化，请重新查询。')
          renderReceipt(data,receiptCode)
          await updateList()
          if(live(here))note('处理结果已更新。')
          break
        }
      }
    } catch (error) {
      if(live(here)){
        if(action==='status')service={configured:false}
        note(error.message||'反馈操作未完成。',true)
      }
    } finally {
      if(live(here)){
        busy=false;panel.setAttribute('aria-busy','false');controls()
      }
    }
  }
  function input(node){
    if(!live(panel)||busy)return
    if(node===by('code'))resetReceipt()
    if(view==='edit') readForm()
    note('')
  }
  function mount(fromAnswer){
    panel=by('panel')
    if(!live(panel))return
    initialHelp??=by('input-help').textContent
    busy=false;source=fromAnswer
    if(source && !text.body)text.kind='style'
    inputHelp()
    switchPage('edit')
    void perform()
  }
  function detach(clear=false,leftPage=true){
    extent?.disconnect()
    extent=undefined
    panel=undefined;busy=false;preview=receiptCode=receipt=undefined;service=undefined
    // 诊断授权只属于这一轮编辑。仅重绘、取消确认或返回修改时继续保留。
    if(clear || leftPage){
      checked=[]
      previousDraft=!clear && Boolean(text.body.trim())
      if(!previousDraft)text=original()
    }
    if(clear){stored=false;saved=undefined}
  }
  function back(){
    if(!live(panel)||view==='edit'||busy)return false
    switchPage('edit')
    return true
  }
  return {mount, detach, input, perform, back, busy:()=>busy}
}
