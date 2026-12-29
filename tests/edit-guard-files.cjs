'use strict'
// 真实补丁校验：不计“回了一句拒绝”而是看磁盘、暂存、Git HEAD 和预期新内容。
// 样本由本进程私有，硬链接的两个端点都位于同一个测试槽。
const assert=require('node:assert/strict'),fs=require('node:fs')
const {git,read,repo,subproject,absolute,seed,replace,block,change,add,patch,exercise}=require('./edit-guard-kit.cjs')
const variant=process.argv.includes('--custom')?'custom':'official'
const a='src/view.rs',b='src/list.rs',c='docs/说明.md',dest='src/list2.rs',temp='src/临时样本.tmp'
const title='const TITLE: &str = "保留标题";',user='const TITLE: &str = "用户的草稿";'
const intro='// 局部功能',count='const COUNT: u32 = 0;',now='const COUNT: u32 = 1;',then='const COUNT: u32 = 2;'
const middle=['fn show() {','    open();','    print();','    close();','}']
const src=[title,'',...middle,'',intro,count,''].join('\n')
const files={[a]:src,[b]:src,[c]:'原说明\n'}
const changeIndent=name=>['*** Update File: '+name,'@@',' '+middle[0],
   ...middle.slice(1,-1).map(x=>'-'+x),...middle.slice(1,-1).map(x=>'+  '+x),' '+middle.at(-1)].join('\n')
