// 封闭表单的离线单元测试。只使用内存响应，不打开选择框、不访问剪贴板和网络。
'use strict'
const test=require('node:test')
const assert=require('node:assert/strict')
const fs=require('node:fs')
const path=require('node:path')
const vm=require('node:vm')
const resources=path.join(__dirname,'../crates/studio-rs/resources')
const source=fs.readFileSync(path.join(resources,'sidebar-feedback.js'),'utf8')
const controller=new vm.Script('('+source+'\n)')
const code='FB1-'+'X'.repeat(43)
const idle=()=>new Promise(resolve=>setImmediate(resolve))
const plain=x=>JSON.parse(JSON.stringify(x))
const emptyReviews=enabled=>({enabled,days:30,calls:0,failed:0,slow:0,rated:0,low:0,average:null,items:[]})
function withReviews(enabled=true){
  return {enabled,days:30,calls:14,failed:3,slow:6,rated:4,low:2,average:2.75,items:[
    {tool:'studio_read',label:'工作区阅读',calls:9,failed:1,slow:4,rated:4,low:2,average:2.75,
      issueCount:2,suggestionCount:1,issue:'内容不完整',suggestion:'补足上下文'},
    {tool:'exec_command',label:'终端',calls:5,failed:2,slow:2,rated:0,low:0,average:null,
      issueCount:0,suggestionCount:0,issue:'',suggestion:''}
  ]}
}

