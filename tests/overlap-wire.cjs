'use strict'
// 用两个真实服务、只读内置命令和本机 Responses 回环。只计每次首次发出的工具结果，不把模拟 usage 当成账单。
const assert=require('node:assert/strict')
const fs=require('node:fs'),path=require('node:path')
const {play,output}=require('./read-wire-kit.cjs')
const {root,recordTestProgram}=require('./rust-archive-kit.cjs')
const source=Array.from({length:480},(_,n)=>
  'sample '+n+' | measurement '+(n*113)+'.0100 | row '+n+' | 区段核对🪐 + ABCDEF0123456789abcdef')
source[117]='warning: QA_DIAG_117 must stay'
const pages=Array.from({length:9},(_,i)=>{
  const raw=source.slice(i*48,i*48+96).join('\n')
  return i===4?raw.replace('sample 209 |','QA_CHANGED_209 |'):raw
})
function prepare({runtime,cwd}){
  for(const file of ['engine/bin/codex.exe','engine/codex-path/rg.exe']){
    const dest=path.join(runtime,file)
    fs.mkdirSync(path.dirname(dest),{recursive:true})
    try{fs.linkSync(path.join(root,file),dest)}
    catch(e){if(e.code!=='EXDEV')throw e;fs.copyFileSync(path.join(root,file),dest,fs.constants.COPYFILE_EXCL)}
    recordTestProgram(dest)
  }
  pages.forEach((raw,i)=>fs.writeFileSync(path.join(cwd,'sample'+i+'.txt'),raw,{flag:'wx'}))
}
function task(i){
  // 用原生 UTF-8 管道保留中文与非 BMP 字符。受限 PowerShell 的文本格式化可能按本机代码页输出。
  const spec={cmd:'rg --no-config --no-heading "." sample'+i+'.txt',tty:false,
    login:false,yield_time_ms:10000,max_output_tokens:12000}
  return {exec:'text((await tools.exec_command('+JSON.stringify(spec)+')).output)'}
}
const norm=t=>t.replace(/\r\n/g,'\n')
async function run(variant,enabled,count){
  let bytes=0,units=0,checked=0,links=0,recalls=0
  const seen=[]
  const d=await play({variant,prepare,
    extra:variant==='custom'?['-c','features.prefer_mxc=true','-c','features.statsig_gates=true']:[],
    prefs:{earlyPreview:false,midTurn:false,deduplicate:true,incrementalDiff:false,autoProbe:false,
      studioRevisions:{B17:true,B24:enabled}},
    started(t){assert.equal(t.sandbox.type,'readOnly');assert.equal(t.approvalPolicy,'on-request')}
  },(p,n,ctx)=>{
    const readTarget=target=>ctx.ctl.tool(ctx.thread,{action:'read',target,limit:140})
    const raw=p.input.filter(x=>x.type==='custom_tool_call_output'||x.type==='function_call_output')
    assert.equal(raw.length,n-1)
    for(let k=0;k<seen.length;k++){
      assert.deepEqual(raw[k],seen[k],'旧工具结果发生变化，不能复用原前缀')
      checked++
    }
    if(n>1){
      const i=n-2,data=output(p)
      seen.push(raw.at(-1))
      bytes+=Buffer.byteLength(data)
      if(count)units+=count(data)
      assert.ok(data.includes('sample '+(i*48+94)+' |'),'最新一页中的新内容缺失')
      if(i===2)assert.ok(data.includes('QA_DIAG_117')&&data.includes('sample 116 |')&&data.includes('sample 118 |'))
      if(i===4)assert.ok(data.includes('QA_CHANGED_209'))
      const id=data.match(/\[shadow:(overlap:[a-f0-9]+)\]/)?.[1]
      if(id){
        const recovered=readTarget(id).text.split('\n').map(x=>x.replace(/^L\d+  /,'')).join('\n')
        assert.ok(norm(recovered).includes(pages[i]),'实际工具结果不能精确还原')
        recalls++
      }else assert.ok(norm(data).includes(pages[i]),'读取结果与合成文件不同：第 '+(i+1)+' 页')
      for(const ref of data.matchAll(/ = (overlap:[a-f0-9]+#L\d+-L\d+)\]/g)){
        const record=readTarget(ref[1])
        assert.ok(record.text.includes('sample '),'上一页标注的行号不可回读')
        links++
      }
    }
    if(n<=pages.length)return task(n-1)
  })
  assert.equal(d.received,pages.length+1)
  assert.equal(checked,36)
  return {bytes,...(count?{o200k:units}:{}),checks:checked,recalls,links}
}
async function compare(variant,count){
  const off=await run(variant,false,count)
  const on=await run(variant,true,count)
  console.log('连续只读回环',variant,JSON.stringify({off,on}))
  assert.equal(off.links,0)
  assert.ok(on.links>=4,'实际发送中未复用已展示的尾段')
  assert.ok(on.bytes<off.bytes*.9)
  return {off,on}
}
module.exports={compare}
if(require.main===module)compare(process.argv.includes('--custom')?'custom':'official').catch(e=>{
  console.error(e.stack?.slice(0,1400));process.exitCode=1
})
