// 只接合成页面和受控回执，运行实际的事件处理、桥、保存队列及页面生命周期。
'use strict'
const test=require('node:test')
const assert=require('node:assert/strict')
const fs=require('node:fs')
const path=require('node:path')
const vm=require('node:vm')
const source=fs.readFileSync(path.join(__dirname,'../crates/studio-rs/resources/sidebar.js'),'utf8')
const idle=()=>new Promise(resolve=>setImmediate(resolve))

test('设置错误仅占用顶栏可用宽度，返回按钮不随长消息缩窄',()=>{
  const css=fs.readFileSync(path.join(__dirname,'../crates/studio-rs/resources/sidebar.css'),'utf8')
  assert.ok(css.includes('.studio-top:has(>#status-line[data-settings-error]) .studio-caption{flex:none}'))
  assert.match(css,/\.studio-top>#status-line\[data-settings-error\] #status-text\{[^}]*min-width:0;[^}]*max-height:2\.5em;/)
})

function fixture() {
  const calls=[],timers=new Set(),events={},api={},win={}
  let fields,controls,main
  function element(id) {
    const attrs=new Map()
    return {
      id,dataset:{},isConnected:true,hidden:true,childElementCount:1,scrollTop:0,
      getAttribute:key=>attrs.get(key),hasAttribute:key=>attrs.has(key),
      setAttribute(key,val){attrs.set(key,val)},removeAttribute(key){attrs.delete(key)},
      toggleAttribute(key,val){if(val)attrs.set(key,'');else attrs.delete(key)},
      closest:()=>null,matches:()=>false,querySelector:()=>null,querySelectorAll:()=>[],
      remove(){this.isConnected=false;fields.delete(id)},
      showModal(){this.open=true},close(){this.open=false;this.onclose?.()},
      reportValidity(){return this.valid!==false},focus(){},replaceChildren(block){
        if(this===main){
          for(const id of controls.keys())fields.delete(id)
          controls.clear()
          for(const [name,value] of Object.entries(block.html)) add(name,value)
        }
        if(block.html==='反馈入口')this.querySelector=()=>element('feedback-entry')
      },prepend(item){fields.set(item.id,item)}
    }
  }
  const $=id=>fields.get(id)
  const document={
    adoptedStyleSheets:[],addEventListener(){},getElementById:()=>null,
    createElement(tag){
      if(tag!=='template')return element(tag)
      return {set innerHTML(html){this.content={html,querySelector:()=>null,querySelectorAll:()=>[]}}}
    }
  }
  const ctx={api,self:win,top:win,location:{protocol:'app:',host:'-',pathname:'/index.html'},
    document,window:{addEventListener(key,fn){events[key]=fn}},
    CSSStyleSheet:class {replaceSync(){}},MutationObserver:class {disconnect(){}},
    setTimeout(fn,ms){const job={fn,ms};timers.add(job);return job},clearTimeout(job){timers.delete(job)},
    bridge(raw){calls.push(JSON.parse(raw))}
  }
  // 测试入口只存在于内存副本里；产品脚本没有额外全局变量或测试通道。
  const program=source.replace('__STUDIO_PAYLOAD__',JSON.stringify({binding:'bridge',reply:'reply',feedbackEnabled:true}))
    .replace('__STUDIO_APPEARANCE__',`({syncRevision})=>({
      stop(){},render(){},saveGlass(){},glassChanged(data){
        if(typeof data.glassEnabled==='boolean')syncRevision('V02',data.glassEnabled)
        if(typeof data.softEdgeSelected==='boolean')syncRevision('V03',data.softEdgeSelected)
      }
    })`)
    .replace('__STUDIO_FEEDBACK__','({request})=>({request,detach(){}})')
    .replace(/  return true\r?\n}\)\(\)/,`  Object.assign(api,{act,render,leave,status,saves,request:feedback.request,
      state:()=>({enhanced,feedbackEnabled,returnEnabled,entryGuidance,locked,route}),
      attach(panel,shadow,body,where){
        host=panel;root=shadow;main=body;route=where;attached=appearanceReady=true
        status();clearProgress()
      }
    })
    return true
  })()`)
  assert.equal(vm.runInNewContext(program,ctx),true)
  function attach(where='settings'){
    fields=new Map()
    controls=new Map()
    for(const id of ['main','progress','status-line','status-text','toast','retry','return','nav','actions',
      'confirm','confirm-title','confirm-detail','allow','deny','feedback-entry'])fields.set(id,element(id))
    main=$('main')
    main.contains=node=>controls.get(node.id)===node
    const top={after(node){node.parentElement=null}}
    $('actions').parentElement=top
    $('actions').before=node=>{node.parentElement=top}
    const scroll=element('shell')
    api.attach(element('host'),{getElementById:$,activeElement:null,querySelector:()=>scroll},main,where)
  }
  function add(id,initial,extra={}) {
    const node=element(id)
    node.setAttribute('aria-label','合成项 '+id)
    const action=id.startsWith('revision-') ?
      {call:'studio_revision',args:{id:id.slice(9),enabled:!initial}} :
      {call:'studio_settings_update',setting:id,notice:'设置已保存。'}
    node.dataset.bind=JSON.stringify({...action,...extra})
    if(typeof initial==='boolean'){
      node.type='checkbox';node.checked=node.defaultChecked=initial
    }else if(typeof initial==='number'){
      node.type='number';node.value=node.defaultValue=String(initial)
      Object.defineProperty(node,'valueAsNumber',{get(){return Number(node.value)}})
    }else{
      node.type='select-one';node.value=initial
      node.options=['low','medium','high'].map(value=>({value,defaultSelected:value===initial}))
    }
    controls.set(id,node);fields.set(id,node)
    return node
  }
  function change(id,val){
    const node=$(id)
    if(node.type==='checkbox')node.checked=val
    else node.value=String(val)
    return api.act(node)
  }
  async function respond(index,detail={}){
    const {id,name,args}=calls[index]
    const data=name==='studio_revision' ? {items:[args],notice:args.id+' 已更新。'} : {values:args.set}
    ctx.reply({id,ok:true,data,...detail})
    await idle()
  }
  function tick(ms){
    const job=Array.from(timers).find(item=>item.ms===ms)
    assert.ok(job,'找不到 '+ms+' 毫秒的定时器')
    timers.delete(job);job.fn()
  }
  attach()
  return {api,attach,add,change,$,calls,respond,tick,events,reply:ctx.reply}
}

