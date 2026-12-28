'use strict'
// 宿主只提供浏览器消息和 DOM。本桥不统计数据、不决定图表和操作参数、不访问网络或文件。
;(()=>{
const $=id=>document.getElementById(id),pending=new Map(),main=$('main'),parentWindow=window.parent
let computerPage='',serial=0,origin='',ready=false,closed=false,route='',state={},generation=0,locked=false,poll,timer,observer
const send=fields=>parentWindow.postMessage({jsonrpc:'2.0',...fields},origin&&origin!=='null'?origin:'*')
function rpc(method,params,ms=240000){
 return new Promise((resolve,reject)=>{
   if(closed||parentWindow===window)return reject(Error('请从 Codex 的应用入口打开 Studio。'))
   const id=++serial
   const timeout=setTimeout(()=>{pending.delete(id);reject(Error('本机服务响应超时。'))},ms)
   pending.set(id,{resolve,reject,timeout});send({id,method,params})
 })
}
function theme(c={}){
 if(['dark','light'].includes(c.theme))document.documentElement.dataset.theme=c.theme
 for(const [k,v] of Object.entries({'--color-background-primary':'--bg','--color-text-primary':'--ink','--color-text-secondary':'--muted','--color-border-tertiary':'--line','--color-background-secondary':'--soft','--color-text-info':'--blue'})){
   const value=c.styles?.variables?.[k]
   if(typeof value==='string'&&value.length<97&&CSS.supports('color',value))document.documentElement.style.setProperty(v,value)
 }
}
function end(){
 closed=true;ready=false;generation++;clearTimeout(poll);clearTimeout(timer);observer?.disconnect()
 for(const p of pending.values()){clearTimeout(p.timeout);p.reject(Error('本机视图已关闭。'))}
 pending.clear()
}
window.addEventListener('pagehide',end)
window.addEventListener('message',e=>{
 const m=e.data
 if(closed||e.source!==parentWindow||e.source===window||!m||m.jsonrpc!=='2.0'||origin&&origin!==e.origin)return
 const p=pending.get(m.id)
 if(p&&!m.method){
   clearTimeout(p.timeout);pending.delete(m.id)
   if(m.error)p.reject(Error('宿主未能完成操作，请检查应用权限。'))
   else{origin=e.origin;p.resolve(m.result)}
 }else if(ready){
   if(m.method==='ui/resource-teardown'){end();send({id:m.id,result:{}})}
   if(m.method==='ui/notifications/host-context-changed')theme(m.params)
   const r=m.params?.structuredContent?.route
   if(m.method==='ui/notifications/tool-result'&&typeof r==='string'&&r!==route&&!locked)void render(r,{})
 }
})
function toast(text){
 if(!text||closed)return
 clearTimeout(timer);$('toast').textContent=text;$('toast').hidden=false
 timer=setTimeout(()=>{$('toast').hidden=true},5100)
}
function ask([title,body,label]){
 return new Promise(resolve=>{
   const d=$('confirm')
   $('confirm-title').textContent=title;$('confirm-detail').textContent=body;$('allow').textContent=label||'确认'
   const finish=ok=>{if(d.open)d.close();resolve(ok)}
   $('allow').onclick=()=>finish(true);$('deny').onclick=()=>finish(false)
   d.oncancel=e=>{e.preventDefault();finish(false)}
   d.onclose=()=>{if(!d.open)finish(false)}
   d.showModal()
 })
}
async function call(name,args){
 const r=await rpc('tools/call',{name,arguments:args},1200000)
 if(!r?.structuredContent||r.isError)throw Error(r?.content?.find(c=>c.type==='text')?.text||'本机操作未完成。')
 return r.structuredContent
}
function fail(e){
 main.replaceChildren()
 const box=document.createElement('div');box.className='empty';box.textContent=e.message
 const b=document.createElement('button');b.className='btn';b.textContent='重新加载';b.onclick=()=>ready?render(route||'home',state):location.reload()
 box.append(b);main.append(box)
}
async function render(view,next,silent=false,reuse=false){
 const id=++generation;clearTimeout(poll)
 main.setAttribute('aria-busy','true')
 try{
   const data=await call('studio_view',{view,state:{...next,reuse}})
   if(id!==generation||closed)return
   // 后台状态没变时不重排整个视图，保留键盘焦点和展开的说明。选窗清单不缓存。
   const monitor=view==='computer'&&data.refreshMs>0
   if(!(silent&&monitor&&route===view&&computerPage===data.html)){
     const openHelp=route==='computer'&&view==='computer'&&main.querySelector('.quiet-view details[open]')
     const focus=document.activeElement?.id
     $('nav').innerHTML=data.nav;$('actions').innerHTML=data.actions;main.innerHTML=data.html
     if(focus&&$(focus))$(focus).focus({preventScroll:true})
     if(openHelp){const detail=main.querySelector('.quiet-view details');if(detail)detail.open=true}
   }
   computerPage=monitor?data.html:''
   if(route!==view&&!silent)window.scrollTo(0,0)
   route=view;state=next
   if(data.refreshMs)poll=setTimeout(function resume(){
      if(document.hidden||locked)poll=setTimeout(resume,2000)
      else void render(route,state,true)
   },data.refreshMs)
 }catch(e){
   if(id!==generation)return
   if(route)toast(e.message);else fail(e)
 }finally{if(id===generation)main.setAttribute('aria-busy','false')}
}
const value=n=>n.type==='checkbox'?n.checked:n.type==='number'?n.valueAsNumber:n.value.trim()
async function run(node){
 if(locked||closed||!ready)return
 const a=JSON.parse(node.dataset.bind),patch={...(a.set||{})},params=a.args||{}
 if(a.locate==='phase'){
   // 备用界面只调整本框架的文档滚动，不跳转锚点、不向外层窗口发送导航请求。
   const target=$('phase-savings'),scroll=document.scrollingElement
   if(route!=='cache'||node!==$('phase-locate')||!scroll||!target||!main.contains(target))return
   const top=document.querySelector('.shell>header')?.getBoundingClientRect().bottom ?? 0
   scroll.scrollTop=Math.max(0,scroll.scrollTop+target.getBoundingClientRect().top-top-12)
   target.focus({preventScroll:true})
   return
 }
 let fields=a.fields||[]
 if(a.input||a.setting)fields=[node.id]
 for(const id of fields){
   const n=$(id)
   if(!n?.reportValidity())return
   if(a.setting)params.set={[a.setting]:value(n)}
   else patch[a.input||id]=value(n)
 }
 // 读操作允许直接切页，旧请求结果由渲染序号丢弃。写操作和确认框仍严格串行。
 if(!a.call&&!a.confirm){await render(a.to||route,{...(a.to?{}:state),...patch},false,!!a.reuse);return}
 locked=true;node.disabled=true
 try{
   if(a.confirm&&(!a.setting||value(node))&&!await ask(a.confirm)){
      if(a.setting)node.checked=node.defaultChecked
      return
   }
   if(a.call){
     main.setAttribute('aria-busy','true')
     const r=await call(a.call,params);toast(r.notice||a.notice)
   }
   if(!a.pass)await render(a.to||route,{...(a.to?{}:state),...patch},false,!!a.reuse)
 }catch(e){toast(e.message);if(a.setting)await render(route,state,true)}
 finally{locked=false;node.disabled=false;main.setAttribute('aria-busy','false')}
}
document.addEventListener('click',e=>{const b=e.target.closest?.('button[data-bind]');if(b&&!b.disabled)void run(b)})
document.addEventListener('change',e=>{if(e.target.matches('[data-bind]'))void run(e.target)})
document.addEventListener('keydown',e=>{
 if(e.key==='Enter'&&!e.isComposing&&e.target.dataset.enter){e.preventDefault();$(e.target.dataset.enter)?.click()}
 const pt=e.target.closest?.('[data-tip]')
 if(pt&&['ArrowLeft','ArrowRight'].includes(e.key)){e.preventDefault();(e.key==='ArrowLeft'?pt.previousElementSibling:pt.nextElementSibling)?.focus()}
})
function tip(e){const p=e.target.closest?.('[data-tip]');if(p){const box=p.closest('.interval-view')?.querySelector('.plot-tip')||$('chart-tip');if(box)box.textContent=p.dataset.tip}}
document.addEventListener('pointerover',tip);document.addEventListener('focusin',tip)
const scheme=matchMedia('(prefers-color-scheme:dark)')
const sync=()=>theme({theme:scheme.matches?'dark':'light'})
sync();scheme.addEventListener('change',sync)
;(async()=>{
 try{
   const init=await rpc('ui/initialize',{appInfo:{name:'codex-studio',version:'__STUDIO_VERSION__'},appCapabilities:{},protocolVersion:'2026-01-26'},18000)
   if(!init?.protocolVersion)throw Error('当前宿主不支持 MCP Apps。')
   theme(init.hostContext);ready=true;send({method:'ui/notifications/initialized',params:{}})
   let last=0
   const shell=document.querySelector('.shell')
   observer=new ResizeObserver(()=>{
      const height=Math.ceil(shell.getBoundingClientRect().height+26)
      if(last!==height&&!closed){last=height;send({method:'ui/notifications/size-changed',params:{height}})}
   })
   observer.observe(shell)
   setTimeout(()=>{if(!generation&&!closed)void render('home',{})},125)
 }catch(e){if(!closed)fail(e)}
})()
})()
