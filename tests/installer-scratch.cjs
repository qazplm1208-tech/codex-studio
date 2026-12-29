'use strict'
// 故障注入：本机小程序只返回非零退出码，不调用真正的安装器、浏览器或账户。
// 在复验结束前检查副本已经回收，不能靠外围试验槽的最终清理蒙混过关。
const assert=require('node:assert/strict')
const fs=require('node:fs'),path=require('node:path'),cp=require('node:child_process')
const {makeTrial,recordTestProgram}=require('./trial-scope.cjs')
const base=makeTrial('copy-failure')
const cache=path.join(base,'seed')
const test=path.join(base,'scratch')
for(const dir of [cache,test])fs.mkdirSync(dir)
const source=path.join(cache,'ChatGPT-x64.msix')
const fixture=Buffer.alloc(128*1024,43)
fs.writeFileSync(source,fixture,{flag:'wx'})
const version=JSON.parse(fs.readFileSync(path.join(__dirname,'../desktop/resources/app/package.json'),'utf8')).version
assert.match(version,/^0\.177\.4-c\d+$/)
const exe=path.join(base,'Codex-Studio-Setup-'+version+'-x64.exe')
const opts={cwd:base,windowsHide:true,encoding:'utf8',timeout:60000,env:{...process.env,TEMP:base,TMP:base}}
// 外部目录即使看起来像 Cargo 缓存，也不能借回退试装往里面写文件。
const badTarget=path.join(base,'foreign')
fs.mkdirSync(badTarget)
const rejected=cp.spawnSync(process.env.STUDIO_QA_PWSH||'pwsh.exe',
  ['-NoProfile','-NonInteractive','-File',path.join(__dirname,'rust-install.ps1'),
   '-Mode','rollback','-Scratch',test,'-ReuseHostBuild','-Installer',exe],
  {...opts,env:{...opts.env,CARGO_TARGET_DIR:badTarget}})
assert.ifError(rejected.error)
assert.notEqual(rejected.status,0)
assert.match(rejected.stderr,/\[ReuseHostBuild\]/)
assert.deepEqual(fs.readdirSync(badTarget),[])
assert.deepEqual(fs.readdirSync(test),[])
const compile=cp.spawnSync('rustc.exe',['-','--crate-name','trial_abort','--edition','2024','-C','strip=symbols','-o',exe],
  {...opts,input:'fn main(){std::process::exit(23)}'})
assert.equal(compile.status,0,'无法编译本机故障样本：'+(compile.stderr||'').slice(-180))
recordTestProgram(exe)
const run=cp.spawnSync(process.env.STUDIO_QA_PWSH||'pwsh.exe',
  ['-NoProfile','-NonInteractive','-File',path.join(__dirname,'rust-install.ps1'),
   '-Mode','smoke','-Scratch',test,'-OfficialSource',cache,'-Installer',exe],opts)
assert.ifError(run.error)
assert.notEqual(run.status,0)
// PowerShell 的重定向输出可能使用系统代码页，只匹配可移植的字节数和退出码。
assert.match(run.stdout,/\[verify\][^\r\n]*? 23\D/)
assert.match(run.stdout,/^.*131072 [^\r\n]+$/m)
assert.deepEqual(fs.readFileSync(source),fixture)
assert.ok(!fs.readdirSync(test,{recursive:true}).some(s=>s.endsWith('.msix')))
console.log('试装失败已回收本次复制的缓存，保留的输入与试验日志不受影响。')
