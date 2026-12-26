'use strict'
// 通过真实应用服务触发工具。不直接调用内部实现；所有文件、路径、工具和请求均为隔离样本。
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const {play,output}=require('./read-wire-kit.cjs')
const variant=process.argv.includes('--custom')?'custom':'official'
const code=process.argv.includes('--code'),name='studio_read'
const read=args=>code?{exec:'text(await tools.studio_read('+JSON.stringify(args)+'))'}:{name,args}
const extract=p=>output(p).replace(/^Script completed\r?\nWall time [0-9.]+ seconds\r?\nOutput:\r?\n\s*/,'').trimEnd()
const lines=Array.from({length:80},(_,i)=>'工作区模拟_'+(i+1)+'：'+([6,7,10,57].includes(i)?'find_me':'plain')+' ☃️')
const doc='src/示例 1.rs',script='src/read.ts'
const long='猫🐈XYZ'.repeat(2810)+'尾部命中'
const out=Symbol('结果')
function setup(data){
 const {cwd,folder}=data
 fs.mkdirSync(path.join(cwd,'src'))
 fs.writeFileSync(path.join(cwd,doc),'\uFEFF'+lines.join('\r\n'))
 fs.writeFileSync(path.join(cwd,script),['// 合成用例','export async function start(){','  return true','}','const add = (a,b) => a+b','export interface Page {}'].join('\n'))
 fs.writeFileSync(path.join(cwd,'long.txt'),long)
 fs.writeFileSync(path.join(cwd,'binary.dat'),Buffer.from([65,66,0,68]))
 fs.writeFileSync(path.join(cwd,'empty.md'),'')
 fs.writeFileSync(path.join(cwd,'invalid.dat'),Buffer.from([255,254,90]))
 fs.writeFileSync(path.join(cwd,'big.txt'),'')
 fs.truncateSync(path.join(cwd,'big.txt'),2*1024*1024+1)
 fs.writeFileSync(path.join(cwd,'.env.local'),'ISOLATED_DENIED')
 fs.mkdirSync(path.join(folder,'sibling'))
 fs.writeFileSync(path.join(folder,'sibling','plain.txt'),'ISOLATED_DENIED')
 // 链接只指向本测试的同级私有目录，不涉及用户目录。
 const link=path.join(cwd,'junction')
 fs.symlinkSync(path.join(folder,'sibling'),link,'junction')
 data[out]=link
}
function summary(data){
 const dir=path.join(data.folder,'live-compact/usage-v1')
 const raw=fs.readdirSync(dir).filter(x=>x.endsWith('.jsonl')).map(x=>fs.readFileSync(path.join(dir,x),'utf8')).join('\n')
 for(const forbidden of [doc,'ISOLATED_DENIED','工作区模拟','find_me','尾部命中',data.cwd])assert.equal(raw.includes(forbidden),false,'匿名计量泄漏正文或路径')
 const rows=raw.trim().split(/\r?\n/).filter(Boolean).map(JSON.parse)
 assert.equal(rows.length,data.received)
 assert.ok(rows.every(x=>x.build==='0.177.4-c10'))
 const fresh=rows.filter(x=>x.cache?.fresh)
 assert.ok(fresh.length>=3)
 for(const r of fresh){
    const f=r.cache.fresh
    assert.equal(Object.values(f.parts).reduce((sum,x)=>sum+x,0),f.bytes)
    assert.ok(f.bytes<30000,'重复计入了历史')
 }
 if(!code)assert.ok(fresh.some(r=>r.cache.fresh.tools?.workspace?.results===1))
 return fresh.length
}
async function run(){
 const batch={paths:[doc+'#L4-L10','src\\示例 1.rs#L8-L14',doc+'#L43',script+'#L1-L2']}
 const match={paths:[doc],query:'find_me',context:2}
 let known,rev,next,pages=0,combined='',phase=0,link,first,seen
 const columns=[]
 const result=await play({variant,prepare(d){setup(d);link=d[out]}},(p,n,d)=>{
   const text=extract(p)
   if(n===1){
      const initial=JSON.stringify([p.tools,p.input])
      assert.ok(initial.includes(name),'实际首次请求未宣告工作区阅读工具')
      assert.ok(initial.includes('只读工作区 UTF-8 文件'),'缺少阅读说明')
      first=Buffer.byteLength(initial)
      seen=performance.now()
      return read(batch)
   }
   assert.ok(!text.includes('ISOLATED_DENIED'),'不应读取工作区外的文件')
   switch(phase++){
    case 0:
     assert.ok(text.startsWith(doc+' @'),text.slice(0,115))
     assert.ok(text.includes('4|'+lines[3])&&text.includes('14|'+lines[13])&&text.includes('43|'+lines[42]))
     assert.ok(!text.includes('3|'+lines[2])&&!text.includes('15|'+lines[14]))
     assert.equal(text.split('8|'+lines[7]).length,2,'重复区间未合并')
     assert.ok(text.includes(script+' @')&&text.includes('2|export async function start(){'))
     known=[...text.matchAll(/ @([a-f0-9]{16})/g)].map(m=>m[1]);assert.equal(known.length,2)
     return read({...batch,known})
    case 1:
     assert.equal((text.match(/本页未变/g)||[]).length,2)
     assert.ok(!text.includes('工作区模拟'))
     fs.writeFileSync(path.join(d.cwd,doc),lines.join('\n').replace('工作区模拟_8','工作区修订_8'))
     return read({...batch,known})
    case 2:
     assert.equal((text.match(/本页未变/g)||[]).length,1)
     assert.ok(text.includes('工作区修订_8'))
     return read({...match,known})
    case 3:
     assert.deepEqual([...text.matchAll(/^(\d+)\|/gm)].map(r=>+r[1]),[5,6,7,8,9,10,11,12,13,56,57,58,59,60])
     assert.ok(text.includes('命中4行'))
     return read({paths:[script],outline:true})
    case 4:
     assert.ok(text.includes('声明候选3行')&&!text.includes('return true'))
     return read({paths:['long.txt']})
    case 5:{
     const m=/\n1(?::(\d+))?\|([^\n]+)/u.exec(text)
     assert.ok(m,text.slice(0,140))
     assert.equal(+(m[1]||1),Array.from(combined).length+1)
     columns.push(+(m[1]||1));combined+=m[2]
     const after=/续读 cursor=(\S+)/.exec(text)?.[1]
     assert.ok(++pages<=5)
     if(after){next=after;phase--;return read({paths:['long.txt'],cursor:next})}
     assert.ok(next)
     assert.equal(combined,long)
     return read({paths:['long.txt'],query:'尾部命中'})
    }
    case 6:
     assert.ok(text.includes('尾部命中')&&text.length<600)
     fs.appendFileSync(path.join(d.cwd,'long.txt'),'.')
     return read({paths:['long.txt'],cursor:next})
    case 7:
     assert.ok(text.includes('已变化'))
     return read({paths:['binary.dat','invalid.dat','big.txt','empty.md','src','missing','junction/plain.txt']})
    case 8:
     assert.ok(text.includes('0行')&&text.includes('二进制')&&text.includes('不是 UTF-8')&&text.includes('2 MiB'))
     assert.ok(text.includes('junction/plain.txt · 未读'),text.slice(-160))
     return read({paths:['../sibling/plain.txt']})
    case 9:
     assert.ok(text.includes('相对文件路径'))
     return read({paths:['.env.local']})
    case 10:
     assert.ok(text.includes('相对文件路径'))
     return read({paths:['src/foo.rs#L9-L4']})
    case 11:
     assert.ok(text.includes('起点不能晚于终点'))
     return read({paths:[doc+'#L1'],query:'没有这样的命中'})
    case 12:
     assert.ok(text.includes('命中0行')&&!text.includes('工作区模拟'))
     rev=performance.now()-seen
     return null
    default:throw Error('收到未预期的追加调用')
   }
 }).finally(()=>{
     if(link&&fs.lstatSync(link).isSymbolicLink())fs.unlinkSync(link)
 })
 assert.equal(phase,13)
 assert.ok(!fs.existsSync(path.join(result.folder,'live-compact','history.sqlite')),'定向阅读不应单独唤醒归档进程')
 const sampled=summary(result)
 console.log('工作区阅读通过',JSON.stringify({variant,code,requests:result.received,sampled,first,columns,elapsedMs:Math.round(rev)}))
}
async function controls(){
 const schema={type:'function',name,description:'外部同名工具应该优先',inputSchema:{type:'object',properties:{},additionalProperties:false},deferLoading:false}
 let count=0
 await play({variant,dynamicTools:[schema],answer(q,b){
    if(q.params?.tool!==name)return false
    count++
    return b.answer(q.id,{success:true,contentItems:[{type:'inputText',text:'EXTERNAL_COMES_FIRST'}]})
 }},(p,n)=>{
    if(n===1){
       assert.ok(JSON.stringify([p.input,p.tools]).includes(schema.description))
       return {name}
    }
    assert.ok(output(p).includes('EXTERNAL_COMES_FIRST'))
 })
 assert.equal(count,1)
 await play({variant,prefs:{workspaceRead:false}},(p,n)=>{
   assert.equal(n,1)
   const initial=JSON.stringify([p.input,p.tools])
   assert.ok(!initial.includes(name)&&initial.includes('live_compact_context'))
 })
}
run().then(()=>code?null:controls()).catch(e=>{console.error('文件阅读回环失败：',e.message.slice(0,270),e.stack.split('\n').filter(s=>s.includes('read.cjs')).join('\n').slice(0,230));process.exitCode=1})
