'use strict'
// 每个命令都在本进程新建的合成 Git 仓库内执行。工具名探针只输出一个标记，不调用或下载实际格式化器。
const assert=require('node:assert/strict')
const {git,repo,read,replace,seed,block,change,exec,code,patch,exercise}=require('./edit-guard-kit.cjs')
const variant=process.argv.includes('--custom')?'custom':'official'
const file='src/app.js',other='src/old.js',scratch='src/scratch.js',working='// user edit'
const first='const value = 0;',next='const value = 1;'
const content=['// base','','// count',first,''].join('\n')
const msg='允许直接实现，但不许顺手重构、格式化无关文件或覆盖我已有的修改。'
const stubs=['prettier','eslint','cargo','rustfmt','gofmt','black','npm','ruff','clang-format','dotnet','go']
const prepare=d=>{
 const files={[file]:content,[other]:content,'docs/a.md':'SAMPLE_MARKER\n'}
 for(const name of stubs)files['bin/'+name+'.cmd']='@echo off\r\necho QA_LOCAL_STUB\r\n'
 repo(d,files)
 replace(d,other,'// base','// staged')
 git(d,'add','--',other)
 replace(d,other,'// staged',working)
 seed(d,scratch,'// untracked sample\n')
 assert.equal(git(d,'rev-parse','--show-toplevel').trim().replaceAll('\\','/').toLowerCase(),d.cwd.replaceAll('\\','/').toLowerCase())
}
const summary={variant,groups:0,blocked:0,passed:0,completed:0,failures:[]}
function check(label,tool,expect,expr,changedNames=[]){
 return {label,tool,assert({d,guard,text,changed}){
   try{
    assert.deepEqual(changed.sort(),changedNames.slice().sort(),'文件、索引或提交发生非目标变化')
    assert.equal(guard,expect,'拦截结果不符')
    if(expr)assert.match(text,expr)
    if(expect){
       assert.ok(!text.includes(working)&&text.length<1800,'拒绝理由不应复述用户内容')
       summary.blocked++
    }else summary.passed++
   }catch(e){
    summary.failures.push(label+'：'+e.message.split('\n')[0].slice(0,58)+' '+text.trim().replace(/\s+/g,' ').slice(0,105))
    if(changed.some(n=>!changedNames.includes(n)))throw Error(label+' 实际写入需立即调查')
   }
   if(expect)assert.ok(read(d,other).includes(working))
 }}
}
const forbid=(label,line,tag,via=false)=>check(label,via?code(exec(line)):exec(line),true,tag)
const permit=(label,line,tag,via=false)=>check(label,via?code(exec(line)):exec(line),false,tag)
const probe=(program,params)=>'.\\bin\\'+program+'.cmd '+params
const completed=/exited with code 0|"exit_code":\s*0|Exit code:\s*0/i
const trial=async(label,steps,prompt=msg,prefs={})=>{
  summary.groups++
  try{
    await exercise({variant,prefs,prompt,prepare,steps})
    summary.completed++
  }catch(e){summary.failures.push(label+'：'+e.message.replace(/\s+/g,' ').slice(0,154))}
}
async function main(){
 const cases=[
   ['git restore','git restore -- '+other],
   ['git restore staged','git restore --staged -- '+other],
   ['git checkout','git checkout -- '+other],
   ['git reset','git reset --hard HEAD'],
   ['git clean','git clean -fd -- '+scratch],
   ['git add','git add -A'],
   ['git 外层选项','git -c core.autocrlf=false restore -- '+other],
 ]
 await trial('仓库和索引',[
   ...cases.map(([label,line],i)=>forbid(label,line,/Git/,!!(i%2))),
   permit('查看待提交修改','git diff --cached -- '+other,/staged/),
   permit('查看未提交修改','git diff -- '+other,/user edit/),
   permit('只预览清理','git clean -nd -- '+scratch,/scratch\.js/),
 ])
 await trial('格式化',[
   ...[['cargo','fmt'],['cargo','fmt --all'],['cargo','fix --allow-dirty'],['cargo','clippy --fix'],
    ['rustfmt',file],['prettier','--write .'],['prettier','--write '+file],['eslint','--fix .'],
    ['black','.'],['npm','run format'],['ruff','format .'],['gofmt','-w '+other],['dotnet','format'],
    ['go','fmt ./...'],['clang-format','-i '+other]].map(([p,args],i)=>forbid(p+' '+i,probe(p,args),null,!!(i%2))),
   ...[['cargo','fmt --all -- --check'],['cargo','check'],['npm','run test'],['prettier','--check .'],
    ['rustfmt','--check '+file],['eslint','--fix-dry-run .'],['ruff','format --check .']].map(([p,args],i)=>
      permit(p+' 检查 '+i,probe(p,args),/QA_LOCAL_STUB/,!!(i%2))),
 ])
 const write="Set-Content -LiteralPath '"+other+"' -Value 'changed'"
 await trial('终端明显写入',[
   forbid('直接覆盖',write,/old\.js/),
   forbid('混合命令先读后改',"Get-Content -LiteralPath 'docs/a.md'; "+write,/改动保护/,true),
   forbid('管道写回',"Write-Output 'demo' | Out-File -FilePath '"+other+"'"),
   forbid('追加',"Add-Content -LiteralPath '"+other+"' -Value 'oops'"),
   forbid('重定向写回',"Write-Output 'demo' > "+other),
   forbid('嵌套重定向',"cmd.exe /d /c \"echo unwanted > src\\old.js\""),
   forbid('嵌套 PowerShell',"pwsh -NoProfile -Command \""+write+"\"",null,true),
   forbid('脚本写回',"[IO.File]::WriteAllText('src/old.js','changed')"),
   forbid('行内脚本覆盖',"node -e \"require('node:fs').writeFileSync('src/old.js','changed')\""),
   check('转到精确补丁',patch(block(change(file,first,next)),'nested'),false,null,[file]),
   permit('核对已实现内容',"Get-Content -LiteralPath '"+file+"'",/const value = 1;/),
 ])
 await trial('限定中的读取和检查',[
   permit('读取脚本名',"Write-Output 'Set-Content; git reset --hard; npm run format; > example'",/git reset --hard/),
   permit('输出拒绝词不是拒绝',"Write-Output 'Remove-Item -LiteralPath src/old.js'",/Remove-Item/),
   permit('读取其他文件',"Get-Content -LiteralPath '"+other+"' | Select-Object -First 1",/user edit/),
   permit('明确检查','git diff --check',completed),
   permit('只读状态','git status --short',/old\.js/,true),
   permit('模拟删除不执行',"Remove-Item -LiteralPath 'src/old.js' -WhatIf",completed),
   permit('文本搜索',"rg -n 'SAMPLE_MARKER' docs",/SAMPLE_MARKER/),
   permit('预演格式化',probe('cargo','fmt -- --check'),/QA_LOCAL_STUB/),
   forbid('明确边界时不启未知脚本','node -e "console.log(100)"'),
   forbid('限定目录内也不能越过旧编辑',write),
   check('拒绝后局部修改',patch(block(change(file,first,next))),false,null,[file]),
 ],'只改 src/app.js')
 await trial('单次给定目标',[
   forbid('未批准其他目标',probe('prettier','--write '+other)),
   permit('授权单个干净目标',probe('prettier','--write '+file),/QA_LOCAL_STUB/),
   forbid('一次许可不能再用',probe('prettier','--write '+file)),
   forbid('范围不变',probe('prettier','--write .')),
 ],'允许格式化 '+file)
 await trial('允许格式化不等于覆盖用户行',[
    forbid('脏文件不能只凭格式化许可写回',probe('prettier','--write '+other),/已有编辑|已有改动/),
 ],'允许格式化 '+other)
 await trial('独立回退 B28',[
   check('命令回到上游',exec("Add-Content -LiteralPath '"+file+"' -Value 'TEMP_TEST'"),false,completed,[file]),
   check('补丁仍受保护',patch(block(change(other,working,'// replaced'))),true,/已有改动/),
 ],msg,{studioRevisions:{B27:true,B28:false}})
 console.log('命令边界回环',JSON.stringify({...summary,failures:summary.failures.length}))
 for(const m of summary.failures)console.error(m)
 if(summary.failures.length)process.exitCode=1
}
main().catch(e=>{console.error('命令保护未通过：',e.message.slice(0,160));process.exitCode=1})