function form({connected=true,blocked=false,pending=false}={}){
  const nodes=new Map(),calls=[],timers=new Set()
  function item(){
    return {
      dataset:{},value:'',textContent:'',disabled:false,checked:false,hidden:false,children:[],isConnected:true,
      classList:{toggle(){}},focus(){},setAttribute(name,val){this[name]=val},
      append(...children){this.children.push(...children)},replaceChildren(){this.children=[]},
      get childElementCount(){return this.children.length}
    }
  }
  const get=id=>{
    if(!nodes.has(id))nodes.set(id,item())
    return nodes.get(id)
  }
  const field=id=>get('feedback-'+id)
  const buttons={}
  for(const [action,id] of Object.entries({
    'lookup-page':'switch',save:'save',draft:'restore',clear:'clear',preview:'preview',edit:'edit',
    copy:'copy',export:'export',send:'send','show-code':'show-code',lookup:'query',resolved:'resolved',
    open:'open','copy-code':'copy-code','review-page':'review-page',reviews:'refresh-reviews',
    reviewToggle:'review-toggle',reviewDraft:'review-draft',clearReviews:'review-clear'
  })){
    const control=field(id)
    control.dataset.feedback=action
    buttons[action]=control
  }
  const panel=field('panel')
  panel.closest=()=>({scrollTop:0})
  panel.querySelectorAll=q=>q==='[data-feedback]'?Object.values(buttons):[]
  panel.querySelector=q=>buttons[q.match(/"([^"]+)"/)[1]]
  const mock={confirm:async()=>true,product:'studio',copies:[],reviews:emptyReviews(false),
    letter:{kind:'feature',title:'合成工具评价',body:'工具调用与评分的独立汇总。'}}
  const requests=async input=>{
    calls.push(plain(input))
    switch(input.action){
      case 'status':return {product:mock.product,enabled:true,configured:connected,networkDisabled:!connected,serviceLabel:'本机演练',hasDraft:false,receipts:[],...mock.status}
      case 'reviews':return mock.reviews
      case 'reviewToggle':return mock.reviews={...mock.reviews,enabled:input.enabled}
      case 'reviewDraft':return mock.letter
      case 'clearReviews':return mock.reviews=emptyReviews(mock.reviews.enabled)
      case 'draft':return {kind:'style',body:'演练草稿'}
      case 'diagnostics':return {text:'版本：本机演练'}
      case 'preview':return {product:mock.product,configured:connected,networkDisabled:!connected,serviceLabel:'本机演练',kind:input.kind,title:'已脱敏标题',body:'已脱敏正文',digest:'已核对',markdown:'合成预览',blocked,...mock.preview}
      case 'save':return {saved:true,notice:'本机草稿已保存。'}
      case 'export':return {exported:true}
      case 'send':return pending ? {sent:false,pending:true} : {product:mock.product,sent:true,id:'CS-synthetic',code,status:'received'}
      case 'lookup':return {product:mock.product,id:'CS-synthetic',status:'working',message:'正在处理。',updatedAt:2_000_000}
      case 'result':return {product:mock.product,id:'CS-synthetic',status:input.result}
      default:throw Error('未声明的测试动作。')
    }
  }
  const control=controller.runInNewContext({
    navigator:{clipboard:{writeText:async s=>mock.copies.push(s)}},
    document:{createElement:item},setTimeout(fn){timers.add(fn);return fn},clearTimeout(fn){timers.delete(fn)},
    ResizeObserver:class{constructor(handler){mock.resize=handler}observe(){}disconnect(){mock.resize=null}}
  })({get,request:requests,ask:(...args)=>mock.confirm(...args),toast(){}})
  return {field,control,calls,buttons,mock,timers,press:key=>control.perform(buttons[key])}
}
async function prepare(opt={}){
  const f=form(opt)
  f.control.mount(false);await idle()
  f.field('body').value='这是一句手工输入的测试内容。'
  f.control.input(f.field('body'))
  return f
}
test('默认仅本机状态与文字，只有主动勾选才按项读取一次诊断',async()=>{
  const f=await prepare()
  await f.press('preview')
  assert.deepEqual(f.calls.map(x=>x.action),['status','preview'])
  await f.press('edit')
  f.field('version').checked=true
  f.mock.preview={body:'已脱敏正文\n\n版本：本机演练'}
  f.control.input(f.field('version'))
  await f.press('preview')
  assert.deepEqual(f.calls[2],{action:'diagnostics',items:['version']})
  assert.equal(f.calls[3].body,'这是一句手工输入的测试内容。\n\n版本：本机演练')
  await f.press('export')
  assert.deepEqual(f.calls[4],{action:'export',kind:'other',title:'已脱敏标题',body:'已脱敏正文\n\n版本：本机演练',digest:'已核对',accept:true})
  assert.equal(f.calls.filter(v=>v.action==='diagnostics').length,1)
})
test('诊断数值单独可见，预览不重复首行；只用已脱敏字段，提交与预览逐字一致',async()=>{
  const f=await prepare()
  f.field('version').checked=true
  f.field('markdown').scrollHeight=360;f.field('markdown').clientHeight=120
  f.mock.preview={title:'隐藏后的信息',body:'隐藏后的信息\n第二行\n\n版本：已脱敏显示值'}
  await f.press('preview')
  assert.equal(f.field('extra').hidden,false)
  assert.equal(f.field('extra-values').textContent,'版本：已脱敏显示值')
  assert.match(f.field('extra-label').textContent,/版本信息/)
  assert.doesNotMatch(f.field('category').textContent,/隐藏后的信息/)
  assert.match(f.field('category').textContent,/首行/)
  assert.equal(f.field('markdown').textContent,'隐藏后的信息\n第二行')
  assert.equal(f.field('overflow').hidden,false)
  await f.press('send')
  assert.equal(f.calls.find(x=>x.action==='send').body,f.mock.preview.body)
  assert.equal(f.field('extra-values').textContent,'')
  assert.equal(f.field('markdown').textContent,'')
})
test('等待确认不是正在发送，重复点击只能确认一次，取消后可继续修改',async()=>{
  const f=await prepare()
  await f.press('preview')
  let finish, confirms=0
  f.mock.confirm=()=>new Promise(r=>{finish=r;confirms++})
  const attempt=f.press('send')
  await idle()
  await f.press('send')
  assert.equal(confirms,1)
  assert.equal(f.timers.size,0)
  assert.notEqual(f.field('panel')['aria-busy'],'true')
  assert.ok(f.field('notice').hidden)
  finish(false);await attempt
  assert.equal(f.calls.filter(v=>v.action==='send').length,0)
  await f.press('edit')
  assert.match(f.field('body').value,/手工输入/)
})
test('窄窗只滚 Studio 到刚好看清诊断值，保留返回按钮，用户滚动后不再强制定位',async()=>{
  const f=await prepare()
  const header={getBoundingClientRect:()=>({bottom:130})}
  const shell={scrollTop:0,bottom:600,getBoundingClientRect(){return {bottom:this.bottom}},querySelector:()=>header}
  f.field('panel').closest=()=>shell
  f.field('preview-title').parentElement={getBoundingClientRect:()=>({top:320-shell.scrollTop})}
  f.field('extra').getBoundingClientRect=()=>({bottom:720-shell.scrollTop})
  await f.press('preview')
  assert.equal(shell.scrollTop,0)
  await f.press('edit')
  f.mock.preview={body:'一句话\n\n版本：本机演练'}
  f.field('version').checked=true
  await f.press('preview')
  assert.equal(shell.scrollTop,128)
  shell.bottom=430;f.mock.resize()
  assert.equal(shell.scrollTop,182)
  shell.bottom=810;f.mock.resize()
  assert.equal(shell.scrollTop,0)
  shell.scrollTop=54;shell.bottom=600;f.mock.resize()
  assert.equal(shell.scrollTop,54)
  await f.press('edit')
  assert.equal(f.mock.resize,null)
})
test('本机凭条时间与服务进度时间分别标注，手动恢复不重新勾选诊断',async()=>{
  const f=form()
  f.mock.status={hasDraft:true,receipts:[{id:'CS-synthetic',at:1_000_000,status:'working'}]}
  f.control.mount(false);await idle()
  assert.match(f.field('receipts').children[0].children[0].textContent,/本机保存于/)
  f.field('version').checked=true
  await f.press('draft')
  assert.equal(f.field('version').checked,false)
  assert.match(f.field('notice').textContent,/附加诊断需重新勾选/)
  await f.press('lookup-page')
  f.field('code').value=code
  await f.press('lookup')
  assert.match(f.field('receipt-time').textContent,/进度更新于/)
  assert.deepEqual(f.calls.map(c=>c.action),['status','draft','lookup'])
})
test('成功提交严格使用预览后的内容，凭码默认掩码，查询和结果更新各自显式触发',async()=>{
  const f=await prepare()
  await f.press('preview');await f.press('send')
  assert.deepEqual(f.calls.find(v=>v.action==='send'),{action:'send',kind:'other',title:'已脱敏标题',body:'已脱敏正文',digest:'已核对',accept:true})
  assert.equal(f.field('code').type,'password')
  assert.equal(f.calls.filter(v=>v.action==='lookup').length,0)
  await f.press('lookup')
  assert.match(f.field('message').textContent,/正在处理/)
  f.mock.confirm=async()=>false
  await f.press('resolved')
  assert.equal(f.calls.filter(v=>v.action==='result').length,0)
  f.mock.confirm=async()=>true
  await f.press('resolved')
  assert.equal(f.calls.filter(v=>v.action==='result').length,1)
})
test('N01 关闭时保留草稿和导出，不发送、不查询；没有收件确认时不报成功',async()=>{
  const f=await prepare({connected:false})
  await f.press('save');await f.press('preview')
  assert.match(f.field('service').textContent,/反馈联网已关闭/)
  await f.press('send');await f.press('export');await f.press('lookup-page');await f.press('lookup')
  assert.deepEqual(f.calls.map(v=>v.action),['status','save','preview','export'])
  const g=await prepare({pending:true})
  await g.press('preview');await g.press('send')
  assert.match(g.field('notice').textContent,/尚未收到提交确认/)
  assert.equal(g.calls.filter(v=>v.action==='send').length,1)
  assert.equal(g.calls.filter(v=>v.action==='lookup').length,0)
})
test('共享反馈站中，原生页面不指定产品，只接受 Studio 凭条和预览',async()=>{
  const f=await prepare()
  f.mock.product='switch'
  await f.press('preview')
  assert.match(f.field('notice').textContent,/核对产品/)
  assert.equal(f.field('markdown').textContent,'')
  f.mock.product='studio'
  await f.press('preview');await f.press('send')
  assert.match(f.field('receipt-title').textContent,/Codex Studio/)
  f.mock.product='switch'
  await f.press('lookup')
  assert.equal(f.field('receipt').hidden,true)
  assert.equal(f.field('message').textContent,'')
  assert.match(f.field('notice').textContent,/核对产品/)
  assert.ok(f.calls.every(action=>!Object.hasOwn(action,'product')))
})
test('被本机拦下的内容不可导出、复制或发送；回答入口不会代读回答',async()=>{
  const f=await prepare({blocked:true})
  await f.press('preview')
  assert.equal(f.buttons.copy.disabled,true)
  assert.equal(f.buttons.export.disabled,true)
  assert.equal(f.buttons.send.disabled,true)
  f.control.detach(true);f.control.mount(true);await idle()
  assert.equal(f.field('kind').value,'style')
  assert.equal(f.field('body').value,'')
  assert.match(f.field('input-help').textContent,/未附带回答原文/)
  assert.doesNotMatch(source,/clipboard\.read|localStorage|sessionStorage|document\.querySelector|fetch\(|XMLHttpRequest|window\.open/)
})
test('离开后从任一反馈入口重进，旧稿保留正文和类别，不沿用诊断或旧回答',async()=>{
  for(const fromAnswer of [false,true]){
    const f=await prepare()
    f.field('kind').value='performance'
    f.field('body').value='这是第一次手填的合成问题。'
    f.field('performance').checked=f.field('usage').checked=true
    f.control.input(f.field('usage'))
    f.control.detach()
    f.control.mount(fromAnswer);await idle()
    assert.equal(f.field('body').value,'这是第一次手填的合成问题。')
    assert.equal(f.field('kind').value,'performance')
    for(const id of ['version','performance','usage'])assert.equal(f.field(id).checked,false)
    assert.equal(f.field('input-help').textContent,'这是之前未提交的草稿，未附带当前回答。诊断需重新勾选。')
    await f.press('preview')
    assert.equal(f.calls.filter(v=>v.action==='diagnostics').length,0)
    assert.equal(f.calls.at(-1).body,'这是第一次手填的合成问题。')
    await f.press('edit')
    f.field('body').value=''
    f.control.input(f.field('body'))
    assert.doesNotMatch(f.field('input-help').textContent,/之前未提交/)
    f.control.detach()
    f.control.mount(true);await idle()
    assert.equal(f.field('kind').value,'style')
    assert.match(f.field('input-help').textContent,/未附带回答原文/)
  }
})
test('同一次编辑内取消确认、返回修改或刷新表单，不丢失当次诊断选择',async()=>{
  const f=await prepare()
  f.field('version').checked=true
  f.control.input(f.field('version'))
  f.mock.preview={body:'合成内容\n\n版本：本机演练'}
  await f.press('preview')
  f.mock.confirm=async()=>false
  await f.press('send')
  assert.equal(f.control.back(),true)
  assert.equal(f.field('version').checked,true)
  f.control.detach(false,false);f.control.mount(false);await idle()
  assert.equal(f.field('version').checked,true)
  await f.press('preview');await f.press('edit')
  assert.equal(f.field('version').checked,true)
  assert.equal(f.calls.filter(v=>v.action==='diagnostics').length,2)
  f.control.detach(true);f.control.mount(false);await idle()
  assert.equal(f.field('version').checked,false)
  assert.equal(f.field('body').value,'')
})

test('B29 普通入口不读取评价；空样本不能生成报告，开启须确认，停用不删除已有统计',async()=>{
  const f=await prepare()
  assert.deepEqual(f.calls,[{action:'status'}])
  await f.press('review-page')
  assert.deepEqual(f.calls.at(-1),{action:'reviews'})
  assert.match(f.field('review-state').textContent,/B29 已关闭/)
  assert.equal(f.field('editor').hidden,true)
  assert.equal(f.field('review-detail').hidden,true)
  assert.ok(f.buttons.reviewDraft.disabled)
  await f.press('reviewDraft')
  const dialogs=[]
  f.mock.confirm=async details=>{dialogs.push(details);return false}
  await f.press('reviewToggle')
  assert.match(dialogs[0][1],/下个任务.*本机.*工具调用.*不会自动提交/)
  assert.deepEqual(f.calls.map(c=>c.action),['status','reviews'])
  f.mock.confirm=async()=>true
  await f.press('reviewToggle')
  assert.deepEqual(f.calls.at(-1),{action:'reviewToggle',enabled:true})
  f.mock.reviews=withReviews()
  await f.press('reviews')
  await f.press('reviewToggle')
  assert.deepEqual(f.calls.at(-1),{action:'reviewToggle',enabled:false})
  assert.equal(f.field('review-rows').childElementCount,2)
  assert.equal(f.buttons.reviewDraft.disabled,false)
  assert.equal(f.calls.some(v=>['send','lookup','save','clearReviews'].includes(v.action)),false)
})

test('B29 真实用量与主观分数分开，未评价不作零分，给出首个有样本支撑的改进方向',async()=>{
  const f=await prepare()
  f.mock.reviews=withReviews()
  await f.press('review-page')
  assert.match(f.field('review-measured').textContent,/14 次.*失败 3 次.*≥5 秒 6 次/)
  assert.match(f.field('review-rated').textContent,/4 条.*均分 2.75.*低分.*2 条/)
  assert.match(f.field('review-priority').textContent,/工作区阅读.*4 条.*2 条低分.*内容不完整.*2 条，其中 1 条建议.*补足上下文/)
  const [first,second]=f.field('review-rows').children
  assert.equal(first.children[1].textContent,'9 次')
  assert.match(first.children[2].children[0].textContent,/均分 2.75 · 低分 2/)
  assert.equal(second.children[2].textContent,'未评价')
  assert.equal(second.children[2].childElementCount,0)
  const row=f.mock.reviews.items[1]
  f.mock.reviews={...emptyReviews(true),calls:5,failed:2,slow:2,items:[row]}
  await f.press('reviews')
  assert.match(f.field('review-priority').textContent,/终端.*失败 2 次/)
  assert.match(f.field('review-rated').textContent,/0 条，暂无评分/)
  f.mock.reviews={...f.mock.reviews,failed:0,items:[{...row,failed:0}]}
  await f.press('reviews')
  assert.match(f.field('review-priority').textContent,/终端.*2 次达到 5 秒/)
  f.mock.reviews={...f.mock.reviews,slow:0,items:[{...row,failed:0,slow:0}]}
  await f.press('reviews')
  assert.equal(f.field('review-priority').hidden,true)
})

test('B29 独立草稿从生成、修改、完整预览到二次确认，保留普通反馈及本机已存草稿，不夹带诊断',async()=>{
  const f=await prepare()
  const personal='个人反馈草稿中的独立短语'
  f.field('kind').value='interface';f.field('body').value=personal
  f.field('version').checked=f.field('usage').checked=true
  f.control.input(f.field('usage'))
  await f.press('save')
  f.mock.status={hasDraft:true}
  f.mock.reviews=withReviews()
  const before=f.calls.length
  await f.press('review-page')
  assert.ok(f.field('draft-actions').hidden && f.field('diagnostics').hidden)
  for(const action of ['save','draft','clear','send'])await f.press(action)
  await f.press('reviewDraft')
  assert.equal(f.field('body').value,f.mock.letter.body)
  assert.equal(f.field('review-subject').value,f.mock.letter.title)
  assert.equal(f.field('review-detail').open,false)
  const edit={title:'改进建议',body:'工具样本摘要。\n\n补充说明。'}
  f.field('review-subject').value=edit.title
  f.field('body').value=edit.body
  f.control.input(f.field('body'))
  f.mock.confirm=async()=>false
  await f.press('reviewDraft')
  assert.equal(f.field('body').value,edit.body)
  f.mock.preview={kind:'feature',title:edit.title,body:'工具样本摘要。\n\n已脱敏。',markdown:'仅工具评价脱敏稿'}
  await f.press('preview')
  assert.deepEqual(f.calls.at(-1),{action:'preview',kind:'feature',...edit})
  assert.ok(f.field('extra').hidden)
  assert.equal(f.field('markdown').textContent,f.mock.preview.body)
  await f.press('copy');await f.press('export')
  assert.deepEqual(f.mock.copies,[f.mock.preview.markdown])
  const sealed={kind:'feature',title:edit.title,body:f.mock.preview.body,digest:'已核对',accept:true}
  assert.deepEqual(f.calls.at(-1),{action:'export',...sealed})
  await f.press('send')
  assert.ok(!f.calls.some(c=>c.action==='send'))
  await f.press('edit')
  assert.equal(f.field('body').value,edit.body)
  assert.equal(f.control.back(),true)
  assert.equal(f.field('body').value,personal)
  assert.equal(f.field('kind').value,'interface')
  assert.ok(f.field('version').checked && f.field('usage').checked)
  await f.press('review-page')
  assert.equal(f.field('body').value,edit.body)
  await f.press('preview')
  let count=0
  f.mock.confirm=async details=>{count++;assert.match(details[0],/提交工具评价/);return true}
  await f.press('send')
  assert.equal(count,1)
  assert.deepEqual(f.calls.filter(c=>c.action==='send'),[{action:'send',...sealed}])
  const toolCalls=f.calls.slice(before)
  assert.ok(!toolCalls.some(c=>['diagnostics','draft','clear','save','lookup'].includes(c.action)))
  assert.ok(!JSON.stringify(toolCalls).includes(personal))
  await f.press('edit')
  assert.equal(f.field('body').value,personal)
  assert.equal(f.field('kind').value,'interface')
  assert.equal(f.field('restore').hidden,false)
})

test('B29 清除仅在确认后执行，保留开关、普通和临时草稿；离开反馈页清掉工具临时稿',async()=>{
  const f=await prepare()
  const personal=f.field('body').value
  f.mock.reviews=withReviews()
  await f.press('review-page');await f.press('reviewDraft')
  f.field('body').value='我的工具改进建议'
  f.control.input(f.field('body'))
  f.mock.confirm=async()=>false
  await f.press('clearReviews')
  assert.equal(f.calls.at(-1).action,'reviewDraft')
  f.mock.confirm=async()=>true
  await f.press('clearReviews')
  assert.deepEqual(f.calls.at(-1),{action:'clearReviews',accept:true})
  assert.equal(f.field('review-rows').childElementCount,0)
  assert.match(f.field('review-state').textContent,/已开启/)
  assert.equal(f.field('body').value,'我的工具改进建议')
  assert.ok(f.buttons.reviewDraft.disabled)
  f.control.detach();f.control.mount(false);await idle()
  assert.equal(f.field('body').value,personal)
  await f.press('review-page')
  assert.equal(f.field('body').value,'')
  assert.equal(f.field('editor').hidden,true)
  assert.ok(!f.calls.some(c=>['clear','save','send'].includes(c.action)))
})

test('B29 反馈联网关闭仍可离线导出；阻断、迟到或坏数据不复用上一次预览',async()=>{
  const f=await prepare({connected:false})
  f.mock.reviews=withReviews(false)
  f.mock.preview={kind:'feature'}
  await f.press('review-page');await f.press('reviewDraft');await f.press('preview')
  assert.match(f.field('service').textContent,/反馈联网已关闭/)
  await f.press('send');await f.press('export')
  assert.equal(f.calls.at(-1).action,'export')
  assert.ok(!f.calls.some(c=>c.action==='send'))
  await f.press('edit')
  f.mock.preview={kind:'feature',blocked:true}
  await f.press('preview')
  assert.ok(f.buttons.copy.disabled && f.buttons.export.disabled && f.buttons.send.disabled)
  const g=await prepare()
  const personal=g.field('body').value
  g.mock.reviews={...emptyReviews(false),average:0}
  await g.press('review-page')
  assert.match(g.field('notice').textContent,/统计不完整/)
  assert.equal(g.field('body').value,personal)
  g.mock.reviews=withReviews()
  await g.press('review-page')
  const deferred=Promise.withResolvers()
  g.mock.letter=deferred.promise
  const read=g.press('reviewDraft')
  g.control.detach()
  deferred.resolve({kind:'feature',body:'迟到的草稿',title:'旧窗口'})
  await read
  g.control.mount(false);await idle()
  assert.equal(g.field('body').value,personal)
  assert.ok(!g.calls.some(c=>c.action==='send'))
})

test('B29 与 F03 正在保存时不抢写；N01 关闭不挡本机读写，过时回执不能覆盖新状态',async()=>{
  const sidebar=fs.readFileSync(path.join(resources,'sidebar.js'),'utf8')
  const start=sidebar.indexOf('request:args=>{'),end=sidebar.indexOf('},ask,toast',start)
  assert.ok(start>0 && end>start)
  const calls=[],changes=[],saves={pending:new Map(),patches:new Map(),version:4}
  const request=vm.runInNewContext('('+sidebar.slice(start+8,end+1)+')',{
    saves,rememberSetting:(...args)=>changes.push(args),call:(name,args)=>{
      assert.equal(name,'studio_feedback')
      const deferred=Promise.withResolvers()
      calls.push({args,...deferred})
      return deferred.promise
    }
  })
  for(const key of ['revision-F03','revision-B29']){
    saves.pending.set(key,{wanted:false})
    for(const action of ['reviews','reviewToggle','reviewDraft','clearReviews']){
      await assert.rejects(request({action}),/正在保存/)
    }
    saves.pending.clear()
  }
  assert.equal(calls.length,0)
  saves.pending.set('revision-N01',{wanted:false})
  await assert.rejects(request({action:'send'}),/正在保存/)
  const first=request({action:'reviewToggle',enabled:true})
  calls[0].resolve(withReviews(true));await first
  assert.deepEqual(changes,[['revision-B29',true]])
  const stale=request({action:'reviewToggle',enabled:false})
  saves.patches.set('revision-B29',{version:++saves.version,saved:true})
  calls[1].resolve(withReviews(false));await stale
  assert.deepEqual(changes,[['revision-B29',true]])
})

test('B29 确认中离开页面不能授权采集，生成失败不覆盖已经编辑的临时稿',async()=>{
  const f=await prepare()
  f.mock.reviews=withReviews(false)
  await f.press('review-page')
  await f.press('reviewDraft')
  f.field('body').value='我手写的局部修改'
  f.control.input(f.field('body'))
  f.mock.letter={kind:'other',title:'不应接收',body:'不应写入'}
  await f.press('reviewDraft')
  assert.match(f.field('notice').textContent,/未能生成/)
  assert.equal(f.field('body').value,'我手写的局部修改')
  const permission=Promise.withResolvers()
  f.mock.confirm=()=>permission.promise
  const pending=f.press('reviewToggle')
  await idle()
  f.control.detach()
  permission.resolve(true)
  await pending
  assert.ok(!f.calls.some(c=>c.action==='reviewToggle'))
})

test('B29 读取异常不冒充零样本，旧表清空，可停用或确认清除，但不能生成报告',async()=>{
  const f=await prepare()
  f.mock.reviews=withReviews()
  await f.press('review-page')
  assert.equal(f.field('review-rows').childElementCount,2)
  f.mock.reviews={...emptyReviews(true),unavailable:true,notice:'无法读取合成统计。'}
  await f.press('reviews')
  assert.equal(f.field('review-measured').textContent,'')
  assert.equal(f.field('review-rated').textContent,'')
  assert.equal(f.field('review-rows').childElementCount,0)
  assert.equal(f.field('review-priority').textContent,'无法读取合成统计。')
  assert.equal(f.buttons.reviewDraft.disabled,true)
  await f.press('reviewDraft')
  assert.equal(f.calls.at(-1).action,'reviews')
  assert.equal(f.buttons.reviewToggle.disabled,false)
  await f.press('reviewToggle')
  assert.deepEqual(f.calls.at(-1),{action:'reviewToggle',enabled:false})
  assert.equal(f.buttons.clearReviews.disabled,false)
  await f.press('clearReviews')
  assert.deepEqual(f.calls.at(-1),{action:'clearReviews',accept:true})
  assert.match(f.field('review-measured').textContent,/没有工具调用样本/)
})
