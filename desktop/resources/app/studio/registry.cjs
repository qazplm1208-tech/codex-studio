'use strict'
// 本地装配时写入最终绝对路径。安装版由 SetupHost 在待切换的目录内完成同一步。
const fs=require('node:fs'),path=require('node:path')
function install(root){
 const desktop=path.resolve(root,'desktop'),folder=path.join(desktop,'resources/app/studio')
 const file=path.join(folder,'registry/plugins/codex-studio/.mcp.json')
 const data={mcpServers:{codex_studio_ui:{
  command:path.join(desktop,'Codex Studio.exe'),args:[path.join(folder,'server.cjs')],cwd:desktop,
  env:{ELECTRON_RUN_AS_NODE:'1',NODE_NO_WARNINGS:'1'},
  env_vars:['CODEX_HOME','CODEX_SQLITE_HOME','LOCALAPPDATA','APPDATA','USERPROFILE','SystemRoot','PROGRAMFILES'],
  startup_timeout_sec:12,tool_timeout_sec:1500,required:false
 }}}
 fs.writeFileSync(file,JSON.stringify(data),{flag:'wx'})
}
module.exports={install}
