'use strict'
const effortLabel={none:'关闭',minimal:'极低',low:'低',medium:'中',high:'高',xhigh:'极高',max:'Max',ultra:'Ultra',persistent:'持续'}
const accessOptions=[
 {key:'workspace-write',name:'请求批准',note:'编辑外部文件和使用互联网时始终询问'},
 {key:'auto-review',name:'帮我批准',note:'仅对检测到的风险操作请求批准'},
 {key:'danger-full-access',name:'完全访问权限',note:'可访问互联网和这台电脑上的文件，无需逐次批准'},
 {key:'',name:'自定义 (config.toml)',note:'使用 config.toml 中定义的权限'}
]
const threadOptions=new Map(),onceEffort=new Map()
let speed='',providerLoaded,modelRequest=0,voiceSession=null,localPolicy=null
const modelEntry=()=>models.find(m=>m.model===model)
const prettyModel=m=>(m?.displayName||m?.model||model||'默认模型').replace(/^(GPT-\d+(?:\.\d+)?)-(?=[A-Za-z])/,'$1 ')
const levels=m=>(m?.supportedReasoningEfforts||[]).map(x=>x.reasoningEffort)
const discrete=m=>levels(m).filter(x=>x!=='persistent')
const speedList=m=>m?.serviceTiers||[]
const iconInfinity='<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="M12 12C10 9.6 8.8 7.5 6.2 7.5a4.5 4.5 0 1 0 0 9c2.6 0 3.8-2.1 5.8-4.5s3.2-4.5 5.8-4.5a4.5 4.5 0 1 1 0 9c-2.6 0-3.8-2.1-5.8-4.5Z"/></svg>'
const tierTitle=k=>k==='priority'?'Fast':k==='ultrafast'?'Ultrafast':'标准'
const titleEffort=v=>effortLabel[v]||v||'默认'
function defaultSpeed(){
 const value=config.tier||modelEntry()?.defaultServiceTier||'default'
 return value==='fast'?'priority':value
}
function selectedTier(){
 const value=speed||defaultSpeed()
 return speedList(modelEntry()).some(t=>t.id===value)?value:'default'
}
function rememberComposer(){
 if(id)threadOptions.set(id,{model,effort,speed,access})
}
function alignChoices(){
 const m=modelEntry()
 if(!m)return
 const a=levels(m)
 if(!a.includes(effort))effort=a.includes(m.defaultReasoningEffort)?m.defaultReasoningEffort:(a[0]||'')
 if(effort&&effort!=='persistent')onceEffort.set(model,effort)
 if(speed&&speed!=='default'&&!speedList(m).some(x=>x.id===speed))speed='default'
}
function restoreComposer(reload=true){
 const prev=threadOptions.get(id)
 access=prev?.access||'';speed=prev?.speed||'';localPolicy=null
 if(prev){model=prev.model;effort=prev.effort}
 const provider=current()?.modelProvider||config.provider||''
 if(reload&&providerLoaded!==provider){models=[];run(()=>loadChoices())}
 else alignChoices()
 if(connected&&cwd)run(()=>loadPolicy())
}
async function loadChoices(refresh=false){
 const tag=++modelRequest,provider=current()?.modelProvider||config.provider||''
 const result=await call('models',{id,refresh})
 if(tag!==modelRequest||provider!==(current()?.modelProvider||config.provider||''))return
 models=result;providerLoaded=provider
 if(!model)model=models.find(x=>x.isDefault)?.model||models[0]?.model||''
 alignChoices();controls()
 const m=$('menu')
 if(!m.hidden&&m.dataset.anchor==='model')modelMenu($('model'),m.dataset.page)
}
async function loadPolicy(){
 const key=id+cwd
 const policy=await call('accessConfig',{cwd})
 if(id+cwd===key){localPolicy=policy;controls()}
}
function composerControls(locked){
 const a=$('access'),b=$('model'),m=modelEntry(),v=selectedTier()
 const policy=localPolicy||config
 const full=access==='danger-full-access'
 const customFull=!access&&policy.access==='danger-full-access'
 const preset=accessOptions.find(o=>o.key===access)
 const caption=access===''?'自定义':access==='read-only'?'只读':preset?.name
 a.innerHTML=icon(full||customFull?'ShieldAlert':access==='read-only'?'Eye':access==='auto-review'?'ShieldCheck':'Shield')+'<span>'+attr(caption)+'</span>'+icon('ChevronDown')
 a.disabled=locked
 a.classList.toggle('privileged',full||customFull)
 a.title=access?(preset?.note||'只读访问'):('沿用 config.toml'+(customFull?'，沙箱配置为完全访问':''))
 b.innerHTML=(v==='default'?'':icon('Zap'))+'<span class="cut">'+attr(prettyModel(m))+(effort?' <span class="effortHint">'+attr(titleEffort(effort))+'</span>':'')+'</span>'
 b.title='模型与推理强度 · '+tierTitle(v)
 b.disabled=locked
 b.dataset.speed=v
}
function positionPicker(target,cls,html,page){
 const m=$('menu')
 closeMenu()
 m.className='picker '+cls;m.dataset.anchor=target.id;m.dataset.page=page
 m.innerHTML=html;m.hidden=false;m.scrollTop=0
 target.setAttribute('aria-expanded','true')
 const box=target.getBoundingClientRect()
 const x=target.id==='model'?box.right-m.offsetWidth:box.left-5
 const y=box.top-m.offsetHeight-7
 m.style.left=Math.max(8,Math.min(x,innerWidth-8-m.offsetWidth))+'px'
 m.style.top=Math.max(8,y>=8?y:Math.min(innerHeight-m.offsetHeight-8,box.bottom+7))+'px'
}
function modelMenu(target,page='effort'){
 if(!target||target.disabled)return
 const m=modelEntry(),steps=discrete(m),canPersist=levels(m).includes('persistent'),isPersistent=effort==='persistent'
 if(page==='models'){
  const lines=models.map((entry,i)=>'<button class="modelChoice" role="menuitemradio" aria-checked="'+(entry.model===model)+'" data-pick="choose" data-index="'+i+'"><span class="cut">'+attr(prettyModel(entry))+'</span>'+(entry.model===model?icon('Check'):'')+'</button>').join('')
  positionPicker(target,'modelList','<div class="pickHead"><button data-pick="back" aria-label="返回">'+icon('ChevronLeft')+'</button><span>模型</span><button data-pick="refresh" title="刷新模型">'+icon('RefreshCw')+'</button></div><div class="pickList" role="menu">'+(lines||'<p>暂未取得模型列表</p>')+'</div>',page)
  return
 }
 if(page==='speed'){
  const tiers=[{id:'default'},...speedList(m)]
  const sub=tiers.map(t=>'<button data-pick="tier" data-tier="'+t.id+'" role="menuitemradio" aria-checked="'+(selectedTier()===t.id)+'"><span>'+tierTitle(t.id)+'<small>'+({default:'默认速度',priority:'更快响应，会增加用量',ultrafast:'更高速度，会增加用量或消耗点数'}[t.id])+'</small></span>'+(selectedTier()===t.id?icon('Check'):'')+'</button>').join('')
  positionPicker(target,'speedList','<div class="pickHead"><button data-pick="back" aria-label="返回">'+icon('ChevronLeft')+'</button><span>速度</span><i></i></div><div class="pickList" role="menu">'+sub+'</div>',page)
  return
 }
 const last=onceEffort.get(model)||m?.defaultReasoningEffort||steps[0]
 const idx=Math.max(0,steps.indexOf(isPersistent?last:effort))
 const flash=speedList(m),tier=selectedTier()
 const tip=!flash.length?'当前模型没有提供加速档位':flash.length===1?(tier==='default'?'启用 Fast，会增加用量':'关闭 Fast，恢复标准速度'):'选择速度，目前为 '+tierTitle(tier)
 const speedButton='<button id="speedSwitch" data-pick="speed" data-tier="'+tier+'" title="'+attr(tip)+'" aria-label="'+attr(tip)+'" '+(!flash.length?'disabled':'')+'>'+icon('Zap')+(tier==='ultrafast'?'<b>+</b>':'')+'</button>'
 const infinity=canPersist?'<button data-pick="persistent" id="forever" aria-pressed="'+isPersistent+'" title="'+(isPersistent?'恢复 '+titleEffort(last):'持续模式 (Persistent)')+'">'+iconInfinity+'</button>':''
 const dots=steps.map((e,i)=>'<i data-level="'+i+'" title="'+attr(titleEffort(e))+'"></i>').join('')
 const slider=steps.length?'<div class="scale" id="effScale"><div class="scaleTicks">'+dots+'</div><input aria-label="推理强度" id="effRange" type="range" min="0" max="'+(steps.length-1)+'" step="1" value="'+idx+'" '+(steps.length===1?'disabled':'')+'></div>':'<div class="noSteps">当前模型使用默认强度</div>'
 positionPicker(target,'intensity',speedButton+'<div class="levelName" id="effName"></div><button data-pick="models" id="modelLink"><span class="cut">'+attr(prettyModel(m))+'</span>'+icon('ChevronRight')+'</button><div class="scaleLine">'+slider+infinity+'</div>','effort')
 if($('effRange')){
   $('effRange').addEventListener('input',e=>chooseLevel(steps[+e.target.value]))
   $('effRange').addEventListener('pointerdown',()=>{if(effort==='persistent')chooseLevel(steps[+$('effRange').value])})
 }
 renderLevel()
}
function renderLevel(){
 if(!$('effName'))return
 $('effName').textContent=titleEffort(effort)
 const r=$('effRange'),n=$('forever')
 if(n)n.setAttribute('aria-pressed',String(effort==='persistent'))
 if(!r)return
 const steps=discrete(modelEntry())
 const level=effort==='persistent'?onceEffort.get(model)||modelEntry()?.defaultReasoningEffort:effort
 const p=Math.max(0,steps.indexOf(level))
 r.value=String(p);r.setAttribute('aria-valuetext',titleEffort(steps[p]))
 const bar=$('effScale')
 bar.classList.toggle('sustained',effort==='persistent')
 bar.style.setProperty('--ratio',String(p/Math.max(1,steps.length-1)))
 for(const dot of bar.querySelectorAll('i'))dot.classList.toggle('past',Number(dot.dataset.level)<=p)
}
function chooseLevel(row){
 if(!row||active.has(id)||!levels(modelEntry()).includes(row))return
 effort=row
 if(row!=='persistent')onceEffort.set(model,row)
 prefs.model=model;prefs.effort=effort;save();rememberComposer();controls();renderLevel()
}
function setSpeed(tier){
 if(tier!=='default'&&!speedList(modelEntry()).some(x=>x.id===tier))return
 speed=tier
 rememberComposer();controls();modelMenu($('model'))
 if(tier!=='default')notice('已选 '+tierTitle(tier)+'，下一轮生效，用量可能增加',2000)
}
function accessMenu(target){
 if(target.disabled)return
 const list=accessOptions.map((op,i)=>'<button data-pick="access" data-index="'+i+'" role="menuitemradio" aria-checked="'+(access===op.key)+'" class="'+(op.key==='danger-full-access'?'accessFull':'')+'"><span>'+op.name+'<small>'+op.note+'</small></span>'+(access===op.key?icon('Check'):'')+'</button>').join('')
 positionPicker(target,'accessMenu','<div class="accessTitle"><span>应如何批准 ChatGPT 操作？</span><button data-pick="about">了解更多</button></div><div class="pickList" role="menu">'+list+'</div>','access')
}
function applyAccess(value){
 closeDialog();closeMenu()
 if(active.has(id)||submitting)return
 access=value;rememberComposer();controls()
 if(!value)run(loadPolicy)
}
function requestAccess(value){
 if(value!=='danger-full-access'||access===value){applyAccess(value);return}
 const chatId=id,folder=cwd
 popup('开启完全访问权限？','<p>此对话中的 Codex 可以在 Windows 当前用户权限内读写项目之外的文件、执行命令和访问互联网，无需逐次批准。请只对可信任务使用。</p><p>只对本窗口中的这个对话生效，不修改 config.toml。</p><div class="buttons"><button class="secondary" data-do="closeDialog">取消</button><button class="primary dangerAccept" id="confirmFull">开启完全访问</button></div>','full')
 $('confirmFull').onclick=()=>{if(id===chatId&&cwd===folder)applyAccess(value);else closeDialog()}
 qs('#dialog .secondary').focus()
}
function aboutAccess(){
 popup('批准方式与访问范围','<p>请求批准会在工作区内执行任务，需要扩大访问范围时由你决定。帮我批准会将符合条件的请求交给自动审核。</p><p>完全访问会取消这段对话的 Codex 沙箱限制和常规批准提示。自定义会重新载入项目与用户配置。</p><div class="buttons">'+el('configuration','FolderOpen','打开配置目录')+'<button class="secondary" id="chooseRead">设为只读</button><button id="learnAccess" class="primary">官方说明</button></div>','permissions')
 $('chooseRead').onclick=()=>applyAccess('read-only')
 $('learnAccess').onclick=()=>run(()=>call('link','https://learn.chatgpt.com/docs/agent-approvals-security'))
}
async function pickAction(node){
 const pick=node.dataset.pick
 if(active.has(id)||submitting){closeMenu();return}
 switch(pick){
  case 'access':return requestAccess(accessOptions[+node.dataset.index].key)
  case 'about':return aboutAccess()
  case 'models':return modelMenu($('model'),'models')
  case 'choose':{
   const next=models[+node.dataset.index];if(!next)return
   if(model!==next.model){
      model=next.model
      if(!levels(next).includes(effort))effort=next.defaultReasoningEffort||''
      alignChoices();prefs.model=model;prefs.effort=effort;save();rememberComposer()
   }
   controls();return modelMenu($('model'))
  }
  case 'back':return modelMenu($('model'))
  case 'refresh':await loadChoices(true);return
  case 'persistent':{
   const m=modelEntry(),prior=onceEffort.get(model)
   chooseLevel(effort==='persistent'?(prior||m.defaultReasoningEffort||discrete(m)[0]):'persistent')
   return modelMenu($('model'))
  }
  case 'speed':{
   const items=speedList(modelEntry())
   if(items.length===1)return setSpeed(selectedTier()==='default'?items[0].id:'default')
   if(items.length>1)return modelMenu($('model'),'speed')
   break
  }
  case 'tier':return setSpeed(node.dataset.tier)
 }
}
document.getElementById('menu').addEventListener('click',e=>{
 const button=e.target.closest('[data-pick]')
 if(!button)return
 e.stopPropagation();run(()=>pickAction(button))
})
document.getElementById('menu').addEventListener('keydown',e=>{
 const node=e.currentTarget
 if(!node.classList.contains('picker')||e.target.type==='range')return
 const buttons=[...node.querySelectorAll('button:not(:disabled)')]
 if(e.key==='ArrowDown'||e.key==='ArrowUp'){
   e.preventDefault()
   const i=buttons.indexOf(e.target)
   buttons[(i+(e.key==='ArrowDown'?1:-1)+buttons.length)%buttons.length]?.focus()
 }
})
function voiceRender(){
 const v=voiceSession
 $('voiceState').hidden=!v
 $('voiceCaption').textContent=v?(v.stopping?'正在转写':'结束听写'):'听写'
 $('voice').setAttribute('aria-label',$('voiceCaption').textContent)
 $('voice').setAttribute('aria-pressed',v?'true':'false')
 $('voice').disabled=!!v?.stopping
 $('voiceFinish').disabled=!!v&&(!v.ready||v.stopping)
 $('voiceFinish').title=v?.streaming?'结束并等待定稿':v?.local?'完成听写':'结束录音并转写'
 $('voiceState').classList.toggle('processing',!!v?.stopping)
 $('composer').classList.toggle('dictating',!!v?.streaming&&!v.stopping)
 $('voiceState').classList.toggle('onlineDictation',!!v?.streaming)
 $('voice').innerHTML=icon(v?'Square':'Mic')
 $('prompt').readOnly=!!v
 if(v){
   const status=v.streaming?
     (v.stopping?'正在定稿…':!v.ready?'正在打开麦克风…':!v.connected?'正在录音，连接后实时发送…':v.delivery==='final_only'?'服务端仅返回定稿':v.liveText?'正在实时转写…':'请说话，音频将实时发送')
     :(v.stopping?(v.sending?'正在转写…':'正在结束录音…'):v.ready?(v.local?(v.interim||v.accepted.join('')||'正在听写…'):'录音中，点勾后提交转写'):v.route?'正在打开麦克风…':'正在确认听写服务…')
   $('voiceText').textContent=status
   $('voiceText').title=status
   $('voiceSource').textContent=v.route||''
   $('voiceSource').title=v.route||''
   const elapsed=Math.floor((Date.now()-v.began)/1000)
   $('voiceClock').textContent=Math.floor(elapsed/60)+':'+String(elapsed%60).padStart(2,'0')
 }
 controls()
}
async function toggleVoice(){
 if(voiceSession)return stopVoice(false)
 if(!$('scrim').hidden||submitting)return
 closeMenu()
 banner('');const t=$('prompt'),token=crypto.randomUUID()
 voiceSession={token,original:t.value,scroll:t.scrollTop,direction:t.selectionDirection,liveText:'',local:prefs.voiceMode==='local',began:Date.now(),start:t.selectionStart,end:t.selectionEnd,accepted:[],interim:'',timer:setInterval(voiceRender,1000)}
 voiceRender()
 try{await call('voiceStart',{token,mode:prefs.voiceMode||'auto',id,cwd})}
 catch(e){if(voiceSession?.token===token)finishVoice(true);throw e}
}
async function stopVoice(cancel){
 if(!voiceSession)return
 if(cancel)voiceSession.cancelled=true
 if(voiceSession.stopping&&!cancel)return
 voiceSession.stopping=true;voiceRender()
 try{if(!await call('voiceStop',{cancel}))finishVoice(cancel)}
 catch(e){finishVoice(true);throw e}
}
function voiceEvent(p){
 const v=voiceSession
 if(!v||v.token!==p.token)return
 if(p.type==='route')v.route=p.text
 if(p.type==='stream')v.streaming=true
 if(p.type==='connected'){v.connected=true;v.delivery=p.text}
 if(p.type==='preview'&&v.streaming&&!v.cancelled){
   // 以开始时的选区为锚，只替换本次听写内容。定稿与预览均不会叠加。
   v.liveText=p.text
   const t=$('prompt')
   t.value=v.original.slice(0,v.start)+v.liveText+v.original.slice(v.end)
   const caret=v.start+v.liveText.length
   t.setSelectionRange(caret,caret)
   resize()
   if(v.end>=v.original.length)t.scrollTop=t.scrollHeight
 }
 if(p.type==='sending'){v.sending=true;v.stopping=true}
 if(p.type==='ready'){v.ready=true;v.began=Date.now()}
 if(p.type==='partial')v.interim=p.text
 if(p.type==='text'){v.interim='';v.accepted.push(p.text)}
 if(p.type==='error'){v.failed=true;banner(p.text)}
 if(p.type==='done'){finishVoice(v.cancelled||p.text==='cancelled');return}
 voiceRender()
}
function finishVoice(cancel){
 const v=voiceSession
 if(!v)return
 clearInterval(v.timer);voiceSession=null
 const t=$('prompt')
 t.readOnly=false
 const before=v.original
 const result=v.accepted.map((s,i)=>i&&/[a-z\d]$/i.test(v.accepted[i-1])&&/^[a-z\d]/i.test(s)?' '+s:s).join('')
 const text=cancel?'':(result||(v.failed&&v.streaming?v.liveText:''))
 t.value=before
 t.setSelectionRange(v.start,v.end,v.direction||'none')
 if(text){
    t.setRangeText(text,v.start,v.end,'end')
    draft()
 }else if(!cancel&&!v.failed)notice('没有听清，请再说一次')
 voiceRender();resize()
 if(!text)t.scrollTop=v.scroll
 else if(v.end>=before.length)t.scrollTop=t.scrollHeight
 if(document.hasFocus())t.focus({preventScroll:true})
}

