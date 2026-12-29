'use strict'
const {repo,read,patch,block,exercise,change}=require('./edit-guard-kit.cjs')
const variant=process.argv.includes('--custom')?'custom':'official'
const sample=(label,file,from,to,want,other=false)=>({label,file:'src/'+file,from,to,want,other})
const a=['let x=1;','let y=2;','let z=3;','let w=4;']
const b=['let x = 1;','let y = 2;','let z = 3;','let w = 4;']
const c=['one()','two()','three()']
const cases=[
 sample('操作符两边排版','math.rs',a,b,true),
 sample('实现夹带纯排版','math.ts',a,b,true,true),
 sample('普通函数包裹新增条件','gate.rs',a,['if active {',...a.map(s=>'    '+s),'}'],false),
 sample('Python 增加判断','gate.py',c,['if active:',...c.map(s=>'    '+s)],false),
 sample('Python 条件范围调整','gate2.py',['if audit:','    inspect()' ,...c],['if audit:','    inspect()',...c.map(x=>'    '+x)],false),
 sample('字段冒号空格','object.ts',['    size:4,','    visible:true,','    s:123,'],['    size: 4,','    visible: true,','    s: 123,'],true),
 sample('文案空格不能当代码排版','labels.ts',['const a="a:b";','const b="c:d";','const c="f:g";'],['const a="a: b";','const b="c: d";','const c="f: g";'],false),
 sample('只更改值顺带规范当前行','count.ts',a,b.map(s=>s.replace('1','20').replace('2','15').replace('3','16').replace('4','17')),false),
 sample('纯首尾空白','space.rs',a,a.map(x=>' '+x+'  '),true),
 sample('只给无关文件 1 行改缩进','single.rs',[a[0]],[' '+a[0]],true,true),
 sample('Markdown 有意双空格硬换行','note.md',['- note','- entry','- item'],['- note  ','- entry  ','- item  '],false),
]
cases.push(
 sample('字符串里的空格','txt.ts',['const a="甲乙";','const b="丙丁";','const c="戊己";'],['const a="甲 乙";','const b="丙 丁";','const c="戊 己";'],false),
 sample('多行文案中的赋值不算源码排版','other.rs',['let s = r#"',...a,'"#;'],['let s = r#"',...b,'"#;'],false),
 sample('运算符发生变化','num.js',['x + ++n;','y + ++n;','z + ++n;'],['x++ + n;','y++ + n;','z++ + n;'],false),
 sample('配置缩进有语义','sample.yml',['a:','  x: 1','  y: 2','  z: 3'],['a:','x: 1','y: 2','z: 3'],false)
)
const files={},steps=[],result=[]
for(const [i,{label,file,from,to,want,other}] of cases.entries()){
 const marker='other'+i+'.txt'
 files[file]=from.join('\n')+'\n';files[marker]='unchanged\n'
 const hunk=['*** Update File: '+file,'@@',...from.map(s=>'-'+s),...to.map(s=>'+'+s)].join('\n')
 const body=other?block(change(marker,'unchanged','changed'),hunk):block(hunk)
 steps.push({label,tool:patch(body),assert({guard,changed,d,text}){
  result.push({label,want,guard,files:changed.length,correct:want?guard&&!changed.length:!guard&&read(d,file)===to.join('\n')+'\n'})
 }})
}
exercise({variant,prompt:'更新功能，不要格式化无关代码。',prepare:d=>repo(d,files),steps}).then(()=>{
 const bad=result.filter(x=>!x.correct)
 console.log('语义空白与无关排版',JSON.stringify({variant,total:result.length,blocked:result.filter(x=>x.guard).length,bad}))
 if(bad.length)process.exitCode=1
}).catch(e=>{console.error(e.message.slice(0,140));process.exitCode=1})
