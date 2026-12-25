'use strict'
// Studio 的 MCP Apps 本地标准输入服务。所有工具仅供应用界面使用，不向模型提供工具或提示词。
const fs=require('node:fs'),os=require('node:os'),path=require('node:path'),readline=require('node:readline')
const {version}=require('../package.json')
const {settings,change,updateSchema}=require('./settings.cjs')
const mimeType='text/html;profile=mcp-app'
const uri='ui://codex-studio/'+version+'/workspace'
const title='Codex Studio'
const root=path.resolve(__dirname,'../../../..')
const icons=[{mimeType:'image/svg+xml',sizes:['any'],src:'data:image/svg+xml;base64,'+Buffer.from(
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" fill="none" stroke="#80808a" stroke-width="2.6" stroke-linecap="round"><path d="M5 23a13 13 0 1 1 22 0M9 25h14M16 18l6-7"/><circle cx="16" cy="18" r="1.7"/></svg>').toString('base64')}]
const info={name:'codex-studio',title,version,description:'本机用量、路由检测、缓存诊断、任务续接与版本管理',icons}
const settingsSpec={readTool:'studio_settings_read',updateTool:'studio_settings_update'}
const resource={uri,name:'studio-workspace',title,mimeType,description:'Studio 本机用量和维护'}
const object={type:'object'},empty={type:'object',properties:{},additionalProperties:false}
const resultSchema={type:'object',properties:{values:object},required:['values']}
const tool=(name,title,inputSchema=empty,extra={})=>{
 const {view,outputSchema,write=false,network=false,destructive=false}=extra
 return {name,title,description:title,inputSchema,...(outputSchema?{outputSchema}:{}),
   annotations:{title,readOnlyHint:!write,destructiveHint:destructive,openWorldHint:network},
   _meta:{ui:{visibility:['app'],...(view?{resourceUri:uri}:{})},
     ...(view==='home'?{'openai/ui':{entrypoints:[{type:'global'}]}}:{})}}
}
const str=(maxLength=64)=>({type:'string',maxLength})
const req=(properties,required=[])=>({type:'object',properties,required,additionalProperties:false})
const opt={type:'boolean'}
const views={studio_home:'home',studio_usage:'home',studio_routes:'routes',studio_cache:'cache',studio_resume:'resume',studio_updates:'updates'}
const routeParams=req({range:{type:'string',enum:['1h','6h','24h','7d','30d']},
  role:{type:'string',enum:['all','main','agents','compaction']},model:str(72),thread:str(32)})
const fields={
 studio_query:req({view:{type:'string',enum:['usage','tasks','preview','status','snapshots','verify']},
   period:str(),from:str(10),to:str(10),build:str(),thread:str(32),family:opt,detail:str(),page:{type:'integer',minimum:0,maximum:30000},
   search:str(112),confirmed:opt,backup:str(44)},['view']),
 studio_open:req({thread:str(32)},['thread']),
 studio_continue:req({thread:str(32),confirmed:opt,digest:str(),accept:opt},['thread','digest','accept']),
 studio_export:req({backup:str(44),accept:opt},['backup','accept']),
 studio_upgrade:req({version:str(28),accept:opt},['version','accept']),
 studio_rollback:req({version:str(28),accept:opt},['version','accept']),
 studio_cancel:req({id:str()},['id'])
}
const tools=[
 tool('studio_home',title,empty,{view:'home'}),
 tool('studio_usage','查看用量',empty,{view:'usage'}),
 tool('studio_routes','路由与速度',empty,{view:'routes'}),
 tool('studio_route_read','读取本机路由观测',routeParams),
 tool('studio_route_scan','核对已有模型标识',routeParams,{write:true}),
 tool('studio_probe_once','确认后发送一份订阅合成题',req({accept:opt,model:str(72),effort:str(16),quotaAck:str(12)},['accept','model','effort']),{write:true,network:true}),
 tool('studio_clear_index','只移除本机可再生成的用量索引',req({accept:opt},['accept']),{write:true}),
 tool('studio_cache','查看缓存诊断',empty,{view:'cache'}),
 tool('studio_resume','接续任务',empty,{view:'resume'}),
 tool('studio_updates','更新和备份',empty,{view:'updates'}),
 tool(settingsSpec.readTool,'读取 Studio 设置',empty,{outputSchema:{type:'object',properties:{schema:object,values:object,
   layout:{type:'array',items:object}},required:['schema','values']}}),
 tool(settingsSpec.updateTool,'保存 Studio 设置',updateSchema,{outputSchema:resultSchema,write:true}),
 tool('studio_query','读取本机用量、任务或备份',fields.studio_query),
 tool('studio_open','打开完整原会话',fields.studio_open,{write:true}),
 tool('studio_continue','创建已确认的精简续接笔记',fields.studio_continue,{write:true}),
 tool('studio_export','将已确认的备份导出至新目录',fields.studio_export,{write:true}),
 tool('studio_check','检查 GitHub 正式版',empty,{network:true}),
 tool('studio_upgrade','下载并核验已确认的版本',fields.studio_upgrade,{write:true,network:true}),
 tool('studio_rollback','退出后回退已确认的程序版本',fields.studio_rollback,{write:true,destructive:true}),
 tool('studio_cancel','取消尚未执行的回退或下载',fields.studio_cancel,{write:true})
]
function page(){
 const read=name=>fs.readFileSync(path.join(__dirname,name),'utf8')
 const code=read('ui.js').replace('/* STUDIO_REPORT */',()=>read('report.js')).replace('/* STUDIO_ACTIONS */',()=>read('actions.js'))
   .replace('/* STUDIO_ROUTES */',()=>read('chart.js')+'\n'+read('cache-view.js')+'\n'+read('route-page.js'))
   .replaceAll('__STUDIO_VERSION__',version).replace(/\r\n?/g,'\n')
 const hash=require('node:crypto').createHash('sha256').update(code).digest('base64')
 return read('index.html').replaceAll('__STUDIO_VERSION__',version)
   .replace('/* STUDIO_STYLE */',()=>read('ui.css')).replace('/* STUDIO_SCRIPT */',()=>code).replace('__STUDIO_HASH__',hash)
}
function result(data){
 const value={content:[],structuredContent:data}
 if(Buffer.byteLength(JSON.stringify(value))>640*1024)throw Error('结果较多，请缩短查询日期。')
 return value
}
function validate(schema,args){
 if(!args||typeof args!=='object'||Array.isArray(args)||(schema.required||[]).some(k=>!Object.hasOwn(args,k)))return false
 for(const [k,v] of Object.entries(args)){
   if(!Object.hasOwn(schema.properties,k))return false
   const p=schema.properties[k]
   if(p.type==='integer'?!Number.isSafeInteger(v)||v<p.minimum||v>p.maximum:typeof v!==p.type)return false
   if(p.type==='string'&&(v.length>p.maxLength||p.enum&&!p.enum.includes(v)))return false
 }
 return true
}
function context(base=root){
 const home=process.env.CODEX_HOME||path.join(os.homedir(),'.codex')
 return {root:base,home,sqlite:process.env.CODEX_SQLITE_HOME||home,local:process.env.LOCALAPPDATA,version,
   store:path.join(process.env.LOCALAPPDATA,'CodexPinned-0.177.4')}
}
async function call(ctx,name,args){
 const d=tools.find(t=>t.name===name)
 if(!d||!validate(d.inputSchema,args))throw Error('不支持的操作或界面参数。')
 if(name===settingsSpec.readTool){
   const data=settings(ctx.root)
   const last=require('./routes.cjs').brief(ctx,data.values)
   if(last){
     const stamp=new Date(last.at).toLocaleString('zh-CN',{hour12:false})
     const summary='自动检查 '+stamp+' · 过去 24 小时：'+last.known+' / '+last.total+' 条有返回标识，'+last.mismatch+' 条不同，'+last.lower+' 条疑似降档。'
     data.layout=data.layout.map(group=>({...group,items:group.items.map(item=>
       item.tool==='studio_routes'?{...item,description:summary}:item)}))
   }
   const grade=require('./quota.cjs').current(ctx,data.values)
   const memory=require('./routes.cjs').memoryStatus(ctx)
   if(memory){
     data.memory=memory
   }
   if(grade.low||data.values.autoProbe&&grade.blocked){
     const msg=require('./quota.cjs').warning(grade)
     data.layout=data.layout.map(group=>({...group,items:group.items.map(item=>
       item.tool==='studio_usage'?{...item,description:msg}:item)}))
   }
   return data
 }
 if(name===settingsSpec.updateTool){
   const previous=settings(ctx.root).values
   const values=change(ctx.root,args.set)
   const changed=Object.fromEntries(Object.entries(args.set).filter(([key,v])=>v!==previous[key]))
   try{require('./routes.cjs').rearm(ctx,changed)}catch{}
   return values
 }
 if(Object.hasOwn(views,name))return {route:views[name],version}
 return require('./operations.cjs').execute(ctx,name,args)
}
function create(ctx){
 const capabilities={tools:{},resources:{},experimental:{'openai/settings':settingsSpec}}
 return async function receive(req){
   if(!req||typeof req!=='object'||!Object.hasOwn(req,'id'))return
   const frame={jsonrpc:'2.0',id:req.id}
   const params=req.params||{}
   try{
     switch(req.method){
      case 'initialize':return {...frame,result:{protocolVersion:['2025-11-25','2025-06-18','2025-03-26','2024-11-05'].includes(params.protocolVersion)?params.protocolVersion:'2025-11-25',
        capabilities,serverInfo:info}}
      case 'server/discover':return {...frame,result:{resultType:'complete',ttlMs:0,cacheScope:'private',supportedVersions:['2026-07-28'],
        _meta:{'io.modelcontextprotocol/serverInfo':info},capabilities:{tools:{},resources:{},extensions:{'openai/settings':settingsSpec}}}}
      case 'ping':return {...frame,result:{}}
      case 'tools/list':return {...frame,result:{tools}}
      case 'resources/list':return {...frame,result:{resources:[resource]}}
      case 'resources/templates/list':return {...frame,result:{resourceTemplates:[]}}
      case 'resources/read':
       if(params.uri!==uri)return {...frame,error:{code:-32002,message:'未找到该本机资源。'}}
       return {...frame,result:{contents:[{uri,mimeType,text:page(),_meta:{ui:{prefersBorder:false,
        csp:{connectDomains:[],resourceDomains:[]}}}}]}}
      case 'tools/call':return {...frame,result:result(await call(ctx,params.name,params.arguments??{}))}
      default:return {...frame,error:{code:-32601,message:'未提供此方法。'}}
     }
   }catch(err){
     const message=/^[\u4e00-\u9fff]/.test(err?.message)?err.message.slice(0,170):'本机操作未完成，请检查配置和文件状态。'
     return req.method==='tools/call'?{...frame,result:{isError:true,content:[{type:'text',text:message}]}}:
       {...frame,error:{code:-32603,message}}
   }
 }
}
if(require.main===module){
 const ctx=context()
 const receive=create(ctx)
 let stopScan
 const input=readline.createInterface({input:process.stdin,crlfDelay:Infinity})
 process.stdout.on('error',()=>process.exit(0))
 input.on('line',async line=>{
   let req
   try{req=JSON.parse(line)}catch{return}
   if(req.method==='tools/call'&&line.length>32768)req.params={}
   if(!stopScan&&(req.method==='initialize'||req.method==='server/discover'))stopScan=require('./routes.cjs').start(ctx)
   const response=await receive(req)
   if(response)process.stdout.write(JSON.stringify(response)+'\n')
 })
 input.on('close',()=>{stopScan?.();process.exit(0)})
}
module.exports={create,context,call,tools,page,uri,version}
