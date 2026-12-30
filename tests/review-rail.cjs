'use strict'
// 在内存合成原版导航、摘要和独立脚本世界。所有点击与应答都由夹具驱动，不读取真实会话。
const test=require('node:test')
const assert=require('node:assert/strict')
const fs=require('node:fs')
const path=require('node:path')
const vm=require('node:vm')
const source=fs.readFileSync(path.join(__dirname,'../crates/studio-rs/resources/sidebar-review-rail.js'),'utf8')
const install=new vm.Script('('+source+'\n)')
const A='01a20000-5100-7000-8000-111110000001',B='01a20000-5100-7000-8000-111110000002'
const rev=n=>'review:'+String(n).repeat(32)
const item=(state='waiting',name='1',values={})=>({
  id:name.repeat(32),at:1700000000123,kind:'change',state,targets:['src/counter.rs'],basis:'只修正初值',
  reason:'修改与初值相关',suggestion:'建议加边界测试',feedback:'',...values
})
const data=(thread=A,items=[item()],options={})=>({
  thread,mode:'patch',revision:rev(1),available:true,wait:true,items,...options
})
const direct=thread=>data(thread,[],{mode:'direct',wait:false,revision:'off'})
const tick=()=>new Promise(ok=>setImmediate(ok))
function fixture(initial=data()) {
  const f={requests:[],timers:new Map(),effects:[],ready:true,dark:false,docked:true,scroll:true,
    visible:true,thread:A,active:true,host:'local',kind:'local',result:initial}
  const pendingFrames=new Map()
  let seq=0
  function events(obj={}) {
    const listeners=new Map()
    obj.addEventListener=(name,fn)=>{
      if (!listeners.has(name)) listeners.set(name,[])
      listeners.get(name).push(fn)
    }
    obj.fire=(name,props={})=>{
      const event={isTrusted:true,target:obj,stopPropagation(){},...props}
      for (const fn of listeners.get(name)||[]) fn(event)
    }
    return obj
  }
  function node(tag) {
    const attributes=new Map()
    let text=''
    return events({
      tagName:tag.toUpperCase(),children:[],style:{},dataset:{},parentElement:null,hidden:false,
      setAttribute(name,value){attributes.set(name,String(value))},
      getAttribute(name){return attributes.get(name)??null},
      set textContent(value){text=String(value)},get textContent(){return text+this.children.map(c=>c.textContent).join('')},
      set innerHTML(value){throw Error('不应解析审查内容中的 HTML')},
      get isConnected(){return this===shell || !!this.parentElement?.isConnected},
      get shown(){return !this.hidden && (this===shell || this.parentElement?.shown)},
      append(...nodes){for(const n of nodes){n.parentElement=this;this.children.push(n)}},
      prepend(n){n.parentElement=this;this.children.unshift(n)},
      replaceChildren(...nodes){for(const c of this.children)c.parentElement=null;this.children=[];this.append(...nodes)},
      remove(){if(this.parentElement)this.parentElement.children=this.parentElement.children.filter(c=>c!==this);this.parentElement=null},
      contains(n){for(;n;n=n.parentElement)if(n===this)return true;return false},
      focus(){f.shadow.activeElement=this},
      setSelectionRange(start,end){this.selectionStart=start;this.selectionEnd=end},
      attachShadow({mode}){
        assert.equal(mode,'closed')
        const shadow=node('shadow')
        shadow.parentElement=this
        f.shadow=shadow
        return shadow
      }
    })
  }
  const shell=node('root'),nav=node('nav'),area=node('div'),list=node('div'),original=node('section')
  shell.append(nav,area)
  area.append(list)
  list.append(original)
  const active={
    closest:q=>q==='[data-app-shell-frame]'?shell:f.blocked?active:null,
    getAttribute:key=>({
      'data-app-action-sidebar-thread-host-id':f.host,'data-app-action-sidebar-thread-kind':f.kind,
      'data-app-action-sidebar-thread-id':f.host+':'+f.thread,'data-app-action-sidebar-thread-active':String(f.active),
      'data-sidebar-thread-actions-disabled':String(!!f.disabled)
    })[key]??null,
    get textContent(){throw Error('不应读取原会话或标题文字')}
  }
  area.closest=q=>q==='[data-app-shell-frame]'?(f.otherShell?{}:shell):null
  area.checkVisibility=()=>f.visible
  area.getClientRects=()=>f.visible?[{}]:[]
  area.querySelector=q=>q===':scope > div > div'&&f.scroll?list:null
  list.matches=q=>q==='.flex.flex-col'
  const document=events({
    documentElement:{},hidden:false,createElement:node,getElementById:id=>id==='root'?shell:null,
    querySelector:q=>q.includes('#app-shell-sidebar')?nav:null,
    querySelectorAll(q){
      if(q.includes('#app-shell-sidebar')){
        assert.match(q,/\[aria-current=page\]/)
        return f.duplicate?[active,active]:f.thread?[active]:[]
      }
      if(q.includes(', '))return [area]
      assert.match(q,/main\[data-app-shell-main-surface\].*aside\[data-app-shell-focus-area\]\[data-resize-at-start\].*data-summary-panel-variant="summary".*data-summary-panel-density.*data-radix-scroll-area-viewport/)
      return !f.docked?[]:f.twoDocks?[area,area]:[area]
    }
  })
  f.document=document;f.window=events()
  const context={document,window:f.window,
    MutationObserver:class{
      constructor(fn){f.mutate=fn} disconnect(){} observe(n,settings){if(settings.subtree)assert.equal(n,nav)}
    },
    IntersectionObserver:class{
      constructor(fn,{root}){assert.equal(root,area);f.seen=value=>fn([{isIntersecting:value}])}
      observe(){} disconnect(){}
    },
    CSSStyleSheet:class{replaceSync(css){f.css=css}},
    setTimeout(fn,ms){const id=++seq;f.timers.set(id,{fn,ms});return id},
    clearTimeout:id=>f.timers.delete(id),
    requestAnimationFrame(fn){const id=++seq;pendingFrames.set(id,fn);return id},
    cancelAnimationFrame:id=>pendingFrames.delete(id)
  }
  f.start=async()=>{
    f.api=install.runInNewContext(context)({
      ready:()=>f.ready, dark:()=>f.dark,
      request:async args=>{
        f.requests.push({...args})
        if(f.handle)return f.handle(args)
        const x=structuredClone(f.result)
        if (args.action==='rail') return x
        if(args.action==='wait'){
          x.wait=args.enabled
          x.revision=rev(2)
        }else{
          const record=x.items.find(y=>y.id===args.id)
          record.state={approve:'confirmed',reject:'rejected',correct:'corrected'}[args.action]
          record.feedback=args.feedback||''
        }
        f.result=x
        return x
      }
    })
    await tick()
  }
  f.sync=async()=>{
    f.mutate([])
    for(const [id,fn] of pendingFrames){pendingFrames.delete(id);fn()}
    await tick()
  }
  f.poll=async()=>{
    assert.equal(f.timers.size,1,'同一窗口只应有一个可见读取计时器')
    const [id,job]=f.timers.entries().next().value
    f.timers.delete(id);job.fn();await tick()
  }
  function elements(n=f.shadow) {
    if(!n || !n.shown)return []
    return [n,...n.children.flatMap(elements)]
  }
  f.rail=()=>list.children.find(n=>n.getAttribute('data-studio-review-rail')!==null)
  f.button=label=>elements().find(n=>n.tagName==='BUTTON'&&n.textContent===label)
  f.input=()=>elements().find(n=>n.tagName==='TEXTAREA')
  f.body=()=>elements().filter(n=>!n.children.length).map(n=>n.textContent).join(' ')
  f.type=text=>{const n=f.input();n.value=text;n.fire('input')}
  f.click=async(label,props)=>{
    const n=f.button(label)
    assert.ok(n,'未找到按钮：'+label)
    n.fire('click',props)
    await tick()
  }
  f.switch=async(thread,result)=>{f.thread=thread;f.result=result;await f.sync()}
  f.unchanged=()=>assert.equal(list.children.at(-1),original)
  return f
}

