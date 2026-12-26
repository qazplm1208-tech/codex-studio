'use strict'
const assert=require('node:assert/strict')
const {Lab,sha:hash}=require('./rust-archive-kit.cjs')
const p=new Lab('verify')
const v=p
const file=Array.from({length:100},(_,i)=>'第 '+(i+1)+' 行，用于校验历史结果的连续重复部分及 Unicode 🐳：'+('0000'+i).slice(-5)).join('\n')
function row(id,text=file,round=1,extra={}){return {id,name:'read_file',read:true,group:1,round,index:round-1,prefix:20000+(round-1)*2500,failed:false,text,...extra}}
function q(thread,rows,extras={}){return {type:'project',thread,turn:'user-01',provider:'local',host:'127.0.0.1',model:'gpt-6.3-astra',window:1000000,round:rows.at(-1).round,group:1,total:22000+rows.length*2500,rows,...extras}}
async function send(thread,rows,capture=rows.slice(-1),extras={}){
 await p.request({type:'capture',thread,rows:capture})
 return p.request(q(thread,rows,extras))
}
function wire(r,include=true){
 const v={...r,bytes:Buffer.byteLength(r.text),signature:hash(r.text).slice(0,32)}
 if(!include)delete v.text
 return v
}
async function go(){
 v.configure({usageStats:true,mode:'hybrid',autoUpdate:false,ingressMinTokens:64000,midTurn:false})
 const a=row('r1'),b=row('r2',file,2),c=row('r3',file.replace('第 51 行','第 51 行 确认更新标志-916'),3)
 assert.equal((await send('typed',[a])).edits.length,0)
 const repeat=await send('typed',[a,b])
 assert.equal(repeat.edits.length,1)
 assert.ok(repeat.edits[0].text.includes('[shadow:repeat:'))
 assert.equal(await p.raw('typed','r2'),file)
 const delta=await send('typed',[a,b,c])
 assert.deepEqual(delta.edits[0],repeat.edits[0])
 assert.match(delta.edits[1].text,/确认更新标志-916/)
 assert.match(delta.edits[1].text,/\[shadow:overlap:/)
 const stored=v.list('typed').find(r=>r.callId==='r3')
 assert.ok(stored)
 assert.equal(await p.raw('typed',stored.ref),c.text)
 const oldId=stored.ref
 const lines=v.tool('typed',{action:'read',target:oldId+'#L48-L53'})
 assert.ok(lines.text.includes('第 51 行 确认更新标志-916'))
 assert.equal(v.tool('typed',{action:'read',target:oldId}).text.split('\n').map(s=>s.replace(/^L\d+  /,'')).join('\n'),c.text)
 assert.throws(()=>v.tool('other',{action:'read',target:oldId}),/未找到/)
 assert.ok(v.tool('typed',{action:'help'}).read.includes('nextColumn'))
 const decreased=Buffer.byteLength(b.text+c.text)-Buffer.byteLength(delta.edits.map(x=>x.text).join(''))
 console.log('逐字重复和局部重叠',Buffer.byteLength(file),Buffer.byteLength(repeat.edits[0].text),Buffer.byteLength(c.text),Buffer.byteLength(delta.edits[1].text),'合计缩短字节',decreased)
 await p.close()
 assert.deepEqual((await send('typed',[a,b,c],[])).edits,delta.edits)
 assert.equal((await send('other',[b])).edits.length,0)
 assert.ok((await send('typed',[a,b,{...c,text:'替换为独立文件的内容，重复编号也必须重新验证'.repeat(65)}])).edits.every(x=>x.id!=='r3'))
 const altered={...c,text:'当前文件新开头\n'+file.split('\n').slice(12).join('\n')+'\n追加行：11933',id:'r4'}
 const x=await send('overlap-1',[a,altered])
 assert.ok(x.edits[0].text.includes('当前文件新开头')&&x.edits[0].text.includes('追加行：11933'))
 v.configure({deduplicate:false})
 assert.equal((await send('typed',[a,b,c],[])).edits.length,0)
 v.configure({deduplicate:true})
 v.action({id:'typed',kind:'pause'})
 assert.deepEqual(await send('typed',[a,b,c],[]),{})
 v.action({id:'typed',kind:'resume'})
 assert.deepEqual((await send('typed',[a,b,c],[])).edits,delta.edits)
 console.log('恢复、跨线程隔离、编号复用、停用、局部修改和精确原文回读检查通过')
 const bad=['Script running with cell ID 4','Script failed','Exit code: 1','Traceback (most recent call last):','Command failed','{"exit_code":11}','等待审批\n权限请求','Process running with session ID 123']
 for(const [i,s] of bad.entries()){
   const body=s+'\n'+file
   const sample=[row('x',body),row('y',body,2)]
   assert.equal((await send('bad-'+i,sample)).edits.length,0,'状态行需要保护：'+s)
 }
 for(const name of ['apply_patch','live_compact_context','request_permissions','untrusted_input','request_user_input','request_approval']){
  assert.equal((await send('locked-'+name,[a,{...b,name}])).edits?.length||0,0)
 }
 assert.equal((await send('error',[a,{...b,failed:true}])).edits.length,0)
 assert.equal((await send('dynamic',[a,{...b,name:'exec',read:false}])).edits.length,0)
 assert.equal((await send('tiny',[row('i','a'.repeat(100)),row('j','a'.repeat(100),2)])).edits.length,0)
 const testLog='building...\nsrc/ok.c:33: warning: debug\nerror[E0101]: broken\n  --> main.rs:81:4\nfatal: abort\nwarning: exit\n'+'111 status\n'.repeat(19000)
 const d=(await send('diagnose',[row('result',testLog)])).edits[0].text
 assert.ok(d.includes('L3')&&d.includes('main.rs:81:4')&&d.includes('fatal: abort')&&d.includes('warning: debug'))
 v.configure({mode:'classic',minTokens:1000})
 const target=row('data','x'.repeat(41000),1,{prefix:1000})
 for(const total of [500000,12000]){
   const result=await send('prefix-'+total,[target],[],{total,group:2,round:5,provider:'openai',host:'api.openai.com'})
   assert.equal(result.edits.length,total===500000?0:1,'前缀重写收益门限异常')
 }
 v.configure({mode:'hybrid',minTokens:20000})
 console.log('失败、敏感交互、未判定为读取的工具、编译诊断和前缀保护检查通过')
 const one=q('x',[wire(a)],{wire:2}),partial={...one,rows:[wire(a,false)]}
 await p.request(one)
 assert.deepEqual(v.status('x').last.wire,{loaded:Buffer.byteLength(file),reused:0,total:Buffer.byteLength(file)})
 await p.request(partial)
 assert.ok(v.status('x').last.wire.reused>0)
 assert.deepEqual(await p.request({...partial,thread:'y'}),{need:[0]})
 assert.deepEqual(await p.request({...one,rows:[wire({...a,text:file+'变更'},false)]}),{need:[0]})
 v.configure({lazyInputs:false})
 assert.deepEqual(await p.request(partial),{need:[0]})
 v.configure({lazyInputs:true})
 assert.deepEqual(await p.request({...one,rows:[{...wire(a),bytes:1}]}),{})
 // 缓存总量超过 32 MiB 后淘汰最早的旧项。
 await p.request(one)
 const large='测试'.repeat(1900000)
 for(let i=0;i<3;i++){
   const big=wire(row('big-'+i,large,1,{failed:true}))
   assert.deepEqual((await p.request({...one,thread:'evict-'+i,rows:[big]})).edits,[])
 }
 assert.deepEqual(await p.request(partial),{need:[0]})
 const set=q('wire',[wire(a),wire(b)],{wire:2})
 const miss=await p.request({...set,rows:[wire(a,false),wire(b)]})
 assert.deepEqual(miss,{need:[0]})
 assert.equal(v.list('wire').length,0)
 await send('wire',set.rows,[b],{wire:2})
 const warm=await p.request({...set,rows:[wire(a,false),wire(b)]})
 assert.equal(warm.edits.length,1)
 assert.equal(v.status('wire').last.wire.reused,Buffer.byteLength(file))
 console.log('按需传输、摘要变化、跨线程、关闭、淘汰和部分请求无写入通过')
 const item=v.query(sql=>sql.prepare("SELECT * FROM archive WHERE thread='typed' AND callId='r2'").get())
 const damaged=Buffer.from(item.payload);damaged[14]^=1
 const replace=data=>v.query(sql=>sql.prepare('UPDATE archive SET payload=? WHERE thread=? AND ref=?').run(data,'typed',item.ref))
 replace(damaged)
 assert.deepEqual(await send('typed',[a,b],[]),{})
 assert.throws(()=>v.tool('typed',{action:'read',target:item.ref}))
 replace(item.payload)
 assert.equal(await v.raw('typed','r2'),file)
 console.log('损坏数据不返回缩写，恢复后原文一致')
 const agg=v.query(sql=>sql.prepare('SELECT SUM(projections) n,SUM(reused) reused FROM local_usage_v1').get())
 assert.ok(agg.n>2&&agg.reused>0)
 console.log('上下文专项验证全部通过')
}
go().catch(e=>{console.error('校验失败',e.message.slice(0,220),e.stack.split('\n').slice(1,4));process.exitCode=1}).finally(()=>p.close())
