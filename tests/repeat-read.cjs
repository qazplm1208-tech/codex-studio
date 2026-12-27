'use strict'
// 本轮反复读取同一批合成文本。检查发送副本、调用与回读语义，不用固定的回环计量推断缓存。
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const {play,output,delay}=require('./read-wire-kit.cjs')
const variant=process.argv.includes('--custom')?'custom':'official'
const code=process.argv.includes('--code')
const bytes=x=>Buffer.byteLength(typeof x==='string'?x:JSON.stringify(x))
const read=args=>code?{exec:'text(await tools.studio_read('+JSON.stringify(args)+'))'}:{name:'studio_read',args}
const readArgs={paths:['demo.rs#L1-L100']}
const rows=Array.from({length:110},(_,i)=>'fn sample_'+String(i+1).padStart(3,'0')+'() { let n = '+(1024+i)+'; } // 本地合成代码行 '+i)
const source=rows.join('\n')
const changed=source.replace('let n = 1035','let n = 9035')
const make=d=>fs.writeFileSync(path.join(d.cwd,'demo.rs'),source,{flag:'wx'})
const refreshed=s=>s.includes('已重读')&&s.includes('known:[]')
const count=s=>(s.match(/fn sample_/g)||[]).length
async function repeated(enabled){
 let prev=[],original='',revision=''
 const samples=[]
 const opts={variant,prefs:{studioRevisions:{B03:enabled}},prepare:make}
 const result=await play(opts,(p,n,d)=>{
  const text=output(p),add=p.input.slice(prev.length)
  if(n>1){
   assert.equal(JSON.stringify(p.input.slice(0,prev.length)),JSON.stringify(prev),'已发送前缀被改变')
   samples.push({step:n,bodyBytes:bytes(text),addedBytes:bytes(add),inputBytes:bytes(p.input),referenced:refreshed(text)})
   if(refreshed(text))assert.ok(p.input.some(item=>JSON.stringify(item.output??'').includes('fn sample_099')),'当前输入里应当仍有原件')
  }
  prev=p.input
  switch(n){
   case 1:return read(readArgs)
   case 2:
     assert.equal(count(text),100)
     original=text.slice(text.indexOf('demo.rs @'))
     revision=original.match(/ @([a-f0-9]{16})/)[1]
     return read(readArgs)
   case 3:case 4:case 5:case 6:case 7:
     assert.equal(refreshed(text),enabled,'重复读取的开关未生效：'+n)
     assert.ok(text.includes(revision))
     if(enabled){assert.ok(bytes(text)<360&&count(text)===0)}
     else assert.equal(count(text),100)
     if(n<7)return read(readArgs)
     return read({...readArgs,known:[]})
   case 8:
     assert.equal(text.slice(text.indexOf('demo.rs @')),original,'显式要求全文必须恢复原件')
     fs.writeFileSync(path.join(d.cwd,'demo.rs'),changed)
     return read(readArgs)
   case 9:
     assert.ok(!refreshed(text)&&text.includes('let n = 9035')&&count(text)===100)
     fs.renameSync(path.join(d.cwd,'demo.rs'),path.join(d.cwd,'moved.rs'))
     return read(readArgs)
   case 10:
     assert.ok(!refreshed(text)&&!text.includes('fn sample_')&&text.includes('未读'),'文件失效后不能沿用旧读数')
     fs.renameSync(path.join(d.cwd,'moved.rs'),path.join(d.cwd,'demo.rs'))
     return read(readArgs)
   case 11:
     assert.equal(count(text),100,'故障恢复后应提供完整结果')
     return read({paths:['demo.rs#L15-L100']})
   case 12:
     assert.equal(count(text),86,'截取不同区间不能省略')
     return null
   default:throw Error('非预期请求')
  }
 })
 const set=samples.slice(1,6)
 assert.equal(result.received,12)
 const dir=path.join(result.home,'sessions')
 const persisted=[]
 for(const file of fs.readdirSync(dir,{recursive:true})){
    if(!file.endsWith('.jsonl'))continue
    const full=path.join(dir,file)
    assert.equal(fs.realpathSync(full),full)
    for(const line of fs.readFileSync(full,'utf8').split(/\r?\n/).filter(Boolean)){
        const row=JSON.parse(line)
        if(row.type==='response_item'&&['function_call_output','custom_tool_call_output'].includes(row.payload?.type)){
            persisted.push(output({input:[row.payload]}))
        }
    }
 }
 assert.ok(persisted.length>=7&&persisted.slice(0,7).every(v=>count(v)===100&&!refreshed(v)),'实际本地历史不能丢失重复读取全文')
 assert.equal(Buffer.byteLength(original),6517)
 if(enabled)assert.ok(set.every(v=>v.referenced),'只应在开关打开时缩写整页')
 return {enabled,samples,addedBytes:set.reduce((sum,x)=>sum+x.addedBytes,0),bodyBytes:set.reduce((sum,x)=>sum+x.bodyBytes,0)}
}
async function sameThreadAndNewThread(){
 let stage='initial',step=0,first,validated=0
 async function afterTurn(state,bridge){
   const send=async(thread,name)=>{
    stage=name;step=0
    const done=state.events.length
    await bridge.rpc('turn/start',{threadId:thread,input:[{type:'text',text:'请逐字核对这次重新读取的内容，不继承上一轮结果。',text_elements:[]}]})
    for(let i=0;i<200&&state.events.length===done;i++)await delay(40)
    assert.ok(state.events.length>done&&state.events.at(-1)[1]==='completed','追加轮没有正常完成')
   }
   await send(state.thread,'same')
   const next=await bridge.rpc('thread/start',{cwd:state.cwd,historyMode:'paginated'})
   assert.notEqual(next.thread.id,state.thread)
   await send(next.thread.id,'different')
 }
 await play({variant,prepare:make,afterTurn},p=>{
    step++
    if(step===1)return read(readArgs)
    if(step===2){
       const text=output(p)
       assert.ok(!refreshed(text)&&count(text)===100,'新任务或新会话首次读取不能只有引用')
       const marker=text.match(/ @([a-f0-9]{16})/)[1]
       if(stage==='initial')first=marker
       else if(stage==='same')assert.equal(first,marker)
       else assert.notEqual(first,marker)
       return read(readArgs)
    }
    if(step===3){
       assert.ok(refreshed(output(p)))
       validated++
       return null
    }
    throw Error('新任务重读次数不符')
 })
 assert.equal(validated,3)
}
async function weakSources(){
 const foreign='demo.rs @1234567890abcdef · 110行\n'+source
 let calls=0
 const schema={type:'function',name:'studio_read',description:'本地测试的外部同名工具',inputSchema:{type:'object',properties:{paths:{type:'array',items:{type:'string'}}},additionalProperties:false},deferLoading:false}
 await play({variant,dynamicTools:[schema],answer(q,b){
    if(q.params?.tool!=='studio_read')return false
    calls++
    return b.answer(q.id,{success:true,contentItems:[{type:'inputText',text:foreign}]})
 }},(p,n)=>{
   if(n>1)assert.ok(output(p).includes(foreign)&&!refreshed(output(p)),'外部同名能力不能被当作内置已读页')
   return n<4?read(readArgs):null
 })
 assert.equal(calls,3)
 await play({variant,prefs:{deduplicate:false},prepare:make},(p,n)=>{
    if(n>1)assert.ok(!refreshed(output(p))&&count(output(p))===100)
    return n<4?read(readArgs):null
 })
}
async function pages(){
 const file='huge.txt',contents=Array.from({length:400},(_,i)=>'合成第'+i+'行 '+('Z'+i).repeat(40)).join('\n')
 const q={paths:[file]}
 let cursor,head
 await play({variant,prepare(d){fs.writeFileSync(path.join(d.cwd,file),contents)}},(p,n)=>{
   const text=output(p)
   switch(n){
    case 1:return read(q)
    case 2:
      cursor=text.match(/续读 cursor=(\S+)/)[1]
      assert.ok(text.includes('合成第0行'))
      return read(q)
    case 3:
      assert.ok(refreshed(text)&&text.includes('续读 cursor='+cursor),'缩写不可丢失原续页位置')
      return read({...q,cursor})
    case 4:
      assert.ok(!refreshed(text)&&!text.includes('合成第0行'))
      head=text.match(/ @([a-f0-9]{16})/)[1]
      return read({...q,cursor})
    case 5:
      assert.ok(refreshed(text)&&text.includes('@'+head))
      return null
    default:throw Error('意外的续页请求')
   }
 })
}
async function compact(){
 let before,checked=false,after=false,stage=0
 await play({variant,prepare:make,remoteCompact:true,config:['model_context_window=872000','model_auto_compact_token_limit=700000'],
    meter:n=>n===3?{input_tokens:805000,input_tokens_details:{cached_tokens:0},output_tokens:40,total_tokens:805040}:undefined
 },(p,n)=>{
   if(p.input.at(-1)?.type==='compaction_trigger'){
      assert.ok(before,'没有待核对的已发送普通请求')
      assert.deepEqual(p.input.slice(0,before.length),before,'压缩副本不得改写已发的阅读前缀')
      checked=true
      return {compact:true}
   }
   if(n===1||n===2)return read(readArgs)
   if(n===3){
     assert.ok(refreshed(output(p)))
     before=p.input
     return read({...readArgs,known:[]})
   }
   assert.ok(checked&&p.input.some(x=>x.type==='compaction'),'没有看到已生效的压缩检查点')
   const outputs=p.input.filter(x=>x.type==='function_call_output'||x.type==='custom_tool_call_output')
   for(let i=0;i<outputs.length;i++){
      const text=output({input:[outputs[i]]})
      if(refreshed(text)){
        const header=text.match(/ @([a-f0-9]{16})/)[1]
        assert.ok(outputs.slice(0,i).some(x=>{const body=output({input:[x]});return body.includes('@'+header)&&count(body)===100}),'压缩后不能只有引用')
      }
   }
   if(stage++===0)return read(readArgs)
   assert.ok(count(output(p))===100,'旧原页不在时必须重新提供完整内容')
   after=true
   return null
 })
 assert.ok(checked&&after)
}

