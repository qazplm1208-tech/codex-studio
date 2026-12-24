'use strict'
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const root=path.resolve(process.env.LC_RUN_ROOT||path.resolve(__dirname,'../dist/Codex-0.177.4'))
const lib=path.join(root,'desktop/resources/app/compact')
const {Vault,hash}=require(path.join(lib,'vault.cjs'))
const {Projector}=require(path.join(lib,'project.cjs'))
const {lines,diff,delta}=require(path.join(lib,'delta.cjs'))
const {protect}=require(path.join(lib,'context-input.cjs'))
const tmp=path.join(__dirname,'.tmp')
fs.mkdirSync(tmp,{recursive:true})
const vault=new Vault(fs.mkdtempSync(path.join(tmp,'delta-')))
vault.configure({mode:'hybrid',usageStats:true,midTurn:false,autoUpdate:false,ingressMinTokens:64000})
const open=()=>new Projector(vault,()=>({dir:path.join(lib,'upstream'),version:'1.2.1'}))
let p=open()
const source='4'.repeat(32),thread='checkpointDelta'
const rows=Array.from({length:2000},(_,i)=>'行号 '+(i+1)+'：测试历史增量、文件变化校验和中文标记 🐟')
const before=rows.join('\n')
const after=rows.slice()
after.splice(1560,2)
after.splice(1234,5,...Array.from({length:5},(_,i)=>'替换行 '+i))
after.splice(22,0,'新增甲','新增乙','新增丙')
const fresh=after.join('\n')
const again=fresh.replace('新增甲','新增甲再次调整')
function row(id,text,round,overrides={}){
 return {name:'read_file',read:true,group:1,round,index:round-1,id,source,text,bytes:Buffer.byteLength(text),failed:false,prefix:20000,digest:hash(text),signature:hash(text).slice(0,32),...overrides}
}
const a=row('a',before,1),b=row('b',fresh,2),c=row('c',again,3)
async function send(rows,mark=true){
 if(mark)await p.request({type:'capture',thread,rows:rows.slice(-1)})
 return p.request({type:'project',wire:2,thread,turn:'test',group:1,round:rows.length,total:300000,model:'gpt-6.3-astra',window:900000,rows})
}
function restore(a,b,ops){
 let i=0,rebuild=[]
 for(const h of ops){
  rebuild.push(...a.slice(i,h.before),...b.slice(h.after,h.after+h.add))
  i=h.before+h.drop
 }
 return [...rebuild,...a.slice(i)].join('')
}
async function run(){
 assert.equal(restore(lines(before),lines(fresh),diff(lines(before),lines(fresh))),fresh)
 let seed=73559
 function pick(n){seed=(214013*seed+2531011)>>>0;return seed%n}
 for(let j=0;j<350;j++){
    const a=Array.from({length:pick(90)},()=>['\n','重复\n','\r\n','猫🐟\n','A\n'][pick(5)])
    const b=[...a]
    for(let m=0;m<15;m++){const n=pick(b.length+1);b.splice(n,pick(3),...Array.from({length:pick(3)},()=>['\n','改\n','变\r\n'][pick(3)]))}
    assert.equal(restore(a,b,diff(a,b)),b.join(''))
 }
 assert.equal(diff(Array(500).fill('甲\n'),Array(500).fill('乙\n')),null)
 const doc=x=>({...x,raw:x.text,key:'g'+hash(x.id).slice(0,20),captured:true})
 for(const v of [{source:'0'.repeat(32)},{protected:true},{captured:false},{name:'write_file'},{id:'a'},{raw:'截断内容'}])assert.equal(delta({...doc(b),...v},doc(a)),null)
 assert.ok(protect({...b,text:'Process exited with code 1\n'+fresh}))
 assert.equal((await send([a])).edits.length,0)
 const two=await send([a,b])
 const change=two.edits.find(e=>e.id==='b')
 assert.ok(change&&change.text.includes('[shadow:delta:'))
 assert.ok(change.text.includes('新增 3 行，删除 2 行，替换 5 行'))
 for(const word of ['新增甲','新增乙','新增丙','替换行 0','替换行 4'])assert.ok(change.text.includes(word))
 assert.equal(two.edits.some(v=>v.id==='a'),false)
 const three=await send([a,b,c])
 assert.equal(three.edits.find(e=>e.id==='b').text,change.text)
 assert.ok(three.edits.find(e=>e.id==='c').text.includes('新增甲再次调整'))
 for(const z of [a,b,c]){
   const v=vault.lookup(thread,z.id,z.digest)
   assert.equal(v.raw,z.text)
   assert.ok(vault.read(thread,{target:v.ref,offset:1,limit:1}).text.includes('行号 1'))
 }
 p.close();p=open()
 const replay=await send([a,b,c],false)
 assert.deepEqual(replay.edits,three.edits)
 console.log('行级增量通过：2,000 行，新增 3、删除 2、替换 5，前后均可回读。字节数',b.bytes,'→',Buffer.byteLength(change.text),'；350 个随机往返通过。')
}
run().catch(e=>{console.error('增量验证未通过：',e.message.slice(0,125),e.stack.split('\n')[1]);process.exitCode=1}).finally(()=>{p.close();vault.close()})
