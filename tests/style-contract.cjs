'use strict'
// 对照用户可读的四段英文与引擎补丁。这里只解析项目内的默认模板，不读取任何用户配置或历史。
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto')
const read=name=>fs.readFileSync(path.join(__dirname,'..',name),'utf8').replace(/\r\n/g,'\n')
const hash=text=>crypto.createHash('sha256').update(text).digest('hex')
const patch=read('patches/21-conversation-style.patch')
const style=read('prompts/conversation.en.md').trim()
const extract=sign=>{
 const lines=patch.split('\n').filter(s=>s.startsWith(sign)&&/^\s*"instructions_template": /.test(s.slice(1)))
 assert.equal(lines.length,1,'只应改动一份默认基础指令')
 return JSON.parse('{'+lines[0].slice(1).trim().replace(/,$/,'')+'}').instructions_template
}
const previous=extract('-'),current=extract('+')
const notice=text=>'<model_instructions>\nThe following instructions replace the previous base instructions:\n\n'+text+'\n</model_instructions>'
const headings=['# Personality','## Writing style','## Conversation','## Final answer']
function world(text){
 const h=crypto.createHash('sha1').update('codex-world-state-fragment-v1\0')
 for(const part of ['developer',text]){
  const len=Buffer.alloc(8)
  len.writeBigUInt64BE(BigInt(Buffer.byteLength(part)))
  h.update(len).update(part)
 }
 return h.digest('hex')
}
function verify(){
 assert.equal(hash(previous),'82329262a8941d3a73de4a9b3166479c309a618899843dbaabffd5f892132316','c9 模板基准不符')
 const catalogDiff=patch.split('\ndiff --git ')[0]
 const edited=catalogDiff.split('\n').filter(l=>/^[+-](?![+-])/.test(l))
 assert.ok(edited.length===2&&edited.every(l=>/^[-+]\s*"instructions_template": /.test(l)),'模型目录只能替换默认基础指令')
 assert.deepEqual(style.match(/^#+ .+$/gm),headings)
 const pos=marker=>{
  assert.equal(previous.split(marker).length,2,'旧版章节标记缺失或重复：'+marker)
  return previous.indexOf(marker)
 }
 const end=style.indexOf('## Final answer\n')
 const expected=previous.slice(0,pos('# Personality\n'))+style.slice(0,end)
  +previous.slice(pos('## Intermediate commentary\n'),pos('## Final answer\n'))
  +style.slice(end)+'\n\n'+previous.slice(pos('## Writing for others\n'))
 assert.equal(hash(current),hash(expected),'补丁与四段原文不同，或改动了其他章节')
 for(const title of headings)assert.equal(current.split('\n').filter(l=>l===title).length,1,title+' 重复或缺失')
 for(const s of [previous,notice(previous)])assert.ok(patch.includes('"'+hash(s)+'"'),'旧版完整指令或替换通知缺少指纹')
 const history=read('crates/studio-rs/src/history.rs')
 for(const [text,v] of [[previous,'v2'],[current,'v3']])assert.ok(history.includes('"'+world(text)+'" => "'+v+'"'),'历史指令归类不符')
 console.log('四段英文逐字一致，原有进度、协作与工具章节未变。基础指令字节：',Buffer.byteLength(previous),'→',Buffer.byteLength(current))
}
function checkInput(input,expected=current){
 const texts=input.filter(i=>i.type==='message'&&i.role==='developer').flatMap(i=>i.content.map(c=>c.text))
 assert.equal(texts.filter(t=>t===expected).length,1,'默认或指定的基础指令必须完整且仅出现一次')
 const stale=[previous,current,notice(previous),notice(current)].filter(t=>t!==expected)
 assert.ok(!texts.some(t=>stale.includes(t)),'开发者消息中残留了其他版本或重复替换通知')
}
if(require.main===module)verify()
module.exports={previous,current,notice,world,checkInput}
