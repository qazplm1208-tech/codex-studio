'use strict'
// 本机回环对照：相同源码，相同阅读顺序与页长，逐条展开并对照真实服务保存的完整原件。
// 报表只包括统计量，不含源码、工具消息或本机路径。参考分词器由调用者在进程内传入。
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path')
const {play,output}=require('./read-wire-kit.cjs')
const {sha}=require('./rust-archive-kit.cjs')
const sources=['desktop-rs/src/app.rs','desktop-rs/src/view.rs','studio-rs/src/history.rs','studio-rs/src/performance.rs',
  'desktop-rs/src/panels.rs','studio-rs/src/monitor.rs','archive-rs/src/evidence.rs','release-rs/src/lib.rs',
  'setup-rs/src/official.rs','setup-rs/src/process.rs','studio-rs/src/routes.rs','setup-rs/src/install.rs']
const base=path.resolve(__dirname,'../crates'),size=80,pages=8
const src=sources.map(name=>{
 const file=path.resolve(base,name)
 assert.ok(file.startsWith(base+path.sep)&&path.relative(file,fs.realpathSync.native(file))==='')
 const lines=fs.readFileSync(file,'utf8').replaceAll('\r\n','\n').split('\n')
 assert.ok(lines.length>=size*pages,'固定样本不足 640 行')
 return lines.slice(0,size*pages)
})
const ref=/^\[L(\d+)-L(\d+) = 调用 ([\w.:@-]+) 同号原行；传 known:\[\] 可重发本页\]$/
const file=i=>'source-'+i+'.rs'
const visible=page=>output({input:[page]}).replace(/^Script completed\r?\nWall time [0-9.]+ seconds\r?\nOutput:\r?\n\s*/,'')
const toolit=e=>['function_call_output','custom_tool_call_output'].includes(e.type)
const row=(index,lo)=>src[index].slice(lo,lo+size).map((line,i)=>(lo+i+1)+'|'+line)
const percentile=(nums,r)=>nums.slice().sort((a,b)=>a-b)[Math.ceil(nums.length*r)-1]
async function run(variant,code,on,overlap,count){
 const stats={records:0,history:0,checked:0,refs:0,skipped:0,bytes:0,prefix:0,toolsMs:0,byFile:src.map(()=>0)}
 let tick=0,latencies=[],tokens=0,numbered=0
 for(let first=0;first<src.length;first+=3){
  let previous=[],source=new Map(),full=[]
  const d=await play({variant,prefs:{mode:'hybrid',workspaceRead:true,deduplicate:true,earlyPreview:false,midTurn:false,
     studioRevisions:{B26:on,B03:false}},
    prepare:d=>{
     for(let i=first;i<first+3;i++)fs.writeFileSync(path.join(d.cwd,file(i)),src[i].join('\r\n')+'\r\n',{flag:'wx'})
    }
  },(p,n)=>{
   if(n>1){
    const ms=performance.now()-tick
    latencies.push(ms)
    assert.deepEqual(p.input.slice(0,previous.length),previous,'旧的请求前缀被重写')
    stats.prefix++
    const index=first+Math.floor((n-2)/pages),lo=(n-2)%pages*(size-overlap)
    const item=p.input.findLast(toolit),t=visible(item)
    assert.ok(t.startsWith(file(index)+' @')&&!t.includes('续读 cursor='),'页形或游标异常：'+index+'/'+lo)
    const [title,...body]=t.split('\n'),expected=row(index,lo)
    full.push([title,...expected].join('\n'))
    const reconstruct=[],literal=new Map()
    for(const line of body){
      const part=ref.exec(line)
      if(!part){
        literal.set(Number(line.split('|',1)[0]),line)
        reconstruct.push(line)
        continue
      }
      assert.ok(on&&overlap,'对照组或无重叠页收到引用')
      const prior=source.get(part[3])
      assert.equal(prior?.index,index,'不能引用另一文档')
      for(let j=+part[1];j<=+part[2];j++){
        assert.ok(prior.literal.has(j),'引用的行并未出现或是递归引用')
        reconstruct.push(prior.literal.get(j));stats.skipped++
      }
      stats.refs++
    }
    assert.equal(sha(JSON.stringify(reconstruct)),sha(JSON.stringify(expected)),'展开后正文或行号不符：'+index+'/'+lo)
    stats.records++
    stats.checked+=expected.length
    source.set(item.call_id,{literal,index})
    const b=Buffer.byteLength(t)
    stats.bytes+=b;stats.byFile[index]+=b
    // 每个进程按自己的路径/会话生成页标记，16 位标记等长但不一定等词数。
    if(count){tokens+=count(t);numbered+=count(body.join('\n'))}
   }
   if(n>pages*3)return
   previous=p.input
   const index=first+Math.floor((n-1)/pages),lo=(n-1)%pages*(size-overlap)
   const args={paths:[file(index)+'#L'+(lo+1)+'-L'+(lo+size)]}
   tick=performance.now()
   return code?{exec:'text(await tools.studio_read('+JSON.stringify(args)+'))'}:{name:'studio_read',args}
  })
  const dir=path.join(d.home,'sessions'),saved=[]
  for(const f of fs.readdirSync(dir,{recursive:true}).filter(f=>f.endsWith('.jsonl'))){
   const name=path.join(dir,f)
   assert.equal(fs.realpathSync.native(name),name)
   for(const s of fs.readFileSync(name,'utf8').split(/\r?\n/)){
    if(!s)continue
    const r=JSON.parse(s)
    if(r.type==='response_item'&&toolit(r.payload))saved.push(visible(r.payload))
   }
  }
  assert.equal(saved.length,full.length)
  assert.equal(sha(JSON.stringify(saved)),sha(JSON.stringify(full)),'归档原件和完整阅读结果不一致')
  stats.history+=saved.length
 }
 stats.toolsMs=+latencies.reduce((x,y)=>x+y,0).toFixed(1)
 stats.medianMs=+percentile(latencies,.5).toFixed(2)
 stats.p95Ms=+percentile(latencies,.95).toFixed(2)
 if(count){stats.o200k=tokens;stats.numbered=numbered}
 return stats
}
async function compare(variant,code,count,reverse=false){
 const result={variant,code,fixture:sha(JSON.stringify(src)),files:src.length,pages,pairs:[]}
 for(const overlap of [0,20,40]){
   const pair={overlap:100*overlap/size}
   for(const enabled of [reverse,!reverse])pair[enabled?'on':'off']=await run(variant,code,enabled,overlap,count)
   assert.equal(pair.on.records,src.length*pages)
   assert.equal(pair.off.records,pair.on.records)
   const gains=pair.off.byFile.map((v,i)=>v-pair.on.byFile[i])
   assert.equal(gains.some(n=>n<0),false,'同一工作量出现负收益')
   assert.equal(gains.some(n=>n>0),overlap>0,'对照组或翻页组没有出现预期差别')
   pair.bytesSaved=pair.off.bytes-pair.on.bytes
   pair.improved=gains.filter(n=>n>0).length
   if(count){
     pair.tokensSaved=pair.off.o200k-pair.on.o200k
     pair.numberedSaved=pair.off.numbered-pair.on.numbered
     assert.equal(pair.numberedSaved>0,overlap>0)
     if(overlap===0)assert.equal(pair.numberedSaved,0,'零重叠时正文计数不得变化')
   }
   result.pairs.push(pair)
 }
 console.log(JSON.stringify(result))
 return result
}
module.exports={compare}
if(require.main===module)compare(process.argv.includes('--custom')?'custom':'official',process.argv.includes('--code'),null,
 process.argv.includes('--reverse')).catch(e=>{console.error(e.message.slice(0,150),e.stack.split('\n').filter(l=>l.includes('bench.cjs')).slice(0,2));process.exitCode=1})
