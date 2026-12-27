'use strict'
// 通过实际引擎验证文件证据；直接驱动受限归档进程复核持久化、加密、分页和会话隔离。
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const {play,output}=require('./read-wire-kit.cjs')
const {Lab,unpack,sha}=require('./rust-archive-kit.cjs')
const variant=process.argv.includes('--custom')?'custom':'official',code=process.argv.includes('--code')
const send=args=>code?{exec:'text(await tools.live_compact_context('+JSON.stringify(args)+'))'}:{name:'live_compact_context',args}
const read=p=>{
  const text=output(p).trim().replace(/^Script completed\r?\nWall time [0-9.]+ seconds\r?\nOutput:\r?\n\s*/,'')
  const pos=text.indexOf('\n{')
  assert.ok(pos>=0,text.slice(0,166))
  assert.ok(!text.includes('fileProof'),'客户端不得看到校验值')
  return JSON.parse(text.slice(pos+1))
}
async function wire(){
  let target,source
  const note={action:'remember',category:'decision',summary:'固定输入的边界条件单独核验',path:'证据.md'}
  const d=await play({variant,prepare(d){source=path.join(d.cwd,note.path);fs.writeFileSync(source,'初始材料 A')}},(p,n)=>{
    if(n===1){
      const initial=JSON.stringify([p.tools,p.input])
      assert.ok(initial.includes('remember')&&initial.includes('notes')&&initial.includes('live_compact_context'))
      return send(note)
    }
    if(n===2){target=read(p).id;assert.match(target,/^memo:[a-f0-9]{32}$/);return send(note)}
    if(n===3){assert.equal(read(p).duplicate,true);return send({action:'notes',query:'固定输入 边界条件'})}
    if(n===4){
      const v=read(p)
      assert.equal(v.total,1)
      assert.equal(v.items[0].summary,note.summary)
      assert.equal(v.items[0].needsReview,false)
      assert.equal(v.items[0].evidenceState,'与记录时相同')
      fs.writeFileSync(source,'初始材料 B')
      return send({action:'notes',target})
    }
    if(n===5){
      const item=read(p).items[0]
      assert.equal(item.needsReview,true);assert.ok(item.evidenceState.includes('已变'))
      return send({...note,target,summary:'二次核验后的新决定'})
    }
    if(n===6){
      const v=read(p);assert.equal(v.replaces,target);assert.notEqual(v.id,target)
      target=v.id;fs.renameSync(source,source+'.old')
      return send({action:'notes',target})
    }
    if(n===7){
      const v=read(p).items[0];assert.equal(v.needsReview,true);assert.ok(v.evidenceState.includes('未验证'))
      return send({...note,path:'../home/config.toml'})
    }
    if(n===8){assert.ok(!output(p).includes('memo:'));return send({action:'retire',target})}
    if(n===9){assert.equal(read(p).retired,target);return send({action:'notes'})}
    assert.equal(n,10);assert.equal(read(p).total,0)
  })
  assert.equal(d.received,10)
  if(!code)await play({variant,prefs:{taskMemory:false}},(p,n)=>{
    if(n===1){
      const initial=JSON.stringify([p.input,p.tools])
      assert.ok(initial.includes('live_compact_context')&&!initial.includes('"remember"'),'停用后不应声明任务记忆动作')
      return send({action:'remember',category:'goal',summary:'禁用不应写入'})
    }
    assert.ok(output(p).includes('关闭'))
  })
  console.log('任务记忆证据链通过',JSON.stringify({variant,code,requests:d.received}))
}
async function archive(){
  const a=new Lab('task-cards')
  const text='隔离卡片长词匹配_ONLY_LOCAL_CARD_31415'
  const act=(args,thread='sample')=>a.request({type:'archive',thread,arguments:args})
  const notes=(q={})=>act({action:'notes',...q}).then(unpack)
  const save=(category,summary,rest={})=>act({action:'remember',category,summary,...rest}).then(unpack)
  try{
    a.configure({mode:'hybrid',taskMemory:true})
    const first=await save('goal',text)
    for(const k of ['constraint','todo','failure','decision','result'])await save(k,'本地条件 '+k)
    assert.equal((await notes({limit:2})).nextOffset,3)
    assert.deepEqual(new Set((await notes({limit:2})).items.map(c=>c.category)),new Set(['goal','constraint']))
    assert.equal((await notes({limit:10,offset:3})).items.length,4)
    assert.equal((await notes({query:'隔离'})).total,1)
    assert.equal((await notes({query:'本地条件 RESult'})).total,1)
    assert.equal((await notes({query:'本地条件 " OR *'})).total,0)
    assert.equal((await notes({query:'本地条件',category:'failure'})).total,1)
    assert.equal(unpack(await act({action:'notes'},'separate')).total,0)
    for(const action of ['notes','retire'])assert.equal((await act({action,target:first.id},'separate')).success,false)
    for(const payload of [{ids:['missing']},{summary:'a'.repeat(1001)},{path:'../../other'},{category:'system'},{target:'wrong'}]){
      assert.equal((await act({action:'remember',category:'result',summary:'无效条目',...payload})).success,false)
    }
    await a.close()
    for(const f of fs.readdirSync(a.home).filter(f=>f.startsWith('history.sqlite'))){
      assert.ok(!fs.readFileSync(path.join(a.home,f)).includes(Buffer.from(text)),'加密归档出现明文')
    }
    assert.equal((await notes({target:first.id})).items[0].summary,text)
    const changed=await save('goal','修订后的目标',{target:first.id})
    assert.equal(changed.replaces,first.id)
    assert.equal((await act({action:'notes',target:first.id})).success,false)
    const conflicting=await act({action:'remember',category:'todo',summary:'本地条件 todo',target:changed.id})
    assert.equal(conflicting.success,false)
    assert.equal((await notes()).total,6)
    assert.equal(unpack(await act({action:'retire',target:changed.id})).retired,changed.id)
    await a.close()
    a.configure({taskMemory:false})
    assert.equal((await act({action:'notes'})).success,false)
    await a.close()
    a.configure({taskMemory:true})
    assert.equal((await notes()).total,5)
    const raw=Array.from({length:460},(_,i)=>'复核证据 '+i+'：本机样本，含中间位置标记。').join('\n')
    const row={name:'read_file',signature:sha(raw).slice(0,32),source:sha('original').slice(0,32),prefix:35000,id:'original',index:0,group:1,round:1,read:true,text:raw,bytes:Buffer.byteLength(raw)}
    await a.request({type:'capture',thread:'sample',rows:[row]})
    const projection=await a.request({type:'project',wire:2,budget:{v:1,anchor:null},thread:'sample',rows:[row],turn:'t1',group:1,round:1,total:42000,window:130000})
    assert.ok(projection.edits?.length,JSON.stringify(projection).slice(0,200))
    const evidence=await save('result','本机参考',{ids:['original#L125-L130']})
    assert.deepEqual((await notes({target:evidence.id})).items[0].ids,['original#L125-L130'])
    assert.equal((await act({action:'remember',category:'result',summary:'越界',ids:['original']},'separate')).success,false)
    assert.equal(unpack(await act({action:'retire',target:evidence.id})).retired,evidence.id)
    assert.equal(await a.raw('sample','original'),raw)
    const rows=await notes({limit:10})
    a.query(db=>db.prepare('UPDATE task_cards SET body=? WHERE id=?').run(Buffer.from('无效数据'),rows.items[0].id))
    assert.equal((await act({action:'notes'})).success,false,'损坏的记忆不得返回')
    console.log('任务卡归档、加密、精确引用、检索、跨线程隔离和事务测试通过')
  }finally{await a.close()}
}
wire().then(()=>variant==='official'&&!code?archive():null).catch(e=>{console.error('任务记忆测试失败',e.message.slice(0,275),e.stack.split('\n').filter(l=>l.includes('task-memory')).join('\n').slice(0,330));process.exitCode=1})
