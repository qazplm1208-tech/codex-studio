// 在合成设置页上运行原版侧栏的事件、筛选和保存队列，不接触宿主或真实配置。
'use strict'
const assert=require('node:assert/strict')
const fs=require('node:fs')
const path=require('node:path')
const test=require('node:test')
const vm=require('node:vm')
const source=fs.readFileSync(path.join(__dirname,'../crates/studio-rs/resources/sidebar.js'),'utf8')
function segment(from,to) {
  const start=source.indexOf(from), end=source.indexOf(to,start)
  assert.ok(start>=0 && end>start,'找不到侧栏实现：'+from)
  return source.slice(start,end)
}
const program=new vm.Script([
  ...['syncRevision','value','updateRevisionState','filterRevisions','clearRevisionFilter','focusRevisionFilter','focusSetting','reflectSetting','rememberSetting',
    'settingLocations','toggleSettingLocations','locateSetting','drainSettings','writeSetting','editSetting','act','render'].map(name=>{
      const start=source.indexOf('function '+name+'(')
      const prefix=source.slice(start-6,start)==='async '?'async ':''
      return prefix+segment('function '+name+'(','\n  }')+'\n  }'
    }),
  segment("    root.addEventListener('click',","    root.addEventListener('pointerover',"),
  segment("    document.addEventListener('keydown',e=>","    document.addEventListener('click',e=>"),
  'filterRevisions()'
].join('\n'))

function fixture() {
  const controls=new Map(), rows=[], events={}, calls=[]
  const scroll={scrollTop:0,getBoundingClientRect:()=>({bottom:400}),
    querySelector:()=>({getBoundingClientRect:()=>({bottom:42})})}
  const $=id=>controls.get(id)
  const root={activeElement:null,querySelector:()=>scroll,addEventListener:(type,fn)=>{events[type]=fn}}
  function element(id,props={}) {
    const el={id,dataset:{},hidden:false,focus(){root.activeElement=el},getBoundingClientRect:()=>({top:70,bottom:104}),
      closest(selector){
        if(selector==='#revision-list')return $('revision-list')
        if(selector==='[hidden],[inert]')return el.hidden || el.inert ? el : null
        if(selector==='button[data-bind],#copy-swarm' && el.type==='button' && el.dataset.bind)return el
        return null
      },
      hasAttribute:()=>false,setAttribute(){},removeAttribute(){},getAttribute:()=>id,
      matches:s=>s==='[data-bind]' && !!el.dataset.bind,reportValidity:()=>true,...props}
    controls.set(id,el)
    return el
  }
  for(const id of ['revision-filter','revision-clear','revision-count','appearance-settings','confirm','toast'])element(id)
  element('revision-list',{querySelectorAll:()=>rows})
  const query=element('revision-query',{type:'search',value:'',select(){this.selection=[0,this.value.length]}})
  const changed=element('revision-changed',{type:'checkbox',checked:false})
  $('revision-filter').contains=n=>[query,changed,$('revision-clear')].includes(n)
  const shown=()=>rows.filter(r=>!r.hidden).map(r=>r.dataset.revision)
  for(const [id,label,on,factory] of [
    ['B04','长任务答复风格',false,false], ['B05','追问时回查原话',true,false],
    ['B14','压缩收益观察',false,true], ['B20','反馈调节，依赖 B14',true,true],
    ['V01','浅色背景',false,false], ['X99','未知默认值',true,undefined],
    ['F07','分项回退筛选',true,true]
  ]) {
    const input=element('revision-'+id,{type:'checkbox',checked:on,defaultChecked:on,
      dataset:{bind:JSON.stringify({call:'studio_revision',args:{id,enabled:!on}})},
      getBoundingClientRect(){
        const top=shown().indexOf(id)*70-scroll.scrollTop
        return {top,bottom:top+21}
      }})
    if(id==='V01') input.getAttribute=()=> '浅色玻璃背景'
    rows.push({dataset:{revision:id,default:factory===undefined?'':String(factory)},
      textContent:id+' · '+label,contains:n=>n===input})
  }
  const context={root,$,signal:{},main:{contains:n=>$(n.id)===n},active:()=>true,route:'settings',
    document:{addEventListener:(type,fn)=>{events['doc-'+type]=fn}},backs:0,back(){context.backs++},
    saves:{version:0,pending:new Map(),patches:new Map(),errors:new Map(),running:0},
    locked:false,reading:null,suspended:false,showSaving(){},toast(){},glassRevision:()=>false,
    call(name,args){
      const {promise,resolve,reject}=Promise.withResolvers()
      calls.push({name,args:{...args},resolve:()=>resolve({items:[args]}),reject:()=>reject(Error('测试保存失败。'))})
      return promise
    }}
  program.runInNewContext(context)
  function fire(type,target,props={}) {
    let consumed=false
    events[type]({isTrusted:true,target,preventDefault(){consumed=true},stopImmediatePropagation(){},stopPropagation(){},...props})
    return consumed
  }
  function search(text){query.focus();query.value=text;fire('input',query)}
  function only(value){changed.focus();changed.checked=value;fire('input',changed)}
  function toggle(id){
    const node=$('revision-'+id)
    node.focus();node.checked=!node.checked
    fire('input',node);fire('change',node)
  }
  const esc=props=>fire('doc-keydown',root.activeElement,{key:'Escape',...props})
  return {$,element,root,context,query,changed,shown,search,only,toggle,esc,fire,calls}
}
const idle=()=>new Promise(resolve=>setImmediate(resolve))

