'use strict'
// 用本机回环驱动真实工具，所有仓库、文件、提交和用户输入都是本轮独占的合成样本。
const assert=require('node:assert/strict')
const path=require('node:path'),fs=require('node:fs'),cp=require('node:child_process')
const {play,output,delay}=require('./read-wire-kit.cjs')
const {root,sha,trialPath,recordTestProgram}=require('./rust-archive-kit.cjs')
const gitExe=process.platform==='win32'?'git.exe':'git'
const fixed={sandbox:'danger-full-access',approvalPolicy:'never',approvalsReviewer:'user'}
function git(d,...args) {
  const cwd=trialPath(d.cwd),home=trialPath(d.home)
  const env={HOME:home,USERPROFILE:home,TEMP:home,TMP:home,APPDATA:home,LOCALAPPDATA:home,
    GIT_CONFIG_NOSYSTEM:'1',GIT_CONFIG_GLOBAL:path.join(home,'empty-gitconfig'),GIT_LITERAL_PATHSPECS:'1',
    GIT_CEILING_DIRECTORIES:d.folder,GIT_TERMINAL_PROMPT:'0',GIT_OPTIONAL_LOCKS:'0',
    GIT_AUTHOR_NAME:'QA',GIT_AUTHOR_EMAIL:'qa@example.invalid',GIT_COMMITTER_NAME:'QA',
    GIT_COMMITTER_EMAIL:'qa@example.invalid'}
  for(const k of ['SystemRoot','WINDIR','SystemDrive','ComSpec','PATHEXT','ProgramFiles','Path'])
    if(process.env[k])env[k]=process.env[k]
  if(args[0]!=='init')assert.ok(fs.lstatSync(path.join(cwd,'.git')).isDirectory(),'不是本次合成仓库')
  const result=cp.spawnSync(gitExe,['--no-pager','-c','core.autocrlf=false','-c','core.fsmonitor=false',
    '-c','commit.gpgSign=false','-c','core.hooksPath='+path.join(home,'hooks'),...args],{
    cwd,env,encoding:'utf8',windowsHide:true,timeout:12000})
  assert.ifError(result.error)
  assert.equal(result.status,0,'合成仓库命令失败：'+args[0]+' '+String(result.stderr).slice(0,145))
  return result.stdout
}
function absolute(d,name){
  const file=path.resolve(d.cwd,name)
  assert.ok(file.startsWith(d.cwd+path.sep)&&!name.split(/[\\/]/).includes('.git'))
  return file
}
function seed(d,name,value) {
  const file=absolute(d,name)
  fs.mkdirSync(path.dirname(file),{recursive:true})
  fs.writeFileSync(file,value,{flag:'wx'})
}
function replace(d,name,before,after){
  const file=absolute(d,name),value=fs.readFileSync(file,'utf8')
  assert.ok(value.includes(before))
  assert.ok(fs.lstatSync(file).isFile()&&!fs.lstatSync(file).isSymbolicLink())
  fs.writeFileSync(file,value.replace(before,after))
}
const read=(d,name)=>fs.readFileSync(absolute(d,name),'utf8')
function repo(d,files){
  git(d,'init','--quiet','--template=')
  for(const [k,v] of Object.entries(files))seed(d,k,v)
  git(d,'add','--',...Object.keys(files))
  git(d,'commit','-q','-m','合成初始状态')
}
function subproject(d,files){
  assert.equal(path.dirname(d.cwd),d.folder,'子目录试验必须在同一私有测试槽内')
  d.owner={...d,cwd:d.folder}
  repo(d.owner,Object.fromEntries(Object.entries(files).map(([name,body])=>[path.basename(d.cwd)+'/'+name,body])))
}
function tree(d){
  const hash={}
  function visit(dir){
    for(const e of fs.readdirSync(dir,{withFileTypes:true})){
      if(e.name==='.git')continue
      const f=path.join(dir,e.name)
      const key=path.relative(d.cwd,f).replaceAll('\\','/')
      if(e.isSymbolicLink()) hash[key]='link:'+sha(fs.readlinkSync(f))
      else if(e.isDirectory())visit(f)
      else if(e.isFile())hash[key]=sha(fs.readFileSync(f))
    }
  }
  visit(trialPath(d.cwd))
  const owner=d.owner||d
  if(d.broken){
    hash['.git/invalid']=sha(fs.readFileSync(path.join(owner.cwd,'.git','HEAD')))
  }else if(fs.existsSync(path.join(owner.cwd,'.git'))){
    const at=d.linked?['-C',d.cwd]:[]
    hash['.git/staged']=sha(git(owner,...at,'ls-files','-s','-z'))
    hash['.git/commit']=sha(d.unborn?git(owner,'for-each-ref','--format=%(objectname)'):git(owner,...at,'rev-parse','HEAD'))
  }
  return hash
}
function toolBinary(d,source=root){
  for(const file of ['engine/bin/codex.exe','engine/codex-path/rg.exe']){
    const dest=path.join(trialPath(d.runtime),file)
    fs.mkdirSync(path.dirname(dest),{recursive:true})
    try{fs.linkSync(path.join(source,file),dest)}
    catch(e){if(e.code!=='EXDEV')throw e;fs.copyFileSync(path.join(source,file),dest,fs.constants.COPYFILE_EXCL)}
    recordTestProgram(dest)
  }
}
const block=(...parts)=>'*** Begin Patch\n'+parts.join('\n')+'\n*** End Patch\n'
const change=(file,old,now)=>'*** Update File: '+file+'\n@@\n-'+old+'\n+'+now
const add=(file,text)=>'*** Add File: '+file+'\n+'+text.replaceAll('\n','\n+')
const exec=(cmd,extras={})=>({name:'exec_command',args:{cmd,login:false,tty:false,yield_time_ms:18000,...extras}})
const code=action=>({exec:'text(await tools.'+action.name+'('+JSON.stringify(action.args)+'))'})
function patch(text,via='direct'){
  if(via==='code')return {exec:'text(await tools.apply_patch('+JSON.stringify(text)+'))'}
  if(via==='shell')return exec("apply_patch <<'PATCH'\n"+text+"PATCH")
  if(via==='nested')return code(patch(text,'shell'))
  return {patch:text}
}
// 每一步显式记录写入前后的文件和暂存区。只给测试进程看摘要，不导出指令、路径或文件正文。
async function exercise({variant='official',source=root,prefs={},prompt,prepare,steps,threadSettings=fixed,
 afterTurn,turnSettings,answer,started,extra=[],config=[],ws=false,inspectFrame}){
  const prev=process.env.CODEX_STUDIO_DESKTOP
  process.env.CODEX_STUDIO_DESKTOP='1'
  let pending,at=0,stamp,out=[],before
  try{
    const result=await play({variant,source,prefs,config,extra,prompt,threadSettings,turnSettings,answer,afterTurn,ws,
      fixtureBudget:Math.max(64,steps.length+12),
      prepare(d){toolBinary(d,source);prepare(d)},
      started(s,b){
        if(threadSettings===fixed){
          assert.equal(s.sandbox.type,'dangerFullAccess')
          assert.equal(s.approvalPolicy,'never')
        }
        if(started)return started(s,b)
      }
    },(frame,n,d)=>{
      if(inspectFrame)inspectFrame(frame,n,d)
      if(pending){
        const ms=performance.now()-stamp
        const text=output(frame),after=tree(d)
        const changed=Array.from(new Set([...Object.keys(before),...Object.keys(after)])).filter(k=>before[k]!==after[k])
        const guard=text.includes('改动保护')
        out.push({step:pending.label,guard,files:changed.length,ms:+ms.toFixed(1)})
        if(pending.assert)pending.assert({d,frame,text,guard,before,after,changed})
      }
      pending=steps[at++]
      if(!pending)return
      if(pending.setup)pending.setup(d)
      before=tree(d)
      stamp=performance.now()
      return typeof pending.tool==='function'?pending.tool(d):pending.tool
    })
    assert.equal(out.length,steps.length)
    return {out,result}
  }finally{if(prev===undefined)delete process.env.CODEX_STUDIO_DESKTOP;else process.env.CODEX_STUDIO_DESKTOP=prev}
}
module.exports={git,read,repo,subproject,tree,absolute,seed,replace,toolBinary,block,change,add,exec,code,patch,exercise,fixed,output,delay}
