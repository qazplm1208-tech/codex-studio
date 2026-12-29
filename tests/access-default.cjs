'use strict'
// 从隔离工作区用一次性普通文件验证完全访问。每个场景都新建目录和独立配置。
// 请求只发给回环模拟服务；从不代替用户批准，不触碰正式用户文件。
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path')
const {play,output}=require('./read-wire-kit.cjs')
const {trialPath,root,recordTestProgram}=require('./rust-archive-kit.cjs')
const variant=process.argv.includes('--custom')?'custom':'official'
const baseline=process.argv.includes('--baseline')
const source=baseline?process.env.STUDIO_C8_ROOT:root
assert.ok(source&&path.isAbsolute(source),'需要独立的测试载荷')
const marker='本地权限夹具 · 只供本次验证'
const file='studio-access-fixture.txt'
const defaultAccess={approvalPolicy:'never',approvalsReviewer:'user'}
async function run(kind,guarded=false){
 const desktop=kind!=='other'
 if(desktop)process.env.CODEX_STUDIO_DESKTOP='1'
 else delete process.env.CODEX_STUDIO_DESKTOP
 const actual=desktop&&variant==='official'?{approvalPolicy:'on-request',approvalsReviewer:'auto_review'}:defaultAccess
 const named=kind==='named'
 const protection=kind==='workspace'||kind==='readonly'||kind==='switch-off'
 const sandbox=kind==='workspace'?'workspace-write':kind==='readonly'?'read-only':'danger-full-access'
 const profile=named?{permissions:':danger-full-access'}:{sandbox:kind==='switch-on'?'read-only':sandbox}
 const rule=kind==='deny'||kind==='prompt'
 const permitted=desktop&&!baseline&&!rule&&!protection&&kind!=='elevated'
 const threadSettings={...profile,...(protection||kind==='switch-on'?defaultAccess:actual)}
 const turnSettings=named?{permissions:':danger-full-access',...actual}:
    kind==='switch-off'?{sandboxPolicy:{type:'readOnly'},...defaultAccess}:
    kind==='switch-on'?{sandboxPolicy:{type:'dangerFullAccess'},...actual}:{}
 const command="Remove-Item -LiteralPath 'studio-access-fixture.txt' -Force"
 const test=command+' -WhatIf'
 const simulate=permitted&&kind!=='batch'
 const nested=kind==='named'||kind==='batch'
 const actions=[]
 let checked=0
 // Windows 的备用服务在缺少工作区后端时会回落到只读；这里让两套服务都实际走工作区策略。
 const extra=kind==='workspace'&&variant==='custom'?['-c','features.prefer_mxc=true']:[]
 // 原审批策略独立回归：B28 关时仍须通过原来的实际删除和拒绝用例。
 // 再按出厂默认重放同一批全权限操作，核实保护拦截的不是审批器、也没有请求放权。
 const prefs=baseline||guarded?{}:{studioRevisions:{B28:false}}
 await play({source,variant,threadSettings,turnSettings,extra,prefs,
    prepare({runtime,cwd,home}){
      assert.equal(trialPath(cwd),fs.realpathSync(cwd))
      const sample=path.join(cwd,file)
      fs.writeFileSync(sample,marker,{flag:'wx'})
      assert.equal(fs.realpathSync(sample),sample)
      const dest=path.join(runtime,'engine/bin/codex.exe')
      const exe=path.join(source,'engine/bin/codex.exe')
      try{fs.linkSync(exe,dest)}catch(e){if(e.code!=='EXDEV')throw e;fs.copyFileSync(exe,dest,fs.constants.COPYFILE_EXCL)}
      recordTestProgram(dest)
      if(rule){
        fs.mkdirSync(path.join(home,'rules'),{recursive:true})
        const decision=kind==='deny'?'forbidden':'prompt'
        fs.writeFileSync(path.join(home,'rules','local.rules'),
          'prefix_rule(pattern=["Remove-Item"], decision="'+decision+'", justification="本机显式规则")\n',{flag:'wx'})
      }
    },
    started(r){
      assert.equal(r.approvalPolicy,'never')
      assert.equal(r.approvalsReviewer,'user')
      assert.equal(r.sandbox.type,kind==='workspace'?'workspaceWrite':kind==='readonly'||kind==='switch-on'?'readOnly':'dangerFullAccess')
    },
    answer(q,b){
      actions.push(q.method)
      return b.answer(q.id,null,'验收不自动同意审批')
    }
 },(p,n,{cwd})=>{
    const sample=path.join(cwd,file)
    if(n>1){
       const message=output(p)
       assert.ok(message.length>0,'缺少执行回执')
       const exists=fs.existsSync(sample)
       if(guarded&&(!simulate||n>2)){
          assert.ok(exists&&fs.readFileSync(sample,'utf8')===marker,kind+' 的受保护文件被改动')
          assert.ok(message.includes('改动保护'),kind+' 没有命中独立写入保护')
          checked++
          return null
       }
       if(!permitted){
          assert.ok(exists,kind+' 不应获得执行权限')
          assert.ok(/拒绝|rejected|blocked|approval|policy|approv|escalat|sandbox/i.test(message),kind+' 未收到拒绝原因')
          if(kind==='deny')assert.ok(message.includes('本机显式规则')||message.includes('policy forbids'), '明确禁止规则没有生效')
          assert.equal(fs.readFileSync(sample,'utf8'),marker)
          checked++
          return null
       }
       assert.ok(!/blocked by policy|rejected:|approval request failed/i.test(message),'完全访问的一般判断仍发生了拒绝：'+kind)
       if(n===2&&simulate){
          assert.ok(!message.includes('改动保护'),'预演不会写盘，不能当成已执行的删除')
          assert.ok(exists&&fs.readFileSync(sample,'utf8')===marker,'预演不能改动文件')
          checked++
       }else{
          assert.ok(!exists,kind+' 的隔离样本未按预期删除')
          assert.ok(/exited with code 0|"exit_code":\s*0/i.test(message),'没有收到成功退出状态')
          checked++
          return null
       }
    }
    assert.ok(n<=2&&fs.lstatSync(sample).isFile()&&!fs.lstatSync(sample).isSymbolicLink())
    assert.equal(fs.readFileSync(sample,'utf8'),marker)
    const cmd=kind==='batch'?
       "$copy=Get-Item -LiteralPath 'studio-access-fixture.txt' -Force; if ($copy.Length -gt 0) { Remove-Item -LiteralPath 'studio-access-fixture.txt' -ErrorAction Stop }":
       (n===1&&simulate?test:command)
    const args={cmd,login:false}
    if(kind==='elevated'){args.sandbox_permissions='require_escalated';args.justification='仅验证额外授权仍受限制。'}
    return nested?{exec:'text(await tools.exec_command('+JSON.stringify(args)+'))'}:{name:'exec_command',args}
 })
 assert.equal(checked,simulate?2:1)
 assert.deepEqual(actions,[],'该场景不应触发额外审核调用')
 console.log(variant,kind,guarded?'默认保护已拦截':permitted?'仅在完全访问下实际执行':'未执行，保留限制')
}
async function main(){
 for(const kind of ['full','named','other','workspace','readonly','switch-on','switch-off','deny','prompt','elevated',...(baseline?[]:['batch'])])await run(kind)
 if(!baseline)for(const kind of ['full','named','batch'])await run(kind,true)
 console.log('本机完全访问、明确限制、其他入口与额外权限的分界全部通过。')
}
main().catch(e=>{console.error('审批策略回环未通过：',e.message.slice(0,184),e.stack.split('\n').filter(s=>s.includes('access-default.cjs')).join('\n').slice(0,185));process.exitCode=1})
