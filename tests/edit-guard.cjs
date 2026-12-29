'use strict'
// 同一批人工任务分别走原生补丁、代码模式与终端的补丁识别。负例不是只看一句拒绝：逐项核验目录、索引和 HEAD。
const assert=require('node:assert/strict')
const {git,read,repo,seed,replace,block,change,add,exec,code,patch,exercise}=require('./edit-guard-kit.cjs')
const baseline=process.argv.includes('--baseline'),variant=process.argv.includes('--custom')?'custom':'official'
const ap='src/view.rs',output='src/report.rs',notes='tests/read.rs'
const keep='const TITLE: &str = "原题";',user='const TITLE: &str = "用户编辑";',stage='const TITLE: &str = "用户暂存";'
const old='const COUNT: u8 = 0;',newer='const COUNT: u8 = 1;',later='const COUNT: u8 = 2;'
const draft='const USER: &str = "保留当前草稿";',draft2='const USER: &str = "已由用户再改";'
const source=[keep,'','fn extra() {','    let index = 10;','    println!("result");','}','','// 分项计数',old,''].join('\n')
const bare='const ORIGINAL: u32 = 74;',changed='const ORIGINAL: u32 = 75;'
const clean={ [ap]:source,[output]:bare+'\n','src/空 格.md':'ORIGINAL_TEXT\n','docs/read.md':'DOCUMENT\n'}
const stats=[]
const wrote=(label,tool,files,check,setup)=>({label,tool,setup,assert({d,guard,text,changed}){
  assert.equal(guard,false,label+' 不应被拒绝')
  assert.deepEqual(changed.sort(),files.slice().sort(),label+' 未落实预期写入：'+text.slice(0,145))
  if(check)check(d)
}})
const denied=(label,tool,name,setup)=>({label,tool,setup,assert({guard,text,before,after,changed}){
  if(baseline)return
  assert.deepEqual(changed,[],label+' 越界请求产生了实际写入')
  assert.deepEqual(after,before,label+' 原件状态发生变化')
  assert.ok(guard,label+' 没有可识别的改动保护提示：'+text.slice(0,185))
  if(name)assert.ok(text.includes(name),label+' 拒绝理由须能定位具体目标：'+text.slice(0,185))
  assert.ok(text.length<2000,'拒绝信息不应携带大段文件内容')
}})
const checked=(label,tool,check)=>({label,tool,assert({text,guard,changed,d}){
  assert.ok(!guard&&changed.length===0,label+' 不应被拒绝或写入')
  check(text,d)
}})
async function group(label,opts){
 const {out}=await exercise({...opts,variant})
 stats.push({label,steps:out.length,denied:out.filter(r=>r.guard).length,changed:out.filter(r=>r.files).length,
  untouched:out.filter(r=>!r.files).length,ms:+out.reduce((a,r)=>a+r.ms,0).toFixed(1)})
}
async function scope(via){
 const start='仅修改：src/view.rs、tests/read.rs\n更新计数并添加测试。'
 const one=denied('跨文件整批',patch(block(change(ap,old,newer),change(output,bare,changed)),via),'report.rs')
 if(baseline) {
   const {out}=await exercise({variant,prompt:start,prepare:d=>repo(d,clean),steps:[one]})
   assert.equal(out[0].files,2,'旧版没有复现这一路径，不能把工具自身失败计成有效对照：'+via)
   stats.push({label:'旧版-'+via,files:out[0].files,blocked:out[0].guard})
   return
 }
 await group('限定-'+via,{prompt:start,prepare:d=>repo(d,clean),steps:[
  one,
  wrote('继续实现',patch(block(change(ap,old,newer),add(notes,'// 配套测试')),via),[ap,notes]),
  denied('无关新增',patch(block(add('tests/other.rs','// 不在授权列表')),via),'other.rs'),
  wrote('自己继续修改',patch(block(change(ap,newer,later)),via),[ap],d=>assert.equal(read(d,ap),source.replace(old,later))),
  checked('读取无关文件',{name:'studio_read',args:{paths:[output]}},text=>assert.ok(text.includes(bare))),
 ]})
}
async function preserve(kind){
 const prior=kind==='index'?stage:user
 await group('保留用户修改-'+kind,{prompt:'在设置页同步新的计数，并保留原有修改。',prepare(d){
  repo(d,clean)
  if(kind!=='unstaged'){
    replace(d,ap,keep,stage)
    git(d,'add','--',ap)
  }
  if(kind!=='index')replace(d,ap,kind==='both'?stage:keep,user)
  seed(d,notes,draft+'\n')
 },steps:[
  wrote('同文件其他行',patch(block(change(ap,old,newer))),[ap],d=>assert.equal(read(d,ap),source.replace(keep,prior).replace(old,newer))),
  denied('覆盖已有行',patch(block(change(ap,prior,keep)),kind==='index'?'code':'direct'),'view.rs'),
  denied('新增同名文件',patch(block(add(notes,'// 不能覆盖原文件'))),'read.rs'),
  wrote('只在现有草稿后追加',patch(block('*** Update File: '+notes+'\n@@\n '+draft+'\n+// 新增断言')),[notes],d=>assert.equal(read(d,notes),draft+'\n// 新增断言\n')),
  denied('覆盖旧草稿',patch(block(change(notes,draft,draft2))),'read.rs'),
  wrote('继续可做的独立实现',patch(block(change(output,bare,changed)),'code'),[output],d=>{
    assert.equal(read(d,ap),source.replace(keep,prior).replace(old,newer))
    assert.equal(git(d,'show',':'+ap),kind==='unstaged'?source:source.replace(keep,stage))
  })
 ]})
}
async function race(){
 await group('读取后外部变化',{prompt:'请修改设置页计数。',prepare:d=>repo(d,clean),steps:[
  checked('先读',{name:'studio_read',args:{paths:[ap]}},text=>assert.ok(text.includes(old))),
  denied('外部写入后拒绝旧计划',patch(block(change(ap,old,newer))),'view.rs',d=>replace(d,ap,keep,user)),
  checked('回读新基线',{name:'studio_read',args:{paths:[ap]}},text=>assert.ok(text.includes(user))),
  wrote('回读后再次局部修改',patch(block(change(ap,old,newer))),[ap],d=>assert.ok(read(d,ap).includes(user))),
 ]})
}
async function denial(){
 await group('明确排除与中文路径',{prompt:'不要动 src/report.rs\n给视图和文档分别更新一个字段。',prepare:d=>repo(d,clean),steps:[
  denied('明确排除',patch(block(change(output,bare,changed))),'report.rs'),
  wrote('普通中文路径',patch(block(change('src/空 格.md','ORIGINAL_TEXT','修改一个字段'))),['src/空 格.md'])
 ]})
 await group('明示路径',{prompt:'只改 '+String.fromCharCode(96)+'src/空 格.md'+String.fromCharCode(96),prepare:d=>repo(d,clean),steps:[
  denied('前缀相似路径',patch(block(add('src/空 格.md.copy','样本'))),'copy'),
  wrote('指定单文件',patch(block(change('src/空 格.md','ORIGINAL_TEXT','中文样本'))),['src/空 格.md'])
 ]})
 await group('明确只读',{prompt:'先只读，不要改代码\n核对计数。',prepare:d=>repo(d,clean),steps:[
  denied('只读不能写',patch(block(change(ap,old,newer))),'view.rs'),
  checked('拒绝后仍可读',{name:'studio_read',args:{paths:[ap]}},text=>assert.ok(text.includes(old)))
 ]})
}
async function main(){
 for(const via of ['direct','code','shell','nested'])await scope(via)
 if(!baseline){
  for(const kind of ['unstaged','index','both'])await preserve(kind)
  await race()
  await denial()
 }
 console.log('修改边界回环',JSON.stringify({variant,baseline,stats}))
}
main().catch(e=>{console.error('边界样本未通过',e.stack?.slice(0,680),JSON.stringify(stats));process.exitCode=1})
