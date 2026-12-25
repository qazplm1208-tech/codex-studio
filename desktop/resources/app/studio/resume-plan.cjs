'use strict'
// 任务列表只读取后台匿名计数。选中“预览”后才读取原会话，原文不进入建议缓存。
const fs=require('node:fs'),path=require('node:path')
const {recommend}=require('../compact/checkpoint.cjs')
const {localUsage}=require('../compact/usage.cjs')
const {current}=require('./quota.cjs')
const memo=new Map()
function signature(store){
 const dir=path.join(store,'usage-v1')
 const st=fs.lstatSync(dir,{throwIfNoEntry:false})
 if(!st?.isDirectory()||st.isSymbolicLink()||fs.lstatSync(store).isSymbolicLink())return ''
 return fs.readdirSync(dir).filter(f=>/^usage-\d{4}-\d\d-\d\d-[a-f0-9]{32}\.jsonl$/.test(f))
   .map(f=>{const x=fs.lstatSync(path.join(dir,f),{bigint:true});return [f,x.size,x.mtimeNs,x.ctimeNs].join('/')}).join('|')
}
async function latest(ctx,s,now=Date.now()){
 if(!s.usageStats||!s.checkpointResume)return new Map()
 const store=path.join(ctx.store,'live-compact'),duration=s.usageRetentionDays*86400000
 try{
   const stamp=signature(store)
   if(!stamp)return new Map()
   const cached=memo.get(store)
   if(cached?.stamp===stamp&&cached.duration===duration&&now>=cached.at&&now-cached.at<60000)return cached.rows
   const rows=new Map(),summary={忽略异常:0,无法读取的文件:0}
   await localUsage(store,{start:now-duration,end:now+1},{summary,record:x=>{
     if(!x||x.v!==1||!Number.isSafeInteger(x.at)||x.at>now||x.at<now-duration||x.role!=='main'||
       x.kind==='background'||!/^[a-f0-9]{32}$/.test(x.thread)||!Number.isSafeInteger(x.input)||x.input<0)return
     if((rows.get(x.thread)?.at||0)>=x.at)return
     const input=x.kind==='sample'&&!x.incomplete?x.input:0
     rows.set(x.thread,{at:x.at,input})
   }})
   if(memo.size>=2)memo.delete(memo.keys().next().value)
   if(rows.size<=6000&&!summary.无法读取的文件)memo.set(store,{rows,stamp,duration,at:now})
   return rows
 }catch{return new Map()}
}
function advice(sample,values,guard,now=Date.now()){
 if(!sample?.input||sample.at>now)return null
 const hint=recommend(sample,values,now)
 return {input:sample.input,at:sample.at,...hint,expensive:hint.large&&(guard.low||hint.idle)}
}
async function annotate(ctx,settings,records,now=Date.now()){
 const guard=current(ctx,settings,now)
 const data=await latest(ctx,settings,now)
 for(const row of records){
   const sample=data.get(row.full)
   if(sample&&sample.input&&row.time<=sample.at+300000){
     row.hint=advice({...sample,at:Math.max(sample.at,row.time)},settings,guard,now)
   }
   delete row.full
 }
 return guard
}
module.exports={latest,advice,annotate}
