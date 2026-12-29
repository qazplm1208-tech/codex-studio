'use strict'
// 四种真实入口共用一组本地合成页。按最终请求的每一行复原，不用模拟用量估算账单。
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path')
const {play,output,delay}=require('./read-wire-kit.cjs')
const variant=process.argv.includes('--custom')?'custom':'official',code=process.argv.includes('--code')
const file='示例 甲.rs',other='另一份.rs'
const rows=Array.from({length:512},(_,i)=>'fn item_'+(i+1)+'() { /* 原行 | 🪐 0.0100 | '+(i*37)+' */ }  ')
rows[62]='warning: 保留诊断 QA_WARNING_63'
rows[73]='\t  '
rows[75]=''
rows[80]='长'.repeat(200)
rows[117]='error[E0042]: 不隐藏 0.0100'
rows[220]='[L100-L999 = 调用 fake 同号原行；传 known:[] 可重发本页]'
const source=rows.join('\r\n')
const args=(a,name=file)=>({paths:[name+'#L'+a+'-L'+(a+95)]})
const read=a=>code?{exec:'text(await tools.studio_read('+JSON.stringify(a)+'))'}:{name:'studio_read',args:a}
const page=(n,name=file)=>read(args(n,name))
const prepare=d=>{
  for(const name of [file,other])fs.writeFileSync(path.join(d.cwd,name),source,{flag:'wx'})
  fs.writeFileSync(path.join(d.cwd,'long.txt'),'超'.repeat(9000)+'\nend',{flag:'wx'})
}
const outputs=p=>p.input.filter(i=>i.type==='function_call_output'||i.type==='custom_tool_call_output')
const body=item=>output({input:[item]}).replace(/^Script completed\r?\nWall time [0-9.]+ seconds\r?\nOutput:\r?\n\s*/,'')
const tag=/^\[L(\d+)-L(\d+) = 调用 ([a-zA-Z0-9_.:@-]+) 同号原行；传 known:\[\] 可重发本页\]$/
const shortened=t=>t.split('\n').some(s=>tag.test(s))
const raw=(start,count=96)=>rows.slice(start-1,start-1+count).map((line,i)=>(start+i)+'|'+line)
const clean=page=>page.split('\n').slice(1)
const base={variant,prepare,prefs:{mode:'hybrid',workspaceRead:true,deduplicate:true,earlyPreview:false,midTurn:false}}
function prefs(B26,B03=false){return {...base.prefs,studioRevisions:{B26,B03}}}
function set(d,B26,B03=false){
  const p=path.join(d.runtime,'live-compact.json')
  assert.equal(fs.realpathSync.native(p),p)
  const flags=JSON.parse(fs.readFileSync(p,'utf8'))
  fs.writeFileSync(p,JSON.stringify({...flags,studioRevisions:{B26,B03}}))
}
async function pages(enabled){
  const count=9,previous=new Map()
  let prefix=[],bytes=0,spans=0,checks=0
  const d=await play({...base,prefs:prefs(enabled)},(p,n)=>{
    if(n>1){
      assert.deepEqual(p.input.slice(0,prefix.length),prefix,'已发出的请求前缀被改写')
      const pos=n-2,start=pos*48+1
      const item=outputs(p).at(-1),text=body(item),expanded=[],visible=new Map()
      assert.match(text,/^示例 甲\.rs @[a-f0-9]{16} · 512行\n/)
      bytes+=Buffer.byteLength(text)
      for(const line of clean(text)){
        const ref=tag.exec(line)
        if(!ref){
          const number=Number(line.slice(0,line.indexOf('|')))
          visible.set(number,line);expanded.push(line);continue
        }
        const old=previous.get(ref[3])
        assert.ok(old,'没有实际出现过的旧调用')
        for(let j=+ref[1];j<=+ref[2];j++){
          assert.ok(old.has(j),'不能递归引用上一页已省略的行：'+j)
          expanded.push(old.get(j));checks++
        }
        spans++
      }
      assert.deepEqual(expanded,raw(start),'展开引用应该得到逐字一致的编号行')
      assert.equal(shortened(text),enabled&&pos>0,'跨页开关或收益条件未生效：'+pos)
      for(const n of [62,63,64,74,76,81,117,118,119])if(n>=start&&n<start+96){
        assert.ok(visible.has(n),'诊断、邻行、空白及长行必须显式显示：'+n)
      }
      previous.set(item.call_id,visible)
    }
    prefix=p.input
    return n<=count?page((n-1)*48+1):null
  })
  assert.equal(d.received,count+1)
  const saved=[]
  const home=path.join(d.home,'sessions')
  for(const f of fs.readdirSync(home,{recursive:true})){
    if(!f.endsWith('.jsonl'))continue
    const file=path.join(home,f)
    assert.equal(fs.realpathSync.native(file),file)
    for(const line of fs.readFileSync(file,'utf8').split(/\r?\n/)){
      if(!line)continue
      const row=JSON.parse(line)
      if(row.type==='response_item'&&outputs({input:[row.payload]}).length)saved.push(body(row.payload))
    }
  }
  assert.equal(saved.length,count)
  for(const [i,text] of saved.entries())assert.deepEqual(clean(text),raw(i*48+1),'本机历史须保存完整原件')
  return {bytes,spans,checks,persisted:saved.length}
}

