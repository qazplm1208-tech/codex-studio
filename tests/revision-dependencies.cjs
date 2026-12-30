// 合成控件只提供浏览器接口；筛选、定位、保存确认和状态联动均执行原版侧栏代码。
'use strict'
const test=require('node:test')
const assert=require('node:assert/strict')
const fs=require('node:fs')
const path=require('node:path')
const vm=require('node:vm')
const source=fs.readFileSync(path.join(__dirname,'../crates/studio-rs/resources/sidebar.js'),'utf8')
function segment(start,end) {
  const a=source.indexOf(start), b=source.indexOf(end,a)
  assert.ok(a>0 && b>a,'缺少原版侧栏函数：'+start)
  return source.slice(a,b)
}
const program=new vm.Script([
  ...['implicitUsage','revisionHint','updateRevisionState','filterRevisions','clearRevisionFilter','focusSetting',
    'locateDependency','syncRevision','reflectSetting','rememberSetting','value','act','editSetting',
    'writeSetting','drainSettings'].map(name=>{
      const start='function '+name+'(', at=source.indexOf(start)
      return (source.slice(at-6,at)==='async '?'async ':'')+segment(start,'\n  }')+'\n  }'
    }),
  segment("    root.addEventListener('click',","    root.addEventListener('keydown',"),
  'updateRevisionState()'
].join('\n'))
const paths=[['revision-B11'],['revision-B12','subagentTools']]
const rules={
  B12:{keys:['taskMemory','subagentTools'],status:'已开启，阶段记录暂停。'},
  B14:{keys:['usageStats','cacheDiagnostics','taskMemory'],paths},
  B18:{keys:['taskMemory'],paths},
  B20:{keys:['revision-B14','usageStats','cacheDiagnostics','routeMonitor','taskMemory'],paths},
  B23:{keys:['revision-B17']}, B24:{keys:['revision-B17','deduplicate']},
  B25:{keys:['revision-B17']}, B26:{keys:['workspaceRead','deduplicate']},
  V02:{keys:['revision-V01'],appearance:true},
  V03:{keys:['revision-V01','revision-V02'],appearance:true},
  F04:{keys:['revision-V01'],appearance:true}
}
const idle=()=>new Promise(resolve=>setImmediate(resolve))
function fixture(initial={},spec=rules) {
  const fields=new Map(), rows=[], slots=[], listeners={}, writes=[], messages=[]
  const $=id=>fields.get(id), name=key=>/^[A-Z]\d+$/.test(key)?'revision-'+key:key
  const shell={scrollTop:0,getBoundingClientRect:()=>({bottom:500}),
    querySelector:()=>({getBoundingClientRect:()=>({bottom:45})})}
  const root={activeElement:null,querySelector:()=>shell,addEventListener:(kind,run)=>{listeners[kind]=run}}
  function el(id,props={}) {
    const attrs=new Map()
    const node={id,hidden:false,dataset:{},setAttribute:(k,v)=>attrs.set(k,v),
      getAttribute:k=>attrs.get(k)??(k==='aria-label'?id:null),removeAttribute:k=>attrs.delete(k),
      hasAttribute:k=>attrs.has(k),matches:s=>s==='[data-bind]' && !!node.dataset.bind,
      reportValidity:()=>true,focus(){root.activeElement=node},
      closest(selector){
        if(selector==='[data-revision]')return node.row
        if(selector==='[data-dependencies]')return node.slot
        if(selector==='[hidden],[inert]' && (node.hidden || node.row?.hidden || node.slot?.hidden))return node
        return null
      },
      getBoundingClientRect(){
        const top=(node.row ? rows.filter(r=>!r.hidden).indexOf(node.row)*80+50 : 2200)-shell.scrollTop
        return {top,bottom:top+22}
      },...props}
    if(id)fields.set(id,node)
    return node
  }
  const list=el('revision-list',{querySelectorAll:s=>s==='[data-dependencies]' ? slots : rows})
  const query=el('revision-query',{value:''})
  el('revision-changed',{checked:false})
  for(const id of ['confirm','toast','revision-filter','revision-count','revision-clear','appearance-settings'])el(id)
  $('revision-filter').hidden=true
  $('revision-filter').contains=n=>[query,$('revision-changed'),$('revision-clear')].includes(n)
  for(const key of ['B03','B11','B12','B14','B17','B18','B20','B23','B24','B25','B26','V01','V02','V03','F04','F07','F08',
      'F09','B27','B28','B29','B31','B32','F03','usageStats','cacheDiagnostics','routeMonitor','taskMemory','subagentTools','workspaceRead','deduplicate']) {
    const id=name(key), def=!['V01','B29','B31','B32'].includes(key), on=initial[key]??def
    const item=el(id,{type:'checkbox',checked:on,defaultChecked:on})
    if (id==='usageStats') item.setAttribute('aria-label','后台用量统计')
    const action=id===key?{call:'studio_settings_update',setting:key}:{call:'studio_revision',args:{id:key,enabled:!on}}
    item.dataset.bind=JSON.stringify(action)
    if(key===id)continue
    const row=el('',{dataset:{revision:key,default:String(def)},textContent:key,contains:n=>n?.row===row})
    rows.push(row)
    if(key!=='V01')item.row=row
    el('revision-tip-'+key,{textContent:'原有说明 '+key})
    if(!spec[key])continue
    const slot=el('revision-needs-'+key,{row,hidden:true,dataset:{dependencies:JSON.stringify(spec[key])},
      parts:[],replaceChildren(){this.parts=[]},append(part){
        this.parts.push(part)
        if(typeof part!=='string')Object.assign(part,{slot,row})
      }})
    slots.push(slot)
  }
  const ctx={root,$,signal:{},route:'settings',active:()=>true,locked:false,reading:null,suspended:false,
    main:{contains:n=>n.slot ? n.slot.parts.includes(n) : $(n.id)===n},document:{createElement:()=>el('')},
    saves:{pending:new Map(),errors:new Map(),patches:new Map(),running:0,version:0},
    appearance:{locate:()=>$('revision-V01').focus(),saveGlass(){}},glassRevision:()=>false,
    toast:msg=>messages.push(msg),showSaving(){},call(method,args){
      const done=Promise.withResolvers()
      writes.push({method,args:{...args},ok:()=>done.resolve({items:[args],values:args.set}),
        fail:()=>done.reject(Error('合成保存失败。'))})
      return done.promise
    }}
  program.runInNewContext(ctx)
  function fire(kind,target,isTrusted=true){
    listeners[kind]({target,isTrusted,stopPropagation(){}})
  }
  function search(value){query.focus();query.value=value;fire('input',query)}
  function toggle(key){
    const input=$(name(key))
    input.focus();input.checked=!input.checked
    fire('input',input);fire('change',input)
  }
  const hint=id=>$('revision-needs-'+id)
  const button=(id,key)=>hint(id).parts.find(x=>x?.dataset?.dependency===name(key))
  const keys=id=>hint(id).parts.flatMap(x=>x?.dataset?.dependency?[x.dataset.dependency]:[])
  const text=id=>hint(id).parts.map(x=>x.textContent??x).join('')
  const shown=()=>rows.filter(r=>!r.hidden).map(r=>r.dataset.revision)
  return {$,ctx,root,list,shell,writes,messages,search,toggle,hint,button,keys,text,shown,
    click:(button,trusted=true)=>fire('click',button,trusted)}
}

