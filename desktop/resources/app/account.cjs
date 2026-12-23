'use strict'
// 只把界面所需的字段传给渲染进程，不传递账号标识、认证材料和网关设置。
function features(account,catalog,config={}){
 const id=config.model_provider||catalog?.defaultProviderId||'openai'
 const entry=catalog?.data?.find(p=>p.id===id)
 const onChatGPT=account?.type==='chatgpt'&&id==='openai'&&(!entry||entry.settings?.type==='openai')&&!config.openai_base_url
 return {type:account?.type||null,name:account?.name||account?.email?.split('@')[0]||null,plan:account?.planType||null,provider:id,onChatGPT}
}
function canUseCloud(account,thread){
 return account?.onChatGPT===true&&(!thread?.modelProvider||thread.modelProvider==='openai')
}
async function readProfile(b){
 const [res,providers,settings]=await Promise.all([
   b.rpc('account/read',{refreshToken:false},12000),
   b.rpc('modelProvider/list',{},10000).catch(()=>null),
   b.rpc('config/read',{},12000)
 ])
 return features(res.account,providers,settings.config)
}
function cleanWindow(w){
 if(!Number.isFinite(w?.usedPercent))return null
 const remain=Math.max(0,Math.min(100,100-w.usedPercent))
 return {remain,duration:Number.isFinite(w.windowDurationMins)?w.windowDurationMins:null,reset:Number.isFinite(w.resetsAt)?w.resetsAt:null}
}
function quota(response){
 const by=response?.rateLimitsByLimitId||{}
 const standard=by.codex||response?.rateLimits
 if(!standard||standard.limitId&&standard.limitId!=='codex')return {windows:[],at:Date.now()}
 return {windows:[cleanWindow(standard.primary),cleanWindow(standard.secondary)].filter(Boolean),at:Date.now(),allowed:response.ordinaryUsageAllowed??null}
}
module.exports={features,canUseCloud,readProfile,quota}