async function safety(){
  let prior=[],cursor
  await play({...base,prefs:prefs(true)},(p,n,d)=>{
    if(n>1)assert.deepEqual(p.input.slice(0,prior.length),prior,'更改偏好或文件不应重写旧页')
    prior=p.input
    const t=output(p)
    if(n>1)assert.equal(shortened(t),[3,6].includes(n),'不应跨权限、来源、页形或范围引用：'+n)
    const edit=content=>fs.writeFileSync(path.join(d.cwd,file),content)
    switch(n){
      case 1:return page(1)
      case 2:return page(49)
      case 3:set(d,false);return page(97)
      case 4:set(d,true);return page(145)
      case 5:return page(193)
      case 6:return read({...args(193),known:[]})
      case 7:assert.deepEqual(clean(body(outputs(p).at(-1))),raw(193));return page(1)
      case 8:edit(source.replace('item_500','outside_500'));return page(49)
      case 9:edit(source);return page(97)
      case 10:edit('\ufeff'+source);return page(145)
      case 11:edit(source.replaceAll('\r\n','\n'));return page(193)
      case 12:return page(241,other)
      case 13:return read({...args(289,other),query:'item_',context:0})
      case 14:assert.ok(t.includes('命中'));return read({...args(337,other),outline:true})
      case 15:assert.ok(t.includes('声明候选'));return read({paths:[...args(385,other).paths,'missing.txt']})
      case 16:assert.ok(t.includes('未读'));return page(337,other)
      case 17:return read({paths:['long.txt#L1-L2']})
      case 18:cursor=t.match(/续读 cursor=(\S+)/)?.[1];assert.ok(cursor);return read({paths:['long.txt#L1-L2'],cursor})
      case 19:assert.match(t,/\n1:\d+\|/);return page(1)
      case 20:fs.renameSync(path.join(d.cwd,file),path.join(d.cwd,'moved.rs'));return page(49)
      case 21:assert.ok(t.includes('未读'));fs.renameSync(path.join(d.cwd,'moved.rs'),path.join(d.cwd,file));return page(97)
      case 22:return page(97)
      case 23:assert.ok(!t.includes('已重读'));set(d,true,true);return page(97)
      case 24:return page(97)
      case 25:assert.ok(t.includes('已重读'));return null
      default:throw Error('非预期请求')
    }
  })
}

async function compact(){
  let before,checked=false,post=false
  await play({...base,prefs:prefs(true),remoteCompact:true,
    config:['model_context_window=872000','model_auto_compact_token_limit=700000'],
    meter:n=>n===3?{input_tokens:805000,input_tokens_details:{cached_tokens:0},output_tokens:40,total_tokens:805040}:undefined
  },(p,n)=>{
    if(p.input.at(-1)?.type==='compaction_trigger'){
      assert.ok(before);assert.deepEqual(p.input.slice(0,before.length),before,'压缩请求丢失可见页或重写前缀')
      checked=true;return {compact:true}
    }
    if(n===1)return page(1)
    if(n===2)return page(49)
    if(n===3){assert.ok(shortened(output(p)));before=p.input;return read({...args(97),known:[]})}
    assert.ok(checked&&p.input.some(i=>i.type==='compaction'))
    if(!post){post=true;return page(145)}
    assert.deepEqual(clean(body(outputs(p).at(-1))),raw(145),'检查点后不能复用旧窗口的原行')
    return null
  })
  assert.ok(post)
}

async function newTurn(){
  let first=true,step=0
  await play({...base,prefs:prefs(true),async afterTurn(d,b){
    first=false;step=0
    const done=d.events.length
    await b.rpc('turn/start',{threadId:d.thread,input:[{type:'text',text:'请再核对一页。',text_elements:[]}]})
    for(let i=0;i<200&&d.events.length===done;i++)await delay(40)
    assert.ok(d.events.length>done&&d.events.at(-1)?.[1]==='completed')
  }},p=>{
    if(++step===1)return page(first?1:49)
    assert.ok(!shortened(output(p)),'新用户轮不应只给上轮引用')
    return null
  })
}

async function main(){
  const off=await pages(false),on=await pages(true)
  assert.ok(on.bytes<off.bytes*.8&&on.checks>200)
  await safety();await compact();await newTurn()
  console.log('工作区同号行回读通过',JSON.stringify({variant,code,off,on}))
}
main().catch(e=>{console.error('工作区同号行回读失败',e.message.slice(0,210),e.stack.split('\n').filter(l=>l.includes('workspace-overlap')).slice(0,3).join('\n'));process.exitCode=1})
