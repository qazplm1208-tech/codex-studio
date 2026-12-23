'use strict'
const {spawn}=require('node:child_process')
const {createInterface}=require('node:readline')
const path=require('node:path')
const fs=require('node:fs')
const {LiveDictation}=require('./live-dictation.cjs')
const MAX_WAV=16000*2*180+44

// 每次听写只接受一个渲染窗口发出的开始和结束动作，录音不经过页面或临时文件。
class Dictation {
 constructor(notify,route,home){this.notify=notify;this.route=route;this.home=home;this.current=null}
 emit(rec,type,text){
   if(this.current===rec&&!rec.cancel)this.notify('dictation',{token:rec.token,type,text})
 }
 finish(rec,error){
   if(this.current!==rec)return
   if(error)this.notify('dictation',{token:rec.token,type:'error',text:error})
   rec.live?.dispose()
   clearTimeout(rec.timer);clearTimeout(rec.closer)
   this.current=null
   if(rec.process&&!rec.process.killed&&rec.process.exitCode===null)rec.process.kill()
   for(const chunk of rec.chunks)chunk.fill(0)
   rec.chunks=[]
   this.notify('dictation',{token:rec.token,type:'done',text:rec.cancel?'cancelled':'finished'})
 }
 async begin(options){
   if(this.current)throw Error('上一段听写还未结束。')
   const {token}=options
   if(!/^[a-zA-Z0-9-]{6,80}$/.test(token))throw Error('听写标识无效。')
   const rec=this.current={token,options,phase:'routing',chunks:[],size:0,cancel:false,submit:false,complete:false}
   try{
     const route=await this.route(options)
     if(this.current!==rec)return false
     rec.route=route
     const offline=route.mode==='local'
     if(!offline&&!route.streaming&&!fs.existsSync(path.join(__dirname,'studio-transcribe.exe')))throw Error('原版听写模块缺失，请重新安装该模块。')
     this.emit(rec,'route',route.label)
     if(route.streaming){
       rec.phase='stream'
       rec.live=new LiveDictation(rec,this.home,(type,text)=>this.emit(rec,type,text),err=>this.finish(rec,err),()=>this.route(rec.options))
       rec.live.start()
     }else this.record(rec,offline)
     return true
   }catch(e){
     if(this.current===rec)this.finish(rec,e.code?'无法启动录音，请检查麦克风与登录状态。':e.message)
     return false
   }
 }
 record(rec,offline){
   const p=rec.process=spawn(path.join(__dirname,offline?'Dictation.exe':'Recorder.exe'),[offline?'--listen':'--record'],{windowsHide:true,stdio:['pipe','pipe','ignore'],cwd:__dirname})
   rec.phase='record'
   p.stdin.on('error',()=>{})
   const lines=createInterface({input:p.stdout,crlfDelay:Infinity})
   lines.on('line',line=>{
     if(this.current!==rec||rec.cancel)return
     let m
     try{m=JSON.parse(line)}catch{this.finish(rec,'无法处理录音数据。');return}
     if(m.type==='error'){this.finish(rec,String(m.text||'录音失败。').slice(0,220));return}
     if(m.type==='ready'){rec.ready=true;this.emit(rec,'ready',m.text);return}
     if(offline&&(m.type==='text'||m.type==='partial')){this.emit(rec,m.type,String(m.text||'').slice(0,20000));return}
     if(!offline&&m.type==='chunk'){
       if(!rec.submit||typeof m.text!=='string'||m.text.length>32768){this.finish(rec,'收到意外录音数据，已丢弃。');return}
       const buffer=Buffer.from(m.text,'base64')
       rec.size+=buffer.length
       if(rec.size>MAX_WAV){this.finish(rec,'录音过长，请分段听写。');return}
       rec.chunks.push(buffer)
     }
     if(m.type==='done')rec.complete=m.text==='finished'
   })
   p.once('error',()=>this.finish(rec,'无法启动 Windows 录音组件。'))
   p.once('close',code=>{
      if(this.current!==rec)return
      clearTimeout(rec.closer);clearTimeout(rec.timer);rec.process=null
      if(code!==0||!rec.complete)return this.finish(rec,'录音未完成。')
      if(offline)return this.finish(rec)
      if(!rec.submit||rec.size<6444)return this.finish(rec,'录音太短，未发送。')
      this.transcribe(rec).catch(()=>this.finish(rec,'语音转写失败，输入框中的原文已保留。'))
   })
   rec.timer=setTimeout(()=>{this.finish(rec,'本次听写达到三分钟上限，已停止录音。')},182000)
 }
 async transcribe(rec){
   rec.phase='checking'
   const route=await this.route(rec.options)
   if(this.current!==rec)return
   if(JSON.stringify(route)!==JSON.stringify(rec.route))return this.finish(rec,'录音期间账号或服务发生变化，已丢弃录音。')
   const packet={mode:route.mode}
   if(route.endpoint)packet.endpoint=route.endpoint
   if(route.store)packet.store=route.store
   if(route.workspace)packet.workspace=route.workspace
   rec.phase='sending'
   this.emit(rec,'sending',route.label)
   const p=rec.process=spawn(path.join(__dirname,'studio-transcribe.exe'),[],{
     windowsHide:true,stdio:['pipe','pipe','ignore'],cwd:__dirname,env:{...process.env,CODEX_HOME:this.home}
   })
   rec.timer=setTimeout(()=>this.finish(rec,'语音服务超时，原输入内容已保留。'),70000)
   let output=''
   p.stdout.setEncoding('utf8')
   p.stdout.on('data',d=>{output+=d;if(output.length>100000)this.finish(rec,'服务返回内容过长。')})
   p.once('error',()=>this.finish(rec,'听写客户端启动失败。'))
   p.once('close',code=>{
     if(rec!==this.current||rec.cancel)return
     rec.process=null
     let message
     try{message=JSON.parse(output)}catch{return this.finish(rec,'未收到可用的听写结果。')}
     if(code!==0||!message.ok||!message.text?.trim())return this.finish(rec,String(message.error||'未识别到语音。').slice(0,200))
     this.emit(rec,'text',message.text)
     this.finish(rec)
   })
   p.stdin.on('error',()=>{})
   p.stdin.write(JSON.stringify(packet)+'\n')
   for(const buffer of rec.chunks)p.stdin.write(buffer)
   p.stdin.end(()=>{for(const chunk of rec.chunks)chunk.fill(0);rec.chunks=[]})
 }
 stop(cancel=false){
   const rec=this.current
   if(!rec)return false
   if(cancel||rec.phase==='routing'||!rec.ready){
     rec.cancel=true
     this.finish(rec);return true
   }
   if(rec.live){rec.live.stop();return true}
   if(rec.phase!=='record'||rec.submit)return true
   rec.submit=true
   rec.process.stdin.end('stop\n')
   rec.closer=setTimeout(()=>this.finish(rec,'未能完成录音，请重试。'),6000)
   return true
 }
 blur(){
   const r=this.current
   if(!r||r.submit)return
   this.stop(r.route?.mode!=='local')
 }
 accountChanged(){this.current?.live?.guard()}
 close(){if(this.current)this.stop(true)}
}
module.exports={Dictation}