test('F08 只显示已开但被阻断的项，B23/B24/B25 需 B17；B26 不依赖 B03 或 B17',()=>{
  const f=fixture({B17:false,B03:false,B23:false})
  assert.equal(f.hint('B23').hidden,true)
  assert.deepEqual(f.keys('B24'),['revision-B17'])
  assert.deepEqual(f.keys('B25'),['revision-B17'])
  assert.equal(f.hint('B26').hidden,true)
  assert.match(f.text('B24'),/已开启，暂未生效/)
  assert.equal(f.$('revision-B24').getAttribute('aria-describedby'),'revision-tip-B24 revision-needs-B24')
  const g=fixture({deduplicate:false,workspaceRead:false})
  assert.deepEqual(g.keys('B24'),['deduplicate'])
  assert.deepEqual(g.keys('B26'),['workspaceRead','deduplicate'])
  assert.ok(g.hint('B23').hidden && g.hint('B25').hidden)
  assert.equal(g.writes.length,0)
})

test('按编号唯一命中；定位被过滤的分项只临时另显，普通设置只聚焦，不会触发保存',()=>{
  const f=fixture({B17:false,deduplicate:false})
  f.search('b24')
  assert.deepEqual(f.shown(),['B24'])
  const button=f.button('B24','B17')
  assert.equal(button.type,'button')
  assert.equal(button.dataset.bind,undefined)
  f.click(button,false)
  assert.deepEqual(f.shown(),['B24'])
  f.click(button)
  assert.equal(f.root.activeElement,f.$('revision-B17'))
  assert.equal(f.$('revision-query').value,'b24')
  assert.deepEqual(f.shown(),['B17','B24'])
  assert.match(f.$('revision-count').textContent,/^1 \/ .*另显示 B17/)
  f.search('B24')
  assert.deepEqual(f.shown(),['B24'])
  f.click(f.button('B24','deduplicate'))
  assert.equal(f.root.activeElement,f.$('deduplicate'))
  assert.ok(f.shell.scrollTop>0)
  assert.equal(f.$('deduplicate').checked,false)
  assert.equal(f.$('revision-B17').checked,false)
  assert.equal(f.writes.length,0)
})

