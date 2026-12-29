'use strict'
// 只启用测试中的回环模型，核实子线程在应用服务发出的实际角色片段。不会访问订阅或外部项目。
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path')
const {play,delay}=require('./read-wire-kit.cjs')
const hygiene=require('./workspace-contract.cjs')
const variant=process.argv.includes('--custom')?'custom':'official'
const patch=fs.readFileSync(path.join(__dirname,'../patches/22-context-efficiency.patch'),'utf8')
const m=patch.match(/^\+pub\(crate\) const HANDOFF: &str = (".+");$/m)
assert.ok(m,'没有找到内置汇报约定')
const rule=JSON.parse(m[1])
assert.equal(rule,fs.readFileSync(path.join(__dirname,'../prompts/agent-report.en.md'),'utf8').trim())
assert.ok(rule.includes('evidence')&&rule.includes('failures')&&rule.includes('format'))
const custom='测试角色：保留分项记录和完整细节。'
async function scenario(fork,mode){
 const control=mode==='off',customRole=mode==='role',customDeveloper=mode==='developer'
 const cfg=['[features.multi_agent_v2]','enabled=true']
 if(mode==='root')cfg.push('root_agent_usage_hint_text='+JSON.stringify(custom))
  if(customRole)cfg.push('subagent_usage_hint_text='+JSON.stringify(custom))
 if(customDeveloper)cfg.push('subagent_developer_instructions='+JSON.stringify(custom))
 const extra=['-c','features.multi_agent_v2_dynamic_tools=true']
 const prefs=mode==='scope-off'?{scopedAgents:false}:mode==='budget-off'?{studioRevisions:{B12:false}}:control?{briefAgentReports:false}:mode==='separate'?{subagentTools:false,briefAgentReports:true}:{}
 const wanted=Number(!control&&!customRole&&!customDeveloper)
 if(mode==='cleanup-off')prefs.studioRevisions={B21:false}
 let main=0,child=0,parent,finished=false,initial
 await play({variant,prefs,extra,config:cfg},async(q,n,ctx,h)=>{
  assert.ok(n<=10,'意外的回环请求')
  const branch=h['session-id']||h['thread-id']||q.prompt_cache_key
  if(n===1){parent=branch;initial=q.input}
  const isChild=branch!==parent||Object.values(h).some(v=>String(v).includes('collab_spawn'))
  const parts=q.input.filter(x=>x.type==='message'&&x.role==='developer').flatMap(x=>x.content.map(c=>c.text||''))
  const count=parts.reduce((sum,text)=>sum+text.split(rule).length-1,0)
  hygiene.inspect(q.input,{active:mode!=='cleanup-off',child:isChild&&!customRole&&!customDeveloper})
  if(isChild){
   child++
   try{
    assert.equal(count,wanted,'子代理汇报约定的次数错误：'+mode+' / '+fork)
    if(wanted){
      const hint=parts.find(t=>t.includes('<multi_agent_role>')&&t.includes(rule))
      assert.ok(hint,'精简要求必须留在原生角色说明内')
      assert.ok(hint.includes('Your parent gets your final answer.')&&!hint.includes('Your final answer will be delivered to your parent agent'),'识别到内置开头时不应重复身份介绍')
    }
    if(customRole||customDeveloper)assert.ok(parts.some(t=>t.includes(custom)),'手动设定的角色文字丢失')
    if(fork==='all')assert.deepEqual(q.input.slice(0,initial.length),initial,'全量继承不应改写父线程前缀')
    if(child===1)return {exec:'text("回环验证完成")'}
   }catch(e){finished=true;throw e}
   finished=true
   return null
  }
  main++
  assert.equal(count,0,'主会话不应被子代理汇报规则影响')
  const hint=parts.filter(x=>x.includes('仅已授权且可独立完成的任务优先 fork_turns=none'))
  const legacy=parts.filter(x=>x.includes('When delegation is authorized, prefer fork_turns=none'))
  assert.equal(hint.length+legacy.length,['scope-off','root'].includes(mode)?0:1,'按需继承建议必须尊重独立开关和自定义角色')
  assert.equal(legacy.length,['separate','budget-off'].includes(mode)?1:0,'关闭独立预算时应恢复原有建议')
  if(hint.length)assert.match(hint[0],/目标、约束、证据位置和待验证项.*复用原有子代理.*保留继承.*权限和模型/)
  if(mode==='root')assert.ok(parts.some(x=>x.includes(custom)))
  if(main===1)return {name:'spawn_agent',namespace:'collaboration',args:{task_name:'brief_case',message:'模拟校验，按指定格式报告。',fork_turns:fork}}
  for(let i=0;!finished&&i<160;i++)await delay(50)
  assert.ok(finished,'未收到子线程的两步响应：'+mode)
  return null
 })
 assert.ok(main>=2&&child>=2)
}
async function run(){
 for(const f of ['all','none'])await scenario(f,'default')
 for(const mode of ['off','separate','budget-off','role','developer','scope-off','root','cleanup-off'])await scenario('none',mode)
 console.log('普通子代理回环通过：继承/全新、开关独立、自定义角色与开发者覆盖，父线程不受影响，连续请求不重复。',variant)
}
run().catch(e=>{console.error('子代理汇报验证失败',e.message.slice(0,185),e.stack.split('\n').find(s=>s.includes('worker-reports'))?.slice(-103));process.exitCode=1})
