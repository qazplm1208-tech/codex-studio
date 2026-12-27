'use strict'
// 只有合成工具输出。可指定一份原始 c8 载荷复跑相同输入；字节数不等同于 Token 或账单。
const assert=require('node:assert/strict')
const {Lab,root,sha}=require('./rust-archive-kit.cjs')
const row=(id,text,index=0,extra={})=>({
 id,index,text,bytes:Buffer.byteLength(text),name:'exec_command',read:true,failed:false,
 group:1,round:index+1,signature:sha(text).slice(0,32),source:sha(id).slice(0,32),prefix:113000,...extra
})
const query=(thread,rows,extra={})=>({
 type:'project',wire:2,budget:{v:1,anchor:null},thread,rows,round:rows.length,group:1,
 turn:'first',window:700000,total:124000,model:'gpt-6.3-astra',provider:'openai',...extra
})
const anchor=(p,n,raw=124000)=>({v:1,anchor:{rows:n,raw,input:raw,seal:p.receipt.seal,at:Date.now()}})
const cap=(p,thread,rows,agent=false)=>p.request({thread,agent,type:'capture',rows})
const plain=Array.from({length:370},(_,i)=>'row '+i+' — synthetic text for an unchanged result, item '+i+' in the selected part of the file.').join('\n')
const pathA=String.raw`D:\offline\workspace\src\components\library\motion\transcript\local-file-index.rs`
const paths=Array.from({length:232},(_,i)=>pathA+':'+(i+11)+':let item = value('+(i+101)+');').join('\n')
const unit='[读取进度] 已接收一组记录，等待下一次本机确认。🐈\n'
const runs=unit.repeat(112)+'WARNING: 锚点 317 必须保留。\n'+unit.repeat(106)+'完成。\n'
const header='Wall time: 0.47 seconds\nProcess exited with code 0\nOutput:\n'
const common=Array.from({length:495},(_,i)=>i===294?'error[E2341]: 原文诊断位置':('第'+(i+1)+'行，本地查询的测试数据 '+(8001+i))).join('\n')
const first=header+common
const again=header.replace('0.47','0.25')+common.replace('第366行','本次新增功能点 第366行')
const full=e=>typeof e?.text==='string'?Buffer.byteLength(e.text):0
const single=(rows,i,data)=>rows.edits?.find(x=>x.index===i)?.text||data
// 固定 c11 策略验证相同行、重复进度与旧阈值。c12 新策略另测首次发送与高压前缀。
const base={earlyPreview:false,mode:'hybrid',ingressMinTokens:0,dynamicBudget:true,protectPrefix:true,deduplicate:true,midTurn:false}

async function prefix(p,id,options={}){
  const {window=700000,force=false}=options
  const old=[row('basis',plain),...Array.from({length:3},(_,j)=>row('r'+j,'后段短文本'.repeat(28),j+1,{prefix:122500+100*j}))]
  const seed=query(id,old,{window})
  const a=await p.request(seed)
  assert.equal(a.edits.length,0)
  if(force)p.action({id,kind:'compact'})
  const b=await p.request({...seed,turn:'later',group:2,total:124220,budget:anchor(a,old.length)})
  const diff=b.edits.filter(e=>e.text!==old[e.index].text)
  return {rewritten:diff.length,protected:b.receipt.protected||0,anchored:b.receipt.anchored}
}
async function workload(p,current){
  p.configure(base)
  const cases=[]
  for(const [label,text,prior] of [
    ['相同路径',header+paths],['重复进度',header+runs],['带诊断的重叠片段',again,first],['普通代码',plain]
  ]){
    const thread='case_'+cases.length
    const rows=[]
    if(prior)rows.push(row('before',prior))
    const initial=prior?await p.request(query(thread,rows)):null
    const cur=row('fresh',text,rows.length)
    rows.push(cur)
    await cap(p,thread,[cur])
    const resp=await p.request(query(thread,rows,prior?{total:130000,budget:anchor(initial,1)}:{}))
    const visible=single(resp,cur.index,text)
    const next=await p.request(query(thread,rows))
    assert.deepEqual(next.edits,resp.edits,'相同输入再次投影必须稳定')
    if(visible!==text)assert.equal(await p.raw(thread,cur.id),text)
    if(current){
      if(label==='普通代码')assert.equal(visible,text,'不得以截断普通代码换指标')
      else{
        assert.ok(visible.includes('[shadow:overlap:'),label+' 应可定位')
        assert.ok(visible.startsWith(text.slice(0,text.indexOf('Output:\n')+8)),label+' 未在行首保留原回执：'+visible.slice(0,90))
        assert.ok(Buffer.byteLength(visible)<cur.bytes*0.8,label+' 未得到有效缩写')
      }
      if(label==='相同路径'){
        assert.ok(visible.includes('@p1='+pathA))
        for(const line of paths.split('\n'))assert.ok(visible.includes(line.replace(pathA,'@p1')))
      }
      if(label==='重复进度')assert.ok(visible.includes(unit+'WARNING: 锚点 317 必须保留。\n'+unit))
      if(prior){
        assert.ok(visible.includes('error[E2341]: 原文诊断位置')&&visible.includes('本次新增功能点'))
        assert.ok(visible.includes('第294行')&&visible.includes('第296行'))
        assert.equal(resp.receipt.savedBytes,cur.bytes-Buffer.byteLength(visible))
        assert.equal(next.receipt.savedBytes,0,'回放时不得把原有节约重复计入')
      }
    }
    cases.push({label,before:cur.bytes,after:Buffer.byteLength(visible)})
  }
  return {cases,guard:await prefix(p,'low')}
}