test('只有可信、唯一的当前本地会话和原版停靠摘要可以查询，直接实现不挂载、不轮询',async()=>{
  for(const flags of [{ready:false},{thread:null},{thread:A.toUpperCase().replace('01','0A')},{thread:'0'.repeat(8)+'-0000-0000-0000-000000000000'},
      {active:false},{host:'remote'},{kind:'chatgpt'},{disabled:true},{blocked:true},{duplicate:true},
      {docked:false},{visible:false},{twoDocks:true},{scroll:false},{otherShell:true}]){
    const f=Object.assign(fixture(),flags)
    await f.start()
    assert.equal(f.requests.length,0,JSON.stringify(flags))
    assert.equal(f.rail(),undefined)
  }
  const f=fixture(direct(A))
  await f.start();await f.sync()
  assert.deepEqual(f.requests,[{action:'rail',thread:A}])
  assert.equal(f.rail(),undefined)
  assert.equal(f.timers.size,0)
  f.result=data(A,[],{wait:false})
  f.api.changed(B);await tick()
  assert.equal(f.rail(),undefined)
  f.api.changed(A);await tick()
  assert.ok(f.rail())
  assert.match(f.body(),/还没有审查记录/)
  assert.equal(f.button('写入前等我确认').getAttribute('aria-checked'),'false')
  f.result=direct(A);f.api.changed(A);await tick()
  assert.equal(f.rail(),undefined)
  assert.equal(f.timers.size,0)
  f.unchanged()
})

