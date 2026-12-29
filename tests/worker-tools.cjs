'use strict'
// 本地伪服务向隔离引擎下发固定协议序列，没有真实模型、账户、项目材料或外部委派。
const assert=require('node:assert/strict'),path=require('node:path'),fs=require('node:fs')
const {play,output,delay}=require('./read-wire-kit.cjs')
const {root,recordTestProgram}=require('./rust-archive-kit.cjs')
const variant=process.argv.includes('--custom')?'custom':'official'
const raw=Array.from({length:82},(_,i)=>'本机资料_'+(i+1)+' 这是合成内容，不是项目。'+(5000+i)).join('\n')
// B17 需要真实完成的只读操作；含有读取字样的注释不能证明发生过读取。
const command={cmd:'Get-Content -LiteralPath worker-fixture.txt -Raw -Encoding UTF8',tty:false,login:false,yield_time_ms:10000,max_output_tokens:8000}
// Windows PowerShell 可能使用旧代码页或输出盘符提示。文件按 ASCII JSON 装载，
// 只解码文件真实返回的那一行，保留原中文行号和逐字节断言。
const wire='WORKER_DATA:'+JSON.stringify(raw).replace(/[^\x00-\x7f]/g,c=>'\\u'+c.charCodeAt(0).toString(16).padStart(4,'0'))
const code='const r=await tools.exec_command('+JSON.stringify(command)+');const line=r.output.split("\\n").find(x=>x.startsWith("WORKER_DATA:"));text(JSON.parse(line.slice(12)))'
const call={exec:code}
async function probe(on,source,legacy=false){
 let parent,main=0,worker=0,finished=false,ref,original,newSize=0
 const extra=['-c','features.multi_agent_v2=true','-c','features.multi_agent_v2_dynamic_tools=true']
 if(variant==='custom'&&!legacy)extra.push('-c','features.prefer_mxc=true','-c','features.statsig_gates=true')
 const prepare=({runtime,cwd})=>{
   const cli='engine/bin/codex.exe',dest=path.join(runtime,cli)
   try{fs.linkSync(path.join(source||root,cli),dest)}
   catch(e){if(e.code!=='EXDEV')throw e;fs.copyFileSync(path.join(source||root,cli),dest,fs.constants.COPYFILE_EXCL)}
   recordTestProgram(dest)
   fs.writeFileSync(path.join(cwd,'worker-fixture.txt'),wire,{flag:'wx'})
 }
 const state=await play({variant,source,prepare,prefs:{subagentTools:on},extra,started(t){
   assert.equal(t.sandbox.type,'readOnly')
   assert.equal(t.approvalPolicy,'on-request')
 }},async(p,n,d,h)=>{
    const branch=h['session-id']||h['thread-id']||p.prompt_cache_key
    if(n===1){parent=branch;assert.ok(parent)}
    const child=branch!==parent||Object.values(h).some(v=>String(v).includes('collab_spawn'))
    const step=child?++worker:++main
    const receipt=output(p)
    const first=p.input.find(v=>v.call_id==='readcall_1'&&v.type==='custom_tool_call_output')
    if(n>15)throw Error('回环响应超限')
    if(child){
      try {
        assert.deepEqual(first,original,'继承的工具内容被更改')
        if(step===1)return call
        if(step===2){
           assert.ok(receipt.includes(raw)&&!receipt.includes('[shadow:'),'子线程的初次调用不应与父会话去重')
           return call
        }
        if(step===3){
           newSize=Buffer.byteLength(receipt)
           if(!on){
              assert.ok(receipt.includes(raw)&&!receipt.includes('[shadow:'),'关闭后子线程须原样返回')
              finished=true
              return null
           }
           ref=/\[shadow:(repeat:[^\]]+)\]/.exec(receipt)?.[1]
           assert.ok(ref&&newSize<Buffer.byteLength(raw)/2,'连续重复结果未缩写')
           return {name:'live_compact_context',args:{action:'read',ids:[ref+'#L10-L12',ref+'#L40']}}
        }
        if(step===4){
           assert.ok(receipt.includes('本机资料_10 ')&&receipt.includes('本机资料_12 ')&&receipt.includes('本机资料_40 '))
           assert.ok(!receipt.includes('本机资料_13 '))
           finished=true
           return null
        }
      }catch(e){finished=true;throw e}
      return null
    }
    if(step===1)return call
    if(step===2){
       assert.ok(first&&receipt.includes(raw))
       original=first
       return {name:'spawn_agent',namespace:'collaboration',args:{task_name:'local_log',message:'只参与合成协议校验。',fork_turns:'all'}}
    }
    if(step===3){
       for(let i=0;i<220&&!finished;i++)await delay(55)
       assert.ok(finished,'未收到隔离工作线程的结果')
       if(on)return {name:'live_compact_context',args:{action:'read',target:ref+'#L10'}}
    }
    if(step===4&&on)assert.ok(receipt.includes('未找到对应原文')&&!receipt.includes('本机资料_10 '),'父线程可越界回读')
    return null
 })
 assert.ok(worker>=(on?4:3)&&main>=(on?4:3))
 const dir=path.join(state.folder,'live-compact/usage-v1')
 const log=fs.readdirSync(dir).filter(x=>x.endsWith('.jsonl')).map(x=>fs.readFileSync(path.join(dir,x),'utf8')).join('\n')
 assert.equal(log.includes('本机资料'),false)
 const children=log.trim().split(/\r?\n/).filter(Boolean).map(JSON.parse).filter(x=>x.role==='agent')
 assert.ok(children.length>1)
 if(on){
   const changed=children.find(x=>x.cache?.budget?.savedBytes>0)
   assert.ok(changed?.cache.parent&&changed.cache.budget.anchored)
   assert.equal(changed.cache.change,'append')
   assert.equal(changed.cache.budget.joinedBytes,Buffer.byteLength(raw),'不应为完全一致的正文再单独发送一遍捕获包')
   assert.ok(changed.cache.fresh.tools.code.bytes<1500)
   assert.ok(children.filter(x=>x.cache?.budget?.savedBytes>0).length===1,'同一笔缩写重复统计')
 }
 return {legacy,on,newSize,worker}
}
async function main(){
 const current=await probe(true)
 const control=await probe(false)
 assert.ok(current.newSize*2<control.newSize)
 const c8=process.env.STUDIO_C8_ROOT?await probe(false,process.env.STUDIO_C8_ROOT,true):null
 console.log('普通子线程投影、保留继承内容及双向隔离检查通过',JSON.stringify({variant,current,control,c8}))
}
main().catch(e=>{console.error('子线程回环失败：',e.message.slice(0,175),e.stack.split('\n').filter(s=>s.includes('worker-tools')).join('\n').slice(0,330));process.exitCode=1})
