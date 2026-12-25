'use strict'
// 基础检查不需要账号和网络。集成测试使用独立的 CODEX_HOME、临时项目和回环服务。
const fs=require('node:fs'),path=require('node:path'),cp=require('node:child_process')
const root=path.resolve(__dirname,'..')
function check(program,args,env=process.env){
 const r=cp.spawnSync(program,args,{cwd:root,env,stdio:'inherit',windowsHide:true,timeout:180000})
 if(r.error||r.status!==0)throw Error('测试未通过 '+path.basename(args[1]||program))
}
function main(){
 const full=process.argv.includes('--integration')
 const files=['scripts/package.cjs']
 for(const dir of ['tests','desktop/resources/app','desktop/resources/app/compact','desktop/resources/app/studio']){
   for(const name of fs.readdirSync(path.join(root,dir))){
     if(/\.(?:cjs|js|mjs)$/.test(name))files.push(path.join(dir,name))
   }
 }
 for(const f of files)check(process.execPath,['--check',f])
 const minimal={...process.env,LC_RUN_ROOT:root}
 for(const test of ['launch-test','history-index-test','route-state','cache-health','quota-guard','memory-governor','usage-coverage']){
   check(process.execPath,['--no-warnings','tests/'+test+'.cjs'],minimal)
 }
 check(process.execPath,['--no-warnings','tests/studio-test.cjs'],minimal)
 check(process.execPath,['--no-warnings','tests/release-reuse.cjs'],{...minimal,STUDIO_TEST_PACKAGE:full?path.resolve(process.env.LC_RUN_ROOT||path.join(root,'dist/Codex-0.177.4')):root})
 check(process.execPath,['--no-warnings','tests/usage-test.cjs'],minimal)
 check(process.execPath,['--no-warnings','tests/release-test.cjs'],{...minimal,STUDIO_TEST_PACKAGE:full?path.resolve(process.env.LC_RUN_ROOT||path.join(root,'dist/Codex-0.177.4')):root})
 check(process.execPath,['--no-warnings','tests/release-net-test.cjs'],{...minimal,STUDIO_TEST_PACKAGE:full?path.resolve(process.env.LC_RUN_ROOT||path.join(root,'dist/Codex-0.177.4')):root})
 console.log('基础检查通过，已验证 '+files.length+' 份脚本语法和统计逻辑。')
 if(!full)return
 const config=path.resolve(process.env.LC_RUN_ROOT||path.join(root,'dist/Codex-0.177.4'))
 if(!fs.existsSync(path.join(config,'engine/bin/codex-studio-native.exe')))throw Error('请先完成本地装配')
 const env={...process.env,LC_RUN_ROOT:config}
 for(const name of ['OPENAI_API_KEY','CODEX_API_KEY','CODEX_ACCESS_TOKEN','GH_TOKEN','GITHUB_TOKEN'])delete env[name]
 for(const [name,...flags] of [
   ['menu-test'],['access-test'],['route-problems'],['route-signal'],['route-signal','--ws'],['preview-integrity'],['tool-compact'],['budget-test'],
   ['edges'],['verify-context'],['delta-test'],['backup-test'],['checkpoint-test'],['wire'],['demand'],['demand','--custom'],['flow'],['flow','--custom'],['flow','--code'],['flow','--delta'],['flow','--custom','--delta'],
   ['flow','--single-line'],['flow','--custom','--single-line'],['flow','--background']
 ]){
   check(process.execPath,['--no-warnings','tests/'+name+'.cjs',...flags],env)
 }
 // 真正的历史与编码控制字段对比。只发往回环地址，合成服务返回的计数不用于判断命中率。
 for(const flags of [
   ['--history=stock','--inline'],['--history=upgrade','--inline'],['--history=upgrade','--inline','--no-tools'],
   ['--history=upgrade','--custom'],['--history=upgrade','--background'],['--history=upgrade','--custom','--background'],
   ['--history=fresh','--inline'],['--history=custom','--inline'],['--history=upgrade','--long','--inline'],
 ])check(process.execPath,['--no-warnings','tests/compact-prefix.cjs',...flags],env)
 console.log('集成测试全部通过。')
}
try{main()}catch(e){console.error('本地检查失败：'+e.message);process.exitCode=1}
