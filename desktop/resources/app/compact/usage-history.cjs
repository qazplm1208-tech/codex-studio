'use strict'
// 指标从记录中的每次响应读取，不使用可能重复的累计 token_count 作为用量。
const {key,readRollout}=require('./history.cjs')
const safe=s=>typeof s==='string'&&/^[a-z0-9_.-]{1,65}$/i.test(s)?s:'unknown'
const modelName=s=>typeof s==='string'&&/^(?:gpt-|o[134](?:-|$)|codex-)[a-zA-Z0-9._-]{0,70}$/.test(s)?s:'custom-'+key('model',s||'').slice(0,10)
const hashes={
 'cb99fb31391617fa07b43aa0f928b5d1416b1381':'upstream','4b1ce7945a8b0cc984a79d9be1ddca0a190bd090':'upstream',
 d7688c2ffe8b568d166fd51858d924d6b8250ae7:'v1',c0b13825e3b62aed86dfbe7ebdae4d566744ad70:'v2'
}
function studyBlock(s,k,n){
 const a=s[k]??={新增次数:0,字节数:0}
 a.新增次数++;a.字节数+=n
}
const facets={'host_skills.instructions':'技能目录','tools.deferred_namespaces':'延迟工具目录','tools.incremental_update':'增量工具说明','model.base_instructions':'基础指令','model.instructions':'模型切换与指令更新','persistent_mode.instructions':'持久模式说明','persistent_mode.turn_budget':'持久模式预算','current_time.reminder':'时间提醒','exec.command_sessions':'命令会话状态','memories.instructions':'记忆索引','permissions.instructions':'权限说明','multi_agent.role_instructions':'代理角色说明','multi_agent.mode_instructions':'代理模式说明'}

