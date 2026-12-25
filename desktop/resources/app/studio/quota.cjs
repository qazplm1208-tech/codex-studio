'use strict'
// 仅看本机活跃会话记录过的额度窗口，不查询网络，不读取登录文件或用户对话。
const fs=require('node:fs'),path=require('node:path')
const {key}=require('../compact/history.cjs')
const day=86400000,tailBytes=64*1024
const date=d=>[d.getFullYear(),String(d.getMonth()+1).padStart(2,'0'),String(d.getDate()).padStart(2,'0')].join('-')
function scope(home){
 return key('home',path.resolve(home).replace(/^\\\\\?\\/,'').replace(/[\\/]+$/,'').toLowerCase())
}
function parse(snapshot,now){
 if(!snapshot||!Number.isSafeInteger(snapshot.at)||snapshot.at>now+30000||snapshot.at<now-day||!Array.isArray(snapshot.windows))return []
 const out=[]
 for(const w of snapshot.windows.slice(0,2)){
   if(!w||!['primary','secondary'].includes(w.kind)||!Number.isSafeInteger(w.minutes)||w.minutes<1||w.minutes>527040||
     !Number.isFinite(w.used)||w.used<0||w.used>100)continue
   if(w.reset!=null&&(!Number.isSafeInteger(w.reset)||w.reset<=now))continue
   // 未上报重置点时，短周期读数不能带到下一个周期。
   if(now-snapshot.at>=w.minutes*60000)continue
   out.push({at:snapshot.at,kind:w.kind,minutes:w.minutes,left:+(100-w.used).toFixed(2),reset:w.reset??null})
 }
 return out
}
function evaluate(samples,threshold,now=Date.now()){
 const latest=new Map()
 for(const x of samples){
   for(const entry of parse(x,now)){
     const k=entry.kind+'/'+entry.minutes
     const prior=latest.get(k)
     if(!prior||prior.at<entry.at||(prior.at===entry.at&&prior.left>entry.left))latest.set(k,entry)
   }
 }
 const all=[...latest.values()].sort((a,b)=>a.left-b.left||b.at-a.at)
 const low=!!(threshold>0&&all.some(r=>r.left<=threshold))
 return {threshold,low,blocked:threshold>0&&(!all.length||low),current:all[0]||null,windows:all}
}
function readTail(file,visit){
 const stat=fs.lstatSync(file)
 if(!stat.isFile()||stat.isSymbolicLink()||stat.nlink!==1||!stat.size)return
 const len=Math.min(tailBytes,stat.size),buffer=Buffer.allocUnsafe(len)
 const fd=fs.openSync(file,'r')
 try{
   const n=fs.readSync(fd,buffer,0,len,stat.size-len)
   const lines=buffer.toString('utf8',0,n).split('\n')
   if(stat.size>len)lines.shift()
   for(let i=lines.length-1;i>=0;i--){
     if(!lines[i].includes('"quota"'))continue
     try{
       const x=JSON.parse(lines[i])
       if(x.v===1&&x.quota)visit(x.quota)
     }catch{}
   }
 }finally{fs.closeSync(fd)}
}
function current(ctx,s,now=Date.now()){
 const threshold=Number.isInteger(s.quotaFloor)?s.quotaFloor:10
 if(!s.usageStats)return evaluate([],threshold,now)
 const found=[]
 try{
   const home=path.join(ctx.store,'live-compact'),dir=path.join(home,'usage-v1')
   if([home,dir].some(p=>{const t=fs.lstatSync(p);return !t.isDirectory()||t.isSymbolicLink()}))return evaluate([],threshold,now)
   const expected=scope(ctx.home),days=new Set([0,1,2].map(d=>date(new Date(now-day*d))))
   const files=fs.readdirSync(dir).filter(name=>/^usage-\d{4}-\d\d-\d\d-[a-f0-9]{32}\.jsonl$/.test(name)&&days.has(name.slice(6,16)))
   const latest=files.map(n=>{const file=path.join(dir,n);return {file,at:fs.lstatSync(file).mtimeMs}})
     .sort((a,b)=>b.at-a.at).slice(0,32)
   for(const {file} of latest)readTail(file,q=>{if(q.scope===expected)found.push(q)})
 }catch{return evaluate([],threshold,now)}
 return evaluate(found,threshold,now)
}
function ack(q){return !q.blocked?'ok':q.low?'low':'unknown'}
function allows(q,scheduled,answer){return !q.blocked||!scheduled&&answer===ack(q)}
function warning(q){
 if(!q?.blocked)return ''
 if(!q.current)return '尚无有效的本机额度快照，定时订阅抽测将暂停。'
 return '额度快照剩余 '+q.current.left+'%，已达到 '+q.threshold+'% 保护线，不会自动抽测。'
}
module.exports={current,evaluate,scope,warning,ack,allows}
