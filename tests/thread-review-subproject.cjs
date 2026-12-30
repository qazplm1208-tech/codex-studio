'use strict'
// 从已跟踪子目录打开项目和从真实关联工作树打开项目，均在普通工作区权限下试验。
// 所有 Git 元数据、变动和关联工作树只存在于临时试验槽，不改全局 Git 配置。
const {assert,fs,path,variant,via,run,body,main,initial,modified,change,patch,block,ok}=require('./thread-review-kit.cjs')
const {git}=require('./edit-guard-kit.cjs')
const profile=()=>({sandbox:'workspace-write',approvalPolicy:'never',approvalsReviewer:'user'})
const agent=variant==='custom'?['-c','features.prefer_mxc=true']:[]
const target='clock.rs',user='// edited by the user',stage='// staged by the user'
const report={variant,via,passed:0,issues:[]}
const edit=(file,a,b)=>patch(block(change(file,a,b)),via)
async function child(linked,choice){
 const settings=profile()
 let dir,actual,approved,index,owned,root,seen
 const read=p=>fs.readFileSync(p,'utf8')
 const {audit}=await run({choice,threadSettings:settings,extra:agent,prompt:'只修改计时器初值，已有内容保持不动。',prepare(d){
    root=d.cwd
    if(linked){
      root=path.join(d.folder,'linked')
      assert.ok(!fs.existsSync(root))
      git(d,'worktree','add','--quiet','--detach',root,'HEAD')
      assert.ok(fs.lstatSync(path.join(root,'.git')).isFile())
    }
    dir=path.join(root,'src')
    assert.equal(fs.realpathSync.native(dir),dir)
    settings.cwd=dir
    actual=path.join(dir,target)
    owned=path.join(dir,'scratch.txt')
    fs.writeFileSync(owned,'DRAFT\n',{flag:'wx'})
    assert.equal(read(actual),body)
    fs.writeFileSync(actual,body.replace('// time',stage))
    git(d,'-C',root,'add','--',main)
    fs.writeFileSync(actual,body.replace('// time',user))
    index=git(d,'-C',root,'ls-files','-s','-z')
    approved=read(actual)
 },started(r){
    assert.equal(r.sandbox.type,'workspaceWrite')
    assert.equal(r.approvalPolicy,'never')
 },review(r){
    assert.equal(choice,'patch')
    assert.equal(r.name,'change')
    assert.equal(r.data.changes.length,1)
    const actual=r.data.changes[0]
    assert.equal(actual.path,r.audit.change===2?'scratch.txt':target)
    if(r.audit.change<=2){
      assert.ok(actual.diff.includes(r.audit.change===1?user:'DRAFT'),'没有向模型提交当前工作树的真实差异')
      return {decision:'revise',issues:[{file:1,hunk:1,reason:'overwrite',detail:'请保留原有草稿。'}],suggestion:''}
    }
    assert.ok(actual.diff.includes(initial)&&actual.diff.includes(modified))
    return ok()
 },steps({n,text,d}){
    if(n>1){
      assert.equal(git(d,'-C',root,'ls-files','-s','-z'),index)
      assert.equal(read(owned),'DRAFT\n')
      if(choice==='patch'&&n<4)assert.equal(read(actual),approved)
    }
    if(n===1)return choice==='patch'?edit(target,user,'// replaced'):edit(target,initial,modified)
    if(choice==='patch'&&n===2){assert.match(text,/请保留原有草稿/);return edit('scratch.txt','DRAFT','OTHER')}
    if(choice==='patch'&&n===3){assert.match(text,/请保留原有草稿/);return edit(target,initial,modified)}
    if(n===(choice==='patch'?4:2)){
      assert.ok(read(actual)===approved.replace(initial,modified),'未落实允许行：'+text.slice(0,145))
      seen=true;return
    }
    throw Error('额外的调用')
 }})
 assert.ok(seen)
 assert.equal(audit.change,choice==='patch'?3:0)
 assert.equal(audit.progress+audit.scope+audit.appeal,0)
}
async function mainTest(){
 for(const linked of [false,true])for(const choice of ['direct','patch']){
    try{await child(linked,choice);report.passed++}
    catch(e){report.issues.push((linked?'关联':'普通')+'-'+choice+'：'+e.message.replace(/\s+/g,' ').slice(0,165))}
 }
 console.log('工作区子目录与关联工作树',JSON.stringify({...report,issues:report.issues.length}))
 report.issues.forEach(e=>console.error(e))
 if(report.issues.length)process.exitCode=1
}
mainTest().catch(e=>{console.error('子目录验收未通过',e.message.slice(0,106));process.exitCode=1})
