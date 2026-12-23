'use strict'
const {spawn}=require('node:child_process')
const {createInterface}=require('node:readline')
const path=require('node:path')
const fs=require('node:fs')

// 主进程只转发音频帧和文字，不持有云端认证信息。单次听写对应一个连接。
class LiveDictation{
 constructor(rec,home,emit,finish,verify){
   this.rec=rec;this.home=home;this.emit=emit;this.finish=finish;this.verify=verify
   this.queue=[];this.buffered=0;this.sent=0;this.latest=''
 }
 fail(reason){
   if(this.closed)return
   const suffix=this.latest?' 已保留未定稿的文字，请核对。':''
   this.finish(reason+suffix)
 }
 async guard(){
   if(this.closed||this.checking)return
   this.checking=true
   try{
     const fresh=await this.verify()
     if(JSON.stringify(fresh)!==JSON.stringify(this.rec.route)){
       this.rec.cancel=true
       this.finish('听写期间账号或服务已切换，已停止录音。')
     }
   }catch{this.fail('无法确认账号状态，已停止实时听写。')}
   finally{this.checking=false}
 }
 start(){
   const helper=path.join(__dirname,'studio-dictation-stream.exe')
   if(!fs.existsSync(helper))throw Error('缺少流式听写客户端，请切换为整段转写。')
   const stdio=['pipe','pipe','ignore']
   const c=this.channel=spawn(helper,[],{cwd:__dirname,stdio,windowsHide:true,env:{...process.env,CODEX_HOME:this.home}})
   c.stdin.on('error',()=>{})
   c.once('error',()=>this.fail('无法启动流式听写客户端。'))
   c.once('close',code=>{
     if(this.closed)return
     if(code!==0||!this.finalText)return this.fail('流式听写未收到完整定稿。')
     this.emit('text',this.finalText);this.finish()
   })
   this.channelLines=createInterface({input:c.stdout,crlfDelay:Infinity})
   this.channelLines.on('line',line=>this.incoming(line))
   c.stdin.write(JSON.stringify({store:this.rec.route.store||'file',workspace:this.rec.route.workspace||null})+'\n')
   this.emit('stream','正在连接')
   const audio=this.audio=spawn(path.join(__dirname,'Recorder.exe'),['--stream'],{cwd:__dirname,stdio,windowsHide:true})
   audio.stdin.on('error',()=>{})
   audio.once('error',()=>this.fail('无法启动麦克风。'))
   audio.once('close',code=>{
     if(this.closed)return
     clearTimeout(this.stopLimit)
     if(code!==0||!this.audioComplete)return this.fail('麦克风录音中断。')
     this.audioClosed=true
     if(!this.rec.submit){
       this.rec.submit=true;this.emit('sending',this.rec.route.label)
     }
     this.flush()
   })
   this.audioLines=createInterface({input:audio.stdout,crlfDelay:Infinity})
   this.audioLines.on('line',line=>this.frame(line))
   this.deadline=setTimeout(()=>this.fail('流式听写连接超时，请检查网络。'),28000)
   this.maximum=setTimeout(()=>this.stop(),179500)
   this.watch=setInterval(()=>this.guard(),20000)
 }
 incoming(line){
   if(this.closed)return
   let msg
   try{msg=JSON.parse(line)}catch{return this.fail('无法解析流式听写事件。')}
   const text=typeof msg.text==='string'?msg.text:''
   if(msg.type==='error')return this.fail(text.slice(0,200)||'流式服务连接失败。')
   if(msg.type==='connected'){
     clearTimeout(this.deadline);this.connected=true
     this.emit('connected',text);this.flush()
   }
   if(msg.type==='partial'||msg.type==='settled'){
     this.latest=text
     this.emit('preview',text)
   }
   if(msg.type==='text')this.finalText=text
   if(msg.type==='requestStop')this.stop()
 }
 frame(line){
   if(this.closed)return
   let packet
   try{packet=JSON.parse(line)}catch{return this.fail('录音器输出异常。')}
   if(packet.type==='error')return this.fail(packet.text||'无法录音。')
   if(packet.type==='ready'){
     this.rec.ready=true;this.emit('ready','录音中');return
   }
   if(packet.type==='done'){this.audioComplete=packet.text==='finished';return}
   if(packet.type!=='pcm')return
   const frame=packet.text
   if(typeof frame!=='string'||frame.length>10924||!/^[a-zA-Z0-9+/]+={0,2}$/.test(frame))return this.fail('录音帧格式不正确。')
   this.buffered+=frame.length
   if(this.buffered>1280*1024)return this.fail('网络连接过慢，已停止实时听写。')
   this.queue.push(frame)
   this.flush()
 }
 flush(){
   if(this.closed||!this.connected||this.finishing||this.paused)return
   if(!this.channel.stdin.writable)return this.fail('流式连接已关闭。')
   while(this.queue.length){
     const frame=this.queue.shift()
     this.buffered-=frame.length;this.sent++
     if(!this.channel.stdin.write(frame+'\n')){
       this.paused=true
       this.channel.stdin.once('drain',()=>{this.paused=false;this.flush()})
       return
     }
   }
   if(this.audioClosed){
     this.finishing=true
     this.channel.stdin.end('!\n')
     this.finishLimit=setTimeout(()=>this.fail('等待听写定稿超时。'),24000)
   }
 }
 stop(){
   if(this.closed||this.rec.submit)return
   this.rec.submit=true
   this.emit('sending',this.rec.route.label)
   clearInterval(this.watch)
   if(this.audio.stdin.writable)this.audio.stdin.end('stop\n')
   this.stopLimit=setTimeout(()=>this.fail('停止录音超时。'),5500)
 }
 dispose(){
   if(this.closed)return
   this.closed=true
   for(const t of [this.stopLimit,this.deadline,this.finishLimit,this.maximum])clearTimeout(t)
   clearInterval(this.watch)
   this.queue=[];this.latest='';this.finalText=''
   this.channelLines?.close();this.audioLines?.close()
   for(const p of [this.audio,this.channel]){
     if(p&&p.exitCode===null&&!p.killed)p.kill()
   }
 }
}
module.exports={LiveDictation}
