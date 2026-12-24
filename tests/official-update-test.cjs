'use strict'
// 只在安装器新建的便携试装目录里回放一次升级、回退和暂停；不操作用户安装目录。
const path=require('node:path'),fs=require('node:fs'),assert=require('node:assert/strict')
const {Worker}=require('node:worker_threads')
const dir=fs.realpathSync.native(process.env.LC_RUN_ROOT)
const marker=JSON.parse(fs.readFileSync(path.join(dir,'.codex-studio-install.json'),'utf8'))
assert.equal(marker.portable,true)
assert.equal(marker.root,dir)
assert.match(path.basename(path.dirname(dir)),/^Studio-试装-[a-f0-9]{12}$/)
assert.equal(path.basename(dir),'Codex Studio')
assert.equal(marker.source,'official-msix-x64')
const script=path.join(dir,'desktop/resources/app/update.cjs')
const u=require(script)
const current=path.join(dir,'app/studio-version.json')
const hold=path.join(dir,'update-hold.json')
const prev=path.join(dir,'previous')
const original=fs.readFileSync(current,'utf8')
const info=JSON.parse(original)
const version=info.version
assert.equal(info.sha256,marker.sourceSha256)
assert.equal(info.source,marker.source)
assert.equal(fs.existsSync(prev),false)
assert.equal(fs.existsSync(hold),false)
assert.ok(u.newer(version,'0.0.0.1'))
function worker(mode){
 return new Promise((resolve,reject)=>{
  let sent=false
  const child=new Worker(script,{workerData:{studioUpdate:true,mode}})
  child.once('message',data=>{
    sent=true
    if(data.ok)resolve(data.result)
    else reject(Error(data.error))
  })
  child.once('error',reject)
  child.once('exit',code=>{if(!sent||code)reject(Error('界面更新验证进程异常'))})
 })
}
async function test(){
 const before=await worker('auto')
 assert.equal(before.version,version)
 assert.equal(before.previous,null)
 fs.writeFileSync(current,JSON.stringify({...info,version:'0.0.0.1'}))
 const changed=await worker('auto')
 assert.equal(changed.version,version)
 assert.equal(changed.previous,'0.0.0.1')
 const next=JSON.parse(fs.readFileSync(current,'utf8'))
 assert.equal(next.sha256,info.sha256)
 assert.equal(next.source,info.source)
 assert.ok(u.verifyApp(path.join(dir,'app')))
 const old=await worker('rollback')
 assert.equal(old.version,'0.0.0.1')
 const pause=await worker('auto')
 assert.equal(pause.version,'0.0.0.1')
 assert.equal(JSON.parse(fs.readFileSync(hold,'utf8')).version,version)
 // 两个目录都是本次同一份官方下载内容，试验只改过版本记录。
 fs.writeFileSync(current,original)
 fs.unlinkSync(hold)
 assert.equal((await worker('verify')).version,version)
 assert.equal(fs.readdirSync(dir).filter(f=>f.startsWith('.studio-')).length,0)
 console.log('官方直链同步验证通过：真实原包、升级候选握手、回退、暂停和固定引擎检查。')
}
test().catch(e=>{console.error('官方直链同步验证失败：',e.message);process.exitCode=1})
