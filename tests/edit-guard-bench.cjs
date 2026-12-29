'use strict'
// 同一引擎、同一批合成文件，按交错顺序比较保护开关。ms 从发出工具到下一个回环请求，
// 不含本测试框架另行核对树与暂存区的时间。只观测实际耗时，不用墙钟做通过阈值。
const {repo,replace,read,exercise,block,change,patch,fixed}=require('./edit-guard-kit.cjs')
const assert=require('node:assert/strict')
const variant=process.argv.includes('--custom')?'custom':'official'
const loop=process.argv.includes('--long')?6:2,total=process.argv.includes('--long')?8:4
const box=process.argv.includes('--workspace')?'workspace-write':'danger-full-access'
const settings=box===fixed.sandbox?fixed:{...fixed,sandbox:box}
const extra=variant==='custom'&&box==='workspace-write'?['-c','features.prefer_mxc=true']:[]
const files=Array.from({length:8},(_,i)=>'src/m'+i+'.txt')
const org='// 初始',draft='// 现有编辑'
const line=i=>'version = '+i
const fixture=[org,...Array.from({length:182},(_,i)=>'// 逐行核对样本 第 '+i+' 行'),line(0),''].join('\n')
const median=nums=>{const a=nums.slice().sort((x,y)=>x-y);return +((a[(a.length-1)>>1]+a[a.length>>1])/2).toFixed(1)}
const summarize=arr=>({n:arr.length,med:median(arr),p95:arr.slice().sort((a,b)=>a-b)[Math.ceil(.95*arr.length)-1]})
async function run(enabled,source,inspectFrame){
 const steps=[]
 const data=files.map((k,i)=>i%2?fixture.replace(org,draft):fixture),revisions=files.map(()=>0)
 function edit(label,ids){
    const parts=ids.map(i=>change(files[i],line(revisions[i]),line(++revisions[i])))
    const check=ids.map(i=>data[i].replace(line(0),line(revisions[i])))
    steps.push({label,tool:patch(block(...parts)),assert({d,changed,guard,text}){
      assert.ok(!guard,label+' 合法修改被拒绝：'+text.slice(0,110))
      assert.deepEqual(changed.sort(),ids.map(i=>files[i]).sort(),label+' 写入数不符')
      ids.forEach((i,k)=>assert.equal(read(d,files[i])===check[k],true,'非目标字节被改变'))
    }})
 }
 for(let j=0;j<total;j++){
   steps.push({label:'read',tool:{name:'studio_read',args:{paths:[files[0]+'#L1-L48'],known:[]}},assert({text,changed}){
     assert.equal(changed.length,0)
     assert.ok(text.includes('逐行核对样本'))
   }})
   edit('single',[0])
   edit('preserve',[1])
   edit('batch',[2,3,4,5,6,7])
 }
 const {out}=await exercise({variant,extra,source,inspectFrame,threadSettings:settings,prefs:{studioRevisions:{B27:enabled,B28:enabled}},
   prompt:'实现计数与配套调用。',steps,
   prepare(d){
     repo(d,Object.fromEntries(files.map(f=>[f,fixture])))
     for(const i of [1,3,5,7])replace(d,files[i],org,draft)
   }})
 return out.map(({step,ms})=>[step,ms])
}
async function compare(){
 const records={off:[],on:[]}
 for(let i=0;i<loop;i++){
   for(const enabled of i%2?[true,false]:[false,true]){
     const row=await run(enabled)
     records[enabled?'on':'off'].push(...row)
   }
 }
 const report={variant,box,files:files.length,loop,repetitions:total,actions:records.on.length*2}
 for(const label of ['read','single','preserve','batch']){
   const group=values=>values.filter(([k])=>k===label).map(x=>x[1])
   const off=summarize(group(records.off)),on=summarize(group(records.on))
   report[label]={off,on,delta:+(on.med-off.med).toFixed(1)}
 }
 console.log(JSON.stringify(report))
 return report
}
if(require.main===module)compare().catch(e=>{console.error('改动保护性能对照失败：',e.message.slice(0,225));process.exitCode=1})
module.exports={compare,run}
