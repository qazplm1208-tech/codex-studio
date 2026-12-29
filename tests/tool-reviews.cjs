'use strict'
// 本地伪模型只发固定工具调用，记录来自实际工具执行。它检验采集与权限，不估算真实模型主动评分的比例。
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path')
const {play,output,delay,model}=require('./read-wire-kit.cjs')
const {fixed,toolBinary,repo,read,exec,code,patch,change,block}=require('./edit-guard-kit.cjs')
const {sha}=require('./rust-archive-kit.cjs')
const variant=process.argv.includes('--custom')?'custom':'official'
const codeMode=process.argv.includes('--code')
const report={variant,codeMode,disabled:0,enabled:0,rejected:0,submitted:0}
const file='private_SAMPLE_ONLY.txt',marker='SAMPLE_DO_NOT_RECORD_591'
const start='title=original'
const after='title=updated'
const rate='studio_rate_tool'
const item={name:'studio_read',args:{paths:[file]}}
const vote=(props={})=>({name:rate,args:{tool:'studio_read',score:4,issue:'useful',improve:'keep',...props}})
const invoke=action=>codeMode&&action.name?code(action):action
const prefs=(value,flags={})=>({mode:'hybrid',usageStats:false,workspaceRead:true,
  studioRevisions:{N01:false,...(value!==undefined?{B29:value}:{}),...flags}})
