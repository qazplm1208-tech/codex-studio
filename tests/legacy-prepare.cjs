'use strict'
process.noAsar=true
// 仅为直接调用 c7 的原始核验函数。基准不启动图形化窗口、不下载更新或发起聊天。
const path=require('node:path'),assert=require('node:assert/strict')
const root=path.resolve(process.argv[2]),app=path.resolve(process.argv[3]),base=path.join(root,'desktop/resources/app')
assert.equal(require(path.join(base,'package.json')).version,'0.177.4-c7')
const update=require(path.join(base,'update.cjs')),official=require(path.join(base,'official.cjs'))
async function main(){
 assert.equal(update.verifyEngine(root),'codex-cli 0.177.4')
 assert.equal(update.verifyApp(app),true)
 const plan=await official.prepare(root,path.join(process.env.LOCALAPPDATA,'CodexPinned-0.177.4'),process.env.CODEX_HOME,'official')
 assert.equal(plan.env.CODEX_CLI_PATH,path.join(root,'engine/bin/codex-studio-native.exe'))
 plan.compact?.close()
}
main().catch(e=>{console.error('旧版本地核验未完成：',e.message.slice(0,120));process.exitCode=1})
