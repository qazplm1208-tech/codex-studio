'use strict'
// 核对 Git 读取的异常边界；样本全部位于私有槽内，linked worktree 的两个工作副本都由本进程初始化。
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const {exercise,read,repo,subproject,git,replace,seed,block,change,add,patch}=require('./edit-guard-kit.cjs')
const variant=process.argv.includes('--custom')?'custom':'official'
const app='src/view.txt',other='src/other.txt',added='tests/测试.txt',literal='src/计数 [1].txt'
const title='title=x1',user='title=u1',next='title=v1',old='count=1',now='count=2',last='count=3'
const base=[title,'','// 计数',old,'','// 末尾',''].join('\n')
const files={[app]:base,[other]:base},report={variant,issues:[],cases:0,blocked:0,allowed:0}
const basic=d=>repo(d,files)
const ask=(label,body,target,expect,setup,match)=>({label,setup,tool:patch(block(body)),assert({d,changed,guard,text}){
 if(expect===false){
  assert.ok(!changed.length,label+' 误改了内容或索引')
  assert.ok(guard,label+' 缺少保护说明：'+text.slice(0,140))
  if(match)assert.ok(match.test(text),label+' 拦截原因不符：'+text.slice(0,110))
  report.blocked++
 }else{
  assert.ok(!guard,label+' 被误拦：'+text.slice(0,170))
  assert.deepEqual(changed,[target],label+' 未仅修改目标：'+text.slice(0,120))
  assert.ok(read(d,target)===expect,label+' 原件的非目标内容发生变化')
  report.allowed++
 }
}})
const keep=(name=app)=>ask('只修改独立字段',change(name,old,now),name,base.replace(title,user).replace(old,now))
const prevent=(name=app)=>ask('保留用户字节',change(name,user,next),name,false,undefined,/已有改动|无法核实/)
const newFile=()=>ask('允许新增配套测试',add(added,'说明'),added,'说明\n')
async function check(name,prepare,steps){
 try{
   await exercise({variant,prepare,steps,prompt:'添加计数和对应检查。'})
   report.cases++
 }catch(e){report.issues.push(name+'：'+e.message.split('\n')[0].slice(0,138))}
}
async function main(){
 await check('链接工作树',d=>{
   const source=path.join(d.folder,'local-source')
   fs.mkdirSync(source)
   const owner={...d,cwd:source}
   repo(owner,files)
   git(owner,'worktree','add','--quiet','--detach',d.cwd,'HEAD')
   assert.ok(fs.lstatSync(path.join(d.cwd,'.git')).isFile())
   d.owner=owner;d.linked=true
   replace(d,app,title,user)
 },[prevent(),keep(),newFile()])
 await check('未提交的初始暂存',d=>{
   git(d,'init','--quiet','--template=')
   d.unborn=true
   seed(d,app,base)
   git(d,'add','--',app)
   replace(d,app,title,user)
 },[prevent(),newFile()])
 await check('先前截断的仓库',d=>{
   seed(d,app,base)
   const root=path.join(d.cwd,'.git')
   fs.mkdirSync(root)
   fs.writeFileSync(path.join(root,'HEAD'),'not valid\n',{flag:'wx'})
   d.broken=true
 },[ask('损坏元数据不能当成无 Git',change(app,old,now),app,false,undefined,/Git|无法核实/)])
 await check('父仓仅暂存的项目',d=>{
   d.owner={...d,cwd:d.folder}
   d.unborn=true
   git(d.owner,'init','--quiet','--template=')
   seed(d,app,base)
   git(d.owner,'add','--','workspace/'+app)
   replace(d,app,title,user)
 },[prevent(),newFile()])
 await check('路径含通配符字样',d=>{
   repo(d,{[literal]:base,'src/计数 1.txt':base})
   replace(d,literal,title,user)
 },[prevent(literal),keep(literal)])
 await check('授权期间索引改变',basic,[
   ask('本轮第一次写入',change(app,old,now),app,base.replace(old,now)),
   ask('使用者暂存后不再自动归属模型',change(app,now,last),app,false,d=>git(d,'add','--',app),/已有改动/),
   ask('继续其他动作',change(other,old,now),other,base.replace(old,now)),
 ])
 await check('相同字节数不同内容',d=>{
   basic(d);replace(d,app,title,user);git(d,'add','--',app);replace(d,app,user,next)
 },[
   ask('索引和工作树长度相同仍需核验',change(app,next,title),app,false),
   ask('保留两个版本的差异',change(app,old,now),app,base.replace(title,next).replace(old,now))
 ])
 await check('同一原件多个目标',d=>{
   basic(d);replace(d,app,title,user);replace(d,other,old,now)
 },[
   ask('共享原件不能共享行掩码',change(app,old,now)+'\n'+change(other,now,last),app,false),
   keep(),ask('第二份的标题没有被改过',change(other,title,next),other,base.replace(title,next).replace(old,now))
 ])
 const big=base+'0123456789ABCD'.repeat(80008)+'\n'
 await check('大原件无需获取正文',d=>repo(d,{[app]:big}),[
   ask('合法内容本身可以核实',change(app,old,now),app,big.replace(old,now)),
 ])
 await check('大原件被外部修改',d=>{repo(d,{[app]:big});replace(d,app,title,user)},[
   ask('不能把截断后的基准当作准确原件',change(app,user,next),app,false),newFile()
 ])
 await check('嵌套子目录的原有文件',d=>{subproject(d,files);replace(d,app,title,user)},[prevent(),keep()])
 console.log('Git 边界条件对照',JSON.stringify(report))
 if(report.issues.length)process.exitCode=1
}
main().catch(e=>{console.error('Git 边界校验失败：',e.message.slice(0,155));process.exitCode=1})
