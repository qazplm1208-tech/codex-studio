'use strict'
// 只连接创建当前界面的 MCP Apps 宿主。页面不读取用户目录，不直接连接网络。
;(()=>{
const $=id=>document.getElementById(id), main=$('main')
const build='__STUDIO_VERSION__'
const esc=s=>String(s??'').replace(/[&<>"']/g,x=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[x]))
const paths={
 refresh:'M20 11a8 8 0 1 0-2 6 M20 5v6h-6',
 settings:'M9.5 3.9 10 2h4l.5 1.9 2.1 1.2 1.9-.6 2 3.4-1.4 1.5v2.7l1.4 1.5-2 3.4-1.9-.6-2.1 1.2L14 20h-4l-.5-2.4-2.1-1.2-1.9.6-2-3.4 1.4-1.5V9.4L3.5 7.9l2-3.4 1.9.6z M15.2 11a3.2 3.2 0 1 1-6.4 0 3.2 3.2 0 1 1 6.4 0',
 right:'m9 6 6 6-6 6',back:'m10 5-7 7 7 7M3 12h17',close:'m6 6 12 12m0-12L6 18',
 check:'M5 12l4 4 10-10',clock:'M12 7v5l4 2 M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0',
 chart:'M4 4v16h16M9 15v-4m5 4V6m5 9v-6',list:'M8 6h12M8 12h12M8 18h12M4 6h.1M4 12h.1M4 18h.1',
 search:'M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0m-2 5 6 6',
 restore:'M3 5v6h6M3.1 11a9 9 0 1 1 2.6 7M12 7v5l3 2',
 folder:'M3 8h18v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h5l3 4',
 download:'M12 3v11m-4-4 4 4 4-4M4 14v4a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-4',
 alert:'M12 7v6m0 3v.25 M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0'
}
const icon=(n,size=17)=>'<svg width="'+size+'" height="'+size+'" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="'+paths[n]+'"/></svg>'
const btn=(act,title,extra='',params='',symbol='')=>'<button type="button" class="btn '+extra+'" data-act="'+act+'" '+params+'>'+(symbol?icon(symbol,15):'')+esc(title)+'</button>'
const link=(act,title,params='')=>'<button class="link" data-act="'+act+'" '+params+'>'+esc(title)+'</button>'
const glyph=(act,title,name,cls='')=>'<button class="iconbtn '+cls+'" title="'+esc(title)+'" aria-label="'+esc(title)+'" data-act="'+act+'">'+icon(name,18)+'</button>'
const opt=(key,label,now)=>'<option value="'+esc(key)+'"'+(now===key?' selected':'')+'>'+esc(label)+'</option>'
const select=(name,choices,now,title)=>'<select id="'+name+'" aria-label="'+esc(title)+'">'+Object.entries(choices).map(([k,l])=>opt(k,l,now)).join('')+'</select>'
const chip=(title,kind='')=>'<span class="chip '+kind+'">'+esc(title)+'</span>'
const heading=(title,text,more='')=>'<div class="title between"><div><h1>'+esc(title)+'</h1>'+(text?'<p class="muted">'+esc(text)+'</p>':'')+'</div>'+more+'</div>'
const group=(title,body,action='')=>'<section class="section"><div class="between"><h2>'+esc(title)+'</h2>'+action+'</div>'+body+'</section>'
const note=(text,kind='')=>'<p class="note '+kind+'">'+esc(text)+'</p>'
const empty=(title,text='',sym='list',extra='')=>'<div class="empty">'+icon(sym,24)+'<strong>'+esc(title)+'</strong>'+(text?'<p>'+esc(text)+'</p>':'')+extra+'</div>'
const num=n=>Number.isFinite(+n)&&n!=null?Number(n).toLocaleString('zh-CN',{maximumFractionDigits:1}):'—'
const pct=(n,p=2)=>n==null||!Number.isFinite(+n)?'—':Number(n).toLocaleString('zh-CN',{maximumFractionDigits:p})+'%'
const concise=n=>n==null?'—':Math.abs(n)>=1e8?num(n/1e8)+' 亿':Math.abs(n)>=1e5?num(n/1e4)+' 万':num(n)
const bytes=n=>!n?'0 B':Math.abs(n)>=1048576?num(n/1048576)+' MiB':Math.abs(n)>=1024?num(n/1024)+' KiB':num(n)+' B'
function stamp(ms){
 if(!ms)return '暂无记录'
 const d=new Date(ms)
 return isNaN(+d)?'暂无记录':d.toLocaleString('zh-CN',{month:'2-digit',day:'2-digit',hour:'2-digit',minute:'2-digit',hour12:false})
}
const dateKey=d=>[d.getFullYear(),String(d.getMonth()+1).padStart(2,'0'),String(d.getDate()).padStart(2,'0')].join('-')
const today=()=>dateKey(new Date())
const track=p=>'<div class="track"><i style="width:'+Math.max(0,Math.min(100,Number(p)||0))+'%"></i></div>'
const segments=(choices,current,action)=>'<div class="segment">'+Object.entries(choices).map(([k,v])=>'<button data-act="'+action+'" data-val="'+k+'" class="'+(k===current?'selected':'')+'" aria-pressed="'+(k===current)+'">'+esc(v)+'</button>').join('')+'</div>'
const pairs=items=>'<dl class="pairs">'+items.map(([n,v])=>'<div class="pair"><dt>'+esc(n)+'</dt><dd>'+esc(v??'—')+'</dd></div>').join('')+'</dl>'
const pager=c=>c?.total>1?'<div class="pager">'+btn('prev','上一页','',c.index?'':'disabled')+'<span class="caption">'+(c.index+1)+' / '+num(c.total)+'</span>'+btn('next','下一页','',c.index+1<c.total?'':'disabled')+'</div>':''
const tabs={home:'用量',routes:'路由检测',cache:'缓存诊断',resume:'接续任务',updates:'更新和备份'}
const state={route:'home',period:'today',build:'',from:today(),to:today(),thread:'',family:true,page:0,detail:'models',
 cache:'issues',search:'',selected:null,preview:null,taskPage:0,sequence:0,working:false}
let origin='',rpcId=0,connected=false,firstView=false,checkTimer,toastTimer
const pending=new Map()
function closeBridge(){
 for(const p of pending.values()){clearTimeout(p.timer);p.reject(Error('宿主已关闭。'))}
 pending.clear();clearTimeout(checkTimer)
}
function request(method,params,ms=120000){
 return new Promise((resolve,reject)=>{
   const id=++rpcId
   const timer=setTimeout(()=>{pending.delete(id);reject(Error('本机请求等待超时，请重试。'))},ms)
   pending.set(id,{resolve,reject,timer})
   window.parent.postMessage({jsonrpc:'2.0',id,method,params},origin&&origin!=='null'?origin:'*')
 })
}
const notify=(method,params={})=>window.parent.postMessage({jsonrpc:'2.0',method,params},origin&&origin!=='null'?origin:'*')
function theme(ctx={}){
 const style=ctx.styles?.variables||{}
 for(const [k,n] of Object.entries({'--color-background-primary':'--bg','--color-text-primary':'--ink','--color-text-secondary':'--muted',
  '--color-border-tertiary':'--line','--color-background-secondary':'--soft','--color-text-info':'--blue'})){
   const c=style[k]
   if(typeof c==='string'&&c.length<=96&&CSS.supports('color',c))document.documentElement.style.setProperty(n,c)
 }
 if(ctx.theme==='dark'||ctx.theme==='light')document.documentElement.dataset.theme=ctx.theme
}
function toast(message){
 clearTimeout(toastTimer);$('toast').textContent=message;$('toast').hidden=false
 toastTimer=setTimeout(()=>{$('toast').hidden=true},5200)
}
function ask(title,text,action){
 return new Promise(ok=>{
  const d=$('confirm')
  $('confirm-title').textContent=title;$('confirm-detail').textContent=text;$('allow').textContent=action
  // 嵌入页不可见时，宿主可能延迟分发 close。按钮单击后立即完成，关闭或 Esc 默认取消。
  let answered=false
  const finish=accept=>{
    if(answered)return
    answered=true
    if(d.open)d.close(accept?'yes':'no')
    ok(accept)
  }
  $('deny').onclick=()=>finish(false)
  $('allow').onclick=()=>finish(true)
  d.oncancel=ev=>{ev.preventDefault();finish(false)}
  d.onclose=()=>{if(!d.open)finish(false)}
  d.returnValue='no';d.showModal()
 })
}
async function call(name,args={}){
 if(!connected)throw Error('请从 Codex 的应用入口打开 Studio。')
 const result=await request('tools/call',{name,arguments:args},name==='studio_export'||args.view==='verify'?1200000:154000)
 if(result?.isError)throw Error(result.content?.find(x=>x.type==='text')?.text||'本机操作未完成。')
 if(!result?.structuredContent)throw Error('没有收到完整的界面数据，请刷新。')
 return result.structuredContent
}
const query=(view,args={})=>call('studio_query',{view,...args})
function showTabs(){
 const nav=$('nav')
 const narrow=window.innerWidth<560
 nav.innerHTML=Object.entries(tabs).map(([k,v])=>'<button type="button" data-act="route" data-val="'+k+'" aria-label="'+v+'" title="'+v+'"'+(k===state.route?' aria-current="page"':'')+'>'+(narrow?({home:'用量',routes:'路由',cache:'缓存',resume:'续接',updates:'更新'})[k]:v)+'</button>').join('')
 $('actions').innerHTML=glyph('reload','刷新','refresh','refresh')+glyph('settings','Studio 设置','settings',state.route==='settings'?'current':'')
}
function showError(e){
 main.setAttribute('aria-busy','false')
 main.innerHTML=empty('暂时无法显示',/^[\u4e00-\u9fff]/.test(e?.message)?e.message:'加载本机数据时发生错误。','alert',btn('reload','重试'))
}
async function refresh(soft=false){
 const seq=++state.sequence
 clearTimeout(checkTimer);showTabs()
 main.setAttribute('aria-busy','true')
 let slow
 if(!soft)slow=setTimeout(()=>{
   if(state.sequence===seq)main.innerHTML='<div class="empty"><span class="spin"></span>正在读取本机记录…</div>'
 },250)
 try{
  let html
  if(state.route==='home'||state.route==='cache')html=await loadReport()
  else if(state.route==='routes')html=await loadRoute()
  else if(state.route==='resume')html=await loadTasks()
  else if(state.route==='updates')html=await loadUpdates()
  else html=await loadSettings()
  if(seq!==state.sequence)return
  main.innerHTML=html
  paintPlot()
  if(state.route==='routes'&&state.routeData?.status.enabled){
    const status=state.routeData.status
    const delay=status.running?3500:Math.min(status.interval*60000,15*60000)
    const rerender=()=>{
      if(seq!==state.sequence)return
      if(document.hidden||state.working||main.querySelector('details[open]')){checkTimer=setTimeout(rerender,12000);return}
      void refresh(true)
    }
    checkTimer=setTimeout(rerender,delay)
  }
  if(state.route==='updates'&&state.status?.job?.busy)checkTimer=setTimeout(()=>refresh(true),1400)
  if(!soft)window.scrollTo(0,0)
 }catch(e){if(seq===state.sequence)showError(e)}
 finally{clearTimeout(slow);if(seq===state.sequence)main.setAttribute('aria-busy','false')}
}
function go(route){
 if(!Object.hasOwn(tabs,route)&&route!=='settings')return
 if(state.route==='cache'&&route!=='cache'){state.cacheHealth=null;state.chartData=null;routeObserver?.disconnect()}
 if(state.route==='routes'&&route!=='routes'){state.routeData=null;state.chartData=null;routeObserver?.disconnect()}
 if(state.route==='resume'&&route!=='resume'){state.preview=null;state.selected=null;state.search='';state.taskPage=0}
 $('toast').hidden=true;clearTimeout(toastTimer)
 state.route=route;state.page=0;firstView=true
 return refresh()
}
async function perform(fn){
 if(state.working)return
 state.working=true
 main.inert=true
 try{await fn()}catch(e){toast(/^[\u4e00-\u9fff]/.test(e?.message)?e.message:'未完成操作，请稍后重试。')}
 finally{main.inert=false;state.working=false}
}
window.addEventListener('message',e=>{
 const msg=e.data
 if(e.source!==window.parent||window.parent===window||!msg||msg.jsonrpc!=='2.0'||origin&&e.origin!==origin)return
 if(msg.id!=null&&pending.has(msg.id)&&!msg.method){
   const p=pending.get(msg.id);pending.delete(msg.id);clearTimeout(p.timer)
   if(msg.error)p.reject(Error('宿主未能完成操作，请检查当前应用的权限。'))
   else{if(!origin)origin=e.origin;p.resolve(msg.result)}
   return
 }
 if(!connected)return
 if(msg.method==='ui/notifications/tool-result'){
   const route=msg.params?.structuredContent?.route
   if(route&&Object.hasOwn(tabs,route)&&(!firstView||route!==state.route))void go(route)
 }else if(msg.method==='ui/notifications/host-context-changed')theme(msg.params)
 else if(msg.method==='ui/resource-teardown'){
   closeBridge()
   window.parent.postMessage({jsonrpc:'2.0',id:msg.id,result:{}},origin&&origin!=='null'?origin:'*')
 }
})
window.addEventListener('pagehide',closeBridge)

/* STUDIO_REPORT */
/* STUDIO_ACTIONS */
/* STUDIO_ROUTES */

function changeRange(){
 const from=$('from')?.value,to=$('to')?.value
 if(!from||!to||from>to||Date.parse(to)-Date.parse(from)>=365*86400000){toast('日期请按先后选择，最多 365 天。');return}
 state.from=from;state.to=to;state.page=0;return refresh()
}
async function click(b){
 const a=b.dataset.act,val=b.dataset.val
 if(state.working)return
 if(a==='route')return go(val)
 if(a==='gap')return drawGap(val)
 if(a==='resume-check'){
   if(!/^[a-f0-9]{8,32}$/.test(val))return
   state.search=val;state.taskPage=0;state.selected=null;state.preview=null
   return go('resume')
 }
 if(a==='reload'){if(!connected)return boot();return refresh()}
 if(a==='settings')return go(state.route==='settings'?'home':'settings')
 if(['chart','route-list','scan-now','probe-now','clear-index','route-thread','route-clear','route-usage'].includes(a))return perform(()=>routeAction(a,val))
 if(a==='period'){state.period=val;state.page=0;return refresh()}
 if(a==='dates')return changeRange()
 if(a==='prev'||a==='next'){
   const k=state.route==='resume'?'taskPage':'page'
   state[k]=Math.max(0,state[k]+(a==='prev'?-1:1))
   return refresh(true)
 }
 if(a==='which'){state.cache=val;state.page=0;return refresh()}
 if(a==='quota'){state.detail='quota';state.page=0;await refresh(true);$('dimension')?.scrollIntoView({block:'center'});return}
 if(a==='clear-thread'){state.thread='';state.page=0;return refresh()}
 if(a==='find-thread'||a==='thread'){
   const value=(val||$('thread')?.value||'').trim().toLowerCase()
   if(value&&!/^[a-f0-9]{8,32}$/.test(value)){toast('请输入 8 至 32 位匿名编号。');return}
   state.thread=value;state.page=0;state.detail=value?'turns':'threads'
   return refresh()
 }
 return perform(()=>taskAction(a,val))
}
document.addEventListener('click',e=>{
 const b=e.target.closest?.('[data-act]')
 if(b&&!b.disabled)void click(b)
})
document.addEventListener('keydown',e=>{
 if(e.key!=='Enter'||e.isComposing)return
 const id=e.target.id
 if(id==='thread'||id==='task-search')document.querySelector('[data-act="'+(id==='thread'?'find-thread':'search')+'"]')?.click()
 if(id==='from'||id==='to')void changeRange()
})
document.addEventListener('change',async e=>{
 const el=e.target,k=el.dataset.setting
 if(k){
   if(!el.checkValidity()){el.reportValidity();return}
   const value=el.type==='checkbox'?el.checked:el.tagName==='SELECT'?el.value:el.valueAsNumber
   if(k==='idleTrim'&&value&&!await ask('允许精简已完成的旧读取？','仅对符合条件的新用户轮生效。它会缩短发送给模型的工具副本，保留原文供回读。若旧缓存仍有效，也可能影响其复用。','允许精简')){
     el.checked=false;return
   }
   if(k==='autoProbe'&&value&&!await ask('启用定时订阅抽测？','每次会向当前 ChatGPT 订阅发送一份独立合成题并消耗额度。不会读取或发送原会话、工具结果或附件。','启用抽测')){
     el.checked=false;return
   }
   el.disabled=true
   try{
     const next=await call('studio_settings_update',{set:{[k]:value}})
     if(next.values?.[k]!==value)throw Error('设置未保存，请重新加载。')
     toast('已保存。')
   }catch(err){
     toast(err.message)
     if(state.route==='settings')await refresh(true)
   }finally{el.disabled=false}
   return
 }
 if(el.id==='route-model'){state.routeModel=el.value;return refresh(true)}
 if(el.id==='range'||el.id==='role'){state[el.id]=el.value;return refresh(true)}
 if(el.id==='dimension'){state.detail=el.value;state.page=0;return refresh(true)}
 if(el.id==='build'){state.build=el.value;state.page=0;return refresh()}
 if(el.id==='family'){state.family=el.checked;state.page=0;return refresh()}
})
const scheme=window.matchMedia('(prefers-color-scheme: dark)')
function localTheme(){theme({theme:scheme.matches?'dark':'light'})}
localTheme()
scheme.addEventListener('change',localTheme)
async function boot(){
 if(window.parent===window){
    showError(Error('请从原版桌面应用的 Codex Studio 入口打开。'))
    return
 }
 try{
    const init=await request('ui/initialize',{appInfo:{name:'codex-studio',version:build},appCapabilities:{},protocolVersion:'2026-01-26'},18000)
    if(!init?.protocolVersion)throw Error('当前桌面版本不支持 MCP Apps。')
    theme(init.hostContext)
    connected=true
    notify('ui/notifications/initialized')
    let height=0
    const observer=new ResizeObserver(()=>{
      const px=Math.ceil(document.querySelector('.shell').getBoundingClientRect().height+26)
      if(px!==height&&Number.isFinite(px)){height=px;notify('ui/notifications/size-changed',{height})}
    })
    observer.observe(document.querySelector('.shell'))
    window.addEventListener('pagehide',()=>observer.disconnect(),{once:true})
    setTimeout(()=>{if(!firstView)void go('home')},600)
 }catch(e){showTabs();showError(e)}
}
window.matchMedia('(max-width:559px)').addEventListener('change',showTabs)
void boot()
})()
