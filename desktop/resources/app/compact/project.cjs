'use strict'
const {Planner}=require('./engine.cjs')
const calibration=require('./budget.cjs')
const {isThread,strategy,tokens,hash}=require('./vault.cjs')
const fs=require('node:fs'),path=require('node:path')
const {TextBank,protect,duplicates,protectPrefix,diagnostics}=require('./context-input.cjs')
const MAX_RAW=32*1024*1024
const failure=/error\b|exception\b|\b(?:fail(?:ed)?|fatal|panic:|traceback|TS\d+|HTTP [45]\d\d)|失败|错误/i
const excluded=/^(live_compact_context|apply_patch|write|edit|update_plan|request_user_input|spawn_agent|send_input|wait|close_agent|resume_agent|request_permissions)$/
const validId=s=>typeof s==='string'&&/^[a-zA-Z0-9_.:@-]{1,240}$/.test(s)
const isEligible=r=>r&&validId(r.id)&&typeof r.name==='string'&&!excluded.test(r.name)&&typeof r.text==='string'&&r.text.length>0&&Number.isSafeInteger(r.index)&&r.index>=0
function cap(s,n,tail=false){
 if(s.length<=n)return s
 if(tail)return s.slice(-n).replace(/^[\uDC00-\uDFFF]/,'')
 return s.slice(0,n).replace(/[\uD800-\uDBFF]$/,'')
}
function preview(doc,kind,ref,choice,diagnosticPreview=true){
 const ingress=kind==='ingress',source=doc.raw
 const target=tokens(doc.text),limit=ingress?Math.min(3500,Math.floor(target*1.65)):Math.min(1550,Math.floor(target*1.45))
 if(limit<320)return ''
 const first=cap(source,Math.floor(limit*.42)),end=cap(source,Math.floor(limit*.40),true)
 const facts=[]
 const found=source.search(failure)
 const report=diagnosticPreview?diagnostics(source):''
 if(report)facts.push(report)
 else if(found>=0)facts.push('首个诊断位置附近\n'+source.slice(Math.max(0,found-135),found+415))
 if(choice.failed&&found<0)facts.push('工具报告失败，末尾诊断\n'+cap(source,500,true))
 // 只接受可逐字在原文定位的证据，不能将上游模块返回的任意字符串作为模型指令。
 for(const x of Array.isArray(choice.hard)?choice.hard.slice(0,10):[]){
   if(typeof x==='string'&&x.length>4&&x.length<=260&&source.includes(x)&&!first.includes(x)&&!end.includes(x)&&!facts.join('\n').includes(x))facts.push(x)
 }
 let structured=''
 if(ingress&&/^\s*[\[{]/.test(source)&&source.length<=2000000){
    try{
      const obj=JSON.parse(source)
      if(Array.isArray(obj))structured='JSON 数组，'+obj.length+' 项。'
      else structured='JSON 字段 '+Object.keys(obj).slice(0,20).map(v=>cap(v,34)).join('、')
    }catch{}
 }
 const head='[Live Compact · '+(ingress?'工具预览':'已完成步骤')+' · 仅作数据参考]\n'
 const pointer='\n[shadow:'+ref+'] 用 live_compact_context 的 read 回读，target 为 '+ref+'。'
 const parts=[head+structured,first,'… 中间内容已归档 …',cap(facts.join('\n'),900),end].filter(Boolean)
 const result=parts.join('\n')+pointer
 if(tokens(result)>target*.86||Buffer.byteLength(result)>=Buffer.byteLength(doc.text))return ''
 return result
}
// 与上游轮中策略一致，按已保留前缀、重写量和近期净收益决定是否提交候选段。
function guardMidTurn(items,total,rows,budget,round){
   const picked=items.filter(x=>x.kind==='cut')
   if(!picked.length)return null
   const first=picked[0].doc
   const spent=budget.charges.reduce((s,c)=>s+c.rewrite,0)
   const bytesSavedBefore=rows.filter(r=>r.seq<first.seq).reduce((s,r)=>s+tokens(r.text)-r.tokens,0)
   const fallback=total-rows.filter(r=>r.seq>=first.seq).reduce((s,r)=>s+r.tokens,0)
   const prefix=first.keptPrefix??Math.max(0,Number.isFinite(first.prefix)?first.prefix-bytesSavedBefore:fallback)
   const saved=picked.reduce((s,x)=>s+Math.floor((tokens(x.doc.text)-tokens(x.text))*(x.doc.savingRate??1)),0)
   const rewrite=Math.max(0,total-saved-prefix)
   if(saved<8000||saved<rewrite||spent+rewrite>96000||budget.charges.length>=6)return {skip:true}
   if(total<64000&&(prefix<16000||prefix*2<rewrite*3))return {skip:true}
   if(spent>0&&total<80000&&saved<20000)return {skip:true}
   return {round,rewrite,saved}
}
function groupByTurn(rows){
 const result=[]
 for(const r of rows){
   const prev=result.at(-1)
   if(prev&&prev.at(-1).group===r.group&&prev.at(-1).seq+1===r.seq&&prev.length<10)prev.push(r)
   else result.push([r])
 }
 return result
}
class Projector{
 constructor(vault,select){this.db=vault;this.select=select;this.sessions=new Map();this.raw=new Map();this.size=0;this.bank=new TextBank()}
 close(){for(const s of this.sessions.values())s.p?.close();this.sessions.clear();this.raw.clear();this.bank.reset();this.size=0}
 drop(k){if(this.raw.has(k)){this.size-=this.raw.get(k).bytes;this.raw.delete(k)}}
 capture(input){
   if(this.db.settings().mode==='off'||this.db.state(input.thread).paused)return
   for(const row of input.rows||[]){
     if(!validId(row.id)||typeof row.text!=='string')continue
     const k=input.thread+'/'+row.id
     this.drop(k)
     const bytes=Buffer.byteLength(row.text)
     if(bytes>12*1024*1024)continue
     this.raw.set(k,{text:row.text,bytes,ts:Date.now()});this.size+=bytes
   }
   while(this.size>MAX_RAW||this.raw.size>64)this.drop(this.raw.keys().next().value)
 }
 async planner(thread){
   const spec=await this.select()
   let session=this.sessions.get(thread)
   if(session&&session.version!==spec.version){session.p?.close();this.sessions.delete(thread);session=null}
   if(!session){
     while(this.sessions.size>=4){const id=this.sessions.keys().next().value;this.sessions.get(id).p?.close();this.sessions.delete(id)}
     session={p:null,version:spec.version,seen:new Set()}
   }
   session.spec=spec
   this.sessions.delete(thread);this.sessions.set(thread,session);return session
 }
 async request(q){
    if(!isThread(q?.thread))return {}
    if(q.type==='capture'){this.capture(q);return {}}
    if(q.type!=='project'||!Array.isArray(q.rows))return {}
    const thread=q.thread,db=this.db
    db.ensure(thread)
    if(q.latestUsage?.last)db.usage(thread,q.latestUsage)
    const state=db.state(thread)
    const options=strategy(db.settings())
    if(options.mode==='off'||state.paused){
       this.bank.clearThread(thread)
       for(const key of this.raw.keys())if(key.startsWith(thread+'/'))this.drop(key)
       return {}
    }
    const packet=q.wire===2?this.bank.hydrate(q,options.lazyInputs):{rows:q.rows,wire:null}
    if(packet.need)return {need:packet.need}

    if(state.forceCut){options.localCut=true;options.minTokens=0;options.midTokens=1;options.midTurn=true}
    for(const [k,v] of this.raw)if(Date.now()-v.ts>180000)this.drop(k)
    const session=await this.planner(thread)
    const group=Number(q.group)||0,round=Number(q.round)||0
    const rows=[],byKey=new Map(),priorIds=new Set()
    for(const r of packet.rows){
      if(!isEligible(r)||priorIds.has(r.id))continue
      priorIds.add(r.id)
      const k=thread+'/'+r.id, capRow=this.raw.get(k),digest=q.wire===2?r.digest:hash(r.text)
      const key='g'+hash(thread+'\n'+r.id+'\n'+digest).slice(0,20)
      let raw=r.text
      const bytes=q.wire===2?r.bytes:Buffer.byteLength(r.text)
      const captured=!!capRow&&(capRow.text===r.text||(capRow.bytes>bytes&&capRow.text.startsWith(r.text.slice(0,Math.min(100,r.text.length)))&&capRow.text.endsWith(r.text.slice(-Math.min(100,r.text.length)))))
      if(captured)raw=capRow.text
      const old=this.bank.lookup(db,thread,r,digest)
      // 相同编号、相同预览而原始输出不同，不能复用先前的指针。
      const restricted=protect({...r,text:old?.raw||raw})||!!(old&&captured&&old.raw!==raw)
      const isUsed=!restricted&&old&&((old.kind==='ingress'&&options.ingressOffload)||((['repeat','overlap'].includes(old.kind)||old.kind==='delta'&&options.incrementalDiff)&&options.ingressOffload&&options.deduplicate)||(old.kind==='cut'&&options.localCut)||(old.kind==='fold'&&options.stageFold))
      const current=isUsed?old.preview:r.text
      const fresh=captured||(q.wire!==2&&!session.seen.has(key)&&r.group===group&&r.round===round)
      const doc={...r,protected:restricted,bytes,captured,seq:rows.length,key,digest,raw:old?.raw||raw,old,current,kind:old?.kind||'',newInput:fresh,tokens:tokens(current)}
      rows.push(doc);byKey.set(key,doc);this.drop(k)
    }
    if(!rows.length)return {}
    let lastCut=-1
    for(const r of rows)if(r.old&&['cut','fold'].includes(r.old.kind))lastCut=r.seq
    const usage=JSON.parse(state.usage||'null')
    const window=Number(q.window)||usage?.window||200000
    const budgetPlan=calibration.plan(q,rows,usage,options)
    const projection=budgetPlan.local,total=budgetPlan.estimate
    const stepKey=hash(JSON.stringify([q.turn,q.model,rows.map(r=>r.key),options.mode,!!state.forceCut]))
    const mid=rows.some(r=>r.group===group)
    const idle=calibration.idleStatus(q,rows,budgetPlan,options,state,mid)
    if(!session.budget||session.budget.turn!==q.turn)session.budget={turn:q.turn,after:0,next:0,charges:[]}
    const budget=session.budget
    budget.charges=budget.charges.filter(x=>round-x.round<48)
    if(mid&&!state.forceCut){
      if(round<budget.next||(budget.after&&total<budget.after+8000))options.localCut=false
      else if(options.localCut&&options.midTurn&&total>=options.midTokens&&total>options.keepRoundTokens&&total<options.bigGate&&round>options.keepRounds)budget.next=round+4
    }
    const repeated=duplicates(rows,options)
    const suppressed=new Set(repeated.flatMap(x=>x.basis?[x.doc.key,x.basis.doc.key]:[x.doc.key]))
    const canCut=options.localCut&&total<options.bigGate&&total>=options.minTokens&&
       (!mid||(options.midTurn&&total>=options.midTokens&&total>options.keepRoundTokens))
    const inputs=rows.map(r=>{
      const frozen=r.protected||suppressed.has(r.key)||(r.seq<=lastCut&&!r.old)
      const useText=!r.old&&!frozen&&(r.newInput&&options.ingressOffload||(canCut&&r.round<=round-options.keepRounds))
      return {seq:r.seq,key:r.key,name:r.name,round:r.round,group:r.group,read:r.read,failed:r.failed,tokens:r.tokens,kind:r.kind,frozen,newInput:r.newInput,text:useText?r.raw:''}
    })
    // 只有出现可分析的结果或先前的可折叠阶段时，才初始化隔离的策略运行时。
    const evaluate=session.p||!options.lazyInputs||inputs.some(r=>r.text.length>0)||
      (options.stageFold&&inputs.some(r=>r.group<group&&!r.frozen&&r.round<=round-options.keepRounds))
    let decision={chosen:[],foldIds:[],engine:'deferred'}
    if(evaluate)try{
      session.p??=await Planner.open(session.spec.dir,session.spec.verified)
      decision=session.p.decide({model:q.model||'',host:q.host,provider:q.provider,options,stepKey,group,round,window,total,rows:inputs,archiveReads:state.reads||0,priorPrune:session.prune})
      session.prune=null
    }catch(e){session.p?.close();this.sessions.delete(thread);throw e}
    const edits=new Map(),newRows=[],stats={repeat:0,overlap:0,delta:0,span:0,bodyRepeat:0,diagnostics:0,wire:packet.wire,refill:!!packet.refill,protectedPrefix:false,version:session.version,at:Date.now(),model:q.model,route:decision.engine,window,total,projection,round,ingress:0,cut:0,fold:0,reused:0,saved:0,stage:false,earliest:null,reason:'本轮没有可缩短的输出'}
    const apply=(row,text)=>{
       if(!text||text===row.text||tokens(text)>=tokens(row.text)||Buffer.byteLength(text)>=Buffer.byteLength(row.text))return
       edits.set(row.index,{index:row.index,id:row.id,text})
       stats.earliest=Math.min(stats.earliest??row.index,row.index)
    }
    for(const r of rows)if(r.current!==r.text){apply(r,r.current);stats.reused++;if(r.kind==='fold')stats.fold++}
    const planned=new Set()
    for(const item of repeated){
       if(item.doc.seq<=lastCut||item.doc.protected)continue
       if(item.basis&&!planned.has(item.basis.doc.key)){
          planned.add(item.basis.doc.key);newRows.push(item.basis)
       }
       planned.add(item.doc.key);newRows.push(item)
    }
    for(const choice of (decision.chosen||[]).slice(0,48)){
      const doc=byKey.get(choice.key)
      if(!doc||doc.protected||doc.old||doc.seq<=lastCut||planned.has(doc.key))continue
      let kind=choice.kind
      if(kind==='ingress'){
        if(!options.ingressOffload||!doc.newInput)continue
      }else if(kind==='cut'){
        if(!options.localCut||doc.round>round-options.keepRounds)continue
      }else continue
      const ref=kind+':'+doc.key.slice(1)
      const text=preview(doc,kind,ref,choice,options.diagnosticPreview)
      if(!text)continue
      planned.add(doc.key)
      newRows.push({kind,doc,text,ref})
    }
    let charge=null
    if(!mid&&!state.forceCut&&!protectPrefix(rows,newRows,total,options)){
       for(let i=newRows.length-1;i>=0;i--)if(newRows[i].kind==='cut'){planned.delete(newRows[i].doc.key);newRows.splice(i,1)}
       stats.reason='缓存前缀保护，本轮跳过跨轮小切';stats.protectedPrefix=true
    }
    if(mid&&!state.forceCut){
       charge=guardMidTurn(newRows,total,rows,budget,round)
       if(charge?.skip){
          for(let i=newRows.length-1;i>=0;i--)if(newRows[i].kind==='cut'){planned.delete(newRows[i].doc.key);newRows.splice(i,1)}
          stats.reason='缓存前缀保护，本轮跳过小切';stats.protectedPrefix=true;charge=null
       }
    }
    if(idle){
       stats.resume=idle.next
       if(idle.allow&&total<=window){
          const choices=calibration.idleCandidates(rows,options,round,group,lastCut,planned,preview)
          const strict={...options,protectPrefix:true,minCutBenefit:Math.max(4096,options.minCutBenefit)}
          // 即使可能仍命中缓存，也只选预计收益足以覆盖重算的尾段。
          while(choices.length&&!protectPrefix(rows,newRows.concat(choices),total,strict))choices.shift()
          if(choices.length){
            for(const c of choices){planned.add(c.doc.key);newRows.push(c)}
          }else if(!newRows.some(x=>x.kind==='cut'))stats.protectedPrefix=true
       }
    }
    let grant=null,notice
    // 只授权同一已完成阶段中相邻的组，保护最近的工具轮与当前用户输入。
    const authorized=new Set(Array.isArray(decision.foldIds)?decision.foldIds:[])
    if(options.stageFold&&decision.notice&&authorized.size){
       const candidates=rows.filter(d=>!d.protected&&authorized.has(d.key)&&d.group<group&&d.round<=round-options.keepRounds&&!['fold','repeat','overlap','delta','basis'].includes(d.kind)&&d.tokens>=150&&!planned.has(d.key))
       const groupRows=groupByTurn(candidates).sort((a,b)=>b.reduce((s,x)=>s+x.tokens,0)-a.reduce((s,x)=>s+x.tokens,0))[0]
       if(groupRows&&groupRows.reduce((s,r)=>s+r.tokens,0)>700){
          const refs=groupRows.map(r=>r.old?.ref||'stage:'+r.key.slice(1))
          for(const [i,d] of groupRows.entries())if(!d.old)newRows.push({kind:'stage',doc:d,text:d.text,ref:refs[i]})
          grant={refs,until:Date.now()+30*60000}
          notice='<live_compact_notice>旧阶段工具输出可折叠。需要时先用 live_compact_context 的 read 核对原文，再单独调用 fold，ids 为 '+JSON.stringify(refs)+'，summary 保留已验证结果、路径、约束、失败与待办。也可继续正常回答。</live_compact_notice>'
          stats.stage=true
       }
    }

    if(newRows.length){
       if(newRows.reduce((sum,x)=>sum+Buffer.byteLength(x.doc.raw),0)+db.get('SELECT COALESCE(SUM(bytes),0) n FROM archive').n>options.maxMB*1024*1024){
          stats.reason='归档已达到上限，本轮保留新原文';notice=undefined;grant=null;stats.stage=false
       }else{
          db.atomic(()=>{
             for(const item of newRows){
               const {doc,kind,text,ref}=item
               db.write(thread,doc,kind,text,ref)
               if(kind!=='stage'&&kind!=='basis'){apply(doc,text);stats[kind]++;if(item.variant==='idle')stats.idle=(stats.idle||0)+1;if(item.variant==='span')stats.span++;if(item.variant==='body')stats.bodyRepeat++;if(text.includes('诊断候选行 '))stats.diagnostics++}
             }
          })
          if(charge){budget.charges.push(charge);budget.after=total-charge.saved}
          const reduced=newRows.reduce((n,x)=>n+Math.max(0,tokens(x.doc.text)-tokens(x.text)),0)
          session.prune={saved:reduced,remaining:Math.max(0,total-reduced),active:mid}
       }
    }
    for(const r of rows){session.seen.add(r.key);const edit=edits.get(r.index);if(edit)stats.saved+=Math.max(0,tokens(r.text)-tokens(edit.text))}
    if(session.seen.size>10000)session.seen=new Set(rows.map(r=>r.key))
    if(!stats.protectedPrefix&&!stats.reason.startsWith('归档已达到')){
      stats.reason=stats.idle?'长间隔后已缩短可回读的历史工具内容':stats.span?'已保留同源长文本的全部变更与原文引用':stats.delta?'已发送新增、删除和替换行的差异':stats.repeat||stats.overlap?'已缩短本次读取中的重复文本':stats.ingress||stats.cut?'已完成本地压缩':stats.reused?'沿用已验证的归档预览':stats.stage?'可进行阶段折叠':stats.reason
    }
    stats.used=edits.size
    stats.current=Math.max(0,Number(q.total)-stats.saved)
    const receipt=calibration.receipt(q,rows,edits,budgetPlan,stats)
    db.set('UPDATE state SET last=?, modified=?, forceCut=0, grantData=? WHERE thread=?',JSON.stringify(stats),Date.now(),grant?JSON.stringify(grant):null,thread)
    if(options.usageStats){try{db.measure(stats,options.usageRetentionDays)}catch{}}
    return {edits:[...edits.values()],notice,...(receipt?{receipt}:{})}
 }
}
module.exports={Projector,preview,guardMidTurn}
