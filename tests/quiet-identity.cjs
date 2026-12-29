'use strict'
// 只在隔离试验目录组装 Rust 校验器。真实节点始终作为输入字节，绝不执行。
// STUDIO_IAB_ENGINE_TARGET 指向引擎 build/target 或其 release 子目录；显式路径不得降级。
// STUDIO_IAB_OLD_APP、STUDIO_IAB_NEW_APP 指向已经通过安装器验签的独立 app 目录。
const assert=require('node:assert/strict')
const fs=require('node:fs'),path=require('node:path'),cp=require('node:child_process'),crypto=require('node:crypto')
const {makeTrial, recordTestProgram}=require('./rust-archive-kit.cjs')
const project=path.resolve(__dirname,'..')
const read=f=>fs.readFileSync(f,'utf8').replaceAll('\r\n','\n')
const repoPatch=file=>read(path.join(project,'patches',file))
const strict=Object.hasOwn(process.env,'STUDIO_IAB_ENGINE_TARGET')
const expected=[
 ['26.1218.6710.0','d98ac5f5b85e76103f81706838c31a6efb944c6ae358f1cfad10b2970bbdf912','26.1218.51550',28991280,'82f677499795b69f6c2e00f6421229901bfbb972ef2aa46a05f8a7bfdaf24f8c'],
 ['26.1218.14179.0','616b57398349bc3585363302bf6033517cb80a796fa4b2ee545b9415c12f2fd4','26.1218.102019',28991280,'1746c6eb93fce7b777249ad3085890ec73d55d5c9ca4b7dcf0e23759ad6edda0']
]
const modulePath='codex-rs/core-plugins/src/studio_iab.rs'
function hunks(patch){
  const split=patch.split('+++ b/'+modulePath+'\n')
  assert.equal(split.length,2,'未找到唯一的网页身份核验模块')
  return split[1].split('\ndiff --git ')[0].replace(/\n$/,'').split('\n')
}
// 先校验每个原有上下文行和增删计数，不能把拼错的补丁当作可测试的代码。
function replay(source,patch){
  const file=hunks(patch),result=[]
  let pos=0,i=0
  while(i<file.length){
    const h=/^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/.exec(file[i++])
    assert.ok(h,'无法识别身份补丁区段')
    const from=Math.max(0,+h[1]-1),before=+(h[2]??1),after=+(h[4]??1)
    assert.ok(from>=pos&&from<=source.length,'身份补丁偏移量不正确')
    result.push(...source.slice(pos,from));pos=from
    const start=result.length
    assert.equal(start,Math.max(0,+h[3]-1),'新代码偏移不一致')
    while(i<file.length&&!file[i].startsWith('@@ ')){
      const line=file[i++]||' ',op=line.slice(0,1),body=line.slice(1)
      assert.ok([' ','-','+'].includes(op),'无法识别补丁行')
      if(op!=='+')assert.equal(body,source[pos++],'身份补丁原文不一致')
      if(op!=='-')result.push(body)
    }
    assert.equal(pos-from,before,'原文长度不匹配')
    assert.equal(result.length-start,after,'应用后长度不匹配')
  }
  return result.concat(source.slice(pos))
}
function identities(){
  const start=replay([],repoPatch('30-quiet-iab.patch'))
  const patch=repoPatch('37-quiet-identity.patch')
  const source=replay(start,patch).join('\n')+'\n'
  const rows=Array.from(source.matchAll(/AuthorizedBuild\s*\{\s*version:\s*"([^"]+)",\s*package:\s*"([0-9a-f]{64})",\s*plugin:\s*"([^"]+)",\s*bytes:\s*([\d_]+),\s*program:\s*"([0-9a-f]{64})",?\s*\}/g),
   m=>[m[1],m[2],m[3],Number(m[4].replaceAll('_','')),m[5]])
  assert.deepEqual(rows,expected,'内置网页身份表与两份已核对原包不一致')
  for(const guard of ['c.version == version && c.package == package','!server.enabled','!server.is_local_environment()',
      'n == "js"','plugin != PLUGIN','!same(&expected, root)','expected.bytes','expected.program','slot != SLOT',
      'verify_before_launch::<0>','verify_before_launch::<1>','options.share_mode(1)','contains(v, value)']){
    assert.ok(source.includes(guard),'缺少身份或权限核验：'+guard)
  }
  for(const line of ['owner = owner.with_studio_iab(verify);','connection_identity.studio_iab = server.studio_iab;','pub(crate) studio_iab: Option<crate::catalog::StudioIabVerifier>']){
    assert.ok(patch.split('\n').some(s=>s.startsWith('+')&&s.includes(line)),'注册或复用没有保留原包绑定')
  }
  return source
}
function folder(key,defaultPath){
  const value=Object.hasOwn(process.env,key)?process.env[key]:defaultPath
  assert.ok(value&&value.trim()&&fs.existsSync(value)&&fs.lstatSync(value).isDirectory(),key+' 指定的目录不存在或是链接')
  return path.resolve(value)
}
function digest(file){
  const data=Buffer.alloc(128*1024),hash=crypto.createHash('sha256'),fd=fs.openSync(file,'r')
  try{
    for(;;){const n=fs.readSync(fd,data,0,data.length,null);if(!n)break;hash.update(data.subarray(0,n))}
    return hash.digest('hex')
  } finally {fs.closeSync(fd)}
}
function apps(){
  const found=new Map()
  const register=(app,index)=>{
    const meta=path.join(app,'studio-version.json')
    const node=path.join(app,'resources/cua_node/bin/node_repl.exe')
    assert.ok(fs.lstatSync(meta).isFile()&&fs.statSync(meta).size<=32768,'原版组件清单异常')
    const v=JSON.parse(read(meta))
    assert.equal(v.source,'official-msix-x64','原版来源无效')
    const n=expected.findIndex(x=>v.version===x[0]&&v.sha256===x[1])
    assert.ok(n!==-1&&(index==null||n===index),'显式传入的原版路径与指定版本不一致')
    assert.ok(fs.lstatSync(node).isFile()&&fs.statSync(node).size===expected[n][3],'待测节点缺失、是链接或长度不符')
    assert.equal(digest(node),expected[n][4],'待测节点摘要不符')
    found.set(n,app)
  }
  for(const [i,key]of ['STUDIO_IAB_OLD_APP','STUDIO_IAB_NEW_APP'].entries()){
    if(Object.hasOwn(process.env,key))register(folder(key),i)
  }
  if(!found.size&&process.env.LC_RUN_ROOT){
    const app=path.join(process.env.LC_RUN_ROOT,'app')
    if(fs.existsSync(path.join(app,'studio-version.json')))register(app)
  }
  return found
}
function dependencies(){
  const base=path.join(project,'build','target')
  if(!strict&&!fs.existsSync(base))return []
  const dir=folder('STUDIO_IAB_ENGINE_TARGET',base)
  const release=path.basename(dir).toLowerCase()==='release'?dir:path.join(dir,'release')
  const fp=path.join(release,'.fingerprint'),deps=path.join(release,'deps')
  if(!strict&&!fs.existsSync(fp))return []
  assert.ok(fs.existsSync(fp)&&fs.existsSync(deps),'请指定引擎构建的 release 目录，不能使用宿主构建缓存')
  const entries=fs.readdirSync(fp)
  const names=entries.filter(x=>/^codex-core-plugins-[\da-f]+$/.test(x)&&fs.existsSync(path.join(fp,x,'lib-codex_core_plugins.json')))
  const seen=new Map()
  for(const entry of names){
    const id=entry.split('-').at(-1),d=path.join(deps,'codex_core_plugins-'+id+'.d')
    if(!fs.existsSync(d))continue
    const dep=read(d).replaceAll('\\','/')
    const variant=/\/(official|custom)\/cx\/codex-rs\/core-plugins\//.exec(dep)?.[1]
    if(!variant)continue
    const info=path.join(fp,entry,'lib-codex_core_plugins.json'),time=fs.statSync(info).mtimeMs
    if(!seen.has(variant)||seen.get(variant).time<time)seen.set(variant,{info,time})
  }
  if(!seen.size&&!strict)return []
  assert.ok(seen.has('official')&&seen.has('custom'),'真实引擎依赖检查同时需要官方端和备用端')
  const extra=[]
  const addLib=f=>{
    if(fs.existsSync(f)&&fs.readdirSync(f).some(n=>n.endsWith('.lib')))extra.push('-L','native='+f)
  }
  const builds=path.join(release,'build')
  for(const sub of fs.readdirSync(builds))addLib(path.join(builds,sub,'out'))
  const cargo=path.join(process.env.CARGO_HOME||path.join(require('node:os').homedir(),'.cargo'),'registry/src')
  assert.ok(fs.existsSync(cargo),'请设置 CARGO_HOME 指向本次引擎构建缓存')
  for(const registry of fs.readdirSync(cargo)){
    const library=path.join(cargo,registry)
    if(!fs.lstatSync(library).isDirectory())continue
    for(const name of fs.readdirSync(library)){
      if(/^windows_x86_64_msvc-[\d.]+$/.test(name))addLib(path.join(library,name,'lib'))
    }
  }
  return [...seen.entries()].map(([variant,{info}])=>{
    const cfg=JSON.parse(read(info).replace(/(?<=,)(\d{15,})(?=\])/g,'"$1"'))
    const external=['codex_config','serde_json','sha2'].map(lib=>{
      const search=cfg.deps.find(t=>t[1]===lib)?.[3]
      assert.ok(search!=null,'缺少对应依赖 '+lib)
      const item=entries.find(n=>{
        const key=path.join(fp,n,'lib-'+lib)
        return fs.existsSync(key)&&Buffer.from(read(key).trim(),'hex').readBigUInt64LE()===BigInt(search)
      })
      assert.ok(item,'未找到匹配的 '+lib+' 构建指纹')
      const library=path.join(deps,'lib'+lib+'-'+item.split('-').at(-1)+'.rlib')
      assert.ok(fs.existsSync(library),'本轮缺少可链接的 '+lib)
      return '--extern='+lib+'='+library
    })
    return {variant,flags:['--edition=2024','-C','opt-level=1','-C','debuginfo=0','-L','dependency='+deps,...external,...extra]}
  })
}
function check(){
  const source=identities(),nodes=apps(),builds=dependencies()
  if(!builds.length){
    assert.ok(!strict&&!Object.hasOwn(process.env,'STUDIO_IAB_OLD_APP')&&!Object.hasOwn(process.env,'STUDIO_IAB_NEW_APP'),'实节点验证需要明确的引擎编译目录')
    console.log('仅身份表：30 → 37 源码重放及两个允许组合通过；未链接正式依赖，未运行节点绑定测试。')
    return
  }
  const trial=makeTrial('iab-identity')
  const launch=(exe,args,dir)=>{
    const result=cp.spawnSync(exe,args,{cwd:dir,windowsHide:true,encoding:'utf8',timeout:75000})
    assert.equal(result.status,0,'离线身份验证失败：'+(result.stderr||result.error?.message||'未完成').slice(-340))
    return result.stdout.trim()
  }
  for(const {variant,flags}of builds){
    const dir=path.join(trial,variant),bin=path.join(dir,'engine/bin')
    fs.mkdirSync(bin,{recursive:true})
    fs.writeFileSync(path.join(dir,'trial.flag'),'c20-IAB-isolated',{flag:'wx'})
    fs.writeFileSync(path.join(dir,'studio_iab.rs'),source,{flag:'wx'})
    fs.writeFileSync(path.join(dir,'guard.rs'),guard,{flag:'wx'})
    const exe=path.join(bin,variant==='official'?'codex-studio-native.exe':'codex-studio-app-server.exe')
    launch('rustc.exe',[...flags,'guard.rs','-o',exe],dir)
    recordTestProgram(exe)
    const result=launch(exe,[...nodes.values()],dir)
    assert.ok(result.includes((nodes.size*2)+' 组实际节点'),'实际节点检查次数不符')
    console.log(variant==='official'?'官方端':'备用端','· 真实编译依赖 ·',nodes.size?[...nodes.keys()].map(i=>i?'新版实节点':'旧版实节点').join('、'):'未提供实节点',result)
  }
}