test('编号不误匹配说明里的依赖；中文、全角、组合词和字面标点只筛当前列表',()=>{
  const f=fixture()
  assert.equal(f.$('revision-count').textContent,'共 7 项')
  for(const word of ['b14',' Ｂ１４　','压缩 收益','b14 观察']) {
    f.search(word)
    assert.deepEqual(f.shown(),['B14'])
  }
  f.search('B0')
  assert.deepEqual(f.shown(),['B04','B05'])
  f.search('<.*>')
  assert.deepEqual(f.shown(),[])
  assert.equal(f.$('revision-count').textContent,'没有匹配项')
  assert.equal(f.$('revision-clear').disabled,false)
  f.fire('click',f.$('revision-clear'))
  assert.equal(f.shown().length,7)
  assert.equal(f.root.activeElement,f.query)
  assert.equal(f.calls.length,0)
})

test('只看非默认项区分默认关、默认开、未知值和外观入口；Esc 只消费本区可清除的筛选',()=>{
  const f=fixture()
  f.only(true)
  assert.deepEqual(f.shown(),['B05','B14'])
  f.$('revision-V01').defaultChecked=true
  f.context.filterRevisions()
  assert.deepEqual(f.shown(),['B05','B14','V01'])
  f.search('玻璃')
  assert.deepEqual(f.shown(),['V01'])
  f.$('appearance-settings').hidden=true
  f.context.filterRevisions()
  assert.deepEqual(f.shown(),[])
  f.$('confirm').open=true
  assert.equal(f.esc(),false)
  f.$('confirm').open=false
  assert.equal(f.esc({isComposing:true}),false)
  assert.equal(f.esc({keyCode:229}),false)
  assert.equal(f.esc({isTrusted:false}),false)
  assert.equal(f.query.value,'玻璃')
  assert.equal(f.esc(),true)
  assert.equal(f.esc({repeat:true}),true)
  assert.equal(f.query.value,'')
  assert.equal(f.changed.checked,false)
  assert.equal(f.shown().length,6)
  assert.equal(f.context.backs,0)
  f.esc()
  assert.equal(f.context.backs,1)
  f.search('B05')
  f.root.activeElement={closest:()=>null}
  f.esc()
  assert.equal(f.context.backs,2)
  assert.equal(f.calls.length,0)
})

