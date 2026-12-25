'use strict'
// 只缓存当前进程和会话里的纯文本。摘要用于定位，实际替换还要逐段验证。
const {hash}=require('./vault.cjs')
const {delta,spanDelta,bodyRepeat}=require('./delta.cjs')
const MAX=32*1024*1024,TTL=180000
// 仅本次进程的文本缓存可以携带已经复核的预览。协议里的同名字段不能伪造这项标记。
const RECEIPT=Symbol('本机投影')
class TextBank{
 constructor(max=MAX,ttl=TTL){this.max=max;this.ttl=ttl;this.map=new Map();this.bytes=0}
 reset(){this.map.clear();this.bytes=0}
 forget(k){const hit=this.map.get(k);if(hit){this.bytes-=hit.bytes+(hit.cost||0);this.map.delete(k)}}
 clearThread(thread){for(const k of this.map.keys())if(k.startsWith(thread+'/'))this.forget(k)}
 reduce(){
    while(this.bytes>this.max||this.map.size>10000)this.forget(this.map.keys().next().value)
 }
 lookup(vault,thread,segment,digest){
    const hit=segment[RECEIPT]
    if(!hit||hit.text!==segment.text||hit.digest!==digest||!vault.archiveRow)return vault.lookup(thread,segment.id,digest)
    const row=vault.archiveRow(thread,segment.id,digest)
    if(!row)return null
    const memo=hit.receipt
    // 即使已命中内存，也重新查看数据库。会话、引用、密文、原文指纹必须与上次验证完全一致。
    // 新内容、折叠、外部编辑及部分预览一律重新走解密校验。回读、写后核验从不用此分支。
    if(memo&&memo.thread===row.thread&&memo.ref===row.ref&&row.sourceHash===digest&&memo.kind===row.kind&&
       memo.visibleHash===row.visibleHash&&memo.payload.equals(row.payload)){
      return {...row,raw:hit.text,preview:memo.preview,payload:undefined}
    }
    const fresh=vault.decode(row)
    if(fresh.raw===hit.text&&digest===row.sourceHash&&this.map.get(hit.key)===hit){
       const cost=Buffer.byteLength(fresh.preview)+row.payload.byteLength
       if(cost<=192*1024){
          this.bytes+=cost-(hit.cost||0)
          hit.cost=cost
          hit.receipt={thread:row.thread,ref:row.ref,kind:row.kind,visibleHash:row.visibleHash,
            preview:fresh.preview,payload:Buffer.from(row.payload)}
          this.reduce()
       }
    }
    return {...row,...fresh,payload:undefined}
 }
 hydrate(q,enabled){
    const now=Date.now()
    if(!enabled)this.reset()
    while(this.map.size&&now-this.map.values().next().value.ts>=this.ttl)this.forget(this.map.keys().next().value)
    let loaded=0,reused=0,total=0
    const missing=[],rows=[],incoming=[]
    if(q.rows.length>6000)throw Error('分段数量超出上限')
    for(const [i,r] of q.rows.entries()){
       if(!r||typeof r.id!=='string'||r.id.length>270||r.index!==i||!Number.isSafeInteger(r.bytes)||r.bytes<1||r.bytes>16*1024*1024||!/^[a-f0-9]{32}$/.test(r.signature))throw Error('工具分段信息不完整')
       total+=r.bytes
       if(total>16*1024*1024)throw Error('工具输入超过容量')
       const key=q.thread+'/'+r.id+'/'+r.signature+'/'+r.bytes
       if(typeof r.text==='string'){
          if(Buffer.byteLength(r.text)!==r.bytes)throw Error('分段长度不符')
          loaded+=r.bytes
          const value={key,text:r.text,bytes:r.bytes,digest:hash(r.text),restricted:protectedText(r.text),ts:now}
          incoming.push([key,value]);rows.push({...r,digest:value.digest,[RECEIPT]:enabled?value:null})
       }else{
          const hit=this.map.get(key)
          if(!hit){missing.push(i);continue}
          this.map.delete(key);hit.ts=now;this.map.set(key,hit)
          reused+=r.bytes
          rows.push({...r,text:hit.text,digest:hit.digest,[RECEIPT]:hit})
       }
    }
    // 缺项的请求只返回所缺的序号。先不做归档、决策或部分替换。
    if(missing.length)return {need:missing}
    if(enabled){
       for(const [k,v] of incoming){this.forget(k);this.map.set(k,v);this.bytes+=v.bytes}
       this.reduce()
    }
    return {rows,wire:{loaded,reused,total},refill:q.rows.some(r=>r.round<q.round&&typeof r.text==='string')}
 }
}

