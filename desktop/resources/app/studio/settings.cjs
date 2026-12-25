'use strict'
// 下面的设置由宿主通过 openai/settings 绘制，作用域是当前 Studio 安装目录。
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto')
const bool=(title,description)=>({type:'boolean',title,description})
const num=(title,minimum,maximum,description)=>({type:'integer',title,minimum,maximum,description})
const models=['gpt-6.3-astra','gpt-6.2-astra','gpt-6.2-sol','gpt-6.1-terra','gpt-6.1-sol','gpt-6-astra','gpt-6-sol','gpt-6-luna','gpt-5.6-luna']
const pick=(title,entries,description)=>({type:'string',enum:entries,title,description})
const fields={
  dynamicBudget:bool('校准上下文用量','仅在完整前缀和工具预览都一致时，用上次的实际输入量替换旧段估算。不会更改模型上限。'),
  idleTrim:bool('长间隔后精简旧工具输出','默认关闭。只在新用户轮、旧工具未变且预计节省足够时缩短发送副本，保留本机原文。可能影响旧缓存。'),
  quotaFloor:num('剩余额度保护线（%）',0,100,'任一额度窗口低于或等于保护线，或未取得新鲜读数时，暂停自动订阅抽测。0 关闭保护。'),
  reduceIdleMemory:bool('后台空闲内存回收','仅在内存紧张、全部窗口在后台且空闲时，整理渲染进程工作集。需要用量统计来判断空闲；回到窗口时可能短暂停顿。'),
  historyIndex:bool('复用本机用量索引','仅缓存匿名计数和额度快照。文件有变化即重读，关闭后从原记录统计。'),
  routeMonitor:bool('路由与响应时间','随正常请求在本机记录模型标识、处理档位和时延。不启用自动换模。需要开启用量统计。'),
  routeIntervalMinutes:num('被动检查间隔（分钟）',1,1440,'应用运行期间定时核对过去 24 小时的本机记录，不发送测试请求。'),
  probeModel:pick('抽测目标模型',models,'仅用于独立合成题，不改变对话所选模型。可用性取决于订阅。'),
  lowerModel:pick('对照型号（可更改）',['none',...models],'目标模型返回该型号时提示疑似降档。none 取消指定对照，仍识别同系列 mini、nano。'),
  probeEffort:pick('抽测推理强度',['low','medium','high'],'仅对照同一套题型、模型和推理强度，默认低档。'),
  autoProbe:bool('自动订阅抽测（消耗额度）','默认关闭。开启后按设定间隔发送一份随机合成题，仅用 ChatGPT 订阅。不会发送聊天、项目或附件。'),
  probeEveryMinutes:num('订阅抽测间隔（分钟）',30,10080,'只在 Studio 应用服务运行时抽测。启用后先等待一个间隔，不补发错过的次数。'),
  probeDailyLimit:num('每日自动抽测上限',1,12,'失败也占用本机自动次数，避免网络异常时重复请求。手动抽测另行确认。'),
  usageStats:bool('后台用量统计','仅在本机保留逐响应的匿名计数。关闭后不再采集新记录。'),
  cacheDiagnostics:bool('缓存异常诊断','记录输入变化类别、请求间隔和短指纹，不记录正文。需要开启后台用量统计。'),
  usageRetentionDays:num('用量保留天数',1,365,'仅影响 Studio 的后台记录，不删除会话或账户历史。'),
  deduplicate:bool('缩短重复的工具结果','保留原文供需要时回读。不会跳过工具执行。'),
  incrementalDiff:bool('发送工具结果差异','仅在同源内容可逐字还原并确实缩短时生效。需要开启重复结果缩短。'),
  lazyInputs:bool('按需读取工具正文','复用已经归档的内容，减少本机进程间的重复传输。'),
  checkpointResume:bool('允许精简续接','默认仍打开原会话。预览并确认后才在新会话写入本机笔记。'),
  resumeIdleMinutes:num('间隔分钟数',1,43200,'与输入量门槛同时满足时推荐精简续接。'),
  resumeMinTokens:num('输入量门槛（Token）',1000,10000000,'用于精简续接建议和可选的旧工具精简，不会清空历史。'),
  checkStudioUpdates:bool('启动时检查 Studio 更新','从 GitHub 检查最新正式版，只有确认后才下载。'),
  autoBackup:bool('覆盖升级前自动备份','加密保存变动的配置和必要数据库，不包括完整聊天原件、附件或登录文件。'),
  backupRetention:num('保留备份份数',1,12,'仅在成功创建新快照后清理过期备份。')
}
const defaults={dynamicBudget:true,idleTrim:false,quotaFloor:10,reduceIdleMemory:true,historyIndex:true,routeMonitor:true,routeIntervalMinutes:15,probeModel:models[0],lowerModel:'gpt-6-luna',probeEffort:'low',
  autoProbe:false,probeEveryMinutes:360,probeDailyLimit:3,usageStats:true,cacheDiagnostics:true,usageRetentionDays:60,deduplicate:true,incrementalDiff:true,
  lazyInputs:true,checkpointResume:true,resumeIdleMinutes:180,resumeMinTokens:160000,
  checkStudioUpdates:true,autoBackup:true,backupRetention:3}
const group=(title,properties,tool,description)=>({kind:'group',title,items:[
  ...properties.map(property=>({kind:'property',property})),...(tool?[{kind:'tool',tool,description}]:[])
]})
const layout=[
 group('用量统计',['usageStats','usageRetentionDays','historyIndex','reduceIdleMemory'],'studio_usage','按日期、模型、服务档位与会话核对用量。'),
 group('路由与速度',['routeMonitor','routeIntervalMinutes','probeModel','lowerModel','probeEffort','autoProbe','probeEveryMinutes','probeDailyLimit','quotaFloor'],
   'studio_routes','检查模型标识、响应时间和能力趋势。被动检查不消耗额度。'),
 group('缓存与工具结果',['cacheDiagnostics','dynamicBudget','deduplicate','incrementalDiff','lazyInputs'],'studio_cache','分开查看净增长、旧前缀差额、校准误差和各间隔的实际命中率。'),
 group('任务续接',['checkpointResume','resumeIdleMinutes','resumeMinTokens','idleTrim'],'studio_resume','完整打开原会话，或预览一份精简笔记。'),
 group('更新和备份',['checkStudioUpdates','autoBackup','backupRetention'],'studio_updates','检查更新、核验快照、导出或回退上一版程序。')
]
const schema={type:'object',properties:fields,required:Object.keys(fields)}
const updateSchema={type:'object',properties:{set:{type:'object',properties:fields,minProperties:1,additionalProperties:false}},
  required:['set'],additionalProperties:false}
function valid(key,value){
  const field=fields[key]
  return Object.hasOwn(fields,key)&&(field.type==='boolean'?typeof value==='boolean':field.type==='string'?field.enum.includes(value):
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
module.exports={settings,change,fields,defaults,updateSchema,models}