const folder=d=>path.join(d.ctl.home,'tool-reviews-v1')
const f=d=>path.join(folder(d),'totals.json')
const sum=nums=>nums.reduce((n,i)=>n+i,0)
function state(d){
 const root=folder(d),p=f(d)
 if(!fs.existsSync(p))return {calls:0,failed:0,slow:0,rated:0,by:new Map()}
 assert.equal(fs.realpathSync.native(p),p)
 assert.equal(fs.lstatSync(p).nlink,1)
 assert.deepEqual(fs.readdirSync(root).sort(),['totals.json','writer.lock'])
 const raw=fs.readFileSync(p,'utf8')
 for(const secret of [file,marker,d.thread,d.folder,'studio_read',start,after,'反馈原文','exec_command','false_block',rate]){
   assert.ok(!raw.includes(secret),'本机统计不应包含原文或明文工具调用')
 }
 assert.ok(Buffer.byteLength(raw)<524288)
 const book=JSON.parse(raw)
 assert.deepEqual(Object.keys(book).sort(),['epoch','rows','v'])
 assert.equal(book.v,1)
 const summary={calls:0,failed:0,slow:0,rated:0,by:new Map(),hash:sha(raw)}
 assert.ok(book.rows.length<=8*30)
 for(const v of book.rows){
   assert.deepEqual(Object.keys(v).sort(),['calls','date','failed','pairs','scores','slow','tool'])
   assert.ok(Number.isInteger(v.tool)&&v.tool>=0&&v.tool<8)
   assert.ok(v.scores.length===5&&v.pairs.length===9&&v.pairs.every(a=>a.length===9))
   const rated=sum(v.scores)
   assert.equal(rated,sum(v.pairs.flat()))
   assert.ok(v.calls>=rated&&v.calls>=v.failed&&v.calls>=v.slow)
   summary.calls+=v.calls;summary.failed+=v.failed;summary.slow+=v.slow;summary.rated+=rated
   const prior=summary.by.get(v.tool)||{calls:0,rated:0,failed:0,slow:0}
   prior.calls+=v.calls;prior.rated+=rated;prior.failed+=v.failed;prior.slow+=v.slow
   summary.by.set(v.tool,prior)
 }
 return summary
}
function options(on,flags={}){
 return {variant,threadSettings:fixed,prefs:prefs(on,flags),prompt:'只使用本机合成文件验证工具。',prepare(d){
    toolBinary(d);repo(d,{[file]:marker+'\n'+start+'\n'})
 }}
}
function denied(p,d,a,b){
 assert.ok(!output(p).includes('已记入本机统计'),'无资格或旧调用不得重复评分')
 const r=state(d)
 assert.deepEqual([r.calls,r.rated],[a,b])
 report.rejected++
}
function accepted(p,d,a,b){
 const text=output(p)
 assert.ok(text.includes('已记入本机统计')&&text.includes('未提交'),'没有成功收到本机评价：'+text.slice(0,152))
 const r=state(d)
 assert.deepEqual([r.calls,r.rated],[a,b])
 report.submitted++
 return r
}
async function disabled(){
 const fingerprints=[]
 for(const [value,flags,ephemeral] of [[undefined,{}],[false,{}],[true,{F03:false}],['true',{}],[true,{},true]]){
   const opts=options(value,flags)
   if(ephemeral)opts.threadSettings={...fixed,ephemeral:true}
   const sample=await play(opts,(p,n,d)=>{
     assert.ok(!fs.existsSync(folder(d)),'默认关或临时会话不应建目录')
     if(n===1){
       assert.ok(!JSON.stringify(p).includes(rate),'关闭时仍注册了可选工具')
       if(value===undefined||value===false){
         const extra=(p.input||[]).filter(i=>i.type==='additional_tools').map(i=>i.tools)
         fingerprints.push(sha(JSON.stringify([p.tools,extra,p.instructions])))
       }
       // 临时会话本身不提供归档读取，用实际可用的终端只读操作作反例。
       return invoke(ephemeral?exec("Write-Output '"+marker+"'"):item)
     }
     if(n===2){assert.ok(output(p).includes(marker));return invoke(vote())}
     if(n===3){assert.ok(!output(p).includes('已记入本机统计'));return}
     throw Error('未开启评价却出现额外采样')
   })
   assert.equal(sample.received,3)
   assert.ok(!fs.existsSync(folder(sample)))
   report.disabled++
 }
 assert.equal(new Set(fingerprints).size,1,'默认关闭与手动关闭不应改变模型指令或工具定义')
}
async function enabled(){
 const sample=await play(options(true),(p,n,d)=>{
   switch(n){
   case 1:
     assert.ok(JSON.stringify(p).includes(rate),'启用但模型没有实际获得评价入口')
     assert.ok(!fs.existsSync(folder(d)))
     return invoke(vote())
   case 2:denied(p,d,0,0);return invoke(item)
   case 3:
     assert.ok(output(p).includes(marker))
     assert.deepEqual(state(d).by.get(3),{calls:1,rated:0,failed:0,slow:0})
     return invoke(vote({score:0}))
   case 4:denied(p,d,1,0);return invoke(vote({tool:'apply_patch'}))
   case 5:denied(p,d,1,0);return invoke(vote({note:'反馈原文'}))
   case 6:denied(p,d,1,0);return invoke(vote())
   case 7:accepted(p,d,1,1);return invoke(vote({score:1}))
   case 8:denied(p,d,1,1);return invoke(vote({tool:rate}))
   case 9:denied(p,d,1,1);return invoke(exec("Write-Output '"+marker+"'; exit 7"))
   case 10:
     assert.ok(output(p).includes(marker))
     assert.equal(state(d).by.get(0)?.failed,1,'实际非零退出未记录')
     return invoke(vote({tool:'exec_command',score:2,issue:'failed',improve:'explain'}))
   case 11:accepted(p,d,2,2);return patch(block(change(file,start,after)),codeMode?'code':'direct')
   case 12:
     assert.equal(read(d,file),marker+'\n'+after+'\n')
     assert.equal(state(d).by.get(2)?.calls,1)
     return invoke(vote({tool:'apply_patch',score:5}))
   case 13:accepted(p,d,3,3);return invoke(item)
   case 14:assert.equal(state(d).calls,4);return invoke(item)
   case 15:assert.equal(state(d).calls,5);return invoke(vote())
   case 16:accepted(p,d,5,4);return invoke(vote())
   case 17:denied(p,d,5,4);return
   default:throw Error('出现非预期的额外评分调用')
   }
 })
 const s=state(sample)
 assert.deepEqual([s.calls,s.rated,s.failed],[5,4,1])
 assert.equal(sample.received,17)
 report.enabled++
}
async function toggle(){
 let before
 const next=(d,enabled)=>{
   const name=path.join(d.runtime,'live-compact.json')
   assert.equal(fs.realpathSync.native(name),name)
   const opts=JSON.parse(fs.readFileSync(name,'utf8'))
   opts.studioRevisions.B29=enabled
   fs.writeFileSync(name,JSON.stringify(opts))
 }
 await play(options(true),(p,n,d)=>{
  if(n===1)return invoke(item)
  if(n===2){
    before=state(d);assert.equal(before.calls,1)
    next(d,false);return invoke(vote())
  }
  if(n===3){denied(p,d,1,0);return invoke(item)}
  if(n===4){
    assert.equal(state(d).hash,before.hash,'关闭后仍在写入')
    next(d,true);return invoke(vote())
  }
  if(n===5){denied(p,d,1,0);return}
  throw Error('非预期的可选调用')
 })
}
async function cycle(){
 let pending
 const d=await play({...options(true),async afterTurn(d,b){
   assert.equal(state(d).calls,1)
   const one=async id=>{
     const done=d.events.length
     await b.rpc('turn/start',{threadId:id,model,effort:'medium',input:[{type:'text',text:'检查以前的任务。',text_elements:[]}]})
     for(let j=0;j<300&&d.events.length===done&&!pending;j++)await delay(30)
     if(pending)throw pending
     assert.deepEqual(d.events.at(-1),[id,'completed'])
     assert.equal(d.events.length,done+1)
   }
   const other=await b.rpc('thread/start',{cwd:d.cwd,...fixed})
   await one(other.thread.id)
   await one(d.thread)
 }},(p,n,d)=>{
    try{
      if(n===1)return invoke(item)
      if(n===2)return
      if(n===3||n===5)return invoke(vote())
      if(n===4||n===6){denied(p,d,1,0);return}
      throw Error('跨任务检查出现额外请求')
    }catch(e){pending=e;throw e}
 })
 assert.equal(d.received,6)
}
async function sameExec(){
 const d=await play(options(true),(p,n,d)=>{
   if(n===1)return {exec:'text(await tools.studio_read('+JSON.stringify(item.args)+'));text(await tools.studio_rate_tool('+JSON.stringify(vote().args)+'))'}
   assert.ok(output(p).includes(marker))
   accepted(p,d,1,1)
   return
 })
 assert.equal(d.received,2,'同一代码单元的顺带评价不应多出独立模型请求')
 report.sameStep=1
}
async function slow(){
 const d=await play(options(true),(p,n,d)=>{
  if(n===1)return invoke(exec("Start-Sleep -Milliseconds 5250; Write-Output '"+marker+"'"))
  assert.ok(output(p).includes(marker))
  assert.deepEqual(state(d).by.get(0),{calls:1,rated:0,failed:0,slow:1})
  return
 })
 assert.equal(d.received,2)
 report.slow=1
}
async function main(){
 process.env.CODEX_STUDIO_DESKTOP='1'
 await disabled()
 await enabled()
 await toggle()
 await cycle()
 if(codeMode)await sameExec()
 else if(process.argv.includes('--stress'))await slow()
 console.log('工具真实事件与本地评价回环',JSON.stringify(report))
}
main().catch(e=>{console.error('评价协议未通过：',e.message.slice(0,285),e.stack.split('\n').filter(l=>l.includes('tool-reviews')).slice(0,3),JSON.stringify(report));process.exitCode=1})