async function overrideDuringTurn(){
 let previous=''
 function change(d,on){
   const file=path.join(d.runtime,'live-compact.json')
   assert.equal(fs.realpathSync(file),file)
   const prefs=JSON.parse(fs.readFileSync(file,'utf8'))
   prefs.studioRevisions={B03:on}
   fs.writeFileSync(file,JSON.stringify(prefs))
 }
 await play({variant,prepare:make},(p,n,d)=>{
   const prefix=JSON.stringify(p.input)
   if(n>1){
     assert.ok(prefix.startsWith(previous),'切换开关改写了已发的原页或提示，第 '+n+' 次')
     const later=output(p)
     if(n===3||n===7)assert.ok(refreshed(later),'应在未改变的第二页开始复用')
     else assert.ok(!refreshed(later)&&count(later)===100,'关停期间和重新开启首份均须有完整原文')
   }
   previous=prefix.slice(0,-1)
   if(n===3)change(d,false)
   if(n===5)change(d,true)
   return n<7?read(readArgs):null
 })
}

async function batchAndShell(){
 const batch={paths:['demo.rs#L1-L40','next.rs#L40-L80']}
 const request=()=>code?{exec:"text(await tools.studio_read({ paths: ['demo.rs#L1-L40','next.rs#L40-L80'] }));"}:read(batch)
 let first=0,second=0,markers
 await play({variant,prepare(d){
    make(d);fs.writeFileSync(path.join(d.cwd,'next.rs'),source,{flag:'wx'})
 }},(p,n,d)=>{
    const text=output(p)
    switch(n){
      case 1:return request()
      case 2:
        markers=[...text.matchAll(/ @([a-f0-9]{16})/g)].map(x=>x[1])
        assert.equal(markers.length,2)
        assert.equal(count(text),81)
        first=bytes(text)
        return request()
      case 3:
        assert.ok(refreshed(text)&&markers.every(m=>text.includes('@'+m)),'批量读取时每一页标记都须保留')
        assert.equal(count(text),0)
        second=bytes(text)
        fs.writeFileSync(path.join(d.cwd,'next.rs'),source.replace('let n = 1080','let n = 9536'))
        return request()
      case 4:
        assert.ok(count(text)===81&&text.includes('let n = 9536')&&!refreshed(text),'其中一页变化时应整份保留')
        fs.renameSync(path.join(d.cwd,'next.rs'),path.join(d.cwd,'gone.rs'))
        return request()
      case 5:case 6:
        assert.ok(count(text)===40&&text.includes('未读')&&!refreshed(text),'部分读取失败不得变成引用')
        return n===5?request():null
      default:throw Error('批量阅读轮数不符')
    }
 })
 assert.ok(first>4*second)
 if(code){
   await play({variant,prepare:make},(p,n)=>{
     if(n>1)assert.ok(count(output(p))===100&&!refreshed(output(p)),'复杂代码单元不得自动折叠')
     return n<4?{exec:'const value=await tools.studio_read({paths:["demo.rs#L1-L100"]}); text(value);'}:null
   })
 }
 return {first,second}
}

async function main(){
 if(process.argv.includes('--switch-only')){await overrideDuringTurn();console.log('同轮切换验证通过');return}
 const plain=await repeated(false),enhanced=await repeated(true)
 assert.ok(enhanced.addedBytes<plain.addedBytes/5)
 await sameThreadAndNewThread()
 await weakSources()
 await pages()
 await compact()
 await overrideDuringTurn()
 const batch=await batchAndShell()
 console.log('合成工作区对照 '+JSON.stringify({variant,code,plain,enhanced,batch}))
}
main().catch(e=>{console.error('重复阅读未通过：',e.message.split('\n')[0].slice(0,100),'位置',[...String(e.stack||'').matchAll(/repeat-read\.cjs:(\d+):/g)].map(x=>x[1]).join('/'));process.exitCode=1})
