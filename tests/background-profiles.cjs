'use strict'
// 只在本次试验槽内创建独立宿主、回环网页和替身目录；只终止自己刚启动的子进程。
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path')
const http=require('node:http'),cp=require('node:child_process')
const {once}=require('node:events'),{createInterface}=require('node:readline')
const {setTimeout:pause}=require('node:timers/promises')
const {Runtime}=require('./rust-runtime-kit.cjs')
const lab=new Runtime('web-b22',{backgroundWeb:true}),env={...lab.env}
for(const k of ['ProgramFiles','ProgramFiles(x86)','ProgramW6432','ProgramData'])if(process.env[k])env[k]=process.env[k]
const options={cwd:lab.root,env,windowsHide:true,stdio:['pipe','pipe','pipe']}
const profiles=()=>fs.readdirSync(lab.dir).filter(n=>n.startsWith('StudioWeb-'))
const protectedName=/^StudioWeb-B22-[a-f0-9]{32}$/
const toggle=on=>lab.command(['revision',on?'on':'off','B22'])
const elapsed=start=>Math.round(performance.now()-start)
async function gone(dir){
  for(let i=0;i<200&&fs.existsSync(dir);i++)await pause(30)
  assert.ok(!fs.existsSync(dir),'本次独立配置未随会话释放')
}
function size(dir){
  let files=0,bytes=0
  for(const e of fs.readdirSync(dir,{withFileTypes:true})){
    const p=path.join(dir,e.name)
    assert.ok(!e.isSymbolicLink())
    if(e.isDirectory()){
      const s=size(p);files+=s.files;bytes+=s.bytes
    }else{files++;bytes+=fs.statSync(p).size}
  }
  return {files,bytes}
}
function worker(){
  const p=cp.spawn(lab.exe,['background'],options),ended=once(p,'exit')
  const lines=createInterface({input:p.stdout})[Symbol.asyncIterator]()
  async function call(action,args={}){
    p.stdin.write(JSON.stringify({scope:'web',owner:'1'.repeat(32),args:{scope:'web',action,...args}})+'\n')
    const result=await lines.next()
    assert.ok(!result.done,'隔离宿主意外退出')
    return JSON.parse(result.value)
  }
  async function open(url,on){
    const before=new Set(profiles()),start=performance.now()
    const r=await call('open',{url})
    assert.ok(r.ok,JSON.stringify(r).slice(0,180))
    assert.equal(r.data.title,'独立合成页')
    const delta=profiles().filter(n=>!before.has(n))
    assert.equal(delta.length,1)
    assert.equal(protectedName.test(delta[0]),on,'实际临时目录与本次打开时的回退状态不符')
    return {dir:path.join(lab.dir,delta[0]),openMs:elapsed(start)}
  }
  async function stop(hard=false){
    if(p.exitCode===null&&p.signalCode===null){
      if(hard)assert.ok(p.kill())
      else p.stdin.end()
    }
    await ended
  }
  return {call,open,stop}
}
async function measure(url,on,hard){
  const w=worker()
  try{
    const {dir,openMs}=await w.open(url,on)
    const start=performance.now()
    if(!hard)assert.ok((await w.call('close')).ok)
    await w.stop(hard)
    if(hard&&!on){
      await pause(1000)
      const stat=size(dir)
      assert.ok(stat.files>0&&stat.bytes>0,'未复现强制终止遗留')
      return {on,hard,openMs,residual:1,...stat}
    }
    await gone(dir)
    return {on,hard,openMs,releaseMs:elapsed(start),residual:0,files:0,bytes:0}
  }finally{await w.stop()}
}
async function protections(){
  // 单独启动所有者验证边界：协议只有启动标识，不传入任何可用于删除的路径。
  const target=path.join(lab.dir,'测试替身')
  fs.mkdirSync(target)
  const sentinel=path.join(target,'保留.txt')
  fs.writeFileSync(sentinel,'不可修改',{flag:'wx'})
  const alias=path.join(lab.dir,'临时上级联接')
  fs.symlinkSync(target,alias,'junction')
  try{
    const invoke=(args,input,vars=env)=>cp.spawnSync(lab.exe,args,{...options,env:vars,input,timeout:8000})
    for(const r of [
      invoke(['--studio-web-owner',target],'B22\n'),
      invoke(['--studio-web-owner'],target+'\n'),
      invoke(['--studio-web-owner'],'B22\n',{...env,TEMP:alias,TMP:alias})
    ]){
      assert.ok(!r.error&&r.status!==0&&!r.stdout.length,'不得接受路径、伪造握手或联接上级')
    }
    assert.deepEqual(fs.readdirSync(target),['保留.txt'])
  }finally{fs.unlinkSync(alias)}
  for(const mode of ['junction','hardlink','locked','extra','transient']){
    const p=cp.spawn(lab.exe,['--studio-web-owner'],options),ended=once(p,'exit')
    let fd,link
    try{
      p.stdin.write('B22\n')
      let reply=Buffer.alloc(0)
      for await(const part of p.stdout){
        reply=Buffer.concat([reply,part])
        if(reply.length>=40)break
      }
      assert.equal(reply.length,40)
      const token=reply.subarray(0,32).toString()
      assert.match(token,/^[a-f0-9]{32}$/)
      const dir=path.join(lab.dir,'StudioWeb-B22-'+token),tmp=path.join(dir,'tmp')
      for(const entry of [dir,tmp]){
        assert.throws(()=>fs.renameSync(entry,entry+'-替换'),e=>['EBUSY','EPERM','EACCES'].includes(e.code),'运行中不能换走本次入口')
      }
      const file=path.join(tmp,'占位')
      fs.writeFileSync(file,'仍在使用',{flag:'wx'})
      if(mode==='junction'){
        link=path.join(tmp,'连接');fs.symlinkSync(target,link,'junction')
      }else if(mode==='hardlink')fs.linkSync(sentinel,path.join(tmp,'硬链接'))
      else if(mode==='extra')fs.mkdirSync(path.join(dir,'未知用途'))
      else fd=fs.openSync(file,'r')
      p.stdin.end()
      if(mode==='transient'){await pause(70);fs.closeSync(fd);fd=undefined}
      const [code]=await ended
      if(mode==='transient'){
        assert.equal(code,0);await gone(dir)
      }else{
        assert.notEqual(code,0)
        assert.equal(fs.readFileSync(file,'utf8'),'仍在使用')
        if(link)assert.ok(fs.lstatSync(link).isSymbolicLink())
        if(mode==='hardlink')assert.equal(fs.statSync(sentinel).nlink,2)
      }
      assert.equal(fs.readFileSync(sentinel,'utf8'),'不可修改')
    }finally{
      if(fd!==undefined)fs.closeSync(fd)
      p.stdin.end();await ended
      if(link&&fs.existsSync(link)&&fs.lstatSync(link).isSymbolicLink())fs.unlinkSync(link)
    }
  }
}
async function main(){
  let failedDir
  const server=http.createServer((req,res)=>{
    if(req.url==='/failure'){
      failedDir=profiles().find(n=>protectedName.test(n))
      res.writeHead(200,{'content-disposition':'attachment; filename=example.bin','content-type':'application/octet-stream'})
      res.end('测试');return
    }
    res.writeHead(200,{'content-type':'text/html; charset=utf-8'})
    res.end('<!doctype html><title>独立合成页</title><button>测试</button>')
  })
  await new Promise(ok=>server.listen(0,'127.0.0.1',ok))
  const url='http://127.0.0.1:'+server.address().port+'/'
  try{
    const rows=[await measure(url,true,false)]
    const failed=worker()
    try{
      assert.equal((await failed.call('open',{url:url+'failure'})).ok,false)
      assert.ok(failedDir,'失败样本没有实际创建隔离配置')
      await gone(path.join(lab.dir,failedDir))
    }finally{await failed.stop()}
    toggle(false)
    rows.push(await measure(url,false,false),await measure(url,false,true))
    const old=path.join(lab.dir,profiles()[0]),oldStat=size(old)
    const fake=path.join(lab.dir,'StudioWeb-B22-'+'f'.repeat(32))
    for(const name of ['edge','p','tmp'])fs.mkdirSync(path.join(fake,name),{recursive:true})
    const witness=path.join(fake,'edge','不是临时资料')
    fs.writeFileSync(witness,'保留',{flag:'wx'})
    toggle(true)
    const active=worker()
    try{
      const {dir}=await active.open(url,true)
      rows.push(await measure(url,true,true))
      assert.equal((await active.call('read')).ok,true,'另一个活跃会话受影响')
      toggle(false)
      await active.stop(true)
      await gone(dir)
    }finally{await active.stop()}
    toggle(true)
    await protections()
    assert.deepEqual(size(old),oldStat)
    assert.equal(fs.readFileSync(witness,'utf8'),'保留')
    console.log('后台网页临时目录回收通过：正常关闭、下载拒绝、强制终止、活跃隔离、旧版、伪造、链接、外部占用与回退。',JSON.stringify(rows))
  }finally{server.closeAllConnections();await new Promise(ok=>server.close(ok))}
}
main().catch(e=>{console.error('独立配置回收失败：',e.message.slice(0,240),e.stack.split('\n').filter(l=>l.includes('background-profiles')).slice(0,3).join('\n'));process.exitCode=1})
