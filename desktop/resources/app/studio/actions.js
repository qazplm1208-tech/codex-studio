// 续接、升级与备份均由明确的界面动作触发。预览不创建会话。
async function loadTasks(){
 const p=state.preview
 if(p&&state.selected){
   const title=state.selected.title
   const hours=p.minutes>=60?num(p.minutes/60)+' 小时':num(p.minutes)+' 分钟'
   const options=p.previous?segments({now:'最新进度',previous:'上次已确认'},p.confirmed?'previous':'now','history'):''
   return '<div class="between" style="margin-bottom:16px">'+btn('back','全部任务','','','back')+options+'</div>'+
    heading(title,'上次记录 '+hours+' 前 · 最近输入 '+num(p.input)+' Token')+
    guardHint(p.allowance)+
    (p.cached?note('当前为上次保留的本机快照，可能不含最新进度。','warning'):'')+
    (p.interrupted?note('末轮未确认完成，可能仍在运行或已中断。请先核对原窗口。','warning'):'')+
    note(p.suggestLight?'间隔较长且上次输入量大。建议先核对下面的笔记；需要原有细节、附件或完整上下文时仍打开原会话。':p.large&&p.allowance?.low?'上次输入量大且当前额度较少。原会话可能仍有缓存，打开本身不会重发请求。':'建议完整打开原会话，优先复用已有上下文。')+
    group('精简续接预览','<div class="caption">本机笔记 '+bytes(p.noteBytes)+' · 不含新会话公用指令与工具定义</div><pre class="note-body">'+esc(p.note)+'</pre>'+
      '<p class="help">只创建一条本机笔记，不发起模型请求。下次在新会话发消息时，以上笔记才会随上下文提交。原会话和附件保留在原处。</p>')+
    '<div class="taskbar">'+btn('open','打开原会话',p.suggestLight?'':'primary','data-val="'+p.thread+'"')+
    btn('continue','精简续接…',p.suggestLight?'primary':'')+'</div>'
 }
 const result=await query('tasks',{search:state.search,page:state.taskPage})
 const items=result.items.map(x=>'<div class="row"><div><h3>'+esc(x.title)+'</h3><p class="muted">'+esc(stamp(x.time))+' · <code>'+esc(x.thread)+'</code></p>'+
    (x.hint?'<div class="line">'+(x.hint.suggestLight?chip('建议精简续接','blue'):x.hint.expensive?chip('注意额度','warn'):'')+'<span class="caption">上次输入 '+num(x.hint.input)+'</span></div>':'')+'</div>'+
   '<div class="end">'+(result.enabled?btn('preview','预览笔记',x.hint?.suggestLight?'primary':'','data-val="'+esc(x.thread)+'"'):'')+btn('open','打开原会话','','data-val="'+esc(x.thread)+'"')+'</div></div>').join('')
 state.tasks=result.items
 return heading('接续任务','完整打开原会话，或预览进度后在新会话继续。')+
   '<div class="searchline"><input class="search" type="search" id="task-search" placeholder="搜索本机会话标题或匿名编号" maxlength="112" value="'+esc(state.search)+'" aria-label="搜索会话">'+glyph('search','搜索','search')+'</div>'+
   guardHint(result.allowance)+(!result.enabled?note('精简续接已关闭。仍可以打开原会话。'):'')+
   (items?'<div class="tasks">'+items+'</div>'+pager(result):empty('没有找到会话',state.search?'请换个关键词重试。':'启动过的本机会话会显示在这里。','clock'))
}
async function showPreview(thread,confirmed){
 const selected=state.tasks?.find(x=>x.thread===thread)||state.selected
 if(!selected)return
 const seq=++state.sequence
 const data=await query('preview',{thread,confirmed})
 if(seq!==state.sequence)return
 state.selected=selected;state.preview=data;await refresh()
}
function row(title,remark,controls='',cls=''){
 return '<div class="row '+cls+'"><div><h3>'+esc(title)+'</h3>'+(remark?'<p class="muted">'+esc(remark)+'</p>':'')+'</div>'+controls+'</div>'
}
function formatJob(job){
 if(!job)return ''
 const labels={starting:'正在启动检查…',checking:'正在查询 GitHub 正式版…',complete:'检查完成',waiting:'等待完全退出后回退',
  downloading:'正在下载并校验',cancelled:'操作已取消',failed:'操作未完成，原版本已保留。',changed:'版本已变化，请重新检查。',
  launching:'正在打开安装向导…',wizard:'已打开安装向导。请保存工作并退出 Studio 后再安装。'}
 const download=job.phase==='downloading'
 const value=download&&job.total?Math.min(100,100*job.bytes/job.total):0
 return '<div class="note"><div class="between"><b>'+esc(labels[job.phase]||'正在处理…')+(download?' · '+pct(value,1):'')+'</b>'+
  (job.busy?link('cancel','取消','data-val="'+esc(job.id)+'"'):'')+'</div>'+
  (download?track(value)+'<div class="caption">'+bytes(job.bytes)+' / '+bytes(job.total)+'</div>':'')+
  (job.phase==='waiting'?'<div class="help">请先保存任务，然后从托盘退出 Studio 和 Skydive。回退需再次确认。等待至 '+esc(stamp(job.until))+'，超时自动取消。</div>':'')+'</div>'
}
async function loadUpdates(){
 const [s,b]=await Promise.all([query('status'),query('snapshots').catch(()=>({error:true,items:[]}))])
 state.status=s
 const disabled=s.job?.busy?'disabled':''
 const fresh=s.newer&&s.latest
 const latest=fresh?'可更新至 '+s.latest:s.result==='current'?'当前为最新正式版':s.latest?'上次发现 '+s.latest:'暂未检查'
 const data='<div class="card">'+row('Codex Studio '+s.version,'固定引擎 0.177.4 · '+latest,
   '<div class="end">'+btn('check','检查更新','',disabled,'refresh')+(fresh?btn('upgrade','下载并安装…','primary',disabled,'download'):'')+'</div>','mob')+
   row('原版界面 '+(s.official||''),'OpenAI 直链 · 已缓存 '+(s.cached||'暂无记录')+' · 上次确认 '+stamp(s.checked),
     chip(s.paused?'已暂停 '+s.paused:'自动检查',s.paused?'warn':''),'mob')+
   row('回退程序',s.previous?'保留当前聊天和设置，不覆盖正在使用的数据库。':'覆盖升级后才有可回退的程序版本。',
     s.previous?btn('rollback','回退到 '+s.previous+'…','warn',disabled,'restore'):chip('无上一版'),'mob')+'</div>'
 const history='<p class="help">上次检查：'+stamp(s.lastCheck)+'　上次成功：'+stamp(s.lastSuccess)+'</p>'
 const notice=s.error?note(s.error,'warning'):''
 const snapshots=b.items.map(x=>'<div class="row mob"><div><h3>'+esc(stamp(x.created))+' · '+esc(x.version)+'</h3><p class="muted">'+num(x.count)+' 个文件 · 新增 '+bytes(x.newBytes)+' · 复用 '+bytes(x.reused)+'</p></div>'+
   '<div class="end">'+btn('verify','核验','','data-val="'+esc(x.id)+'"')+btn('export','导出…','','data-val="'+esc(x.id)+'"')+'</div></div>').join('')
 const status=s.values.autoBackup?'已开启 · 保留 '+s.values.backupRetention+' 份':'已关闭'
 return heading('更新和备份','安装或回退前请先保存工作。程序不会自动关闭当前窗口。')+
  data+history+formatJob(s.job)+notice+(s.paused&&s.reason?note(s.reason,'warning'):'')+
  group('升级前备份','<div class="card">'+(snapshots||empty(b.error?'备份清单暂不可读':'尚无备份',
    b.error?'请使用创建备份的 Windows 账户。':'启用后，下一次覆盖升级会自动创建加密快照。','folder'))+'</div><p class="help">快照包含配置和必要数据库，不包含完整聊天原件、附件或登录文件。导出只写入新的本机目录。</p>',
    link('settings',status))+(state.exported?note('已导出到：'+state.exported):'')
}
async function loadSettings(){
 const data=await call('studio_settings_read')
 const blocks=data.layout.map(g=>{
   const rows=g.items.filter(x=>x.kind==='property').map(item=>{
      const k=item.property,p=data.schema.properties[k],v=data.values[k]
      const attrs=' data-setting="'+esc(k)+'" aria-label="'+esc(p.title)+'"'
      const control=p.type==='boolean'?'<label class="switch"><input type="checkbox" role="switch" '+attrs+(v?' checked':'')+'></label>':
        p.type==='string'?'<select'+attrs+'>'+p.enum.map(k=>opt(k,({low:'低',medium:'中',high:'高',none:'不指定'})[k]||k,v)).join('')+'</select>':
        '<input type="number" '+attrs+' min="'+p.minimum+'" max="'+p.maximum+'" value="'+v+'">'
      return row(p.title,p.description,control)
   }).join('')
   return group(g.title,'<div class="settings">'+rows+'</div>')
 }).join('')
 const freed=data.memory?Math.max(0,data.memory.before-data.memory.after):0
 const memory=data.memory?'<p class="help">上次后台整理 '+esc(stamp(data.memory.at))+' · '+num(data.memory.trimmed)+' 个空闲渲染进程，工作集当时减少 '+bytes(freed)+'。返回窗口时可能重新加载这些页面。</p>':''
 return heading('Studio 设置','修改后自动保存，仅作用于本机 Studio。')+blocks+memory+
  group('本机查询加速',row('用量索引','仅清理可重新生成的匿名计数，不删除原始记录。',btn('clear-index','清理索引…'),'mob'))
}
async function taskAction(action,val){
 if(action==='search'){
   state.search=$('task-search').value.trim();state.taskPage=0;return refresh()
 }
 if(action==='back'){state.selected=null;state.preview=null;return refresh()}
 if(action==='preview')return showPreview(val,false)
 if(action==='history')return showPreview(state.selected.thread,val==='previous')
 if(action==='open'){
   await call('studio_open',{thread:val})
   return toast('已请求打开原会话。')
 }
 if(action==='continue'){
   const p=state.preview
   if(!p||!await ask('新建精简续接会话？','只写入刚才预览的笔记，不会发起模型请求或修改原会话。','确认创建'))return
   const done=await call('studio_continue',{thread:p.thread,confirmed:p.confirmed,digest:p.digest,accept:true})
   state.preview=null;state.selected=null
   await refresh()
   return toast(done.opened?'续接笔记已保存。若未跳转，请查找“接续 · ”。':'笔记已保存，请在原版窗口查找“接续 · ”。')
 }
 if(action==='verify'){
   toast('正在核验备份…')
   const info=await query('verify',{backup:val})
   return toast('核验通过，'+num(info.count)+' 个文件完整。')
 }
 if(action==='export'){
   if(!await ask('导出明文备份？','新目录中会包含私有设置和数据库。请妥善保管，不会覆盖在线数据。','确认导出'))return
   toast('正在验证并导出…')
   const result=await call('studio_export',{backup:val,accept:true})
   state.exported=result.target
   await refresh(true);return toast('已导出到新目录，位置见备份列表下方。')
 }
 if(action==='check'){await call('studio_check');return refresh(true)}
 if(action==='cancel'){await call('studio_cancel',{id:val});return refresh(true)}
 if(action==='upgrade'||action==='rollback'){
   const back=action==='rollback',version=back?state.status.previous:state.status.latest
   const detail=back?'完全退出应用后，会核验旧版并请求系统确认。聊天和配置保持不变。等待期间可取消。':
     '将从 GitHub 下载并核对 SHA-256，完成后打开安装向导。安装器未签名，只有手动确认才会安装。'
   if(!await ask((back?'退出后回退到 ':'更新至 ')+version+'？',detail,back?'等待退出':'下载并打开向导'))return
   await call(back?'studio_rollback':'studio_upgrade',{version,accept:true})
   return refresh(true)
 }
}