async function isolate(p){
  p.configure({...base,cacheFirst:true,subagentTools:true})
  const id='worker'
  const inherited=row('parent',plain,0,{group:0})
  const a=row('own1',plain,1)
  // 故意省去继承条目的正文。引擎不应收到索取父线程原文的补发请求。
  const sparse={...inherited,text:undefined}
  await cap(p,id,[a],true)
  const r1=await p.request(query(id,[sparse,a],{agent:true}))
  assert.equal(r1.need,undefined)
  assert.deepEqual(r1.edits,[],'不得拿继承材料作为去重基线')
  const b=row('own2',plain,2)
  await cap(p,id,[b],true)
  const r2=await p.request(query(id,[sparse,a,b],{agent:true,budget:anchor(r1,2),total:133000}))
  assert.deepEqual(r2.edits.map(v=>v.id),[b.id])
  assert.ok(r2.edits[0].text.includes('[shadow:repeat:'))
  assert.equal(r2.receipt.savedBytes,b.bytes-full(r2.edits[0]))
  assert.equal(await p.raw(id,b.id),plain)
  assert.equal(p.list(id).some(r=>r.callId===inherited.id),false)
  const denied=await p.request({type:'archive',thread:'other',arguments:{action:'read',target:b.id}})
  assert.equal(denied.success,false)
  await p.close()
  const reopen=await p.request(query(id,[sparse,a,b],{agent:true}))
  assert.deepEqual(reopen.edits,r2.edits)
  p.configure({subagentTools:false})
  assert.deepEqual(await p.request(query(id,[sparse,a,b],{agent:true})),{})
  p.configure({subagentTools:true})
  for(const [label,name,text,mods] of [
    ['failed','exec_command',runs,{failed:true}],
    ['untrusted','apply_patch',paths,{}],
    ['permission','exec_command','权限确认\n'+paths,{}],
    ['running','exec_command','Process running with session 42\n'+runs,{}],
    ['nonzero','exec_command','Process exited with code 9\n'+runs,{}],
    ['write','exec_command',paths,{read:false,failed:true}],
    ['native','studio_read',runs,{}]
  ]){
    const thread='deny_'+label
    const item=row('case',text,0,{name,...mods})
    await cap(p,thread,[item])
    const res=await p.request(query(thread,[item]))
    assert.equal(res.edits?.length||0,0,label+' 不得改写')
  }
}