test('只根据保存确认更新结果，失败不吞条件；恢复默认不聚焦下一开关，也不发送筛选文本',async()=>{
  const f=fixture()
  f.only(true);f.search('回查原话')
  f.toggle('B05')
  assert.deepEqual(f.shown(),['B05'])
  f.calls[0].reject();await idle()
  assert.equal(f.$('revision-B05').checked,true)
  assert.deepEqual(f.shown(),['B05'])
  f.toggle('B05')
  f.calls[1].resolve();await idle()
  assert.deepEqual(f.shown(),[])
  assert.equal(f.root.activeElement,f.query)
  assert.equal(f.query.value,'回查原话')
  assert.equal(f.changed.checked,true)
  assert.deepEqual(f.calls.map(c=>[c.name,c.args]),Array(2).fill(['studio_revision',{id:'B05',enabled:false}]))
  f.search('')
  f.toggle('B14')
  f.calls[2].resolve();await idle()
  assert.equal(f.$('revision-count').textContent,'没有非默认项')
})

test('F07 自身关闭后列表完整、位置稳定；原开关可直接恢复，失败时不清空查询',async()=>{
  const f=fixture(), gate=f.$('revision-F07')
  f.search('f07')
  const top=gate.getBoundingClientRect().top
  f.toggle('F07');f.calls[0].reject();await idle()
  assert.deepEqual(f.shown(),['F07'])
  f.toggle('F07');f.calls[1].resolve();await idle()
  assert.equal(f.$('revision-filter').hidden,true)
  assert.equal(f.$('revision-count').hidden,true)
  assert.equal(f.shown().length,7)
  assert.equal(gate.getBoundingClientRect().top,top)
  f.toggle('F07');f.calls[2].resolve();await idle()
  assert.equal(f.$('revision-filter').hidden,false)
  assert.equal(f.query.value,'')
  assert.deepEqual(f.calls.map(c=>c.args.enabled),[false,false,true])
})

test('连续切换 F07，先到的回执不会吞掉仍在输入的查询',async()=>{
  const f=fixture()
  f.search('f07')
  f.toggle('F07');f.toggle('F07')
  f.calls[0].resolve();await idle()
  f.search('筛选')
  f.calls[1].resolve();await idle()
  assert.deepEqual(f.shown(),['F07'])
  assert.equal(f.query.value,'筛选')
  assert.deepEqual(f.calls.map(c=>c.args.enabled),[false,true])
})

function settingsView(enhanced=false) {
  const f=fixture(), c=f.context, reads=[]
  const gear=f.element('current-settings',{type:'button',dataset:{bind:JSON.stringify({to:'settings',set:{}})}})
  const actions=f.element('actions',{querySelector:s=>s.includes('.current')?gear:null})
  const from=f.element('old-settings',{closest:s=>s==='#actions'?actions:null})
  f.element('nav',{querySelector:()=>null})
  f.element('return')
  Object.assign(c,{
    generation:0,poll:null,clearTimeout(){},paused:false,feedbackEnabled:false,returnEnabled:false,returnEpoch:0,
    enhanced,tabPlaces:new Map(),state:{},lastMarkup:'',host:f.element('host'),appearance:{render(){}},
    revealTab(){},position:()=>0,schedule(){},clearProgress(){},status(){},progress(){},toast(message){if(message)assert.fail(message)},
    async readView(_,args){
      reads.push(JSON.parse(JSON.stringify(args)))
      return {html:'测试页',revisions:args.view==='settings'?'测试列表':'',feedbackEnabled:false,enhanced}
    },
    layout(dest){
      if(dest!==c.main)return
      f.query.value=''
      f.changed.checked=false
      f.root.activeElement=null
    }
  })
  c.document.createElement=()=>({})
  c.main.querySelector=()=>null
  c.main.prepend=c.main.setAttribute=()=>{}
  c.main.contains=n=>n!==gear && n!==from && f.$(n.id)===n
  return {f,c,reads,gear,from}
}
test('同一设置页重绘保留条件；切到其他页再返回即清空，读请求不带搜索词和筛选状态',async()=>{
  const {f,c,reads}=settingsView()
  f.only(true);f.search('回查原话')
  await c.render('settings',{})
  assert.deepEqual(f.shown(),['B05'])
  assert.equal(f.query.value,'回查原话')
  assert.equal(f.changed.checked,true)
  await c.render('home',{})
  await c.render('settings',{})
  assert.equal(f.query.value,'')
  assert.equal(f.changed.checked,false)
  assert.equal(f.shown().length,7)
  assert.deepEqual(reads,['settings','home','settings'].map(view=>({view,state:{reuse:false}})))
})

