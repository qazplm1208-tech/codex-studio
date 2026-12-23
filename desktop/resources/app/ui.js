'use strict'
const $=s=>document.getElementById(s),qs=s=>document.querySelector(s),qa=s=>[...document.querySelectorAll(s)]
const attr=s=>String(s??'').replace(/[&"'<>]/g,c=>({'&':'&amp;','"':'&quot;',"'":'&#39;','<':'&lt;','>':'&gt;'}[c]))
const icon=k=>window.icons[k]||''
for(const n of qa('[data-icon]'))n.insertAdjacentHTML('afterbegin',icon(n.dataset.icon))
const el=(action,i,label='',tip='')=>'<button data-do="'+attr(action)+'" title="'+attr(tip)+'">'+icon(i)+label+'</button>'
const basename=p=>(p||'').split(/[\\/]/).filter(Boolean).pop()||p
const same=(a,b)=>a&&b&&a.toLowerCase().replace(/[\\/]$/,'')===b.toLowerCase().replace(/[\\/]$/,'')
const prefs=JSON.parse(localStorage.getItem('settings')||'{}')
const save=()=>localStorage.setItem('settings',JSON.stringify(prefs))
prefs.collapse??={};prefs.pins??=[];prefs.theme??='system'
let id='',cwd='',projectId='',threads=[],projects=[],files=[],models=[],view=[],turns=[],cursor=null,older=null,menuFuncs=[],listSeq=0,readSeq=0
let config={},info={},account={},model='',effort='',access='',connected=false,submitting=false,autoScroll=true,loadingEarlier=false
let changes={},pending=[],actions=new Map(),cache=new Map(),drafts=new Map(),navigation=[],pos=-1,detail={},searchSeq=0,toastTimer,refreshTimer,debounce,usage={},skills=[],dialogType='',runPlan={},gitSeq=0
const active=new Map(), threadMap=new Map(),expanded=new Set()
let current=()=>threadMap.get(id)
const label=t=>t?.name?.trim()||t?.preview?.replace(/\s+/g,' ').trim()||'新对话'
const dirName=()=>projects.find(p=>p.id===projectId&&projectId)?.name||basename(cwd)||'选择项目'
const when=t=>{if(!t)return '';const sec=Math.max(0,Date.now()/1000-t); if(sec<60)return '刚刚';if(sec<3600)return Math.floor(sec/60)+' 分钟';if(sec<86400)return Math.floor(sec/3600)+' 小时';if(sec<86400*7)return Math.floor(sec/86400)+' 天';return new Date(t*1000).toLocaleDateString('zh-CN',{month:'numeric',day:'numeric'})}
const notice=(msg,delay=3400)=>{$('toast').textContent=msg;$('toast').hidden=false;clearTimeout(toastTimer);toastTimer=setTimeout(()=>$('toast').hidden=true,delay)}
const banner=msg=>{$('banner').hidden=!msg;$('banner').innerHTML=msg?icon('AlertCircle')+'<span>'+attr(msg)+'</span>'+el('dismiss','X'):''}
const report=e=>notice('操作未完成，'+(e?.message||String(e)).slice(0,210),5500)
async function call(op,d){const reply=await studio.call(op,d);if(reply.error)throw Error(reply.error);return reply.data}
function run(fn){Promise.resolve().then(fn).catch(report)}
function addThreads(list){for(const t of list)threadMap.set(t.id,{...threadMap.get(t.id),...t})}
let quotaData=null,quotaBusy=false,quotaFailed=false,cloudSeq=0,cloudTimer,lastProfile=0,quotaTimer
const cloudEnabled=()=>connected&&account.onChatGPT===true&&(!current()?.modelProvider||current().modelProvider==='openai')
function setProfile(){
 const username=account.name||account.plan||config.provider||'Codex'
 $('username').textContent=username
 $('avatar').textContent=(username.split(/[\s._-]+/).filter(Boolean).slice(0,2).map(s=>s[0]).join('')||'C').toUpperCase()
 $('profile').title=connected?username+' · 账号与设置':'正在连接'
 cloud()
}
function duration(w){
 const n=w.duration
 if(!n)return '当前周期'
 if(n===10080)return '每周'
 if(n%1440===0)return n/1440+' 天'
 if(n%60===0)return n/60+' 小时'
 return n+' 分钟'
}
function momentLabel(seconds){
 if(!seconds)return '暂未提供重置时间'
 return new Date(seconds*1000).toLocaleString('zh-CN',{month:'numeric',day:'numeric',hour:'2-digit',minute:'2-digit',hour12:false})+' 重置'
}
function cloud(){
 const enabled=cloudEnabled()
 $('dot').hidden=!enabled
 $('quota').hidden=!enabled
 if(!enabled){
   $('quotaTip').hidden=true
   if(dialogType==='quota')closeDialog()
 }else renderQuota()
}
function renderQuota(){
 const windows=quotaData?.windows||[],w=windows[0]
 const pct=w?.remain
 const stale=quotaFailed||Boolean(w&&((w.reset&&w.reset*1000<=Date.now())||Date.now()-quotaData.at>360000))
 const state=!w?(quotaBusy?'正在读取剩余额度…':'额度暂不可用，点击重试'):''
 const q=$('quota')
 q.className=!w?'unknown':[(stale?'stale':''),(pct===0?'zero':pct<=10?'critical':pct<=20?'low':'')].join(' ')
 $('arc').setAttribute('stroke-dasharray',(pct??0)+' 100')
 const label=w?duration(w)+'剩余额度 '+pct+'%，'+momentLabel(w.reset):state
 q.setAttribute('aria-label',label)
 $('quotaTip').innerHTML=(windows.map(x=>'<b>'+duration(x)+'剩余 '+x.remain+'%</b><span>'+momentLabel(x.reset)+'</span>').join('')||attr(state))+(stale&&w?'<span>上一次读取的结果，点击刷新</span>':'')
 if(dialogType==='quota'&&$('quotaContent')){
   const time=quotaData?.at?new Date(quotaData.at).toLocaleTimeString('zh-CN',{hour12:false}):''
   $('quotaContent').innerHTML=windows.map(x=>'<div class="data"><div class="flexline"><b>'+duration(x)+'剩余额度</b><span class="fill"></span><strong>'+x.remain+'%</strong></div><div class="meter"><i style="width:'+x.remain+'%"></i></div><small>'+momentLabel(x.reset)+'</small></div>').join('')+
     (state?'<p>'+attr(state)+'</p>':'')+
     (quotaData?.allowed===false?'<p class="error">服务端当前未允许使用常规套餐额度。</p>':'')+
     '<div class="footnote">'+(stale&&w?'暂未取得最新数据。':'')+(time?'最近读取于 '+time:'')+'</div>'
 }
}
function receivedQuota(data){
 if(!account.onChatGPT)return
 if(data?.windows?.length){quotaData=data;quotaFailed=false}else quotaFailed=true
 renderQuota()
 clearTimeout(quotaTimer)
 const reset=quotaData?.windows?.[0]?.reset*1000-Date.now()
 const delay=Number.isFinite(reset)&&reset>0?Math.min(300000,reset+2500):300000
 quotaTimer=setTimeout(()=>{if(!document.hidden&&cloudEnabled())run(()=>refreshQuota(true))},delay)
}
async function refreshQuota(force=false){
 if(!cloudEnabled()||quotaBusy||(!force&&quotaData&&Date.now()-quotaData.at<60000))return
 quotaBusy=true;renderQuota()
 const seq=cloudSeq
 try{
   const next=await call('limits',{id})
   if(seq===cloudSeq&&(!quotaData||next.at>=quotaData.at))receivedQuota(next)
 }catch{if(seq===cloudSeq)receivedQuota(null)}
 finally{quotaBusy=false;renderQuota()}
}
async function refreshProfile(reset=false){
 if(!connected)return
 const seq=++cloudSeq
 lastProfile=Date.now()
 if(reset){quotaData=null;account={};setProfile()}
 try{
  const next=await call('account')
  if(seq!==cloudSeq)return
  if(!next.onChatGPT||next.name!==account.name||next.plan!==account.plan){quotaData=null;quotaFailed=false}
  account=next;setProfile()
  if(cloudEnabled())await refreshQuota(reset)
 }catch{if(seq===cloudSeq){account={};quotaData=null;setProfile()}}
}
async function quotaPopup(){
 if(!cloudEnabled())return
 $('quotaTip').hidden=true
 popup('使用额度','<div class="quota-details" id="quotaContent"></div><div class="buttons">'+el('reloadQuota','RefreshCw','刷新额度')+'</div>','quota')
 renderQuota();await refreshQuota(true)
}
async function openDot(web=false){
 if(!cloudEnabled())return
 notice(web?'正在打开 dot 网页…':'正在打开 dot…',1800)
 await call(web?'dotWeb':'dot',{id})
}
$('dot').oncontextmenu=e=>{e.preventDefault();if(cloudEnabled())menu($('dot'),[['AppWindow','用官方界面打开',()=>openDot()],['Globe','在浏览器中打开',()=>openDot(true)]])}
$('quota').onmouseenter=$('quota').onfocus=()=>{if(cloudEnabled()&&dialogType!=='quota'){$('quotaTip').hidden=false;renderQuota();run(()=>refreshQuota())}}
$('quota').onmouseleave=$('quota').onblur=()=>{$('quotaTip').hidden=true}
window.addEventListener('focus',()=>{if(connected&&Date.now()-lastProfile>12000)run(()=>refreshProfile())})
setInterval(()=>{if(!document.hidden&&connected&&Date.now()-lastProfile>58000)run(()=>refreshProfile())},60000)

function side(){
 const head=(title,buttons='')=>'<div class="groupHead"><b>'+title+'</b><div class="fill"></div>'+buttons+'</div>'
 const row=(t,sub=false)=>'<div class="row '+(t.id===id?'current ':'')+(sub?'sub':'')+'" data-thread="'+attr(t.id)+'" title="'+attr(label(t))+'" role="button" tabindex="0"><span class="label cut">'+attr(label(t))+'</span>'+(active.has(t.id)?'<i class="spin"></i>':'<time>'+attr(when(t.recencyAt||t.updatedAt))+'</time>')+'<button class="more iconbtn" data-thread-menu="'+attr(t.id)+'" title="对话选项">'+icon('Ellipsis')+'</button></div>'
 const pins=prefs.pins.map(x=>threadMap.get(x)).filter(Boolean)
 let html=pins.length?head('置顶')+pins.map(t=>row(t)).join(''):''
 const all=threads.filter(t=>!prefs.pins.includes(t.id))
 const order=[...projects].sort((a,b)=>Number(b.id===projectId)-Number(a.id===projectId))
 const seen=new Set()
 html+=head('项目',el('folder','FolderPlus','','添加项目')+el('workdir','ChevronDown','','选择项目'))
 for(const p of order){
   const list=all.filter(t=>t.projectId===p.id||(!t.projectId&&p.roots.some(r=>same(t.cwd,r.path))))
   list.forEach(t=>seen.add(t.id))
   const closed=prefs.collapse[p.id]??(!list.length&&p.id!==projectId)
   const n=expanded.has(p.id)?list.length:4
   html+='<div class="row project" data-project="'+attr(p.id)+'" title="'+attr(p.roots[0]?.path||p.name)+'" tabindex="0" role="button"><span class="orig">'+icon('Folder')+'</span><span class="alt">'+icon(closed?'ChevronRight':'ChevronDown')+'</span><span class="label cut">'+attr(p.name)+'</span><button class="more iconbtn" data-new-project="'+attr(p.id)+'" title="在此项目中发起对话">'+icon('SquarePen')+'</button></div>'
   if(!closed)html+=list.slice(0,n).map(t=>row(t,true)).join('')+(list.length>4?'<button class="morelist sublist" data-expand="'+attr(p.id)+'">'+(n<list.length?'显示更多':'收起')+'</button>':'')
 }
 if(!projects.length)html+='<button class="morelist" data-do="folder">'+icon('Plus')+' 添加项目</button>'
 html+=head('最近对话',el('archiveList','Archive','','已归档')+el('newAll','Plus','','新建独立对话'))
 const recent=all.filter(t=>!seen.has(t.id))
 html+=recent.map(t=>row(t)).join('')||'<div class="stub">'+(connected?'暂无其他对话':'正在读取…')+'</div>'
 if(cursor)html+='<button class="morelist" data-do="load">'+icon('ChevronDown')+' 加载更多</button>'
 $('threads').innerHTML=html
}
async function refresh(more=false){
 const seq=++listSeq
 const res=await call('list',{cursor:more?cursor:null})
 if(seq!==listSeq)return
 cursor=res.cursor;addThreads(res.list)
 threads=more?[...new Map([...threads,...res.list].map(t=>[t.id,t])).values()]:res.list
 side()
}
async function refreshProjects(){projects=await call('projects');side()}
function historyButtons(){
 qs('[data-do=back]').disabled=pos<=0
 qs('[data-do=forward]').disabled=pos>=navigation.length-1
}
function navigate(step){
 const n=navigation[pos+step]
 if(!n)return
 pos+=step;historyButtons();run(()=>select(n.id,n.cwd,n.projectId,false))
}
function controls(){
 cloud()
 const t=current(),running=active.has(id)
 $('headline').textContent=id?label(t):'新对话'
 $('title').disabled=!id
 $('workspace').classList.toggle('empty',!id)
 $('cwd').innerHTML=icon(cwd?'Folder':'Monitor')+'<span class="cut">'+attr(cwd?dirName():'本地')+'</span>'+(!id?icon('ChevronDown'):'')
 $('cwd').title=cwd||'选择工作目录'
 $('branch').hidden=!(changes.branch||t?.branch)
 $('branch').innerHTML=icon('GitBranch')+'<span class="cut">'+attr(changes.branch||t?.branch)+'</span>'
 composerControls(running||submitting)
 $('files').hidden=!files.length
 $('files').innerHTML=files.map((f,i)=>'<button title="'+attr(f)+'" data-remove="'+i+'">'+icon(/\.(png|jpg|webp|jpeg|gif)$/i.test(f)?'Image':'FileText')+'<span class="cut">'+attr(basename(f))+'</span>'+icon('X')+'</button>').join('')
 const ok=Boolean($('prompt').value.trim()||files.length)
 $('stop').hidden=!running
 $('send').hidden=running&&!ok
 $('send').disabled=!!voiceSession||!connected||submitting||!ok
 $('send').title=running?'补充指令  Enter':'发送  Enter'
 $('prompt').placeholder=running?'补充要求或调整当前任务…':id?'请求后续更改…':'向 Codex 提问，输入 @ 添加文件，输入 / 使用技能'
 $('openFolder').disabled=!cwd
 $('diff').disabled=!cwd
 $('status').textContent=connected?'0.177.4':readyText
 $('usage').textContent=usage[id]||''
 historyButtons()
}
let readyText='正在连接…'
function resize(){
 const t=$('prompt');t.style.height='auto';t.style.height=Math.min(230,t.scrollHeight+2)+'px'
 $('bottom').style.setProperty('--top',($('center').offsetHeight+10)+'px')
}
const key=()=>id||'new:'+cwd
function draft(){if(!submitting&&!voiceSession)drafts.set(key(),{text:$('prompt').value,files:[...files]})}
async function select(next='',folder='',pid='',record=true){
 if(submitting&&next!==id)return notice('正在发送，请稍候')
 if(voiceSession){notice('请先完成或取消听写');return}
 const seq=++readSeq
 closeMenu();closeDialog();draft()
 id=next||'';const t=current();cwd=t?.cwd||folder||'';projectId=t?.projectId||pid||''
 if(record){
   if(navigation[pos]?.id!==id||navigation[pos]?.cwd!==cwd){navigation=navigation.slice(0,pos+1);navigation.push({id,cwd,projectId});pos=navigation.length-1}
 }
 const saved=drafts.get(key())
 $('prompt').value=saved?.text||'';files=saved?.files||[]
 model=t?.model||prefs.model||config.model||models.find(x=>x.isDefault)?.model||''
 effort=t?.reasoningEffort||prefs.effort||config.effort||''
 restoreComposer();changes={};older=null;loadingEarlier=false;autoScroll=true
 if(!cwd)$('panel').hidden=true
 detail={};banner('');side();controls();resize();showAsk()
 if(cwd)run(()=>gitView())
 view=cache.get(id)||[]
 if(id){
   $('conversation').innerHTML='<div class="busy"><i class="spin"></i> 正在读取对话…</div>'
   if(view.length)paint()
   if(active.has(id)&&cache.has(id)){paint();$('prompt').focus();return}
   try{
     const data=await call('read',{id})
     if(seq!==readSeq)return
     older=data.cursor
     view=flatten(data.turns)
     if(view.length||!cache.has(id))cache.set(id,view)
     paint()
   }catch(e){if(seq===readSeq){paint();banner('未能读取历史记录，'+e.message)}}
 }else{$('conversation').replaceChildren();$('bottom').hidden=true}
 $('prompt').focus()
}
function flatten(ts){return ts.flatMap(t=>[...t.items.map(item=>({...item,turnId:t.id})),...(t.error?[{type:'error',text:t.error.message,id:t.id+'-error'}]:[])])}
async function earlier(){
 if(!id||!older||loadingEarlier)return
 const x=id;loadingEarlier=true
 try{
   const r=await call('read',{id,cursor:older})
   if(id!==x)return
   const h=$('history'),old=h.scrollHeight
   older=r.cursor;view.unshift(...flatten(r.turns));paint(false);h.scrollTop+=h.scrollHeight-old
 }finally{loadingEarlier=false}
}
function down(){const h=$('history');autoScroll=true;h.scrollTop=h.scrollHeight;$('bottom').hidden=true}
$('history').addEventListener('scroll',()=>{const h=$('history');autoScroll=h.scrollHeight-h.scrollTop-h.clientHeight<64;$('bottom').hidden=autoScroll||!id})
function md(text){
 // 模型和历史中的 HTML 不得作为界面指令执行。
 const content=marked.parse(text||'',{gfm:true,breaks:false,async:false})
 return DOMPurify.sanitize(content,{ALLOWED_TAGS:['p','a','b','strong','em','i','del','s','h1','h2','h3','h4','h5','h6','blockquote','pre','code','ul','ol','li','table','thead','tbody','tr','td','th','hr','br','sup','sub','kbd','details','summary'],ALLOWED_ATTR:['class','href','title','start'],ALLOW_DATA_ATTR:false,ALLOW_ARIA_ATTR:false})
}
function displayItem(it){
 const k=it.type
 if(k==='userMessage'){
   const line=(it.content||[]).map(i=>i.type==='text'?attr(i.text):'<span class="attachment">'+icon(i.type.includes('mage')?'Image':'Paperclip')+attr(i.name||basename(i.path)||'附件')+'</span>').join('')
   return '<div class="msg user"><div class="bubble">'+line+'</div></div>'
 }
 if(k==='agentMessage'||k==='plan'){
   if(!it.text)return ''
   return '<section class="answer">'+md(it.text)+(it.partial?'':'<button class="mini" data-copy="'+attr(it.id)+'" title="复制内容">'+icon('Copy')+'</button>')+'</section>'
 }
 if(k==='error')return '<div class="error">操作未完成，'+attr(it.text)+'</div>'
 let txt='',body='',ic='Terminal'
 if(k==='commandExecution'){txt=it.status==='inProgress'?'正在运行命令':it.exitCode!=null&&it.exitCode!==0?'命令退出码 '+it.exitCode:'已运行命令';body=(it.command||'')+'\n\n'+(it.aggregatedOutput||'').slice(-16000)}
 if(k==='fileChange'){ic='FileDiff';txt='文件更改 · '+(it.changes?.length||0);body=(it.changes||[]).map(x=>x.path+'\n'+(x.diff||'')).join('\n')}
 if(k==='mcpToolCall'||k==='dynamicToolCall'){ic='Puzzle';txt=[it.server||it.namespace,it.tool].filter(Boolean).join(' · ');body=it.status==='inProgress'?'正在调用工具':it.success===false?'工具执行失败':'调用已结束'}
 if(k==='webSearch'){ic='Globe';txt='搜索网页';body=it.query||it.action?.query||''}
 if(k==='collabAgentToolCall'){ic='Users';txt='子代理 · '+it.tool;body=it.status||''}
 if(k==='imageGeneration'){ic='Image';txt='图片生成';body=it.savedPath||it.status}
 if(k==='contextCompaction'){ic='Layers';txt='已压缩上下文'}
 if(k==='imageView'){ic='Image';txt='查看图片';body=it.path}
 if(!txt)return ''
 return '<details class="tool" data-part="'+attr(it.id)+'" '+(detail[it.id]?'open':'')+'><summary>'+icon(ic)+'<span class="cut">'+attr(txt)+'</span>'+icon('ChevronRight')+'</summary><pre>'+attr(body)+'</pre></details>'
}
function paint(scroll=autoScroll){
 const area=$('conversation')
 if(!id)return
 const start=older?'<div style="text-align:center"><button class="mini" data-do="older">'+icon('ArrowUp')+' 加载更早的消息</button></div>':''
 const busy=active.has(id)?'<div class="busy"><i class="spin"></i>'+attr(runPlan[id]||'正在处理…')+'</div>':''
 area.innerHTML=start+view.map(displayItem).join('')+busy
 for(const node of area.querySelectorAll('.answer pre>code')){
   const lang=node.className.replace('language-',''),pre=node.parentElement
   if(node.textContent.length<30000&&hljs.getLanguage(lang))node.innerHTML=hljs.highlight(node.textContent,{language:lang,ignoreIllegals:true}).value
   pre.insertAdjacentHTML('afterbegin','<div class="codehead">'+attr(lang||'代码')+'<div class="fill"></div>'+el('codeCopy','Copy','复制')+'</div>')
 }
 if(scroll)down()
}
let frame=0
function schedulePaint(){if(!frame)frame=setTimeout(()=>{frame=0;paint()},80)}
$('conversation').addEventListener('toggle',e=>{if(e.target.dataset.part)detail[e.target.dataset.part]=e.target.open},true)
function hideOnEscape(e){if(e.key==='Escape'){if(!$('menu').hidden)closeMenu();else if(!$('scrim').hidden)closeDialog();else if(!$('panel').hidden)$('panel').hidden=true;else $('prompt').focus()}}
function closeMenu(){
 const m=$('menu')
 m.hidden=true;menuFuncs=[]
 if(m.dataset.anchor)$(m.dataset.anchor)?.setAttribute('aria-expanded','false')
 m.className='';delete m.dataset.anchor;delete m.dataset.page
 m.replaceChildren()
}
function menu(target,items,coords){
 closeMenu()
 const m=$('menu')
 m.innerHTML=items.filter(Boolean).map(entry=>{
   if(typeof entry==='string')return entry==='-'?'<hr>':'<small>'+attr(entry)+'</small>'
   const [key,title,fn,checked,sub]=entry
   const index=menuFuncs.push(fn)-1
   return '<button data-opt="'+index+'">'+icon(key)+'<span class="cut">'+attr(title)+'</span><span class="fill"></span>'+(checked?icon('Check'):sub?'<span class="dim">'+attr(sub)+'</span>':'')+'</button>'
 }).join('')
 m.hidden=false;m.scrollTop=0
 const box=target.getBoundingClientRect()
 const x=coords?.x??box.left,y=coords?.y??box.bottom+5
 m.style.left=Math.max(8,Math.min(innerWidth-m.offsetWidth-8,x))+'px'
 m.style.top=Math.max(8,Math.min(innerHeight-m.offsetHeight-8,y+m.offsetHeight>innerHeight-8?(coords?.y??box.top)-m.offsetHeight-5:y))+'px'
}
function closeDialog(){$('scrim').hidden=true;dialogType='';searchSeq++}
function popup(title,body,type=''){
 closeMenu();dialogType=type
 $('dialog').innerHTML='<div class="pophead"><b>'+attr(title)+'</b><div class="fill"></div>'+el('closeDialog','X','','关闭')+'</div><div class="popbody">'+body+'</div>'
 $('scrim').hidden=false
 $('dialog').querySelector('input')?.focus()
}
function chooseProject(p){if(!p?.roots?.[0])return chooseFolder();prefs.collapse[p.id]=false;save();return select('',p.roots[0].path,p.id)}
async function chooseFolder(){
 const dir=await call('folder');if(!dir)return
 let p=projects.find(p=>p.roots.some(r=>same(r.path,dir)))
 if(!p){
   try{const pid=await call('addProject',dir);await refreshProjects();p=projects.find(x=>x.id===pid||x.roots.some(r=>same(r.path,dir)))}catch{notice('已选择工作目录，项目列表暂未同步')}
 }
 if(p){prefs.collapse[p.id]=false;save()}
 await select('',dir,p?.id)
}
function projectMenu(target){
 menu(target,[['FolderPlus','添加项目',chooseFolder],['SquarePen','新建独立对话',()=>select()],projects.length?'-':null,...projects.flatMap(p=>p.roots.map(r=>['Folder',p.name+(p.roots.length>1?' · '+basename(r.path):''),()=>select('',r.path,p.id),same(r.path,cwd)]))])
}
function threadMenu(t,node,coords){
 if(!t)return
 const pinned=prefs.pins.includes(t.id)
 menu(node,[
  [pinned?'PinOff':'Pin',pinned?'取消置顶':'置顶',()=>{prefs.pins=pinned?prefs.pins.filter(k=>k!==t.id):[t.id,...prefs.pins];save();side()}],
  ['Pencil','重命名',()=>{popup('重命名对话','<label class="entry"><input maxlength="200" id="rename" value="'+attr(label(t))+'"></label><div class="buttons">'+el('closeDialog','','取消')+'<button class="primary" id="confirmName">保存</button></div>');$('rename').select();$('confirmName').onclick=()=>run(async()=>{const name=$('rename').value.trim();if(!name)return;await call('rename',{id:t.id,name});t.name=name;threadMap.set(t.id,t);closeDialog();side();controls();await refresh()});$('rename').onkeydown=e=>{if(e.key==='Enter')$('confirmName').click()}}],
  t.cwd?['FolderOpen','打开所在文件夹',()=>call('open',t.cwd)]:null,
  ['Copy','复制会话 ID',()=>copy(t.id)],'-',
  ['Archive','归档',async()=>{await call('archive',t.id);prefs.pins=prefs.pins.filter(k=>k!==t.id);save();if(t.id===id)await select();await refresh();notice('已归档，可在「已归档」里恢复')}]
 ],coords)
}
function resultButton(i,title,caption='',trail='',data='hit'){
 return '<button class="choice" data-'+data+'="'+attr(i)+'">'+icon(data==='skill'?'Puzzle':'MessageSquare')+'<span class="text"><span class="cut">'+attr(title)+'</span><small class="cut">'+attr(caption)+'</small></span><span class="trail cut">'+attr(trail)+'</span></button>'
}
async function search(archive=false){
 popup(archive?'已归档':'搜索对话','<label class="entry">'+icon('Search')+'<input id="find" placeholder="输入标题或对话内容" autocomplete="off"></label><div class="results" id="results"></div>',archive?'archive':'search')
 async function doSearch(){
   const seq=++searchSeq,word=$('find')?.value||''
   const out=$('results')
   if(!out)return
   out.innerHTML='<div class="emptyinfo">正在查找…</div>'
   const r=await call('list',{archive,search:word})
   if(seq!==searchSeq||!$('results'))return
   addThreads(r.list)
   out.innerHTML=r.list.map(t=>resultButton(t.id,label(t),basename(t.cwd),archive?'恢复':when(t.updatedAt))).join('')||'<div class="emptyinfo">没有找到对话</div>'
 }
 $('find').oninput=()=>{clearTimeout(debounce);debounce=setTimeout(()=>run(doSearch),180)}
 $('find').onkeydown=e=>{if(e.key==='Enter'&&!e.isComposing)qs('[data-hit]')?.click()}
 await doSearch()
}
function setting(title,description,buttons){return '<div class="setting"><div class="text">'+attr(title)+'<small>'+attr(description)+'</small></div>'+buttons+'</div>'}
async function settings(){
 info=await call('info')
 const u=info.update
 popup('设置','<div class="flexline" style="gap:10px"><span class="avatar">'+attr($('avatar').textContent)+'</span><b>'+attr($('username').textContent)+'</b><span class="badge">'+attr(account.plan||account.type||'本地')+'</span><div class="fill"></div>'+(cloudEnabled()?el('quota','ChartNoAxesColumn','查看额度'):'')+'</div>'+
 setting('外观','默认跟随 Windows 的明暗设置。','<div class="switch">'+[['system','系统'],['light','浅色'],['dark','深色']].map(([k,t])=>'<button class="'+(prefs.theme===k?'sel':'')+'" data-theme="'+k+'">'+t+'</button>').join('')+'</div>')+
 dictationSetting()+
 setting('共享配置与历史',info.home,el('configuration','FolderOpen','打开目录'))+
 setting('固定引擎 0.177.4',connected?'App Server 已连接 · '+(config.provider||'已加载配置'):'本地引擎尚未就绪',el('verify','ShieldCheck','校验文件'))+
 setting('官方界面 '+(u.version||''),'启动时跟随本机商店版检查界面更新。'+(u.status||''),el('manual','RefreshCw','检查更新'))+
 (u.previous?setting('上一个界面版本',u.previous,el('rollback','RotateCcw','切换版本')):'')+
 setting('官方界面副本','使用同一套聊天、配置和固定引擎，保留原生功能。',el('official','AppWindow','打开'))+
 setting('Skydive','通过官方界面打开。需要商店身份时可使用系统入口。',el('skydive','AudioLines','打开')+el('installed','ArrowUpRight','系统入口'))+
 '<p>请避免在两个窗口中同时给同一条对话发送任务。自制界面只会停止由它发起的任务。</p>','settings')
 run(updateVoiceInfo)
}
async function manageUpdate(action){
 if(action==='rollback'&&!confirm('切换至备份的官方界面版本？当前版本会作为备份保留，聊天与引擎不变。'))return
 notice(action==='verify'?'正在校验固定组件…':'正在核对本机商店版…',12000)
 const u=await call('update',action)
 if(dialogType==='settings')await settings()
 notice(u.status,5000)
}
async function extensions(tab='plugins'){
 popup(tab==='plugins'?'插件':'技能','<div class="flexline"><label class="entry fill">'+icon('Search')+'<input id="findExt" placeholder="搜索'+(tab==='plugins'?'插件':'技能')+'"></label></div><div class="flexline"><div class="switch">'+el('plugins','','插件')+el('skills','','技能')+'</div><div class="fill"></div>'+el('official','ArrowUpRight','在官方界面管理')+'</div><div id="extlist" class="results"><div class="emptyinfo">正在加载…</div></div>',tab)
 qs('#dialog [data-do='+tab+']').classList.add('sel')
 const rows=await call(tab,cwd)
 if(dialogType!==tab||!$('extlist'))return
 skills=rows
 function list(){
 const word=$('findExt').value.toLowerCase()
 $('extlist').innerHTML=rows.map((s,i)=>{
 if(!(s.name+' '+s.description).toLowerCase().includes(word))return ''
 return resultButton(i,s.name,s.description,tab==='skills'?'插入':s.enabled?'已启用':s.installed?'已安装':'查看',tab==='skills'?'skill':'plugin')
 }).join('')||'<div class="emptyinfo">暂无可用结果</div>'
 }
 $('findExt').oninput=list;list()
}
async function gitView(){
 const seq=++gitSeq
 if(!cwd)return
 const value=await call('git',cwd)
 if(seq!==gitSeq)return
 changes=value
 const lines=value.status.split('\n')
 changes.branch=lines[0].replace(/^## /,'').split('...')[0]
 $('patch').innerHTML=changes.status?'<pre>'+attr(changes.status)+'</pre>'+(changes.diff?'<pre>'+changes.diff.split('\n').map(t=>'<span class="'+(t.startsWith('+')?'added':t.startsWith('-')?'removed':t.startsWith('@@')?'hunk':'')+'">'+attr(t)+'</span>').join('\n')+'</pre>':'<div class="emptyinfo">'+(lines.length<=2?'工作目录干净':'没有可展示的文本差异')+'</div>'):'<div class="emptyinfo">此文件夹未检测到可用的 Git 仓库。</div>'
 controls()
}
async function copy(text){await call('copy',text);notice('已复制',1300)}
async function openNative(type){notice(type==='official'?'正在打开官方界面副本…':'正在打开 Skydive…',3200);await call('native',type)}
function showAsk(){
 const q=pending.find(q=>q.params.threadId===id)||pending[0],a=$('approval')
 a.hidden=!q
 if(!q){a.innerHTML='';return}
 if(a.dataset.req===String(q.id)&&a.innerHTML)return
 a.dataset.req=String(q.id)
 const p=q.params,other=p.threadId!==id?'<p>来自「'+attr(label(threadMap.get(p.threadId)))+'」</p>':''
 const controls=(ok,cancel='拒绝')=>'<div class="buttons"><button class="secondary" data-resolve="no">'+cancel+'</button>'+(ok?'<button class="primary" data-resolve="yes">'+ok+'</button>':'')+'</div>'
 if(q.method==='item/tool/requestUserInput'){
  a.innerHTML=other+p.questions.map((question,i)=>'<h3>'+attr(question.question)+'</h3>'+(question.options||[]).map((v,j)=>'<label><input type="radio" name="q'+i+'" value="'+attr(v.label)+'" '+(j===0?'checked':'')+'>'+attr(v.label)+' <small>'+attr(v.description||'')+'</small></label>').join('')+'<div class="entry"><input id="a'+i+'" type="'+(question.isSecret?'password':'text')+'" autocomplete="off" placeholder="输入回答"></div>').join('')+controls('提交回答','取消')
 }else if(q.method==='mcpServer/elicitation/request'){
  a.innerHTML=other+'<h3>外部工具请求交互</h3><p>请在官方界面处理需要登录或授权的工具。</p>'+controls(null)
 }else{
  const cmd=q.method.includes('commandExecution')
  const scope=q.method.includes('permissions')
  const summary=cmd?[p.command,p.cwd].filter(Boolean).join('\n'):scope?JSON.stringify(p.permissions,null,2):p.grantRoot||p.itemId
  a.innerHTML=other+'<h3>'+(cmd?'允许运行这条命令？':scope?'为本轮任务授予以下权限？':'允许修改这些文件？')+'</h3><p>'+attr(p.reason)+'</p><pre>'+attr(summary||'请先核对本次操作')+'</pre>'+controls(scope?'允许本轮':'允许一次')
 }
}
async function resolve(accept){
 const q=pending.find(x=>String(x.id)===$('approval').dataset.req)
 if(!q)return
 const answers={}
 for(const [i,v] of (q.params.questions||[]).entries())answers[v.id]=$('a'+i)?.value||qs('input[name="q'+i+'"]:checked')?.value||''
 await call('answer',{accept,id:q.id,answers})
 pending=pending.filter(p=>p.id!==q.id);showAsk()
}
function switchToStarted(t){
 addThreads([t]);threads=[t,...threads.filter(x=>x.id!==t.id)]
 id=t.id;cwd=t.cwd;projectId=t.projectId||projectId;rememberComposer()
 navigation=navigation.slice(0,pos+1);navigation.push({id,cwd,projectId});pos++
 view=cache.get(id)||[];cache.set(id,view)
 changes={};older=null;detail={};autoScroll=true
 side();controls();paint()
 if(cwd)run(()=>gitView())
}
async function submit(){
 if(voiceSession)return
 if(submitting||!connected||$('send').disabled)return
 const prompt=$('prompt'),text=prompt.value,k=key(),f=files
 const data={id,cwd,projectId,text,files:f,model,effort,access,tier:selectedTier()}
 banner('');submitting=true;prompt.value='';files=[];drafts.delete(k);resize();controls()
 try{
   const res=await call('send',data)
   const t=threadMap.get(res.threadId)
   if(t&&id!==res.threadId&&!data.id)switchToStarted(t)
   if(res.steered)notice('已补充到当前任务')
   if(!active.has(res.threadId))syncLater()
   down()
 }catch(e){prompt.value=text;files=f;banner('发送失败，'+e.message);resize()}
 finally{submitting=false;controls();prompt.focus()}
}
function syncLater(){
 clearTimeout(refreshTimer)
 refreshTimer=setTimeout(()=>run(()=>refresh()),1150)
}
function merge(tid,item){
 if(!tid)return
 const list=cache.get(tid)||[]
 const idx=list.findIndex(i=>i.id===item.id)
 if(idx<0)list.push(item);else list[idx]={...list[idx],...item}
 cache.set(tid,list)
 if(id===tid){view=list;schedulePaint()}
}
studio.event(({method:m,params:p})=>{
 if(m==='dictation'){voiceEvent(p);return}
 if(m==='accountChanged'){run(()=>refreshProfile(true));run(()=>loadChoices(true));return}
 if(m==='quotaChanged'){receivedQuota(p);return}
 if(m==='offline'){
   connected=false;readyText='重新连接';active.clear();pending=[];showAsk();banner(p.message+'。点击右下角重新连接。');controls();setProfile();return
 }
 if(m==='update'){info.update=p;return}
 if(m==='maximized'){qs('[data-win=max]').innerHTML=icon(p?'Copy':'Square');return}
 if(m==='selected'){switchToStarted(p.thread);return}
 if(m==='ask'){pending.push(p);showAsk();return}
 if(m==='serverRequest/resolved'){pending=pending.filter(x=>x.id!==p.requestId);showAsk();return}
 if(m==='thread/started'){if(!p.thread.sub)addThreads([p.thread]);return}
 const tid=p.threadId
 if(!tid)return
 if(m==='thread/name/updated'){
   const t=threadMap.get(tid);if(t)t.name=p.threadName||p.name||t.name
   side();controls();syncLater();return
 }
 if(m==='thread/tokenUsage/updated'){
   const u=p.tokenUsage||{},used=u.last?.totalTokens
   if(used){usage[tid]=u.modelContextWindow?Math.round(100*used/u.modelContextWindow)+'% 上下文':used.toLocaleString()+' tokens';if(tid===id)$('usage').textContent=usage[tid]}
 }
 if(m==='turn/started'){
   active.set(tid,p.turn.id);runPlan[tid]='';side();controls();if(tid===id)schedulePaint()
 }
 if(m==='turn/plan/updated'){
   runPlan[tid]=p.plan.find(x=>x.status==='inProgress')?.step||''
   if(tid===id)schedulePaint()
 }
 if(m==='item/started'||m==='item/completed'){
   merge(tid,{...p.item,partial:m==='item/started',turnId:p.turnId})
 }else if(m==='item/agentMessage/delta'||m==='item/plan/delta'||m==='item/commandExecution/outputDelta'){
   const it=cache.get(tid)?.find(i=>i.id===p.itemId)
   if(m.endsWith('outputDelta')){if(it)it.aggregatedOutput=((it.aggregatedOutput||'')+p.delta).slice(-16000);return}
   merge(tid,{id:p.itemId,turnId:p.turnId,partial:true,type:m.includes('/plan/')?'plan':'agentMessage',text:(it?.text||'')+p.delta})
 }else if(m==='turn/completed'){
   if(active.get(tid)===p.turn.id)active.delete(tid)
   if(p.turn.error)merge(tid,{id:p.turn.id+'-error',type:'error',text:p.turn.error.message})
   if(p.turn.status==='interrupted'&&tid===id)notice('已停止')
   runPlan[tid]='';side();controls();syncLater();clearTimeout(cloudTimer);cloudTimer=setTimeout(()=>run(()=>refreshQuota()),1600)
   if(tid===id){schedulePaint();if(cwd)run(gitView)}
 }else if(m==='error'&&!p.willRetry&&tid===id)banner('引擎返回错误，'+(p.error?.message||'请检查当前模型和配置'))
})
function addFiles(list){
 files=[...new Set([...files,...list])].slice(0,16);controls();resize();$('prompt').focus()
}
const ops={
 side:()=>{prefs.fold=document.body.classList.toggle('fold');save();resize()},
 back:()=>navigate(-1),forward:()=>navigate(1),new:()=>select('',projectId?cwd:'',projectId),newAll:()=>select(),
 refresh:async()=>{await Promise.all([refresh(),refreshProjects()]);if(id&&!active.has(id))await select(id,cwd,projectId,false);notice('已刷新',1000)},
 load:()=>refresh(true),older:earlier,bottom:down,folder:chooseFolder,
 search:()=>search(),archiveList:()=>search(true),closeDialog,settings,
 skills:()=>extensions('skills'),plugins:()=>extensions('plugins'),
 dictate:toggleVoice,discardVoice:()=>stopVoice(true),skydive:()=>openNative('skydive'),official:()=>openNative('official'),installed:()=>openNative('installed-skydive'),
 configuration:()=>call('configuration'),verify:()=>manageUpdate('verify'),manual:()=>manageUpdate('manual'),rollback:()=>manageUpdate('rollback'),
 open:()=>call('open',cwd),dot:()=>openDot(),quota:quotaPopup,reloadQuota:()=>refreshQuota(true),model:modelMenu,access:accessMenu,
 plus:node=>menu(node,[['Paperclip','添加文件和图片',async()=>addFiles(await call('files'))],['Puzzle','使用技能',()=>extensions('skills')],['Blocks','查看插件',()=>extensions('plugins')],['FolderPlus','在其他文件夹新建对话',chooseFolder]]),
 workdir:node=>{if(node.id==='cwd'&&id)return call('open',cwd);return projectMenu(node)},
 diff:async()=>{$('panel').hidden=!$('panel').hidden;if(!$('panel').hidden)await gitView();resize()},
 diffReload:gitView,more:node=>threadMenu(current(),node),
 stop:()=>call('stop',id),send:submit,dismiss:()=>banner(''),
 codeCopy:node=>copy(node.closest('pre').querySelector('code').textContent),
 status:()=>connected?settings():init()
}
document.addEventListener('click',e=>{
 const node=e.target.closest('button,[data-project],[data-thread],a')
 if(!e.target.closest('#menu')){
   const toggled=node?.id&&node.id===$('menu').dataset.anchor&&!$('menu').hidden
   closeMenu()
   if(toggled)return
 }
 if(e.target===$('scrim'))closeDialog()
 if(!node)return
 if(node.tagName==='A'){
   e.preventDefault()
   if(/^https?:\/\//i.test(node.getAttribute('href')||''))run(()=>call('link',node.href))
   else notice('此链接不是网页地址，请在官方界面查看本地文件')
   return
 }
 const d=node.dataset
 run(async()=>{
   if(d.win)return studio.window(d.win)
   if(d.do&&ops[d.do])return ops[d.do](node)
   if(d.opt!=null){const fn=menuFuncs[+d.opt];closeMenu();return fn?.()}
   if(d.threadMenu)return threadMenu(threadMap.get(d.threadMenu),node)
   if(d.thread)return select(d.thread)
   if(d.project){const p=projects.find(p=>p.id===d.project);const open=prefs.collapse[p.id]??(!threads.some(t=>t.projectId===p.id||p.roots.some(r=>same(r.path,t.cwd)))&&p.id!==projectId);prefs.collapse[p.id]=!open;save();side();return}
   if(d.expand){expanded.has(d.expand)?expanded.delete(d.expand):expanded.add(d.expand);side();return}
   if(d.newProject)return chooseProject(projects.find(p=>p.id===d.newProject))
   if(d.remove!=null){files.splice(+d.remove,1);controls();resize();return}
   if(d.resolve)return resolve(d.resolve==='yes')
   if(d.copy)return copy(view.find(i=>i.id===d.copy)?.text||'')
   if(d.voiceMode){
     if(voiceSession)return notice('请先结束或取消当前听写。')
     prefs.voiceMode=['local','clip'].includes(d.voiceMode)?d.voiceMode:'auto';save();return settings()
   }
   if(d.theme){prefs.theme=d.theme;save();await call('theme',d.theme);return settings()}
   if(d.hit){
     if(dialogType==='archive'){await call('unarchive',d.hit);await refresh();notice('已恢复')}
     return select(d.hit)
   }
   if(d.skill!=null){const s=skills[+d.skill];closeDialog();$('prompt').value+='$'+s.name+' ';$('prompt').focus();resize();controls();return}
   if(d.plugin!=null){const s=skills[+d.plugin];popup(s.name,'<p>'+attr(s.description)+'</p><div class="buttons">'+el('plugins','','返回列表')+el('official','ArrowUpRight','在官方界面管理')+'</div>')}
 })
})
document.addEventListener('contextmenu',e=>{
 const row=e.target.closest('[data-thread]')
 if(row){e.preventDefault();threadMenu(threadMap.get(row.dataset.thread),row,{x:e.clientX,y:e.clientY})}
})
document.addEventListener('keydown',e=>{
 if(e.isComposing||e.keyCode===229)return
 if(e.key==='Escape'&&voiceSession){e.preventDefault();run(()=>stopVoice(true));return}
 if(e.ctrlKey&&e.shiftKey&&!e.altKey&&e.code==='KeyD'&&$('scrim').hidden){e.preventDefault();if(!e.repeat)run(toggleVoice);return}
 hideOnEscape(e)
 if(e.ctrlKey&&!e.shiftKey&&!e.altKey){
  const op={n:'new',k:'search',b:'side',r:'refresh',',':'settings'}[e.key.toLowerCase()]
  if(op){e.preventDefault();run(()=>ops[op]());return}
 }
 if(e.altKey&&['ArrowLeft','ArrowRight'].includes(e.key))navigate(e.key==='ArrowLeft'?-1:1)
 if(e.key==='Enter'&&e.target.matches('[data-thread],[data-project]'))e.target.click()
})
$('prompt').onkeydown=e=>{
 if(e.key==='Escape')closeMenu()
 if(e.isComposing||e.keyCode===229)return
 if(e.key==='Enter'&&!e.shiftKey){e.preventDefault();run(submit)}
 if(!$('prompt').value&&e.key==='/'){e.preventDefault();run(()=>extensions('skills'))}
 if(!$('prompt').value&&e.key==='@'){e.preventDefault();run(async()=>addFiles(await call('files')))}
}
$('prompt').oninput=()=>{resize();controls();draft()}
for(const evt of ['dragenter','dragover','dragleave','drop'])document.addEventListener(evt,e=>{
 e.preventDefault();$('composer').classList.toggle('dropzone',evt==='dragenter'||evt==='dragover')
 if(evt==='drop'){
  const f=[...e.dataTransfer.files]
  run(async()=>{const r=await studio.drop(f);if(r.error)throw Error(r.error);addFiles(r.data)})
 }
})
$('resizer').onpointerdown=e=>{
 e.currentTarget.setPointerCapture(e.pointerId)
 $('resizer').onpointermove=e=>{prefs.width=Math.max(204,Math.min(400,e.clientX));document.documentElement.style.setProperty('--width',prefs.width+'px');resize()}
 $('resizer').onpointerup=()=>{$('resizer').onpointermove=null;save()}
}
window.addEventListener('resize',()=>{closeMenu();resize()})
window.addEventListener('focus',()=>{if(connected&&Date.now()-(window.lastRefresh||0)>20000){window.lastRefresh=Date.now();syncLater()}})
async function init(){
 readyText='正在连接…';setProfile();controls();side();resize()
 try{
   await call('theme',prefs.theme)
   info=await call('info')
   config=await call('initialize');connected=true;banner('')
   for(const [key,turn] of config.active||[])active.set(key,turn)
   pending=config.pending||[]
   model=prefs.model||config.model||'';effort=prefs.effort||config.effort||''
   restoreComposer(false);setProfile();controls();showAsk()
   run(()=>refreshProfile())
   run(()=>loadChoices(true))
   const result=await Promise.allSettled([refresh(),refreshProjects()])
   if(result[0].status==='rejected')banner('会话读取失败，'+result[0].reason.message)
   if(!navigation.length){navigation=[{id:'',cwd:'',projectId:''}];pos=0}
   side();controls()
 }catch(e){connected=false;readyText='重新连接';banner('无法连接本地引擎，'+e.message);setProfile();controls()}
}
document.body.classList.toggle('fold',Boolean(prefs.fold))
if(prefs.width)document.documentElement.style.setProperty('--width',prefs.width+'px')
new ResizeObserver(resizeMeta).observe($('center'))
function resizeMeta(){$('bottom').style.setProperty('--top',($('center').offsetHeight+12)+'px')}
init()
