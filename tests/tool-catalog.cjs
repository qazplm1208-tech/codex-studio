'use strict'
// 从首个完整工具表一直观察到分项关闭、恢复和压缩后重建，只记录声明的类型和长度。
const {assert,fs,path,variant,via,model,run,mode,scan,delay,marker,price}=require('./thread-review-kit.cjs')
const {sha}=require('./rust-archive-kit.cjs')
const flag=value=>['-c','features.incremental_exec_tools='+value]
const gate=enabled=>({studioRevisions:{B30:enabled,B29:false}})
const task='仅查看合成资料，保持原件不变。'
const declaration=p=>{
 const input=(p.input||[]).filter(x=>x.type==='additional_tools'||x.role==='developer')
 const raw=JSON.stringify(input)
 // 工具评价的参数枚举也会提到 studio_read；只计算真正的定义和撤回，不匹配普通引用。
 const definition=name=>'### `'+name+'`'
 const changed=name=>raw.includes(definition(name))||raw.includes('- Tool: tools.'+name)
 const table=input.find(x=>x.type==='additional_tools'&&JSON.stringify(x).includes(definition('studio_read')))
 return {full:Boolean(table),fingerprint:table&&sha(JSON.stringify(table.tools)),
  removed:raw.includes('- Tool: tools.'),
  plan:changed('update_plan'),scope:changed('studio_propose_scope'),rate:changed('studio_rate_tool'),
  brief:changed('studio_review_context'),
  transfer:changed('studio_read'),bytes:Buffer.byteLength(raw)}
}
const sequence=['direct','patch','patch','user','agent','patch','direct','direct','user']
async function trial(name,{prefs={},extra=[],series=sequence,change}={}){
 let key,last=0,phase=0,count=0,error,delta=0
 const trace=[]
 const {d,audit}=await run({ws:true,choice:series[0],prompt:task,prefs,extra,
  steps({p,seq,text}){
   try{
    assert.equal(p.type,'response.create')
    if(!last){key=p.prompt_cache_key;assert.ok(key)}
    if(p.prompt_cache_key)assert.equal(p.prompt_cache_key,key,'切档后缓存键改变')
    if(p.previous_response_id){
     assert.equal(p.previous_response_id,'local_reader_'+last,'未续接上一条真实主响应')
     delta++
    }
    last=seq
    if(++count===1){trace.push(declaration(p));return scan()}
    assert.equal(count,2)
    assert.ok(text.includes(marker),'原有读取工具不可用')
   }catch(e){error=e;throw e}
  },
  review(){throw Error('单纯读取不应触发审查')},
  async afterTurn(d,b){
   for(phase=1;phase<series.length;phase++){
    if(series[phase]!==series[phase-1])mode(d,series[phase])
    if(change)change(d,phase)
    const old=d.events.length
    count=0
    await b.rpc('turn/start',{threadId:d.thread,model,effort:'medium',input:[{type:'text',text:task,text_elements:[]}]})
    for(let i=0;!error&&d.events.length===old&&i<510;i++)await delay(45)
    if(error)throw error
    assert.equal(d.events.length,old+1)
    assert.deepEqual(d.events.at(-1),[d.thread,'completed'])
   }
  }
 })
 assert.equal(d.ws.connections,1)
 assert.equal(audit.main,series.length*2)
 assert.equal(delta,audit.main-1)
 return {name,connections:d.ws.connections,requests:audit.main,delta,trace}
}
function revise(d,patch){
 const file=path.join(d.runtime,'live-compact.json')
 const cfg=JSON.parse(fs.readFileSync(file,'utf8'))
 assert.ok(fs.statSync(file).isFile()&&fs.statSync(file).nlink===1)
 Object.assign(cfg.studioRevisions,patch)
 fs.writeFileSync(file,JSON.stringify(cfg))
}

