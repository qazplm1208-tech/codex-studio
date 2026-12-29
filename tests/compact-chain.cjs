'use strict'
// 长输入下连续三次安装原生压缩结果，核对真实发送副本、工具证据归属和精确回读。
// 合成模型只在本机应答。字节数是实际输入的序列化大小，不能代替线上计费读数。
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const {play,output,delay,model} = require('./read-wire-kit.cjs')
const {root,recordTestProgram,sha} = require('./rust-archive-kit.cjs')
const variant = process.argv.includes('--custom')?'custom':'official'
const extra = variant==='custom'?['-c','features.prefer_mxc=true','-c','features.statsig_gates=true']:[]
const marks = ['X001_RARE_793','X002_RARE_925','X003_RARE_238']
const files = marks.map((mark,n)=>Array.from({length:378},(_,i)=>
  'QA_STAGE_'+n+' '+i+' | regular = '+(7*i)+' | abcdefghijklmnopqrstuvwxyz 0123456789 '+(i===172?mark:'plain')).join('\n'))
const seed = '只读取临时工作区的合成材料。\n'+'核对原始记录与摘要中的范围和顺序。'.repeat(60000).slice(0,1009000)
const proofs = [], frames = []
let stage=0, step=0, latest, checking=false, fault

async function until(ready) {
  for (let i=0;i<240;i++) {
    if (fault) throw fault
    if (ready()) return
    await delay(50)
  }
  throw Error('等待合成压缩或证据索引超时')
}

function response(p) {
  require('./workspace-contract.cjs').inspect(p.input)
  if (p.input.at(-1)?.type==='compaction_trigger') {
    assert.ok(!checking && step===2 && latest,'原生压缩触发时机不符')
    assert.equal(p.instructions,latest.instructions,'压缩请求改变了基础指令')
    const prior=JSON.stringify(latest.input)
    const prefix=JSON.stringify(p.input.slice(0,latest.input.length))
    assert.equal(sha(prefix),sha(prior),'压缩请求没有复用前一帧已确认的完整输入前缀')
    assert.ok(prefix.includes('[shadow:')&&!prefix.includes('proof:'),'不得为了建立索引自动展开原件')
    frames.push({items:latest.input.length,bytes:Buffer.byteLength(prior)})
    return {compact:true}
  }
  if (checking) {
    if (step===0) {
      const input=JSON.stringify(p.input)
      assert.ok(!input.includes('proof:') && !marks.some(m=>input.includes(m)),'第三次压缩后不应自动补入证据')
    } else {
      const body=output(p)
      assert.ok(body.includes(proofs[step-1]) && body.includes(marks[step-1]),'旧窗口原件未能按编号回读')
      assert.ok(!marks.some((m,i)=>i!==step-1&&body.includes(m)),'回读混入了别的原件')
    }
    if (step===proofs.length) return
    const i=step++
    return {name:'live_compact_context',args:{action:'read',target:proofs[i],query:marks[i]}}
  }
  if (++step===1) {
    if (stage>0) {
      assert.ok(p.input.some(x=>x.type==='compaction'))
      assert.ok(!p.input.some(x=>x.type==='function_call_output'),'旧的工具结果不应重新进入工作副本')
    }
    return {name:'exec_command',args:{cmd:'Get-Content -LiteralPath record'+stage+'.txt -Raw -Encoding UTF8',
      tty:false,login:false,max_output_tokens:19000,yield_time_ms:10000}}
  }
  assert.equal(step,2)
  assert.match(output(p),/\[shadow:[^\]]+\]/,'真实内置读取没有生成归档预览')
  latest=p
}

async function run() {
  const result=await play({variant,extra,remoteCompact:true,fixtureBudget:14,prompt:seed,
    config:['model_context_window=1000000','model_auto_compact_token_limit=960000'],
    prefs:{earlyPreview:true,midTurn:false,deduplicate:false,autoProbe:false},
    prepare({runtime,cwd}) {
      const cli='engine/bin/codex.exe', dest=path.join(runtime,cli)
      try{fs.linkSync(path.join(root,cli),dest)}
      catch(e){if(e.code!=='EXDEV')throw e;fs.copyFileSync(path.join(root,cli),dest,fs.constants.COPYFILE_EXCL)}
      recordTestProgram(dest)
      files.forEach((body,i)=>fs.writeFileSync(path.join(cwd,'record'+i+'.txt'),body,{flag:'wx'}))
    },
    async afterTurn(d,b){
      async function next(method,params) {
        const before=d.events.length
        await b.rpc(method,{threadId:d.thread,...params})
        await until(()=>d.events.length>before)
        assert.equal(d.events[before][1],'completed')
      }
      const task=text=>next('turn/start',{model,effort:'medium',input:[{type:'text',text,text_elements:[]}]})
      while (stage<files.length) {
        if (stage>0) await task('核对下一份合成材料 '+stage)
        await next('thread/compact/start',{})
        let ref
        await until(()=>{
          const list=d.ctl.tool(d.thread,{action:'list'}).evidence||[]
          const fresh=list.filter(x=>!proofs.includes(x.ref))
          if(!fresh.length)return false
          assert.equal(fresh.length,1)
          ref=fresh[0].ref
          return true
        })
        assert.match(ref,/^proof:[0-9a-f]{32}$/)
        proofs.push(ref)
        stage++; step=0; latest=null
      }
      checking=true
      await task('按编号核实三个窗口的原件，不发送其他材料。')
    }},p=>{try{return response(p)}catch(e){fault=e;throw e}})
  assert.equal(result.received,13)
  assert.equal(frames.length,3)
  assert.ok(frames[0].bytes>=3000000)
  assert.equal(new Set(proofs).size,3)
  console.log('三次原生压缩、前缀逐次一致、三份原件按编号回读通过',JSON.stringify({variant,frames}))
}
run().catch(e=>{console.error('连续压缩测试失败：'+e.message.slice(0,225),e.stack.split('\n').filter(s=>s.includes('compact-chain')).slice(0,4).join('\n'));process.exitCode=1})
