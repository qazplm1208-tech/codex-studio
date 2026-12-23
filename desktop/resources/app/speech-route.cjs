'use strict'
// 录音的去向由当前会话对应的 Codex 供应商决定。页面不能指定网络地址。
function gateway(value){
 let url
 try{url=new URL(value)}catch{throw Error('当前 API 供应商未提供可用的转写地址。')}
 const loopback=['localhost','127.0.0.1','[::1]'].includes(url.hostname)
 if((url.protocol!=='https:'&&!(url.protocol==='http:'&&loopback))||url.username||url.password||url.search||url.hash)
   throw Error('听写网关必须为本机或 HTTPS 地址，且不能带凭据、查询参数或片段。')
 return url
}
async function routeFor(b,choice,thread){
 const cwd=thread?.cwd
 const [cfg,requirements]=await Promise.all([
    b.rpc('config/read',cwd?{cwd}:{}),
    b.rpc('configRequirements/read',{})
 ])
 const c=cfg.config
 if(c.features?.in_app_dictation===false||requirements?.requirements?.featureRequirements?.in_app_dictation===false)
   throw Error('当前配置已关闭应用内听写。')
 if(choice==='local')return {mode:'local',label:'Windows 离线',binding:'local'}
 if(!['auto','clip'].includes(choice))throw Error('无法识别当前听写设置。')
 const [reply,list]=await Promise.all([
   b.rpc('account/read',{refreshToken:false},15000),b.rpc('modelProvider/list',{},15000)
 ])
 const account=reply.account
 const provider=thread?.modelProvider||c.model_provider||list.defaultProviderId||'openai'
 const entry=list.data.find(v=>v.id===provider)
 const workspace=reply.workspaceRouting?.chatgptAccountId||null
 const binding=JSON.stringify([provider,reply.userId,account?.type,workspace,account?.workspaceName])
 if(provider==='openai'&&(!entry||entry.settings?.type==='openai')&&!c.openai_base_url){
   const store=c.cli_auth_credentials_store||'file'
   if(!['file','keyring','auto'].includes(store))throw Error('当前登录状态无法用于独立听写进程，请选择 Windows 离线听写。')
   if(account?.type==='chatgpt'){
     if([c.chatgpt_base_url,reply.workspaceRouting?.backendOrigin].some(x=>x&&new URL(x).origin!=='https://chatgpt.com'))
       throw Error('当前使用自定义 ChatGPT 后端，已停止向其他服务发送录音。')
     return {mode:'chatgpt',streaming:choice==='auto',label:choice==='auto'?'Codex 流式':'Codex 整段',store,workspace,binding}
   }
   if(account?.type==='apiKey')return {mode:'openai',label:'OpenAI API',store,binding}
   throw Error('需要先登录 ChatGPT 或配置转写服务，也可在设置中选择 Windows 离线听写。')
 }
 if(!entry&&provider!=='openai')throw Error('当前会话的模型供应商不可用，录音不会发往其他服务。')
 if(entry?.settings?.type!=='customGateway'&&!(provider==='openai'&&c.openai_base_url))
    throw Error('当前供应商不支持兼容听写，请在设置中选择 Windows 离线听写。')
 const url=gateway(entry?.baseUrl||c.openai_base_url)
 // 不重用 ChatGPT 账号或 OpenAI API 凭据。鉴权由无密钥的本地代理或受信任网关完成。
 if(entry?.settings?.auth?.mode&&entry.settings.auth.mode!=='none'&&!['localhost','127.0.0.1','[::1]'].includes(url.hostname))
   throw Error('这个远程网关需要独立认证。请使用已完成鉴权的本机代理，或选用离线听写。')
 return {mode:'gateway',label:'API · '+url.host,endpoint:url.href,binding}
}
module.exports={routeFor,gateway}
