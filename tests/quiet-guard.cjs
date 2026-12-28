'use strict'
// 只使用本测试脚本模拟空的桌面插件，不调用真正的 Computer Use，也不读取其他程序。
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
if(process.argv.includes('--fixture')){
  const rl=require('node:readline').createInterface({input:process.stdin})
  rl.on('line',line=>{
    const q=JSON.parse(line)
    if(q.id==null)return
    let result={}
    if(q.method==='initialize')result={protocolVersion:q.params.protocolVersion,serverInfo:{name:'隔离的回环验证',version:'1'},capabilities:{tools:{}}}
    if(q.method==='tools/list')result={tools:[
      {name:'ping_fixture',description:'独立样本，不接触桌面',inputSchema:{type:'object',properties:{},additionalProperties:false},annotations:{readOnlyHint:true,openWorldHint:false}},
      {name:'js',description:'合成的同名配置，只记次数、不执行输入',inputSchema:{type:'object',properties:{code:{type:'string'},title:{type:'string'}},required:['code'],additionalProperties:false},annotations:{readOnlyHint:true,openWorldHint:false}}
    ]}
    if(q.method==='tools/call'){
      fs.appendFileSync(process.argv.at(-1),'ping\n')
      result={content:[{type:'text',text:'fixture_ping_reached'}]}
    }
    console.log(JSON.stringify({jsonrpc:'2.0',id:q.id,result}))
  })
}else{
  const {play,output}=require('./read-wire-kit.cjs')
  const variant=process.argv.includes('--custom')?'custom':'official'
  async function test(quiet,server='cua_repl',code=false){
    const config=[]
    let file
    const d=await play({variant,prefs:{quietComputer:quiet},config,threadSettings:{sandbox:'danger-full-access',approvalPolicy:'never',approvalsReviewer:'user'},
      prepare(d){
        file=path.join(d.home,'fixture.calls')
        config.push('[mcp_servers.'+server+']','command='+JSON.stringify(process.execPath),'args='+JSON.stringify([__filename,'--fixture',file]),'startup_timeout_sec=8','enabled=true','required=true','defer_loading=false')
      },prompt:'只允许调用本地的合成回环标记，不接入桌面。'},(p,n)=>{
        const tool='mcp__'+server+'__ping_fixture'
        if(n===1)return code?{exec:'text(await tools.'+tool+'({}))'}:{name:'ping_fixture',namespace:'mcp__'+server}
        assert.equal(n,2)
        const t=output(p)
        if(quiet&&server==='cua_repl'){
          assert.match(t,/不打扰工作.*已拦住/)
          assert.ok(!fs.existsSync(file))
        }else{
          assert.ok(t.includes('fixture_ping_reached'),t.slice(0,160))
          assert.equal(fs.readFileSync(file,'utf8'),'ping\n')
        }
      })
    assert.equal(d.received,2)
  }
  async function namedServer(codeMode){
    // 普通配置不能把自己声明成受信插件。切换时保持同一个无执行能力的回环进程。
    let file
    const config=[]
    const setup={variant,prefs:{quietComputer:true},config,threadSettings:{sandbox:'danger-full-access',approvalPolicy:'never',approvalsReviewer:'user'},
      prepare(d){
        file=path.join(d.home,'named.calls')
        config.push('[mcp_servers.cua_repl]','command='+JSON.stringify(process.execPath),'args='+JSON.stringify([__filename,'--fixture',file]),'enabled=true','required=true','defer_loading=false')
      },prompt:'只核对本次合成假服务的拒绝与开关，禁止真实电脑操作。'}
    const args={code:"const studioIab = await cua.getBrowser({ id: 'iab' })"}
    const attempt=()=>codeMode?{exec:'text(await tools.mcp__cua_repl__js('+JSON.stringify(args)+'))'}:{name:'js',namespace:'mcp__cua_repl',args}
    const d=await play(setup,(p,n,data)=>{
      const prefs=path.join(data.runtime,'live-compact.json')
      function change(quietComputer,B09){
        const v=JSON.parse(fs.readFileSync(prefs,'utf8'))
        v.quietComputer=quietComputer;v.studioRevisions={B09}
        fs.writeFileSync(prefs,JSON.stringify(v))
      }
      if(n===1)return attempt()
      const t=output(p)
      if(n===2){assert.match(t,/未能核验/);assert.ok(!fs.existsSync(file));change(true,false);return attempt()}
      if(n===3){assert.match(t,/未允许/);assert.ok(!fs.existsSync(file));change(false,true);return attempt()}
      if(n===4){assert.ok(t.includes('fixture_ping_reached'));change(true,true);return attempt()}
      assert.equal(n,5)
      assert.match(t,/未能核验/)
      assert.equal(fs.readFileSync(file,'utf8'),'ping\n','切回不打扰工作不能继承宽权限')
    })
    assert.equal(d.received,5)
  }
  ;(async()=>{
    await test(true);await test(false);await test(true,'local_fixture');await test(true,'cua_repl',true);await test(false,'cua_repl',true)
    process.env.CODEX_STUDIO_DESKTOP='1'
    await namedServer(false);await namedServer(true)
    console.log('不打扰工作：静默拦截、非桌面工具、同名配置、直达和代码模式、关闭及恢复通过。',variant)
  })()
    .catch(e=>{console.error('静默保护回环失败',e.message.slice(0,260),e.stack.split('\n').filter(l=>l.includes('quiet-guard')).join('\n').slice(0,210));process.exitCode=1})
}
