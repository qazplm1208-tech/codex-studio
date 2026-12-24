'use strict'
// 在独立、非持久的网络会话中使用系统代理。重定向只上报地址，由更新器逐跳核验后重新发起。
const {Readable}=require('node:stream')
function transport({session,net}){
 let route
 return async function request(url,options){
   if(options.method!=='GET'||options.redirect!=='manual'||options.credentials!=='omit'||new URL(url).protocol!=='https:')
     throw Error('不支持的更新请求。')
   if(!route)route=(async()=>{
     const isolated=session.fromPartition('studio-update-public',{cache:false})
     await isolated.setProxy({mode:'system'})
     return isolated
   })()
   let s
   try{s=await route}catch(e){route=null;throw e}
   const signal=options.signal
   if(signal.aborted)throw Error('已取消更新。')
   return new Promise((resolve,reject)=>{
      const q=net.request({url,method:'GET',session:s,redirect:'manual',credentials:'omit',useSessionCookies:false})
      let finished=false
      function clear(){signal.removeEventListener('abort',abort)}
      function fail(){
        clear()
        if(!finished)reject(Error('无法读取 GitHub 更新服务。'))
        finished=true
      }
      function abort(){fail();q.abort()}
      signal.addEventListener('abort',abort,{once:true})
      q.on('login',(_info,callback)=>callback())
      q.on('error',fail)
      q.once('redirect',(status,_method,location)=>{
         clear()
         if(finished)return
         if(![301,302,303,307,308].includes(status)||!location){fail();return}
         finished=true
         resolve(new Response(null,{status,headers:{location}}))
         // 不调用 followRedirect。安全来源检查在 studio-release.cjs 中执行。
      })
      q.once('response',message=>{
         if(finished){q.abort();return}
         try{
           const status=message.statusCode
           if(status!==200){fail();q.abort();return}
           const len=message.headers['content-length']
           const headers={}
           if(len!==undefined)headers['content-length']=String(Array.isArray(len)?len[0]:len)
           const stream=message instanceof Readable?message:new Readable().wrap(message)
           const response=new Response(Readable.toWeb(stream),{status,headers})
           message.once('end',clear)
           message.once('close',clear)
           message.on('error',fail)
           finished=true
           resolve(response)
         }catch{abort()}
      })
      for(const [name,value] of Object.entries(options.headers||{})){
        if(['user-agent','accept','x-github-api-version'].includes(name.toLowerCase()))q.setHeader(name,value)
      }
      q.setHeader('Cache-Control','no-store')
      q.end()
   })
 }
}
module.exports={transport}
