'use strict'
require('node:fs').mkdirSync(require('node:path').join(__dirname,'.tmp'),{recursive:true})
// 本地生成的统计行不含真实账号或会话。验证去重、跨日、子代理、后台压缩和筛选。
const path=require('node:path'),fs=require('node:fs'),assert=require('node:assert/strict')
const root=path.resolve(process.env.LC_RUN_ROOT||path.resolve(__dirname,'..'))
const {parse,collect,present}=require(path.join(root,'desktop/resources/app/compact/usage.cjs'))
const dir=fs.mkdtempSync(path.join(__dirname,'.tmp/usage-')),logs=path.join(dir,'usage-v1')
fs.mkdirSync(logs)
const d='2026-12-23'
const dt=s=>+new Date(s)
const one={v:1,at:dt(d+'T00:00:00'),thread:'a'.repeat(32),turn:'b'.repeat(32),root:'c'.repeat(32),response:'d'.repeat(32),client:'official',role:'main',model:'gpt-6.3-astra',effort:'persistent',kind:'sample',input:12000,cached:10000,write:2000,output:420,reasoning:110,total:12420,template:'v2',tier:'default',build:'0.177.4-c1',incomplete:false}
const agent={...one,at:one.at+1,role:'agent',thread:'2'.repeat(32),turn:'3'.repeat(32),response:'4'.repeat(32),client:'custom',input:3000,cached:2400,write:0,total:3420,effort:'high',incomplete:true}
const cold={...one,at:one.at+2,kind:'compact',response:'5'.repeat(32),input:8100,cached:0,write:0,total:8520}
const bg={...cold,at:one.at+3,kind:'background',response:'6'.repeat(32),input:20000,cached:19500,total:20420}
const dayBefore={...one,at:one.at-1,response:'7'.repeat(32)}
const file=(day,key)=>path.join(logs,'usage-'+day+'-'+key.repeat(32)+'.jsonl')
function save(file,data){fs.writeFileSync(file,data.map(x=>JSON.stringify(x)).join('\n')+'\n')}
save(file(d,'c'),[one,one,agent,cold,bg,{...agent,input:-1},{...one,cached:20000}, {field:'无关内容'}])
fs.appendFileSync(file(d,'c'),'{"partial":')
save(file('2026-12-22','b'),[dayBefore])
save(file(d,'d'),[bg,{...one,at:dt('2026-12-24T00:00:00'),response:'8'.repeat(32)}])
async function test(){
 const r=await collect(parse(['--date',d,'--turns']),dir)
 assert.equal(r.总计.请求,4);assert.equal(r.总计.输入,43100)
 assert.equal(r.总计.缓存读取,31900);assert.equal(r.总计.缓存写入,2000);assert.equal(r.总计.未命中输入,11200)
 assert.equal(r.总计.缓存命中率百分比,+(31900/43100*100).toFixed(4))
 assert.equal(r.总计.其中推理,440);assert.equal(r.总计.输出,1680)
 assert.equal(r.总计.合计,44780)
 assert.equal(r.总计.不完整响应,1)
 assert.equal(r.压缩合计.请求,2);assert.equal(r.压缩合计.输入,28100)
 assert.equal(r.按执行者.find(x=>x.执行者==='子代理').请求,1)
 assert.equal(r.按轮次.length,2);assert.equal(r.会话数,2)
 assert.equal(r.忽略重复,2);assert.equal(r.忽略异常,4)
 assert.equal(r.零命中压缩样本.length,1)
 assert.equal(r.按请求类型.find(x=>x.类型==='后台压缩').请求,1)
 assert.equal((await collect(parse(['--date',d,'--thread','aaaaaaaa']),dir)).总计.请求,3)
 assert.equal((await collect(parse(['--date',d,'--days','2']),dir)).总计.请求,5)
 assert.equal((await collect(parse(['--date','2026-12-21']),dir)).总计.缓存命中率百分比,null)
 for(const bad of [['--days','0'],['--thread','../../evil'],['--date','2026-02-29'],['--days','400'],['--date','昨日']])assert.throws(()=>parse(bad))
 const str=present(r)
 for(const marker of ['后台压缩','缓存写入','未命中','子代理','输入','逐轮明细'])assert.ok(str.includes(marker))
 assert.ok(!str.includes(one.thread)&&!str.includes('无关内容'))
 console.log('合成数据测试通过。4 条唯一响应，跨进程重复 2 条，异常 4 条。按日、逐轮、子代理、档位和加权命中率均正确。')
}
test().catch(e=>{console.log('用量核对失败',e.message.slice(0,157),e.stack.split('\n')[1]);process.exitCode=1})