// 运行状态、失败、审批和带交互的结果不参加压缩。历史文本中单独出现 error 不视作本次失败。
const protectedStatus=/^(?:Script (?:running|failed|error)|Process running with session|Command failed|Process exited with code (?!0\b)-?\d+|Exit code:\s*(?!0\b)-?\d+|(?:权限|授权|审批)(?:请求|确认)|Waiting for (?:input|approval)|工具执行失败|Traceback \(most recent call last\):)|"(?:exit_code|exitCode)"\s*:\s*(?!0\b)-?\d+|"(?:requires_approval|requires_confirmation)"\s*:\s*true/im
const protectedTool=/^(?:apply_patch|write|edit|update_plan|request_permissions|request_user_input(?:_async)?|send_message_to_user_async|live_compact_context|untrusted_input|request_approval|guardian|spawn_agent|send_input|wait|close_agent|resume_agent|turn_diff)$/
const protectedText=text=>protectedStatus.test(text)||text.includes('\u0000')
function protect(r){
 const hit=r[RECEIPT]
 return !!r.failed||protectedTool.test(r.name)||(hit&&hit.text===r.text?hit.restricted:protectedText(r.text))
}

const MIN=8,MAX_BLOCKS=5,MAX_PART=384*1024
const readable=new Set(['read_file','read','view','fs_read','grep','list_dir'])
const forbidden=/^(?:\s*(?:error\[|error:|fatal:|warning: (?!truncated output)|panic:|Traceback |HTTP [45]\d\d|失败|错误|警告|exception:)|\s*(?:[-+]{3} |@@ |diff --git |Chunk ID:|Wall time|Original token count:|Process exited |Exit code:))|[\\\/][^:\r\n]+:\d+:\d+:\s*(?:error|warning)/im
const linesOf=s=>s.match(/[^\n]*\n|[^\n]+$/g)||[]
function eligible(r,minBytes){
 return !r.protected && (readable.has(r.name)||r.read===true) && r.text===r.raw
    && r.bytes>=minBytes&&r.bytes<=MAX_PART&&!r.text.includes('[shadow:')
}
function cutUtf(s,n,tail=false){
 if(s.length<=n)return s
 return tail?s.slice(-n).replace(/^[\uDC00-\uDFFF]/,''):s.slice(0,n).replace(/[\uD800-\uDBFF]$/,'')
}
function pointer(ref){
 return '[shadow:'+ref+'] 用 live_compact_context.read 回读本次原文，target 为 '+ref+'。'
}
function compactRepeat(doc,source){
 const ref='repeat:'+doc.key.slice(1)
 const text='[本次已实际执行，正文逐字相同，前次调用 '+source.id+'，共 '+doc.bytes+' 字节]\n'
    +cutUtf(doc.text,120)+'\n… 相同部分 …\n'+cutUtf(doc.text,96,true)+'\n'+pointer(ref)
 if(Buffer.byteLength(text)>doc.bytes*.72)return null
 return {kind:'repeat',doc,text,ref}
}
// 对连续的相同行做逐字比较。只省略有明确位置、原样可回读的长块，保留增删位置附近的上下文。
function overlap(doc,index){
 const lines=linesOf(doc.text)
 if(lines.length<MIN||lines.length>9000)return null
 const ref='overlap:'+doc.key.slice(1),pieces=[]
 let blocks=0,skipped=0,work=0
 for(let i=0;i<lines.length;){
    let best=0,from
    const line=lines[i]
    if(blocks<MAX_BLOCKS&&line.length>=10&&line.length<2048&&line.trim().length>=8){
      const hits=index.get(line)
      for(const hit of hits||[]){
        if(hit.doc.id===doc.id||hit.doc.name!==doc.name||work>30000)continue
        let n=0
        while(i+n<lines.length&&hit.i+n<hit.lines.length&&lines[i+n]===hit.lines[hit.i+n]&&work++<30000)n++
        if(n>best){best=n;from=hit}
      }
    }
    if(best>=MIN){
      // 变动行两侧至少各保留两行；原有诊断和差异头不进入指针。
      const left=i===0?1:2,right=i+best===lines.length?1:2
      const block=lines.slice(i+left,i+best-right).join('')
      if(block.length>=320&&Buffer.byteLength(block)>=560&&!forbidden.test(block)){
        pieces.push(...lines.slice(i,i+left))
        pieces.push('[L'+(i+left+1)+'–L'+(i+best-right)+' 与上次 '+from.doc.id+' 的 L'+(from.i+left+1)+'–L'+(from.i+best-right)+' 逐字相同，已归档]\n')
        pieces.push(...lines.slice(i+best-right,i+best))
        skipped+=best-left-right;blocks++;i+=best;continue
      }
    }
    pieces.push(lines[i++])
 }
 if(!blocks)return null
 const text='[本次已实际执行。保留不同内容，相同行按位置标注。]\n'+pieces.join('')+'\n'+pointer(ref)
 const size=Buffer.byteLength(text)
 if(size>doc.bytes*.80||doc.bytes-size<512)return null
 return {kind:'overlap',doc,text,ref,skipped}
}

function duplicates(rows,options){
 const out=[]
 if(!options.deduplicate||!options.ingressOffload)return out
 const min=options.repeatMinBytes||1024
 const fresh=rows.filter(r=>r.captured&&!r.old&&eligible(r,min))
 if(!fresh.length)return out
 // 只检查本次请求里仍可见的最近 192 份读取结果，索引不跨会话或工作窗口。
 const candidates=rows.filter(r=>eligible(r,min)).slice(-192)
 const exact=new Map(),index=new Map(),latest=new Map()
 let chars=0
 for(const r of candidates){
    const prior=r.source&&latest.get(r.source)
    // 已归档的前一版仍可作精确基线，但绝不能拿本次同时返回、尚未发出的结果当作上一次。
    if(r.source&&!r.captured)latest.set(r.source,r)
    if(r.captured&&!r.old&&out.length<24){
       const source=exact.get(r.name+'/'+r.digest)
       const item=source&&source.text===r.text&&!forbidden.test(r.text)
          ?compactRepeat(r,source):((prior&&bodyRepeat(r,prior))||(options.incrementalDiff!==false&&prior&&(delta(r,prior)||spanDelta(r,prior)))||overlap(r,index))
       if(item){out.push(item);continue}
    }
    if(r.old||r.current!==r.text)continue
    exact.set(r.name+'/'+r.digest,r)
    const lines=linesOf(r.text)
    if(lines.length<MIN||lines.length>9000)continue
    if(chars+r.text.length>2400000||index.size>45000){index.clear();chars=0}
    chars+=r.text.length
    for(let i=0;i<=lines.length-MIN;i++){
       const line=lines[i]
       if(line.length<10||line.length>=2048||line.trim().length<8)continue
       const hits=index.get(line)||[]
       if(hits.length===4)hits.shift()
       hits.push({doc:r,lines,i});index.set(line,hits)
    }
 }
 return out
}

// 小切只在预计节省大于需要重算的后缀时进行，防止改写很早的文本。
function protectPrefix(rows,proposal,total,options){
 if(!options.protectPrefix)return true
 const cuts=proposal.filter(x=>x.kind==='cut').sort((a,b)=>a.doc.seq-b.doc.seq)
 if(!cuts.length)return true
 const first=cuts[0].doc
 if(!Number.isFinite(first.prefix))return false
 const reclaimed=rows.filter(r=>r.seq<first.seq).reduce((n,r)=>n+Math.max(0,Math.ceil(r.bytes/4)-r.tokens),0)
 const keep=first.keptPrefix??Math.max(0,first.prefix-reclaimed)
 const saved=cuts.reduce((n,x)=>n+Math.floor((Math.ceil(x.doc.bytes/4)-Math.ceil(Buffer.byteLength(x.text)/4))*(x.doc.savingRate??1)),0)
 const rewrite=Math.max(0,total-keep-saved)
 return saved>=options.minCutBenefit && saved>=rewrite
}

const diag=/\b(?:error(?:\[[A-Z]\d+\])?\b|fatal|exception|failed|panic|traceback|caused by|HTTP [45]\d\d|(?:TS|CS|LNK|E)\d{3,6}\b)|错误|失败|异常/i
const warn=/\bwarning\b|警告/i
function diagnostics(s){
 if(!diag.test(s)&&!warn.test(s))return ''
 const notes=[],seen=new Set()
 let errors=0,warnings=0
 let firstWarning=''
 const lines=s.split(/\r?\n/,50000)
 for(let i=0;i<lines.length;i++){
   const line=lines[i],err=diag.test(line)
   if(!err&&!warn.test(line))continue
   if(!err){warnings++;if(!firstWarning)firstWarning='L'+(i+1)+' '+cutUtf(line,160);continue}
   errors++
   if(notes.length>=4)continue
   const msg=cutUtf(line.trim(),180)
   if(!msg||seen.has(msg))continue
   seen.add(msg)
   const adjacent=lines[i+1]?.match(/^\s*(?:-->|at\s|Caused by:|\^)/)?'\n'+cutUtf(lines[i+1],92):''
   notes.push('L'+(i+1)+' '+msg+adjacent)
 }
 if(!errors&&!warnings)return ''
 return ['诊断候选行 '+errors+'，警告候选行 '+warnings+(lines.length===50000?'（仅扫描前 50,000 行）':''),...notes,firstWarning].filter(Boolean).join('\n')
}
module.exports={TextBank,protect,duplicates,protectPrefix,diagnostics}
