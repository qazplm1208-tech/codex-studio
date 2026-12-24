'use strict'
// 下面的设置由宿主通过 openai/settings 绘制，作用域是当前 Studio 安装目录。
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto')
const bool=(title,description)=>({type:'boolean',title,description})
const num=(title,minimum,maximum,description)=>({type:'integer',title,minimum,maximum,description})
const fields={
  usageStats:bool('后台用量统计','仅在本机保留逐响应的匿名计数。关闭后不再采集新记录。'),
  cacheDiagnostics:bool('缓存异常诊断','记录输入变化类别、请求间隔和短指纹，不记录正文。需要开启后台用量统计。'),
  usageRetentionDays:num('用量保留天数',1,365,'仅影响 Studio 的后台记录，不删除会话或账户历史。'),
  deduplicate:bool('缩短重复的工具结果','保留原文供需要时回读。不会跳过工具执行。'),
  incrementalDiff:bool('按行发送差异','仅在同源内容可逐字还原并确实缩短时生效。需要开启重复结果缩短。'),
  lazyInputs:bool('按需读取工具正文','复用已经归档的内容，减少本机进程间的重复传输。'),
  checkpointResume:bool('允许精简续接','默认仍打开原会话。预览并确认后才在新会话写入本机笔记。'),
  resumeIdleMinutes:num('间隔分钟数',1,43200,'与输入量门槛同时满足时推荐精简续接。'),
  resumeMinTokens:num('输入量门槛（Token）',1000,10000000,'仅影响推荐，不会提前压缩或清空历史。'),
  checkStudioUpdates:bool('启动时检查 Studio 更新','从 GitHub 检查最新正式版，只有确认后才下载。'),
  autoBackup:bool('覆盖升级前自动备份','加密保存变动的配置和必要数据库，不包括完整聊天原件、附件或登录文件。'),
  backupRetention:num('保留备份份数',1,12,'仅在成功创建新快照后清理过期备份。')
}
const defaults={usageStats:true,cacheDiagnostics:true,usageRetentionDays:60,deduplicate:true,incrementalDiff:true,
  lazyInputs:true,checkpointResume:true,resumeIdleMinutes:180,resumeMinTokens:160000,
  checkStudioUpdates:true,autoBackup:true,backupRetention:3}
const group=(title,properties,tool,description)=>({kind:'group',title,items:[
  ...properties.map(property=>({kind:'property',property})),...(tool?[{kind:'tool',tool,description}]:[])
]})
const layout=[
 group('用量统计',['usageStats','usageRetentionDays'],'studio_usage','按日期、模型、服务档位与会话核对用量。'),
 group('缓存与工具结果',['cacheDiagnostics','deduplicate','incrementalDiff','lazyInputs'],'studio_cache','定位零命中与低命中，检查每次压缩的共同前缀。'),
 group('任务续接',['checkpointResume','resumeIdleMinutes','resumeMinTokens'],'studio_resume','完整打开原会话，或预览一份精简笔记。'),
 group('更新和备份',['checkStudioUpdates','autoBackup','backupRetention'],'studio_updates','检查更新、核验快照、导出或回退上一版程序。')
]
const schema={type:'object',properties:fields,required:Object.keys(fields)}
const updateSchema={type:'object',properties:{set:{type:'object',properties:fields,minProperties:1,additionalProperties:false}},
  required:['set'],additionalProperties:false}
function valid(key,value){
  const field=fields[key]
  return Object.hasOwn(fields,key)&&(field.type==='boolean'?typeof value==='boolean':
    Number.isSafeInteger(value)&&value>=field.minimum&&value<=field.maximum)
}
function read(root){
  const file=path.join(root,'live-compact.json')
  const stat=fs.lstatSync(file)
  if(!stat.isFile()||stat.isSymbolicLink()||stat.size>32768)throw Error('当前安装目录的设置文件不可用。')
  const bytes=fs.readFileSync(file)
  const all=JSON.parse(bytes.toString('utf8').replace(/^\uFEFF/,''))
  if(!all||typeof all!=='object'||Array.isArray(all))throw Error('Studio 设置不是有效的对象。')
  const values=Object.fromEntries(Object.keys(fields).map(k=>[k,valid(k,all[k])?all[k]:defaults[k]]))
  return {file,bytes,all,values}
}
function settings(root){
  return {schema,values:read(root).values,layout}
}
function change(root,set){
  if(!set||typeof set!=='object'||Array.isArray(set)||!Object.keys(set).length||
    Object.entries(set).some(([k,v])=>!valid(k,v)))throw Error('设置名称、类型或取值范围不正确。')
  const {file,bytes,all}=read(root)
  const temp=file+'.'+crypto.randomUUID()+'.tmp'
  try{
    const data=Buffer.from(JSON.stringify({...all,...set},null,2)+'\n')
    if(data.length>32768)throw Error('当前设置文件过大，未保存。')
    fs.writeFileSync(temp,data,{flag:'wx'})
    if(!read(root).bytes.equals(bytes))throw Error('其他窗口已更新设置，请刷新后再保存。')
    fs.renameSync(temp,file)
  }finally{if(fs.existsSync(temp))fs.unlinkSync(temp)}
  return {values:read(root).values}
}
module.exports={settings,change,fields,defaults,updateSchema}