test('已打开设置时，齿轮上的 Enter 定位并选中已有查询；F02 关闭也不丢失键盘入口',async()=>{
  for(const enhanced of [true,false]){
    const {f,c,gear,from,reads}=settingsView(enhanced)
    c.route='home';from.focus()
    await c.render('settings',{})
    assert.equal(f.root.activeElement,gear)
    assert.equal(c.main.contains(gear),false,'原版齿轮在内容区之外')
    assert.match(gear.title,/Enter.*筛选/)
    assert.equal(f.fire('keydown',gear,{key:'Enter'}),true)
    assert.equal(f.root.activeElement,f.query)
    for(const word of ['回查原话','b14']){
      f.search(word);f.only(true);gear.focus()
      assert.equal(f.fire('keydown',gear,{key:'Enter'}),true)
      assert.equal(f.root.activeElement,f.query)
      assert.deepEqual(f.query.selection,[0,word.length])
      assert.equal(f.query.value,word)
      assert.equal(f.changed.checked,true)
    }
    assert.equal(reads.length,1)
    assert.equal(f.calls.length,0)
  }
})

test('F07 关闭后重进设置，齿轮 Enter 只聚焦恢复开关；解除后再用齿轮 Enter 回到筛选框',async()=>{
  const {f,c,gear,from}=settingsView(true), gate=f.$('revision-F07')
  f.toggle('F07');f.calls[0].resolve();await idle()
  c.route='home';from.focus()
  await c.render('settings',{})
  assert.match(gear.title,/Enter.*F07/)
  assert.equal(f.fire('keydown',gear,{key:'Enter'}),true)
  assert.equal(f.root.activeElement,gate)
  const visible=()=>gate.getBoundingClientRect().top>42 && gate.getBoundingClientRect().bottom<400
  assert.ok(visible())
  f.root.querySelector('.shell').scrollTop=0
  assert.equal(visible(),false)
  assert.equal(f.fire('keydown',gate,{key:'Enter'}),false)
  gear.focus()
  assert.equal(f.fire('keydown',gear,{key:'Enter'}),true)
  assert.ok(visible())
  assert.equal(gate.checked,false)
  assert.equal(f.calls.length,1)
  f.toggle('F07');f.calls[1].resolve();await idle()
  assert.match(gear.title,/Enter.*筛选/)
  gear.focus()
  assert.equal(f.fire('keydown',gear,{key:'Enter'}),true)
  assert.equal(f.root.activeElement,f.query)
  assert.equal(f.calls.length,2)
})

test('重复点击设置齿轮和独立刷新按钮仍可读页，不改筛选、不写入',async()=>{
  const {f,gear,reads}=settingsView()
  f.search('b14')
  const refresh=f.element('refresh',{type:'button',dataset:{bind:'{}'}})
  for(const button of [gear,refresh]){
    button.focus()
    assert.equal(f.fire('keydown',button,{key:' '}),false)
    f.fire('click',button)
    await idle()
    assert.equal(f.query.value,'b14')
  }
  assert.deepEqual(reads,Array(2).fill({view:'settings',state:{reuse:false}}))
  assert.equal(f.calls.length,0)
})

