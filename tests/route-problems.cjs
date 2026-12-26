'use strict'
// 仅校验离线题面和答案，不连接模型。用不同算法检查背包、路径、分组与同步更新。
const path=require('node:path'),cp=require('node:child_process'),assert=require('node:assert/strict')
const {root,makeTrial}=require('./rust-archive-kit.cjs')
const work=makeTrial('problems')
const exe=path.join(root,'engine/bin/codex-studio-native.exe')
function run(data){
 const env={SystemRoot:process.env.SystemRoot,WINDIR:process.env.SystemRoot,TEMP:work,TMP:work,CODEX_HOME:work,CODEX_SQLITE_HOME:work,USERPROFILE:work,HOME:work,LOCALAPPDATA:work}
 const t=cp.spawnSync(exe,['studio-quality-check'],{cwd:work,input:JSON.stringify(data),encoding:'utf8',windowsHide:true,timeout:10000,env})
 if(t.status!==0)throw Error('无法调用离线出题器')
 return JSON.parse(t.stdout)
}
function verify(q){
 const lines=q.questions.split('\n'),first=lines[1]
 let [a,b]=first.match(/x=(\d+), y=(\d+)/).slice(1).map(Number)
 const vs=JSON.parse(first.match(/∈ (\[.+?\])/)[1])
 for(const x of vs){
   const old=a
   if((old+x)%3===0){a=(b+x*2)%43;b=(old+b+5)%47}
   else{a=(2*old+x)%43;b=(old+2*b+x)%47}
 }
 const pairs=JSON.parse(lines[2].match(/给出：(.+?)。/)[1])
 const n=+lines[2].match(/不超过 (\d+)/)[1]
 let table=Array(n+1).fill(-1e6);table[0]=0
 let before=table.slice()
 for(const [w,v] of pairs){
   const next=table.slice()
   for(let i=w;i<=n;i++)next[i]=Math.max(table[i],before[i-w]+v)
   before=table;table=next
 }
 const max=Math.max(...table),min=table.indexOf(max)
 const grid=JSON.parse(lines[3].match(/给出：(.+?)。/)[1])
 const totals=[]
 function visit(r,c,sum,last){
    if(r>=grid.length||c>=grid[r].length)return
    sum+=grid[r][c]
    if(r===grid.length-1&&c===grid[r].length-1){totals.push(sum);return}
    visit(r+1,c,sum+(last==='h'?2:0),'v');visit(r,c+1,sum+(last==='v'?2:0),'h')
 }
 visit(0,0,0)
 const shortest=Math.min(...totals),count=totals.filter(x=>x===shortest).length
 const voters=JSON.parse(lines[4].match(/：(.+?)。/)[1])
 const ranking=[1,2,3,4].map(k=>[k,voters.filter(x=>x[0]===k).reduce((s,x)=>Math.min(35,Math.max(0,s+x[1])),0)]).sort((a,b)=>b[1]-a[1]||a[0]-b[0])
 assert.deepEqual([a,b,max,min,shortest,count,...ranking[0]],q.answers)
}
for(const seed of [0,1,2,102777,123456789,4294967295,...Array.from({length:26},(_,i)=>83911*i+6421)])verify(run({mode:'exercise',seed}))
const check={mode:'run',seed:1,model:'gpt-6.3-astra',effort:'low'}
assert.equal(run(check).reason,'consent')
assert.equal(run({...check,model:'unknown'}).reason,'model')
assert.equal(run({...check,text:'不要发送任意内容'}).reason,'input')
assert.equal(run({...check,seed:-1}).reason,'input')
console.log('合成抽测离线验证通过：32 份题面、256 个结果由独立算法复核，拒绝自由提示、未知模型和未确认的付费请求。')
