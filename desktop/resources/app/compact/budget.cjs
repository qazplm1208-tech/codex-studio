'use strict'
// 只影响本机工具投影策略，不改平台计数、原生压缩阈值或请求字段。
const {hash,tokens}=require('./vault.cjs')
const int=(v,min=0,max=1e9)=>Number.isSafeInteger(v)&&v>=min&&v<=max
// 只核对实际上交给引擎的预览。完整原始输入前缀由 Rust 的会话级计量器另行核验。
function seal(rows,end,edits){
 const pieces=[]
 for(const r of rows){
   if(r.index>=end)continue
   const value=edits?edits.get(r.index)?.text:r.current
   if(value!=null&&value!==r.text)pieces.push([r.index,r.key,hash(value)])
 }
 return hash(JSON.stringify(pieces))
}
function plan(q,rows,usage,options){
 const prefix=q.budget?.v===1&&q.wire===2
 const raw=int(q.total,1)?q.total:1
 let saved=0,oldSaved=0
 const a=q.budget?.anchor
 for(const row of rows){
    const delta=Math.max(0,tokens(row.text)-row.tokens)
    saved+=delta
    if(a&&row.index<a.rows)oldSaved+=delta
 }
 const local=Math.max(1,raw-saved)
 // 旧客户端无按请求确认信息，维持旧行为。c7 未核实的旧用量不能在压缩、重开或换模后冒充当前基线。
 const result={local,estimate:prefix?local:Math.max(local,usage?.totalTokens||0),anchored:false,ratio:1,added:0,
    previous:0,priorAt:0,wire:prefix}
 if(!prefix||!options.dynamicBudget||!a||!int(a.raw,1,raw)||!int(a.input,1)||!int(a.rows,1,q.rows.length)
    ||!int(a.at,1,Number.MAX_SAFE_INTEGER)||a.at>Date.now()+30000||!/^[a-f0-9]{64}$/.test(a.seal))return result
 const priorLocal=a.raw-oldSaved,added=local-priorLocal
 if(priorLocal<=0||added<0||a.seal!==seal(rows,a.rows))return result
 const scale=a.input/priorLocal
 // 小样本中系统和工具清单可能占主导。校准时只替换已核对的前缀，新内容仍单独估算一次。
 if(!Number.isFinite(scale)||scale<.2||scale>5||a.input+added>1e9)return result
 result.estimate=a.input+added
 result.previous=a.input
 result.priorAt=a.at
 result.added=added
 result.anchored=true
 result.ratio=Math.min(scale,1)
 // 预算与前缀保护必须使用同一单位。不能把未校准的旧位置直接减去已校准的总量。
 let removed=0
 for(const row of rows){
   if(int(row.prefix)){
      const old=Math.max(0,row.prefix-removed)
      row.keptPrefix=Math.floor(Math.min(old,priorLocal)*result.ratio+Math.max(0,old-priorLocal))
      row.savingRate=row.index<a.rows?result.ratio:1
   }
   removed+=Math.max(0,tokens(row.text)-row.tokens)
 }
 return result
}
function receipt(q,rows,edits,budget,stats){
 if(!budget.wire)return
 const local=Math.max(1,q.total-stats.saved)
 const newCut=Math.max(0,budget.local-local)
 const estimate=Math.max(1,budget.estimate-newCut)
 stats.local=local
 stats.current=estimate
 stats.calibrated=budget.anchored
 stats.added=budget.anchored?Math.max(0,estimate-budget.previous):0
 return {seal:seal(rows,q.rows.length,edits),local,estimate,anchored:budget.anchored,added:stats.added,idle:stats.idle||0}
}
// 仅在主动启用时允许对上次完整的旧工具读取进行一次可回读的轻量整理。
// 间隔不是缓存过期的证明。新用户轮、相同工具历史、关键输出排除、收益和前缀保护缺一不可。
function witness(rows){
 return hash(JSON.stringify(rows.map(x=>[x.key,x.group,x.round,x.source||''])))
}
function idleStatus(q,rows,budget,options,state,mid,now=Date.now()){
 if(!budget.wire||!options.idleTrim||!options.localCut||!q.turn||!q.group)return null
 const next={turn:hash(q.turn),group:q.group,stamp:witness(rows)}
 let prev
 try{prev=JSON.parse(state.last||'null')}catch{}
 const age=now-Math.max(Number(prev?.at)||0,budget.priorAt)
 const allow=!mid&&!state.forceCut&&prev&&prev.model===q.model&&prev.window===Number(q.window)&&prev.resume?.turn!==next.turn&&
   prev.resume?.group<next.group&&prev.resume?.stamp===next.stamp&&age>=options.resumeIdleMinutes*60000&&
   budget.estimate>=options.resumeMinTokens&&prev.current>=options.resumeMinTokens
 return {next,allow:!!allow}
}
const unsafe=/\b(?:error|failure|failed|warn(?:ing)?|exception|fatal|panic|approval|confirm|blocked|timeout|permission|denied|traceback|cancell?ed|exit code|HTTP [45]\d\d)\b|警告|异常|错误|失败|批准|授权|确认|权限|拒绝|超时|禁止|待办|^\s*(?:[-+]{3} |@@|diff --git|<<<<<<<|>>>>>>>)/im
function idleCandidates(rows,options,round,group,lastCut,planned,render){
 const out=[]
 let bytes=0
 for(const x of rows){
   if(out.length>=40||bytes>=2*1024*1024)break
   if(x.seq<=lastCut||x.old||x.protected||x.newInput||x.failed||x.captured||!x.read||x.group>=group||
      x.round>round-Math.max(3,options.keepRounds)||x.text!==x.raw||x.bytes<6144||x.bytes>384*1024||
      !['read_file','read','fs_read','view','grep','list_dir','shell_command','exec_command','shell','exec'].includes(x.name)||
      planned.has(x.key)||unsafe.test(x.text)||x.text.includes('[shadow:'))continue
   const ref='cut:'+x.key.slice(1)
   const text=render(x,'cut',ref,{},options.diagnosticPreview)
   if(!text||tokens(text)*2>tokens(x.text))continue
   out.push({kind:'cut',variant:'idle',doc:x,text,ref})
   bytes+=x.bytes
 }
 return out
}
module.exports={plan,receipt,seal,witness,idleStatus,idleCandidates}
