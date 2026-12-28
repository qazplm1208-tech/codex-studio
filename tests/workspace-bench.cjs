'use strict'
// 同一台电脑、相同的合成文件、每次 14 行。测量本地伪服务发出工具调用到收到下一次请求。
// 不计算模型推理和外网时间。终端组的权限往返由隔离测试客户端应答，不包含人工等待。
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const {play,output}=require('./read-wire-kit.cjs')
const {root,recordTestProgram}=require('./rust-archive-kit.cjs')
const old=process.env.STUDIO_C8_ROOT,shell=process.env.STUDIO_QA_PWSH
assert.ok(old&&path.isAbsolute(old)&&fs.existsSync(path.join(old,'live-compact.json')),'缺少独立 c8 载荷 STUDIO_C8_ROOT')
assert.ok(shell&&path.isAbsolute(shell)&&path.basename(shell).toLowerCase()==='pwsh.exe'&&fs.lstatSync(shell).isFile(),'请用 STUDIO_QA_PWSH 指定当前 PowerShell 7 程序')
const data=Array.from({length:400},(_,i)=>'SAMPLE_'+String(i+1).padStart(3,'0')+' text label for the same offline fixture.')
const runs=process.argv.includes('--short')?1:3
const iterations=process.argv.includes('--short')?5:9
const bytes=v=>Buffer.byteLength(JSON.stringify(v))
const manifest=path.join(root,'desktop/resources/app/package.json')
const current=fs.existsSync(manifest)&&/^0\.177\.4-(c[1-9]\d*)$/.exec(require(manifest).version)?.[1]||'current'
const byName={c8:[],[current]:[]}
async function test(native){
 const tag=native?current:'c8',round={ms:[],added:[],startBytes:0,grants:0}
 let start=0,prior=[],approved='',offset
 await play({variant:'official',source:native?root:old,
   prepare:({cwd,runtime})=>{
     fs.writeFileSync(path.join(cwd,'demo.txt'),data.join('\n'),{flag:'wx'})
     const cli=path.join(runtime,'engine/bin/codex.exe'),src=path.join(native?root:old,'engine/bin/codex.exe')
     try{fs.linkSync(src,cli)}catch(e){if(e.code!=='EXDEV')throw e;fs.copyFileSync(src,cli,fs.constants.COPYFILE_EXCL)}
     recordTestProgram(cli)
   },
   answer(q,b,d){
     // 仅允许本测试在私有工作区读取固定的 demo.txt。其他任何命令都按默认行为拒绝。
     if(!native&&approved&&q.method==='item/commandExecution/requestApproval'&&q.params.threadId===d.thread&&
        q.params.cwd===d.cwd&&q.params.command===approved){
        approved=''
        round.grants++
        return b.answer(q.id,{decision:'accept'})
     }
     return false
   }
 },(p,n)=>{
    const end=performance.now()
    assert.deepEqual(p.input.slice(0,prior.length),prior,'读文件不应改写已发前缀')
    if(n>1){
       const got=output(p).match(/SAMPLE_\d+ text label for the same offline fixture\./g)||[]
       assert.equal(got.length,14,tag+' 没有返回完整 14 行：'+output(p).split('Output:').at(-1).replace(/[^\n]*(?:Administrator|Users)[^\n]*/g,'[本机路径]').slice(0,140))
       assert.deepEqual(got,data.slice(offset,offset+14))
       round.ms.push(Math.round((end-start)*10)/10)
       round.added.push(bytes(p.input.slice(prior.length)))
    }else{
       round.startBytes=bytes([p.tools,p.input])
       assert.equal(JSON.stringify([p.tools,p.input]).includes('studio_read'),native)
    }
    if(n>iterations)return null
    prior=p.input
    offset=20*n
    const command="Get-Content -LiteralPath 'demo.txt' | Select-Object -Skip "+offset+' -First 14'
    approved=JSON.stringify(shell)+' -NoProfile -Command "'+command+'"'
    start=performance.now()
    return native?{name:'studio_read',args:{paths:['demo.txt#L'+(offset+1)+'-L'+(offset+14)]}}:
       {name:'exec_command',args:{cmd:command,login:false}}
 })
 byName[tag].push(round)
}
function quantile(items,q){
 const sorted=items.slice().sort((a,b)=>a-b)
 return sorted[Math.ceil(q*sorted.length)-1]
}
async function main(){
 for(let i=0;i<runs;i++){
    await test(i%2===1)
    await test(i%2===0)
 }
 const summary={}
 for(const [key,trials] of Object.entries(byName)){
    const samples=trials.flatMap(r=>r.ms.slice(1))
    const median=arr=>quantile(arr,0.5)
    summary[key]={count:samples.length,firstMs:median(trials.map(r=>r.ms[0])),p50:median(samples),p95:quantile(samples,0.95),
        firstBytes:median(trials.map(r=>r.startBytes)),added:median(trials.flatMap(r=>r.added)),turnBytes:median(trials.map(r=>r.startBytes+r.added.reduce((a,b)=>a+b,0)))}
 }
 console.log(JSON.stringify({summary,byName}))
}
main().catch(e=>{console.error('读取用时对照未通过：',e.message.slice(0,110),e.stack.split('\n').filter(s=>s.includes('workspace-bench')).join('\n').slice(0,200));process.exitCode=1})
