'use strict'
// 一个进程保留投影热缓存，另一个进程折叠旧阶段；所有读写只进入合成测试数据库。
const assert=require('node:assert/strict')
const {Lab,sha}=require('./rust-archive-kit.cjs')
const lab=new Lab('preview')
const thread='preview_local_0001'
const text='用于复核的工具结果。'.repeat(2950)
const rows=Array.from({length:4},(_,i)=>{
 const body='合成记录号 '+i+'\n'+text
 return {id:'tool_'+i,index:i,group:i===3?2:1,round:i+1,name:'read_file',read:true,
   bytes:Buffer.byteLength(body),signature:sha(body).slice(0,32),prefix:60000+i*31000,text:body}
})
const mute=({text,...v})=>v
const job={type:'project',wire:2,thread,model:'gpt-6.3-astra',turn:'second',group:2,round:4,
 rows,window:200000,total:275000,budget:{v:1,anchor:null}}
const hot={...job,rows:rows.map(mute)}
async function main(){
 lab.configure({mode:'penro',deduplicate:false,keepRounds:1})
 await lab.request({type:'capture',thread,rows})
 const first=await lab.request({...job,group:1,turn:'first',round:3,rows:rows.slice(0,3)})
 assert.equal(first.edits.length,3,'原文写入后才应允许三份预览')
 const saved=await lab.request(job)
 const warm=await lab.request(hot)
 assert.deepEqual(warm.edits,saved.edits,'暖缓存和完整正文的投影不一致')
 assert.equal(lab.status(thread).last.wire.loaded,0,'热缓存仍要求发送正文')
 assert.ok(warm.notice?.includes('<live_compact_notice>'),'缺少旧阶段折叠提示')
 const members=JSON.parse(warm.notice.match(/ids 为 (\[[^\]]+\])/)[1])
 const ref=members[0]
 assert.equal(members.length,3)
 assert.equal(await lab.raw(thread,ref),rows[0].text)
 const summary='另一窗口已同步本地阶段结果'
 // 真正通过第二个归档服务更新预览，不自行加密、解密任何测试数据。
 const folded=lab.tool(thread,{action:'fold',ids:members,summary})
 assert.ok(folded.saved>0)
 const next=await lab.request({...hot,budget:{v:1,anchor:{at:Date.now(),input:240000,seal:warm.receipt.seal,rows:4,raw:job.total}}})
 assert.ok(next.edits[0].text.includes(summary),'进程没有重新验证外部更新的预览')
 assert.equal(next.receipt.anchored,false,'不允许在折叠后继续沿用旧的校准口径')
 assert.equal(await lab.raw(thread,ref),rows[0].text)
 const prior=lab.query(sql=>sql.prepare('SELECT payload FROM archive WHERE thread=? AND ref=?').get(thread,ref).payload)
 const replace=data=>lab.query(sql=>sql.prepare('UPDATE archive SET payload=? WHERE thread=? AND ref=?').run(data,thread,ref))
 replace(prior.slice(0,7))
 assert.deepEqual(await lab.request(hot),{},'缓存掩盖了损坏的密文')
 assert.throws(()=>lab.tool(thread,{action:'read',target:ref}))
 replace(prior)
 assert.deepEqual((await lab.request(job)).edits,next.edits)
 assert.deepEqual(await lab.request({...hot,thread:'preview_local_0002'}),{need:[0,1,2,3]})
 assert.throws(()=>lab.tool('preview_local_0002',{action:'read',target:ref}))
 assert.equal((await lab.request({type:'control',thread,kind:'pause'})).paused,true)
 await lab.request({type:'control',thread,kind:'resume'})
 assert.deepEqual(await lab.request(hot),{need:[0,1,2,3]},'暂停后应释放该会话的投影缓存')
 console.log('预览复核通过：写后与主动回读、外部进程折叠、校准失效、密文损坏与恢复、跨会话隔离和暂停释放。')
}
main().catch(e=>{console.error('预览验收失败：',e.message.slice(0,138),e.stack.split('\n').find(x=>x.includes('preview-integrity'))?.slice(-104));process.exitCode=1}).finally(()=>lab.close())
