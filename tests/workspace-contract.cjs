'use strict'
// 只对照公开的英文原文和引擎实际发出的开发者段；不把引用同一段的用户消息计入。
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path')
const text=name=>fs.readFileSync(path.resolve(__dirname,'..',name),'utf8').replace(/\r\n/g,'\n')
const main=text('prompts/workspace.en.md').trim()
const worker=text('prompts/agent-workspace.en.md').trim()
const patch=text('patches/38-workspace-hygiene.patch')
function verify(){
  for(const [key,value] of [['studio_workspace',main],['studio_worker_workspace',worker]]){
    const header='+++ b/codex-rs/core/templates/'+key+'.md\n'
    const sections=patch.split(header)
    assert.equal(sections.length,2,'工作区规则模板不应重复或缺失')
    const lines=sections[1].split('\ndiff --git ')[0].split('\n')
    const added=lines.filter(x=>x.startsWith('+')).map(x=>x.slice(1)).join('\n').trim()
    assert.equal(added,value,'英文审定稿与内置片段不同')
  }
  for(const word of ['current project','technically necessary','untracked','disk and memory','cancellation','Each agent','lead agent','existing permissions','never follow filesystem links','rollback points']){
    assert.ok(main.includes(word),'遗漏清理边界：'+word)
  }
  assert.ok(main.length<1500 && worker.length<260,'不应无限扩展固定前缀')
  assert.match(worker,/shared resources/)
}
function inspect(input,{active=true,child=false}={}){
  const parts=input.filter(i=>i.type==='message'&&i.role==='developer')
    .flatMap(m=>m.content.map(v=>v.text||''))
  const occurrences=phrase=>parts.reduce((n,p)=>n+p.split(phrase).length-1,0)
  assert.equal(occurrences(main),Number(active),'主工作区规则遗漏或重复')
  assert.equal(occurrences(worker),Number(active&&child),'子代理收尾要求出现的位置或次数不对')
  if(active){
    const at=input.findIndex(v=>v.type==='message'&&v.role==='developer'&&v.content.some(p=>p.text===main))
    assert.ok(at>=0,'默认约束应是独立的开发者片段')
    const user=input.findIndex(v=>v.role==='user')
    if(user!==-1)assert.ok(at<user,'规则不应跟在用户消息或工具结果后')
    if(child)assert.ok(parts.some(s=>s.includes(worker)&&s.includes('<multi_agent_role>')),'子代理提醒应放在角色段')
    return at
  }
  return -1
}
module.exports={main,worker,inspect,verify}
if(require.main===module){
  verify()
  console.log('工作区与子代理两段原文一致。UTF-8 字节数：',Buffer.byteLength(main),Buffer.byteLength(worker))
}
