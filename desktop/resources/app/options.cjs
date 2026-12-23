'use strict'
// 有明确选择时把访问范围、批准策略和审核者作为一组发送，防止沿用上一次对话的部分设置。
const presets=Object.freeze({
 'workspace-write':{sandbox:'workspace-write',approvalPolicy:'on-request',approvalsReviewer:'user'},
 'auto-review':{sandbox:'workspace-write',approvalPolicy:'on-request',approvalsReviewer:'auto_review'},
 'danger-full-access':{sandbox:'danger-full-access',approvalPolicy:'never',approvalsReviewer:'user'},
 'read-only':{sandbox:'read-only',approvalPolicy:'on-request',approvalsReviewer:'user'}
})
const modes={'danger-full-access':'dangerFullAccess','workspace-write':'workspaceWrite','read-only':'readOnly'}
function permissions(value,cfg={}){
 if(value){
   if(!Object.hasOwn(presets,value))throw Error('无法识别所选的权限模式，请重新选择')
   return {...presets[value]}
 }
 // 恢复历史会话时，单纯省略字段会继续沿用旧权限。
 const p={approvalPolicy:cfg.approval_policy??'on-request',approvalsReviewer:cfg.approvals_reviewer||'user'}
 if(cfg.default_permissions)p.permissions=cfg.default_permissions
 else if(cfg.sandbox_mode)p.sandbox=cfg.sandbox_mode
 else p.permissions=':workspace'
 return p
}
function checkPermissions(x,p){
 const type=x.sandbox?.type
 if(p.sandbox&&modes[p.sandbox]!==type){
   if(type==='readOnly'&&p.sandbox==='workspace-write')throw Error('当前 Windows 沙箱仅支持只读，请先完成沙箱设置或选择只读。未发送消息。')
   throw Error('引擎返回的访问范围与所选模式不同，消息未发送。请检查工作区权限策略。')
 }
 if(p.permissions&&x.activePermissionProfile?.id!==p.permissions)throw Error('未能应用配置文件中的权限配置，消息未发送')
 if(typeof p.approvalPolicy==='string'&&x.approvalPolicy!==p.approvalPolicy)throw Error('当前策略不允许所选批准模式，消息未发送')
 const auto=v=>v==='auto_review'||v==='guardian_subagent'
 if(auto(x.approvalsReviewer)!==auto(p.approvalsReviewer))throw Error('当前审核者与所选模式不符，消息未发送')
}
function tierId(t){
 if(t==='fast')return 'priority'
 return t==='standard'||!t?'default':t
}
function catalogItem(m){
 const {model,displayName,defaultReasoningEffort,supportedReasoningEfforts,isDefault}=m
 const tiers=(m.serviceTiers?.length?m.serviceTiers:(m.additionalSpeedTiers||[]).map(t=>({id:t})))
 const serviceTiers=[]
 for(const t of tiers){
   const id=tierId(t.id)
   if(!['priority','ultrafast'].includes(id)||serviceTiers.some(x=>x.id===id))continue
   serviceTiers.push({id,name:id==='priority'?'Fast':'Ultrafast',description:t.description||''})
 }
 return {model,displayName,defaultReasoningEffort,supportedReasoningEfforts,isDefault,serviceTiers,defaultServiceTier:tierId(m.defaultServiceTier)}
}
function turnOptions(d,row){
 const o={}
 if(d.model)o.model=String(d.model)
 if(d.effort){
   if(row?.supportedReasoningEfforts?.length&&!row.supportedReasoningEfforts.some(x=>x.reasoningEffort===d.effort))throw Error('当前模型不支持所选推理强度，请重新选择')
   o.effort=d.effort
 }
 // 每一轮显式指定速度。标准档能覆盖会话曾用的加速，不会修改原版配置。
 if(d.tier){
   const speed=tierId(d.tier)
   if(speed!=='default'&&!row?.serviceTiers?.some(x=>x.id===speed))throw Error('此模型的速度选项已变化，请刷新模型并重新选择')
   o.serviceTierForTurn=speed
 }
 return o
}
module.exports={presets,permissions,checkPermissions,turnOptions,catalogItem}