test('阶段、子代理和等待分别回退；乱序回执与单项失败不覆盖其余两项',async()=>{
  const f=fixture(),ids=['B11','B12','B13']
  const rows=ids.map(id=>f.add('revision-'+id,true))
  for(const node of rows)await f.change(node.id,false)
  assert.deepEqual(f.calls.map(c=>[c.name,c.args]),ids.map(id=>['studio_revision',{id,enabled:false}]))
  await f.respond(2)
  await f.respond(1,{ok:false,error:'临时设置文件忙。'})
  await f.respond(0,{data:{items:ids.map(id=>({id,enabled:id!=='B11'}))}})
  assert.deepEqual(rows.map(r=>r.checked),[false,true,false])
  assert.match(f.$('status-text').textContent,/B12.*未保存/)
  await f.change(rows[1].id,false);await f.respond(3)
  assert.deepEqual(rows.map(r=>r.checked),[false,false,false])
  assert.ok(f.$('status-line').hidden)
  assert.equal(f.api.state().locked,false)
})

test('两项同时操作不锁页、不换控件、不重读，先确认的一项不覆盖另一项；错误保留到用户处理',async()=>{
  const f=fixture()
  const first=f.add('historyIndex',true),second=f.add('quotaFloor',20)
  await f.change(first.id,false);await f.change(second.id,35)
  assert.deepEqual(f.calls.map(c=>c.args),[{set:{historyIndex:false}},{set:{quotaFloor:35}}])
  assert.equal(f.api.state().locked,false)
  assert.equal(first.checked,false);assert.equal(first.defaultChecked,true)
  assert.equal(second.value,'35');assert.equal(f.$('toast').hidden,true)
  assert.equal(first.getAttribute('aria-busy'),'true');assert.ok(!first.disabled)
  await f.respond(0,{ok:false,error:'设置文件正被占用。'})
  assert.equal(first.checked,true)
  await f.respond(1,{data:{values:{quotaFloor:35,historyIndex:false}}})
  assert.equal(first.checked,true);assert.equal(f.$(first.id),first)
  assert.equal(second.defaultValue,'35')
  assert.match(f.$('status-text').textContent,/historyIndex.*未保存.*占用/)
  assert.equal(f.$('status-line').parentElement,f.$('actions').parentElement,'设置错误应在固定顶栏，不能推走后续开关')
  assert.equal(f.$('status-text').title,f.$('status-text').textContent)
  f.api.status('普通操作失败。')
  assert.equal(f.$('status-line').parentElement,null,'非设置错误仍使用原来的独立行')
  f.api.status()
  assert.equal(f.$('status-line').parentElement,f.$('actions').parentElement)
  assert.ok(f.$('progress').hidden)
  await f.change(first.id,false);await f.respond(2)
  assert.ok(f.$('status-line').hidden)
  assert.equal(f.$('status-line').parentElement,null)
  assert.equal(f.$('toast').textContent,'设置已保存。')
  f.tick(1400);assert.equal(f.$('toast').hidden,true)
  assert.equal(f.calls.length,3)
})

