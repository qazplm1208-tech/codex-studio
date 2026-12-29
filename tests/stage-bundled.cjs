'use strict'
// 同一份模型用量、同样的旧原件和后续回读，唯一差别是交接时实际执行了哪些操作。
// 不把合成到账步数解释为真实用户的成本；计量判断也不得让混合单元取得投影资格。
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path')
const {play,output}=require('./read-wire-kit.cjs')
const {root,recordTestProgram}=require('./rust-archive-kit.cjs')
const variant=process.argv.includes('--custom')?'custom':'official'
const summary='阶段甲已读完，下一步逐条核对合成证据；仅供本机试验。'
const prompt='请检查当前临时目录里的合成材料，不可写入原件。\n'+'ABCD0123456789EF'.repeat(24000)
const body=x=>typeof x==='string'?x:x.map(p=>p.text||'').join('\n')
const sample=(n,i)=>'pub fn economics_'+n+'_row_'+(i+1)+'() -> usize { '+(n*10000+i)+' } // abcdefghijklmnopqrstuvwxyz0123456789'
const args=n=>({cmd:'Get-Content -Raw -LiteralPath qa-'+n+'.log -Encoding UTF8',tty:false,login:false,
 yield_time_ms:10000,max_output_tokens:16000})
function prepare(d){
 const src=path.join(root,'engine/bin/codex.exe'),dest=path.join(d.runtime,'engine/bin/codex.exe')
 try{fs.linkSync(src,dest)}catch(e){if(e.code!=='EXDEV')throw e;fs.copyFileSync(src,dest,fs.constants.COPYFILE_EXCL)}
 recordTestProgram(dest)
 for(let n=0;n<8;n++){
   const lines=Array.from({length:n<5?301:15},(_,i)=>sample(n,i))
   fs.writeFileSync(path.join(d.cwd,'qa-'+(n+1)+'.log'),lines.join('\n'),{flag:'wx'})
 }
}
const shared='const marker=await tools.live_compact_context('+JSON.stringify({action:'checkpoint',summary,remaining:'long'})+'); text(marker);\n'
const execute=n=>'const next=await tools.exec_command('+JSON.stringify(args(n))+');'
const cases=[
 {name:'exec_command',joined:true,commands:9,
  call:{exec:shared+execute(8)+'text(next.output)'}},
 {name:'studio_read',joined:true,commands:8,
  call:{exec:shared+'const page=await tools.studio_read({paths:["qa-8.log#L1-L2"]});text(page)'}},
 {name:'update_plan',joined:true,commands:8,call:{name:'update_plan',
  args:{plan:[{step:'已读',status:'completed'},{step:'下一步',status:'in_progress'}],checkpoint:summary,remaining:'long'}}},
 {name:'live_compact_context',joined:false,commands:8,call:{exec:shared}},
 {name:'comment',joined:false,commands:8,
  // 同样打印首行、在注释里写同样的工具名，但不得算作一次真实读取。
  call:{exec:shared+'// '+execute(8)+'\ntext('+JSON.stringify(sample(7,0))+')'}},
 {name:'failed',joined:false,commands:9,
  call:{exec:shared+execute('missing')+'text({exit_code:next.exit_code})'}},
]
function meter(n){
 const input=n<=9?90000+n*700:82000+(n-10)*240
 return {input_tokens:input,input_tokens_details:{cached_tokens:input-(n===10?2900:600)},output_tokens:36,total_tokens:input+36}
}
async function run(test){
 const extra=['-c','tools.update_plan.enabled=true']
 if(variant==='custom')extra.push('-c','features.prefer_mxc=true','-c','features.statsig_gates=true')
 const prefs={mode:'penro',ingressMinTokens:64000,earlyPreview:false,usageStats:true,cacheDiagnostics:true,routeMonitor:true}
 let ref,folded
 const commands=[]
 const state=await play({variant,extra,prepare,prompt,meter,prefs,fixtureBudget:25,
    config:['model_context_window=872000','model_auto_compact_token_limit=700000'],
    started(_,bridge){bridge.on('event',e=>{
      if(e.method==='item/completed'&&e.params?.item?.type==='commandExecution')commands.push(e.params.item.exitCode)
    })}},(p,n)=>{
    if(n<=8)return {name:'exec_command',args:args(n)}
    const files=p.input.filter(x=>x.type==='function_call_output'&&/^readcall_[1-8]$/.test(x.call_id)).map(x=>body(x.output))
    assert.equal(files.length,8)
    if(n===9){
       assert.ok(files.every((x,i)=>x.includes('economics_'+i+'_row_10()')&&!x.includes('[shadow:')))
       return test.call
    }
    if(n===10){
       const shown=output(p)
       assert.ok(shown.includes('memo:')&&!shown.includes('[shadow:'),'交接回执缺失或混合单元被缩短')
       if(['exec_command','studio_read','comment'].includes(test.name))assert.ok(shown.includes('economics_7_row_1()'))
       if(test.name==='failed')assert.match(shown,/"exit_code":\s*[1-9]\d*/,'失败对照必须确实以非零状态退出')
       const refs=files.map(x=>x.match(/\[shadow:(checkpoint:[a-f0-9]+)\]/)?.[1]).filter(Boolean)
       assert.equal(refs.length,5,'各组须处理同一批可核验的旧原件')
       assert.ok(files.slice(-3).every(x=>!x.includes('[shadow:')))
       folded=refs.length
       ref=refs[0]
    }
    if(n>=11)assert.ok(output(p).includes('_row_'+(n+120)+'()'),'后续回读没有对应到原件')
    if(n<25)return {name:'live_compact_context',args:{action:'read',target:ref,query:'_row_'+(n+121)+'()',limit:1}}
    return null
 })
 assert.equal(commands.length,test.commands,test.name+' 命令次数不符')
 assert.ok(commands.slice(0,8).every(v=>v===0),'首批内置读取没有成功')
 if(test.commands===9)assert.equal(commands.at(-1)===0,test.name==='exec_command')
 const folder=path.join(state.folder,'live-compact/usage-v1')
 const rows=fs.readdirSync(folder).filter(f=>f.endsWith('.jsonl')).flatMap(f=>
   fs.readFileSync(path.join(folder,f),'utf8').trim().split(/\r?\n/).filter(Boolean).map(JSON.parse))
   .filter(r=>r.kind==='sample'&&r.role==='main')
 assert.equal(rows.length,25)
 const phases=rows.map(r=>r.cache?.budget?.phase)
 const first=phases[9]
 assert.equal(first.state,'projected')
 assert.equal(first.observation,'paired')
 assert.equal(first.count,folded)
 assert.equal(first.horizon,4)
 const paid=phases.filter(f=>f.payback==='reached')
 assert.equal(paid.length,1,'回收信号仅可登记一次')
 const step=paid[0].paybackStep
 const strict=phases.flatMap((f,i)=>f.mode==='strict'?[i+1]:[])
 assert.equal(step,test.joined?3:9,test.name+' 的额外请求归因错误')
 assert.deepEqual(strict,test.joined?[]:[20,21,22,23,24],test.name+' 的后续收紧区间不正确')
 const stageCalls=test.name==='update_plan'?['update_plan']:['live_compact_context']
 if(test.commands===9)stageCalls.push('exec_command')
 if(test.name==='studio_read')stageCalls.push('studio_read')
 return {name:test.name,stageCalls,commands:commands.length,folded,saved:first.saved,step,strict}
}
async function main(){
 const report=[]
 for(const test of cases)report.push(await run(test))
 assert.ok(report.every(x=>x.saved===report[0].saved),'同一批材料的节省估计不应随交接写法改变')
 console.log('同一单元交接、成功读取、注释与失败对照通过',JSON.stringify({variant,report}))
}
main().catch(e=>{
 console.error('同批成本验收失败：',String(e.message).slice(0,225),e.stack.split('\n').filter(s=>s.includes('stage-bundled')).slice(0,3).join('\n').slice(0,360))
 process.exitCode=1
})
