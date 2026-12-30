// 在内存里重放菜单归属、异步回执与键盘交互，不打开窗口、不访问任何真实会话。
'use strict'
const test=require('node:test')
const assert=require('node:assert/strict')
const fs=require('node:fs')
const path=require('node:path')
const vm=require('node:vm')
const source=fs.readFileSync(path.join(__dirname,'../crates/studio-rs/resources/sidebar-thread-review.js'),'utf8')
const menuScript=new vm.Script('('+source+'\n)')
const a='01a2efab-8400-7000-8000-000000000001',b='01a2efab-8400-7000-8000-000000000002'
const modes=['direct','patch','agent','user']
const wait=()=>new Promise(ok=>setImmediate(ok))
const marker='data-context-menu-open',prefix='data-app-action-sidebar-thread-'

function fixture(initial={}) {
  const env={ready:true,queue:[],menus:[],requests:[],questions:[],changed:[],result:{mode:'direct',revision:'off',available:true,...initial}}
  const listeners=()=>({
    events:{},
    addEventListener(type,fn,{signal}={}){ (this.events[type]??=[]).push({fn,signal}) },
    fire(type,target,args={}){
      const event={target,isTrusted:true,preventDefault(){this.prevented=true},stopPropagation(){},stopImmediatePropagation(){this.stop=true},...args}
      for(const {fn,signal}of this.events[type]||[])if(!signal?.aborted&&!event.stop)fn(event)
      return event
    }
  })
  const document={...listeners(),body:{},createElement:()=>node(),querySelectorAll(q){
    if(q.startsWith('[role=menu]'))return env.menus.filter(m=>m.isConnected)
    assert.ok(q.startsWith('#root #app-shell-sidebar nav[role=navigation] ['+prefix+'row]'))
    return env.rows.filter(x=>x.isConnected&&(q.endsWith('['+marker+']')?x.hasAttribute(marker):x.selected))
  }}
  function node(role,attrs={}) {
    return {...listeners(),attrs:{role,...attrs},style:{},children:[],dataset:{},className:'原版',isConnected:true,
      getAttribute(k){return this.attrs[k]??null},setAttribute(k,v){this.attrs[k]=v},
      hasAttribute(k){return k in this.attrs},removeAttribute(k){delete this.attrs[k]},
      getClientRects(){return this.hidden?[]:[{}]},getBoundingClientRect(){
        return {top:270,left:150,bottom:300,right:300,width:150,height:110}
      },
      contains(n){return n===this||this.children.some(c=>c.contains(n))},
      focus(){document.activeElement=this},
      remove(){
        this.isConnected=false
        if(this.parentElement)this.parentElement.children=this.parentElement.children.filter(c=>c!==this)
        this.parentElement=null
      },
      append(n){this.insertBefore(n,null)},insertBefore(n,next){
        n.parentElement=this
        this.children.splice(next?this.children.indexOf(next):this.children.length,0,n)
      },
      matches(q){
        if(q.startsWith('#root'))return role==='row'&&!this.outside
        if(q.startsWith('[role=menu]'))return role==='menu'&&this.attrs['data-state']==='open'
        return this.attrs.role?.startsWith('menuitem')&&(!q.includes(':not')||this.attrs['aria-disabled']!=='true')
      },
      closest(q){return q.startsWith('[hidden]')?(this.blocked?this:null):this.matches(q)?this:null},
      querySelector(){return this.children[0]},querySelectorAll(){return this.children.filter(n=>n.attrs.role==='separator')},
      showPopover(){this.shown=true},
      set innerHTML(_){const tail={};this.firstElementChild={children:[{},{},tail],lastElementChild:tail}},
      get textContent(){throw Error('不能读取菜单、标题或正文')}
    }
  }
  const row=id=>node('row',{[prefix+'id']:'local:'+id,[prefix+'host-id']:'local',[prefix+'kind']:'local'})
  const first=row(a),second=row(b)
  first.attrs['aria-current']='page'
  env.rows=[first,second]
  const context={document,window:listeners(),innerWidth:338,innerHeight:320,AbortController,
    MutationObserver:class{constructor(fn){env.check=fn}observe(){}disconnect(){}},
    requestAnimationFrame:fn=>env.queue.push(fn)}
  menuScript.runInNewContext(context)({
    ready:()=>env.ready,
    changed:thread=>env.changed.push(thread),
    request:async args=>{
      env.requests.push({...args})
      if(env.onRequest)return env.onRequest(args)
      if(args.action==='set'){
        assert.equal(args.revision,env.result.revision)
        env.result={...env.result,mode:args.mode,revision:'读到的版本-'+env.requests.length}
      }
      return {thread:args.thread,...env.result}
    },
    confirm:async (menu,[title,body],signal)=>{env.questions.push({title,body});return env.answer?env.answer(signal):true},
    cancel:()=>env.reject?.()
  })
  env.doc=document
  env.start=(target=second,properties)=>document.fire('contextmenu',target,properties)
  env.add=(target=second)=>{
    const menu=node('menu',{'data-state':'open'})
    for(const type of ['menuitem','menuitem','separator','menuitem','menuitem'])menu.append(node(type))
    env.menus.push(menu)
    env.menu=menu
    menu.children[0].focus()
    target.setAttribute(marker,'')
    return menu
  }
  env.flush=async()=>{while(env.queue.length)env.queue.shift()();await wait()}
  env.open=async(target=second)=>{env.start(target);env.add(target);await env.flush()}
  env.button=()=>env.menu.children.find(n=>n.hasAttribute('data-studio-thread-review'))
  env.options=()=>env.menu.children.find(n=>n.shown)?.children||[]
  env.click=(n,args)=>env.menu.fire('click',n,args)
  env.key=(key,args)=>document.fire('keydown',document.activeElement,{key,...args})
  env.choose=async mode=>{env.click(env.button());env.click(env.options()[modes.indexOf(mode)]);await wait()}
  return env
}

