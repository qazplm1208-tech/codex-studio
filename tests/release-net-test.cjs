'use strict'
const assert=require('node:assert/strict')
const path=require('node:path')
const {EventEmitter}=require('node:events')
const {Readable}=require('node:stream')
const root=process.env.STUDIO_TEST_PACKAGE||path.resolve(__dirname,'..')
const r=require(path.join(root,'desktop/resources/app/studio-release.cjs'))
const {transport}=require(path.join(root,'desktop/resources/app/release-net.cjs'))
async function check(){
 const made=[],s={async setProxy(opts){assert.deepEqual(opts,{mode:'system'})}}
 const session={fromPartition(name,opts){assert.equal(name,'studio-update-public');assert.equal(opts.cache,false);return s}}
 let emit
 const net={request(o){
  made.push(o)
  assert.equal(o.credentials,'omit');assert.equal(o.redirect,'manual');assert.equal(o.session,s);assert.equal(o.useSessionCookies,false)
  const req=new EventEmitter()
  req.setHeader=name=>assert.ok(!['authorization','cookie'].includes(name.toLowerCase()))
  req.end=()=>process.nextTick(()=>emit(req))
  req.abort=()=>{req.aborted=true}
  return req
 }}
 const downloader=transport({session,net})
 const ctl=new AbortController()
 const opts={method:'GET',redirect:'manual',credentials:'omit',signal:ctl.signal,headers:{Cookie:'无效',Accept:'application/octet-stream'}}
 function answer(q,b){
   const stream=Readable.from([Buffer.from(b)])
   stream.statusCode=200;stream.headers={'content-length':[String(Buffer.byteLength(b))]}
   q.emit('response',stream)
 }
 emit=q=>answer(q,'正常网络数据')
 let res=await downloader(r.API,opts)
 assert.equal(await res.text(),'正常网络数据')
 assert.equal(Number(res.headers.get('content-length')),Buffer.byteLength('正常网络数据'))
 emit=q=>q.emit('redirect',302,'GET','https://example.invalid/invalid')
 res=await downloader(r.API,opts)
 assert.equal(res.status,302);assert.equal(res.headers.get('location'),'https://example.invalid/invalid')
 assert.equal(made.length,2)
 emit=q=>q.emit('error',Error('模拟离线'))
 assert.equal(await r.lookup(downloader),null)
 emit=()=>{}
 assert.equal(await r.lookup(downloader,40),null)
 ctl.abort()
 await assert.rejects(()=>downloader(r.API,opts),/取消/)
 console.log('系统代理适配验证通过：匿名会话、跳转拦截、下载流、取消、断网和超时。')
}
check().catch(e=>{console.error('网络测试未通过：'+e.message);process.exitCode=1})
