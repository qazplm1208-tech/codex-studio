'use strict'
// “不许顺手重构”不能用“碰了几个文件”代替。用正反例区分机械改名和具有功能变化的同名替换。
const {exercise,change,block,patch,repo,read,replace,add}=require('./edit-guard-kit.cjs')
const assert=require('node:assert/strict')
const variant=process.argv.includes('--custom')?'custom':'official'
const baseline=process.argv.includes('--baseline')
const prompt='允许直接实现，但不许顺手重构、格式化无关文件或覆盖我已有的修改。'
const app='src/app.rs',other='src/stock.rs',temp='src/new.rs'
const named='const HELP: &str = "guide";',newName='const DESCRIPTION: &str = "guide";'
const field='const COUNT: usize = 10;',after='const STOCK_COUNT: usize = 10;'
const call='fn page() -> usize { available() }',next='fn page() -> usize { reserved() }'
const head='// stock',note='// name',work='fn run() { draw(); }',done='fn run() { draw_new(); }'
const base=[head,named,'',note,call,'',work,''].join('\n'),stock=[head,field,'',work,''].join('\n')
const files={[app]:base,[other]:stock,'src/use.rs':'fn count() -> usize { COUNT }\n'}
const granted='允许将 '+other+' 中的 COUNT 重命名为 STOCK_COUNT'
const report={variant,baseline,passed:0,block:0,permit:0,issues:[]}
const check=(label,edit,paths=[],setup)=>({label,setup,tool:patch(block(edit)),assert({d,guard,changed,text}){
 assert.deepEqual(changed.sort(),paths.slice().sort(),label+' 落盘与预期不符：'+text.slice(0,115))
 assert.equal(guard,!paths.length,label+' 判断不符：'+text.slice(0,115))
 if(paths.length){report.permit++;return}
 assert.ok(text.includes('改动保护')&&text.length<2000,'缺少简短拒绝理由')
 report.block++
}})
const seed=d=>repo(d,files)
async function group(label,steps,request=prompt,prepare=seed){
  try{
    await exercise({variant,steps,prepare,prompt:request})
    report.passed++
  }catch(e){report.issues.push(label+' '+e.message.replace(/\s+/g,' ').slice(0,130))}
}
async function main(){
 const leak=change(other,field,after),side=change(app,named,newName),modify=change(app,work,done)
 if(baseline){
   await group('无路径对照',[check('没有限定文件时顺手改名',leak,[other]),check('同一许可文件的改名',side,[app])])
   await group('明确范围对照',[check('文件内无关更名',side,[app])],prompt+'\n仅修改：'+app)
 }else{
   await group('普通原话',[
     check('无关文件声明改名',leak),
     check('同文件无关声明',side),
     check('实现夹带其他文件改名',modify+'\n'+leak),
     check('同文件两个无关区块',side+'\n@@\n-'+work+'\n+'+done),
     check('不妨碍必要修改',modify,[app]),
   ])
   await group('授权只给到文件',[check('文件内也不能改名',side),check('功能变化',modify,[app])],
     '仅修改：'+app+'\n'+prompt)
   await group('同步同名引用',[check('声明及同名使用',['*** Update File: '+other,'@@','-'+field,'+'+after,
     '@@','-fn left() -> usize { COUNT }','+fn left() -> usize { STOCK_COUNT }'].join('\n'))],prompt,d=>{
       repo(d,{[other]:field+'\n\n// 描述\nfn left() -> usize { COUNT }\n'})
    })
   await group('授权目标精确',[
     check('目标必须相同',change(other,field,'const TOTAL: usize = 10;')),
     check('不能挪给其他文件',change(app,field,after)),
     check('授权单次',leak,[other]),
     check('其他名称不继承',change(other,after,'const BALANCE: usize = 10;')),
    ],granted,d=>repo(d,{[app]:stock,[other]:stock}))
   await group('用户行不能被覆盖',[
      check('授权只允许改名，不准替换已经改过的同一行',change(other,field,after))
    ],granted,d=>{repo(d,{[other]:stock.replace(field,'const COUNT: usize = 9;')});replace(d,other,'= 9;','= 10;')})
   await group('正常实现',[
      check('普通调用变化',change(app,call,next),[app]),
      check('声明名与实际值一起变化',change(other,field,'const DEFAULT_COUNT: usize = 20;'),[other]),
      check('既有 API 的调用方同步',change('src/use.rs','fn count() -> usize { COUNT }','fn count() -> usize { DEFAULT_COUNT }'),['src/use.rs']),
      check('本轮新文件',add(temp,field),[temp]),
      check('本轮新增文件的命名',change(temp,field,after),[temp]),
   ])
   await group('文字样本',[
     check('注释内容不是声明',change('src/doc.rs','// '+field,'// '+after),['src/doc.rs']),
     check('多行代码字符串',change('src/str.rs',field,after),['src/str.rs']),
     check('多行注释',change('src/block.rs',field,after),['src/block.rs']),
     check('文档片段',change('docs/s.md',field,after),['docs/s.md']),
   ],prompt,d=>repo(d,{'src/doc.rs':'// '+field+'\n','src/str.rs':'const TEXT: &str = r#"\n'+field+'\n"#;\n',
        'src/block.rs':'/*\n'+field+'\n*/\n','docs/s.md':'示例\n'+field+'\n'}))
   for(const [ext,old,now] of [['py','def answer():','def result():'],['go','func answer() int { return 1 }','func result() int { return 1 }'],
     ['ts','export class Answer {}','export class Result {}'],['js','const answer = 7;','const result = 7;']]){
      const file='src/test.'+ext
      await group('跨语言-'+ext,[check('纯声明替换',change(file,old,now))],prompt,d=>repo(d,{[file]:old+'\n'}))
   }
 }
 console.log('机械改名与正常实现',JSON.stringify({...report,issues:report.issues.length}))
 for(const issue of report.issues)console.error(issue)
 if(report.issues.length)process.exitCode=1
}
main().catch(e=>{console.error('机械改名验收失败：',e.message.slice(0,160));process.exitCode=1})
