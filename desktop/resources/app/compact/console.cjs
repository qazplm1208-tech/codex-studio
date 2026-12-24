'use strict'
const fs=require('node:fs'),path=require('node:path'),os=require('node:os')
const {createInterface}=require('node:readline/promises')
const cp=require('./checkpoint.cjs')
const hist=require('./history.cjs')
const {parse,present,collect}=require('./usage.cjs')
const root=path.resolve(__dirname,'../../../..')
const home=process.env.CODEX_HOME||path.join(os.homedir(),'.codex')
const local=path.join(process.env.LOCALAPPDATA,'CodexPinned-0.177.4')
const folder=path.join(local,'live-compact')
function options(){
 try{return JSON.parse(fs.readFileSync(path.join(root,'live-compact.json'),'utf8').replace(/^\uFEFF/,''))}
 catch{throw Error('无法读取 Studio 的本机设置。')}
}
async function resume(ask){
 const cfg=options()
 if(cfg.checkpointResume===false){console.log('精简续接已关闭；仍可从原窗口使用完整历史。');return}
 const {catalog,rows}=cp.records(home,process.env.CODEX_SQLITE_HOME||home)
 if(!rows.length){console.log('没有可续接的本机会话。');return}
 console.log('\n# 任务续接 · 已有会话不变，不自动调用模型')
 let offset=0,row
 for(;;){
   rows.slice(offset,offset+12).forEach((r,i)=>console.log((offset+i+1)+'. '+r.tid.slice(0,12)+' · '+new Date(r.updated_at*1000).toLocaleString('zh-CN')+' · '+cp.clean(r.name||r.title||path.basename(r.cwd||'')||'未命名',68)))
   const id=(await ask('序号 / 匿名编号 / N 下一页 / P 上一页 / 回车返回：')).toLowerCase()
   if(!id)return
   if(['n','p'].includes(id)){
    offset=id==='n'?(offset+12<rows.length?offset+12:0):Math.max(0,offset-12)
    continue
   }
   if(/^[1-9]\d{0,6}$/.test(id))row=rows[Number(id)-1]
   else if(/^[0-9a-f]{8,32}$/.test(id)){
     const k=hist.resolveId(catalog,id)
     row=rows.find(r=>r.tid.startsWith(k))
   }
   if(row)break
   console.log('未找到此编号，请重新选择。')
 }
 let data,vault
 try{
   try{vault=cp.store(folder)}catch{console.log('加密缓存暂不可用，仅从已有历史提取。')}
   data=await cp.snapshot(home,row,vault)
 }catch{
   console.log('暂时无法提取本机记录。')
   if(await ask('输入 1 打开完整会话，其他输入返回：')==='1')await cp.open(root,row.id,home)
   return
 }finally{vault?.close()}
 const advice=cp.recommend(data.state,cfg)
 console.log('上次记录距今 '+advice.minutes+' 分钟，上一响应上下文约 '+data.state.input.toLocaleString('zh-CN')+' Token。')
 if(data.cached)console.log('本次使用之前已保存在本机的加密快照，可能不是最新进度。')
 if(data.state.interrupted)console.log('末轮可能还在运行或已经中断。请先核对旧窗口的任务状态。')
 console.log(advice.suggestLight?'长时间中断且上下文较大，可以对照后选择精简续接。':'建议打开完整原会话，继续复用已有上下文。')
 const allowConfirmed=!!(data.state.interrupted&&data.lastConfirmed)
 const pick=await ask('1 完整原会话（默认） / 2 预览最新摘录'+(allowConfirmed?' / 3 上次已确认记录':'')+' / 0 取消：')
 if(pick==='0')return
 if(!pick||pick==='1'){await cp.open(root,row.id,home);return}
 if(pick!=='2'&&!(allowConfirmed&&pick==='3'))throw Error('选择无效，未创建新会话。')
 const note=cp.render(data,{confirmed:pick==='3'})
 console.log('\n'+note+'\n')
 console.log('仅在本机创建一条可见的新会话，不调用模型。你下次在新会话中发送消息时，以上内容会随上下文提交。原会话不变。')
 if(await ask('检查内容无误后，输入“确认”创建并打开；其他输入取消：')!=='确认')return
 const fresh=await cp.create({root,home,directory:folder,record:row,note,confirm:true})
 console.log('新会话已保存，编号 '+hist.key('thread',fresh).slice(0,12)+'。若未自动定位，可在原版窗口查找“接续 · ”。')
 await cp.open(root,fresh,home)
}
async function show(args){console.log('\n'+present(await collect(parse(['--merged',...args])))+'\n')}
async function usage(ask){
 await show(['--today'])
 while(ask){
   console.log('1 今日  2 昨日  3 近 7 天  4 近 30 天  5 自定义日期  6 查询会话  7 缓存异常  8 任务续接  9 更新状态  0 退出')
   const selected=await ask('选择：')
   if(!selected||selected==='0')return
   try{
    const preset={1:['--today'],2:['--yesterday'],3:['--days','7'],4:['--days','30'],7:['--issues']}
    if(Object.hasOwn(preset,selected))await show(preset[selected])
    else if(selected==='5')await show(['--from',await ask('开始日期 YYYY-MM-DD：'),'--to',await ask('结束日期 YYYY-MM-DD：')])
    else if(selected==='6'){
     const id=await ask('匿名会话编号：'),days=await ask('最近几天，默认 7：')||'7'
     const mode=await ask('1 按轮（含子代理） / 2 逐请求 / 3 异常：')
     await show(['--thread',id,'--days',days,'--family',mode==='2'?'--requests':mode==='3'?'--issues':'--turns'])
    }else if(selected==='8')await resume(ask)
    else if(selected==='9'&&await require('../update-status.cjs').menu(root,local,ask))return
   }catch(e){console.log(/^[\u4e00-\u9fff]/.test(e.message)?e.message:'本机操作未完成，原有数据不受影响。')}
 }
}
async function main(){
 const prompt=!process.env.STUDIO_USAGE_NO_PAUSE&&(process.argv.includes('--interactive')||process.stdin.isTTY&&process.stdout.isTTY)?createInterface({input:process.stdin,output:process.stdout}):null
 const ask=prompt?async q=>(await prompt.question(q)).trim():null
 try{
   const kind=process.argv[2]
   if(kind==='resume'){if(!ask)throw Error('请从开始菜单打开“接续任务”。');await resume(ask)}
   else if(kind==='updates')await require('../update-status.cjs').menu(root,local,ask)
   else await usage(ask)
 }finally{prompt?.close()}
}
if(require.main===module)main().catch(e=>{console.error(/^[\u4e00-\u9fff]/.test(e.message)?e.message:'工具无法启动，请检查本地配置和记录。');process.exitCode=1})
module.exports={resume,usage}