test('纯文本公开依据和结论，保留原分组；深色、折叠、卷出、隐藏和关栏均不做后台轮询',async()=>{
  const specimen='<img onerror="alert(1)">'
  const f=fixture(data(A,[item('approved','a',{basis:specimen,internal:'不可显示的内部内容',thinking:'不可展示'})],{wait:false}))
  await f.start()
  assert.match(f.body(),/改动审查.*审查通过.*代码补丁.*src\/counter.rs.*依据.*<img.*结论.*审查通过.*理由.*建议/)
  assert.doesNotMatch(f.body(),/不可显示|不可展示/)
  assert.match(f.css,/@container\(max-width:240px\)/)
  assert.match(f.css,/overflow-wrap:anywhere/)
  f.dark=true;await f.sync()
  assert.equal(f.rail().style.colorScheme,'dark')
  await f.click('改动审查')
  assert.equal(f.button('改动审查').getAttribute('aria-expanded'),'false')
  assert.equal(f.timers.size,0)
  assert.ok(!f.button('纠正此项'))
  await f.click('改动审查')
  assert.equal(f.timers.size,1)
  f.seen(false);assert.equal(f.timers.size,0)
  f.seen(true);await tick()
  assert.equal(f.timers.size,1)
  f.document.hidden=true;f.document.fire('visibilitychange')
  assert.equal(f.timers.size,0);assert.ok(!f.rail())
  f.document.hidden=false;f.document.fire('visibilitychange');await tick()
  assert.ok(f.rail())
  f.docked=false;await f.sync()
  assert.equal(f.timers.size,0);assert.ok(!f.rail());f.unchanged()
})

test('等候时收起仍低频更新角标；窗口失焦停读，恢复后保留各自会话的折叠选择',async()=>{
  const f=fixture(data(A,[]))
  await f.start()
  await f.click('改动审查')
  assert.ok([...f.timers.values()][0].ms>=5000)
  f.result=data()
  await f.poll()
  assert.match(f.body(),/待你确认/)
  assert.ok(!f.button('同意写入'))
  f.window.fire('blur')
  assert.equal(f.timers.size,0)
  f.window.fire('focus');await tick()
  assert.equal(f.timers.size,1)
  await f.switch(B,data(B))
  assert.ok(f.button('同意写入'))
  await f.switch(A,data())
  assert.ok(!f.button('同意写入'))
  await f.click('改动审查')
  assert.ok(f.button('同意写入'))
  f.window.fire('pagehide')
  assert.equal(f.timers.size,0)
  assert.ok(!f.rail())
})

