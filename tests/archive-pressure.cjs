'use strict'
// 真实归档进程在 16 MiB 配额内依次接收三份长读取；只用合成数据，不改 SQLite 的计量列。
const assert=require('node:assert/strict')
const {Lab,sha}=require('./rust-archive-kit.cjs')
const cap=16*1024*1024
const fixture=(i,n)=>Array.from({length:n},(_,k)=>
  'row '+k+' | batch '+i+' | local sample '+(k*11)+' | 区段精度 0.000100 | ABCDEFGHIJKLMNOPQRSTUVWXYZ').join('\n')
const docs=[fixture(0,885),fixture(1,327),fixture(2,244)]
const rows=docs.map((text,index)=>({text,index,id:'sample_file_'+index,name:'read_file',group:1,
  round:1,read:true,verified:true,bytes:Buffer.byteLength(text),source:sha('source_'+index).slice(0,32),
  prefix:18000+index*21000,signature:sha(text).slice(0,32)}))
const room=rows[1].bytes+rows[2].bytes
const msg={type:'project',wire:2,group:1,round:1,window:256000,model:'synthetic',total:131000,
  budget:{v:1,anchor:null},turn:'capacity_turn',rows}
const bytes=list=>list.reduce((s,t)=>s+Buffer.byteLength(t),0)

async function main(){
  const p=new Lab('capacity')
  const options={mode:'hybrid',deduplicate:false,earlyPreview:true,midTurn:false,maxMB:16}
  const configure=value=>p.configure({...options,studioRevisions:{B23:value}})
  async function project(thread) {
    await p.request({type:'capture',thread,turn:msg.turn,rows})
    const result=await p.request({...msg,thread})
    assert.ok(Array.isArray(result.edits),'本机进程未接受合成长读取')
    const visible=docs.slice()
    for(const e of result.edits){
      assert.equal(e.id,rows[e.index].id)
      assert.ok(e.text.includes('[shadow:ingress:'),'结果须有本次原件指针')
      visible[e.index]=e.text
    }
    return {result,bytes:bytes(visible)}
  }
  try{
    configure(false)
    const full=await project('ample')
    assert.deepEqual(full.result.edits.map(x=>x.index),[0,1,2],'空间够用时应处理整批')
    const used=p.status('ample').stats.allBytes
    const length=cap-used-room
    const text='容量测试'.repeat(Math.floor(length/12))+'x'.repeat(length%12)
    const seed=await p.request({type:'project',thread:'prior',turn:'old',model:'synthetic',
      window:828400,group:1,round:1,total:760000,rows:[
        {index:0,id:'prior_item',group:1,round:1,name:'shell',prefix:16000,text}]})
    assert.equal(seed.edits?.length,1,'填充记录应正常加密入库')
    const remaining=()=>cap-p.status('ample').stats.allBytes
    assert.equal(remaining(),room)
    const old=await project('previous')
    assert.deepEqual(old.result.edits,[])
    assert.equal(remaining(),room)
    assert.deepEqual(p.list('previous'),[])
    assert.match(p.status('previous').last.reason,/上限/)
    configure(true)
    const next=await project('limited')
    assert.deepEqual(next.result.edits.map(e=>e.index),[1,2],'不可容纳的第一项不应拖累另外两项')
    assert.ok(next.bytes<old.bytes-room/2,'应保留可回读的有效节省')
    assert.equal(remaining(),0,'恰好容纳的情况不得越过上限或浪费名额')
    assert.equal(p.list('limited').length,2)
    const nextStatus=p.status('limited').last
    assert.match(nextStatus.reason,/部分|余量|不足|上限/,'不得把未全部归档的批次记成整批成功')
    for(const i of [1,2])assert.equal(await p.raw('limited',rows[i].id),docs[i])
    assert.equal(await p.raw('ample',rows[0].id),docs[0])
    assert.equal((await project('full')).result.edits.length,0)
    assert.equal(remaining(),0)
    // 热关闭和重开后不撤掉旧结果，否则会破坏已发送的缓存前缀。
    configure(false)
    await p.close()
    const repeat=await p.request({...msg,thread:'limited'})
    assert.deepEqual(repeat.edits,next.result.edits)
    assert.equal(remaining(),0)
    assert.equal(await p.raw('limited',rows[2].id),docs[2])
    assert.equal(p.list('prior').length,1)
    console.log('B23 归档余量实测',JSON.stringify({limit:cap,remaining:room,inputs:rows.map(r=>r.bytes),
      offBytes:old.bytes,onBytes:next.bytes,savedBytes:old.bytes-next.bytes,kept:next.result.edits.length,
      exactReads:4,fullBytes:full.bytes}))
  } finally {await p.dispose()}
}
main().catch(e=>{console.error(e.stack?.slice(0,1300));process.exitCode=1})
