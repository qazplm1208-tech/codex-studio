'use strict'
// 通过正式 apply_patch 验证局部编辑保留原始字节，含无尾换行、BOM、混合换行和现有未提交行。
const {read,repo,replace,seed,block,change,exercise,patch}=require('./edit-guard-kit.cjs')
const assert=require('node:assert/strict')
const variant=process.argv.includes('--custom')?'custom':'official'
const file='src/count.txt',line='count=5',now='count=6',edited='title=个人已经修改',prior='title=keep'
const stats={variant,cases:0,ok:0,errors:[]}
const item=(name,original,from,to,expected,option={})=>({name,original,from,to,expected,...option})
const tasks=[]
for(const [tag,eol] of [['LF','\n'],['CRLF','\r\n']]){
 const tail=prior+eol+line+eol+'// last'
 const bom='\uFEFF'+line+eol+prior+eol
 tasks.push(item(tag+' 中间行改动保留原件末尾',tail,line,now,tail.replace(line,now)))
 tasks.push(item(tag+' 现有用户尾行',tail,line,now,tail.replace(line,now).replace('// last','// 用户修改'),{before:d=>replace(d,file,'// last','// 用户修改')}))
 tasks.push(item(tag+' 保留 BOM',bom,line,now,bom.replace(line,now),{presentBom:true}))
 tasks.push(item(tag+' 阅读隐藏 BOM 后首行仍可改',bom,line,now,bom.replace(line,now),{reread:true,via:'code'}))
 tasks.push(item(tag+' 终端识别补丁保留末行',tail,line,now,tail.replace(line,now),{via:'shell'}))
 tasks.push(item(tag+' 代码模式终端同样保留末行',tail,line,now,tail.replace(line,now),{via:'nested'}))
 tasks.push(item(tag+' 插入后原末行需要分隔',tail,line,now,tail+eol+'// new line',
    {edit:'*** Update File: '+file+'\n@@\n // last\n+// new line'}))
 tasks.push(item(tag+' 关闭 B27 使用原行为',tail,line,now,tail.replace(line,now)+eol,{rollback:true}))
 tasks.push(item(tag+' 当前用户行改动仍保留',tail+eol,line,now,tail.replace(line,now).replace(prior,edited)+eol,
   {before:d=>replace(d,file,prior,edited)}))
}
const mixed=prior+'\n'+line+'\r\n// keep\r\n// tail\n'
tasks.push(item('混合换行只换目标数值',mixed,line,now,mixed.replace(line,now)))
tasks.push(item('空白行与尾空格','\t\n  \n'+line+'\n// 尾空白  \n',line,now,'\t\n  \n'+now+'\n// 尾空白  \n'))
tasks.push(item('无仓库没有读过时不整份改写',line+'\n',line,now,line+'\n',{deny:true,noGit:true}))
tasks.push(item('无仓库先读再修改',line+'\n',line,now,now+'\n',{reread:true,noGit:true}))
tasks.push(item('用户改变了无仓库文件',line+'\n',line,now,edited+'\n'+line+'\n',{deny:true,noGit:true,reread:true,
  inject:d=>replace(d,file,line,edited+'\n'+line)}))
async function test(row){
  const readBack={name:'studio_read',args:{paths:[file]}}
  const steps=[]
  if(row.reread)steps.push({label:'读原件',tool:readBack,assert({text}){assert.ok(text.includes(line))}})
  steps.push({label:'定点编辑',setup:row.inject,tool:patch(block(row.edit||change(file,row.presentBom?'\uFEFF'+row.from:row.from,row.to)),row.via),
    assert({d,guard,text,changed}){
      const actual=read(d,file)
      if(row.deny){
        assert.ok(guard&&changed.length===0,'保护未生效')
      }else if(guard||changed.length!==1){
        throw Error('非目标改动或没有落盘：'+text.slice(0,88))
      }
      if(actual!==row.expected){
        if(actual.replace(/\r?\n$/,'')===row.expected)throw Error('意外添加尾换行')
        if('\uFEFF'+actual===row.expected)throw Error('意外移除 BOM')
        if(actual.replace(/\r\n/g,'\n')===row.expected.replace(/\r\n/g,'\n'))throw Error('意外变更换行格式')
        throw Error('包含其他非目标字节变化')
      }
    }})
  await exercise({variant,prefs:row.rollback?{studioRevisions:{B27:false}}:{},prompt:'只更新计数，不改其他内容。',prepare(d){
    if(row.noGit)seed(d,file,row.original)
    else repo(d,{[file]:row.original})
    if(row.before)row.before(d)
  },steps})
}
async function main(){
 for(const row of tasks){
  try{stats.cases++;await test(row);stats.ok++}
  catch(e){stats.errors.push(row.name+'：'+e.message.split('\n')[0].slice(0,92))}
 }
 console.log('原件字节实测',JSON.stringify(stats))
 if(stats.errors.length)process.exitCode=1
}
main().catch(e=>{console.error('文件完整性实测失败',e.message.slice(0,150));process.exitCode=1})