test('阶段主会话和子代理是备选项，B20 还要 B14、统计和路由，不依赖 B18',()=>{
  const f=fixture({B11:false,B12:true,subagentTools:false,routeMonitor:false,B18:false})
  assert.deepEqual(f.keys('B20'),['routeMonitor','revision-B11','subagentTools'])
  assert.match(f.text('B20'),/至少.*B11 或 子代理工具/)
  assert.match(f.text('B12'),/阶段记录暂停/)
  const g=fixture({B11:false,B12:true,B18:false})
  assert.ok(g.hint('B20').hidden && g.hint('B14').hidden)
  const h=fixture({B14:false,usageStats:false,cacheDiagnostics:false,B11:true,subagentTools:false})
  assert.deepEqual(h.keys('B20'),['revision-B14','usageStats','cacheDiagnostics'])
  assert.ok(h.hint('B14').hidden)
})

test('等待回执和保存失败不冒认开启；乱序回执只更新各自的依赖，重新开启受阻项会提示',async()=>{
  const f=fixture({B17:false,deduplicate:false})
  f.toggle('B17');f.toggle('deduplicate')
  assert.deepEqual(f.keys('B24'),['revision-B17','deduplicate'])
  f.writes[1].ok();await idle()
  assert.deepEqual(f.keys('B24'),['revision-B17'])
  const current=f.button('B24','B17')
  f.writes[0].fail();await idle()
  assert.equal(f.button('B24','B17'),current)
  assert.equal(f.$('revision-B17').checked,false)
  f.toggle('B17');f.writes[2].ok();await idle()
  assert.ok(f.hint('B24').hidden)
  assert.equal(f.$('revision-B24').getAttribute('aria-describedby'),'revision-tip-B24')
  f.toggle('B17');f.writes[3].ok();await idle()
  f.toggle('B24');f.writes[4].ok();await idle()
  assert.ok(f.hint('B24').hidden)
  f.toggle('B24');f.writes[5].ok();await idle()
  assert.match(f.messages.at(-1),/B24.*依赖条件尚未满足/)
  assert.equal(f.$('revision-B17').checked,false)
})

test('F07 和 F08 独立关闭、恢复；旧定位按钮失效，不改变其他偏好',async()=>{
  const f=fixture({B17:false,F07:false})
  assert.equal(f.$('revision-filter').hidden,true)
  const old=f.button('B24','B17')
  f.click(old)
  assert.equal(f.root.activeElement,f.$('revision-B17'))
  f.toggle('F08');f.writes[0].ok();await idle()
  assert.equal(f.hint('B24').hidden,true)
  assert.equal(f.text('B24'),'')
  f.click(old)
  assert.equal(f.root.activeElement,f.$('revision-F08'))
  f.toggle('F07');f.writes[1].ok();await idle()
  f.search('B24')
  assert.deepEqual(f.shown(),['B24'])
  assert.equal(f.hint('B24').hidden,true)
  f.search('F08');f.toggle('F08');f.search('B24');f.writes[2].ok();await idle()
  f.search('F08');f.toggle('F08');f.search('B24')
  f.click(f.button('B24','B17'))
  assert.deepEqual(f.shown(),['B17','B24'])
  f.writes[3].ok();await idle()
  assert.deepEqual(f.shown(),['B24'])
  assert.equal(f.$('revision-query').value,'B24')
  assert.deepEqual(f.writes.map(x=>x.args.id),['F08','F07','F08','F08'])
})

test('外观仍只有一个 V01 开关；不可用时不提供假入口，V03 保持独立选择',()=>{
  const f=fixture({V02:false})
  assert.deepEqual(f.keys('V03'),['revision-V01','revision-V02'])
  assert.deepEqual(f.keys('F04'),['revision-V01'])
  f.search('V03')
  f.click(f.button('V03','V01'))
  assert.equal(f.root.activeElement,f.$('revision-V01'))
  assert.equal(f.$('revision-V03').checked,true)
  f.$('appearance-settings').hidden=true
  f.ctx.updateRevisionState()
  assert.equal(f.hint('V03').hidden,true)
  assert.equal(f.writes.length,0)
})

