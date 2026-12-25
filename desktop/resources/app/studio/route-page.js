
// 路由记录按本条请求中选择的模型对照。轻量子代理和正常的压缩请求默认不计入主会话。
const endings={completed:'已正常结束',interrupted:'中断后可继续',failed:'未完成',unknown:'结束标记缺失',untracked:'未记录'}
function routeLineView(p,index){
 const role=p.kind==='compact'?'前台压缩':p.kind==='background'?'后台压缩':p.role==='agent'?'子代理':p.role==='internal'?'内部任务':'主会话'
 const title=mlabel(p.expected)+(p.mismatch||p.conflict?' → '+mlabel(p.reported):'')
 const seen=routeLabels[observed(p)]||'证据不足'
 return '<details class="detail" data-route-row="'+index+'"><summary><div><div class="line"><b>'+esc(title)+'</b>'+chip(seen,routeClass(p))+
   (p.tierChanged?chip('档位变化','warn'):'')+(['failed','unknown','interrupted'].includes(p.finish)?chip(endings[p.finish],p.finish==='failed'?'warn':''):'')+
   '</div><div class="caption">'+esc(stamp(p.at))+' · '+role+' · '+routeNames[p.source]+'</div></div><div><strong>'+duration(p.firstTextMs)+'</strong><div class="caption">首字</div></div>'+icon('right')+
   '</summary><div class="details"></div></details>'
}
// 最多 80 条的详情不再全部创建。展开时只渲染当前行，收起即释放。
function routeDetails(p){
 const signs=p.suggestion==='configured'?'回包符合你指定的较轻对照型号，不证明底层计算资源。':
   p.suggestion==='named'?'同一系列的型号标识变为 mini 或 nano，提示可能降档。':
   p.conflict?'响应头、响应体或不同阶段的模型标识不一致，需要复核。':
   p.mismatch?'本条服务端标识与请求不同，不能仅凭名称推断强弱。':
   p.header?'这是服务端报告的模型名，不是底层部署证明。':p.body?'响应体可能仅回显请求值，不能据此排除转发变化。':
   '本次未得到可对照的模型名，不参与差异比例计算。'
 const pairs1=pairs([
   ['请求模型',p.expected],['响应头模型',p.header],['响应体模型',p.body],['握手标识',p.connection],
   ['请求档位',p.requestedTier],['返回档位',p.reportedTier],['推理强度',p.effort],['通道',p.transport==='ws'?'WebSocket':p.transport==='http'?'HTTP':'未知'],
   ['流结束状态',endings[p.finish]],['首事件',duration(p.firstEventMs)],['首个输出',duration(p.firstOutputMs)],['首字',duration(p.firstTextMs)],['请求耗时',duration(p.elapsedMs)],
   ['请求尝试',num(p.attempts)],['连接复用',p.transport==='ws'?(p.reused?'是':'否'):'—'],
   ['未命中输入',num(p.input-p.cached)],['输出 Token',num(p.tokens)],['匿名会话',p.thread],['响应编号',p.response]
 ])
 return '<p>'+esc(signs)+'</p>'+pairs1+
   '<div class="end" style="margin-top:12px">'+(state.routeThread?'':link('route-thread','只看这个会话','data-val="'+esc(p.thread)+'"'))+
   link('route-usage','查看会话用量','data-val="'+esc(p.thread)+'"')+'</div>'
}
function routeRows(r){
 return state.routeList==='recent'?r.recent:state.routeList==='flows'?r.flows||[]:r.issues
}
document.addEventListener('toggle',event=>{
 const row=event.target
 if(!row?.isConnected||row.dataset?.routeRow==null||state.route!=='routes'||!state.routeData?.report)return
 const div=row.querySelector('.details'),data=routeRows(state.routeData.report)[Number(row.dataset.routeRow)]
 if(div)div.innerHTML=row.open&&data?routeDetails(data):''
},true)
function activePanel(s){
 const t=s.trend,today=s.today
 const stateLabel={drop:'能力样本偏低',ceiling:'基线接近满分',collecting:'积累基线中',stable:'未见持续下降'}[t.state]
 const chosen=s.samples.find(x=>x.grade)
 const drift=t.reasoning
 const shift=drift?.state==='more'||drift?.state==='less'
 const cost=shift?'最近抽测的推理量中位数由 '+num(drift.previous)+' 变为 '+num(drift.recent)+' Token。开销形态有变化，但不能单凭用量推断换模。':''
 const msg=t.state==='collecting'?'同模型同强度至少需要 8 次基线和 4 次近期有效抽测。重复题面不会增加独立样本数。':
   t.state==='drop'?'近 4 次中至少 3 次较低，且均分降幅达到 '+num(t.threshold)+' 个百分点。该组题表现异常，无法据此确认换模。':
   t.state==='ceiling'?'该组题基线接近满分，对相近型号的区分能力有限。':'未触发持续下降规则。一次答错、响应变慢、推理量变化都不足以认定降级。'
 const budget=s.scheduled&&s.allowance?.blocked?'定时抽测已暂停':s.scheduled?'每 '+num(s.every)+' 分钟 · 今日自动 '+num(today.scheduled)+' / '+num(s.dailyLimit)+' 次'+(today.scheduled>=s.dailyLimit?' · 今日已达上限':s.next?' · 下次 '+stamp(s.next):' · 等待计时'):'自动抽测未开启'
 const head='<div class="between"><div class="line"><b>'+esc(mlabel(s.model))+'</b>'+chip(({low:'低',medium:'中',high:'高'})[s.effort])+
    chip(stateLabel,t.state==='drop'?'warn':'')+'</div>'+btn('probe-now',s.running?'正在抽测…':'订阅抽测…','',s.running||!s.enabled?'disabled':'','chart')+'</div>'
 const recent=s.samples.slice(0,10)
 const lines=recent.map(row=>{
   const label=row.grade?pct(row.grade.score):row.reason||'无评分'
   const signal=row.changed?chip(routeLabels[row.changed]||'标识异常','warn'):''
   return '<details class="detail"><summary><div><div class="line">'+chip(row.scheduled?'定时':'手动')+signal+' '+esc(stamp(row.at))+'</div><div class="caption">额外用量 '+num(row.usage?.total)+' · '+duration(row.route?.elapsedMs)+'</div></div><div><strong>'+esc(label)+'</strong></div>'+icon('right')+'</summary><div class="details">'+
      pairs([['目标模型',row.model],['响应头',row.route?.header],['响应体',row.route?.body],['输入',num(row.usage?.input)],['输出',num(row.usage?.output)],['其中推理',num(row.usage?.reasoning)],['抽测强度',row.effort],
      ...(row.grade?levelLabels.map((name,i)=>[name,row.grade.blocks[i]+' / 2']):[])])+'</div></details>'
 }).join('')
 return group('独立能力抽测','<div class="card"><div class="inset">'+head+
  '<div class="metrics probe-stats">'+stat('最近一次',pct(chosen?.grade?.score),chosen?stamp(chosen.at):'暂无有效成绩',false)+
  stat('历史基线',pct(t.baseline),'至多 24 个样本',false)+stat('最近均分',pct(t.recent),t.recentN+' 个样本',false)+
  stat('今日额外 Token',today.total,num(today.count)+' 次，含失败尝试')+'</div><p class="help">'+esc(msg)+'</p><p class="help">'+esc(budget)+' · '+link('settings','设置抽测')+'</p>'+
  (s.changed?note('有 '+num(s.changed)+' 次抽测的返回型号不同或标识冲突，已从同型号能力趋势中排除。','warning'):'')+
  (cost?note(cost):'')+'<p class="caption">独立合成题只测试所选订阅模型，不是对某一条旧请求的复演。不会重试、替换模型或转用计费 API。</p></div>'+
  (lines?'<div class="samplelist">'+lines+'</div>':'')+'</div>')
}
function routePage(data){
 const {report:r,status:s}=data
 const next=s.nextScan&&s.nextScan>Date.now()?' · 下次 '+stamp(s.nextScan):''
 const subtitle=s.enabled?'每 '+s.interval+' 分钟核对本机记录 · 不调用模型'+next:'路由采集已暂停'
 const head=heading('路由检测',subtitle,btn('scan-now','立即检测','',s.enabled?'':'disabled','refresh'))
 if(!r)return head+empty('还没有开启路由观测','请先启用后台用量统计和路由观测。','chart',btn('settings','前往设置'))
 const a=r.all
 const choices={'':'全部型号'}
 for(const name of new Set([...r.models.map(v=>v.label),...(state.knownModels||[]),state.routeModel].filter(Boolean))){
   if(name!=='未标明')choices[name]=mlabel(name)
 }
 state.knownModels=Object.keys(choices).slice(-32)
 const filter='<div class="line filters">'+select('range',routeRanges,state.range,'检测时段')+select('role',routeRoles,state.role,'请求范围')+
   select('route-model',choices,state.routeModel,'请求型号')+
   '<span class="caption">'+(r.newest?'最新请求 '+esc(stamp(r.newest)):'等待新请求')+'</span></div>'+
   (state.routeThread?'<div class="line filters">'+chip('会话 '+state.routeThread,'blue')+link('route-clear','显示全部会话')+'</div>':'')
 const ratio=a.known?num(a.mismatch)+' / '+num(a.known):'—'
 const overview='<div class="metrics card inset route-overview">'+
   stat('可对照标识',num(a.known)+' / '+num(a.total),'响应头 '+num(a.header)+' · 仅回包 '+num(a.echo),false)+
   stat('标识不同',ratio,a.known?pct(a.pct)+' · 冲突 '+num(a.conflict):'无可比较数据',false)+
   stat('疑似降档',a.known?num(a.lower):'—',s.lowerModel==='none'?'仅同系列轻量标记':'对照 '+mlabel(s.lowerModel),false)+
   stat('首字中位数',duration(a.answer.median),a.answer.n?'P95 '+duration(a.answer.p95):'暂无文本样本',false)+'</div>'
 const uncertain='名称来自服务端；仅有握手或没有标识时不参与计算。回显一致不等于底层模型已获验证。'
 const signs=[a.mismatch?'有 '+num(a.mismatch)+' 条回包型号不同':'',a.conflict?num(a.conflict)+' 条标识冲突':''].filter(Boolean)
 const alert=signs.length?note(signs.join('、')+(signs.length===2?'（可能重合）':'')+'。可在请求记录中查看具体型号。','warning'):
  a.total&&a.known===0?note('当前时段没有逐响应的模型标识，无法判断是否换模。'):
  a.total===0?note('此范围内还没有可用的路由记录。请检查筛选条件，或用 c6 开始新的请求。'):
  '<p class="help">'+esc(uncertain)+'</p>'
 const observed=routeRows(r)
 const states='<div class="help">流中断后可继续 '+num(a.interrupted)+' · 未完成 '+num(a.unavailable)+' · 结束标记缺失 '+num(a.unknownEnd)+'。旧版缺失标记不算请求失败。</div>'
 const details=group('请求记录',states+(observed.length?'<div class="card">'+observed.map(routeLineView).join('')+'</div><p class="help">按时间倒序，最多列出 80 条。档位变化不等同于换模。</p>':
    empty('没有符合条件的观测',state.routeList==='recent'?'换一个时段或请求范围试试。':'同一请求可能有多项变化。','list')),
    segments({recent:'最近',events:'有变化',flows:'流状态'},state.routeList,'route-list'))
 const help='<div class="help">'+(a.missing?num(a.missing)+' 条缺少本次标识。':'')+(r.old?num(r.old)+' 条旧记录未采集，未参与计算。':'')+(r.unread||r.bad?' 不可读文件 '+num(r.unread)+'，格式异常 '+num(r.bad)+'。':'')+
  (r.all.conflict||r.all.mismatch?' '+esc(uncertain):'')+'</div>'
 const timeRows=r.models.map(d=>[esc(mlabel(d.label)),num(d.total),num(d.known),pct(d.pct),duration(d.first.median),duration(d.answer.median),duration(d.duration.median)])
 const timing=r.models.length?group('按请求模型比较',table(['型号','响应','有标识','差异率','首事件','首字','完成时间'],timeRows)+'<p class="help">时延取中位数，包含网络和服务端处理时间。首字只统计收到文本增量的响应。</p>'):''
 const last=s.last?'<div class="caption">最近'+(s.last.automatic?'定时':'手动')+'检查 '+esc(stamp(s.last.at))+' · '+esc(routeRanges[s.last.range]||'')+' · '+num(s.last.known)+' 条可对照</div>':''
 return head+filter+overview+guardHint(s.allowance,s.scheduled)+alert+chartShell(r,s)+help+(state.chart==='grade'?activePanel(s)+timing+details:timing+activePanel(s)+details)+last
}
async function loadRoute(){
 const force=state.manual
 state.manual=false
 const data=await call(force?'studio_route_scan':'studio_route_read',{range:state.range,role:state.role,
   ...(state.routeThread?{thread:state.routeThread}:{}),...(state.routeModel?{model:state.routeModel}:{})})
 state.routeData=data
 if(force)toast('已核对现有记录，未发起模型请求。')
 return routePage(data)
}
async function routeAction(action,val){
 if(action==='route-thread'||action==='route-usage'){
   if(!/^[a-f0-9]{8,32}$/.test(val)){toast('此记录没有有效的匿名会话编号。');return}
   if(action==='route-usage'){
     state.thread=val;state.family=false;state.build='';state.detail='requests'
     state.period=state.range==='30d'?'month':'week'
     return go('home')
   }
   if(state.route!=='routes'){
     state.range=state.period==='today'?'24h':state.period==='week'||state.period==='yesterday'?'7d':'30d'
     state.role='all';state.routeModel='';state.routeList='recent';state.chart='models'
   }
   state.routeThread=val
   return go('routes')
 }
 if(action==='route-clear'){state.routeThread='';return refresh()}
 if(action==='scan-now'){state.manual=true;return refresh()}
 if(action==='route-list'||action==='chart'){
   if(action==='route-list')state.routeList=val
   else state.chart=val
   main.innerHTML=routePage(state.routeData)
   paintPlot();return
 }
 if(action==='clear-index'){
   if(!await ask('清理用量查询索引？','只移除可重新生成的本机统计缓存。不会删除聊天、原始用量、工具归档或备份。','清理索引'))return
   const v=await call('studio_clear_index',{accept:true})
   toast('已移除 '+v.cleared+' 条可再生成的索引。');return
 }
 if(action==='probe-now'){
   const s=state.routeData.status
   const quotaAck=s.allowance?.blocked?(s.allowance.low?'low':'unknown'):'ok'
   const warning=guardText(s.allowance,true)
   if(!await ask(warning?'仍要消耗订阅额度抽测？':'使用一次订阅抽测？',(warning?warning+'\n':'')+mlabel(s.model)+' · '+({low:'低',medium:'中',high:'高'})[s.effort]+'推理强度。\n只发送预置合成题，不包含聊天、文件或项目内容。会消耗订阅额度，测试失败也可能已经计量。','发送合成题'))return
   const button=document.querySelector('[data-act="probe-now"]')
   if(button){button.textContent='正在抽测…';button.disabled=true}
   let reply
   try{reply=await call('studio_probe_once',{accept:true,model:s.model,effort:s.effort,quotaAck})}
   catch(error){if(button){button.textContent='订阅抽测…';button.disabled=false}throw error}
   state.chart='grade';await refresh(true)
   toast(reply.grade?'本次答对 '+reply.grade.correct+' / 8 项，额外用量 '+num(reply.usage?.total)+' Token。':reply.reason||'本次没有有效评分。')
 }
}
