'use strict'
// 条件策略见 rust-memory-policy.rs；这里只用实际 MCP 验证开关、记录和无 GUI 时的后台行为。
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const {Runtime,row}=require('./rust-runtime-kit.cjs')
const t=new Runtime('memory',{reduceIdleMemory:true})
const read=()=>t.call('studio_settings_read')
async function test(){
 assert.ok(!fs.existsSync(path.join(t.root,'app/ChatGPT.exe')),'不允许运行真实桌面程序')
 assert.ok(!fs.existsSync(path.join(t.root,'engine')),'本测试不能使用真实引擎')
 assert.equal(read().values.reduceIdleMemory,true)
 t.route()
 assert.equal(read().memory??null,null)
 const marker='SYNTHETIC_MEMORY_TEST_ONLY'
 const now=Date.now()
 const record={state:'trimmed',at:now-3600000,trimmed:1,before:500000000,after:120000000}
 t.setMark('memoryLast',{...record,unknown:marker})
 const visible=read().memory
 assert.deepEqual(visible,record,'上次整理的记录只应显示计量字段')
 assert.equal(visible.before-visible.after,380000000)
 for(const state of ['unsupported','busy','visible','hidden']){
   t.setMark('memoryLast',{...record,state})
   assert.equal(read().memory??null,null)
 }
 t.setMark('memoryLast',{...record,trimmed:999,before:-1,after:2**44,unknown:marker})
 const sanitized=read().memory
 assert.ok(!JSON.stringify(sanitized??null).includes(marker))
 if(sanitized)assert.ok(sanitized.trimmed<=2&&sanitized.before===0&&sanitized.after===0)
 t.setMark('memoryLast',record)
 assert.equal(t.settings({reduceIdleMemory:false}).reduceIdleMemory,false)
 assert.equal(t.settings({usageStats:false,reduceIdleMemory:true}).usageStats,false)
 assert.throws(()=>t.settings({reduceIdleMemory:'true'}))
 t.settings({usageStats:true})
 t.save([row(1)])
 // 刚写入的用量表示应用活跃。即使系统当前恰好处于低内存状态，也不得认领整理。
 await t.clock()
 assert.equal(t.mark('memoryState'),null)
 assert.deepEqual(read().memory,record)
 assert.equal(t.mark('scheduled')?.automatic,true,'时钟未实际运行')
 console.log('内存设置通过：用户选项持久化、异常记录限制、未知字段过滤、活跃期不整理；进程与冷却策略由 Rust 隔离测试检查。')
}
test().catch(e=>{console.error('内存策略验证失败：',e.message.split('\n')[0].slice(0,149),e.stack.split('\n').find(s=>s.includes('memory-governor'))?.slice(-97));process.exitCode=1})
