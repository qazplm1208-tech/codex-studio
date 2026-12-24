'use strict'
// 仅本机命令行维护工具。默认只返回统计信息和版本，不展示对话或原始输出。
const path=require('node:path'),fs=require('node:fs')
const {Compact}=require('./controller.cjs')
const {isThread}=require('./vault.cjs')
const root=path.resolve(__dirname,'../../../..')
const store=path.join(process.env.LOCALAPPDATA,'CodexPinned-0.177.4')
const [command='status',thread,extra,from]=process.argv.slice(2)
async function run(){
 if(!['status','check','rollback','list','read','find','pause','resume','compact'].includes(command))throw Error('支持 status、check、rollback、list、read、find、pause、resume、compact')
 if(!['status','check','rollback'].includes(command)&&!isThread(thread))throw Error('请提供有效的会话 ID')
 if(thread&&!isThread(thread))throw Error('会话 ID 格式不正确')
 const c=new Compact(root,store,()=>{})
 try{
   if(command==='check'||command==='rollback')await c.update(command==='check'?'manual':'rollback')
   else if(['list','find','read'].includes(command)){
      if((command==='find'||command==='read')&&!extra)throw Error('请提供查询词或原文编号')
      const items=await c.action({kind:command,id:thread,query:command==='find'?extra:'',target:extra,offset:Number(from)||1,start:Math.max(0,(Number(extra)||1)-1)})
      console.log(JSON.stringify(items,null,2));return
   }else if(command!=='status')await c.action({kind:command,id:thread})
   const s=c.status(thread)
   let session='尚未记录启动状态'
   try{const info=JSON.parse(fs.readFileSync(path.join(c.home,'runtime.json'),'utf8'));session=(info.client==='official'?'官方界面 · ':'自制界面 · ')+info.runtime+' · '+info.at}catch{}
   console.log(JSON.stringify({
       最近启动:session,本地策略:s.version.active,最近检查:s.version.checked?new Date(s.version.checked).toLocaleString('zh-CN'):null,
       自动更新:s.options.autoUpdate,更新状态:s.version.status,上个版本:s.version.previous,模式:s.options.mode,
       归档记录:s.stats.count,原文字节:s.stats.bytes,入站归档:s.stats.ingress,完整重复:s.stats.repeats,连续重复块:s.stats.overlaps,逐行增量:s.stats.deltas,按需加载:s.options.lazyInputs,用量统计:s.options.usageStats,本地小切:s.stats.cut,阶段折叠:s.stats.folds,
       原文容量上限MB:s.options.maxMB,全部原文用量MB:Number(((s.stats.allBytes||0)/1048576).toFixed(2)),
       估算缩短Token按归档去重:s.stats.saved,当前会话:thread?{暂停:s.paused,回读:s.reads,整理已排队:s.forced,最近处理:s.last,最近模型用量:s.usage}:undefined,
       错误:s.error||undefined
   },null,2))
   if(s.error||((command==='rollback'||command==='check')&&s.version.failed))process.exitCode=1
 }finally{c.close()}
}
run().catch(e=>{console.error(/^[\u4e00-\u9fff]/.test(e.message)?e.message:'操作未完成，请检查当前用户的本地归档和可用空间。');process.exitCode=1})
