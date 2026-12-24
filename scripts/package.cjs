'use strict'
// 在本机新目录装配程序。从公开直链提取通过验证的原包，不修改用户配置、系统应用或现有程序。
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto')
const root=path.resolve(__dirname,'..')
const source=path.join(root,'desktop/resources/app')
const pin=require(path.join(source,'pin.json'))
const update=require(path.join(source,'update.cjs'))
const release=require('./runtime-sources.json')
function sha(f){
 const h=crypto.createHash('sha256'),buf=Buffer.alloc(1024*1024),fd=fs.openSync(f,'r')
 try{let n;while((n=fs.readSync(fd,buf,0,buf.length,null))>0)h.update(buf.subarray(0,n));return h.digest('hex')}
 finally{fs.closeSync(fd)}
}
function directory(p){
 const dest=fs.realpathSync.native(path.resolve(p))
 if(!fs.statSync(dest).isDirectory())throw Error('不是目录 '+path.basename(p))
 return dest
}
function copy(f,d,expected){
 const entry=fs.lstatSync(f)
 if(!entry.isFile()||entry.isSymbolicLink())throw Error('拒绝复制非普通文件 '+path.basename(f))
 fs.mkdirSync(path.dirname(d),{recursive:true})
 fs.copyFileSync(f,d,fs.constants.COPYFILE_EXCL)
 if(expected&&sha(d)!==expected)throw Error('固定文件校验失败 '+path.basename(f))
}
function tree(src,dst,include=()=>true,prefix=''){
 for(const e of fs.readdirSync(path.join(src,prefix),{withFileTypes:true})){
   const rel=prefix?prefix+'/'+e.name:e.name
   if(!include(rel))continue
   if(e.isSymbolicLink())throw Error('源目录包含链接 '+rel)
   if(e.isDirectory())tree(src,dst,include,rel)
   else if(e.isFile())copy(path.join(src,rel),path.join(dst,rel))
 }
}
function options(argv){
 const input={}
 for(let i=0;i<argv.length;i+=2){
   const k=argv[i]
   if(!['--engine','--electron','--service','--out','--binaries'].includes(k)||!argv[i+1])throw Error('无效装配参数')
   input[k.substring(2)]=argv[i+1]
 }
 if(!input.engine||!input.electron)throw Error('请指定 --engine 固定版目录和 --electron 运行时目录')
 return input
}
function run(){
 const opts=options(process.argv.slice(2))
 if(process.platform!=='win32'||process.arch!=='x64')throw Error('本地装配需要 Windows x64')
 const engine=directory(opts.engine),electron=directory(opts.electron)
 const out=path.resolve(opts.out||path.join(root,'dist/Codex-0.177.4'))
 const desktop=path.join(out,'desktop'),app=path.join(out,'app'),dest=path.join(desktop,'resources/app')
 const compiled=directory(opts.binaries||path.join(root,'build/target/release'))
 const helpers=directory(path.join(root,'build/helpers'))
 const ef=path.join(electron,'electron.exe')
 if(!fs.statSync(ef,{throwIfNoEntry:false})?.isFile())throw Error('请提供已解压的官方 Electron 运行时目录')
 if(fs.readFileSync(path.join(electron,'version'),'utf8').trim()!==release.electron)throw Error('Electron 版本与固定版本不一致')
 for(const d of [engine,electron,source,compiled,helpers]){
   if((out+path.sep).toLowerCase().startsWith((d+path.sep).toLowerCase()))throw Error('输出位置不能在任何输入目录内')
 }
 const rel=path.relative(root,out)
 if(!path.isAbsolute(rel)&&!rel.startsWith('..'+path.sep)&&!rel.startsWith('dist'+path.sep))throw Error('仓库内的输出只能位于 dist 目录')
 if(fs.existsSync(out))throw Error('目标目录已存在，请使用空闲的新目录')
 const inputFiles=new Map()
 for(const [name,h] of Object.entries(pin.files)){
   const f=name.endsWith('/codex-windows-sandbox-service.exe')&&opts.service?path.resolve(opts.service):path.join(engine,name)
   if(!fs.statSync(f,{throwIfNoEntry:false})?.isFile()||sha(f)!==h)throw Error('缺少或版本不符 '+name)
   inputFiles.set(name,f)
 }
 const clients=['codex-studio-native','codex-studio-app-server']
 const binaries=[...clients,'studio-dictation-stream','studio-transcribe']
 for(const name of binaries)if(!fs.statSync(path.join(compiled,name+'.exe'),{throwIfNoEntry:false})?.size)throw Error('缺少 Rust 构建结果 '+name)
 for(const dep of ['@jitl/quickjs-wasmfile-release-sync','quickjs-emscripten-core'])require.resolve(dep,{paths:[path.join(source,'compact')]})
 fs.mkdirSync(path.dirname(out),{recursive:true})
 fs.mkdirSync(out)
 for(const [name,f] of inputFiles)copy(f,path.join(out,'engine',name),pin.files[name])
 // 原包助手直接输出独立候选目录，固定引擎文件不从官方界面包取用。
 const gui=update.officialSource(out,'install',null,helpers)
 try{fs.renameSync(gui.dir,app)}finally{if(fs.existsSync(gui.dir))update.clearStage(out,gui.dir)}
 for(const [name,info] of Object.entries(pin.pins))copy(path.join(out,'engine',info.p),path.join(app,'resources',name),info.sha)
 fs.writeFileSync(path.join(app,'studio-version.json'),JSON.stringify({version:gui.version,source:gui.source,sha256:gui.sha256,initial:true,at:new Date().toISOString()},null,2),{flag:'wx'})
 tree(electron,desktop,rel=>rel!=='electron.exe'&&rel!=='resources/app'&&rel!=='resources/app.asar'&&!rel.endsWith('.log'))
 copy(ef,path.join(desktop,'Codex Studio.exe'))
 tree(source,dest,rel=>!rel.endsWith('.log')&&!rel.endsWith('.sha256')&&!rel.startsWith('compact/node_modules/.bin'))
 for(const client of clients){
    const exe=path.join(out,'engine/bin',client+'.exe')
    copy(path.join(compiled,client+'.exe'),exe)
    fs.writeFileSync(path.join(dest,'compact',client===clients[0]?'native.sha256':'server.sha256'),sha(exe)+'\n',{flag:'wx'})
 }
 for(const client of binaries.slice(2))copy(path.join(compiled,client+'.exe'),path.join(dest,client+'.exe'))
 for(const name of ['Dictation','Recorder','VaultKey','OfficialDesktop'])copy(path.join(helpers,name+'.exe'),path.join(dest,name==='VaultKey'?'compact':'',name+'.exe'))
 copy(path.join(root,'live-compact.json'),path.join(out,'live-compact.json'))
 for(const [script,name] of [['usage','查看今日用量'],['resume','接续任务'],['updates','更新和备份']]){
    const cmd=fs.readFileSync(path.join(root,'scripts',script+'.cmd'),'utf8').replaceAll('%~dp0..\\dist\\Codex-0.177.4\\desktop','%~dp0desktop')
    fs.writeFileSync(path.join(out,name+'.cmd'),cmd,{flag:'wx'})
 }
 update.verifyEngine(out)
 update.verifyApp(app)
 console.log('已在新目录装配并核验引擎、应用资源和服务摘要。')
 console.log(out)
}
try{run()}catch(e){console.error('本地装配失败：'+e.message);process.exitCode=1}