test('不截获原版 /；组合输入、编辑、其他按钮、弹窗、修饰键、其他页面均不响应齿轮定位',()=>{
  const {f,c,gear}=settingsView()
  const untouched=(node,props={},type='keydown')=>{
    const before=f.root.activeElement
    assert.equal(f.fire(type,node,{key:'Enter',...props}),false)
    assert.equal(f.root.activeElement,before)
  }
  f.search('b14')
  for(const node of [f.query,f.changed,f.element('refresh'),f.$('return'),f.$('revision-B14'),
      f.element('输入',{type:'text'}),f.element('数字',{type:'number'}),
      f.element('多行',{tag:'textarea'}),f.element('选择',{tag:'select'}),f.element('可编辑',{isContentEditable:true})]){
    node.focus();untouched(node);untouched(node,{key:'/'})
  }
  assert.equal(f.query.selection,undefined)
  gear.focus()
  for(const props of [{ctrlKey:true},{metaKey:true},{shiftKey:true},{altKey:true},{key:'f',ctrlKey:true},
      {key:'/',code:'Slash'},{key:'／'},{key:'?'},{key:'F3'},{isComposing:true},{keyCode:229},{repeat:true},
      {isTrusted:false},{defaultPrevented:true}])untouched(gear,props)
  for(const item of ['locked','reading','suspended']){c[item]=true;untouched(gear);c[item]=false}
  c.document.hidden=true;untouched(gear);c.document.hidden=false
  f.$('confirm').open=true;untouched(gear);f.$('confirm').open=false
  c.route='home';untouched(gear);c.route='settings'
  for(const item of ['disabled','hidden','inert']){f.query[item]=true;untouched(gear);f.query[item]=false}
  f.root.activeElement=null
  untouched(gear)
  untouched(f.element('原版聊天输入框'),{key:'/'},'doc-keydown')
  assert.equal(f.calls.length,0)
})

function ordinaryView(duplicate=false) {
  const f=fixture(), c=f.context, labels=[], items=[]
  let back
  const box=f.element('setting-locations',{hidden:true,
    replaceChildren(...parts){items.splice(0,items.length,...parts)},append(item){items.push(item)},
    contains:item=>items.includes(item),querySelector:()=>buttons()[0],querySelectorAll:()=>buttons()})
  const buttons=()=>items.filter(item=>item.dataset?.settingTarget)
  const keys=()=>buttons().map(item=>item.dataset.settingTarget)
  c.$=id=>id==='setting-return'?back:id==='setting-more'?items.find(item=>item.id===id):f.$(id)
  c.main.contains=node=>c.$(node.id)===node || items.includes(node)
  c.main.querySelectorAll=selector=>{
    assert.equal(selector,'label[data-setting-alias]')
    return labels
  }
  f.element('revision-F09',{type:'checkbox',checked:true,defaultChecked:true,
    dataset:{bind:JSON.stringify({call:'studio_revision',args:{id:'F09',enabled:false}})}})
  const focus=node=>{
    const old=f.root.activeElement
    if(old?.type==='number' && old.dataset.settingDraft)f.fire('change',old)
    f.root.activeElement=node
  }
  f.query.focus=()=>focus(f.query)
  c.document.createElement=()=>{
    const button=f.element('',{focus(){focus(this)},remove(){if(back===this)back=undefined}})
    return button
  }
  const aliases={deduplicate:'去重',routeMonitor:'路由监测',cacheDiagnostics:'未命中 缓存未命中',usageStats:'用量',autoBackup:'备份'}
  const settings=require('../crates/studio-rs/resources/settings.json')
  for(const section of settings.layout)for(const {property:id} of section.items){
    if(!id)continue
    const spec=settings.schema.properties[id]
    const group={querySelector:s=>s==='h2'?{textContent:section.title}:null}
    const field={append(item){back=item}}
    const label={htmlFor:id,textContent:spec.title,dataset:{settingAlias:aliases[id]||''},
      closest:s=>s==='section'?group:null,parentElement:{parentElement:field}}
    const row={querySelector:s=>s==='label[data-setting-alias]'?label:null,firstElementChild:field}
    labels.push(label)
    const input=f.element(id,{type:{boolean:'checkbox',integer:'number',string:'select-one'}[spec.type],
      dataset:{bind:JSON.stringify({call:'studio_settings_update',setting:id})},closest:s=>s==='.row'?row:null})
    if(id==='quotaFloor')input.value=input.defaultValue='10'
    else Object.defineProperty(input,'value',{get(){assert.fail('定位不得读取普通设置的值')}})
    Object.defineProperty(row,'textContent',{get(){assert.fail('定位不得读取整行、路径或配置说明')}})
  }
  if(duplicate)for(const label of labels.slice(0,2))label.textContent='重名选项'
  const press=props=>f.fire('keydown',f.root.activeElement,{key:'Enter',...props})
  return {f,c,box,keys,buttons,press,back:()=>back}
}

