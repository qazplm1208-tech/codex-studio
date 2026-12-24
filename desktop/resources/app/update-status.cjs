'use strict'
// 更新状态不保存下载地址、会话信息或代理参数。手动操作由用户从本机入口发起。
const fs=require('node:fs'),path=require('node:path'),{spawn}=require('node:child_process')
const release=require('./studio-release.cjs')
const backup=require('./backup.cjs')
function json(p,max=24000){
 try{
  const s=fs.lstatSync(p)
  if(!s.isFile()||s.isSymbolicLink()||s.size>max)return {}
  return JSON.parse(fs.readFileSync(p,'utf8').replace(/^\uFEFF/,''))||{}
 }catch{return {}}
}
const safe=s=>typeof s==='string'?s.replace(/[\x00-\x1f\x7f-\x9f]/g,' ').slice(0,176):''
const time=n=>n&&Number.isFinite(+new Date(n))?new Date(n).toLocaleString('zh-CN',{hour12:false}):'暂无记录'
const show=v=>safe(v)||'暂无记录'
const labels={current:'已是最新版本',available:'有可用更新',http:'远端状态异常',network:'网络或代理异常',timeout:'连接超时',metadata:'发布信息不符',incomplete:'正式版附件不完整',download:'下载或验证失败',wizard:'已打开安装向导'}
function summary(root,store){
 const s=release.lastStatus(store),o=json(path.join(store,'official-source/last-check.json'))
 const cached=json(path.join(store,'official-source/latest.json'))
 const installed=json(path.join(root,'app/studio-version.json'))
 const state=json(path.join(root,'.codex-studio-install.json'),8*1024*1024)
 const hold=json(path.join(root,'update-hold.json'))
 const settings=json(path.join(root,'live-compact.json'))
 const lines=['# Codex Studio 更新和备份','',
   'Studio '+release.CURRENT+' · 0.177.4 固定引擎 · 启动检查'+(release.enabled(root)?'开启':'关闭'),
   'GitHub 上次检查：'+time(s.checked)+'；上次成功：'+time(s.lastSuccess),
   '检查结果：'+(Object.hasOwn(labels,s.result)?labels[s.result]:'暂无记录')+'；最近发现的正式版：'+show(s.latest)]
 if(s.reason)lines.push('上次问题：'+show(s.reason))
 lines.push('','OpenAI 官方窗口：'+show(installed.version)+'；本机已缓存原包：'+show(cached.version),
   '上次联网确认：'+time(o.success)+'；最近状态：'+show(o.note))
 if(hold.version)lines.push('已暂停界面 '+show(hold.version)+'：'+show(hold.reason)+'。可在备用窗口的设置中手动检查。')
 lines.push('','可回退的 Studio 版本：'+(state.rollbackVersion?show(state.rollbackVersion):'无'),
  '升级前增量备份：'+(settings.autoBackup===false?'已关闭':'开启')+' · 保留 '+(Math.min(12,Math.max(1,Math.trunc(settings.backupRetention)||3)))+' 份')
 return lines.join('\n')
}
function launch(root,file,args){
 const env={...process.env}
 for(const k of ['ELECTRON_RUN_AS_NODE','NODE_OPTIONS','NODE_PATH','CODEX_STUDIO_CHECKPOINT_IMPORT'])delete env[k]
 return new Promise((ok,bad)=>{
  const job=spawn(path.join(root,file),args,{cwd:root,detached:true,stdio:'ignore',env,windowsHide:true})
  job.once('spawn',()=>{job.unref();ok()})
  job.once('error',()=>bad(Error('未能打开指定程序，请检查安装目录。')))
 })
}
async function menu(root,store,ask){
 console.log(summary(root,store))
 const dest=backup.location(root)
 let rows=[]
 try{rows=backup.inspect(root,dest)}catch{console.log('快照清单无法读取，请检查本机用户和备份目录。')}
 if(rows.length){
   console.log('本机加密备份目录：'+dest)
   for(const [i,r] of rows.entries())console.log((i+1)+'. '+time(r.created)+' · '+safe(r.version)+' · '+r.count+' 文件，新增 '+(r.newBytes/1048576).toFixed(2)+' MiB，复用 '+(r.reused/1048576).toFixed(2)+' MiB')
 }
 if(!ask)return
 const choice=await ask('1 检查 GitHub / 2 核验备份 / 3 导出备份 / 4 回退上一版程序 / 回车返回：')
 if(choice==='1'){await launch(root,'desktop/Codex Studio.exe',['--studio-check-now']);return true}
 if(choice==='4'){
   if(!json(path.join(root,'.codex-studio-install.json'),8*1024*1024).rollbackVersion){console.log('此安装没有保留上一版。');return}
   console.log('正在打开独立的回退确认，须先退出 Studio。不会还原或覆盖聊天。')
   await launch(root,'StudioRollback.exe',[])
   return true
 }
 if(['2','3'].includes(choice)){
   const item=rows[Number(await ask('备份序号：'))-1]
   if(!item){console.log('编号无效。');return}
   if(choice==='3'&&await ask('将在私有目录导出明文配置和数据库，不覆盖正在使用的数据。输入“确认”继续：')!=='确认')return
   const result=backup.inspect(root,dest,item.id,choice==='3'?'export':'verify')
   console.log('校验通过：'+result.count+' 个文件。'+(result.target?'已导出到 '+result.target:''))
   await ask('回车返回。')
 }
}
module.exports={summary,menu}
