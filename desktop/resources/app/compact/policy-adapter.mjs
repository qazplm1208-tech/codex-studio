import {PolicyController,resolveModelConservatism,resolvePriceRates,resolvePricingCliff,validateDeletionBoundary} from './penro-policy.js'
import {selectCutIndexes,buildCard,isToolFailure,isLocalHost} from './plan.js'
import {offload} from './penro-ingress.js'
import {readSettings,hybridSettings,ENGINE_DEFAULTS} from './settings.js'
// 该模块只在隔离实例中运行。每个会话有独立的 Penro 估计器。
let policy,priorGroup,modelKey,lastKey,grades,priorReads=0
const estimate=s=>Math.ceil(Buffer.byteLength(String(s))/4)
export function decide(input){
 const {rows,group,total,options,window,model,round,archiveReads,stepKey}=input
 const engine=input.host?(isLocalHost(input.host)?'local':'cloud'):(!input.provider||input.provider==='openai'?'cloud':'local')
 const settings={...readSettings(options,{}),...hybridSettings(options,{})}
 const rates=resolvePriceRates(model)
 const cfg={...resolveModelConservatism(model,settings.foldConservatism),rates,cacheWriteMultiplier:1,preset:'latest',usableWindow:Math.max(Math.floor(window*.5),window-Math.min(16384,Math.floor(window*.15))),cliff:resolvePricingCliff(model)}
 if(!policy||model!==modelKey){
   policy=new PolicyController(cfg);modelKey=model;lastKey=null;grades=null;priorReads=archiveReads
 }else policy.updateConfig(cfg)
 if(priorGroup!=null&&priorGroup!==group)policy.onUserTurn()
 priorGroup=group
 for(let i=0;i<Math.min(12,Math.max(0,archiveReads-priorReads));i++)policy.onOffloadOutcome(true)
 priorReads=archiveReads
 const nodes=[]
 let user=0
 const typeOf=r=>r.kind==='fold'?'summary':'work'
 for(const r of rows){
    if(user!==r.group){user=r.group;nodes.push({id:'user'+user,kind:'user',tokens:0,complete:true})}
    nodes.push({id:r.key,kind:typeOf(r),tokens:r.tokens,complete:true})
 }
 if(user!==group)nodes.push({id:'user'+group,kind:'user',tokens:0,complete:true})
 if(!grades||lastKey!==stepKey){
   if(input.priorPrune?.saved>0)policy.onLocalWorkPruned(input.priorPrune.active?'active':'done',input.priorPrune.remaining,input.priorPrune.saved)
   grades=policy.decide(nodes,total);lastKey=stepKey
 }
 const eligible=rows.filter(r=>!r.kind&&!r.frozen)
 const chosen=[]
 const ctl={policy,rates,cacheWriteMultiplier:1,latest:total,steps:round,pending:new Map(),sealed:()=>false,estimate,log:()=>{}}
 for(const row of eligible){
   if(!settings.ingressOffload||!row.newInput||!row.text)continue
   const failed=isToolFailure(row.text,row.failed)
   const outcome=offload({}, {agent:{},name:row.read?'read_file':row.name,callId:row.key,arguments:{}},{isError:failed,content:[{type:'text',text:row.text}]},ctl,settings)
   if(outcome?.kind==='accept'){
     const excerpt=outcome.content[0].text.split('\n[shadow:')[0]
     chosen.push({key:row.key,kind:'ingress',excerpt,failed})
   }
 }
 const protectedAfter=round-settings.keepRounds
 const mid=rows.some(r=>r.group===group)
 const min=mid?Math.max(options.midTokens||48000,settings.minTokens):settings.minTokens
 const localEnabled=settings.localCut&&(!mid||(options.midTurn&&total>settings.keepRoundTokens))&&total>=min&&total<settings.bigGate
 const ids=new Set(chosen.map(x=>x.key))
 if(localEnabled){
   const candidates=eligible.filter(r=>(engine==='cloud'||r.group===group)&&!ids.has(r.key)&&r.round<=protectedAfter&&!!r.text)
   // 输入中的一个工具结果已由宿主匹配到唯一的工具调用，选取连续的同一用户轮。
   const spans=[]
   for(const row of candidates){
      const last=spans.at(-1)
      if(last&&last.at(-1).group===row.group&&last.at(-1).seq+1===row.seq)last.push(row)
      else spans.push([row])
   }
   for(const list of spans.reverse()){
     const plan=selectCutIndexes(list.map(r=>({type:'tool',balancedBefore:true,balancedAfter:true,tokens:r.tokens})),{
        engine,chunkMin:settings.chunkMin,chunkMax:settings.chunkMax,pointerMax:settings.pointerTokens||settings.chunkMax,totalTokens:total,drain:true})
     if(!plan)continue
     for(const r of list.slice(plan.start,plan.end+1)){
       const failed=isToolFailure(r.text,r.failed)
       const card=buildCard(r.text,'',[{role:'tool',text:r.text,toolCallId:r.key,toolName:r.name,isError:failed}],{midTurn:mid,backupId:r.key})
       if(!card.ok||card.failureDiagnosticsComplete===false)continue
       chosen.push({key:r.key,kind:'cut',hard:card.hardLines.slice(0,20),failed,pointer:!!plan.pointerOnly})
     }
     break
   }
 }
 const foldIds=[]
 if(settings.stageFold&&grades.shouldNotify){
   const can=new Set(grades.authorizedWorkIds)
   for(const r of rows){
     if(!can.has(r.key)||r.group>=group||r.round>protectedAfter||r.kind==='fold'||r.frozen)continue
     if(validateDeletionBoundary(grades,[r.key]))foldIds.push(r.key)
   }
 }
 return {chosen,foldIds,notice:!!grades.shouldNotify,urgent:!!grades.urgent,protect:grades.protectedCount||0,rates,
  mode:grades.mode,engine,carry:policy.getCarrySteps(),base:ENGINE_DEFAULTS.thresholdRatio,keep:settings.keepRounds,cutFloor:settings.minTokens,
  ingress:settings.ingressOffload,local:settings.localCut,fold:settings.stageFold}
}
