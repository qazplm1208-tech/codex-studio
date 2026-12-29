'use strict'
// 用实际应用服务与本机 Responses 回环比较 B17、B19。工具只读取本例文件，审批策略始终只读。
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const {play, output, delay, model} = require('./read-wire-kit.cjs')
const {root, recordTestProgram} = require('./rust-archive-kit.cjs')

const document = Array.from({length: 346},(_,i) =>
  'QA_TOOL_LINE_'+String(i).padStart(4,'0')+' | response '+(i*19)+' | sample data ABCDEF0123456789abcdef').join('\n')
const marker = 'QA_TOOL_LINE_0138'
const cmd = 'Get-Content -LiteralPath report.txt -Raw -Encoding UTF8'
const terminal = command => ({cmd:command,tty:false,login:false,yield_time_ms:10000,max_output_tokens:19000})
const read = () => ({name:'exec_command',args:terminal(cmd)})
const nested = command => 'await tools.exec_command('+JSON.stringify(terminal(command))+')'
const run = command => ({exec:'text(('+nested(command)+').output)'})
const direct = {type:'function',name:'read_file',description:'只为合成对照提供同名的动态工具',deferLoading:false,
  inputSchema:{type:'object',properties:{path:{type:'string'}},required:['path'],additionalProperties:false}}
const known = text => /\[shadow:([a-z]+:[a-f0-9]+)\]/.exec(text)?.[1]
const opts = variant => variant==='custom'?['-c','features.prefer_mxc=true','-c','features.statsig_gates=true']:[]
function prepare({runtime,cwd}) {
  const cli='engine/bin/codex.exe'
  const dest=path.join(runtime,cli)
  try { fs.linkSync(path.join(root,cli),dest) }
  catch(e) { if(e.code!=='EXDEV')throw e;fs.copyFileSync(path.join(root,cli),dest,fs.constants.COPYFILE_EXCL) }
  recordTestProgram(dest)
  fs.writeFileSync(path.join(cwd,'report.txt'),document,{flag:'wx'})
}
function permissions(started){
  assert.equal(started.sandbox.type,'readOnly','分类实验不应改变只读模式')
  assert.equal(started.approvalPolicy,'on-request','分类实验不应改变审批策略')
}
function settings(variant,strict,proof){
  return {variant,extra:opts(variant),prepare,started:permissions,fixtureBudget:24,
    prefs:{earlyPreview:true,midTurn:false,deduplicate:false,autoProbe:false,
      studioRevisions:{B05:false,B17:strict,B19:proof}}}
}
function positive(value,tag){
  assert.ok(known(value),tag+' 应提供可回查的原文编号；长度 '+Buffer.byteLength(value)+'，开头 '+value.slice(0,103))
  assert.ok(Buffer.byteLength(value)<Buffer.byteLength(document)/2,tag+' 预览应有实际收益')
}
function protectedText(value,tag){
  assert.equal(known(value),undefined,tag+' 不应进入折叠路径')
  assert.ok(value.includes(marker),tag+' 应保留工具正文的中段；长度 '+Buffer.byteLength(value)+'，开头 '+value.slice(0,103))
}
async function semantic(variant,strict){
  const actions = [
    ['内置只读',read(),true],
    ['动态同名',{name:'read_file',args:{path:'report.txt'}},false],
    ['注释不是读取',{exec:'// Get-Content -Raw report.txt\ntext('+JSON.stringify(document)+')'},false],
    ['真实子调用',run(cmd),true],
    ['两项全读',{exec:'const a='+nested(cmd)+';await tools.exec_command('+JSON.stringify(terminal('Get-Item -LiteralPath report.txt'))+');text(a.output)'},true],
    ['先读后写',{name:'exec_command',args:terminal(cmd+'; Set-Variable -Name OnlySynthetic -Value 1')},false],
    ['子调用混合',{exec:'const a='+nested(cmd)+';'+nested('Set-Variable -Name OnlySynthetic -Value 1')+';text(a.output)'},false],
    ['已退出但子调用失败',{exec:'const a='+nested(cmd)+';'+nested('Get-Content -LiteralPath no-such-test-file')+';text(a.output)'},false],
    ['管道与重定向',{name:'exec_command',args:terminal(cmd+'; Write-Output ignore > $null')},false],
    ['失败返回',{name:'exec_command',args:terminal(cmd+'; exit 7')},false],
    ['数字切片',{name:'exec_command',args:terminal("Get-Content -Encoding UTF8 'report.txt' | Select-Object -Skip 1 -First 338")},true],
    ['切片后还有脚本',{name:'exec_command',args:terminal("Get-Content report.txt | Select-Object -First 338 | ForEach-Object { $_ }")},false],
    ['动态切片',{name:'exec_command',args:terminal("Get-Content report.txt | Select-Object -First $(337 + 1)")},false],
    ['伪读取后重定向',{name:'exec_command',args:terminal("Get-Content report.txt | Select-Object -First 338; Write-Output test > $null")},false],
  ]
  let dynamic=0
  const trace=[]
  const d=await play({...settings(variant,strict,false),dynamicTools:[direct],answer(q,b){
    if(q.method!=='item/tool/call'||q.params.tool!=='read_file')return false
    dynamic++
    return b.answer(q.id,{success:true,contentItems:[{type:'inputText',text:document}]})
  }},(p,n)=>{
    if(n>1){
      const [tag,,readOnly]=actions[n-2]
      const data=output(p)
      trace.push({kind:tag,bytes:Buffer.byteLength(data),preview:Boolean(known(data))})
      if(strict) (readOnly?positive:protectedText)(data,tag)
      else if(n===3||n===4) positive(data,tag)
      if(tag==='失败返回') assert.match(data,/Process exited with code 7/)
    }
    return actions[n-1]?.[1]
  })
  assert.equal(dynamic,1)
  assert.equal(d.received,actions.length+1)
  assert.equal(fs.readFileSync(path.join(d.cwd,'report.txt'),'utf8'),document)
  if(strict) {
    const rows=d.ctl.list(d.thread)
    for(const row of rows){
      assert.ok(['readcall_1','readcall_4','readcall_5','readcall_11'].includes(row.callId),'受保护的结果进入了本机归档：'+row.callId)
    }
  }
  return trace
}
async function eventually(condition,message){
  for(let i=0;i<200;i++){
    if(await condition())return
    await delay(30)
  }
  throw Error(message)
}