test('同键只保留最后一个待写目标；失败回到最后确认值，不覆盖正在输入的数字',async()=>{
  const f=fixture(),n=f.add('quotaFloor',12)
  for(const value of [20,21,25,30])await f.change(n.id,value)
  assert.equal(f.calls.length,1)
  await f.respond(0)
  assert.equal(n.value,'30');assert.equal(n.defaultValue,'20')
  assert.deepEqual(f.calls[1].args,{set:{quotaFloor:30}})
  await f.respond(1,{ok:false,error:'文件已锁定。'})
  assert.equal(n.value,'20')
  await f.change(n.id,40);n.value='4'
  await f.respond(2)
  assert.equal(n.value,'4');assert.equal(n.defaultValue,'40')
  n.valid=false
  await f.change(n.id,250);assert.equal(f.calls.length,3)
  const select=f.add('probeEffort','low')
  await f.change(select.id,'medium');await f.change(select.id,'high')
  await f.respond(3,{ok:false,error:'文件忙。'})
  assert.equal(select.value,'high')
  await f.respond(4)
  assert.equal(select.options.find(v=>v.defaultSelected).value,'high')
  await f.change(select.id,'low');await f.respond(5,{ok:false,error:'文件忙。'})
  assert.equal(select.value,'high')
})

test('连续开关包括 F01 重新开启后再关闭均尊重确认；取消和离开不提交',async()=>{
  const f=fixture(),confirm=['确认关闭入口？','恢复命令','关闭']
  const item=f.add('revision-F01',false,{confirmOff:confirm})
  await f.change(item.id,true);await f.respond(0)
  assert.equal(item.checked,true)
  for(const allow of [false,true]){
    const pending=f.change(item.id,false)
    assert.equal(f.$('confirm').open,true)
    f.$(allow?'allow':'deny').onclick({isTrusted:true})
    await pending
    if(!allow){assert.equal(item.checked,true);assert.equal(f.calls.length,1)}
  }
  await f.respond(1);assert.equal(item.checked,false)
  await f.change(item.id,true);await f.respond(2)
  const p=f.add('autoProbe',false,{confirm:['开启抽测？','合成说明','启用']})
  const cancelled=f.change(p.id,true)
  f.$('deny').onclick({isTrusted:true});await cancelled
  assert.equal(p.checked,false)
  const gone=f.change(p.id,true)
  f.api.leave(false);await gone
  assert.equal(f.calls.length,3)
})

test('面板关闭后继续排空四个在途位和排队项，不持有旧控件；重进时旧读数不能盖回已确认值',async()=>{
  const f=fixture(),ids=['historyIndex','routeMonitor','usageStats','cacheFirst','agentSwarm','cacheDiagnostics']
  for(const id of ids){f.add(id,false);await f.change(id,true)}
  assert.equal(f.calls.length,4)
  const original=f.$(ids[0])
  f.api.leave(false);await f.respond(0);await f.respond(1)
  assert.equal(f.calls.length,6)
  assert.equal(original.defaultChecked,false)
  f.attach('home')
  const read=f.api.render('settings',{})
  await f.respond(2);await f.respond(3)
  const repeated=f.api.render('settings',{})
  await f.respond(6,{data:{html:Object.fromEntries(ids.map((id,i)=>[id,i<2])),enhanced:true,feedbackEnabled:true}})
  await Promise.all([read,repeated])
  for(const id of ids)assert.equal(f.$(id).checked,true)
  assert.equal(f.$(ids[2]).defaultChecked,true)
  await f.respond(4,{ok:false,error:'本机配置正忙。'});await f.respond(5)
  assert.equal(f.$(ids[4]).checked,false);assert.equal(f.$(ids[5]).checked,true)
  assert.equal(f.calls.filter(c=>c.name==='studio_view').length,1)
})

