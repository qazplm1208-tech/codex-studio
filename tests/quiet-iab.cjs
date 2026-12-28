'use strict'
// 对照正式构建的受限语法，演练本机合成表单。不连接或冒充任何浏览器、插件和账号。
// 正向路径只调用本文件事先编写的函数，不执行字符串。负向输入只交给词法和语法检查。
const assert=require('node:assert/strict')
const fs=require('node:fs'),path=require('node:path'),cp=require('node:child_process')
const {makeTrial}=require('./rust-archive-kit.cjs')
const dir=makeTrial('iab-grammar'),src=path.join(dir,'src')
fs.mkdirSync(src)
const patch=fs.readFileSync(path.join(__dirname,'../patches/30-quiet-iab.patch'),'utf8').replaceAll('\r\n','\n')
const block=patch.split('+++ b/codex-rs/codex-mcp/src/studio_iab.rs\n')
assert.equal(block.length,2)
const lines=block[1].split('\ndiff --git ')[0].trimEnd().split('\n')
assert.equal(lines.shift(),'@@ -0,0 +1,'+(lines.length)+' @@')
assert.ok(lines.every(s=>s.startsWith('+')))
const grammar=lines.map(s=>s.slice(1)).join('\n')+'\n'
fs.writeFileSync(path.join(src,'grammar.rs'),grammar,{flag:'wx'})
// 固定版本与宿主清单一致。只使用已安装的离线依赖，程序及编译目录都在本次试验内。
fs.writeFileSync(path.join(dir,'Cargo.toml'),[
 '[package]','name="studio-iab-grammar-check"','edition="2024"','version="0.0.0"','publish=false',
 '[dependencies]','serde={version="=1.0.228",features=["derive"]}','serde_json="=1.0.157"','url="=2.5.9"'
].join('\n'),{flag:'wx'})
fs.writeFileSync(path.join(src,'main.rs'),[
 '#[allow(dead_code)] mod grammar;',
 'use std::io::{self,BufRead};',
 'fn main(){for s in io::stdin().lock().lines().map_while(Result::ok){',
 'let checked=grammar::from_call(&s);',
 'let v:Option<serde_json::Value>=serde_json::from_str(&s).ok();',
 'if let Some(action)=checked{assert_eq!(Some(&action),grammar::from_arguments(v.as_ref()).as_ref());println!("{action:?}")}',
 'else {println!("拒绝")}}}'
].join('\n'),{flag:'wx'})
const cargo=cp.spawnSync('cargo.exe',['build','--offline','--jobs','1','--manifest-path',path.join(dir,'Cargo.toml')],{
 cwd:dir,encoding:'utf8',windowsHide:true,env:{...process.env,CARGO_TARGET_DIR:path.join(dir,'target'),CARGO_NET_OFFLINE:'true',CARGO_INCREMENTAL:'0'},timeout:150000})
if(cargo.status!==0)throw Error('无法离线编译内置网页语法验证器。'+(cargo.stderr||'').slice(-440))
const exe=path.join(dir,'target/debug/studio-iab-grammar-check.exe')
const state={tabs:new Map(),read:0,clicks:0,filled:'',handoff:'',opened:0,closed:0}
const address='http://127.0.0.1/isolated-demo/'
const nodeRepl={write(value){assert.equal(value,'搜索和查看结果');state.read++}}
const page={
 playwright:{
   async domSnapshot(){return '搜索和查看结果'},
   getByRole(role,o){
     assert.deepEqual([role,o],['button',{name:'查看结果',exact:true}])
     return {async click(){assert.equal(state.filled,'测试文字');state.clicks++}}
   },
   locator(selector){
     assert.equal(selector,'input[type=search]')
     return {async fill(s){state.filled=s}}
   },
 },
 async requestUserTakeover(reason){state.handoff=reason},
 async markHandoff(){assert.equal(state.handoff,'authentication')},
 async close(){state.tabs.delete('demo-1');state.closed++}
}
const cua={
 async getBrowser({id}){assert.equal(id,'iab')},
 async listTabs({browser}){assert.equal(browser,'iab');return [...state.tabs.keys()]},
 async createBrowserTab(id,url,o){assert.deepEqual([id,url,o],['iab',address,{visible:false}]);state.tabs.set('demo-1',page);state.opened++;return page},
 async getTab(t,{browser}){
   assert.equal(browser,'iab')
   if(typeof t==='object'){assert.deepEqual(t,{url:address});t='demo-1'}
   assert.equal(t,'demo-1');assert.equal(state.tabs.size,1)
   return state.tabs.get(t)
 }
}
const plan=[
 ['Browser',async()=>await cua.getBrowser({id:'iab'})],
 ['Open',async()=>await cua.createBrowserTab('iab','http://127.0.0.1/isolated-demo/',{visible:false})],
 ['List',async()=>await cua.listTabs({browser:'iab'})],
 ['Select',async()=>await cua.getTab({url:'http://127.0.0.1/isolated-demo/'},{browser:'iab'})],
 ['Select',async()=>await cua.getTab('demo-1',{browser:'iab'})],
 ['Snapshot',async()=>nodeRepl.write(await (await cua.getTab('demo-1',{browser:'iab'})).playwright.domSnapshot())],
 ['Fill',async()=>await (await cua.getTab('demo-1',{browser:'iab'})).playwright.locator('input[type=search]').fill('测试文字')],
 ['Click',async()=>await (await cua.getTab('demo-1',{browser:'iab'})).playwright.getByRole('button',{name:'查看结果',exact:true}).click()],
 ['Takeover',async()=>await (await cua.getTab('demo-1',{browser:'iab'})).requestUserTakeover('authentication')],
 ['Mark',async()=>await (await cua.getTab('demo-1',{browser:'iab'})).markHandoff()],
 ['Close',async()=>await (await cua.getTab('demo-1',{browser:'iab'})).close()]
]
const direct=plan.map(([kind,f])=>[kind,f.toString().split('=>')[1]])
const prefix="await (await cua.getTab('demo-1',{browser:'iab'}))."
const yes=[...direct,
 ['Browser',"const studioIab = await cua.getBrowser({ id: 'iab' })"],
 ['Select','let tab = await cua.getTab("demo-1", { browser: "iab" });'],
 ['Open',"await cua.createBrowserTab('iab','https://example.invalid/sign-in',{visible:true})"],
 ['Navigate',prefix+"goto('https://example.invalid/')"],
 ['Read',prefix+"playwright.getByText('结果',{exact:true}).isVisible()"],
 ['Fill',prefix+"playwright.locator('textarea:not([autocomplete])').fill('测试文字')"],
 ['Mark',prefix+'markDeliverable()']]