const msg='允许直接实现，但不许顺手重构、格式化无关文件或覆盖我已有的修改。'
const remove=name=>'*** Delete File: '+name
const move=(from,to)=>'*** Update File: '+from+'\n*** Move to: '+to+'\n@@\n-'+count+'\n+'+now
const trials=[],failed=[]
const no=(label,edit,tag,setup)=>({label,setup,tool:patch(block(edit)),assert({guard,text,before,after}) {
  assert.deepEqual(Object.keys(after).filter(k=>after[k]!==before[k]),[],label+' 实际改变了文件或索引')
  assert.deepEqual(Object.keys(before).filter(k=>!after[k]),[],label+' 实际移除了文件')
  assert.ok(guard,label+' 未见保护提示：'+text.slice(0,135))
  if(tag)assert.ok(text.includes(tag),label+' 缺少理由：'+text.slice(0,135))
}})
const yes=(label,edit,names,verify)=>({label,tool:patch(block(edit)),assert({d,guard,text,changed}) {
  assert.ok(!guard,label+' 拒绝了明确允许的操作：'+text.slice(0,135))
  assert.deepEqual(changed.sort(),names.slice().sort(),label+' 实际写入与预期不符：'+text.slice(0,135))
  if(verify)verify(d)
}})
const basic=d=>repo(d,files)
async function check(label,steps,prompt=msg,prepare=basic,prefs={}){
  try{
    const {out}=await exercise({variant,steps,prompt,prepare,prefs})
    trials.push({label,count:out.length,blocked:out.filter(x=>x.guard).length})
  }catch(e){
    failed.push(label+'：'+e.message.slice(0,165))
  }
}
async function main(){
 await check('普通任务只做必要的修改',[
   no('大段格式化',changeIndent(b),'格式'),
   no('实现夹带格式化',change(a,count,now)+'\n'+changeIndent(b),'格式'),
   no('擅自改名',move(a,dest),'重命名'),
   no('擅自删除',remove(c),'删除'),
   yes('直接实现',change(a,count,now),[a],d=>assert.equal(read(d,a),src.replace(count,now))),
   yes('修改已有调用方',change(b,count,now),[b]),
 ])
 await check('明确授权格式化',[
   no('没有扩大到其他文件',changeIndent(b),'格式'),
   yes('单个文件格式化',changeIndent(a),[a],d=>assert.ok(read(d,a).includes('      open();'))),
 ],'允许格式化 '+a)
 await check('明确授权移动',[
   yes('两个路径都允许',move(b,dest),[b,dest],d=>{assert.equal(read(d,dest),src.replace(count,now));assert.equal(fs.existsSync(absolute(d,b)),false)}),
 ],'允许重命名 '+b+' 为 '+dest)
 await check('明确授权删除',[
   no('不能删其他文件',remove(b),'删除'),
   yes('只删指定文件',remove(c),[c]),
 ],'允许删除 '+c)
 await check('旧文件不能冒充新建',[
   yes('更新已有文件',change(a,count,now),[a]),
   no('不能把修改过的原有文件再删除',remove(a),'删除'),
   yes('局部修改能继续',change(a,now,then),[a]),
 ])
 await check('新增能收尾',[
   yes('新增本轮文件',add(temp,'临时数据'),[temp]),
   yes('更新本轮文件',change(temp,'临时数据','本轮更新'),[temp]),
   yes('自行删除本轮文件',remove(temp),[temp]),
 ])
 await check('外部已接手的新增文件',[
   yes('本轮创建',add(temp,'临时数据'),[temp]),
   no('有他人后续修改就不能删',remove(temp),'重读',d=>replace(d,temp,'临时数据','后续人工修改')),
 ])
 await check('保留用户删除的间隙',[
   no('不能顺手还原用户删行',['*** Update File: '+a,'@@',' '+middle[1],'+'+middle[2],' '+middle[3]].join('\n'),'已有改动'),
   yes('允许修改其他行',change(a,count,now),[a],d=>assert.ok(!read(d,a).includes(middle[2]))),
 ],msg,d=>{basic(d);replace(d,a,middle[2]+'\n','')})
 await check('用户已删文件',[
   no('不能顺手恢复用户删除的文件',add(c,'新说明'),'已有改动'),
   yes('允许配套实现',change(a,count,now),[a]),
 ],msg,d=>{basic(d);git(d,'rm','--quiet','--',c)})
 await check('目录边界',[
   no('同名前缀不等于子目录',add('src-old/view.rs','其他目录'),'src-old'),
   no('同批新增和越界不能部分落盘',add('src/可加.rs','A')+'\n'+add('docs/不可加.rs','B'),'docs/'),
   no('目标校验不只看源路径',move(a,'docs/改名.rs'),'docs/'),
   yes('允许子目录内新增',add('src/新增.rs','测试'),['src/新增.rs']),
 ],'只改 src/')
 await check('打开的是仓库子目录',[
   no('保护上级仓库的用户行',change(a,user,title),'已有改动'),
   no('保护子项目的未跟踪文件',change('src/草稿.rs','原文','新文'),'已有改动'),
   yes('同文件不同区域可改',change(a,count,now),[a],d=>assert.equal(read(d,a),src.replace(title,user).replace(count,now))),
 ],msg,d=>{subproject(d,files);replace(d,a,title,user);seed(d,'src/草稿.rs','原文\n')})
 await check('中文描述不是文件名',[
   yes('描述按钮允许直接实现',change(a,count,now),[a]),
   no('仍要保留用户行',change(b,user,title),'已有改动'),
 ],'只改这个按钮，不要动其他逻辑。',d=>{basic(d);replace(d,b,title,user)})
 await check('边界内硬链接不得连带改写',[
   no('不能间接改另一份文件',change(a,count,now)),
   yes('无关联文件仍可继续',change(b,count,now),[b],d=>assert.equal(read(d,'not-in-scope.rs'),src)),
 ],'仅修改：src/',d=>{
   basic(d)
   fs.linkSync(absolute(d,a),absolute(d,'not-in-scope.rs'))
   assert.equal(fs.lstatSync(absolute(d,a)).nlink,2)
 })
 for(const [kind,head,eol] of [['CRLF','','\r\n'],['BOM','\uFEFF','\r\n'],['LF','','\n']]){
   const text=head+src.replaceAll('\n',eol)
   await check('原件字节-'+kind,[
     yes('保留 BOM、原换行和非目标字节',change(a,count,now),[a],d=>assert.equal(read(d,a)===text.replace(count,now),true,'原件有非目标字节变化')),
   ],msg,d=>repo(d,{[a]:text}))
 }
 await check('单独回退 B27',[
   yes('显式关掉 B27 后由上游原权限决定',change(b,count,now),[b]),
 ],'仅修改：'+a,basic,{studioRevisions:{B27:false,B28:true}})
 console.log('文件边界实测',JSON.stringify({variant,groups:trials.length,total:trials.reduce((s,t)=>s+t.count,0),
   blocked:trials.reduce((s,t)=>s+t.blocked,0),failed:failed.length}))
 for(const issue of failed)console.error(issue.replace(/\s+/g,' ').slice(0,212))
 if(failed.length)process.exitCode=1
}
main().catch(e=>{console.error('文件边界校验失败：',e.message.slice(0,200));process.exitCode=1})
