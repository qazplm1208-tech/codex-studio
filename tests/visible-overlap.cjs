'use strict'
// 用真实常驻归档进程依次翻页。每页一半相同，上一页的前半可能已经缩写；只能引用仍可见的原文。
const assert=require('node:assert/strict')
const {Lab,sha}=require('./rust-archive-kit.cjs')
const source=Array.from({length:1200},(_,i)=>
  '区段 '+i+' | level '+(i*109)+' | 真实数字 '+i+'.0100 | record-'+(i*29)+' | 中文与星球🪐 ABCDEFGHIJKLMNOPQRSTUVWXYZ')
source[120]='warning: 在重叠区出现的警告 0.1700 ms'
const lines=(i,dist)=>source.slice(i*dist,i*dist+96).join('\n')
function row(text,index){
  return {id:'page_'+index,index,group:1,round:index+1,name:'read_file',read:true,verified:true,
    prefix:18000+index*2200,signature:sha(text).slice(0,32),source:sha('offset_'+index).slice(0,32),
    bytes:Buffer.byteLength(text),text}
}
function unnumber(text){
  return text.split('\n').map(x=>{assert.match(x,/^L\d+  /);return x.replace(/^L\d+  /,'')})
}
async function trial(on,dist,count){
  const thread='paged',turn='read_chapters'
  const p=new Lab('visible-overlap')
  const rows=[],seen=[]
  let sent=0,rawBytes=0,archives=0,reads=0,checks=0,links=0,elapsed=0
  const settings={mode:'hybrid',deduplicate:true,incrementalDiff:false,midTurn:false,earlyPreview:false}
  const configure=v=>p.configure({...settings,studioRevisions:{B24:v}})
  const run=async fresh=>{
    const batch=rows.map((r,i)=>({...r,inline:fresh&&i===rows.length-1}))
    const q={type:'project',thread,turn,wire:2,group:1,round:rows.length,window:256000,model:'synthetic',
      total:18000+rows.length*2500,budget:{v:1,anchor:null},rows:batch}
    const then=performance.now()
    const result=await p.request(q)
    elapsed+=performance.now()-then
    assert.ok(Array.isArray(result.edits),'归档响应缺少投影')
    const display=rows.map(x=>x.text)
    for(const item of result.edits){
      assert.equal(rows[item.index].id,item.id)
      display[item.index]=item.text
    }
    for(let i=0;i<seen.length;i++){
      assert.equal(display[i],seen[i],'先前已经送出的结果发生变化')
      checks++
    }
    return display.at(-1)
  }
  try{
    configure(on)
    for(let i=0;i<9;i++){
      let raw=lines(i,dist)
      if(i===4)raw=raw.replace('区段 205 |','必须出现的新值 🧪 |')
      rows.push(row(raw,i))
      const view=await run(true)
      rawBytes+=Buffer.byteLength(raw)
      sent+=Buffer.byteLength(view)
      if(raw!==view){
        archives++
        assert.ok(view.includes('[shadow:overlap:'),'缩写缺少本次完整原件')
        assert.equal(await p.raw(thread,'page_'+i),raw)
        reads++
        const rebuilt=[]
        for(const line of view.split('\n').slice(1)){
          const plain=/^\[L(\d+)–L(\d+) = page_(\d+):L(\d+)–L(\d+)\]$/.exec(line)
          const prior=/^\[L(\d+)–L(\d+) = (overlap:[a-f0-9]+)#L(\d+)-L(\d+)\]$/.exec(line)
          const part=prior||plain
          if(!part){rebuilt.push(line);continue}
          assert.equal(+part[1],rebuilt.length+1)
          const idx=prior?seen.findIndex(t=>t.includes('[shadow:'+prior[3]+']')):+plain[3]
          assert.ok(idx>=0&&idx<i,'只能引用当前线程的历史结果')
          const data=rows[idx].text.split('\n').slice(+part[4]-1,+part[5])
          assert.ok(seen[idx].includes(data.join('\n')),'被上一轮隐藏的片段不得作为可见来源')
          assert.equal(data.length,+part[2]- +part[1]+1)
          if(prior){
            const target=prior[3]+'#L'+prior[4]+'-L'+prior[5]
            const result=await p.request({type:'read',thread,target,limit:200})
            assert.deepEqual(unnumber(result.text),data,'按引用的历史行号不能正确回读')
            const other=await p.request({type:'read',thread:'another',target})
            assert.equal(other.text,undefined,'引用不得跨线程泄露原文')
            links++
          }
          rebuilt.push(...data)
        }
        assert.equal(rebuilt.join('\n'),raw,'展开标记后必须逐字一致')
      }
      if(i===2&&dist===48)for(const k of [119,120,121])assert.ok(view.includes(source[k]),'诊断和相邻行不应缩写')
      if(i===4&&dist===48)assert.ok(view.includes('必须出现的新值 🧪'))
      seen.push(view)
    }
    configure(false)
    await p.close()
    await run(false)
    const stored=p.query(db=>db.prepare('SELECT COALESCE(SUM(length(payload)),0) AS bytes FROM archive WHERE thread=?').get(thread).bytes)
    return {rawBytes,sent,archives,reads,links,checks,stored,ms:+elapsed.toFixed(2),
      ...(count?{o200k:seen.reduce((n,text)=>n+count(text),0)}:{})}
  }finally{await p.dispose()}
}
async function main(){
  const off=await trial(false,48),on=await trial(true,48)
  const fresh=await trial(true,96)
  console.log('B24 连续翻页送出字节',JSON.stringify({off,on,fresh}))
  assert.equal(fresh.sent,fresh.rawBytes,'不重叠的翻页不该缩写')
  assert.equal(fresh.stored,0,'全新结果不应多写一份原件')
  assert.equal(off.links,0)
  assert.ok(on.links>=4,'至少四次实际利用了仍可见的历史尾段')
  assert.equal(on.reads,on.archives)
  assert.ok(on.sent<off.sent*.9,'九页结果相比旧方案应再减少一成以上')
}
module.exports={trial}
if(require.main===module)main().catch(e=>{console.error(e.stack?.slice(0,1300));process.exitCode=1})
