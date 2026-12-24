'use strict'
// 在空白的临时用户目录运行发行包自带的三个脚本，不启动窗口、不连接任何模型。
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const {spawnSync}=require('node:child_process'),{DatabaseSync}=require('node:sqlite')
if(!process.env.LC_RUN_ROOT)throw Error('未提供试装目录')
const root=path.resolve(process.env.LC_RUN_ROOT)
const temp=path.join(__dirname,'.tmp')
fs.mkdirSync(temp,{recursive:true})
const home=fs.mkdtempSync(path.join(temp,'menu-'))
const db=new DatabaseSync(path.join(home,'state_5.sqlite'))
db.exec('CREATE TABLE threads(id TEXT PRIMARY KEY,rollout_path TEXT,source TEXT,updated_at INTEGER)')
db.close()
const env={SystemRoot:process.env.SystemRoot,WINDIR:process.env.SystemRoot,
  PATH:path.join(process.env.SystemRoot,'System32'),TEMP:home,TMP:home,USERPROFILE:home,
  CODEX_HOME:home,CODEX_SQLITE_HOME:home,LOCALAPPDATA:home,APPDATA:home}
function check(name,heading,second,interactive=false){
 const file=path.join(root,name+'.cmd')
 const content=fs.readFileSync(file,'utf8')
 assert.ok(content.includes('%~dp0desktop\\')&&!content.includes('..\\dist\\'),'入口没有指向本次安装')
 const job=spawnSync(path.join(process.env.SystemRoot,'System32/cmd.exe'),['/d','/c',name+'.cmd'],{
   cwd:root,windowsHide:true,env:interactive?env:{...env,STUDIO_USAGE_NO_PAUSE:'1'},
   input:'\r\n',encoding:'utf8',timeout:20000})
 assert.equal(job.status,0,'不能运行'+name+'，请检查安装器的脚本和运行环境')
 assert.ok(job.stdout.includes(heading)&&job.stdout.includes(second),'未能读取'+name+'的本机输出')
}
check('查看今日用量','Codex Studio 用量','当前范围没有')
check('接续任务','没有可续接的本机会话','没有可续接的本机会话',true)
check('更新和备份','Codex Studio 更新和备份','固定引擎')
assert.deepEqual(fs.readdirSync(home).filter(s=>s.startsWith('sessions')),[])
console.log('三个实际命令入口已通过：用量、接续、更新和备份。')