test('F02、F03、F05、F06 按回执同步功能，N01 保存中禁止联网，玻璃同步不覆盖待保存偏好',async()=>{
  const f=fixture()
  for(const id of ['F02','F03','F05','F06','N01','V02','V03'])f.add('revision-'+id,true)
  for(const key of ['F02','F03','F05','F06'])await f.change('revision-'+key,false)
  for(let i=0;i<4;i++)await f.respond(i)
  assert.deepEqual({...f.api.state()},{enhanced:false,feedbackEnabled:false,returnEnabled:false,entryGuidance:false,locked:false,route:'settings'})
  assert.equal(f.$('feedback-entry'),undefined)
  await f.change('revision-F03',true)
  await f.respond(4,{data:{items:[{id:'F03',enabled:true}],feedbackEntry:'反馈入口'}})
  assert.ok(f.$('feedback-entry'))
  await f.change('revision-N01',false)
  for(const action of ['send','lookup','result'])await assert.rejects(f.api.request({action}),/正在保存/)
  assert.equal(f.calls.length,6)
  await f.respond(5)
  await f.change('revision-V03',false)
  f.reply({id:0,glass:{},glassEnabled:false,softEdgeSelected:true})
  assert.equal(f.$('revision-V02').checked,false)
  assert.equal(f.$('revision-V03').checked,false)
  await f.respond(6,{ok:false,error:'文件忙。'})
  assert.equal(f.$('revision-V03').checked,true)
  for(const key of ['F02','F05','F06'])await f.change('revision-'+key,true)
  for(let i=7;i<10;i++)await f.respond(i)
  assert.deepEqual({...f.api.state()},{enhanced:true,feedbackEnabled:true,returnEnabled:true,entryGuidance:true,locked:false,route:'settings'})
})

test('单独回退后端：旧模板的 F01 关闭仍展示恢复命令，旧回执的 F03 可重新挂载入口',async()=>{
  const f=fixture(),n=f.add('revision-F01',false)
  n.closest=selector=>selector==='.settings'?{nextElementSibling:{textContent:'合成恢复命令'}}:null
  await f.change(n.id,true);await f.respond(0)
  const asking=f.change(n.id,false)
  assert.match(f.$('confirm-detail').textContent,/合成恢复命令/)
  f.$('deny').onclick({isTrusted:true});await asking
  assert.ok(n.checked)
  f.add('revision-F03',true)
  await f.change('revision-F03',false);await f.respond(1)
  await f.change('revision-F03',true);await f.respond(2)
  assert.equal(JSON.parse(f.$('feedback-entry').dataset.bind).to,'feedback')
})

test('连续反向切换只认最新目标，跨窗口状态更新不吞掉本窗口待写值',async()=>{
  const f=fixture(),n=f.add('revision-F06',true)
  await f.change(n.id,false);await f.change(n.id,true)
  f.reply({id:0,entryGuidance:false})
  assert.equal(n.checked,true)
  await f.respond(0)
  assert.equal(n.checked,true);assert.equal(n.defaultChecked,false)
  assert.equal(f.$('toast').hidden,true)
  assert.deepEqual(f.calls[1].args,{id:'F06',enabled:true})
  await f.respond(1,{ok:false,error:'文件忙。'})
  assert.equal(n.checked,false);assert.equal(f.api.state().entryGuidance,false)
  await f.change(n.id,true);await f.change(n.id,false);await f.change(n.id,true)
  await f.respond(2)
  assert.equal(n.checked,true);assert.equal(n.defaultChecked,true)
  assert.equal(f.calls.length,3)
})

test('迟到与不完整回执不误报成功；宿主销毁后不再发出新请求，恢复时说明未确认',async()=>{
  const f=fixture(),n=f.add('historyIndex',false)
  await f.change(n.id,true)
  f.tick(5000)
  assert.match(f.$('progress').textContent,/尚未收到确认/)
  await f.respond(0,{data:{values:{}}})
  assert.match(f.$('status-text').textContent,/保存结果未确认/)
  assert.ok(f.$('toast').hidden)
  await f.change(n.id,true);await f.change(n.id,false)
  f.events.pagehide();await idle()
  await f.respond(1)
  assert.equal(f.calls.filter(c=>c.name==='studio_settings_update').length,2)
  assert.equal(f.api.saves.pending.size,0)
  assert.match(f.api.saves.errors.get('interrupted'),/尚未确认/)
})
