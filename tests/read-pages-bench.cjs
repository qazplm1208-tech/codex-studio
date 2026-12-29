'use strict'
// 固定选取仓库内 12 份 Rust 源码，在真实归档进程重放有重叠/无重叠翻页。不读取用户记录。
// 只按首次送出累加结果长度；预览引用精确回读另计。输出不包含文件正文。
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const {Lab,sha}=require('./rust-archive-kit.cjs')
const sources=['desktop-rs/src/app.rs','desktop-rs/src/view.rs','studio-rs/src/history.rs','studio-rs/src/usage.rs',
 'desktop-rs/src/panels.rs','studio-rs/src/monitor.rs','archive-rs/src/evidence.rs','release-rs/src/lib.rs',
 'setup-rs/src/official.rs','setup-rs/src/process.rs','studio-rs/src/routes.rs','setup-rs/src/install.rs']
const base=path.resolve(__dirname,'../crates')
const samples=sources.map(name=>{
 const file=path.resolve(base,name)
 assert.ok(file.startsWith(base+path.sep)&&path.relative(file,fs.realpathSync.native(file))==='')
 const text=fs.readFileSync(file,'utf8').replaceAll('\r\n','\n').split('\n')
 assert.ok(text.length>=640,'样本不足 640 行：'+name)
 return text.slice(0,640)
})
const fixture=sha(JSON.stringify(samples))
async function run(enabled,overlap,count,owner){
 const p=new Lab('source-pages',owner)
 assert.equal(p.exe,owner.exe)
 assert.notEqual(p.home,owner.home)
 const pages=80,step=pages-overlap
 let checks=0,reads=0,bytes=0,total=0,ms=0,tokens=0,writes=0
 const cases=[],queue=[]
 try{
   p.configure({mode:'hybrid',midTurn:false,earlyPreview:true,deduplicate:true,incrementalDiff:true,
     studioRevisions:{B17:true,B24:enabled}})
   for(const [file,lines] of samples.entries()){
     const thread='local_pages_'+file,turn='turn_'+file,rows=[],sent=[]
     let sum=0,delta=0
     for(let n=0;n<8;n++){
       const start=n*step,text=lines.slice(start,start+pages).join('\n')
       const item={id:'call_'+n,index:n,read:true,verified:true,name:'exec',round:n+1,group:1,inline:true,
         source:sha(file+':'+start).slice(0,32),signature:sha(text).slice(0,32),
         prefix:17000+Math.ceil(sum/4),text,bytes:Buffer.byteLength(text)}
       assert.ok(item.bytes>=1024&&item.bytes<=65536,'样本不满足同批投递条件：'+file+':'+start)
       sum+=item.bytes
       const now=performance.now()
       const response=await p.request({type:'project',thread,turn,group:1,round:item.round,
         window:256000,total:17000+Math.ceil(sum/4),model:'synthetic',wire:2,budget:{v:1,anchor:null},rows:[...rows,item]})
       ms+=performance.now()-now
       assert.ok(Array.isArray(response.edits),'缺少投影应答')
       const display=[...rows.map(r=>r.text),text]
       for(const x of response.edits)display[x.index]=x.text
       for(let i=0;i<n;i++){assert.equal(display[i],sent[i],'已发送的前缀发生变化');checks++}
       const visible=display[n]
       delta+=Buffer.byteLength(visible)
       if(count)tokens+=count(visible)
       if(visible!==text)queue.push({thread,id:item.id,text})
       sent.push(visible)
       rows.push({...item,inline:false})
     }
     bytes+=delta
     total+=sum
     cases.push(delta)
   }
   const info=p.query(db=>db.prepare('SELECT COALESCE(SUM(length(payload)),0) AS stored,COUNT(*) AS records FROM archive').get())
   writes=info.records
   for(const row of queue){
     assert.equal(sha(await p.raw(row.thread,row.id)),sha(row.text),'回读不一致：'+row.thread+':'+row.id)
     reads++
   }
   return {total,bytes,...(count?{tokens}:{}),reads,checks,writes,stored:info.stored,ms:+ms.toFixed(2),cases}
 }finally{await p.dispose()}
}
async function compare(count,reverse=false){
 const result={fixture,files:samples.length,pages:8*samples.length,runs:[]}
 const owner=new Lab('pages-engine')
 try{
   for(const overlap of [0,20,40]){
     const pair={overlapPercent:100*overlap/80}
     for(const flag of [reverse,!reverse])pair[flag?'on':'off']=await run(flag,overlap,count,owner)
     assert.equal(pair.off.total,pair.on.total)
     assert.equal(pair.off.checks,pair.on.checks)
     pair.savedBytes=pair.off.bytes-pair.on.bytes
     pair.more=pair.on.cases.filter((n,i)=>n>pair.off.cases[i]).length
     pair.less=pair.on.cases.filter((n,i)=>n<pair.off.cases[i]).length
     assert.ok(pair.savedBytes>=0,'翻页后工具结果总量反而增加')
     result.runs.push(pair)
   }
 }finally{await owner.dispose()}
 if(process.env.STUDIO_KEEP_TEST_FIXTURES!=='1')assert.equal(fs.existsSync(owner.exe),false,'基准退出前必须释放本批程序')
 console.log(JSON.stringify(result))
 return result
}
module.exports={compare}
if(require.main===module)compare(undefined,process.argv.includes('--reverse')).catch(e=>{
 console.error(e.stack?.slice(0,720));process.exitCode=1
})
