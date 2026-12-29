'use strict'
// 无网络的临时 MCP：同一会话内实际增删工具、变更同名签名，撤回后再尝试调用。
const assert=require('node:assert/strict'),path=require('node:path'),fs=require('node:fs')
const {createInterface}=require('node:readline')
const variant=process.argv.includes('--custom')?'custom':'official'
const large=process.argv.includes('--large')
function fixture(){
 let generation=0
 const journal=process.argv.at(-1)
 const entry=(name,description,properties={})=>({name,description,
  inputSchema:{type:'object',properties,additionalProperties:false},annotations:{readOnlyHint:true,openWorldHint:false}})
 const fixed=Array.from({length:large?96:0},(_,i)=>entry('sample_'+String(i).padStart(3,'0'),
   '只读的稳定工具 QA_STATIC_'+i+'。检查固定的本地合成记录，不修改文件或配置。'.repeat(2),
   {page:{type:'integer',minimum:1,description:'从一开始的页码'},code:{type:'string',description:'本次合成测试的记录编号'},
    verbose:{type:'boolean',description:'是否返回明细'}}))
 function list(){
  const state=generation%3
  return [...fixed,entry('cycle','QA_ADVANCE'),entry('steady','QA_UNCHANGED'),
   entry('dial',state?'QA_UPDATED':'QA_ORIGINAL',state===2?{tone:{type:'string'}}:{size:{type:'integer'}}),
   state?entry('after','QA_ADDED'):entry('retired','QA_REMOVED')]
 }
 const send=frame=>console.log(JSON.stringify({jsonrpc:'2.0',...frame}))
 createInterface({input:process.stdin}).on('line',line=>{
  const {id,method,params}=JSON.parse(line)
  if(id==null)return
  let result={}
  if(method==='initialize')result={protocolVersion:params.protocolVersion,
    serverInfo:{name:'合成工具',version:'1'},capabilities:{tools:{listChanged:true}}}
  if(method==='tools/list')result={tools:list()}
  if(method==='tools/call'){
    const name=params.name
    fs.appendFileSync(journal,name+'\n')
    assert.ok(list().some(x=>x.name===name),'撤回后仍到达工具服务')
    if(name==='dial')assert.equal(params.arguments.tone,'warm')
    if(name==='cycle'){generation++;send({method:'notifications/tools/list_changed',params:{}})}
    result={content:[{type:'text',text:'QA_DONE_'+name+'_'+generation}]}
  }
  send({result,id})
 })
}
async function sample(eager,enabled){
 const {play,model,output}=require('./read-wire-kit.cjs')
 const {toolBinary,fixed}=require('./edit-guard-kit.cjs')
 const config=[],sizes=[]
 let journal
 process.env.CODEX_STUDIO_DESKTOP='1'
 const commands=['cycle','retired','after','cycle','dial','cycle','retired','after']
 const replies=[null,'cycle_1',false,'after_1','cycle_2','dial_2','cycle_3','retired_3',false]
 const result=await play({variant,config,extra:['-c','features.mcp_tool_list_changed=true'],
   prefs:{studioRevisions:{B30:enabled}},threadSettings:fixed,
   prepare(d){
    toolBinary(d)
    if(eager){
     // 只有这个合成模型关闭按需发现，让同一目录进入首屏；不改变用户的工具加载方式。
     const catalog=process.env.CODEX_STUDIO_QA_CATALOG||path.resolve(__dirname,'../build/official/cx/codex-rs/models-manager/models.json')
     const item=JSON.parse(fs.readFileSync(catalog,'utf8')).models.find(t=>t.slug===model)
     assert.ok(item?.use_responses_lite&&item.tool_mode==='code_mode_only')
     const local=path.join(d.home,'model-qa.json')
     fs.writeFileSync(local,JSON.stringify({models:[{...item,supports_search_tool:false}]}),{flag:'wx'})
     config.push('model_catalog_json='+JSON.stringify(local))
    }
    journal=path.join(d.home,'events.log')
    config.push('[mcp_servers.qa_delta]','command='+JSON.stringify(process.execPath),
     'args='+JSON.stringify([__filename,'--server',...(large?['--large']:[]),journal]),'enabled=true','required=true')
   },
   prompt:'离线核对合成的工具变化，仅读取测试值。'
  },(p,n)=>{
    const previous=replies[n-1],text=output(p)
    if(previous)assert.ok(text.includes('QA_DONE_'+previous),'当前签名未能调用：'+n)
    if(previous===false)assert.ok(!text.includes('QA_DONE_')&&text.length>0,'已撤回的工具仍能调用')
    // 非增量 HTTP 请求会重放此前的声明，只检查最近一次工具回执之后的新内容。
    const cut=p.input.findLastIndex(i=>i.type?.endsWith('_call_output'))
    const latest=p.input.slice(cut+1).filter(x=>x.type==='additional_tools'||x.role==='developer')
    const packet=JSON.stringify(latest)
    if(!eager)assert.doesNotMatch(packet,/QA_(STATIC|ADVANCE|UNCHANGED|UPDATED|ADDED|ORIGINAL|REMOVED)/,'按需目录被意外内联')
    else if(n===1){
     for(const k of ['QA_ADVANCE','QA_UNCHANGED','QA_ORIGINAL','QA_REMOVED'])assert.ok(packet.includes(k))
     if(large)assert.equal(new Set(packet.match(/QA_STATIC_\d+/g)).size,96,'初次完整清单缺少工具')
    }else if([2,5,7].includes(n)){
     sizes.push(Buffer.byteLength(packet))
     assert.equal(packet.includes('QA_UNCHANGED'),!enabled,'未变工具不应重复声明')
     if(large)assert.equal(packet.includes('QA_STATIC_'),!enabled,'静态工具重复发送或漏发')
     assert.ok(packet.includes(n===7?'QA_ORIGINAL':'QA_UPDATED'))
     if(n===5){assert.match(packet,/\btone\b/);if(enabled)assert.ok(!packet.includes('QA_ADDED'))}
     else{
      assert.ok(packet.includes(n===2?'QA_ADDED':'QA_REMOVED'))
      if(enabled){
       const removed=n===2?'retired':'after'
       assert.ok(latest.some(x=>x.type==='message'&&JSON.stringify(x).includes('- Tool: tools.mcp__qa_delta__'+removed)),'缺少明确的撤回通知')
      }
     }
    }else assert.ok(!packet.includes('QA_UNCHANGED')&&!packet.includes('QA_UPDATED'),'稳定请求重发目录')
    if(n>commands.length)return
    const args=n===5?{tone:'warm'}:{}
    return {exec:'text(await tools.mcp__qa_delta__'+commands[n-1]+'('+JSON.stringify(args)+'))'}
  })
 assert.equal(result.received,9)
 assert.deepEqual(fs.readFileSync(journal,'utf8').trim().split(/\r?\n/),['cycle','after','cycle','dial','cycle','retired'])
 return sizes
}
async function test(){
 const full=await sample(true,false)
 const delta=await sample(true,true)
 await sample(false,true)
 assert.equal(delta.length,3)
 assert.ok(delta.every((n,i)=>n<full[i]/2),'同名工具变化仍发送完整目录')
 console.log('本机工具清单追加、改签名、撤回、恢复和按需加载通过',JSON.stringify({variant,tools:large?100:4,full,delta}))
}
if(process.argv.includes('--server'))fixture()
else test().catch(e=>{console.error('工具目录回归失败：',e.message.slice(0,168));process.exitCode=1})
