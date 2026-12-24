'use strict'
// 所有网络响应和启动动作均在本地替代，不向 GitHub 发请求，也不执行下载的数据。
const fs=require('node:fs'),os=require('node:os'),path=require('node:path'),assert=require('node:assert/strict'),crypto=require('node:crypto')
const rootPath=process.env.STUDIO_TEST_PACKAGE||path.resolve(__dirname,'..')
const r=require(path.join(rootPath,'desktop/resources/app/studio-release.cjs'))
const {CURRENT,API,HOME}=r
const folder=fs.mkdtempSync(path.join(os.tmpdir(),'codex-release-'))
const settings=path.join(folder,'live-compact.json')
fs.writeFileSync(settings,JSON.stringify({checkStudioUpdates:true}))
const fixture=Buffer.from('这是本机模拟发布测试使用的无害文本，不是可执行程序。')
const hash=crypto.createHash('sha256').update(fixture).digest('hex')
const version=CURRENT.replace(/-c(\d+)$/,(_,n)=>'-c'+(Number(n)+1))
const tag='v'+version
const filename='Codex-Studio-Setup-'+version+'-x64.exe'
const url=HOME+'/download/'+tag+'/'+filename
const record={name:filename,state:'uploaded',digest:'sha256:'+hash,size:fixture.length,browser_download_url:url}
const release={tag_name:tag,html_url:HOME+'/tag/'+tag,prerelease:false,draft:false,assets:[record]}
const binary=b=>new Response(b,{status:200,headers:{'Content-Length':String(b.length)}})
const redirect=url=>new Response(null,{status:302,headers:{Location:url}})
const metadata=()=>new Response(JSON.stringify(release),{status:200})
async function test(opts={}){
 const controller=new AbortController()
 const stats={requests:[],prompts:0,launches:0,failures:0,ticks:0,links:0}
 const store=fs.mkdtempSync(path.join(folder,'test-'))
 const answer=await r.run({
    root:folder,store,timeout:opts.timeout||2200,
    fetcher:async(link,o)=>{
       stats.requests.push(link)
       assert.equal(o.credentials,'omit')
       assert.equal(o.redirect,'manual')
       if(link===API)return opts.meta?opts.meta(o):metadata()
       if(link===url){
         assert.equal(stats.prompts,1)
         if(opts.reply)return opts.reply(controller)
         return redirect('https://release-assets.githubusercontent.com/asset/test')
       }
       if(link==='https://release-assets.githubusercontent.com/asset/test')return binary(fixture)
       throw Error('请求了未授权的下载地址')
    },
    ask:async info=>{stats.prompts++;assert.equal(info.version,version);return opts.action||'install'},
    progress:async()=>({signal:controller.signal,finish(){},update(got,total){if(got===total)stats.ticks++}}),
    start:async(file,root)=>{
       stats.launches++;assert.equal(root,folder);assert.equal(path.basename(file),filename)
       assert.ok(fs.readFileSync(file).equals(fixture))
    },
    openPage:async link=>{assert.equal(link,release.html_url);stats.links++},
    failed:async()=>{stats.failures++;return false}
 })
 const generated=fs.readdirSync(store,{recursive:true}).filter(n=>/\.(?:exe|part)$/.test(n))
 if(!answer)assert.deepEqual(generated,[])
 else{
   assert.equal(generated.length,1)
   const tmp=path.resolve(store,generated[0])
   assert.ok(tmp.startsWith(store+path.sep)&&path.basename(tmp)===filename&&fs.readFileSync(tmp).equals(fixture))
   fs.unlinkSync(tmp);fs.rmdirSync(path.dirname(tmp))
 }
 const empty=path.join(store,'studio-updates')
 if(fs.existsSync(empty))fs.rmdirSync(empty)
 const state=path.join(store,r.STATUS)
 if(fs.existsSync(state))fs.unlinkSync(state)
 fs.rmdirSync(store)
 return {...stats,answer}
}
async function main(){
 assert.match(CURRENT,/^0\.177\.4-c[1-9]\d{0,4}$/)
 assert.equal(CURRENT,require('../desktop/resources/app/package.json').version)
 assert.equal(CURRENT,require(path.join(rootPath,'desktop/resources/app/package.json')).version)
 assert.ok(r.newer('0.177.4-c10','0.177.4-c9')&&!r.newer(CURRENT)&&!r.newer('0.177.3-c57'))
 assert.ok(!r.newer('0.177.5-beta')&&!r.newer('0.177.4-c02')&&r.newer('0.178.0'))
 assert.ok(r.candidate(release))
 for(const override of [{draft:true},{prerelease:true},{tag_name:'v'+CURRENT},{tag_name:'v0.177.4-c2/../../x'},{html_url:'https://example.invalid/'},{assets:[]},{assets:[record,record]}]){
   assert.equal(r.candidate({...release,...override}),null)
 }
 for(const override of [{digest:null},{state:'starter'},{size:0},{size:2**31},{name:'setup.exe'},{browser_download_url:'https://example.invalid/fake.exe'}]){
   assert.equal(r.candidate({...release,assets:[{...record,...override}]}),null)
 }
 const later=await test({action:'later'})
 assert.ok(!later.answer&&later.prompts===1&&later.launches===0&&later.requests.length===1)
 const page=await test({action:'page'})
 assert.ok(page.links===1&&page.launches===0&&page.requests.length===1&&!page.answer)
 const good=await test()
 assert.ok(good.answer&&good.ticks===1&&good.launches===1&&good.failures===0&&good.requests.length===3)
 const fake=Buffer.alloc(fixture.length,88)
 for(const reply of [()=>binary(fake),()=>binary(fixture.subarray(1)),()=>redirect('https://github.com.example.invalid/file'),()=>redirect('http://objects.githubusercontent.com/bad'),()=>redirect('https://user@release-assets.githubusercontent.com/test'),()=>new Response(null,{status:502})]){
    const state=await test({reply})
    assert.ok(!state.answer&&!state.launches&&state.failures===1&&state.requests.length===2)
 }
 const aborted=await test({reply:cancel=>{cancel.abort();return binary(fixture)}})
 assert.ok(!aborted.answer&&!aborted.launches&&!aborted.failures)
 for(const meta of [()=>new Response('',{status:404}),()=>new Response('bad'),()=>{throw Error('模拟离线')},()=>new Response('x'.repeat(530000)),o=>new Promise((_,reject)=>o.signal.addEventListener('abort',()=>reject(Error('模拟超时'))))]){
    const state=await test({meta,timeout:80})
    assert.ok(!state.answer&&!state.launches&&!state.prompts&&!state.failures)
 }
 const marker=path.join(folder,'.codex-studio-install.json')
 fs.writeFileSync(marker,JSON.stringify({root:folder,product:'CodexStudio.Windows.x64.01774',portable:true}))
 assert.ok(r.portable(folder))
 fs.unlinkSync(marker)
 fs.writeFileSync(settings,JSON.stringify({checkStudioUpdates:false}))
 const off=await test();assert.equal(off.requests.length,0)
 fs.unlinkSync(settings);fs.rmdirSync(folder)
 console.log('更新验证通过：新版、同版、降级、预发布、禁用、取消、离线、超时、下载摘要和便携安装检查。')
}
main().catch(e=>{console.error('更新验证失败：'+e.message.slice(0,190),e.stack?.split('\n').slice(1,3));process.exitCode=1})
