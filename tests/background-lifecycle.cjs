'use strict'
// 只用三份合成网页和隔离的应用数据。验证真实等待被暂停、断线和空闲释放打断。
const fs=require('node:fs'),http=require('node:http'),cp=require('node:child_process'),assert=require('node:assert/strict')
const {createInterface}=require('node:readline')
const {once}=require('node:events')
const {setTimeout:pause}=require('node:timers/promises')
const {Runtime}=require('./rust-runtime-kit.cjs')
const lab=new Runtime('quiet-life',{backgroundIdleMinutes:1})
const profiles=()=>fs.readdirSync(lab.dir).filter(n=>n.startsWith('StudioWeb-'))
function worker(){
  const env={...lab.env}
  for(const k of ['ProgramFiles','ProgramFiles(x86)','ProgramW6432','ProgramData'])if(process.env[k])env[k]=lab.env[k]=process.env[k]
  const p=cp.spawn(lab.exe,['background'],{cwd:lab.root,env,windowsHide:true,stdio:['pipe','pipe','pipe']})
  const lines=createInterface({input:p.stdout})[Symbol.asyncIterator]()
  const ended=once(p,'close')
  const call=async(action,args={},owner='1'.repeat(32))=>{
    p.stdin.write(JSON.stringify({owner,scope:'web',args:{action,scope:'web',...args}})+'\n')
    const x=await lines.next()
    assert.ok(!x.done,'后台服务没有答复')
    return JSON.parse(x.value)
  }
  return {p,call,async close(){if(p.exitCode==null)p.stdin.end();await ended}}
}
const page='<!doctype html><meta charset="utf-8"><button aria-expanded="false" onclick="this.setAttribute(\'aria-expanded\',\'true\')">展开</button>'+
 '<button onclick="document.querySelector(\'button\').remove()">更换</button><span>静态文字</span><div style="height:1400px"></div><p>底部</p>'
async function main(){
  const server=http.createServer((req,res)=>{res.writeHead(200,{'content-type':'text/html; charset=utf-8'});res.end(page)})
  await new Promise(ok=>server.listen(0,'127.0.0.1',ok))
  const url='http://127.0.0.1:'+server.address().port+'/'
  const modes=['pause','disconnect','guard']
  if(process.argv.includes('--idle'))modes.push('idle')
  try{
    for(const mode of modes){
      const w=worker()
      try{
        const a=await w.call('open',{url})
        assert.equal(a.ok,true,JSON.stringify(a).slice(0,155))
        assert.equal(profiles().length,1)
        assert.equal((await w.call('read',{},'2'.repeat(32))).ok,false)
        assert.equal((await w.call('read',{unlisted:'禁止'})).ok,false)
        const status=lab.call('studio_view',{view:'computer',state:{}}).html
        assert.ok(status.includes('1 个运行中'),status.match(/独立网页<\/span>.{1,65}/u)?.[0]||'未显示本机网页状态')
        if(mode==='guard'){
          let rev=a.data.revision
          const [b,c]=a.data.controls
          const opened=await w.call('expand',{revision:rev,id:b.id,value:'true',full:true})
          assert.equal(opened.data.controls[0].expanded,'true')
          const result=await w.call('batch',{revision:opened.data.revision,steps:[{action:'click',id:c.id},{action:'click',id:b.id}]})
          assert.equal(result.ok,false)
          assert.equal(result.data.completed,1)
          assert.equal(result.data.lastStepUncertain,false)
          const first=await w.call('read')
          const bottom=await w.call('scroll',{revision:first.data.revision,value:'1600',full:true})
          assert.ok(bottom.data.scroll>0&&bottom.data.lines.includes('底部'))
          lab.settings({snapshotDelta:false})
          assert.equal((await w.call('read',{revision:bottom.data.revision})).data.full,true)
          lab.settings({backgroundWeb:false})
          assert.equal((await w.call('read')).ok,false)
          // 收到拒绝后就应完成清理，不接受靠下一轮心跳碰巧通过。
          assert.equal(profiles().length,0)
          lab.settings({backgroundWeb:true,snapshotDelta:true})
        }else if(mode==='idle'){
          const started=Date.now()
          await once(w.p,'exit')
          const waited=Date.now()-started
          assert.ok(waited>=55000&&waited<75000)
          console.log('实际空闲退出毫秒',waited)
        }else{
          const elapsed=Date.now()
          const wait=w.call('wait',{value:'没有这段话',timeoutMs:22000})
          await pause(380)
          if(mode==='pause')lab.call('studio_halt',{mode:'pause',accept:true})
          else w.p.stdin.end()
          const stopped=await wait
          assert.equal(stopped.ok,false)
          assert.match(stopped.data.error,mode==='pause'?/暂停/:/取消/)
          assert.ok(Date.now()-elapsed<4800)
          console.log('等待被终止',mode,Date.now()-elapsed,'毫秒')
        }
      }finally{await w.close()}
      assert.equal(profiles().length,0,'必须释放独立配置')
      if(mode==='pause')lab.call('studio_halt',{mode:'resume',accept:true})
    }
    for(const url of ['file:///C:/test','edge://settings','data:,test','javascript:void(0)','http://a:b@127.0.0.1:1']){
      const w=worker()
      try{assert.equal((await w.call('open',{url})).ok,false)}
      finally{await w.close()}
    }
    assert.equal(profiles().length,0)
    console.log('后台进程生命周期通过：多步中断、只读差量、滚动、暂停、断开与独立配置回收。')
  }finally{server.closeAllConnections();await new Promise(ok=>server.close(ok))}
}
main().catch(e=>{console.error('后台生命周期验证失败',e.message.slice(0,220),e.stack.split('\n').filter(l=>l.includes('background-lifecycle')).join('\n').slice(0,185));process.exitCode=1})
