'use strict'
// 从已编译的同一构建读取依赖，避免为了测试单一热点再次编译应用服务。
const path=require('node:path'),fs=require('node:fs'),assert=require('node:assert/strict'),cp=require('node:child_process')
const project=path.resolve(__dirname,'..')
const release=path.resolve(process.env.CARGO_TARGET_DIR||path.join(project,'build/target'),'release')
const src=path.join(project,'build/official/cx/codex-rs/core/src/studio_diagnostics.rs')
const cache=path.join(release,'.fingerprint')
const temp=path.join(__dirname,'.tmp')
fs.mkdirSync(temp,{recursive:true})
const dir=fs.mkdtempSync(path.join(temp,'rust-projection-'))
const read=f=>fs.readFileSync(f,'utf8').replace(/\r\n/g,'\n')
try{
 const entries=fs.readdirSync(cache)
 const cargo=entries.map(x=>path.join(cache,x,'lib-codex_core.json')).filter(p=>fs.existsSync(p)).sort((a,b)=>fs.statSync(b).mtimeMs-fs.statSync(a).mtimeMs)
 assert.ok(cargo.length,'请先编译 c8 发行引擎')
 const deps=JSON.parse(read(cargo[0]).replace(/(?<=,)(\d{15,})(?=\])/g,'"$1"')).deps
 const external=['serde','serde_json','codex_protocol'].map(name=>{
   const key=deps.find(x=>x[1]===name)[3]
   const row=entries.find(p=>{
     const f=path.join(cache,p,'lib-'+name)
     return fs.existsSync(f)&&Buffer.from(read(f).trim(),'hex').readBigUInt64LE()===BigInt(key)
   })
   assert.ok(row,'缺少可复用的本机依赖 '+name)
   return '--extern='+name+'='+path.join(release,'deps','lib'+name+'-'+row.split('-').at(-1)+'.rlib')
 })
 const s=read(src)
 const a=s.indexOf('use codex_protocol::models::ResponseItem;'),b=s.indexOf('#[derive(Default, Serialize)]')
 assert.ok(a>=0&&b>a&&s.includes('fn request_mark('))
 const source=path.join(dir,'bench.rs'),exe=path.join(dir,'bench.exe')
 fs.writeFileSync(source,'#![allow(dead_code,unused_imports)]\n'+s.slice(a,b)+read(path.join(__dirname,'rust-projection.rs'))+'\nfn main(){bench();}\n')
 const compile=cp.spawnSync('rustc.exe',['--edition=2024','-L','dependency='+path.join(release,'deps'),'-C','opt-level=1','-o',exe,source,...external],{stdio:'inherit',windowsHide:true,timeout:180000})
 assert.equal(compile.status,0,'请在 Rust 所用的 x64 MSVC 开发环境编译基准')
 const test=cp.spawnSync(exe,[],{stdio:'inherit',windowsHide:true,timeout:180000})
 assert.equal(test.status,0,'前缀指纹回归未通过')
}catch(error){console.error('投影专项测试未完成：'+String(error.message).slice(0,140));process.exitCode=1}
