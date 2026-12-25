
// 图表只展示观测值。缺失标识、空时间桶或未完成的抽测不连线、不补零。
const routeNames={header:'响应头',body:'响应体',connection:'仅连接级',missing:'未提供'}
const routeLabels={consistent:'响应头一致',echo:'回显相同',snapshot:'同系列快照',unknown:'证据不足',
  conflict:'标识冲突',lower:'疑似降档',different:'标识不同'}
const routeRanges={'1h':'近 1 小时','6h':'近 6 小时','24h':'近 24 小时','7d':'近 7 天','30d':'近 30 天'}
const routeRoles={main:'主会话',all:'全部请求',agents:'子代理',compaction:'压缩请求'}
const metricKinds={models:'模型轨迹',rate:'差异占比',latency:'首字时间',grade:'能力抽测'}
const duration=n=>n==null?'—':n<1000?num(n)+' ms':(n/1000).toLocaleString('zh-CN',{maximumFractionDigits:2})+' 秒'
const atBrief=n=>new Date(n).toLocaleTimeString('zh-CN',{hour:'2-digit',minute:'2-digit',second:'2-digit',hour12:false})
const mlabel=s=>(s||'未提供').replace(/^gpt-/,'GPT-').replace(/-(astra|sol|terra|luna)\b/i,(_,m)=>' '+m[0].toUpperCase()+m.slice(1))
const observed=p=>p.conflict?'conflict':p.observation
const routeClass=p=>p.suggestion||p.conflict||p.mismatch?'warn':p.known?'blue':''
const levelLabels=['同步计算','组合选择','路径代价','分组统计']
const color=['var(--ring)','var(--route-alt)','var(--sub)']
Object.assign(state,{range:'24h',role:'main',chart:'models',routeList:'recent',manual:false})
let routeObserver=null
function graphInput(report,status,key){
 const points=[],buckets=report.buckets,series=[]
 let levels=null,max=100,subtitle='',emptyText='所选时间范围还没有这种记录。'
 if(key==='models'){
    const rows=report.recent.slice(0,45).reverse()
    const names=[...new Set(rows.flatMap(x=>[x.expected,x.reported]).filter(Boolean))]
    levels=names.length>6?[...names.slice(0,5),'其他']:names
    const pos=x=>x==null?null:levels.includes(x)?levels.indexOf(x):5
    max=Math.max(1,levels.length-1)
    series.push('发送的模型','回包标识')
    subtitle='最近 '+num(rows.length)+' 条 · 按请求先后，纵轴只分型号、不代表能力高低'
    for(const x of rows)points.push({
      at:x.at,values:[pos(x.expected),pos(x.reported)],warn:x.mismatch||x.conflict,
      tip:[['发送',mlabel(x.expected)],['响应头',mlabel(x.header)],['响应体',mlabel(x.body)],['判断',routeLabels[observed(x)]],['首字',duration(x.firstTextMs)]]
    })
    emptyText='没有可比较的模型标识。仅使用 c6 开始采集的记录。'
 }else if(key==='grade'){
    const rows=status.samples.filter(x=>!x.changed).slice(0,48).reverse()
    series.push('本次得分','此前均值')
    subtitle='同型号、同强度最近 48 次 · 排除型号差异和冲突。一次含 4 道合成题、8 个核对值。'
    const hist=[]
    for(const x of rows){
      const n=x.grade?.score??null,b=hist.length>=8?hist.slice(-24).reduce((a,b)=>a+b,0)/Math.min(24,hist.length):null
      points.push({at:x.at,values:[n,b],warn:false,tip:[['本次',pct(n,1)],['此前均值',pct(b,1)],
        ['核对',x.grade?x.grade.correct+' / 8':x.reason||'无有效结果'],['额外用量',num(x.usage?.total)]]})
      if(n!=null)hist.push(n)
    }
    emptyText='还没有有效抽测。手动抽测会使用当前 ChatGPT 订阅。'
 }else if(key==='rate'){
    series.push('标识不同','疑似降档')
    subtitle='以有本条模型标识的请求为分母。断开的时间段表示无有效观测。'
    for(const x of buckets)points.push({at:x.at,values:[x.pct,x.lowerPct],tip:[
      ['有标识',num(x.known)+' / '+num(x.total)],['标识不同',pct(x.pct)],['疑似降档',pct(x.lowerPct)],['无标识',num(x.missing)]]})
 }else{
    series.push('中位数','P95')
    subtitle='从请求提交到首个文本片段 · 不含纯工具响应，不据此判断换模'
    max=1
    for(const x of buckets){
      const y=x.answer
      max=Math.max(max,Math.ceil((y.p95||0)/1000))
      points.push({at:x.at,values:[y.median==null?null:y.median/1000,y.p95==null?null:y.p95/1000],
        tip:[['有文本片段',num(y.n)],['首字中位数',duration(y.median)],['首字 P95',duration(y.p95)],['首事件',duration(x.first.median)]]})
    }
    max=max>4?Math.ceil(max/4)*4:max
 }
 return {key,max,points,series,subtitle,levels,emptyText}
}
function chartShell(report,status){
 const data=graphInput(report,status,state.chart)
 state.chartData=data
 return '<div class="route-chart card"><div class="between">'+segments(metricKinds,state.chart,'chart')+
   '<div class="legend caption">'+data.series.map((s,i)=>'<span><i class="dot" style="background:'+color[i]+'"></i>'+esc(s)+'</span>').join('')+'</div></div>'+
   '<div id="route-plot" tabindex="0" role="group" aria-label="'+esc(metricKinds[state.chart])+'，左右方向键选择观测点"></div>'+
   '<div class="caption">'+esc(data.subtitle)+'</div><div id="chart-tip" hidden role="status"></div></div>'
}
function paintPlot(){
 routeObserver?.disconnect();routeObserver=null
 const wrap=$('route-plot'),tip=$('chart-tip'),data=state.chartData
 if(!wrap||!tip||!data)return
 const {key,max,points,levels}=data
 if(!points.some(p=>p.values.some(v=>v!=null))){
   wrap.innerHTML=empty('暂无可绘制的点',data.emptyText,'chart')
   return
 }
 const yearSpan=points.at(-1).at-points[0].at>=20*3600*1000
 const when=t=>yearSpan?stamp(t):atBrief(t)
 let selected=-1,geo=null
 function highlight(index){
   if(!geo||index<0||index>=points.length){tip.hidden=true;selected=-1;return}
   const p=points[index],pos=geo.x(index)
   selected=index
   tip.innerHTML='<b>'+(p.label?esc(p.label):esc(stamp(p.at).split(' ')[0])+' · '+esc(atBrief(p.at)))+'</b>'+p.tip.map(([l,v])=>'<div class="between"><span>'+esc(l)+'</span><strong>'+esc(v)+'</strong></div>').join('')
   tip.hidden=false
   const margin=14,pad=wrap.offsetLeft
   tip.style.left=Math.max(margin,Math.min(pad+pos+10,wrap.parentElement.clientWidth-tip.offsetWidth-margin))+'px'
   tip.style.top=wrap.offsetTop+10+'px'
   const cursor=$('chart-cursor')
   if(cursor){cursor.setAttribute('x1',pos);cursor.setAttribute('x2',pos);cursor.style.opacity='.7'}
 }
 function render(){
   const width=Math.floor(wrap.clientWidth)
   if(width<130)return
   const small=width<520
   const left=levels?(small?86:127):43,right=width-12,top=16,bottom=small?160:184
   const x=i=>points.length===1?(left+right)/2:left+(right-left)*i/(points.length-1)
   const y=v=>levels?(levels.length===1?(top+bottom)/2:top+v/max*(bottom-top)):bottom-(bottom-top)*v/max
   geo={x,width,left,right}
   const height=bottom+(key==='gap'?49:33)
   let svg='<svg width="100%" height="'+height+'" viewBox="0 0 '+width+' '+height+'" aria-hidden="true">'
   const ticks=levels||[0,max/4,max/2,max*3/4,max]
   for(const [i,label] of ticks.entries()){
     const py=y(levels?i:label)
     let text=levels?mlabel(label):num(label)+(key==='latency'?'s':'%')
     if(levels&&small)text=text.replace('GPT-','')
     if(text.length>(small?13:20))text=text.slice(0,small?12:19)+'…'
     svg+='<line x1="'+left+'" y1="'+py+'" x2="'+right+'" y2="'+py+'" stroke="var(--line)" stroke-dasharray="3 3"/>'+
       '<text x="'+(left-8)+'" y="'+(py+4)+'" text-anchor="end">'+esc(text)+'</text>'
   }
   const count=Math.min(key==='gap'?(width<360?2:width<615?4:7):small?2:4,points.length)
   for(let i=0;i<count;i++){
     const n=count===1?0:Math.round(i/(count-1)*(points.length-1))
     const txt=points[n].label||when(points[n].at)
     const align=count===1?'middle':i===0?'start':i===count-1?'end':'middle'
     svg+='<text x="'+x(n)+'" y="'+(bottom+22)+'" text-anchor="'+align+'">'+esc(txt)+'</text>'
     if(key==='gap')svg+='<text x="'+x(n)+'" y="'+(bottom+38)+'" text-anchor="'+align+'">'+num(points[n].n)+' 次</text>'
   }
   for(let k=0;k<2;k++){
     let line='',markers='',move=true
     for(const [i,p] of points.entries()){
       const value=p.values[k]
       if(value==null){move=true;continue}
       const px=x(i),py=y(value)+(levels?(k===0?-3:3):0)
       line+=(move?'M':'L')+px+' '+py+' ';move=false
       const emphasize=k===1&&p.warn
       markers+='<circle cx="'+px+'" cy="'+py+'" r="'+(emphasize?4:p.small||points.length>28?2.1:key==='gap'?3.8:3)+'" fill="'+(emphasize?'var(--route-alert)':color[k])+'" stroke="var(--card)" stroke-width=".8"/>'
     }
     svg+='<path d="'+line+'" fill="none" stroke="'+color[k]+'" stroke-width="2.1" stroke-linejoin="round" stroke-linecap="round"'+
       (k===0&&levels||k===1&&(key==='grade'||key==='gap')?' stroke-dasharray="5 4"':'')+'/>'+markers
   }
   wrap.innerHTML=svg+'<line id="chart-cursor" y1="'+(top-6)+'" y2="'+(bottom+8)+'" stroke="var(--muted)" stroke-dasharray="4 3" style="opacity:0"/></svg>'
   tip.hidden=true
 }
 const clear=()=>{tip.hidden=true;if($('chart-cursor'))$('chart-cursor').style.opacity='0'}
 wrap.onpointermove=e=>{
   if(!geo)return
   const t=(e.clientX-wrap.getBoundingClientRect().left-geo.left)/Math.max(1,(geo.right-geo.left))
   highlight(Math.max(0,Math.min(points.length-1,Math.round(t*(points.length-1)))))
 }
 wrap.onpointerdown=wrap.onpointermove
 wrap.onpointerleave=clear;wrap.onblur=clear
 wrap.onkeydown=e=>{
   if(e.key==='Escape'){clear();return}
   if(!['ArrowLeft','ArrowRight','Home','End'].includes(e.key))return
   e.preventDefault()
   const n=e.key==='Home'?0:e.key==='End'||selected===-1?points.length-1:selected+(e.key==='ArrowLeft'?-1:1)
   highlight(Math.max(0,Math.min(points.length-1,n)))
 }
 render()
 routeObserver=new ResizeObserver(render);routeObserver.observe(wrap)
}
