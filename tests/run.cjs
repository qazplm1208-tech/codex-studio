'use strict'
// 外部测试驱动不进入安装包。完整模式要求一份本次隔离安装和已经初始化的 x64 MSVC 环境。
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path'),cp=require('node:child_process')
const root=path.resolve(__dirname,'..')
const {withTestSlot}=require('./trial-scope.cjs')
let checks=0
function check(program,args,env=process.env){
 const started=Date.now()
 const launch=childEnv=>cp.spawnSync(program,args,{cwd:root,env:childEnv,stdio:'inherit',windowsHide:true,timeout:args.includes('--idle')?320000:210000})
 const r=args[0]==='--check'||args[0]==='--test'?launch(env):withTestSlot(env,launch)
 if(r.error||r.status!==0)throw Error('测试未通过 '+args.slice(1).join(' ')+'（'+(r.error?.code||r.status)+'）')
 if(!args.includes('--check'))console.log('通过 '+(++checks)+' · '+args.slice(1).join(' ')+' · '+(Date.now()-started)+' ms')
}
function main(){
 const args=process.argv.slice(2),full=args.includes('--integration')
 assert.ok(Number(process.versions.node.split('.')[0])>=24,'外部协议测试请使用 Node 24 或更高版本')
 const files=fs.readdirSync(__dirname).filter(x=>x.endsWith('.cjs')).map(x=>'tests/'+x)
 for(const f of ['host','sidebar','sidebar-appearance','sidebar-feedback','sidebar-thread-review'])files.push('crates/studio-rs/resources/'+f+'.js')
 files.push('crates/studio-rs/src/background/snapshot.js')
 for(const f of files)check(process.execPath,['--check',f])
 check(process.execPath,['--test','tests/sidebar-navigation.cjs','tests/sidebar-appearance.cjs','tests/sidebar-feedback.cjs','tests/sidebar-thread-review.cjs','tests/sidebar-settings.cjs','tests/revision-filter.cjs','tests/revision-dependencies.cjs','tests/compact-upstream.cjs','tests/trial-scope-test.cjs'])
 const config=path.resolve(process.env.LC_RUN_ROOT||path.join(root,'dist/Codex-0.177.4'))
 const runtime=path.resolve(process.env.LC_RUNTIME_EXE||path.join(config,'desktop/resources/app/StudioRuntime.exe'))
 if(!fs.existsSync(runtime))throw Error('请提供 LC_RUNTIME_EXE 或安装到隔离的 LC_RUN_ROOT')
 const env={...process.env}
 for(const name of Object.keys(env))if(/^(CODEX_|OPENAI_|CHATGPT_|GH_TOKEN|GITHUB_TOKEN|ELECTRON_|NODE_OPTIONS)/i.test(name))delete env[name]
 Object.assign(env,{LC_RUN_ROOT:config,LC_RUNTIME_EXE:runtime})
 const test=(name,...flags)=>check(process.execPath,['--no-warnings','tests/'+name+'.cjs',...flags],env)
 test('workspace-contract')
 test('usage-spikes')
 test('review-usage')
 for(const name of ['style-contract','studio-test','sidebar-computer','usage-test','usage-coverage','usage-page-equivalence','usage-cache-screen','usage-phase','resume-preview','history-index-test','cache-health','economy-usage','route-state','quota-guard','memory-governor'])test(name)
 // 离线出题器编译在原生服务里，不在独立的 StudioRuntime.exe 中。集成模式必须实跑。
 const engine=fs.existsSync(path.join(config,'engine/bin/codex-studio-native.exe'))
 if(engine)test('route-problems')
 if(!full){console.log('独立运行时全部通过。'+(engine?'':'未提供原生服务，离线出题器留给集成验收。'));return}
 if(!engine)throw Error('请先装配完整的隔离样本。')
 test('installer-scratch')
 test('quiet-identity')
 test('compact-switches')
 test('background-profiles')
 test('archive-pressure')
 test('visible-overlap')
 if(args.includes('--stress')){
   test('read-pages-bench')
   test('read-pages-long')
 }
 for(const flags of [[],['--custom']]){
   test('overlap-wire',...flags)
   test('windows-read-encoding',...flags)
   if(args.includes('--stress'))test('tool-catalog-mcp',...flags,'--large')
   for(const format of [[],['--code']]){
     test('workspace-overlap',...flags,...format)
     test('tool-catalog',...flags,...format)
     test('thread-review',...flags,...format)
     test('review-context',...flags,...format)
     test('review-appeal',...flags,...format)
     test('review-flow',...flags,...format)
     test('review-opt-in',...flags,...format)
     test('thread-review-scope',...flags,...format)
     test('thread-review-operations',...flags,...format)
     test('thread-review-coexist',...flags,...format)
     test('thread-review-ws',...flags,...format)
     test('thread-review-steering',...flags,...format)
     test('thread-review-progress',...flags,...format)
     test('thread-review-plans',...flags,...format)
     if(args.includes('--stress')){
       test('thread-review-compact',...flags,...format)
       test('thread-review-bounds',...flags,...format)
       test('thread-review-lifecycle',...flags,...format)
       test('thread-review-workspace',...flags,...format)
       test('thread-review-subproject',...flags,...format)
     }
     if(args.includes('--stress'))test('workspace-overlap-bench',...flags,...format)
   }
   test('edit-guard',...flags)
   test('edit-guard-turns',...flags)
   test('edit-guard-files',...flags)
   test('edit-guard-integrity',...flags)
   test('edit-guard-git',...flags)
   test('edit-guard-permissions',...flags)
   test('edit-guard-tree',...flags)
   test('edit-guard-isolate',...flags)
   test('edit-scope-language',...flags)
   test('edit-guard-rename',...flags)
   test('edit-guard-format',...flags)
   test('edit-commands',...flags)
   test('edit-command-accuracy',...flags)
   test('thread-review-hold',...flags)
   if(args.includes('--review-timeouts')){
     test('thread-review-timeout',...flags)
     test('thread-review-timeout','--agent',...flags)
   }
   test('tool-reviews',...flags,...(args.includes('--stress')?['--stress']:[]))
   test('tool-reviews','--code',...flags)
   if(args.includes('--stress'))test('edit-guard-bench',...flags)
 }
 for(const flags of [[],['--custom']])test('workspace-hygiene',...flags)
 for(const flag of ['--official','--custom'])test('compact-semantics',flag)
 if(args.includes('--with-c19')||env.STUDIO_C19_ROOT){
   assert.ok(env.STUDIO_C19_ROOT,'请为跨版本归档测试提供 STUDIO_C19_ROOT')
   test('archive-c19')
 }
 for(const [name,...flags] of [
   ['rust-revisions'],['menu-test'],['access-test'],['access-default'],['access-default','--custom'],['route-signal'],['route-signal','--ws'],['rust-archive'],['rust-archive-recovery',...(args.includes('--stress')?['--stress']:[])],
   ['preview-integrity'],['tool-compact'],['economy'],['budget-test'],['resume-policy'],['resume-wire'],['resume-wire','--custom'],['edges'],['verify-context'],['delta-test'],
   ['early-wire'],['early-wire','--custom'],['task-memory'],['task-memory','--custom'],['task-memory','--code'],['task-memory','--custom','--code'],
   ['background-lifecycle',...(args.includes('--long-idle')?['--idle']:[])],['quiet-iab'],['quiet-guard'],['quiet-guard','--custom'],['background-wire'],['background-wire','--custom'],['background-wire','--code'],['background-wire','--custom','--code'],
   ['workspace-read'],['workspace-read','--custom'],['workspace-read','--code'],['workspace-read','--custom','--code'],
   ['repeat-read'],['repeat-read','--custom'],['repeat-read','--code'],['repeat-read','--custom','--code'],
 ['tool-residency'],['swarm-wire'],['swarm-wire','--custom'],['worker-tools'],['worker-tools','--custom'],['worker-reports'],['worker-reports','--custom'],['cache-evidence'],['cache-evidence','--custom'],
 ['transport-join'],['transport-join','--custom'],
 ['wire'],['wire','--stock'],['wire','--legacy-dynamic'],['foldwire'],['foldwire','--custom'],
 ['foldwire','--legacy-dynamic'],['foldwire','--custom','--legacy-dynamic'],['demand'],['demand','--custom'],
   ['flow'],['flow','--custom'],['flow','--code'],['flow','--delta'],['flow','--custom','--delta'],
   ['flow','--single-line'],['flow','--custom','--single-line'],['flow','--background'],
   ['flow','--no-budget','--delta'],['flow','--no-stats'],['flow','--no-route'],['flow','--no-diagnostics'],
   ['flow','--idle',...(args.includes('--long-idle')?[]:['--short'])]
 ])test(name,...flags)
 // 比较真实的请求前缀和编码字段，全部走本机回环。
 for(const flags of [
   ['--history=stock','--inline'],['--history=upgrade','--inline'],['--history=upgrade','--inline','--no-tools'],
   ['--history=upgrade','--custom'],['--history=upgrade','--background'],['--history=upgrade','--custom','--background'],
   ['--history=fresh','--inline'],['--history=custom','--inline'],['--history=upgrade','--long','--inline'],
 ])check(process.execPath,['--no-warnings','tests/compact-prefix.cjs',...flags],env)
 for(const variant of [[],['--custom']]){
   // 复用 stage-economics 的同一批响应，逐项核对实际计量和原版界面的缓存卡片。
   test('phase-to-report',...variant)
   test('stage-bundled',...variant)
   if(args.includes('--stress'))test('compact-chain',...variant)
   test('wait-wire',...variant,...(args.includes('--stress')?['--stress']:[]))
   test('cache-step',...variant)
   test('cache-step','--ws',...variant)
   test('cache-step','--menu','--ws',...variant)
   if(args.includes('--stress'))test('cache-step','--menu','--ws','--overlap-warm',...variant)
   for(const flag of ['--ordinary','--alias','--disabled','--unsupported','--non-desktop']){
     test('cache-step','--ws',flag,...variant)
   }
   for(const code of [[],['--code']]){
     test('stage-wire',...variant,...code)
     test('stage-wire','--ws',...variant,...code)
     test('recall-user',...variant,...code,...(args.includes('--stress')?['--stress']:[]))
   }
   for(const mode of ['manual','custom'])for(const setting of [[],['--off']]){
     test('style-continuity','--mode='+mode,'--switch',...setting,...variant)
   }
   for(const setting of [['--default'],['--off'],[]]){
     test('style-continuity','--brief','--further',...(args.includes('--stress')?[]:['--quick']),...setting,...variant)
   }
   for(const flags of [['--inline'],[],['--background'],['--inline','--multi'],['--inline','--stable-off']]){
     test('compact-prefix','--history=fresh','--check-head',...flags,...variant)
   }
   test('compact-prefix','--history=upgrade','--check-head','--inline',...variant)
   if(args.includes('--with-c11')||env.STUDIO_C11_ROOT){
     assert.ok(env.STUDIO_C11_ROOT,'请为升级场景提供 STUDIO_C11_ROOT')
     for(const flags of [[],['--changed-context']])test('compact-prefix','--history=c11','--check-head','--inline',...flags,...variant)
   }
   if(args.includes('--with-c10')||env.STUDIO_C10_ROOT){
     assert.ok(env.STUDIO_C10_ROOT,'请为升级场景提供 STUDIO_C10_ROOT')
     for(const flags of [[],['--changed-context']])test('compact-prefix','--history=c10','--check-head','--inline',...flags,...variant)
   }
 }
 if(args.includes('--with-c9')||env.STUDIO_C9_ROOT){
   assert.ok(env.STUDIO_C9_ROOT,'请为跨版本验收提供独立的 STUDIO_C9_ROOT')
   for(const variant of [[],['--custom']]){
     for(const [scenario,mode] of [['c9','--inline'],['c9','--background'],['c9-custom','--inline'],['c9-text','--inline'],['c9-cross','--inline']]){
       test('compact-prefix','--history='+scenario,mode,...variant)
     }
   }
 }
 if(args.includes('--benchmark')){test('bench');test('rust-archive-bench');test('rust-projection-check')}
 console.log('集成测试全部通过，共 '+checks+' 组。')
}
try{main()}catch(e){console.error('本地验收失败：'+e.message.slice(0,280));process.exitCode=1}