test('旧配置未明确开启用量：只定位默认勾选项，拒绝保存后保持提示，成功确认才更新状态',async()=>{
  const f=fixture({},{
    B14:{...rules.B14,usageRecorded:false},B23:{...rules.B23,blocked:'归档已关闭。'}
  })
  assert.match(f.text('B23'),/归档已关闭/)
  assert.deepEqual(f.keys('B23'),[])
  assert.match(f.text('B14'),/旧配置未明确开启用量记录，开关当前显示默认值。查看后台用量统计（只定位，手动切换才会保存）/)
  assert.doesNotMatch(f.text('B14'),/定位未开启项/)
  assert.deepEqual(f.keys('B14'),['usageStats'])
  const link=f.button('B14','usageStats')
  f.click(link)
  assert.equal(f.root.activeElement,f.$('usageStats'))
  assert.ok(f.$('usageStats').checked)
  assert.equal(f.writes.length,0)
  f.toggle('usageStats');f.writes[0].fail();await idle()
  assert.match(f.text('B14'),/开关当前显示默认值/)
  f.toggle('usageStats');f.writes[1].ok();await idle()
  assert.deepEqual(f.keys('B14'),['usageStats'])
  assert.match(f.text('B14'),/定位未开启项：后台用量统计/)
  assert.doesNotMatch(f.text('B14'),/默认值/)
  f.toggle('usageStats');f.writes[2].ok();await idle()
  assert.equal(f.hint('B14').hidden,true)
  f.click(link)
  assert.equal(f.writes.length,3)
})

test('切换 F08、查看 B20 的缺省用量提示均不写用量；普通依赖仍只允许定位已关闭项',async()=>{
  const f=fixture({routeMonitor:false},{B20:{...rules.B20,usageRecorded:false}})
  assert.deepEqual(f.keys('B20'),['usageStats','routeMonitor'])
  f.click(f.button('B20','usageStats'))
  assert.equal(f.root.activeElement,f.$('usageStats'))
  f.toggle('F08');f.writes[0].ok();await idle()
  assert.equal(f.hint('B20').hidden,true)
  f.toggle('F08');f.writes[1].ok();await idle()
  assert.match(f.text('B20'),/旧配置未明确开启用量记录/)
  f.click(f.button('B20','usageStats'))
  assert.equal(f.root.activeElement,f.$('usageStats'))
  assert.ok(f.$('usageStats').checked)
  assert.deepEqual(f.writes.map(w=>[w.method,w.args]),[
    ['studio_revision',{id:'F08',enabled:false}],['studio_revision',{id:'F08',enabled:true}]
  ])
  f.$('routeMonitor').defaultChecked=true
  f.click(f.button('B20','routeMonitor'))
  assert.equal(f.root.activeElement,f.$('usageStats'))
})

test('缺失控制项不推断关闭；错配、已过期或被弹窗挡住的定位不抢焦点',()=>{
  const f=fixture({B17:false,taskMemory:false},{B24:{keys:['revision-B17','unknown']}})
  f.search('B24')
  const link=f.button('B24','B17')
  assert.deepEqual(f.keys('B24'),['revision-B17'])
  f.$('confirm').open=true
  f.click(link)
  f.$('confirm').open=false
  link.dataset.dependency='taskMemory'
  f.click(link)
  link.dataset.dependency='revision-B17'
  f.$('revision-B17').defaultChecked=true
  f.click(link)
  assert.equal(f.root.activeElement,f.$('revision-query'))
  assert.deepEqual(f.shown(),['B24'])
  assert.equal(f.writes.length,0)
})

test('F07 关闭时 F08 仍能从已开启的 F09 定位原筛选开关，不会代为恢复',()=>{
  const f=fixture({F07:false},{F09:{keys:['revision-F07']}})
  assert.deepEqual(f.keys('F09'),['revision-F07'])
  f.click(f.button('F09','F07'))
  assert.equal(f.root.activeElement,f.$('revision-F07'))
  assert.equal(f.$('revision-F07').checked,false)
  assert.equal(f.$('revision-F09').checked,true)
  assert.equal(f.writes.length,0)
})