async function compact(variant,enabled,interrupt,strict=true){
  let bridge,phase='seed',pending,ref,proof,swapCount=0,requestCount=0
  const first='合成回环的用户输入，不得作为证据入库 Q_USER_613300'
  const list=d=>d.ctl.tool(d.thread,{action:'list'}).evidence||[]
  const starts=[]
  const result=await play({...settings(variant,strict,enabled),prompt:first,remoteCompact:true,
    config:['model_context_window=872000','model_auto_compact_token_limit=700000'],
    started(t,b){
      permissions(t)
      bridge=b
      b.on('event',e=>{
        if(e.params?.threadId!==t.thread.id)return
        if(e.method==='turn/started')starts.push(e.params.turn.id)
        if(e.method==='item/completed'&&e.params.item?.type==='contextCompaction')swapCount++
      })
    },
    async afterTurn(d,b){
      assert.equal(list(d).length,0,'尚未发生压缩不得挂接证据')
      assert.ok(d.ctl.list(d.thread).some(r=>r.ref===ref),'预期先有真实的原件归档')
      phase='compact'
      const before=d.events.length
      await b.rpc('thread/compact/start',{threadId:d.thread})
      await eventually(()=>d.events.length>before,'压缩任务未结束')
      const status=d.events[before][1]
      if(interrupt){
        assert.equal(status,'interrupted','确实中止原生压缩后才能验证未挂证据')
        await delay(820)
        assert.equal(list(d).length,0,'未采纳的压缩不能产生回查引用')
        return
      }
      assert.equal(status,'completed')
      assert.equal(swapCount,1,'实际压缩没有成功安装')
      if(enabled){
        await eventually(()=>{
          proof=list(d)[0]?.ref
          return proof
        },'已丢弃的归档原件没有关联到压缩前证据')
        assert.match(proof,/^proof:[0-9a-f]{32}$/)
        assert.equal(list(d).length,1)
      }else{
        await delay(820)
        assert.equal(list(d).length,0,'B19 关闭后仍然自动建立了证据索引')
      }
      phase='verify'
      await b.rpc('turn/start',{threadId:d.thread,model,effort:'medium',input:[{type:'text',text:'只核对当前材料',text_elements:[]}]})
      await eventually(()=>d.events.length>before+1,'原生压缩后无法继续对话')
      assert.equal(d.events[before+1][1],'completed')
    }
  },async(p,n,d)=>{
    if(p.input.at(-1)?.type==='compaction_trigger'){
      requestCount++
      assert.equal(phase,'compact')
      assert.ok(JSON.stringify(p.input).includes('[shadow:'+ref+']'),'不能为生成证据而展开压缩请求的原文')
      assert.equal(list(d).length,0,'尚未采纳的压缩不能产生证据')
      if(interrupt){
        await eventually(()=>starts.length>=2,'压缩轮次未进入可中断状态')
        pending=bridge.rpc('turn/interrupt',{threadId:d.thread,turnId:starts.at(-1)})
        await pending
      }
      return {compact:true}
    }
    if(n===1)return read()
    if(phase==='seed'){
      ref=known(output(p));assert.ok(ref,'工具结果未归档');return
    }
    assert.equal(phase,'verify')
    if(n===4){
      assert.ok(p.input.some(x=>x.type==='compaction'),'未覆盖原生压缩窗口')
      const wire=JSON.stringify(p.input)
      assert.ok(!wire.includes(marker)&&!wire.includes('proof:'),'未请求时不得补入工具正文或引入新的全局提示')
      assert.ok(!p.input.some(x=>x.call_id==='readcall_1'),'测试必须实际移除旧的工具结果')
      if(enabled)return {name:'live_compact_context',args:{action:'read',target:proof,query:marker}}
      return
    }
    assert.equal(n,5)
    const text=output(p)
    assert.ok(text.includes(marker)&&text.includes(proof),'精确回查没有返回已核验的材料')
    assert.ok(!text.includes('Q_USER_613300'))
  })
  if(pending)await pending
  assert.equal(requestCount,1)
  assert.equal(result.received,interrupt?3:enabled?5:4)
}