test('当前会话与右键目标不同：只取已打开菜单对应的规范本地编号，不读取标题或任何正文',async()=>{
  const f=fixture()
  await f.open()
  assert.deepEqual(f.requests,[{action:'status',thread:b}])
  assert.equal(f.doc.activeElement,f.menu.children[0])
  assert.equal(f.button().className,f.menu.children[0].className)
  assert.equal(f.menu.children[3].getAttribute('role'),'separator')
  assert.equal(f.menu.children.filter(n=>n.hasAttribute('data-studio-thread-review')).length,1)
  f.click(f.button())
  assert.deepEqual(f.options().map(n=>n.dataset.studioThreadMode),modes)
  assert.deepEqual(f.options().map(n=>n.getAttribute('aria-checked')),['true','false','false','false'])
  assert.ok(f.options().every(n=>n.getAttribute('role')==='menuitemradio'))
  const popup=f.options()[0].parentElement
  assert.ok(parseInt(popup.style.top)+110<=320&&parseInt(popup.style.left)+150<=338)
  f.click(f.options()[0])
  assert.equal(f.requests.length,1)
  assert.equal(f.questions.length,0)
})
test('三档开启说明补丁边界和人工审批；只在保存成功后通知右栏，切回直接实现无额外确认',async()=>{
  const f=fixture()
  await f.open()
  for(const mode of ['agent','user','patch','direct']){
    const revision=f.result.revision
    await f.choose(mode)
    assert.deepEqual(f.requests.at(-1),{action:'set',thread:b,mode,revision,accept:true})
    assert.equal(f.result.mode,mode)
    assert.equal(f.doc.activeElement,f.button())
  }
  assert.equal(f.requests.length,5)
  assert.equal(f.questions.length,3)
  assert.deepEqual(f.changed,[b,b,b,b])
  assert.match(f.button().getAttribute('aria-label'),/改动审查，当前：直接实现/)
  for(const q of f.questions)for(const term of ['这条会话','写入前核对代码补丁','不审查终端命令或普通计划','帮我批准','原版询问你','模型用量','阻止本次写入','右侧摘要','写入前等我确认'])assert.ok(q.body.includes(term),term)
  assert.match(f.questions[0].body,/超时.*不自动放行/)
  assert.match(f.questions[1].body,/确认后才能写入.*当轮.*补报/)
  assert.match(f.questions[2].title,/代理审查补丁/)
})
test('不是本机 Codex 行、不可操作、多选或编号畸形，就不查不写',async()=>{
  for(const alter of [
    n=>n.hidden=true,n=>n.outside=true,n=>n.blocked=true,n=>n.isConnected=false,
    n=>n.attrs[prefix+'host-id']='remote',n=>n.attrs[prefix+'kind']='chatgpt',
    n=>n.attrs['data-sidebar-thread-actions-disabled']='true',
    ...[a,'local:'+b.toUpperCase(),'cloud:'+a,'local:'+a+' ','local:00000000-0000-0000-0000-000000000000']
      .map(value=>n=>n.attrs[prefix+'id']=value)
  ]){
    const f=fixture()
    alter(f.rows[1])
    await f.open()
    assert.deepEqual(f.requests,[])
  }
  for(const kind of ['multi','untrusted','closed','absent','old','wrong','ambiguous','notFocused','duplicate']){
    const f=fixture()
    if(kind==='multi')for(const n of f.rows)n.selected=true
    if(kind==='closed')f.ready=false
    if(kind==='old')f.add()
    f.start(undefined,{isTrusted:kind!=='untrusted'})
    if(!['absent','old'].includes(kind))f.add(f.rows[kind==='wrong'?0:1])
    if(kind==='ambiguous')f.add()
    if(kind==='notFocused')f.rows[0].focus()
    if(kind==='duplicate')f.rows[0].setAttribute(marker,'')
    await f.flush()
    assert.deepEqual(f.requests,[],kind)
  }
})
test('只接管穿过新入口的一步和子菜单内的方向键，Esc/← 可返回，不截原版菜单常规按键',async()=>{
  const f=fixture()
  await f.open()
  assert.ok(!f.key('ArrowDown').prevented)
  f.menu.children[1].focus()
  assert.ok(f.key('ArrowDown').prevented)
  assert.equal(f.doc.activeElement,f.button())
  for(const props of [{ctrlKey:true},{shiftKey:true},{isComposing:true},{isTrusted:false}])assert.ok(!f.key('Enter',props).prevented)
  f.key('Enter',{repeat:true})
  f.click(f.button(),{isTrusted:false})
  assert.equal(f.options().length,0)
  for(const close of ['Escape','ArrowLeft']){
    f.key('ArrowRight')
    f.key('ArrowUp')
    assert.equal(f.doc.activeElement,f.options()[3])
    f.key('Home')
    f.key('ArrowDown')
    assert.equal(f.doc.activeElement,f.options()[1])
    f.key('Enter',{repeat:true})
    assert.ok(f.key(close).prevented)
    assert.equal(f.doc.activeElement,f.button())
    assert.ok(!f.key('Escape').prevented)
  }
  f.key('ArrowDown')
  assert.equal(f.doc.activeElement,f.menu.children[4])
  f.key('ArrowUp')
  f.key(' ')
  f.key('End')
  f.key('Enter')
  await wait()
  assert.equal(f.questions.length,1)
  assert.equal(f.result.mode,'user')
})
test('审查暂不可用时保留当前偏好，允许切回直接实现，不提示已移除的本地保护',async()=>{
  const f=fixture({mode:'agent',available:false,revision:'只读回执'})
  await f.open()
  f.click(f.button())
  assert.equal(f.doc.activeElement,f.options()[0])
  for(const n of f.options().slice(1)){
    assert.equal(n.getAttribute('aria-disabled'),'true')
    assert.match(n.title,/审查暂不可用/)
    assert.doesNotMatch(n.title,/B27|B28/)
    for(const key of ['ArrowUp','ArrowDown','End','Home']){
      n.focus();f.click(n);f.key('Enter')
      assert.equal(f.requests.length,1)
      assert.ok(f.key(key).prevented)
      assert.equal(f.doc.activeElement,f.options()[0])
    }
  }
  f.key('ArrowDown')
  assert.equal(f.doc.activeElement,f.options()[0])
  f.key('Enter')
  await wait()
  assert.equal(f.requests.length,2)
  assert.equal(f.result.mode,'direct')
  assert.equal(f.questions.length,0)
})
test('确认前取消、换行、关闭或菜单消失：不写；确认过程中重复操作不会再提问',async()=>{
  for(const action of ['no','switch','outside','close','hidden','escape','detached']){
    const f=fixture()
    await f.open()
    let respond
    f.answer=signal=>new Promise(ok=>{respond=ok;f.reject=()=>ok(false);signal.addEventListener('abort',f.reject)})
    f.click(f.button())
    f.click(f.options()[1]);f.click(f.options()[2])
    assert.equal(f.questions.length,1)
    if(action==='switch')f.rows[1].attrs[prefix+'id']='local:'+a
    if(action==='outside')f.doc.fire('pointerdown',f.rows[0])
    if(action==='close'){f.menu.attrs['data-state']='closed';f.check([])}
    if(action==='hidden'){f.doc.hidden=true;f.doc.fire('visibilitychange',f.doc)}
    if(action==='escape')f.key('Escape')
    if(action==='detached')f.button().remove()
    respond(action!=='no')
    await wait()
    assert.equal(f.requests.length,1,action)
    assert.deepEqual(f.changed,[])
  }
})
test('借用可见标签或修改选项属性不能改成另一个模式',async()=>{
  const f=fixture({mode:'agent',revision:'上次回执'})
  await f.open()
  f.click(f.button())
  const candidate=f.options()[1]
  candidate.dataset.studioThreadMode='direct'
  f.click(candidate)
  const extra=f.doc.createElement('div')
  extra.setAttribute('role','menuitemradio')
  extra.dataset.studioThreadMode='direct'
  candidate.parentElement.append(extra)
  f.click(extra)
  await wait()
  assert.equal(f.requests.length,1)
  assert.equal(f.result.mode,'agent')
})
test('快速右键切换，迟到的旧响应不得污染新菜单',async()=>{
  const f=fixture()
  let release
  f.onRequest=({thread})=>thread===b?new Promise(ok=>release=ok):{thread,...f.result}
  await f.open()
  const old=f.menu
  f.rows[1].removeAttribute(marker)
  await f.open(f.rows[0])
  release({thread:b,...f.result})
  await wait()
  assert.equal(old.children.length,5)
  assert.ok(f.button())
  assert.deepEqual(f.requests,[{action:'status',thread:b},{action:'status',thread:a}])
})
test('回包编号、模式、版本错误时不显示；状态冲突不重试、不伪装成功',async()=>{
  for(const bad of [{thread:a},{mode:'other'},{revision:''},{revision:3},{available:'true'}]){
    const f=fixture(bad)
    await f.open()
    assert.equal(f.button(),undefined)
  }
  const f=fixture()
  await f.open()
  f.onRequest=()=>{throw Error('版本已变化')}
  await f.choose('agent')
  assert.equal(f.button().getAttribute('aria-disabled'),'true')
  f.click(f.button());f.key('Enter')
  assert.equal(f.requests.length,2)
  assert.deepEqual(f.changed,[])
  assert.match(f.button().getAttribute('aria-label'),/重新打开/)
  f.key('ArrowUp')
  assert.equal(f.doc.activeElement,f.menu.children[1])
  f.button().focus()
  f.key('ArrowDown')
  assert.equal(f.doc.activeElement,f.menu.children[4])
})
