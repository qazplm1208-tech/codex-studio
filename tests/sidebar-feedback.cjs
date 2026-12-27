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
    open:'open','copy-code':'copy-code'
  })){
    const control=field(id)
    control.dataset.feedback=action
    buttons[action]=control
  }
  const panel=field('panel')
  panel.closest=()=>({scrollTop:0})
  panel.querySelectorAll=q=>q==='[data-feedback]'?Object.values(buttons):[]
  panel.querySelector=q=>buttons[q.match(/"([^"]+)"/)[1]]
  const mock={confirm:async()=>true,product:'studio'}
  const requests=async input=>{
    calls.push(plain(input))
    switch(input.action){
      case 'status':return {product:mock.product,enabled:true,configured:connected,networkDisabled:!connected,serviceLabel:'本机演练',hasDraft:false,receipts:[],...mock.status}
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