const no=[
 'await cua.getState()', 'await cua.rewriteDocumentation()', "await cua.getApp('demo')",
 "await cua.getBrowser({id:'chrome'})", "await cua.getBrowser({id:'edge'})", "await cua.getBrowser({id:'dot'})",
 "await cua.getBrowser({id:'mcpapps'})", "await cua.getBrowser({id:browser})", "await cua.getBrowser({id:'iab',id:'edge'})",
 "await cua.getBrowser({url:'https://example.invalid/'})", "await cua.listTabs({})",
 "await cua.getTab('demo-1')", "await cua.getTab('demo-1',{browser:'edge'})",
 "await cua.getTab({mention:'plugin://demo'},{browser:'iab'})",
 "await cua.createBrowserTab('iab','file:///example')", "await cua.createBrowserTab('iab','javascript:void(0)')",
 "await cua.createBrowserTab('iab','https://name@example.invalid/')", "await cua.createBrowserTab('iab','data:text/plain,abc')",
 "await cua.getBrowser({id:'i'+'ab'})", "await cua['getBrowser']({id:'iab'})",
 "await cua.getBrowser({id:'\\u0069ab'})", "await cua.getBrowser(/*iab*/ {id:'iab'})",
 "await cua.getBrowser({id:'iab'});await cua.getState()", "await cua.getBrowser({id:'iab'})\nawait cua.getState()",
 "await cua.getBrowser({id:'iab'}) // 仅提示", "await tab.playwright.domSnapshot()",
 "const cua=await cua.getBrowser({id:'iab'})", "nodeRepl.write(cua)", "await cua.getBrowser({id:'iab'}).tabs.list()",
 prefix+"playwright.evaluate('text')",prefix+'clipboard.readText()',prefix+'dev.logs()',prefix+'cua.click({x:1,y:2})',
 prefix+"capabilities.get('browserAuth')",prefix+"playwright.getByLabel('口令').fill('示例')",
 prefix+"playwright.locator('input[type=password]').fill('示例')",prefix+"playwright.locator('input[type=file]').fill('示例')",
 prefix+"playwright.locator('input[type=search],input').fill('示例')",
 prefix+"playwright.getByRole('button',{name:'确定'}).click({force:true})",
 prefix+"playwright.getByTestId('x').press('Enter')",prefix+'requestUserTakeover(known)',
 'await cua.getBrowser({id:'+String.fromCharCode(96)+'iab'+String.fromCharCode(96)+'})',
 'await cua.getBrowser({id:"iab"})\u2028await cua.getState()', 'await cua.computer.start_audio_recording({})',
 'await cua.getBrowser({id:"iab"});;']
const payload=[...yes.map(([kind,code],i)=>[kind,JSON.stringify(i%2?{code,title:'仅核对本机操作'}:{code})]),
 ...no.map(code=>['拒绝',JSON.stringify({code,title:'只操作内置网页'})]),
 ['拒绝','{"code":"await cua.getState()","code":"await cua.getBrowser({id:\\u0027iab\\u0027})"}'],
 ['拒绝',JSON.stringify({code:yes[0][1],extra:'iab'})],['拒绝',JSON.stringify({code:yes[0][1],timeout_ms:-1})]]
const p=cp.spawnSync(exe,[],{cwd:dir,windowsHide:true,encoding:'utf8',timeout:12000,input:payload.map(x=>x[1]).join('\n')+'\n'})
assert.equal(p.status,0,'验证程序退出异常')
const verdicts=p.stdout.trim().split(/\r?\n/)
assert.deepEqual(verdicts,payload.map(x=>x[0]),'整条指令判断不一致，禁止执行合成操作。')
;(async()=>{
 for(const [,f] of plan)await f()
 assert.deepEqual([state.opened,state.closed,state.read,state.clicks,state.filled,state.handoff,state.tabs.size],[1,1,1,1,'测试文字','authentication',0])
 console.log('内置网页语法：'+yes.length+' 项允许、'+(payload.length-yes.length)+' 项拒绝。11 步合成控件链仅新建一次，按已有 URL 和标签复用，读取、填写、点击、接管和关闭均已核对。此为离线接口夹具，不代表真实官方网页。')
})().catch(()=>{console.error('受控表单演练未完成。');process.exitCode=1})