test('F09 只匹配公开标题、组名和固定别名，编号保持唯一，不计入非默认项',()=>{
  const {f,box,keys}=ordinaryView()
  for(const [word,id] of [['缩短重复的工具结果','deduplicate'],['去重','deduplicate'],['路由监测','routeMonitor'],
    ['未命中','cacheDiagnostics'],['用量','usageStats'],['备份','autoBackup'],['缓存 去重','deduplicate']]){
    f.search(word)
    assert.equal(keys()[0],id)
    assert.ok(keys().length<=3)
  }
  f.search('缓存与工具结果')
  assert.equal(keys().length,3)
  f.search('b14')
  assert.deepEqual(f.shown(),['B14'])
  assert.equal(box.hidden,true)
  for(const word of ['gpt-6.3-astra','probeModel','C:\\文档\\私人位置','清理统计索引','不会匹配的文字','']){
    f.search(word);assert.deepEqual(keys(),[])
  }
  f.search('去重')
  assert.match(f.$('revision-count').textContent,/分项 0 \//)
  f.only(true);assert.equal(box.hidden,true)
  f.only(false);assert.deepEqual(keys(),['deduplicate'])
  assert.equal(f.calls.length,0)
})

test('F09 唯一结果可按 Enter 定位，按住不激活目标；返回时选中原词，Esc 仍清条件',()=>{
  const {f,press,back}=ordinaryView()
  for(const [query,id] of [['去重','deduplicate'],['自动订阅抽测','autoProbe'],['不打扰工作','quietComputer'],['桌面性能模式','performanceMode']]){
    f.search(query)
    for(const extra of [{isComposing:true},{keyCode:229},{ctrlKey:true},{isTrusted:false}])assert.equal(press(extra),false)
    assert.equal(f.root.activeElement,f.query)
    assert.equal(press(),true)
    assert.equal(f.root.activeElement,f.$(id))
    assert.equal(press({repeat:true}),true)
    f.fire('click',back())
    assert.equal(f.root.activeElement,f.query)
    assert.deepEqual(f.query.selection,[0,query.length])
    assert.equal(f.query.value,query)
    assert.equal(back(),undefined)
    f.esc()
    assert.equal(f.query.value,'')
  }
  assert.equal(f.calls.length,0)
})

test('F09 多个同名结果先停在候选；重复 Enter 不代选，输入变化后旧按钮无法再定位',()=>{
  const {f,buttons,press}=ordinaryView(true)
  f.search('重名选项')
  const first=buttons()[0], second=buttons()[1]
  assert.equal(press(),true)
  assert.equal(f.root.activeElement,first)
  assert.equal(press({repeat:true}),true)
  assert.equal(f.root.activeElement,first)
  f.fire('click',second)
  assert.equal(f.root.activeElement,f.$('usageRetentionDays'))
  f.search('备份')
  f.fire('click',first)
  assert.equal(f.root.activeElement,f.query)
  assert.equal(f.calls.length,0)
})

test('F09 数字编辑通过鼠标或 Shift+Tab 返回不提交，草稿只留在本页原控件',()=>{
  for(const keyboard of [true,false]){
    const {f,back,press}=ordinaryView()
    f.search('剩余额度保护线');press()
    const number=f.$('quotaFloor')
    assert.equal(f.root.activeElement,number)
    number.value='33'
    f.fire('input',number)
    assert.match(back().textContent,/暂不保存/)
    if(keyboard){
      assert.equal(press({key:'Tab',shiftKey:true}),true)
      assert.equal(f.root.activeElement,back())
    }else assert.equal(f.fire('pointerdown',back(),{button:0}),true)
    f.fire('click',back())
    assert.equal(f.root.activeElement,f.query)
    assert.equal(number.value,'33')
    assert.equal(number.defaultValue,'10')
    assert.equal(f.calls.length,0)
  }
})

test('F09 可单独回退，F07 关闭时也不保留普通设置位置',async()=>{
  const {f,box,keys}=ordinaryView()
  f.search('F09');f.toggle('F09');f.search('去重')
  f.calls[0].resolve();await idle()
  assert.equal(box.hidden,true)
  assert.equal(f.$('revision-filter').hidden,false)
  f.search('F09');f.toggle('F09');f.search('去重')
  f.calls[1].resolve();await idle()
  assert.deepEqual(keys(),['deduplicate'])
  f.search('F07');f.toggle('F07');f.search('去重')
  f.calls[2].resolve();await idle()
  assert.equal(box.hidden,true)
  assert.equal(f.query.value,'')
  assert.equal(f.$('revision-F09').checked,true)
  assert.deepEqual(f.calls.map(c=>c.args.id),['F09','F09','F07'])
})

test('F09 命中超过三项按 ↓ 找到展开按钮，12 个位置均可往返，收起后不留隐藏候选',()=>{
  const {f,c,keys,buttons,press,back}=ordinaryView()
  f.search('缓存与工具结果')
  const more=()=>c.$('setting-more')
  assert.equal(more().textContent,'显示其余 9 项')
  for(const bad of [{isComposing:true},{keyCode:229},{shiftKey:true},{ctrlKey:true},{altKey:true},{repeat:true}]){
    assert.equal(press({key:'ArrowDown',...bad}),false)
    assert.equal(f.root.activeElement,f.query)
  }
  assert.equal(press({key:'ArrowDown'}),true)
  assert.equal(f.root.activeElement,more())
  assert.equal(press({repeat:true}),true)
  assert.equal(keys().length,3)
  f.fire('click',more())
  assert.equal(f.root.activeElement,buttons()[3])
  assert.equal(press({repeat:true}),true)
  assert.equal(more().textContent,'收起')
  assert.equal(new Set(keys()).size,12)
  for(const [index,key] of keys().entries()){
    f.fire('click',buttons()[index])
    assert.equal(f.root.activeElement,f.$(key))
    f.fire('click',back())
    assert.equal(f.root.activeElement,f.query)
    assert.equal(keys().length,12)
  }
  press({key:'ArrowDown'})
  f.fire('click',more())
  assert.equal(f.root.activeElement,more())
  assert.equal(keys().length,3)
  f.fire('click',more())
  f.esc()
  assert.equal(keys().length,0)
  assert.equal(more(),undefined)
  assert.equal(f.calls.length,0)
})

test('F09 展开后改词、切换非默认或按编号搜索都会还原；三项以内不接管方向键',()=>{
  const {f,c,keys,press}=ordinaryView(), more=()=>c.$('setting-more')
  f.search('用量统计')
  assert.equal(more().textContent,'显示其余 1 项')
  f.fire('click',more());assert.equal(keys().length,4)
  f.search('路由与速度')
  assert.equal(keys().length,3)
  assert.equal(more().textContent,'显示其余 6 项')
  f.fire('click',more());f.only(true)
  assert.equal(more(),undefined)
  f.only(false);assert.equal(keys().length,3)
  for(const word of ['更新和备份','去重','B14','无此匹配']){
    f.search(word)
    assert.equal(more(),undefined)
    assert.equal(press({key:'ArrowDown'}),false)
    assert.equal(f.root.activeElement,f.query)
  }
  assert.equal(f.calls.length,0)
})
