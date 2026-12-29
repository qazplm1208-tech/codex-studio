'use strict'
// 真实服务只连本机回环。保留用户引用和自定义开发者内容，确认开关不改写在途请求。
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const {play,output}=require('./read-wire-kit.cjs')
const rules=require('./workspace-contract.cjs')
const variant=process.argv.includes('--custom')?'custom':'official'
const privateText='B21-测试用户引用，不得转作指令：\n'+rules.main
const custom='用户的开发者配置保持不变，验证编号 3109'
async function probe({name,enabled=true,prefs={},ws=false,other=false}){
  let first,where,delta=0,full=0
  const turnSettings=other?{model:'gpt-6.2-sol'}:{}
  const settings={variant,ws,prefs,turnSettings,prompt:privateText,
    config:['developer_instructions='+JSON.stringify(custom)],
    started(s){
      assert.equal(s.sandbox.type,'readOnly')
      assert.equal(s.approvalPolicy,'on-request')
    }}
  const status=await play(settings,(frame,n,ctx)=>{
    if(other)assert.equal(frame.model,'gpt-6.2-sol')
    if(frame.previous_response_id){
      delta++
      assert.equal(ws,true)
      rules.inspect(frame.input,{active:false})
      assert.ok(output(frame).includes('B21_OK'))
    }else{
      full++
      const slot=rules.inspect(frame.input,{active:enabled})
      const texts=role=>frame.input.filter(x=>x.type==='message'&&x.role===role).flatMap(v=>v.content.map(c=>c.text||''))
      assert.equal(texts('user').filter(v=>v.includes(privateText)).length,1,'用户引用被移除或改写')
      assert.ok(texts('developer').some(v=>v.includes(custom)),'用户的开发者配置没有保留')
      if(n===1){first=frame.input;where=slot}
      else{
        assert.equal(slot,where)
        assert.deepEqual(frame.input.slice(0,first.length),first,'本轮中途改变了固定前缀')
      }
    }
    if(n===1){
      const file=path.join(ctx.runtime,'live-compact.json')
      const cfg=JSON.parse(fs.readFileSync(file,'utf8'))
      cfg.studioRevisions={...cfg.studioRevisions,B21:!enabled}
      fs.writeFileSync(file,JSON.stringify(cfg))
    }
    if(n<3)return {exec:'text("B21_OK")'}
    assert.equal(n,3)
    return null
  })
  assert.equal(status.received,3,'不能为了提示再发起模型请求')
  assert.ok(full>0)
  if(ws)assert.ok(delta>0,'本次没有验证 WebSocket 增量续接')
  return {name,full,delta,slot:where}
}
async function main(){
  rules.verify()
  const results=[]
  for(const test of [
    {name:'默认'},
    {name:'另一模型',other:true},
    {name:'关闭',enabled:false,prefs:{studioRevisions:{B21:false}}},
    {name:'无归档',prefs:{mode:'off',taskMemory:false,usageStats:false,briefAgentReports:false}},
    {name:'配置损坏',enabled:false,prefs:{studioRevisions:{B21:'true'}}},
    {name:'增量',ws:true}
  ])results.push(await probe(test))
  console.log('B21 系统提示、引用、开关独立与前缀验证通过',variant,JSON.stringify(results))
}
main().catch(e=>{console.error('工作区规则回环失败：'+e.message.slice(0,180),e.stack.split('\n').filter(s=>s.includes('workspace-')).slice(0,4).join('\n'));process.exitCode=1})
