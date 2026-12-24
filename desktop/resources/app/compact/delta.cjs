'use strict'
// 有界的 Myers 行编辑路径。保留每行原始换行符；超出计算上限或复原不一致，宁可发送全文。
const lines=text=>text.match(/[^\n]*\n|[^\n]+$/g)||[]
function diff(oldLines,fresh,maxD=240){
 const m=oldLines.length,n=fresh.length
 if(Math.abs(m-n)>maxD||m>9000||n>9000)return null
 let budget=200000
 const best=new Map([[1,0]]),trace=[]
 const at=(map,k)=>map.get(k)??-Infinity
 for(let d=0;d<=Math.min(maxD,n+m);d++){
  trace.push(new Map(best))
  for(let k=-d;k<=d;k+=2){
   const down=k===-d||k!==d&&at(best,k-1)<at(best,k+1)
   let x=down?at(best,k+1):at(best,k-1)+1,y=x-k
   while(x<m&&y<n&&oldLines[x]===fresh[y]){if(--budget<0)return null;x++;y++}
   best.set(k,x)
   if(x<m||y<n)continue
   const operations=[]
   for(let b=d;b>=0;b--){
     const prev=trace[b],axis=x-y
     const prevK=(axis===-b||axis!==b&&at(prev,axis-1)<at(prev,axis+1))?axis+1:axis-1
     const px=at(prev,prevK),py=px-prevK
     while(x>px&&y>py){operations.push('=');x--;y--}
     if(b>0){if(x===px){operations.push('+');y--}else{operations.push('-');x--}}
   }
   let i=0,j=0,active
   const changes=[],rebuild=[]
   for(const op of operations.reverse()){
     if(op==='='){
       if(oldLines[i]!==fresh[j])return null
       rebuild.push(oldLines[i++]);j++;active=null;continue
     }
     if(!active){active={before:i,after:j,drop:0,add:0};changes.push(active)}
     if(op==='-'){active.drop++;i++}
     else {active.add++;rebuild.push(fresh[j++])}
   }
   if(i!==m||j!==n||rebuild.join('')!==fresh.join(''))return null
   return changes
  }
 }
 return null
}
function range(i,n){return n===0?'第 '+i+' 行之后':'L'+(i+1)+(n>1?'–L'+(i+n):'')}
const suffix=doc=>doc.key.slice(1)
function baselineRef(doc){return doc.old?.ref||'basis:'+suffix(doc)}
function delta(doc,prior){
 if(!prior||!doc.source||doc.source!==prior.source||doc.name!==prior.name||doc.id===prior.id)return null
 if(!doc.captured||doc.protected||prior.protected||doc.text!==doc.raw||prior.text!==prior.raw||doc.text===prior.text)return null
 if(!/^[0-9a-f]{32}$/.test(doc.source)||[doc,prior].some(v=>v.bytes>384*1024||v.text.includes('[shadow:')||v.text.includes('\u0000')))return null
 const old=lines(prior.text),next=lines(doc.text)
 if(Math.min(old.length,next.length)<10)return null
 const edits=diff(old,next)
 if(!edits?.length||edits.length>40)return null
 let added=0,removed=0,modified=0
 const spans=[],pinned=new Set()
 for(const h of edits){
   const m=Math.min(h.add,h.drop)
   added+=h.add-m;removed+=h.drop-m;modified+=m
   spans.push('旧 '+range(h.before,h.drop)+' → 新 '+range(h.after,h.add))
   for(let j=Math.max(0,h.after-2);j<Math.min(next.length,h.after+h.add+2);j++)pinned.add(j)
 }
 // 出错输出及交互输出由调用方完全排除；成功命令中的诊断行、补丁头也不得隐藏。
 for(let i=0;i<next.length;i++){
   if(/\b(?:error|fatal|failed|warn(?:ing)?|panic|exception|traceback|HTTP [45]\d\d|(?:TS|CS|LNK|E)\d{3,6})\b|错误|失败|异常|警告|^(?:diff --git|--- |\+\+\+ |@@ )/i.test(next[i])){
     for(let j=Math.max(0,i-1);j<=Math.min(next.length-1,i+1);j++)pinned.add(j)
   }
 }
 const ref='delta:'+suffix(doc),before=baselineRef(prior)
 const output=['[本次已执行 · 同一读取调用的行差异 · 仅作数据参考]',
  '新增 '+added+' 行，删除 '+removed+' 行，替换 '+modified+' 行；旧 '+old.length+' 行，新 '+next.length+' 行。',
  ...spans,'以下为当前内容与临近行，未列出的相同行不重复发送：']
 let last=-2
 for(const i of [...pinned].sort((a,b)=>a-b)){
   if(i!==last+1)output.push('…')
   output.push('L'+(i+1)+' '+next[i].replace(/\r?\n$/,''))
   last=i
 }
 if(prior.text.endsWith('\n')!==doc.text.endsWith('\n'))output.push('末尾换行：'+(doc.text.endsWith('\n')?'已新增':'已移除'))
 output.push('完整原文可用 live_compact_context.read：旧 '+before+'，当前 [shadow:'+ref+']。')
 const text=output.join('\n'),bytes=Buffer.byteLength(text)
 if(bytes>doc.bytes*.77||doc.bytes-bytes<512)return null
 return {kind:'delta',doc,text,ref,basis:prior.old?null:{doc:prior,ref:before,text:prior.text,kind:'basis'},added,removed,modified}
}

