'use strict'
// 只向本次临时回环服务发请求。模拟模型负责给出确定的对照结论，账户、网络服务和真实项目均不参与。
const path=require('node:path'),fs=require('node:fs'),assert=require('node:assert/strict')
const {model,play,output,delay}=require('./read-wire-kit.cjs')
const {trialPath,sha}=require('./rust-archive-kit.cjs')
const {fixed,toolBinary,repo,seed,tree,read,change,add,block,exec,code,patch,replace}=require('./edit-guard-kit.cjs')
const variant=process.argv.includes('--custom')?'custom':'official'
const via=process.argv.includes('--code')?'code':'direct'
const main='src/clock.rs',unrelated='src/report.rs',test='tests/units.rs'
const marker='QA_KEEP_TOOL_618077',never='QA_OMIT_DOCUMENT_527197'
const initial='const START: u64 = 28;',modified='const START: u64 = 29;',third='const START: u64 = 30;'
const unused='const LIMIT: u8 = 7;',extra='const LIMIT: u8 = 8;'
const body=['// time','',initial,'','fn display() {}',''].join('\n')
const papers={[main]:body,[unrelated]:unused+'\n','docs/sample.txt':marker+'\n','private.txt':never+'\n'}
const userTask='修正计时器默认值，保留其他已有内容。'
const roleNames={change:'studio_change_review_v1',scope:'studio_scope_review_v1'}
const profile=(d,id=d.thread)=>sha('studio-change-review-v1\0'+id)
function mode(d,choice,id=d.thread){
 assert.ok(['direct','patch','user','agent','broken'].includes(choice))
 assert.match(id,/^[0-9a-f-]{36}$/)
 const key=profile(d,id),dir=path.join(trialPath(d.ctl.home),'change-review-v1')
 if(!fs.existsSync(dir))fs.mkdirSync(dir)
 assert.equal(fs.realpathSync.native(dir),dir)
 const name=path.join(dir,key+'.json')
 if(fs.existsSync(name)){
   assert.equal(fs.realpathSync.native(name),name)
   assert.equal(fs.statSync(name).nlink,1)
   assert.equal(JSON.parse(fs.readFileSync(name,'utf8')).key,key)
 }
 if(choice==='direct'){
    if(fs.existsSync(name))fs.unlinkSync(name)
    return
 }
 const stamp=()=>require('node:crypto').randomBytes(16).toString('hex')
 fs.writeFileSync(name,choice==='broken'?'{':JSON.stringify({v:1,key,review:'review:'+stamp(),scope:choice==='patch'?null:choice+':'+stamp()}))
}
const textOf=item=>typeof item.content==='string'?item.content:(item.content||[]).map(x=>x.text||'').join('\n')
function reviewPacket(p){
 const preface=p.input?.[0]?.role==='developer'?textOf(p.input[0]):''
 const found=Object.entries(roleNames).find(([,value])=>preface.includes(value.toUpperCase()))
 const user=(p.input||[]).filter(x=>x.role==='user')
 let data
 if(user.length===1){try{data=JSON.parse(textOf(user[0]))}catch{}}
 const route=found||Object.entries(roleNames).find(([,value])=>value===data?.kind)
 if(!route)return
 const [name,id]=route
 assert.equal(data?.kind,id,'审查包类型和独立角色不符')
 assert.equal(p.model,model,'未沿用真实主会话模型')
 assert.equal(p.store,false,'审查包不能要求服务端保存')
 assert.ok(!p.previous_response_id&&!p.prompt_cache_key,'审查不能混入主线程缓存或上次服务端回复')
 assert.equal(p.tools?.length||0,0,'审查角色不能调用工具')
 assert.deepEqual(p.input.map(v=>[v.type,v.role]),[['message','developer'],['message','user']],
    '只允许固定只读角色及一个任务数据包，不得包含主模型历史或附加工具')
 assert.ok(preface.includes(id.toUpperCase()),'缺少独立角色标记')
 const input=textOf(user[0])
 assert.ok(!input.includes(never)&&!input.includes(marker),'不相关工具或文件正文进入审查')
 assert.ok(Array.isArray(data.tasks)&&data.tasks.length>0)
 if(name==='change')assert.ok(data.changes.length>=1)
 if(name==='scope')assert.ok(data.files.length>=1)
 if(data.reconsideration){
   assert.equal(name,'change')
   assert.equal(data.reconsideration.reference_only,true)
   assert.ok(typeof data.reconsideration.reason==='string'&&data.reconsideration.reason.trim())
 }
 assert.deepEqual(p.text.format.schema.required.slice().sort(),['basis','decision','issues','reason','suggestion'])
 return {name:data.reconsideration?'appeal':name,data,bytes:Buffer.byteLength(input)}
}
const ok=(suggestion='')=>({decision:'allow',issues:[],suggestion})
function price(n){return {input_tokens:1111+n,input_tokens_details:{cached_tokens:0},output_tokens:13,total_tokens:1124+n}}
const decline=(index,detail='该项与计时器无关，请删掉这一处。')=>({decision:'revise',issues:[{file:index,hunk:1,reason:'unrelated',detail}],suggestion:''})
const suggestion='可考虑用单元测试覆盖临界值。'
const input=(x)=>via==='code'&&x.name?code(x):x
const proposal=(list)=>input({name:'studio_propose_scope',args:{files:list.map(([path,op,purpose,reason,to])=>({path,op,purpose:purpose||'修正默认值',reason:reason||'对应本轮计时器要求',...(to?{to}:{})}))}})
const one=(viaName=via,prev=initial,current=modified)=>patch(block(change(main,prev,current)),viaName)
const mixed=(viaName=via)=>patch(block(change(main,initial,modified),change(unrelated,unused,extra)),viaName)
const scan=()=>input({name:'studio_read',args:{paths:['docs/sample.txt']}})
const approved='同意本轮这份范围',disagree='拒绝，保持只读'
const words=(question,answer)=>({answers:{[question.id]:{answers:[answer]}}})
function userReply(q,b,reply=approved){
 assert.equal(q.method,'item/tool/requestUserInput')
 assert.equal(q.params.questions.length,1)
 const question=q.params.questions[0]
 assert.equal(question.header,'本轮改动范围')
 assert.match(question.id,/^studio_scope_[0-9a-f]{32}$/)
 assert.ok(!question.isOther&&!question.isSecret)
 assert.deepEqual(question.options.map(i=>i.label),[disagree,approved])
 b.answer(q.id,typeof reply==='string'?words(question,reply):reply)
 return question
}
function usageAudit(d,audit){
 const dir=path.join(d.ctl.home,'usage-v1')
 assert.equal(fs.realpathSync.native(dir),dir)
 const rows=[]
 for(const file of fs.readdirSync(dir).filter(name=>name.endsWith('.jsonl'))){
   const name=path.join(dir,file)
   assert.equal(fs.realpathSync.native(name),name)
   const raw=fs.readFileSync(name,'utf8')
   for(const word of [d.thread,d.cwd,marker,never,unrelated,userTask,initial]){
     assert.ok(!raw.includes(word),'审查计量不能保存聊天、项目路径、代码或用户身份')
   }
   for(const line of raw.split(/\r?\n/).filter(Boolean))rows.push(JSON.parse(line))
 }
 assert.equal(new Set(rows.map(v=>v.response)).size,rows.length,'响应重复记账')
 assert.equal(rows.filter(v=>v.role==='main').length,audit.main,'主会话的独立用量有差异')
 const ids=new Set(rows.filter(v=>v.role==='main').map(v=>v.thread))
 for(const name of ['change','scope','progress','appeal']){
   const agents=rows.filter(v=>v.reviewKind===name)
   assert.equal(agents.length,audit[name],name+' 审查用量不符')
   for(const v of agents){
     assert.ok(v.kind==='sample'&&v.role==='agent'&&!ids.has(v.thread),'误并入主会话样本')
     assert.ok(ids.has(v.parentThread),'审查用量未关联本轮匿名主会话')
     assert.ok(v.input>=1112&&v.output===13&&!v.cache&&!v.route,'审查不应使用主会话的缓存或路由快照')
   }
 }
 assert.equal(rows.length,audit.main+audit.change+audit.progress+audit.scope+audit.appeal)
}
async function run({choice='patch',prompt=userTask,prepare,started,review,answer,steps,afterTurn,prefs={},config=[],extra=[],interrupt=false,custom=variant,usage=false,localDeadlineMs,threadSettings=fixed,noRepo=false,ws=false,remoteCompact=false,meter=price}){
 process.env.CODEX_STUDIO_DESKTOP='1'
 let d,bridge,count=0
 const audit={change:0,scope:0,progress:0,appeal:0,asks:0,main:0,totalBytes:0}
 const server=await play({variant:custom,threadSettings,prompt,config,extra,fixtureBudget:126,localDeadlineMs,
   ws,acceptHttp:ws?p=>Boolean(reviewPacket(p)):undefined,
   prefs:{mode:'hybrid',usageStats:usage,routeMonitor:false,autoProbe:false,studioRevisions:{B29:false},...prefs},
   expectInterrupted:interrupt,remoteCompact,meter,
   prepare(x){d=x;toolBinary(d);if(noRepo){for(const [k,v] of Object.entries(papers))seed(d,k,v)}else repo(d,papers);if(prepare)prepare(d)},
   async started(r,b){
     bridge=b
     if(choice!=='direct')mode(d,choice)
     if(started)await started(r,b,d,audit)
   },
   answer(q,b,x){
      if(q.method==='item/tool/requestUserInput'&&answer){
        audit.asks++
        answer(q,b,x,audit)
        return true
      }
      return false
   },
   afterTurn:afterTurn?async(x,b)=>afterTurn(x,b,audit):undefined,
 },async(p,n,x,headers)=>{
    const role=reviewPacket(p)
    if(!role){
      count++
      audit.main++
      return steps({p,n:count,seq:n,d:x,audit,bridge,text:output(p),headers})
    }
    const {name,data,bytes}=role
    if(ws)assert.notEqual(p.type,'response.create','审查模型不能借用主线程 WebSocket')
    audit[name]++;audit.totalBytes+=bytes
    const verdict=await review({name,data,d:x,audit,bridge,p,headers})
    if(verdict?.rawAction)return verdict.rawAction
    // 特意传入的原始字符串保留原样，用于缺字段、错误 JSON 与不可显示内容的拒绝用例。
    const message=typeof verdict==='string'?verdict:JSON.stringify({
      basis:'依据本轮计时器要求和实际差异',
      reason:verdict?.decision==='allow'?'改动与当前任务一致':verdict?.decision==='revise'?'存在额外改动':'需要再确认当前范围',
      ...verdict,
    })
    return {say:message}
 })
 assert.equal(server.received,audit.main+audit.scope+audit.change+audit.progress+audit.appeal)
 if(usage)usageAudit(d,audit)
 return {d,audit}
}
module.exports={assert,fs,path,model,variant,via,price,main,unrelated,test,marker,never,initial,modified,third,unused,extra,body,
 userTask,papers,mode,profile,run,one,mixed,scan,ok,decline,suggestion,input,proposal,userReply,approved,disagree,
 output,delay,tree,read,change,add,block,exec,code,patch,replace}