test('等待开关只发明确的会话、版本和布尔值；切换前说明未完成项会取消',async()=>{
  const f=fixture(data(A,[],{wait:false}))
  await f.start()
  await f.click('写入前等我确认',{isTrusted:false})
  assert.equal(f.requests.length,1)
  await f.click('写入前等我确认')
  assert.deepEqual(f.requests.at(-1),{action:'wait',thread:A,revision:rev(1),enabled:true,accept:true})
  assert.equal(f.button('写入前等我确认').getAttribute('aria-checked'),'true')
  f.result.items=[item()]
  await f.poll()
  await f.click('写入前等我确认')
  assert.match(f.body(),/切换会取消当前未完成的审查/)
  assert.ok(f.button('同意写入').disabled)
  await f.click('返回')
  assert.ok(!f.button('同意写入').disabled)
  assert.equal(f.requests.filter(r=>r.action==='wait').length,1)
  await f.click('写入前等我确认')
  f.handle=()=>data(A,[item('cancelled')],{wait:false,revision:rev(3)})
  await f.click('确认切换')
  assert.deepEqual(f.requests.at(-1),{action:'wait',thread:A,revision:rev(2),enabled:false,accept:true})
  assert.equal(f.button('写入前等我确认').getAttribute('aria-checked'),'false')
  assert.ok(!f.button('同意写入'))
  assert.match(f.body(),/已取消/)
})

test('同意与退回只针对展示中的待确认项，双击不重复发送，历史项不能批准',async()=>{
  for(const [label,action,state] of [['同意写入','approve','你已确认'],['退回','reject','已退回']]){
    const f=fixture(data(A,[item('approved','2',{kind:'scope'}),item()]))
    await f.start()
    const gone=f.button('同意写入')
    await f.click('上一条')
    assert.match(f.body(),/文件范围/)
    assert.ok(!f.button('同意写入'))
    gone.fire('click')
    assert.equal(f.requests.length,1)
    await f.click('查看待确认项')
    await f.click(label,{isTrusted:false})
    assert.equal(f.requests.length,1)
    const target=f.button(label)
    target.fire('click');target.fire('click')
    assert.equal(f.requests.length,2)
    assert.deepEqual(f.requests[1],{action,thread:A,revision:rev(1),id:item().id,accept:true})
    await tick()
    target.fire('click')
    assert.equal(f.requests.length,2)
    assert.ok(f.body().includes(state))
  }
})

test('退回纠正与完成后纠正分开；按 Unicode 计数，不允许空纠正或带纠正的同意',async()=>{
  const f=fixture()
  await f.start()
  f.type('请保留原接口')
  assert.ok(f.button('同意写入').disabled)
  await f.click('同意写入')
  assert.equal(f.requests.length,1)
  await f.click('退回并纠正')
  assert.deepEqual(f.requests[1],{action:'reject',thread:A,revision:rev(1),id:item().id,accept:true,feedback:'请保留原接口'})
  assert.match(f.body(),/你的纠正.*请保留原接口/)
  await f.click('纠正此项')
  assert.equal(f.input().value,'')
  for(const text of ['   ','x'.repeat(501)]){
    f.type(text)
    await f.click('提交纠正')
    assert.equal(f.requests.length,2)
  }
  const text='🔍'.repeat(500)
  f.type(' '+text+' ')
  assert.match(f.body(),/500 \/ 500/)
  await f.click('提交纠正')
  assert.deepEqual(f.requests.at(-1),{action:'correct',thread:A,revision:rev(1),id:item().id,accept:true,feedback:text})
  assert.ok(!f.button('纠正此项'))
  assert.ok(!f.button('同意写入'))
})

