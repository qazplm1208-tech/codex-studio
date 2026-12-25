
// 沿用已核验的前缀与新进程重开分组显示，样本少不外推成保留时限。
state.gapView='stable'
function guardText(q,manual=false){
 if(!q?.blocked)return ''
 if(!q.current)return manual?'没有可用的近期额度读数，本次仍可能消耗订阅。':'暂时没有有效的额度读数，定时订阅抽测暂停。'
 const v=q.current
 return windowName(v.minutes)+'额度快照剩余 '+pct(v.left,1)+' · '+stamp(v.at)+' 记录'+(v.reset?' · 预计 '+stamp(v.reset)+' 重置':'')+
    (manual?'。本次抽测仍会消耗额度。':'。达到 '+pct(q.threshold,1)+' 保护线，不会自动抽测。')
}
function guardHint(guard,scheduled=false){
 return guard?.low||guard?.blocked&&scheduled?note(guardText(guard),'warning'):''
}
function gapPlot(health){
 const restart=state.gapView==='restart'
 const series=['输入命中率','零命中占比']
 const rows=restart?health.重开:health.沿用
 const points=rows.map(p=>({label:p.时段,n:p.样本,values:[p.输入命中率,p.零命中率],small:p.样本>0&&p.样本<5,
   tip:[['响应次数',num(p.样本)],['零命中',num(p.零命中)],['输入命中率',pct(p.输入命中率,3)],['零命中占比',pct(p.零命中率,2)],
     ...(restart?[]:[['原前缀复用率',pct(p.前缀复用率,3)]])]}))
 const n=rows.reduce((s,x)=>s+x.样本,0)
 const label=restart?'同一会话重开 · 与上一条响应对照，未核对原前缀':'已核对前缀 · 仅主会话正常续发，压缩单列'
 state.chartData={key:'gap',max:100,points,series,emptyText:restart?'还没有能与上次响应配对的重开记录。':'这个范围没有前缀一致的连续请求。'}
 return '<div class="route-chart card"><div class="between">'+segments({stable:'同一前缀',restart:'重开会话'},state.gapView,'gap')+
   '<div class="legend caption">'+series.map((s,i)=>'<span><i class="dot" style="background:'+color[i]+'"></i>'+s+'</span>').join('')+'</div></div>'+
   '<div id="route-plot" tabindex="0" role="group" aria-label="按间隔比较命中率，左右键查看样本"></div>'+
   '<div class="caption">'+label+' · '+num(n)+' 条</div><div id="chart-tip" hidden role="status"></div></div>'+
   '<details class="gap-table"><summary>查看各间隔样本数</summary>'+table(['间隔','样本','零命中','输入命中率','未命中输入'],
    rows.map(p=>[esc(p.时段),num(p.样本),num(p.零命中),pct(p.输入命中率,3),p.样本?num(p.输入-p.读取):'—']))+'</details>'+
   '<p class="help">空白表示无样本。小圆点表示样本不足 5 条。这里只比较观测值，不推断过期时限。各区间含起点，不含终点。</p>'
}
function healthView(r){
 const h=r.缓存健康
 if(!h)return ''
 state.cacheHealth=h
 const parts=[['新增输入未命中',h.增长内未命中],['旧输入未复用',h.原前缀差额],['无法拆分',h.无法拆分]]
 const total=parts.reduce((a,p)=>a+p[1],0)
 const division='<div class="card inset"><div class="between"><b>未命中输入</b><strong>'+num(total)+' Token</strong></div>'+
   '<div class="cache-stack" aria-hidden="true">'+parts.map(([_,v],i)=>'<i style="background:'+color[i]+';width:'+(total?100*v/total:0)+'%"></i>').join('')+'</div>'+
   '<div class="cache-parts">'+parts.map(([k,v],i)=>'<div><span class="caption"><i class="dot" style="background:'+color[i]+'"></i>'+k+'</span><strong>'+num(v)+'</strong></div>').join('')+'</div>'+
   '<p class="help">'+num(h.完整前缀)+' 条可拆分。前两项按输入净增长估计。新增内容需要首次处理，旧输入未复用也不等于缓存过期。首次请求、换模、压缩后首条等不强行拆分。</p></div>'
 const accuracy=h.已校准?group('上下文估算校准','<div class="metrics card inset">'+
   stat('已校准响应',h.已校准,'只计可对齐请求')+stat('原估算误差',pct(h.原加权误差,2),'按输入量加权',false)+
   stat('校准后误差',pct(h.校准加权误差,2),'按输入量加权',false)+stat('长间隔整理',h.长间隔整理,'旧工具输出数')+'</div>'+
   '<p class="help">误差 = 每条本机估算与实际输入的绝对差之和 ÷ 实际输入之和。只影响本机整理，不改变服务端用量。</p>'):''
 return division+group('请求间隔与命中率','<div id="gap-view">'+gapPlot(h)+'</div>')+accuracy
}
function drawGap(view){
 if(!state.cacheHealth||!$('gap-view')||!['stable','restart'].includes(view))return
 state.gapView=view
 $('gap-view').innerHTML=gapPlot(state.cacheHealth)
 paintPlot()
}
function requestFacts(x){
 const d=x.未命中拆分,b=x.上下文校准
 return [
   ...(d?[['上次输入',num(d.前次输入)],['输入净增长',num(d.净增长)],['新增未命中（估）',num(d.增长内未命中)],['旧段未复用（估）',num(d.原前缀差额)]]:[]),
   ...(b?[['原估算',num(b.原估算)],[b.校准?'已校准估算':'本次估算',num(b.当前估算)],['新增段估算',b.校准?num(b.新增估计):'无基线'],['精简旧工具段',num(b.长间隔整理)]]:[])
 ]
}
