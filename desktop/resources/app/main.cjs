'use strict'
const {app,BrowserWindow,dialog,ipcMain,shell,nativeTheme,Menu,session,clipboard}=require('electron')
const {Worker}=require('node:worker_threads')
const cp=require('node:child_process'),path=require('node:path'),fs=require('node:fs'),os=require('node:os'),crypto=require('node:crypto')
const {promisify}=require('node:util')
const {Bridge,environment}=require('./bridge.cjs')
const updater=require('./update.cjs')
// 可选组件不可用时仍启动原版引擎，避免更新文件缺失影响对话。
function startCompact(){
 try{
   const {Compact}=require('./compact/controller.cjs')
   return new Compact(root,store,notify)
 }catch{
   return {server:false,error:'上下文组件不可用',adapter:async()=>null,answer:()=>false,backgroundCheck(){},track(){},started(){},fallback(){},close(){}}
 }
}
let compact
const {permissions,checkPermissions,catalogItem,turnOptions}=require('./options.cjs')
const catalogs=new Map()
async function modelChoices(b,provider,refresh=false){
 const key=provider||''
 const cached=catalogs.get(key)
 if(!refresh&&cached&&Date.now()-cached.time<120000)return cached.rows
 const params={limit:100,includeHidden:false}
 if(provider)params.modelProvider=provider
 const rows=(await b.rpc('model/list',params,30000)).data.map(catalogItem)
 catalogs.set(key,{rows,time:Date.now()})
 return rows
}
const {readProfile,canUseCloud,quota}=require('./account.cjs')
const root=path.resolve(__dirname,'../../..'),native=path.join(root,'app')
const store=path.join(process.env.LOCALAPPDATA,'CodexPinned-0.177.4'),home=process.env.CODEX_HOME||path.join(os.homedir(),'.codex')
const local=path.join(store,'custom-ui'),data=path.join(store,'official-ui')
for(const d of [local,data,home])fs.mkdirSync(d,{recursive:true})
app.setPath('userData',local)
app.setAppUserModelId('Local.CodexStudio.v01774')
app.setName('Codex Studio')
const exe=path.join(root,'engine/bin/codex.exe')
const allowedDirs=new Set(),picked=new Set(),active=new Map(),known=new Map(),loaded=new Map()
let win,bridge,ready,checking,engineCheck,updateInfo,closing=false,lastDrop='',projects=[],nativeStarted=0
const {mode,prepare:prepareOfficial,requestedThread}=require('./official.cjs')
const notify=(method,params)=>{if(win&&!win.isDestroyed()&&!win.webContents.isDestroyed())win.webContents.send('notice',{method,params})}
const {routeFor}=require('./speech-route.cjs')
async function voiceRoute(d){
 const thread=d.id?known.get(checkThread(d.id)):{cwd:d.cwd?chooseDir(d.cwd):null}
 return routeFor(await start(),d.mode,thread)
}
const dictation=new (require('./dictation.cjs').Dictation)(notify,voiceRoute,home)
const clean=s=>String(s||'操作未完成').replace(/(Bearer\s+\S+|sk-[\w-]{12,})/gi,'[已隐藏]').slice(0,400)
const validId=s=>typeof s==='string'&&/^[\w-]{1,110}$/.test(s)
function worker(action){
 return new Promise((resolve,reject)=>{
  const w=new Worker(path.join(__dirname,'update.cjs'),{workerData:{studioUpdate:true,mode:action}})
  w.once('message',m=>m.ok?resolve(m.result):reject(Error(m.error)))
  w.once('error',()=>reject(Error('本地组件检查失败')))
  w.once('exit',c=>{if(c)reject(Error('组件检查进程意外退出'))})
 })
}
function update(action){
 if(checking)return checking
 checking=worker(action).then(result=>{updateInfo=result;return result}).catch(e=>{
    updateInfo={...(updateInfo||{}),status:clean(e.message),warning:true}
    return updateInfo
 }).finally(()=>{checking=null;notify('update',updateInfo)})
 return checking
}
async function launchNative(which,thread=null){
 if(checking)await checking
 if(Date.now()-nativeStarted<1400)return
 nativeStarted=Date.now()
 await worker('verify')
 const plan=await prepareOfficial(root,store,home,which,thread)
 try{
   const p=cp.spawn(plan.exe,plan.args,{env:plan.env,cwd:plan.cwd,detached:true,stdio:'ignore'})
   await new Promise((ok,bad)=>{p.once('spawn',ok);p.once('error',()=>bad(Error('官方界面未能启动，请检查副本文件')))})
   p.unref()
   // 窗口先启动。后台单独更新压缩策略，不替换原版界面中的任何文件。
   if(plan.compact){
     plan.compact.started(p.pid,'official')
     plan.compact.backgroundCheck()
     if(plan.compact.updating)await plan.compact.updating.catch(()=>{})
   }
 }finally{plan.compact?.close()}
}
function noteThread(t){
 if(!t?.id)return t
 const {id,cwd,projectId,name,preview,updatedAt,recencyAt,model,reasoningEffort,gitInfo,status,source,canAcceptDirectInput}=t
 if(cwd)allowedDirs.add(cwd)
 const item={id,cwd,projectId,name,modelProvider:t.modelProvider,preview:(preview||'').slice(0,170),updatedAt,recencyAt,model,reasoningEffort,branch:gitInfo?.branch,status,sub:typeof source==='object',canAcceptDirectInput}
 known.set(id,item);return item
}
function start(){
 if(ready)return ready
 const run=async(useExtension=true)=>{
   await engineCheck
   const adapter=useExtension?await compact.adapter():null
   let initialized=false
   const b=bridge=new Bridge(exe,home,local,[],adapter)
   b.on('disconnected',reason=>{
     if(bridge!==b||closing||!initialized)return
     ready=null;dictation.close();active.clear();loaded.clear();catalogs.clear();notify('offline',{message:reason})
   })
   b.on('event',({method,params:p})=>{
     if(!p||bridge!==b)return
     if(method==='thread/started'){notify(method,{thread:noteThread(p.thread)});return}
     if(method==='turn/started')active.set(p.threadId,p.turn.id)
     if(method==='turn/completed'&&active.get(p.threadId)===p.turn.id)active.delete(p.threadId)
     if(method==='thread/tokenUsage/updated')compact.track(p.threadId,p.tokenUsage)
     if(method==='account/updated'){dictation.accountChanged();catalogs.clear();notify('accountChanged',{});return}
     if(method==='account/rateLimits/updated'){
       const slice=quota(p)
       if(slice.windows.length)notify('quotaChanged',slice)
       return
     }
     if(/^(turn\/(started|completed|plan\/updated|diff\/updated)|thread\/(status\/changed|name\/updated|tokenUsage\/updated|archived|unarchived)|item\/(started|completed|agentMessage\/delta|plan\/delta|commandExecution\/outputDelta)|error|serverRequest\/resolved)$/.test(method))notify(method,p)
   })
   b.on('request',q=>{
     if(compact.answer(b,q))return
     if(['item/commandExecution/requestApproval','item/fileChange/requestApproval','item/tool/requestUserInput','item/permissions/requestApproval','mcpServer/elicitation/request'].includes(q.method)){
       notify('ask',q)
     }else if(q.method==='execCommandApproval'||q.method==='applyPatchApproval')b.answer(q.id,{decision:'denied'})
     else b.answer(q.id,null,'此交互需要在官方界面中处理')
   })
   try{
     const init=await b.start()
     if(path.resolve(init.codexHome).toLowerCase()!==path.resolve(home).toLowerCase())throw Error('共享配置目录不一致，已停止启动')
     initialized=true
     compact.started()
     return b
   }catch(e){
     b.stop()
     if(adapter){compact.fallback();return run(false)}
     throw e
   }
 }
 ready=run().catch(e=>{ready=null;bridge?.stop();throw e})
 return ready
}
function chooseDir(dir){
 if(!dir||!allowedDirs.has(dir)||!path.isAbsolute(dir)||!fs.statSync(dir,{throwIfNoEntry:false})?.isDirectory())throw Error('目录不存在，请重新选择项目文件夹')
 return dir
}
function checkThread(id){
 if(!validId(id)||!known.has(id))throw Error('会话未加载，请刷新后重试')
 return id
}
async function git(cwd,args){
 const cmd=path.join(process.env.ProgramFiles,'Git/cmd/git.exe')
 const out=await promisify(cp.execFile)(fs.existsSync(cmd)?cmd:'git.exe',['--no-optional-locks','-c','core.quotepath=false','-c','core.fsmonitor=false',...args],{windowsHide:true,cwd:chooseDir(cwd),timeout:9000,encoding:'utf8',maxBuffer:3*1024*1024})
 return out.stdout
}
function attachments(paths){
 const list=[]
 for(const file of (paths||[]).slice(0,16)){
   if(!file||!path.isAbsolute(file)||!fs.statSync(file,{throwIfNoEntry:false})?.isFile())continue
   picked.add(file);list.push(file)
 }
 return list
}
function inputFor(d){
 const input=[]
 for(const f of (d.files||[])){
   if(!picked.has(f))throw Error('请重新选择附件')
   if(/\.(jpg|jpeg|webp|png|gif)$/i.test(f))input.push({type:'localImage',path:f})
   else if(/\.(wav|mp3|ogg|m4a|flac)$/i.test(f))input.push({type:'localAudio',path:f})
   else input.push({type:'mention',name:path.basename(f),path:f})
 }
 if(d.text?.trim())input.push({type:'text',text:d.text.trim(),text_elements:[]})
 if(!input.length)throw Error('请输入内容或选择文件')
 return input
}
async function send(b,d){
 compact.backgroundCheck()
 const input=inputFor(d)
 let threadId=d.id
 if(threadId){
   checkThread(threadId)
   if(active.has(threadId)){
     const turnId=active.get(threadId)
     await b.rpc('turn/steer',{threadId,expectedTurnId:turnId,input})
     return {threadId,turnId,steered:true}
   }
 }
 const init={}
 const provider=known.get(threadId)?.modelProvider||null
 let row=null
 if(d.model){
   init.model=String(d.model)
   const rows=await modelChoices(b,provider).catch(()=>[])
   row=rows.find(item=>item.model===d.model)
 }
 const argsForTurn=turnOptions(d,row)
 if(!threadId){
   if(d.cwd)init.cwd=chooseDir(d.cwd)
   else{
     const now=new Date(),dt=[now.getFullYear(),String(now.getMonth()+1).padStart(2,'0'),String(now.getDate()).padStart(2,'0')].join('-')
     init.cwd=path.join(app.getPath('documents'),'Codex',dt,'chat-'+crypto.randomBytes(4).toString('hex'))
     fs.mkdirSync(init.cwd,{recursive:true})
   }
   if(d.projectId&&projects.find(p=>p.id===d.projectId&&p.roots.some(r=>r.path===init.cwd)))init.projectId=d.projectId
 }
 const cwd=init.cwd||known.get(threadId)?.cwd
 const cfg=d.access?{}:(await b.rpc('config/read',cwd?{cwd}:{})).config
 const policy=permissions(d.access,cfg)
 const signature=JSON.stringify(policy)
 if(!threadId||loaded.get(threadId)!==signature){
   const fresh=!threadId
   if(loaded.has(threadId)){
     await b.rpc('thread/unsubscribe',{threadId})
     loaded.delete(threadId)
   }
   const x=fresh?await b.rpc('thread/start',{...init,...policy,historyMode:'paginated'}):
                 await b.rpc('thread/resume',{threadId,excludeTurns:true,...init,...policy})
   threadId=x.thread.id
   try{checkPermissions(x,policy)}catch(e){
      await b.rpc('thread/unsubscribe',{threadId}).catch(()=>{})
      throw e
   }
   loaded.set(threadId,signature)
   noteThread(x.thread)
   if(fresh)notify('selected',{thread:noteThread(x.thread)})
 }
 const args={threadId,input,...argsForTurn}
 const x=await b.rpc('turn/start',args)
 if(x.turn.status==='inProgress')active.set(threadId,x.turn.id)
 return {threadId,turnId:x.turn.id}
}
function respond(b,d){
 const q=b.requests.get(d.id)
 if(!q)throw Error('此请求已处理')
 const ok=d.accept===true
 switch(q.method){
  case 'item/commandExecution/requestApproval':
  case 'item/fileChange/requestApproval':return b.answer(q.id,{decision:ok?'accept':'decline'})
  case 'item/permissions/requestApproval':return b.answer(q.id,{permissions:ok?q.params.permissions:{},scope:'turn'})
  case 'mcpServer/elicitation/request':return b.answer(q.id,{action:'decline',content:null,_meta:null})
  case 'item/tool/requestUserInput':{
   const answers={}
   for(const k of q.params.questions||[]){
    const value=String(d.answers?.[k.id]||'').trim()
    if(ok&&value)answers[k.id]={answers:[value]}
   }
   return b.answer(q.id,{answers})
  }
 }
}
async function dispatch(op,d={}){
 switch(op){
   case 'update':
     if(!['verify','manual','rollback'].includes(d))throw Error('未知操作')
     return update(d)
   case 'info':return {home,update:updateInfo||updater.info(root),version:app.getVersion(),theme:nativeTheme.themeSource}
   case 'native':
     if(!['skydive','official'].includes(d))throw Error('未知界面')
     return launchNative(d)
   case 'theme':
     if(['system','light','dark'].includes(d))nativeTheme.themeSource=d
     return
   case 'voiceStart':
     if(!win?.isFocused())throw Error('请在当前窗口内开始听写')
     return dictation.begin({token:d.token,mode:d.mode,id:d.id,cwd:d.cwd})
   case 'voiceInfo':{
     const plan=await voiceRoute(d)
     return {mode:plan.mode,label:plan.label,streaming:!!plan.streaming}
   }
   case 'voiceStop':return dictation.stop(d?.cancel===true)
   case 'copy':clipboard.writeText(String(d));return
   case 'configuration':{
     const file=path.join(home,'config.toml')
     if(fs.existsSync(file))shell.showItemInFolder(file)
     else await shell.openPath(home)
     return
   }
   case 'link':{
     const url=new URL(d)
     if(!['http:','https:'].includes(url.protocol)||url.username||url.password)throw Error('此链接不能在外部打开')
     return shell.openExternal(url.href)
   }
   case 'folder':{
      const r=await dialog.showOpenDialog(win,{title:'选择项目文件夹',properties:['openDirectory','createDirectory']})
      if(r.canceled)return null
      const f=r.filePaths[0];allowedDirs.add(f);return f
   }
   case 'open':{const dir=chooseDir(d);const msg=await shell.openPath(dir);if(msg)throw Error('无法打开目录');return}
   case 'files':{
      const r=await dialog.showOpenDialog(win,{title:'添加文件',properties:['openFile','multiSelections']})
      return attachments(r.filePaths)
   }
   case 'dropped':return attachments(d)
   case 'git':{
     try{
       const status=await git(d,['status','--short','--branch'])
       const result=(await Promise.allSettled([git(d,['diff','--no-ext-diff','--no-textconv','--']),git(d,['diff','--cached','--no-ext-diff','--no-textconv','--'])])).map(i=>i.value||'')
       return {status,diff:result.join('\n').trim().slice(0,200000)}
     }catch{return {status:'',diff:''}}
   }
 }
 const b=await start()
 switch(op){
  case 'initialize':{
     const res=await b.rpc('config/read',{})
     const c=res.config
     return {model:c.model,effort:c.model_reasoning_effort,access:c.sandbox_mode,approval:c.approval_policy,reviewer:c.approvals_reviewer,profile:c.default_permissions,tier:c.service_tier,provider:c.model_provider,active:[...active],pending:[...b.requests.values()]}
  }
  case 'account':return readProfile(b)
  case 'dot':case 'dotWeb':case 'limits':{
    const profile=await readProfile(b)
    if(!canUseCloud(profile,d?.id?known.get(d.id):null)){
      notify('accountChanged',{})
      throw Error('此功能需要使用 ChatGPT 账号和官方模型供应商')
    }
    if(op==='dot')return launchNative('dot')
    if(op==='dotWeb')return shell.openExternal('https://chatgpt.com/dots')
    return quota(await b.rpc('account/rateLimits/read',{excludeResetCreditDetails:true},20000))
  }
  case 'models':{
    const provider=d?.id?known.get(d.id)?.modelProvider:null
    return modelChoices(b,provider,Boolean(d?.refresh))
  }
  case 'accessConfig':{
    const cfg=(await b.rpc('config/read',d?.cwd?{cwd:chooseDir(d.cwd)}:{})).config
    return {access:cfg.sandbox_mode,approval:cfg.approval_policy,profile:cfg.default_permissions,reviewer:cfg.approvals_reviewer}
  }
  case 'projects':{
    projects=(await b.rpc('project/list',{limit:100})).data||[]
    for(const p of projects)for(const r of p.roots||[])allowedDirs.add(r.path)
    return projects.map(({id,name,roots})=>({id,name,roots}))
  }
  case 'addProject':{
   const dir=chooseDir(d)
   const result=await b.rpc('project/create',{name:path.basename(dir)||dir,roots:[{path:dir}],idempotencyKey:crypto.randomUUID()})
   return result.project?.id
  }
  case 'list':{
    const p={archived:d.archive===true,limit:80,sortKey:'updated_at',modelProviders:[],useStateDbOnly:true,sourceKinds:['cli','appServer','vscode','unknown']}
    if(d.cursor)p.cursor=d.cursor
    if(d.search)p.searchTerm=String(d.search).trim().slice(0,200)
    const res=await b.rpc('thread/list',p)
    return {list:res.data.map(noteThread),cursor:res.nextCursor}
  }
  case 'read':{
    const threadId=checkThread(d.id)
    const r=await b.rpc('thread/turns/list',{threadId,sortDirection:'desc',limit:10,itemsView:'full',cursor:d.cursor||null})
    return {turns:r.data.reverse().map(t=>({id:t.id,status:t.status,error:t.error,items:t.items||[]})),cursor:r.nextCursor}
  }
  case 'rename':return b.rpc('thread/name/set',{threadId:checkThread(d.id),name:String(d.name).trim().slice(0,200)})
  case 'archive':case 'unarchive':{
    const threadId=checkThread(d)
    if(active.has(threadId))throw Error('请等本次任务结束再归档')
    const r=await b.rpc('thread/'+op,{threadId})
    loaded.delete(threadId);return Boolean(r)
  }
  case 'skills':{
    const s=await b.rpc('skills/list',d?{cwds:[chooseDir(d)]}:{})
    return (s.data||[]).flatMap(i=>i.skills||[]).filter(x=>x.enabled).map(x=>({name:x.name,description:x.shortDescription||x.description||'',path:x.path}))
  }
  case 'plugins':{
    const r=await b.rpc('plugin/list',d?{cwds:[chooseDir(d)]}:{})
    return (r.marketplaces||[]).flatMap(x=>x.plugins||[]).map(x=>({name:x.name||x.id,description:x.interface?.shortDescription||x.description||'',enabled:x.enabled,installed:x.installed}))
  }
  case 'send':return send(b,d)
  case 'stop':{
    const threadId=checkThread(d),turnId=active.get(threadId)
    if(!turnId)throw Error('这轮任务已结束，或正在其他窗口运行')
    return b.rpc('turn/interrupt',{threadId,turnId})
  }
  case 'answer':return respond(b,d)
  default:throw Error('操作未开放')
 }
}
function create(){
 const w=win=new BrowserWindow({title:'Codex Studio',width:1360,height:892,minWidth:800,minHeight:560,show:false,
  icon:path.join(native,'resources/icon-chatgpt.ico'),frame:false,backgroundColor:nativeTheme.shouldUseDarkColors?'#212121':'#ffffff',
  webPreferences:{preload:path.join(__dirname,'preload.cjs'),sandbox:true,contextIsolation:true,nodeIntegration:false,webSecurity:true,webviewTag:false,spellcheck:false,backgroundThrottling:false}})
 w.webContents.setWindowOpenHandler(()=>({action:'deny'}))
 w.webContents.on('will-navigate',e=>e.preventDefault())
 w.webContents.on('will-attach-webview',e=>e.preventDefault())
 w.on('blur',()=>dictation.blur())
 w.webContents.on('render-process-gone',()=>dictation.close())
 w.webContents.on('did-start-loading',()=>dictation.close())
 w.on('maximize',()=>notify('maximized',true))
 w.on('unmaximize',()=>notify('maximized',false))
 w.on('close',e=>{
   if(closing)return
   if(active.size&&dialog.showMessageBoxSync(w,{type:'question',message:'还有正在执行的任务',detail:'关闭自制界面会中断它启动的任务。',buttons:['继续运行','停止并退出'],defaultId:0,cancelId:0})===0){e.preventDefault();return}
   if(checking){e.preventDefault();w.hide();checking.finally(()=>{if(!w.isDestroyed())w.close()})}
 })
 w.once('ready-to-show',()=>w.show())
 w.loadFile(path.join(__dirname,'index.html'))
}
function foreground(){if(!win||win.isDestroyed())return;if(win.isMinimized())win.restore();win.show();win.focus()}
// 只在 Studio 完整启动时提示。不会在运行中的会话里自动替换文件。
let startPending=true,pendingRelease=null,finishingCheck=false
const manualRelease=()=>require('./release-dialog.cjs').startup(root,store,{manual:true}).catch(()=>false)
const maintenance=process.argv.indexOf('--studio-maintenance')
if(maintenance>0){
  // MCP 应用中的手动检查与下载沿用 Electron 的匿名网络能力，不打开第二个工具窗口。
  const jobId=process.argv[maintenance+1]
  const workerDir=path.join(store,'maintenance')
  fs.mkdirSync(workerDir,{recursive:true})
  app.setPath('userData',workerDir)
  app.whenReady().then(async()=>{
    Menu.setApplicationMenu(null)
    const ctx={root,store,version:require('./package.json').version}
    await require('./studio/jobs.cjs').worker(ctx,jobId,require('./release-net.cjs').transport(require('electron')))
  }).then(()=>app.quit(),()=>app.exit(1))
}else if(!app.requestSingleInstanceLock())app.quit()
else{
 app.on('second-instance',(_,args)=>{if(startPending)return;if(args.includes('--studio-check-now')){void manualRelease();return}const m=mode(args);if(m)launchNative(m,requestedThread(args)).catch(e=>dialog.showErrorBox('启动失败',clean(e.message)));else foreground()})
 app.whenReady().then(async()=>{
  Menu.setApplicationMenu(null)
  session.defaultSession.setPermissionRequestHandler((_w,_p,cb)=>cb(false))
  session.defaultSession.setPermissionCheckHandler(()=>false)
  session.defaultSession.on('will-download',e=>e.preventDefault())
  if(process.argv.includes('--studio-check-now')){await manualRelease();app.quit();return}
  const m=mode(process.argv)
  const regular=m==='official'||!m
  if(regular&&!requestedThread(process.argv)){
    const flow=require('./launch-flow.cjs')
    const check=options=>require('./release-dialog.cjs').startup(root,store,options)
    const status=await flow.startup(update('auto'),check,flow.knownUpdate(store))
    pendingRelease=status.complete
    if(status.install){app.quit();return}
    finishingCheck=!!m
    updater.prefetch(root)
  }
  startPending=false
  if(m){
    try{if(!regular)await update('auto');await launchNative(m,requestedThread(process.argv))}catch(e){dialog.showErrorBox('启动失败',clean(e.message))}
    // 只让轻量启动器继续后台重试，正式窗口已启动，不等待远端重连。
    if(pendingRelease)await pendingRelease
    finishingCheck=false
    app.quit();return
  }
  compact=startCompact()
  ipcMain.handle('call',async(e,op,d)=>{
   if(e.sender!==win?.webContents||e.senderFrame!==win.webContents.mainFrame)return {error:'未知来源'}
   try{return {data:await dispatch(op,d)}}catch(err){return {error:clean(err.message)}}
  })
  ipcMain.on('window',(e,key)=>{
    if(e.sender!==win?.webContents)return
    if(key==='min')win.minimize()
    if(key==='max')win.isMaximized()?win.unmaximize():win.maximize()
    if(key==='close')win.close()
  })
  engineCheck=worker('engine')
  engineCheck.catch(()=>{})
  create()
  compact.backgroundCheck()
 }).catch(e=>{dialog.showErrorBox('无法启动',clean(e.message));app.quit()})
 app.on('window-all-closed',()=>{if(!startPending&&!finishingCheck)app.quit()})
 app.on('before-quit',()=>{closing=true;dictation.close();bridge?.stop();compact?.close()})
}