async function cold(variant){
  const {Bridge}=require('./test-bridge.cjs')
  const saved=[]
  let newProcess=false
  const sample=await play({...settings(variant,true,true),
    dynamicTools:[direct],
    answer(q,b){
      if(q.method!=='item/tool/call'||q.params.tool!=='read_file')return false
      return b.answer(q.id,{success:true,contentItems:[{type:'inputText',text:document}]})
    },
    async afterTurn(d,b){
      const child=b.proc
      b.stop()
      await eventually(()=>child.exitCode!=null,'首个回放进程无法停止')
      const bridge=new Bridge(path.join(root,'engine/bin/codex.exe'),d.home,d.cwd,opts(variant),await d.ctl.adapter(variant))
      let problem,complete=0
      bridge.on('request',q=>{problem=Error('冷启动不应重新执行旧工具');bridge.answer(q.id,null,'回放过程不准执行旧工具')})
      bridge.on('event',e=>{
        if(e.method==='error')problem=Error('恢复服务返回了错误')
        if(e.method==='turn/completed'){
          if(e.params.turn.status!=='completed')problem=Error('恢复后请求未完成')
          complete++
        }
      })
      newProcess=true
      try{
        await bridge.start()
        const resumed=await bridge.rpc('thread/resume',{model,threadId:d.thread,excludeTurns:true})
        permissions(resumed)
        for(let i=1;i<=3;i++){
          await bridge.rpc('turn/start',{threadId:d.thread,model,effort:'medium',input:[{type:'text',text:'合成续接检查 '+i,text_elements:[]}]})
          await eventually(()=>problem||complete===i,'冷启动后无法继续回环')
          if(problem)throw problem
        }
      }finally{
        const second=bridge.proc
        bridge.stop()
        if(second)await eventually(()=>second.exitCode!=null,'第二个回放进程无法停止')
      }
    }
  },(p,n)=>{
    if(!newProcess&&n===1)return read()
    if(!newProcess&&n===2)return {name:'read_file',args:{path:'report.txt'}}
    if(!newProcess&&n===3)return run(cmd)
    const fields=p.input.filter(v=>['function_call_output','custom_tool_call_output'].includes(v.type)).map(v=>typeof v.output==='string'?v.output:v.output.map(t=>t.text).join('\n'))
    assert.equal(fields.length,3)
    saved.push(fields)
  })
  assert.equal(sample.received,7)
  assert.equal(saved.length,4)
  positive(saved[0][0],'首轮可信调用')
  protectedText(saved[0][1],'未验证的同名动态来源')
  positive(saved[0][2],'首轮已核对嵌套读取')
  console.log('B17 两个独立进程的原调用/同名动态/嵌套读取字节：',variant,JSON.stringify(saved.map(row=>row.map(v=>Buffer.byteLength(v)))))
  for(const row of saved.slice(1))assert.deepEqual(row,saved[0],'冷重开必须精确延续已核实预览，不能收缩未知来源')
  const rows=sample.ctl.list(sample.thread)
  assert.equal(rows.length,2,'重开不能建立新的归档原件')
  for(const index of [0,2]){
    const ref=known(saved[0][index])
    assert.ok(rows.some(r=>r.ref===ref),'同一预览的原件编号发生了变化')
    const result=sample.ctl.tool(sample.thread,{action:'read',target:ref,query:marker})
    assert.ok(result.text.includes(marker)||result.hit?.text.includes(marker),'冷重开不能清洗或覆盖原始正文')
  }
}

async function main(){
  const variants=process.argv.includes('--custom')?['custom']:process.argv.includes('--official')?['official']:['official','custom']
  for(const variant of variants){
    const old=await semantic(variant,false)
    const active=await semantic(variant,true)
    assert.ok(old[1].preview&&old[2].preview&&!active[1].preview&&!active[2].preview)
    console.log('B17 真实工具 A/B：',variant,JSON.stringify({兼容预览:old.filter(x=>x.preview).length,严格预览:active.filter(x=>x.preview).length,分类:active}))
    await cold(variant)
    await compact(variant,false,false)
    await compact(variant,true,true)
    await compact(variant,true,false)
    if(variant==='official')await compact(variant,true,false,false)
    console.log('B19 原生压缩：',variant,'关闭、取消、成功安装后精确回读通过。')
  }
}
main().catch(e=>{console.error('工具语义与证据验证失败：',e.message.slice(0,390),e.stack.split('\n').filter(l=>l.includes('compact-semantics')).slice(0,4).join('\n'));process.exitCode=1})