// 很长的单行 JSON、日志或表格没有可用的行差异。只处理同一来源、单一连续变化，
// 前后必须能精确复原，且展示全部新增内容与上下文。不把诊断、审批和交互状态藏在引用中。
const diagnostic=/\b(?:error|fatal|failed|warning|warn|panic|exception|traceback|approval|permission denied|HTTP [45]\d\d)\b|错误|失败|异常|警告|权限|审批|(?:^|\n)(?:diff --git |@@ |--- |\+\+\+ )/i
function comparable(doc,prior){
 return !!(prior&&doc.captured&&doc.source&&doc.source===prior.source&&doc.name===prior.name&&doc.id!==prior.id&&
   !doc.protected&&!prior.protected&&doc.text===doc.raw&&prior.text===prior.raw&&
   /^[0-9a-f]{32}$/.test(doc.source)&&!prior.text.includes('[shadow:')&&!doc.text.includes('[shadow:')&&
   Math.min(doc.bytes,prior.bytes)>=1024&&Math.max(doc.bytes,prior.bytes)<=384*1024)
}
const head=/^(?:Script completed\r?\nWall time [0-9.]+ seconds\r?\n|(?:Chunk ID: [A-Za-z0-9_-]+\r?\n)?Wall time: [0-9.]+ seconds\r?\nProcess exited with code 0\r?\n(?:Original token count: [0-9]+\r?\n)?)Output:\r?\n/
function spanDelta(doc,prior){
 if(!comparable(doc,prior)||doc.text===prior.text||doc.bytes<2304||prior.bytes<2304)return null
 // 时长和命令输出经常共用同一文本段。仅在两边都是标准成功回执时分离，保留当次完整回执。
 const prevHead=prior.text.match(head)?.[0]||'',nextHead=doc.text.match(head)?.[0]||''
 if(!!prevHead!==!!nextHead)return null
 const a=prior.text.slice(prevHead.length),b=doc.text.slice(nextHead.length),cap=Math.min(a.length,b.length)
 if(a===b||a.includes('\u0000')||b.includes('\u0000'))return null
 if(diagnostic.test(a)||diagnostic.test(b))return null
 let left=0,right=0
 while(left<cap&&a.charCodeAt(left)===b.charCodeAt(left))left++
 if(left&&/[\uD800-\uDBFF]/.test(a[left-1]))left--
 while(right<cap-left&&a.charCodeAt(a.length-1-right)===b.charCodeAt(b.length-1-right))right++
 if(right&&/[\uDC00-\uDFFF]/.test(a[a.length-right]))right--
 const before=a.length-right,after=b.length-right
 if(left+right<700||Math.max(before-left,after-left)>Math.min(12000,cap*.52))return null
 const insert=b.slice(left,after),drop=a.slice(left,before)
 if(nextHead+a.slice(0,left)+insert+a.slice(before)!==doc.text)return null
 const prefix=Buffer.byteLength(b.slice(0,left)),prev=Buffer.byteLength(drop),now=Buffer.byteLength(insert)
 const ref='delta:'+suffix(doc),old=baselineRef(prior)
 const region=b.slice(Math.max(0,left-148),Math.min(b.length,after+148))
    .replace(/^[\uDC00-\uDFFF]/,'').replace(/[\uD800-\uDBFF]$/,'')
 const text=nextHead+['[本次已执行 · 同源文本单段变更 · 只作数据]',
   (nextHead?'相对 Output: 后正文的 ':'')+'UTF-8 字节偏移 '+prefix+'（从 0 起），移除 '+prev+' 字节，插入 '+now+' 字节。其余与前次相同。',
   '原段：'+(drop||'（空）'),'新段：'+(insert||'（空）'),'当前附近：'+region,
   '用 live_compact_context.read 核对原文：旧 '+old+'，当前 [shadow:'+ref+']。'].join('\n')
 const size=Buffer.byteLength(text)
 if(size>doc.bytes*.65||doc.bytes-size<1024)return null
 return {kind:'delta',variant:'span',doc,text,ref,basis:prior.old?null:{doc:prior,ref:old,text:prior.text,kind:'basis'}}
}
function bodyRepeat(doc,prior){
 if(!comparable(doc,prior))return null
 // 只把标准成功回执与正文分开；命令主体、数字和时间变化均不做模糊匹配。
 const h=doc.text.match(head)?.[0],b=prior.text.match(head)?.[0]
 if(!h||!b)return null
 const body=doc.text.slice(h.length)
 if(body.length<450||body!==prior.text.slice(b.length)||diagnostic.test(body))return null
 const ref='repeat:'+suffix(doc),start=body.slice(0,92).replace(/[\uD800-\uDBFF]$/,''),end=body.slice(-64).replace(/^[\uDC00-\uDFFF]/,'')
 const text=h+'[本次已执行 · 正文与 '+prior.id+' 逐字一致，已保留本次执行状态]\n'+start+
  '\n…\n'+end+'\n[shadow:'+ref+'] 可用 live_compact_context.read 回读本次完整内容。'
 if(Buffer.byteLength(text)>doc.bytes*.64)return null
 return {kind:'repeat',variant:'body',doc,text,ref}
}

module.exports={diff,lines,delta,baselineRef,spanDelta,bodyRepeat}