const guard=String.raw`//! 在合成安装目录内调用补丁中的真实校验函数。节点只作为只读字节，不启动插件或浏览器。
#![allow(dead_code)]
#[path = "studio_iab.rs"]
mod iab;

use codex_config::{McpServerConfig, McpServerTransportConfig};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

const PLUGIN: &str = "unified-computer-use@openai-bundled";
const SURFACES: &str = "CUA_REPL_ENABLED_SURFACES";
const BACKENDS: &str = "BROWSER_USE_AVAILABLE_BACKENDS";
const LEGAL: [(&str, &str, &str); 2] = [
    (
        "26.1218.6710.0",
        "d98ac5f5b85e76103f81706838c31a6efb944c6ae358f1cfad10b2970bbdf912",
        "26.1218.51550",
    ),
    (
        "26.1218.14179.0",
        "616b57398349bc3585363302bf6033517cb80a796fa4b2ee545b9415c12f2fd4",
        "26.1218.102019",
    ),
];

fn fixture(program: &Path) -> Value {
    json!({"command":program,"args":["--require-browser-access"],"enabled":true,
    "enabled_tools":["js","js_reset","turn_ended"],"env":{
        "CUA_REPL_ENABLED_SURFACES":"browser,desktop","BROWSER_USE_AVAILABLE_BACKENDS":"iab,chrome,edge"
    }})
}
fn admit(input: &Value, home: &Path, path: &Path, plugin: &str) -> Option<iab::LaunchVerifier> {
    let mut policy: McpServerConfig = serde_json::from_value(input.clone()).expect("合成设置无效");
    let mut expected = policy.clone();
    let answer = iab::narrow(home, path, plugin, "cua_repl", &mut policy);
    if answer.is_some() {
        let McpServerTransportConfig::Stdio { env: Some(env), .. } = &mut expected.transport else {
            panic!("错误的环境类型")
        };
        env.insert(SURFACES.into(), "browser".into());
        env.insert(BACKENDS.into(), "iab".into());
    }
    assert_eq!(policy, expected, "除收窄为内置网页以外不应修改任何策略");
    answer
}
fn main() {
    let this = std::env::current_exe().unwrap();
    let dir = this.ancestors().nth(3).unwrap();
    assert_eq!(
        fs::read(dir.join("trial.flag")).expect("缺少试验标志"),
        b"c20-IAB-isolated"
    );
    let home = dir.join("home");
    let app = dir.join("app");
    let manifest = app.join("studio-version.json");
    let bin = app.join("resources/cua_node/bin/node_repl.exe");
    let roots = LEGAL.map(|v| {
        home.join("plugins/cache/openai-bundled/unified-computer-use")
            .join(v.2)
    });
    for root in &roots {
        fs::create_dir_all(root).unwrap();
    }
    fs::create_dir_all(bin.parent().unwrap()).unwrap();
    fs::write(&bin, "仅测试核验".as_bytes()).unwrap();
    let standard = fixture(&bin);
    let set = |a: usize, b: usize| {
        let meta = json!({"version":LEGAL[a].0,"sha256":LEGAL[b].1,"source":"official-msix-x64"});
        fs::write(&manifest, serde_json::to_vec(&meta).unwrap()).unwrap();
    };
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let mut count = 0;
    let mut real = 0;
    for app_version in [0usize, 1] {
        for package in [0usize, 1] {
            set(app_version, package);
            for plugin in [0usize, 1] {
                let launch = admit(&standard, &home, &roots[plugin], PLUGIN);
                let allowed = app_version == package && app_version == plugin;
                assert_eq!(launch.is_some(), allowed, "版本、包、插件需要整组一致");
                count += 1;
                if let Some(check) = launch {
                    fs::write(&bin, b"not-a-binary").unwrap();
                    assert!(check(bin.to_str().unwrap()).is_none());
                    let fake = fs::OpenOptions::new().write(true).open(&bin).unwrap();
                    fake.set_len(28_991_280).unwrap();
                    drop(fake);
                    assert!(check(bin.to_str().unwrap()).is_none(), "同长度替换必须拦截");
                    assert!(check(dir.join("other.exe").to_str().unwrap()).is_none());
                    for source in &args {
                        let real_bin = source.join("resources/cua_node/bin/node_repl.exe");
                        let stamp: Value = serde_json::from_slice(
                            &fs::read(source.join("studio-version.json")).unwrap(),
                        )
                        .unwrap();
                        let index = LEGAL
                            .iter()
                            .position(|m| {
                                stamp["version"] == m.0
                                    && stamp["sha256"] == m.1
                                    && stamp["source"] == "official-msix-x64"
                            })
                            .expect("未识别的测试来源");
                        fs::copy(&real_bin, &bin).expect("只允许复制到合成目录");
                        let lock = check(bin.to_str().unwrap());
                        assert_eq!(
                            lock.is_some(),
                            index == app_version,
                            "内置节点须绑定同版本对应原件"
                        );
                        if lock.is_some() {
                            assert!(
                                fs::OpenOptions::new().write(true).open(&bin).is_err(),
                                "校验后不允许并发写入"
                            );
                        }
                        drop(lock);
                        if index != app_version {
                            set(index, index);
                            assert!(
                                check(bin.to_str().unwrap()).is_none(),
                                "注册后换包不能借用旧凭证"
                            );
                            set(app_version, package);
                        }
                        real += 1;
                    }
                }
            }
        }
    }
    for i in [0usize, 1] {
        set(i, i);
        let rejected = |v: Value| assert!(admit(&v, &home, &roots[i], PLUGIN).is_none());
        for (key, value) in [
            ("enabled", json!(false)),
            ("enabled_tools", json!(["js", "unknown"])),
            ("enabled_tools", json!(["js_reset"])),
            ("disabled_tools", json!(["js"])),
            ("args", json!([])),
            ("args", json!(["--require-browser-access", "extra"])),
            ("env_vars", json!(["CUA_REPL_ENABLED_SURFACES"])),
            ("env_vars", json!(["browser_use_available_backends"])),
            ("command", json!(dir.join("other.exe"))),
        ] {
            let mut sample = standard.clone();
            sample[key] = value;
            rejected(sample);
        }
        for (k, val) in [
            (BACKENDS, "chrome"),
            (SURFACES, "desktop"),
            (BACKENDS, "iab,"),
            (SURFACES, "browser, desktop"),
            ("browser_use_available_backends", "iab"),
        ] {
            let mut value = standard.clone();
            value["env"][k] = json!(val);
            rejected(value);
        }
        assert!(admit(&standard, &home, &roots[i], "unified-computer-use@other").is_none());
        let mut v: McpServerConfig = serde_json::from_value(standard.clone()).unwrap();
        v.environment_id = "remote-demo".into();
        assert!(iab::narrow(&home, &roots[i], PLUGIN, "cua_repl", &mut v).is_none());
        for meta in [
            json!({}),
            json!({"version":LEGAL[i].0,"sha256":LEGAL[i].1,"source":"other"}),
            json!({"version":"unknown","sha256":LEGAL[i].1,"source":"official-msix-x64"}),
            json!({"version":LEGAL[i].0,"sha256":LEGAL[i].1.to_ascii_uppercase(),"source":"official-msix-x64"}),
        ] {
            fs::write(&manifest, serde_json::to_vec(&meta).unwrap()).unwrap();
            rejected(standard.clone());
        }
    }
    fs::remove_file(&bin).expect("测试节点副本清理失败");
    let checked = if real > 0 {
        "已验证换包后旧凭证失效。"
    } else {
        "未提供实节点，未验证换包后的实际绑定。"
    };
    println!(
        "严格网页身份：{count} 组注册、{real} 组实际节点、同长度替换与权限收窄通过。{checked}"
    );
}
`
check()
