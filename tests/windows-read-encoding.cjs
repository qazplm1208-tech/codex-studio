'use strict'
// 只读沙盒里的真实 PowerShell 和程序内阅读工具读取同一份合成样本。
// 分清文件的输入编码、PowerShell 实际的输出代码页，以及引擎最后交给模型的文字。
const assert=require('node:assert/strict')
const fs=require('node:fs'),path=require('node:path')
const {play,output}=require('./read-wire-kit.cjs')
const {root,recordTestProgram}=require('./rust-archive-kit.cjs')
const variant=process.argv.includes('--custom')?'custom':'official'
const sentence='中文测试：价格 0.0100 元，编号 012345，保留简体和繁體字。'
const extended=sentence+'🪐 星球 👋'
// 超过入站预览门槛但仍可装进一次完整返回；不足预算另做负向对照。
const large=Array.from({length:190},(_,i)=>'sample '+i+'：'+sentence).join('\n')
assert.ok(Buffer.byteLength(large)>16*1024)
const files={'words.txt':sentence,'emoji.txt':extended,'ascii.txt':'ASCII 035.000','data.txt':large}
const command=name=>'Get-Content -LiteralPath '+name+' -Raw -Encoding UTF8'
const callback='[Console]::OutputEncoding.WebName;$ExecutionContext.SessionState.LanguageMode'
const opts={tty:false,login:false,yield_time_ms:10000,max_output_tokens:23000}
const outer=(cmd,extra)=>({exec:'text((await tools.exec_command('+JSON.stringify({...opts,cmd,...extra})+')).output)'})
const actions=[
  outer(callback),outer(command('words.txt')),
  {name:'exec_command',args:{...opts,cmd:command('words.txt')}},
  outer(command('ascii.txt')),outer(command('emoji.txt')),
  {exec:'text(await tools.studio_read({paths:["emoji.txt"]}))'},
  outer(command('data.txt')),outer(command('data.txt')),
  outer(command('words.txt')+'; Write-Output "SYNTHETIC_OTHER"'),
  outer(command('words.txt')+'; exit 7'),
  outer('rg --no-config --no-heading "." emoji.txt'),
  outer(command('data.txt'),{max_output_tokens:96}),
  outer('Get-Content -LiteralPath absent.txt -Raw -Encoding UTF8')
]
function prepare({runtime,cwd}){
  for(const file of ['engine/bin/codex.exe','engine/codex-path/rg.exe']){
    const dest=path.join(runtime,file)
    fs.mkdirSync(path.dirname(dest),{recursive:true})
    try{fs.linkSync(path.join(root,file),dest)}
    catch(e){if(e.code!=='EXDEV')throw e;fs.copyFileSync(path.join(root,file),dest,fs.constants.COPYFILE_EXCL)}
    recordTestProgram(dest)
  }
  for(const [name,text] of Object.entries(files))fs.writeFileSync(path.join(cwd,name),text,{flag:'wx'})
}
async function trial(B25,B17,full){
  const list=full?actions:actions.slice(0,3),frames=[]
  const result=await play({variant,prepare,
    extra:variant==='custom'?['-c','features.prefer_mxc=true','-c','features.statsig_gates=true']:[],
    prefs:{mode:'hybrid',earlyPreview:true,deduplicate:true,midTurn:false,autoProbe:false,
      studioRevisions:{B25,B17}},
    started(x){
      assert.equal(x.sandbox.type,'readOnly')
      assert.equal(x.approvalPolicy,'on-request')
    }
  },(p,n)=>{
    if(n>1)frames.push(output(p))
    return list[n-1]
  })
  assert.equal(result.received,list.length+1,'不应增加模型请求或重复执行命令')
  for(const [name,text] of Object.entries(files))assert.equal(fs.readFileSync(path.join(result.cwd,name),'utf8'),text)
  return {frames,entries:result.ctl.list(result.thread)}
}
async function main(){
  const old=await trial(false,true,false)
  const bypass=await trial(true,false,false)
  const active=await trial(true,true,true)
  const [mode,outerRead,direct,ascii,emoji,precise,first,second,mixed,failed,native,short,missing]=active.frames
  const cp936=/gb2312|gbk|cp936/i.test(mode)&&/ConstrainedLanguage/.test(mode)
  const tagged=s=>s.includes('[Studio · PowerShell CP936 编码校正')
  assert.ok(ascii.includes(files['ascii.txt'])&&!tagged(ascii))
  assert.ok(native.includes(extended)&&!tagged(native),'原本正确的 UTF-8 被改动')
  assert.ok(precise.includes(extended)&&!tagged(precise),'工作区直读必须保留非 BMP 字符')
  assert.ok(mixed.includes('SYNTHETIC_OTHER')&&!tagged(mixed),'复合命令不应进入校正')
  assert.ok(!tagged(failed),'失败命令不应进入校正')
  assert.ok(short.length<large.length&&!tagged(short),'不应超预算返回转码副本')
  assert.ok(!tagged(missing),'文件不存在时不应显示转码副本')
  assert.ok([...old.frames,...bypass.frames].every(x=>!tagged(x)),'关闭 B25 或 B17 后仍校正文字')
  const lossy=old.frames[1].includes('\ufffd')
  if(cp936&&lossy){
    assert.ok(bypass.frames[1].includes('\ufffd'),'关闭 B17 未恢复旧路径')
    for(const [label,text] of Object.entries({outerRead,direct,emoji,first,second})){
      assert.ok(text.includes(sentence)&&!text.includes('\ufffd'),'没有恢复能往返验证的中文字节：'+label)
      assert.ok(tagged(text),'校正结果需要明确标明编码')
      assert.ok(!text.includes('[shadow:'),'转码结果不能用作精确原件')
    }
    for(const text of [first,second])assert.ok(text.replaceAll('\r\n','\n').includes(large),'长读取的内容或行号被改动')
    assert.ok(emoji.includes('studio_read'),'不可逆字符需要给出准确的读取入口')
    assert.ok(!active.entries.some(r=>['readcall_7','readcall_8','readcall_12'].includes(r.callId)),
      '转码副本或预算不足的乱码输出进入了精确回读库')
  }
  console.log('Windows 中文读取',variant,JSON.stringify({cp936,lossy,
    nested:outerRead.includes(sentence),direct:direct.includes(sentence),corrected:tagged(outerRead),
    exactUnicode:precise.includes(extended),archive:active.entries.length}))
}
main().catch(e=>{console.error(e.stack?.slice(0,780));process.exitCode=1})
