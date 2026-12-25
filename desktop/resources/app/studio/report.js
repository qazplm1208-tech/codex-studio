// 仅显示本次查询返回的数字。历史不可读、采集未开启与计数为零是不同情况。
const periods={today:'今天',yesterday:'昨天',week:'近 7 天',month:'近 30 天',custom:'自定义'}
const dimensions={models:'模型与强度',model:'模型总量',speed:'加速与普通',threads:'会话排名',turns:'逐轮明细',
 tasks:'主任务（含子代理）',agents:'子代理',requests:'逐次响应',type:'请求类型',builds:'版本对比',tool:'工具结果',quota:'额度历史'}
const versions={'':'全部版本',c7:'Studio c7',c6:'Studio c6',c5:'Studio c5',c4:'Studio c4',c3:'Studio c3',c1:'c1 计数模块',history:'共享历史补充',upstream:'上游模板'}
function stat(label,value,hint,number=true){
 return '<div class="stat"><div class="label">'+esc(label)+'</div><strong title="'+esc(number?num(value):value)+'">'+esc(number?concise(value):value)+'</strong><small>'+esc(hint)+'</small></div>'
}
function ring(ratio){
 const value=ratio==null?0:Math.max(0,Math.min(100,ratio))
 return '<div class="ring" title="缓存读取 ÷ 输入：'+pct(ratio,4)+'"><svg viewBox="0 0 100 100" fill="none" aria-hidden="true"><circle cx="50" cy="50" r="43" stroke="var(--track)" stroke-width="8"/>'+
  (value?'<circle cx="50" cy="50" r="43" pathLength="100" stroke="var(--ring)" stroke-width="8" stroke-linecap="round" stroke-dasharray="'+value+' 100"/>':'')+
  '</svg><strong>'+pct(ratio,1)+'</strong></div>'
}
function graph(rows){
 if(rows.length<2)return ''
 const stride=Math.ceil(rows.length/50),bars=[]
 for(let i=0;i<rows.length;i+=stride){
   const part=rows.slice(i,i+stride)
   const sum=k=>part.reduce((n,x)=>n+x[k],0)
   bars.push({time:part[0].日期+(part.length>1?' 至 '+part.at(-1).日期:''),net:sum('未命中输入'),output:sum('输出')})
 }
 const max=Math.max(1,...bars.map(d=>d.net+d.output))
 return '<div class="trend"><div class="between"><h4>每日新增用量</h4><span class="legend caption"><span><i class="dot"></i>未命中输入</span><span><i class="dot light"></i>输出</span></span></div>'+
  '<div class="chart">'+bars.map(b=>{
    const t=esc(b.time+' · 未命中输入 '+num(b.net)+' · 输出 '+num(b.output))
    return '<div class="bar" tabindex="0" title="'+t+'" aria-label="'+t+'"><i><b style="height:'+b.net*98/max+'%"></b><em style="height:'+b.output*98/max+'%"></em></i></div>'
  }).join('')+'</div><div class="between caption" style="margin-top:6px"><span>'+esc(rows[0].日期)+'</span><span>'+esc(rows.at(-1).日期)+'</span></div></div>'
}
function coverage(c){
 if(c.索引不可用)return note('共享历史索引当前不可用，仅列出可以核实的后台记录。','warning')
 return '<div class="help">历史覆盖 <b>'+num(c.可读会话)+' / '+num(c.候选会话)+'</b>，含 '+num(c.压缩文件)+' 份压缩历史，'+num(c.有用量会话)+' 个会话有逐条用量。已去重 '+num(c.两边均有)+' 条，冲突 '+num(c.计数冲突)+' 条。'+
  (c.不可读会话||c.部分可读会话?' 未读取 '+num(c.不可读会话)+' 份，部分可读 '+num(c.部分可读会话)+' 份。':'')+'</div>'
}
const windowName=n=>n===10080?'每周':n===1440?'每日':n%60===0?num(n/60)+' 小时':num(n)+' 分钟'
function quota(r){
 if(!r.额度快照.length)return '<p class="help">本次查询没有额度快照。额度未知，不代表已用完。</p>'
 return group('额度快照','<div class="card inset quota">'+r.额度快照.map(x=>'<div><div class="between"><span>'+
   esc(windowName(x.窗口分钟))+' <span class="caption">'+esc(x.额度组)+'</span></span><strong>剩余 '+pct(x.剩余百分比,1)+'</strong></div>'+
   track(x.剩余百分比)+'<div class="caption">记录于 '+esc(x.记录时间)+' · '+(x.重置时间?'重置 '+esc(x.重置时间):'重置时间未知')+'</div></div>').join('')+'</div>',
   link('quota','查看历史'))
}
function table(head,rows,none='此范围内没有可显示的记录'){
 if(!rows.length)return empty(none)
 return '<div class="tablebox"><table><thead><tr>'+head.map(s=>'<th>'+esc(s)+'</th>').join('')+'</tr></thead><tbody>'+
  rows.map(cells=>'<tr>'+cells.map(s=>'<td>'+s+'</td>').join('')+'</tr>').join('')+'</tbody></table></div>'
}
function filters(cache){
 const custom=state.period==='custom'?'<div class="date"><input aria-label="起始日期" type="date" id="from" value="'+esc(state.from)+'"><span>至</span><input aria-label="结束日期" type="date" id="to" value="'+esc(state.to)+'">'+btn('dates','应用')+'</div>':''
 const thread=state.thread?'<div class="line filters">'+chip('会话 '+state.thread,'blue')+'<label class="checkbox"><input type="checkbox" id="family" '+(state.family?'checked':'')+'>计入子代理</label>'+link('route-thread','查看此会话路由','data-val="'+esc(state.thread)+'"')+link('clear-thread','移除筛选')+'</div>':''
 return custom+thread
}
function dashboard(r){
 const t=r.总计
 const top=t.请求?'<div class="card"><div class="headline"><div class="metric">'+ring(t.缓存命中率百分比)+
    '<div><h4>缓存命中率</h4><div class="caption">按输入加权</div></div></div>'+
    stat('输入 Token',t.输入,'已缓存 '+concise(t.缓存读取))+stat('未命中输入',t.未命中输入,'平均 '+concise(t.平均每次未命中输入)+' / 次')+
    stat('输出 Token',t.输出,'其中推理 '+concise(t.其中推理))+'</div>'+graph(r.按日期)+'</div>':
    '<div class="card">'+empty('没有可核对的用量','试试更长的时间范围。未采集的用量不会被当成零消耗。','chart')+'</div>'
 const h=r.routeHint
 const signal=h&&(h.mismatch||h.conflict)?'<div class="between note warning"><span>近 24 小时自动检查：'+
   num(h.mismatch)+' 条标识不同，'+num(h.conflict)+' 条冲突。</span>'+link('route','查看路由','data-val="routes"')+'</div>':''
 return guardHint(r.allowance)+top+signal+coverage(r.统计覆盖)+(r.历史加速?'<p class="caption">复用本机索引 '+num(r.历史加速.命中)+' 份 · 新读 '+num(r.历史加速.重读)+' 份</p>':'')+quota(r)+breakdown(r)
}
function reqRow(x,offer=false){
 const signs=(x.迹象||[]).map(s=>chip(s)).join(' ')
 const gap=x.请求间隔毫秒==null?'未知':num(x.请求间隔毫秒/1000)+' 秒'
 return '<details class="detail"><summary><div><div class="line">'+chip(x.类型,x.异常?'warn':'')+'<span>'+esc(x.判断)+'</span></div>'+
   '<div class="muted" style="margin-top:5px">'+esc(x.时间)+' · '+esc(x.模型)+' · '+esc(x.强度)+'</div></div>'+
   '<div><b>'+pct(x.命中率百分比)+'</b><div class="caption">未命中 '+concise(x.未命中输入)+'</div></div>'+icon('right')+'</summary>'+
   '<div class="details">'+(signs?'<p>'+signs+'</p>':'')+pairs([
     ['输入',num(x.输入)],['输出',num(x.输出)],...requestFacts(x),['预计复用',num(x.预估复用)],['实际读取',num(x.缓存读取)],['档位',x.档位],
     ['连续一致项',x.之前项数==null?'未知':num(x.连续一致项数)+' / '+num(x.之前项数)],
     [x.间隔来源==='未知'?'请求间隔':x.间隔来源,gap],['压缩后首条',x.压缩后首条?'是':'否'],
     ['基础段指纹',x.基础段指纹],['工具指纹',x.工具指纹],['匿名会话',x.会话],['响应编号',x.响应],['轮次',x.轮次],['统计版本',x.版本]
   ])+'<div class="end" style="margin-top:12px">'+(offer?link('resume-check','评估精简续接','data-val="'+esc(x.会话)+'"'):'')+link('thread','查看此会话','data-val="'+esc(x.会话)+'"')+link('route-thread','查看此会话路由','data-val="'+esc(x.会话)+'"')+'</div></div></details>'
}
function requests(r){
 return r.records.items.length?'<div class="card">'+r.records.items.map(x=>reqRow(x,r.resumeEnabled&&x.输入>=r.largeInput)).join('')+'</div>'+pager(r.records):
   empty(state.route==='cache'&&state.cache==='issues'?'未发现零命中或异常偏低的记录':'没有匹配的响应','可以切换到其他日期范围。','check')
}
function breakdown(r){
 let body=''
 const d=state.detail,c=r.records
 if(d==='requests')body=requests(r)
 else if(d==='quota'){
  body=table(['时间','额度组','周期','剩余','重置时间'],c.items.map(v=>[esc(v.时间),esc(v.额度组),esc(windowName(v.分钟)),pct(v.剩余百分比),esc(v.重置时间||'—')]))+
    '<p class="help">这是账户在记录时的快照，不是当前余额或某一会话的扣费。</p>'+pager(c)
 }else if(d==='tool'){
   body=table(['工具类别','出现请求','结果次数','结果字节','估算 Token'],r.工具输入估算.map(v=>[esc(v.工具),num(v.请求数),num(v.结果出现次数),bytes(v.输入结果字节),num(v.估算Token)]),'暂无工具结果计数')+
   '<p class="help">按每次逻辑请求中的结果字节数除以 4 粗估。包含再次发送的历史，不是计费明细。</p>'
   const m=r.本地上下文估算
   if(m&&!m.异常)body+='<div class="section card inset">'+pairs([['本机归档',num(m.本地归档条数)],['完全重复',num(m.完全重复)],['重叠片段',num(m.连续重叠)],['差异增量',num(m.增量)],['进程间少传',bytes(m.本地管道少传字节)],['前缀保护',num(m.因前缀保护跳过次数)]])+'</div>'
 }else{
   const flat={model:r.按模型,type:r.按请求类型,speed:r.按服务档位}
   const items=flat[d]||c.items
   const label=row=>{
    if(d==='threads'||d==='agents')return link('thread',row.编号,'data-val="'+esc(row.编号)+'"')+'<small>'+esc(d==='threads'?row.身份:'根会话 '+row.根会话)+'</small>'
    if(d==='turns'||d==='tasks')return link('thread',row.会话,'data-val="'+esc(row.会话)+'"')+'<small>轮次 '+esc(row.轮次)+(d==='tasks'?' · 子代理 '+num(row.子代理请求)+' 次':'')+'</small>'
    return esc(row.模型与强度||row.版本||row.模型||row.类型||row.档位||'—')
   }
   const avg=d==='models'
   body=table([dimensions[d],'请求',avg?'平均输入':'输入',avg?'平均缓存':'缓存读取','命中率',avg?'平均未命中':'未命中',avg?'平均输出':'输出'],
     items.map(v=>[label(v),num(v.请求),num(avg?v.平均每次输入:v.输入),num(avg?v.平均每次缓存读取:v.缓存读取),pct(v.缓存命中率百分比),num(avg?v.平均每次未命中输入:v.未命中输入),num(avg?v.平均每次输出:v.输出)]))+
     (flat[d]?'':pager(c))
   if(d==='agents'&&r.按主会话归集.length)body+=group('主会话合计',table(['会话','总请求','子代理请求','未命中输入','输出'],
     r.按主会话归集.map(v=>[link('thread',v.编号,'data-val="'+esc(v.编号)+'"'),num(v.请求),num(v.子代理请求),num(v.未命中输入),num(v.输出)])))
 }
 return group('用量明细',body,select('dimension',dimensions,d,'统计维度'))
}
function cacheReport(r){
 const t=r.压缩合计,a=r.压缩后首条,count=r.统计覆盖.有前缀诊断的请求
 const columns=stat('前缀诊断',count,'共 '+num(r.总计.请求)+' 次响应')+stat('低命中或零命中',r.异常数,'含首次与压缩后首条')+
   stat('压缩命中率',pct(t.缓存命中率百分比),num(t.请求)+' 次压缩',false)+stat('压缩后平均输入',a.平均每次输入,a.压缩前总输入?'缩短 '+pct(a.输入缩短比例百分比):'暂无配对样本')
 const overview='<div class="metrics card inset">'+columns+'</div>'+(!count?note('当前范围没有可用的前缀指纹。旧版记录仍可核对读取量，不能反推准确首差。'):'')
 const hint='<p class="help">预计复用来自客户端的共同前缀，不代表服务端一定读到缓存。点击一行查看首差、间隔与指纹。</p>'
 const tableHtml=table(['请求类型','次数','输入','缓存读取','未命中','命中率'],r.按请求类型.map(v=>[esc(v.类型),num(v.请求),num(v.输入),num(v.缓存读取),num(v.未命中输入),pct(v.缓存命中率百分比)]))
 return guardHint(r.allowance)+overview+healthView(r)+group('请求类型',tableHtml)+group('请求记录',requests(r)+hint,segments({issues:'仅异常',requests:'全部'},state.cache,'which'))+coverage(r.统计覆盖)
}
function reportRequest(){
 const cache=state.route==='cache'
 return {period:state.period,build:state.build,detail:cache?state.cache:['type','speed','model','tool'].includes(state.detail)?'overview':state.detail,
   ...(state.period==='custom'?{from:state.from,to:state.to}:{}),...(state.thread?{thread:state.thread,family:state.family}:{}),page:state.page}
}
async function loadReport(){
 const cache=state.route==='cache',r=await query('usage',reportRequest())
 const date=r.开始日期===r.结束日期?r.开始日期:r.开始日期+' 至 '+r.结束日期
 const filtersHtml='<div class="line filters">'+select('build',versions,state.build,'按版本筛选')+
  '<input type="text" placeholder="输入匿名会话编号" id="thread" maxlength="32" aria-label="匿名会话编号" value="'+esc(state.thread)+'">'+btn('find-thread','查询','','','search')+'</div>'
 return heading(cache?'缓存诊断':'用量概览',date+' · '+num(r.总计.请求)+' 次响应 · '+num(r.会话数)+' 条会话',segments(periods,state.period,'period'))+
 filters(cache)+filtersHtml+(cache?cacheReport(r):dashboard(r))
}