test('草稿按会话和票据隔离，轮询、收起、切换、提交失败后都保留，不隐式重放',async()=>{
  const f=fixture()
  await f.start()
  f.type('不用改调用方')
  const input=f.input()
  await f.poll()
  assert.equal(f.input(),input)
  await f.click('改动审查');await f.click('改动审查')
  assert.equal(f.input().value,'不用改调用方')
  await f.switch(B,data(B))
  assert.equal(f.input().value,'')
  f.type('另一会话')
  await f.switch(A,data())
  assert.equal(f.input().value,'不用改调用方')
  f.result.items.push(item('waiting','2'))
  await f.poll()
  assert.equal(f.input().value,'不用改调用方')
  await f.click('下一条')
  assert.equal(f.input().value,'')
  await f.click('上一条')
  assert.equal(f.input().value,'不用改调用方')
  f.handle=()=>{throw Error('内部栈和路径不应显示')}
  await f.click('退回并纠正')
  assert.match(f.body(),/已保留草稿/)
  assert.doesNotMatch(f.body(),/内部栈/)
  assert.ok(f.button('退回并纠正').disabled)
  assert.equal(f.timers.size,0)
  f.handle=null
  await f.click('刷新')
  assert.equal(f.input().value,'不用改调用方')
  assert.equal(f.requests.filter(r=>r.action==='reject').length,1)
  await f.switch(B,data(B))
  assert.equal(f.input().value,'另一会话')
})

test('切走会话立即拒用旧控件，迟到的读写回包与旧版本不污染当前会话',async()=>{
  const f=fixture()
  const pending=Promise.withResolvers()
  f.handle=()=>pending.promise
  await f.start()
  f.handle=null
  await f.switch(B,data(B,[item('waiting','b',{reason:'这是第二条会话'})]))
  pending.resolve(data());await tick()
  assert.match(f.body(),/这是第二条会话/)
  const old=f.button('同意写入')
  f.thread=A
  old.fire('click')
  assert.equal(f.requests.length,2)
  f.thread=B
  const save=Promise.withResolvers()
  f.handle=()=>save.promise
  await f.click('同意写入')
  assert.equal(f.requests.length,3)
  f.handle=null
  await f.switch(A,data())
  save.resolve(data(B,[item('confirmed','b')]))
  await tick()
  assert.match(f.body(),/待你确认/)
  assert.doesNotMatch(f.body(),/你已确认/)
  f.handle=()=>data(A,[item('confirmed')],{revision:rev(7)})
  await f.click('同意写入')
  assert.match(f.body(),/未确认操作结果/)
  assert.ok(f.button('同意写入').disabled)
})

test('只读刷新在途时用户决定优先；错配、重复票和未知状态不能冒认通过',async()=>{
  for(const invalid of [data(B),data(A,[item(),item()]),data(A,[item('allow')]),
      data(A,[item('waiting','x')]),data(A,[],{revision:'off'}),data(A,[],{wait:'true'}),
      data(A,[item()],{wait:false}),data(A,[item('waiting','1',{kind:'scope'})]),
      data(A,Array.from({length:33},(_,i)=>item('approved',String(i))))]){
    const f=fixture(invalid)
    await f.start()
    assert.ok(!f.rail())
    assert.equal(f.timers.size,0)
  }
  const f=fixture()
  await f.start()
  const delayed=Promise.withResolvers()
  f.handle=()=>delayed.promise
  await f.poll()
  f.handle=null
  await f.click('同意写入')
  delayed.resolve(data());await tick()
  assert.match(f.body(),/你已确认/)
  assert.ok(!f.button('同意写入'))
  assert.equal(f.timers.size,1)
})

test('同票审查结果回来时保留编辑位置；换到下一票不复用上一票成功提示',async()=>{
  const f=fixture(data(A,[item('checking')]))
  await f.start()
  await f.click('纠正此项')
  f.type('请保留测试。')
  f.input().setSelectionRange(2,4)
  f.result=data(A,[item('waiting')])
  await f.poll()
  assert.equal(f.input().value,'请保留测试。')
  assert.equal(f.input(),f.shadow.activeElement)
  assert.deepEqual([f.input().selectionStart,f.input().selectionEnd],[2,4])
  await f.click('退回并纠正')
  assert.match(f.body(),/已退回并提交纠正/)
  f.result.items.push(item('waiting','2'))
  await f.poll()
  await f.click('查看待确认项')
  assert.doesNotMatch(f.body(),/已退回并提交纠正/)
  assert.equal(f.input().value,'')
})
