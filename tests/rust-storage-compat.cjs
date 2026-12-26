'use strict'
// 只用于 c7 与 c10 的数据互通回归，正式程序从不加载此脚本。所有材料均为测试生成。
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const dir=fs.realpathSync.native(process.cwd())
assert.ok(fs.existsSync(path.join(dir,'storage-compat.fixture')))
const engine=path.resolve(process.env.STUDIO_STORAGE_C7)
const lib=path.join(engine,'desktop/resources/app')
assert.equal(require(path.join(lib,'package.json')).version,'0.177.4-c7')
const {snapshot,inspect,location}=require(path.join(lib,'backup.cjs'))
const cp=require(path.join(lib,'compact/checkpoint.cjs'))
const home=path.join(dir,'home'),root=path.join(dir,'Codex Studio'),sqlite=path.join(dir,'user-db')
const context=path.join(dir,'Local/CodexPinned-0.177.4/live-compact'),backup=location(root, path.join(dir,'Local'))
const mode=process.argv[2]
async function main(){
 const rows=cp.records(home,sqlite).rows
 assert.equal(rows.length,1)
 const rec=rows[0]
 if(mode==='v7'){
  const saved=await snapshot({home,root,sqlite,context,engine,dir:backup,keep:3,version:'0.177.4-c7'})
  assert.ok(saved.count>=3)
  const paths=require(path.join(lib,'compact/history.cjs')).rollouts(home,rec)
  if(!paths.length)throw Error('历史路径校验不通过，父目录相同：'+(path.dirname(rec.rollout_path).toLowerCase()===path.join(home,'sessions').toLowerCase())+'，文件存在：'+fs.existsSync(rec.rollout_path+'.zst'))
  const vault=cp.store(context)
  try{
   const value=await cp.snapshot(home,rec,vault)
   const note=cp.render(value,{confirmed:true})
   assert.ok(note.includes('已完成本机验收')&&!note.includes('不应显示'))
   fs.writeFileSync('v7-note.txt',note,{flag:'wx'})
  }finally{vault.close()}
 }else{
  assert.equal(mode,'v10')
  const entries=inspect(engine,backup)
  assert.equal(entries.length,2)
  const newest=entries.find(x=>x.version==='0.177.4-c10')
  assert.ok(newest&&inspect(engine,backup,newest.id,'verify').count>=3)
  const res=inspect(engine,backup,newest.id,'export')
  assert.equal(fs.readFileSync(path.join(res.target,'home/config.toml'),'utf8'),'新测试配置')
  const paths=require(path.join(lib,'compact/history.cjs')).rollouts(home,rec)
  if(!paths.length)throw Error('历史路径校验不通过，父目录相同：'+(path.dirname(rec.rollout_path).toLowerCase()===path.join(home,'sessions').toLowerCase())+'，文件存在：'+fs.existsSync(rec.rollout_path+'.zst'))
  const vault=cp.store(context)
  try{
   const value=await cp.snapshot(home,{...rec,rollout_path:path.join(home,'sessions/absent.jsonl')},vault)
   assert.equal(value.cached,true)
   assert.ok(cp.render(value,{confirmed:true}).includes('已完成本机验收'))
  }finally{vault.close()}
 }
}
main().catch(e=>{console.error('旧版存储回归失败：',e.message.slice(0,105),e.stack?.split('\n').find(s=>s.includes('rust-storage-compat'))?.slice(-53));process.exitCode=1})