function checkInitial(row){
 assert.ok(row.full&&row.transfer&&!row.plan&&!row.scope&&!row.rate&&!row.brief,'首次请求应有原始工具表且无可选项')
}
function checkChange(row,kind){
 assert.ok(!row.full&&!row.transfer,'更新不应重送未变的读取说明')
 assert.ok(row[kind],'缺失变化的工具：'+kind)
}
function checkStable(row){
 assert.ok(!row.transfer&&!row.plan&&!row.scope&&!row.rate&&!row.brief,'未改变的工具表不应重发')
}
async function switches(){
 const primary=await trial('默认')
 const normal=primary.trace
 checkInitial(normal[0])
 assert.deepEqual(normal.map(row=>row.removed),[false,false,false,false,false,true,true,false,false])
 for(const i of [2,4,7])checkStable(normal[i])
 for(const i of [1,6,8])checkChange(normal[i],'plan')
 assert.ok(normal.every(x=>!x.brief),'未选背景同步时不能添加简报工具')
 const withBrief=await trial('显式开启项目背景',{prefs:{studioRevisions:{B31:true}},series:['direct','patch','direct']})
 checkInitial(withBrief.trace[0])
 for(const i of [1,2])checkChange(withBrief.trace[i],'brief')
 for(const i of [3,5,8])checkChange(normal[i],'scope')
 assert.ok(!normal[3].plan&&!normal[5].plan&&!normal[3].brief&&!normal[5].brief,'只变范围时不应重发计划和简报说明')
 const off=(await trial('关闭 B30',{prefs:gate(false)})).trace
 checkInitial(off[0])
 assert.equal(normal[0].fingerprint,off[0].fingerprint,'开启不应改变初始工具表内容')
 const changed=[1,3,5,6,8]
 for(const i of changed){
  assert.ok(off[i].full&&off[i].transfer,'关闭后未回退至原始整组声明')
  assert.ok(normal[i].bytes*2<off[i].bytes,'应显著减少切档的工具说明')
 }
 for(const [name,prefs,extra,full] of [
   ['显式关闭',gate(true),flag(false),true],
   ['原生增量已开',gate(false),flag(true),false],
   ['异常开关',gate('true'),[],true],
 ]){
   const x=await trial(name,{prefs,extra,series:['direct','patch']})
   checkInitial(x.trace[0])
   assert.equal(x.trace[1].full,full,name)
   assert.ok(x.trace[1].plan,name)
 }
 const rating=await trial('工具评价',{series:Array(4).fill('direct'),change(d,n){
   if(n===1||n===3)revise(d,{B29:n===1})
 }})
 checkInitial(rating.trace[0]);checkStable(rating.trace[2])
 for(const i of [1,3])checkChange(rating.trace[i],'rate')
 assert.equal(rating.trace[3].removed,true)
 const toggle=await trial('运行中切分项',{series:['direct','patch','user','direct','patch'],change(d,n){
   if(n===2||n===3)revise(d,{B30:n===3})
 }})
 checkChange(toggle.trace[1],'plan')
 assert.ok(toggle.trace[2].full&&toggle.trace[2].scope,'关闭时应交回原版')
 assert.ok(toggle.trace[3].full&&!toggle.trace[3].scope&&!toggle.trace[3].plan,'旧的整组基线不明时先补齐当前表')
 checkChange(toggle.trace[4],'plan')
 const total=rows=>changed.reduce((n,i)=>n+rows[i].bytes,0)
 return {fullBytes:total(off),deltaBytes:total(normal),switches:changed.length,stable:3,
  connections:primary.connections,requests:primary.requests,delta:primary.delta}
}
async function compaction(){
 let high=false,stage=0,compacts=0
 await run({choice:'direct',remoteCompact:true,config:['model_context_window=872000','model_auto_compact_token_limit=700000'],
  meter(n){
   if(!high)return price(n)
   high=false
   return {input_tokens:805000,input_tokens_details:{cached_tokens:0},output_tokens:35,total_tokens:805035}
  },
  steps({p,d}){
   if(p.input.at(-1)?.type==='compaction_trigger'){compacts++;return {compact:true}}
   const i=++stage
   const cut=p.input.findLastIndex(a=>a.type?.endsWith('_call_output'))
   const frame=declaration({input:p.input.slice(cut+1)})
   if(i===1){checkInitial(frame);mode(d,'user')}
   if(i===2){checkChange(frame,'scope');high=true}
   if(i===3){
     assert.ok(compacts===1&&p.input.some(x=>x.type==='compaction'))
     assert.ok(frame.full&&frame.plan&&frame.scope&&!frame.brief,'压缩后不得默认为审查启用项目简报')
     mode(d,'patch')
   }
   if(i===4){checkChange(frame,'scope');assert.ok(frame.removed);mode(d,'direct')}
   if(i===5){checkChange(frame,'plan');assert.ok(frame.removed);high=true}
   if(i===6){
     assert.ok(compacts===2&&p.input.some(x=>x.type==='compaction'))
     checkInitial(frame)
     return
   }
   assert.ok(i<6)
   return scan()
  },
  review(){throw Error('压缩不能触发独立审查')}
 })
 assert.equal(stage,6)
 return compacts
}
async function main(){
 const sample=await switches()
 const checkpoints=await compaction()
 console.log('工具登记、显式选择、独立回退与压缩恢复',JSON.stringify({variant,via,...sample,checkpoints}))
}
main().catch(e=>{console.error('工具列表回归失败：',e.message.slice(0,172));process.exitCode=1})
