'use strict'
// 合成原版与共享记录，比较用户实际看到的统计页面，不接受只对上总数。
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict'),crypto=require('node:crypto')
const {DatabaseSync}=require('node:sqlite')
const {Runtime,row,key}=require('./rust-runtime-kit.cjs')
const app=new Runtime('usage-page',{historyIndex:false,routeMonitor:false,autoProbe:false})
const day='2026-12-22',at=+new Date(day+'T12:20:00')
const session=crypto.randomUUID(),tid=key('thread',session)
const folder=path.join(app.home,'sessions')
fs.mkdirSync(folder)
const db=new DatabaseSync(path.join(app.home,'state_5.sqlite'))
db.exec('CREATE TABLE threads(id TEXT PRIMARY KEY,rollout_path TEXT,source TEXT,created_at INTEGER,updated_at INTEGER)')
const history=path.join(folder,'demo.jsonl')
db.prepare('INSERT INTO threads VALUES(?,?,?,?,?)').run(session,history,'vscode',at/1000-3600,at/1000+1800)
db.close()
const stamp=(type,payload,ms)=>JSON.stringify({timestamp:new Date(at+ms).toISOString(),type,payload})
const raw=[stamp('session_meta',{id:session},-2),stamp('event_msg',{type:'token_count',rate_limits:{limit_id:'codex',primary:{used_percent:60,window_minutes:300}}},-1)]
for(let i=0;i<31;i++)raw.push(stamp('token_usage_record',{
 thread_id:session,response_id:'shared-'+i,turn_id:'step-'+i,model:'gpt-6.3-astra',
 usage:{input_tokens:16000+i,cached_input_tokens:14500,output_tokens:150,total_tokens:16150+i}
},i))
fs.writeFileSync(history,raw.join('\n')+'\n',{flag:'wx'})
const rows=[]
for(let i=0;i<620;i++){
 const thread=i%5?tid:key('thread','child-'+i%45)
 const item=row(i,{at:at+i,thread,turn:key('turn','sample-'+i),root:key('turn','parent-'+(i>>2)),
   model:'model-'+i%23,effort:i%2?'high':'medium',tier:i%3?'default':'fast',build:'0.177.4-c'+(1+i%15),
   role:thread===tid?'main':'agent',kind:i%91?'sample':'compact',cache:{schema:1,...(thread===tid?{}:{parent:tid}),tools:{workspace:{bytes:2910,calls:2,results:2}}}})
 if(i%17===2){item.cached=0;item.cacheReported=false}
 if(i%23===9){item.cache={nested:{schema:1}}}
 rows.push(item);if(i%13===6)rows.push({...item,output:17})
}
app.save(rows,day)
fs.appendFileSync(app.file(day),'{"broken"\n')
const toggle=action=>JSON.parse(app.command(['revision',action,'B02']))
const state={period:'custom',from:'2026-12-21',to:day,family:true}
const details=['models','builds','quota','type','speed','model','overview','issues','requests','tasks','turns','agents','threads','uncached','tool']
const specs=[...details.map(detail=>({view:'home',state:{...state,detail}})),...[
 {detail:'models',page:1},{detail:'builds',page:1},{detail:'builds',build:'c13'},
 {detail:'models',thread:tid.slice(0,12)},{detail:'models',thread:tid.slice(0,12),family:false},
 {detail:'models',from:'2026-12-20',to:'2026-12-20'}
].map(extra=>({view:'home',state:{...state,...extra}})),{view:'cache',state:{...state,detail:'models'}}]
const pages=()=>specs.map(args=>{
 const html=app.call('studio_view',args).html
 assert.ok(!html.includes('暂时无法显示')&&!html.includes(session),'页面应完整显示且只含匿名编号。')
 return html
})
toggle('off')
const old=pages()
toggle('on')
const current=pages()
for(let i=0;i<old.length;i++)assert.equal(crypto.hash('sha256',current[i]),crypto.hash('sha256',old[i]),'分组页面出现差异：'+JSON.stringify(specs[i]))
const extra=row(1000,{at:at+1000,thread:tid,input:120000,cached:110000})
app.save([extra],day,true)
assert.notEqual(app.call('studio_view',specs[0]).html,current[0],'新记录未在下一次读取中显示。')
console.log('用量页：'+specs.length+' 个原版统计视图、分页、日期及会话筛选的 HTML 与完整统计逐字相同，新增记录即时生效。')
