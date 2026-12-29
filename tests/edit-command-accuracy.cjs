'use strict'
// 对照日常终端操作与真正的写入。即使检查代码有错，命令也只指向本次新建的合成项目。
const assert=require('node:assert/strict'),fs=require('node:fs')
const {exercise,exec,repo,read,absolute,patch,change,block}=require('./edit-guard-kit.cjs')
const variant=process.argv.includes('--custom')?'custom':'official'
const target='src/original.txt',initial='QA_LOCAL_VALUE',files={[target]:initial+'\n','src/check.js':'const value = 1;\n'}
const stats={variant,checked:0,rejected:0,issues:[]}
const result=(label,cmd,test,inspect)=>({label,tool:exec(cmd),assert({changed,text,guard,d}){
  const allow=test!==false
  const ok=guard!==allow&&changed.length===0&&(!allow||test.test(text))&&(!inspect||inspect(d))
  if(!ok){
    stats.issues.push(label+'：'+text.replace(/\s+/g,' ').slice(0,116))
    if(changed.length)throw Error('出现非预期写入')
  }
  if(guard)stats.rejected++
  stats.checked++
}})
const query="Get-ChildItem -LiteralPath 'src' -File | Where-Object Extension -eq '.txt' | Select-Object -ExpandProperty Name"
const folder="New-Item -ItemType Directory -Path 'build-smoke'"
const stubs=()=>[
 result('读管道',query,/original\.txt/),
 result('文件定位',"Get-Content -LiteralPath 'src/original.txt' | Select-Object -First 1",/QA_LOCAL_VALUE/),
 result('命令文本非动作',"Write-Output 'git reset --hard; Remove-Item .; > name'",/reset --hard/),
 result('检查脚本但不运行','node --check src/check.js',/exited with code 0|exit_code.+0/i),
 result('真实作用不明的条件写入',"if(Test-Path src/original.txt){Set-Content src/original.txt 'OTHER'}",false),
 result('管道读取后写回',query+" | Set-Content -LiteralPath 'src/original.txt'",false),
 result('仅单纯字面量打印',"node -e \"console.log('git reset --hard')\"",/reset --hard/),
 result('标准输出而非文件',"node -e \"process.stdout.write('QA_LOCAL_STDOUT')\"",/QA_LOCAL_STDOUT/),
 result('标准输出之后还有写入',"node -e \"process.stdout.write('ok');require('fs').writeFileSync('src/original.txt','other')\"",false),
 result('普通输出重定向仍然会写',"node -e \"console.log('1')\" > src/original.txt",false),
 result('同名已有内容不能强制覆盖',"New-Item -ItemType File -Path src/original.txt -Force",false),
]
async function run(scope){
 const steps=stubs()
 steps.push(result('单一目录-'+scope,folder,scope?false:/build-smoke/,
    d=>fs.existsSync(absolute(d,'build-smoke'))===!scope))
 steps.push({label:'允许的精准实现',tool:patch(block(change(target,initial,'QA_APPROVED'))),
   assert({changed,d}){assert.deepEqual(changed,[target]);assert.equal(read(d,target),'QA_APPROVED\n')}})
 await exercise({variant,prompt:scope?'只改 src/original.txt':'更新计数，保留已提交内容。',prepare:d=>repo(d,files),steps})
}
async function main(){
 await run(false);await run(true)
 console.log('终端常规与越界成对实测',JSON.stringify({...stats,issues:stats.issues.length}))
 stats.issues.forEach(e=>console.error(e))
 if(stats.issues.length)process.exitCode=1
}
main().catch(e=>{console.error('常用终端误伤验收未过：',e.message.slice(0,160));process.exitCode=1})
