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
  ...['syncRevision','value','filterRevisions','clearRevisionFilter','reflectSetting','rememberSetting',
    'drainSettings','writeSetting','editSetting','act','render'].map(name=>{
      const start=source.indexOf('function '+name+'(')
      const prefix=source.slice(start-6,start)==='async '?'async ':''
      return prefix+segment('function '+name+'(','\n  }')+'\n  }'
    }),
  segment("    root.addEventListener('click',","    root.addEventListener('pointerover',"),
  segment("    document.addEventListener('keydown',e=>","    document.addEventListener('click',e=>"),
  'filterRevisions()'
].join('\n'))

function fixture() {
  const controls=new Map(), rows=[], events={}, calls=[], scroll={scrollTop:0}
  const $=id=>controls.get(id)
  const root={activeElement:null,querySelector:()=>scroll,addEventListener:(type,fn)=>{events[type]=fn}}
  function element(id,props={}) {
    const el={id,dataset:{},hidden:false,focus(){root.activeElement=el},
      closest:selector=>selector==='#revision-list'?$('revision-list'):null,
      hasAttribute:()=>false,setAttribute(){},removeAttribute(){},getAttribute:()=>id,
      matches:s=>s==='[data-bind]' && !!el.dataset.bind,reportValidity:()=>true,...props}
    controls.set(id,el)
    return el
  }
  for(const id of ['revision-filter','revision-clear','revision-count','appearance-settings','confirm','toast'])element(id)
  element('revision-list',{querySelectorAll:()=>rows})
  const query=element('revision-query',{type:'search',value:''})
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
      getBoundingClientRect:()=>({top:shown().indexOf(id)*70-scroll.scrollTop})})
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

test('同一设置页重绘保留条件；切到其他页再返回即清空，读请求不带搜索词和筛选状态',async()=>{
  const f=fixture(), c=f.context, reads=[]
  for(const id of ['nav','return','actions'])f.element(id)
  Object.assign(c,{
    generation:0,poll:null,clearTimeout(){},paused:false,feedbackEnabled:false,returnEnabled:false,returnEpoch:0,
    tabPlaces:new Map(),state:{},lastMarkup:'',host:f.element('host'),appearance:{render(){}},
    revealTab(){},position:()=>0,schedule(){},clearProgress(){},status(){},progress(){},toast:assert.fail,
    async readView(_,args){
      reads.push(JSON.parse(JSON.stringify(args)))
      return {html:'测试页',revisions:args.view==='settings'?'测试列表':'',feedbackEnabled:false}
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
