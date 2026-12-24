'use strict'
const assert=require('node:assert/strict'),path=require('node:path'),fs=require('node:fs'),crypto=require('node:crypto')
const base=process.env.STUDIO_TEST_PACKAGE||path.resolve(__dirname,'..')
const app=path.join(base,'desktop/resources/app'),release=require(path.join(app,'studio-release.cjs'))
const local=path.join(__dirname,'.tmp')
fs.mkdirSync(local,{recursive:true})
const env=fs.mkdtempSync(path.join(local,'updates-'))
const data=Buffer.from('不执行的本机更新校验材料。')
const version=release.CURRENT.replace(/-c(\d+)$/,(_,n)=>'-c'+(Number(n)+1))
const tag='v'+version,name='Codex-Studio-Setup-'+version+'-x64.exe'
const url=release.HOME+'/download/'+tag+'/'+name
const record={tag_name:tag,draft:false,prerelease:false,html_url:release.HOME+'/tag/'+tag,
 assets:[{name,state:'uploaded',size:data.length,digest:'sha256:'+crypto.createHash('sha256').update(data).digest('hex'),browser_download_url:url}]}
const meta=()=>new Response(JSON.stringify(record))
fs.writeFileSync(path.join(env,'live-compact.json'),'{"checkStudioUpdates":true}')
let requests=0,found=0,retried,launched=0
const no=()=>{throw Error('不应调用这个交互')}
async function run(){
 const done=await release.run({root:env,store:env,
  fetcher:async u=>{assert.equal(u,release.API);if(++requests===1)throw Error('模拟断线');return requests===2?new Response('',{status:502}):meta()},
  sleep:async()=>{},background:promise=>{retried=promise},
  notifyLater:async info=>{assert.equal(info.version,version);found++},ask:no,start:no,progress:no})
 assert.equal(done,false);await retried
 assert.equal(found,1);assert.equal(requests,3)
 const good=release.lastStatus(env)
 assert.equal(good.result,'available');assert.ok(good.lastSuccess&&good.attempt===3)
 await release.refresh({store:env,fetcher:async()=>new Response('not-json')})
 const miss=release.lastStatus(env)
 assert.equal(miss.lastSuccess,good.lastSuccess);assert.equal(miss.result,'metadata')
 const control=new AbortController(),seen=[]
 let downloads=0
 async function change(){
   return release.run({root:env,store:env,
    fetcher:async (link,opts)=>{
      assert.equal(opts.credentials,'omit')
      if(link===release.API)return meta()
      assert.equal(link,url);downloads++;return new Response(data)
    },
    ask:async()=> 'install',
    progress:async()=>({signal:control.signal,finish(){},update(){}}),
    start:async f=>{assert.deepEqual(fs.readFileSync(f),data);seen.push(f);launched++},failed:no})
 }
 assert.ok(await change());assert.ok(await change())
 assert.equal(downloads,1);assert.equal(launched,2);assert.equal(seen[0],seen[1])
 fs.writeFileSync(seen[0],Buffer.alloc(data.length,0))
 assert.ok(await change());assert.equal(downloads,2);assert.notEqual(seen[2],seen[0])
 const status=require(path.join(app,'studio/operations.cjs')).current({root:env,store:env,version:release.CURRENT})
 assert.ok(status.lastSuccess&&status.latest===version&&status.newer)
 console.log('更新重试和复用通过：启动不等后台重连，保留上次成功时间，仅复用长度和 SHA-256 都一致的文件。')
}
run().catch(e=>{console.error('更新状态验证未通过：',e.message.slice(0,160),e.stack.split('\n').find(s=>s.includes('release-reuse')));process.exitCode=1})
