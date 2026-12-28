'use strict'
const {spawn}=require('node:child_process')
const path=require('node:path')
const {createInterface}=require('node:readline')
const {EventEmitter}=require('node:events')
const {trialPath}=require('./rust-archive-kit.cjs')

// 只在新进程内设定引擎与配置路径，不更改系统环境和原版进程。
function environment(exe, home) {
  const env={}
  // 仅继承 Windows 可执行文件及终端运行所需的基础环境。
  for(const k of ['SystemDrive','SystemRoot','WINDIR','ComSpec','ProgramFiles','ProgramFiles(x86)','ProgramW6432',
    'CommonProgramFiles','CommonProgramFiles(x86)','ProgramData','Path','PATHEXT','PROCESSOR_ARCHITECTURE',
    'PROCESSOR_IDENTIFIER','NUMBER_OF_PROCESSORS','LANG','TERM']){
    if(process.env[k])env[k]=process.env[k]
  }
  if(process.env.CODEX_STUDIO_DESKTOP==='1')env.CODEX_STUDIO_DESKTOP='1'
  env.NO_PROXY='127.0.0.1,localhost,::1'
  env.CODEX_HOME=trialPath(home)
  env.HOME=env.USERPROFILE=env.CODEX_HOME
  env.HOMEDRIVE=path.parse(env.CODEX_HOME).root.slice(0,-1)
  env.HOMEPATH=env.CODEX_HOME.slice(env.HOMEDRIVE.length)
  // 本机控制台与路由专测会自带私有 LOCALAPPDATA；其他用例也不得使用真实应用数据目录。
  const local=process.env.LOCALAPPDATA
  env.LOCALAPPDATA=local&&path.resolve(local).startsWith(path.join(__dirname,'.tmp')+path.sep)?trialPath(local):env.CODEX_HOME
  env.APPDATA=env.LOCALAPPDATA
  env.TEMP=env.TMP=env.CODEX_HOME
  env.CODEX_CLI_PATH=exe
  env.CODEX_APP_RUNTIME_CLI_PATH=exe
  env.CODEX_APP_SERVER_USE_LOCAL_DAEMON='0'
  const key=Object.keys(env).find(k=>k.toLowerCase()==='path')||'Path'
  env[key]=[path.dirname(exe),path.resolve(path.dirname(exe),'../codex-path'),env[key]].join(path.delimiter)
  return env
}
class Bridge extends EventEmitter {
  constructor(exe, home, cwd, extra=[],adapter=null){
    super()
    this.adapter=adapter
    this.exe=exe
    this.home=home
    this.cwd=cwd
    this.extra=extra
    this.seq=0
    this.pending=new Map()
    this.requests=new Map()
    this.lastError=''
  }
  async start(){
    if(this.proc) throw Error('引擎已经启动')
    const env=environment(this.exe,this.home)
    if(this.adapter?.loopbackOnly)env.HTTP_PROXY=env.HTTPS_PROXY=env.ALL_PROXY='http://127.0.0.1:9'
    delete env.CODEX_STUDIO_LIVE_COMPACT;delete env.CODEX_STUDIO_LC_HOME
    if(this.adapter){
      env.CODEX_STUDIO_LIVE_COMPACT='1'
      env.CODEX_STUDIO_LC_HOME=this.adapter.home
    }
    const native=this.adapter?.exe?.endsWith('codex-studio-native.exe')
    if(native){env.CODEX_CLI_PATH=this.adapter.exe;env.CODEX_APP_RUNTIME_CLI_PATH=this.adapter.exe}
    const args=native?['-c','features.code_mode_host=true','app-server','-c','features.prefer_mxc=true','-c','features.statsig_gates=true']:(this.adapter?['--listen','stdio://']:['app-server','--listen','stdio://'])
    // 测试只在独立目录中运行，防止后台联网同步影响模拟请求。
    args.push('-c','features.plugins=false')
    trialPath(this.cwd)
    if(this.adapter)trialPath(this.adapter.home)
    const p=spawn(this.adapter?.exe||this.exe,[...args,...this.extra],{cwd:this.cwd,env,windowsHide:true,stdio:['pipe','pipe','pipe']})
    this.proc=p
    p.stdin.on('error',()=>{})
    // 不把命令内容、会话和认证数据写到日志中。
    p.stderr.on('data',d=>{
      const s=d.toString()
      if(/migration.*(missing|not present|modified)|newer database/i.test(s))this.lastError='历史库版本与此引擎不兼容'
      if(/failed to load config|error loading config/i.test(s))this.lastError='原配置未能加载，请检查 config.toml 的兼容性'
    })
    const done=reason=>{
      if(this.proc!==p)return
      this.proc=null
      for(const t of this.pending.values()){clearTimeout(t.timer); t.reject(Error(reason))}
      this.pending.clear()
      this.requests.clear()
      this.emit('disconnected',reason)
    }
    p.once('error',()=>done('无法运行本地引擎，请检查文件及访问权限'))
    p.once('close',code=>done(this.lastError||'引擎已退出，退出码 '+code))
    const reader=createInterface({input:p.stdout,crlfDelay:Infinity})
    reader.on('line',line=>{
      if(this.proc!==p)return
      let m
      try{m=JSON.parse(line)}catch{return}
      if(m.method && m.id!=null){
        this.requests.set(m.id,m)
        this.emit('request',m)
      }else if(m.method){
        if(m.method==='serverRequest/resolved')this.requests.delete(m.params.requestId)
        this.emit('event',m)
      }else if(m.id!=null){
        const t=this.pending.get(m.id)
        if(!t)return
        this.pending.delete(m.id)
        clearTimeout(t.timer)
        if(m.error){const e=Error(m.error.message||'调用失败');e.code=m.error.code;t.reject(e)}
        else t.resolve(m.result)
      }
    })
    const info=await this.rpc('initialize',{clientInfo:{name:'codex_studio_local',title:'Codex 自定义版',version:'0.177.4'},capabilities:{experimentalApi:true}},35000)
    if(!String(info.userAgent||'').includes('/0.177.4 ')){this.stop();throw Error('App Server 版本不符，已停止启动')}
    this.write({method:'initialized',params:{}})
    return info
  }
  write(msg){
    if(!this.proc?.stdin.writable)throw Error('本地引擎未连接')
    this.proc.stdin.write(JSON.stringify(msg)+'\n')
  }
  rpc(method,params={},timeout=45000){
    return new Promise((resolve,reject)=>{
      const id=++this.seq
      const timer=setTimeout(()=>{this.pending.delete(id);reject(Error('引擎请求超时（'+method+'）'))},timeout)
      this.pending.set(id,{resolve,reject,timer})
      try{this.write({id,method,params})}catch(e){clearTimeout(timer);this.pending.delete(id);reject(e)}
    })
  }
  answer(id,result,error){
    if(!this.requests.has(id))return false
    this.write(error?{id,error:{code:-32601,message:error}}:{id,result})
    this.requests.delete(id)
    return true
  }
  stop(){
    const p=this.proc
    if(!p)return
    try{p.stdin.end()}catch{}
    const timeout=setTimeout(()=>{if(this.proc===p)p.kill()},3000)
    timeout.unref()
    p.once('exit',()=>clearTimeout(timeout))
  }
}
module.exports={Bridge,environment}