function dictationSetting(){
 const mode=prefs.voiceMode==='local'?'local':prefs.voiceMode==='clip'?'clip':'auto'
 const text={
   auto:'ChatGPT 使用原版流式听写。说话时实时发送音频，文字直接显示在输入框中。API 模式在录音结束后转写。',
   clip:'完成录音后一次性提交，由当前账号或 API 供应商转写。',
   local:'使用 Windows 语音识别，全程在本机处理。'
 }[mode]
 return setting('听写','', '<div class="switch">'+[['auto','流式听写'],['clip','整段转写'],['local','Windows 离线']].map(([value,title])=>'<button class="'+(mode===value?'sel':'')+'" data-voice-mode="'+value+'">'+title+'</button>').join('')+'</div>')+'<div class="voiceDetail"><span id="voiceProvider">正在读取听写服务…</span><p>'+text+'</p></div>'
}
async function updateVoiceInfo(){
 const node=$('voiceProvider')
 if(!node)return
 try{
   const plan=await call('voiceInfo',{id,cwd,mode:prefs.voiceMode||'auto'})
   node.textContent='当前使用 '+plan.label+(plan.mode==='gateway'||plan.mode==='openai'?' · gpt-4o-mini-transcribe':'')
 }catch(e){node.textContent=e.message}
}
