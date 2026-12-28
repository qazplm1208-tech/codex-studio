'use strict'
// 同一只读工作负载比较首次送模的字节数，不把模拟服务的缓存字段当成真实节省。
const assert=require('node:assert/strict'),path=require('node:path'),fs=require('node:fs')
const {play}=require('./read-wire-kit.cjs')
const {root}=require('./rust-archive-kit.cjs')
const variant=process.argv.includes('--custom')?'custom':'official'
const report=Array.from({length:335},(_,i)=>'row '+i+' | local fixture status #'+(i*7)+' | verified synthetic row ABCDEFGHIJKLMNOPQRSTUVWXYZ').join('\n')
const source=Array.from({length:330},(_,i)=>'pub fn sample_'+i+'(text: &str) -> String { text.to_owned() }').join('\n')
const warning=report.replace('status #910','warning: keep every diagnostic around this position')
const docs=[report,source,warning,'简短读数']
const schema={type:'function',name:'read_file',description:'仅用于本次的合成只读请求',deferLoading:false,
  inputSchema:{type:'object',properties:{n:{type:'integer'}},required:['n'],additionalProperties:false}}
// 这里的 read_file 是客户端构造的合成工具，专测旧版投影；B17 的真实操作对照在 compact-semantics 中。
async function run(mode,from=root){
  let previous=[],bytes=0,previewBytes=0,ref
  const state=await play({variant,source:from,prefs:{studioRevisions:{B17:false},earlyPreview:mode==='on',midTurn:false,deduplicate:false},dynamicTools:[schema],
    answer(q,b){
      if(q.method!=='item/tool/call'||q.params.tool!=='read_file')return false
      return b.answer(q.id,{success:true,contentItems:[{type:'inputText',text:docs[q.params.arguments.n]}]})
    }},(p,n,d)=>{
    const parts=p.input.filter(x=>x.type==='function_call_output').map(x=>typeof x.output==='string'?x.output:x.output.map(c=>c.text).join('\n'))
    assert.equal(parts.length,n-1)
    assert.deepEqual(parts.slice(0,previous.length),previous,'已发结果不得在下一次请求中变化')
    previous=parts
    bytes+=Buffer.byteLength(JSON.stringify(p))
    if(n===2){
      previewBytes=Buffer.byteLength(parts[0])
      if(mode==='on'){
        assert.ok(previewBytes<Buffer.byteLength(report)/2,'第一条读取未在首次送出前精简')
        ref=parts[0].match(/\[shadow:(ingress:[a-f0-9]+)\]/)?.[1]
        assert.ok(ref)
        const got=d.ctl.tool(d.thread,{action:'read',target:ref+'#L137-L139'})
        assert.ok(got.text.includes(report.split('\n')[137]),'中段原文未能精确回读')
      }else assert.ok(parts[0].includes(report))
    }
    if(n>2)assert.ok(parts[n-2].includes(docs[n-2]),'不应提前缩短程序正文、诊断或短结果')
    if(n<=docs.length)return {name:'read_file',args:{n:n-1}}
  })
  assert.equal(state.received,docs.length+1)
  return {mode,requests:state.received,first:previewBytes,wireBytes:bytes}
}
async function exactRepeats(){
  let calls=0
  await play({variant,prefs:{studioRevisions:{B17:false},earlyPreview:true,deduplicate:true,incrementalDiff:false,midTurn:false},dynamicTools:[schema],answer(q,b){
    if(q.method!=='item/tool/call'||q.params.tool!=='read_file')return false
    calls++
    const text=calls===4?report.replace('status #910','非重复的新状态'):report
    return b.answer(q.id,{success:true,contentItems:[{type:'inputText',text}]})
  }},(p,n,d)=>{
    if(n>1){
      const all=p.input.filter(x=>x.type==='function_call_output').map(x=>typeof x.output==='string'?x.output:x.output.map(c=>c.text).join(''))
      assert.equal(all.length,n-1)
      const refs=all.map(t=>t.match(/\[shadow:([^\]]+)\]/)?.[1])
      assert.match(refs[0],/^ingress:/)
      assert.equal(new Set(refs).size,n-1)
      const last=refs.at(-1)
      if(n===3||n===4)assert.match(last,/^repeat:/)
      if(n===5)assert.match(last,/^ingress:/,'隐藏在首发预览里的行不得当作已展示的重叠行')
      const restored=d.ctl.tool(d.thread,{action:'read',target:last+'#L131'})
      assert.ok(restored.text.includes(n===5?'非重复的新状态':'status #910'))
    }
    if(n<=4)return {name:'read_file',args:{n:1}}
  })
  assert.equal(calls,4)
}
async function main(){
  await exactRepeats()
  const before=await run('off'),after=await run('on')
  const data={variant,before,after}
  if(process.env.STUDIO_C11_ROOT){
    const older=process.env.STUDIO_C11_ROOT
    assert.equal(JSON.parse(fs.readFileSync(path.join(older,'desktop/resources/app/package.json'))).version,'0.177.4-c11')
    data.c11=await run('c11',older)
    assert.equal(data.c11.first,before.first)
    assert.ok(data.c11.wireBytes>after.wireBytes)
  }
  assert.ok(before.wireBytes>after.wireBytes)
  data.reduction=+(100-after.first/before.first*100).toFixed(2)
  console.log('首次发送、既有前缀和中段原文验证通过',JSON.stringify(data))
}
main().catch(e=>{console.error('首次精简验证失败',e.message.slice(0,205),e.stack.split('\n').filter(l=>l.includes('early-wire')).join('\n').slice(0,220));process.exitCode=1})