function quota(at,payload){
 const snap=payload.rate_limits
 if(!snap||typeof snap!=='object')return []
 const out=[]
 for(const mode of ['primary','secondary']){
   const q=snap[mode],time=q?.resets_at
   if(!Number.isFinite(q?.used_percent)||q.used_percent<0||!Number.isSafeInteger(q.window_minutes)||q.window_minutes<=0)continue
   const remaining=Math.max(0,100-Math.min(100,q.used_percent))
   const limit=/^(codex|codex_bengalfox|codex-other|codex_review)$/i.test(snap.limit_id)?snap.limit_id:(snap.limit_id?'分组-'+key('limit',snap.limit_id).slice(0,7):'默认')
   out.push({at,limit,mode,minutes:q.window_minutes,used:q.used_percent,remaining:+remaining.toFixed(2),reset:Number.isSafeInteger(time)&&time>0&&time<30000000000?time*1000:null})
 }
 return out
}
const tier=s=>s==='priority'||s==='fast'?'priority':s==='default'||s==='standard'||s==='auto'||s===null?'default':safe(s)
function reader(record,opt){
 const turns=new Map(),compactions=new Set(),items=[],study=Object.create(null),snapshots=new Map()
 let bad=0,template='other',effort='unknown',service='unknown',lastTurn=''
 const prefix=line=>{
   const h=line.slice(0,135)
   return /"type"\s*:\s*"(token_usage_record|world_state|turn_context|compacted|event_msg)"/.test(h)&&
     (!h.includes('event_msg')||/token_count|thread_settings_applied|task_started/.test(line.slice(0,235)))
 }
 const accept=line=>{
  const h=line.slice(0,135)
  if(!/"type"\s*:\s*"(token_usage_record|world_state|turn_context|compacted|event_msg)"/.test(h)&&
    !(opt.study&&h.includes('response_item')&&(line.includes('"developer"')||line.includes('"additional_tools"'))))return
  if(h.includes('event_msg')&&!/token_count|thread_settings_applied|task_started/.test(line.slice(0,235)))return
  try{
    const j=JSON.parse(line),v=j.payload,at=Date.parse(j.timestamp)
    if(!v||!Number.isFinite(at)){bad++;return}
    if(at>=opt.end)return
    if(j.type==='world_state'){
      const model=v.state?.model
      if(model?.instructions)template=hashes[model.instructions]||'other'
      else if(typeof model==='string')template='other'
      return
    }
    if(j.type==='turn_context'){
      lastTurn=v.turn_id
      effort=safe(v.effort||v.reasoning_effort)
      if(Object.hasOwn(v,'service_tier'))service=tier(v.service_tier)
      if(lastTurn)turns.set(lastTurn,{effort,service,root:v.root_turn_id||turns.get(lastTurn)?.root})
      return
    }
    if(j.type==='event_msg'){
      if(v.type==='task_started'&&v.turn_id){
        lastTurn=v.turn_id
        turns.set(lastTurn,{effort,service,root:v.root_turn_id})
      }
      if(v.type==='thread_settings_applied'&&(!v.thread_id||v.thread_id===record.id)){
        const conf=v.thread_settings
        if(conf&&Object.hasOwn(conf,'service_tier'))service=tier(conf.service_tier)
        if(conf?.reasoning_effort)effort=safe(conf.reasoning_effort)
        const active=turns.get(lastTurn)
        if(active){active.service=service;active.effort=effort}
      }
      if(at>=opt.start&&v.type==='token_count'){
        for(const q of quota(at,v)){
          const k=[q.limit,q.mode,q.minutes,q.used,q.reset].join('/')
          const held=snapshots.get(k)
          if(!held||held.at<q.at)snapshots.set(k,q)
        }
      }
      return
    }
    if(j.type==='compacted'){
      if(v.compaction_response_id)compactions.add(key('response',v.compaction_response_id))
      return
    }
    if(at<opt.start)return
    if(j.type==='response_item'&&opt.study&&(v.role==='developer'||v.type==='additional_tools')){
       if(v.type==='additional_tools'){studyBlock(study,'工具定义',Buffer.byteLength(JSON.stringify(v.tools||[])));return}
       const kinds=v.internal_chat_message_metadata_passthrough?.content_item_kinds||[]
       for(let i=0;i<kinds.length;i++){
          const cat=Object.hasOwn(facets,kinds[i])?facets[kinds[i]]:'其他开发者片段'
          const text=v.content?.[i]?.text
          if(typeof text==='string')studyBlock(study,cat,Buffer.byteLength(text))
       }
       return
    }
    if(j.type!=='token_usage_record'||v.thread_id!==record.id)return
    const u=v.usage
    if(!u||!v.response_id||!v.turn_id){bad++;return}
    const t=turns.get(v.turn_id)
    items.push({v:1,at,client:'shared',build:'history',thread:record.tid,turn:key('turn',v.turn_id),root:key('root',v.root_turn_id||t?.root||v.turn_id),
     response:key('response',v.response_id),role:record.role,kind:'sample',model:modelName(v.model),effort:t?.effort||effort,
     tier:Object.hasOwn(v,'service_tier')?tier(v.service_tier):(t?.service||service),template,
     input:u.input_tokens,cached:u.cached_input_tokens,write:u.cache_write_input_tokens??0,output:u.output_tokens,
     reasoning:u.reasoning_output_tokens??0,total:u.total_tokens})
  }catch{bad++}
 }
 return {accept,prefix,statisticsOnly:!opt.study,finish(){
    for(const entry of items)if(compactions.has(entry.response))entry.kind='historical'
    return {items,bad,study,snapshots:[...snapshots.values()]}
 }}
}
async function historical(catalog,opt,agg,index=null){
 const study=Object.create(null),c=agg.coverage
 for(const row of catalog.threads.values()){
   if(!agg.matches(row.tid))continue
   if(Number.isFinite(row.updated_at)&&row.updated_at<Math.floor(opt.start/1000))continue
   if(Number.isFinite(row.created_at)&&row.created_at>=Math.ceil(opt.end/1000))continue
   c.候选会话++
   const key=index?.find(row)
   const result=key?.result??await readRollout(catalog.home,row,()=>reader(row,opt))
   if(key&&!key.result)index.save(row,key,result)
   if(!result){c.不可读会话++;agg.summary.无法读取的文件++;continue}
   c.可读会话++
   if(result.compressed)c.压缩文件++
   if(result.oversize||result.value.bad)c.部分可读会话++
   if(result.value.items.length)c.有用量会话++
   agg.summary.忽略异常+=result.oversize+result.value.bad
   for(const x of result.value.items)agg.record(x)
   agg.flush(row.tid)
   for(const snap of result.value.snapshots)agg.limit(snap)
   if(opt.study)for(const [k,v] of Object.entries(result.value.study)){
      const row=study[k]??={新增次数:0,字节数:0}
      row.新增次数+=v.新增次数;row.字节数+=v.字节数
   }
 }
 c.可读率百分比=c.候选会话?+(100*c.可读会话/c.候选会话).toFixed(2):null
 if(opt.study)agg.summary.指令增量研究=Object.entries(study).map(([类别,o])=>({类别,...o})).sort((a,b)=>b.字节数-a.字节数)
}
module.exports={historical,safe,modelName,tier}