test('高风险命令保护暂停时，从 B28 只定位 B27，不代为改变保护范围或任一开关',()=>{
  const f=fixture({B27:false},{B28:{keys:['revision-B27']}})
  f.search('B28')
  assert.deepEqual(f.shown(),['B28'])
  f.click(f.button('B28','B27'))
  assert.deepEqual(f.shown(),['B27','B28'])
  assert.equal(f.root.activeElement,f.$('revision-B27'))
  assert.equal(f.$('revision-B27').checked,false)
  assert.equal(f.$('revision-B28').checked,true)
  assert.equal(f.writes.length,0)
})

test('背景同步和拦截复核只定位缺失的保护，关闭一项不影响另一项',()=>{
  const rule={keys:['revision-B27','revision-B28']}
  for(const [id,other] of [['B31','B32'],['B32','B31']]){
    const f=fixture({B27:false,B28:false,[id]:true},{B31:rule,B32:rule})
    assert.ok(f.hint(other).hidden)
    assert.deepEqual(f.keys(id),rule.keys)
    f.search(id)
    f.click(f.button(id,'B28'))
    assert.equal(f.root.activeElement,f.$('revision-B28'))
    assert.deepEqual(f.shown(),['B28',id])
    assert.equal(f.$('revision-'+id).checked,true)
    assert.equal(f.$('revision-'+other).checked,false)
    assert.equal(f.writes.length,0)
  }
})

test('B31、B32 默认关闭，只在开启后列入非默认项，关回后保留筛选且不改 B29',async()=>{
  const rule={keys:['revision-B27','revision-B28']}
  const f=fixture({},{B31:rule,B32:rule})
  for(const id of ['B31','B32']){
    assert.equal(f.$('revision-'+id).checked,false)
    assert.ok(f.hint(id).hidden)
    f.toggle(id);f.writes.at(-1).ok();await idle()
  }
  f.toggle('revision-changed')
  assert.deepEqual(f.shown(),['B31','B32'])
  for(const id of ['B31','B32']){
    f.toggle(id)
    assert.ok(f.shown().includes(id),'等待保存时不应提前隐藏')
    f.writes.at(-1).ok();await idle()
    assert.ok(!f.shown().includes(id))
  }
  assert.deepEqual(f.shown(),[])
  assert.equal(f.$('revision-changed').checked,true)
  assert.equal(f.$('revision-B29').checked,false)
  assert.deepEqual(f.writes.map(w=>w.args),[
    {id:'B31',enabled:true},{id:'B32',enabled:true},{id:'B31',enabled:false},{id:'B32',enabled:false}
  ])
})

test('B29 默认关，反馈入口关闭时只定位 F03，不打开联网或自动恢复',()=>{
  const spec={B29:{keys:['revision-F03']}}
  const off=fixture({F03:false},spec)
  assert.ok(off.hint('B29').hidden)
  const f=fixture({F03:false,B29:true},spec)
  f.search('B29')
  f.click(f.button('B29','F03'))
  assert.deepEqual(f.shown(),['B29','F03'])
  assert.equal(f.root.activeElement,f.$('revision-F03'))
  assert.equal(f.$('revision-F03').checked,false)
  assert.equal(f.$('revision-B29').checked,true)
  assert.equal(f.writes.length,0)
})

test('设置页 B29 每次开启都要明确确认，取消及缺少确认说明不写入，关闭不再确认',async()=>{
  const f=fixture()
  const node=f.$('revision-B29'), action=JSON.parse(node.dataset.bind)
  let allow=false
  const dialogs=[]
  f.ctx.ask=async prompt=>{dialogs.push(prompt);return allow}
  f.toggle('B29');await idle()
  assert.equal(node.checked,false)
  assert.equal(f.writes.length,0)
  assert.equal(dialogs.length,0)
  action.confirm=['开启 AI 工具评价？','仅在本机统计，评分可能占用少量工具调用，不会自动提交。','开启本机统计']
  node.dataset.bind=JSON.stringify(action)
  f.toggle('B29');await idle()
  assert.equal(node.checked,false)
  assert.equal(f.writes.length,0)
  allow=true
  f.toggle('B29');await idle()
  assert.deepEqual(f.writes[0].args,{id:'B29',enabled:true})
  f.writes[0].ok();await idle()
  f.toggle('B29');await idle()
  assert.deepEqual(f.writes[1].args,{id:'B29',enabled:false})
  f.writes[1].ok();await idle()
  assert.equal(dialogs.length,2)
  allow=false
  f.toggle('B29');await idle()
  assert.equal(dialogs.length,3)
  assert.equal(node.checked,false)
  assert.equal(f.writes.length,2)
})
