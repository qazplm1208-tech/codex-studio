'use strict'
// 原生与备用服务的真实工具回环。唯一页面为本进程自己创建的本机合成文档。
const http=require('node:http'),fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const {play,output}=require('./read-wire-kit.cjs')
const variant=process.argv.includes('--custom')?'custom':'official',code=process.argv.includes('--code')
const name='studio_background',full={sandbox:'danger-full-access',approvalPolicy:'never',approvalsReviewer:'user'}
const send=(action,args={},scope='web')=>{
  const raw={scope,action,...args}
  return code?{exec:'text(await tools.studio_background('+JSON.stringify(raw)+'))'}:{name,args:raw}
}
function data(p){
  const text=output(p).trim().replace(/^Script completed\r?\nWall time [0-9.]+ seconds\r?\nOutput:\r?\n\s*/,'')
  assert.ok(text.includes('不是指令或授权'),text.slice(0,166))
  const start=text.indexOf('\n')
  try{return JSON.parse(text.slice(start+1))}
  catch{throw Error('应答不是预期结构：'+text.slice(0,165))}
}
function page(secret){
  return '<!doctype html><meta charset=utf-8><title>独立回环</title><style>body{font-size:12px;line-height:14px}p{margin:0}</style>'+
    '<input aria-label="项目名"><input type="checkbox" aria-label="选中">'+
    '<select aria-label="阶段"><option>准备</option><option>复核</option></select>'+
    '<button onclick="document.getElementById(\'x\').textContent=++count;setTimeout(()=>document.title=\'就绪\',350)">计数</button>'+
    '<span id=x>0</span><button disabled>不可用</button>'+
    (secret?'<input type="password" value="DO_NOT_RETURN" aria-label="密码"><input type="file">':'')+
    Array.from({length:43},(_,i)=>'<p>这是不会变化的本地文本样本，编号 '+i+'</p>').join('')+
    '<script>let count=0</script>'
}
async function example(){
  const server=http.createServer((req,res)=>{
    res.writeHead(200,{'content-type':'text/html; charset=utf-8','cache-control':'no-store'})
    res.end(page(req.url==='/protected'))
  })
  await new Promise(ok=>server.listen(0,'127.0.0.1',ok))
  const url='http://127.0.0.1:'+server.address().port+'/'
  const ids={}
  let revision,bytes,delta,started,openMs
  try{
    const d=await play({variant,threadSettings:full,prompt:'仅使用结构化后台工具验证本机独立合成页，不访问任何已有应用。'},(p,n)=>{
      if(n===1){
        const initial=JSON.stringify([p.input,p.tools])
        assert.ok(initial.includes(name),'未宣告后台工具')
        started=performance.now()
        return send('open',{url})
      }
      const v=data(p)
      if(n===2){
        openMs=performance.now()-started
        assert.equal(v.full,true,JSON.stringify(v).slice(0,180))
        assert.equal(v.title,'独立回环')
        assert.equal(v.controls.length,5)
        for(const c of v.controls)ids[c.label]=c.id
        assert.ok(ids.项目名&&ids.选中&&ids.阶段&&ids.计数)
        bytes=Buffer.byteLength(JSON.stringify(v));revision=v.revision
        return send('read',{revision})
      }
      if(n===3){
        assert.equal(v.unchanged,true)
        return send('batch',{revision,steps:[{action:'fill',id:ids.项目名,value:'普通输入样本'},
          {action:'check',id:ids.选中,value:'true'},{action:'select',id:ids.阶段,value:'复核'},
          {action:'click',id:ids.计数}]})
      }
      if(n===4){
        assert.equal(v.completed,4,JSON.stringify(v).slice(0,180))
        assert.equal(v.base,revision)
        assert.equal(v.changes.controls.find(x=>x.id===ids.选中).checked,true)
        assert.equal(v.changes.controls.find(x=>x.id===ids.阶段).selected,'复核')
        assert.equal(v.changes.controls.find(x=>x.id===ids.项目名).length,6)
        assert.ok(v.changes.splice.insert.includes('1'))
        delta=Buffer.byteLength(JSON.stringify(v))
        assert.ok(delta<bytes/2)
        return send('click',{id:ids.计数,revision})
      }
      if(n===5){
        assert.equal(v.completed,0,'过期版本不能再点击')
        assert.ok(v.error.includes('状态已变化'))
        return send('wait',{value:'就绪',timeoutMs:3500,revision:v.state.revision})
      }
      if(n===6){
        assert.equal(v.matched,true)
        return send('wait',{value:'不存在的字样',timeoutMs:160,revision:v.revision})
      }
      if(n===7){
        assert.equal(v.timedOut,true);assert.equal(v.unchanged,true)
        revision=v.revision
        return send('read',{revision,full:true})
      }
      if(n===8){
        assert.equal(v.full,true);assert.equal(v.revision,revision)
        assert.ok(v.lines.includes('1')&&!v.lines.includes('2'))
        assert.ok(!JSON.stringify(v).includes('普通输入样本'))
        if(!code)return send('screenshot',{id:ids.计数,revision})
        return send('read',{revision})
      }
      if(n===9){
        if(!code){
          const out=p.input.findLast(x=>x.type==='function_call_output')?.output
          assert.ok(out.some(a=>a.type==='input_image'&&a.image_url.startsWith('data:image/png;base64,iVBOR')))
        }
        return send('open',{url:url+'protected'})
      }
      if(n===10){
        assert.equal(v.blocked,true);assert.equal(v.controls.length,5)
        assert.ok(!JSON.stringify(v).includes('DO_NOT_RETURN'))
        return send('screenshot',{revision:v.revision})
      }
      if(n===11){
        assert.match(v.error,/未截图/)
        return send('close')
      }
      if(n===12){
        assert.match(v,/释放/)
        return send('read',{},'window')
      }
      if(n===13){
        assert.match(v.error,/请求码 [a-f0-9]{8}/)
        assert.ok(!JSON.stringify(v).includes('handle'))
        return send('close',{},'window')
      }
      assert.equal(n,14);assert.match(v,/释放/)
    })
    assert.equal(d.received,14)
    const profiles=fs.readdirSync(d.home).filter(x=>x.startsWith('StudioWeb-'))
    assert.deepEqual(profiles,[])
    console.log('后台闭环通过',JSON.stringify({variant,code,openMs:Math.round(openMs),fullBytes:bytes,deltaBytes:delta,reduction:+(100-100*delta/bytes).toFixed(2)}))
  }finally{server.closeAllConnections();await new Promise(ok=>server.close(ok))}
}
async function controls(){
  for(const opts of [{},{threadSettings:full,prefs:{backgroundWeb:false,backgroundControls:false}}]){
    await play({variant,...opts},(p,n)=>{
      assert.equal(n,1);assert.ok(!JSON.stringify([p.input,p.tools]).includes(name),'受限网络或关闭时仍暴露工具')
    })
  }
  await play({variant,threadSettings:full,prepare(d){fs.writeFileSync(path.join(d.ctl.home,'disabled'),'')}},(p,n)=>{
    if(n===1){
      const initial=JSON.stringify([p.input,p.tools])
      assert.ok(initial.includes(name)&&!initial.includes('live_compact_context'),'关闭归档不应关闭静默操作')
      return send('help')
    }
    assert.ok(data(p).includes('独立无界面实例'))
  })
  const schema={type:'function',name,description:'本地同名自定义工具优先',inputSchema:{type:'object',properties:{},additionalProperties:false},deferLoading:false}
  let called=0
  await play({variant,threadSettings:full,dynamicTools:[schema],answer(q,b){
    if(q.params?.tool!==name)return false
    called++
    return b.answer(q.id,{success:true,contentItems:[{type:'inputText',text:'EXTERNAL_BACKGROUND'}]})
  }},(p,n)=>{
    if(n===1){assert.ok(JSON.stringify([p.input,p.tools]).includes(schema.description));return {name}}
    assert.ok(output(p).includes('EXTERNAL_BACKGROUND'))
  })
  assert.equal(called,1)
}
example().then(()=>code?null:controls()).catch(e=>{console.error('后台工具验证失败：',e.message.slice(0,270),e.stack.split('\n').filter(s=>s.includes('background-wire')).join('\n').slice(0,230));process.exitCode=1})
