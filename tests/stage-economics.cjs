'use strict'
// 回环的服务端只按固定顺序答复。逐帧用量是可复验的合成样本，不能当作账户扣费。
// 不声明动态 read_file；B17 开启时必须由实际成功的内置 Get-Content 读取进入阶段预算。
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path')
const {play,output}=require('./read-wire-kit.cjs')
const {root,recordTestProgram}=require('./rust-archive-kit.cjs')
const prompt='请检查当前临时目录里的合成材料，不可写入原件。\n'+'ABCD0123456789EF'.repeat(24000)
const summary='阶段甲已读完，下一步逐条核对合成证据；仅供本机试验。'
const raw=Array.from({length:8},(_,n)=>Array.from({length:n<5?301:15},(_,i)=>
 'pub fn economics_'+n+'_row_'+(i+1)+'() -> usize { '+(n*10000+i)+' } // abcdefghijklmnopqrstuvwxyz0123456789').join('\n'))
const read=n=>({name:'exec_command',args:{cmd:'Get-Content -Raw -LiteralPath qa-'+n+'.log -Encoding UTF8',
 tty:false,login:false,yield_time_ms:10000,max_output_tokens:16000}})
const ask=(action,args={})=>({name:'live_compact_context',args:{action,...args}})
const mark=(remaining,summary)=>ask('checkpoint',{remaining,summary})
const body=x=>typeof x==='string'?x:x.map(p=>p.text||'').join('\n')
function prepare(d){
 const src=path.join(root,'engine/bin/codex.exe'),target=path.join(d.runtime,'engine/bin/codex.exe')
 try{fs.linkSync(src,target)}catch(e){if(e.code!=='EXDEV')throw e;fs.copyFileSync(src,target,fs.constants.COPYFILE_EXCL)}
 recordTestProgram(target)
 raw.forEach((text,i)=>fs.writeFileSync(path.join(d.cwd,'qa-'+(i+1)+'.log'),text,{flag:'wx'}))
}
function observations(folder){
 const dir=path.join(folder,'live-compact/usage-v1')
 const lines=fs.readdirSync(dir).filter(f=>f.endsWith('.jsonl')).flatMap(f=>
   fs.readFileSync(path.join(dir,f),'utf8').trim().split(/\r?\n/).filter(Boolean))
 assert.ok(!lines.join('').includes(summary)&&!lines.join('').includes('economics_0_row_'),'用量不得夹带交接文字或工具正文')
 return lines.map(JSON.parse).filter(r=>r.kind==='sample'&&r.role==='main')
}
function verify(scenario,rows,folded){
 if(scenario==='b14Off'){
    assert.ok(rows.every(r=>!r.cache?.budget?.phase),'关闭 B14 仍落盘阶段事件')
    return
 }
 const frames=rows.map(r=>r.cache?.budget?.phase)
 for(const [i,f] of frames.entries()){
   assert.equal(f?.v,1,'缺少第 '+(i+1)+' 帧的阶段观测')
   assert.ok(!Object.hasOwn(f,'chain'),'局部比对指纹不能落入计量')
   for(const key of ['count','saved','rewrite','carried','tier','horizon','backoff']){
     assert.ok(Number.isSafeInteger(f[key])&&f[key]>=0,'阶段量值格式错误：'+key)
   }
   if(f.observation==='paired'){
     assert.ok(i>0&&rows[i].cacheReported===true&&rows[i-1].cacheReported===true)
     assert.equal(f.beforeInput,rows[i-1].input)
     assert.equal(f.beforeCached,rows[i-1].cached)
   }else{
     assert.ok(f.beforeInput==null&&f.beforeCached==null&&f.payback==='unknown')
   }
 }
 assert.equal(frames[0].state,'none')
 if(scenario==='active'){
    const changes=frames.filter(f=>f.state==='projected')
    assert.equal(changes.length,1,'不能把复用的阶段重复计为新折叠')
    const first=changes[0]
    assert.equal(first,frames[9])
    assert.equal(first.reason,'applied')
    assert.equal(first.count,folded)
    assert.ok(first.saved>0&&first.carried===first.saved)
    assert.equal(first.observation,'paired','连续完整的投影前后应能配对')
    assert.equal(first.mode,'guarded','连续高命中样本应适用更保守的收益门槛')
    assert.ok(frames.slice(10,22).every(f=>f.carried>0&&f.saved===0&&f.count===0))
    const recovered=frames.filter(f=>f.payback==='reached')
    assert.equal(recovered.length,1,'同一组连续样本只能越过一次估算回收线')
    assert.ok(recovered[0].paybackStep>=2&&recovered[0].paybackStep<=32)
    const observed=frames.indexOf(recovered[0]),late=recovered[0].paybackStep-first.horizon
    assert.ok(late>0&&observed+1<frames.length,'这组读数必须实际覆盖比预计更晚的达线场景')
    for(const [i,f] of frames.entries()){
      assert.equal(f.mode==='strict',i>observed&&i<=observed+Math.min(late,8),
        '不能凭尚未回本就调严，也不能在达线后的有限观察期外继续惩罚')
    }
    assert.ok(frames.some(f=>f.state==='skipped'&&f.reason==='backoff'))
 }else{
    assert.ok(frames.every(f=>f.state!=='projected'))
    if(scenario==='unreported'){
      assert.ok(rows.every(r=>r.cacheReported===false))
      assert.ok(frames.every(f=>f.observation==='unreported'&&f.mode==='base'))
    }
    if(scenario==='routeOff')assert.ok(frames.every(f=>f.observation!=='paired'&&f.mode==='base'))
    if(scenario==='b20Off')assert.ok(frames.every(f=>f.mode==='base')&&frames.some(f=>f.observation==='paired'))
    if(scenario==='b18Off')assert.ok(frames.every(f=>f.backoff===0))
    if(scenario==='b20Off')assert.ok(frames.some(f=>f.backoff>0),'B20 不控制 B18 的无效操作退避')
 }
 assert.ok(frames.some(f=>f.state==='saved'&&f.reason==='short'))
 assert.ok(frames.some(f=>f.state==='failed'&&f.reason==='rejected'))
}
async function trial(variant,scenario,after){
 const active=scenario==='active'
 const extra=variant==='custom'?['-c','features.prefer_mxc=true','-c','features.statsig_gates=true']:[]
 const prefs={mode:'penro',ingressMinTokens:64000,earlyPreview:false,usageStats:true,cacheDiagnostics:true,
    routeMonitor:scenario!=='routeOff',studioRevisions:{B14:scenario!=='b14Off',B18:scenario!=='b18Off',B20:scenario!=='b20Off'}}
 const meter=n=>{
   const input=n<=9?90000+n*700:82000+(n-10)*240
   const details=scenario==='unreported'?{}:{input_tokens_details:{cached_tokens:input-(n===10?3700:600)}}
   return {input_tokens:input,...details,output_tokens:36,total_tokens:input+36}
 }
 let ref,folded=0
 const state=await play({variant,extra,prepare,prefs,meter,prompt,fixtureBudget:30,
     config:['model_context_window=872000','model_auto_compact_token_limit=700000']},(p,n)=>{
    if(n===1)return read(1)
    if(n===2)assert.ok(output(p).includes('economics_0_row_137()'),'内置读取未成功完成')
    if(!active){
      if(n===2)return ask('list')
      if(n===3)return ask('notes')
      if(n===4)return mark('long','')
      if(n===5)return mark('short',summary)
      assert.equal(n,6);assert.ok(output(p).includes('memo:'))
      return null
    }
    if(n<=8)return read(n)
    const files=p.input.filter(x=>x.type==='function_call_output'&&/^readcall_[1-8]$/.test(x.call_id)).map(x=>body(x.output))
    assert.equal(files.length,8)
    if(n===9){
       assert.ok(files.every((x,i)=>x.includes('economics_'+i+'_row_10()')&&!x.includes('[shadow:')))
       return mark('long',summary)
    }
    if(n===10){
       const refs=files.map(x=>x.match(/\[shadow:(checkpoint:[a-f0-9]+)\]/)?.[1]).filter(Boolean)
       assert.ok(refs.length>0&&refs.length<=5,'内置读取未得到实际阶段缩短')
       assert.ok(files.slice(-3).every(x=>!x.includes('[shadow:')))
       folded=refs.length;ref=refs[0]
    }
    if(n>=11&&n<=23)assert.ok(output(p).includes('_row_'+(n+120)+'()'),'通过引用未读出合成原件')
    if(n<=22)return ask('read',{target:ref,query:'_row_'+(n+121)+'()',limit:1})
    if(n===23)return mark('short','收尾阶段无需重复整理。')
    if(n===24)return mark('long','')
    if(n===25)return mark('long','新的交接记录，不重复处理相同结果。')
    assert.equal(n,26)
    return null
 })
 const rows=observations(state.folder)
 assert.equal(rows.length,state.received,'实际完成样本与计量条数不符')
 assert.equal(new Set(rows.map(r=>r.response)).size,rows.length)
 try{verify(scenario,rows,folded)}
 finally{
   if(after)await after({variant,scenario,folder:state.folder,runtime:state.runtime,thread:state.thread,rows:structuredClone(rows)})
 }
 return {scenario,samples:rows.length,folded}
}
async function run({variant='official',after}={}){
 const report=[]
 for(const name of ['active','unreported','routeOff','b14Off','b20Off','b18Off'])report.push(await trial(variant,name,after))
 return report
}
module.exports={run}
if(require.main===module)run({variant:process.argv.includes('--custom')?'custom':'official'}).then(report=>{
 console.log('阶段观测、真实内置读取与独立回退通过',JSON.stringify(report))
}).catch(e=>{
 console.error('阶段经济性验收失败：',String(e.message).slice(0,160),e.stack.split('\n').filter(s=>s.includes('stage-economics')).slice(0,2).join('\n').slice(0,300))
 process.exitCode=1
})
