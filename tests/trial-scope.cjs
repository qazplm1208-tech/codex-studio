'use strict'
// 只回收本进程创建且身份仍匹配的私有试验目录。不认领、遍历或按时间清扫既有 .tmp。
const fs=require('node:fs'),path=require('node:path')
const tmp=path.join(__dirname,'.tmp')
const owners=new Map()
const programs=new Map()
const keep=process.env.STUDIO_KEEP_TEST_FIXTURES==='1'
let registered=false
let createdRoot

function identity(file,dir=true){
  const st=fs.lstatSync(file,{bigint:true})
  if(st.isSymbolicLink()||!(dir?st.isDirectory():st.isFile())||!st.ino||
    path.relative(file,fs.realpathSync.native(file))!=='')throw Error('试验路径包含链接或文件类型异常')
  return [st.dev,st.ino,st.birthtimeNs].join(':')
}
function checkParent(){
  if(!fs.existsSync(tmp)) {
    try{fs.mkdirSync(tmp);createdRoot=identity(tmp)}catch(e){if(e.code!=='EEXIST')throw e}
  }
  identity(tmp)
}
function trialPath(folder){
  checkParent()
  const absolute=path.resolve(folder),rel=path.relative(tmp,absolute)
  if(!rel||rel==='..'||rel.startsWith('..'+path.sep)||path.isAbsolute(rel))throw Error('只允许使用独立的测试目录')
  identity(absolute,fs.lstatSync(absolute).isDirectory())
  return absolute
}
function parentScope(){
  checkParent()
  const spec=process.env.STUDIO_TEST_SLOT
  if(!spec)return tmp
  const [name,id,...more]=spec.split('/')
  if(!/^suite-[a-zA-Z0-9]{6}$/.test(name)||!id||more.length)throw Error('无效的试验槽')
  const slot=path.join(tmp,name)
  if(identity(slot)!==id)throw Error('批次目录已被替换')
  return slot
}
function makeTrial(prefix){
  if(typeof prefix!=='string'||!/^[a-zA-Z0-9_-]{1,90}$/.test(prefix))throw Error('试验名称须为单个普通名称')
  const home=parentScope()
  const dir=fs.mkdtempSync(path.join(home,prefix+'-'))
  owners.set(dir,{id:identity(dir),home,homeId:identity(home),tmpId:identity(tmp)})
  if(!registered){
    registered=true
    process.once('exit',()=>{
      for(const folder of [...owners.keys()].reverse()){
        try{releaseTrial(folder)}
        catch(e){
          console.error('未能安全回收试验目录：'+folder+'（'+(e.code||e.message)+'）')
          if(!process.exitCode)process.exitCode=1
        }
      }
      // 不碰已有父目录；并行试验仍在使用时也不尝试递归清理。
      if(createdRoot&&!keep){
        try{if(identity(tmp)===createdRoot)fs.rmdirSync(tmp)}
        catch(e){if(!['ENOENT','ENOTEMPTY','EEXIST'].includes(e.code))console.warn('测试根目录已变化或仍被占用，已保留。')}
      }
    })
    for(const [name,code] of [['SIGINT',130],['SIGTERM',143]]){
      if(!process.listenerCount(name))process.once(name,()=>process.exit(code))
    }
  }
  return dir
}
function recordTestProgram(file){
  const target=trialPath(file)
  if(path.extname(target)!=='.exe'||![...owners.keys()].some(p=>target.startsWith(p+path.sep)))throw Error('未登记的测试程序目录')
  programs.set(target,identity(target,false))
}
function releaseTrial(dir){
  const own=owners.get(dir)
  if(!own)throw Error('不会回收非本次创建的目录')
  owners.delete(dir)
  if(keep)return
  if(identity(tmp)!==own.tmpId||path.dirname(dir)!==own.home||
    identity(own.home)!==own.homeId)throw Error('试验父目录身份不一致')
  try{
    if(identity(dir)!==own.id)throw Error('试验目录已被替换')
    if(fs.existsSync(path.join(dir,'.preserve')))throw Error('试验目录已标记保留')
    for(const [file,key] of programs){
      if(!file.startsWith(dir+path.sep))continue
      programs.delete(file)
      try{
        if(identity(file,false)!==key)throw Error('测试程序已被替换')
      }catch(e){if(e.code!=='ENOENT')throw e}
    }
    // rm 不跟随内部软链接；文件被短暂占用时等待子进程退出，仍失败则显式报告。
    fs.rmSync(dir,{recursive:true,maxRetries:6,retryDelay:100})
  }catch(e){
    if(own.home!==tmp&&identity(own.home)===own.homeId){
      try{fs.writeFileSync(path.join(own.home,'.preserve'),'保留本次异常目录',{flag:'wx'})}catch{}
    }
    throw e
  }
}
// 外层为每个子进程单独分配目录。即使子进程超时、被终止或自身来不及收尾，外层仍能回收。
function withTestSlot(env,run){
  const slot=makeTrial('suite')
  try{
    return run({...env,STUDIO_TEST_SLOT:path.basename(slot)+'/'+owners.get(slot).id})
  }finally{releaseTrial(slot)}
}
module.exports={makeTrial,trialPath,recordTestProgram,releaseTrial,withTestSlot}
