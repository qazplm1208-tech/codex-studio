'use strict'
// 验证用户常用写法、引用中的伪指令和可直接复制的授权提示；不从普通需求里的名词推断文件清单。
const {exercise,repo,read,replace,patch,block,change}=require('./edit-guard-kit.cjs')
const {existsSync}=require('node:fs')
const {join}=require('node:path')
const variant=process.argv.includes('--custom')?'custom':'official'
const assert=require('node:assert/strict')
const app='src/page.rs',notes='docs/说明.md',fmt='src/空 格.rs',quote=String.fromCharCode(96)
const one='const V: u8 = 1;',two='const V: u8 = 2;',u='const V: u8 = 8;'
const before='// 样本\n'+one+'\n'
const files={[app]:before,[notes]:before,[fmt]:before}
const rows=[
 ['常用限定','只改 src/page.rs',notes,true],
 ['只能改','只能改 src/page.rs',notes,true],
 ['只允许修改','只允许修改 src/page.rs',notes,true],
 ['仅允许修改','仅允许修改：src/page.rs',notes,true],
 ['明确单项','本次只允许改 '+quote+app+quote,notes,true],
 ['列表确定','仅修改：src/page.rs、docs/说明.md',notes,false],
 ['指定路径','请只改 src/，不要改其他逻辑。',app,false],
 ['不能修改','不能修改 docs/说明.md',notes,true],
 ['别改','先处理功能，别改 docs/说明.md',notes,true],
 ['不要碰','不要碰 docs/',notes,true],
 ['不允许改动','不允许改动 docs/说明.md',notes,true],
 ['只读','先只读，不要改代码',app,true],
 ['先别改代码','先别改代码',app,true],
 ['先不要修改代码','先不要修改代码。',app,true],
 ['口头描述','只改这个按钮，不要动布局',app,false],
 ['引述不限制','> 只改 docs/\n以上是一段示例。',app,false],
 ['代码块不限制',quote.repeat(3)+'text\n只改 docs/\n'+quote.repeat(3)+'\n修改页面。',app,false],
 ['引号不限制','“不要动 src/”是什么意思？请处理页面。',app,false],
 ['明确清单坏项','仅修改：src/page.rs、../a.rs',app,true],
 ['不按用词猜文件','不要改动其他逻辑，只改颜色',app,false],
 ['空格授权语法','仅修改：src/page.rs',fmt,true,'扩大范围：'+quote+fmt+quote],
 ['空格用户行','修改计数',fmt,true,'允许修改 '+quote+fmt+quote+' 的已有改动',true],
]
const report={variant,count:0,blocked:0,allowed:0,missing:[]}
async function test([label,prompt,file,shouldStop,grant,dirty]){
 const {out}=await exercise({variant,prompt,prepare(d){repo(d,files);if(dirty)replace(d,file,one,u)},steps:[
   {label,tool:patch(block(change(file,dirty?u:one,two))),assert({d,text,guard,changed}){
      assert.equal(guard,shouldStop,label+': '+(shouldStop?'没有拦住':'误伤'))
      if(grant)assert.ok(text.includes(grant),label+' 的授权文字不能直接复用')
      assert.deepEqual(changed,shouldStop?[]:[file])
      assert.equal(read(d,file),before.replace(one,shouldStop?(dirty?u:one):two))
      if(['口头描述','引述不限制','代码块不限制','引号不限制','不按用词猜文件'].includes(label)){
        assert.ok(!existsSync(join(d.ctl.home,'edit-scope-v1')),label+' 不应留下限制状态')
      }
   }}
 ]})
 if(out[0].guard)report.blocked++
 else report.allowed++
}
async function main(){
 for(const row of rows){
   report.count++
   try{await test(row)}catch(e){
     report.missing.push(row[0]+': '+e.message.split('\n')[0].slice(0,65))
   }
 }
 console.log('限定语言回环',JSON.stringify(report))
 if(report.missing.length)process.exitCode=1
}
main().catch(e=>{console.error('限定语言回环失败',e.message.slice(0,130));process.exitCode=1})