async function recall(p){
  const id='batch'
  const long='🍎归档🌕'.repeat(1650)
  const raw=paths+'\n'+long+'回读锚点\n结束。'
  const rows=[row('a',raw),row('b',runs,1)]
  await cap(p,id,rows)
  const draw=await p.request(query(id,rows))
  assert.equal(draw.edits.length,2)
  const ids=['a#L1-L2','a#L40-L43','b#L113','a#L233']
  const read=args=>p.tool(id,{action:'read',...args})
  const batch=read({ids}).items
  assert.equal(batch.length,4)
  for(const [i,target] of ids.slice(0,3).entries())assert.deepEqual(batch[i],read({target}))
  assert.ok(batch[2].text.includes('锚点 317'))
  const part=batch[3]
  const tail=read({target:part.ref,offset:part.nextOffset,column:part.nextColumn,limit:1})
  assert.equal(part.text.slice(6)+tail.text.slice(6),long+'回读锚点')
  assert.ok(batch.reduce((v,x)=>v+x.text.length,0)<=12000)
  const found=p.tool(id,{action:'find',target:'a#L233',query:'回读锚点',limit:1}).matches[0]
  assert.equal(found.matchColumn,long.length+1)
  assert.equal(found.line,233)
  assert.ok(found.text.endsWith('回读锚点'))
  assert.deepEqual(p.tool(id,{action:'find',target:'a#L2-L3',query:'回读锚点'}).matches,[])
  assert.equal(read({target:'[shadow:'+part.ref+']#L234'}).text,'L234  结束。')
  for(const args of [{ids:['a','own2']},{ids:['a','bad#L8-L3']},{ids:[]},{ids:Array(7).fill('a')},{ids,target:'a'},{ids:['a','b#Lx']}]){
    const result=await p.request({type:'archive',thread:id,arguments:{action:'read',...args}})
    assert.equal(result.success,false)
    assert.ok(!result.archive.includes('local-file-index'),'局部失败不能泄漏其他项')
  }
}
async function joined(p){
  p.configure({...base,subagentTools:true})
  const thread='joined',a=row('a',plain,0,{inline:true}),b=row('b',plain,1,{inline:true})
  const old=await p.request(query(thread,[a],{agent:true}))
  assert.equal(old.receipt.joinedBytes,a.bytes)
  const quiet={...a,inline:undefined,text:undefined}
  const next=await p.request(query(thread,[quiet,b],{agent:true,budget:anchor(old,1),total:134000}))
  assert.equal(next.receipt.joinedBytes,b.bytes)
  assert.deepEqual(next.edits.map(x=>x.id),['b'])
  assert.equal(await p.raw(thread,b.id),plain)
  for(const [n,mods] of [
    ['missing',{text:undefined}],['badsize',{bytes:5000}],['huge',{text:plain.repeat(3),bytes:a.bytes*3}]
  ]){
    const orig=await p.request(query('bad_'+n,[{...a,...mods}]))
    assert.equal(orig.edits,undefined,'无效的同传标记不可当作真实工具结果')
  }
}
async function main(){
  const p=new Lab('economy',root)
  try{
    const next=await workload(p,true)
    assert.ok(next.guard.anchored&&next.guard.protected>0&&!next.guard.rewritten)
    const busy=await prefix(p,'high',{window:148000})
    assert.ok(busy.rewritten>0,'压力较高时仍需允许有收益的整理')
    assert.ok((await prefix(p,'force',{force:true})).rewritten>0)
    p.configure({cacheFirst:false})
    assert.ok((await prefix(p,'compat')).rewritten>0)
    p.configure({...base,cacheFirst:true,earlyPreview:true})
const high=await prefix(p,'protected_at_pressure',{window:148000})
assert.ok(high.anchored&&high.protected>0&&!high.rewritten,'高压时不得重写已发热前缀')
assert.ok((await prefix(p,'manual',{force:true})).rewritten>0,'显式手动整理仍需生效')
await isolate(p)
    await joined(p)
    await recall(p)
    const report={next}
    if(process.env.STUDIO_C8_ROOT){
      const previous=new Lab('economy-old',process.env.STUDIO_C8_ROOT)
      try{
        report.previous=await workload(previous,false)
        assert.ok(report.previous.guard.rewritten>0,'对照版本未触发旧段改写')
      }finally{await previous.close()}
    }
    console.log('归档与前缀对照（UTF-8 字节）',JSON.stringify(report))
  }finally{await p.close()}
}
main().catch(e=>{console.error('节约与回读验证失败：',e.message.slice(0,170),e.stack.split('\n').filter(s=>s.includes('economy.cjs')).join('\n').slice(0,420));process.exitCode=1})
