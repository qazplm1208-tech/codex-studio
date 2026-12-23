'use strict'
const readline=require('node:readline')
const {Vault,isThread}=require('./vault.cjs')
const {Projector}=require('./project.cjs')
const release=require('./release.cjs')
const home=process.env.CODEX_STUDIO_LC_HOME
const v=new Vault(home)
const projector=new Projector(v,()=>release.current(home))
const input=readline.createInterface({input:process.stdin,crlfDelay:Infinity})
async function run(){
 for await(const line of input){
    let reply={},query
    try{
      if(line.length>24*1024*1024)throw Error('输入过长')
      query=JSON.parse(line)
      reply=await projector.request(query)
    }catch{
      if(isThread(query?.thread)){
        try{
          v.ensure(query.thread)
          v.set('UPDATE state SET last=?,grantData=NULL,modified=? WHERE thread=?',JSON.stringify({at:Date.now(),reason:'归档或策略运行异常，本次使用完整原文',fault:true,saved:0}),Date.now(),query.thread)
        }catch{}
      }
      reply={}
    }
    process.stdout.write(JSON.stringify(reply)+'\n')
 }
}
run().catch(()=>{process.exitCode=1}).finally(()=>{projector.close();v.close()})
