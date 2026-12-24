'use strict'
// 临时库只含合成数据。重复投影可复用已验证预览，写后检查与主动回读始终核验原件。
const path=require('node:path'),fs=require('node:fs'),assert=require('node:assert/strict')
const dir=path.join(process.env.LC_RUN_ROOT,'desktop/resources/app/compact')
const {Vault,hash}=require(path.join(dir,'vault.cjs'))
const {TextBank}=require(path.join(dir,'context-input.cjs'))
const tmp=path.join(__dirname,'.tmp')
fs.mkdirSync(tmp,{recursive:true})
const db=new Vault(fs.mkdtempSync(path.join(tmp,'preview-')))
try{
 const thread='preview_local_0001',id='local_foo',ref='delta:10000000000000000000'
 const raw='用于复核的工具结果。'.repeat(1200),digest=hash(raw)
 const doc={raw,text:raw,id,digest,name:'read_file'},meta={id,index:0,round:1,bytes:Buffer.byteLength(raw),signature:digest.slice(0,32)}
 const bank=new TextBank()
 let verifies=0
 const unpack=db.decode.bind(db)
 db.decode=row=>{verifies++;return unpack(row)}
 db.write(thread,doc,'delta','原预览',ref)
 assert.equal(verifies,1,'写后必须通过原文核验')
 const row=text=>bank.hydrate({thread,round:1,rows:[{...meta,text}]},true).rows[0]
 const check=r=>bank.lookup(db,thread,r,digest)
 assert.equal(check(row(raw)).preview,'原预览')
 assert.equal(verifies,2)
 assert.equal(check(row()).preview,'原预览')
 assert.equal(verifies,2,'未变动的预览应复用最近一次核对')
 assert.ok(db.read(thread,{target:ref,limit:1}).text.includes(raw.slice(0,200)))
 assert.equal(verifies,3,'主动回读不允许复用预览')
 const old=db.archiveRow(thread,id,digest)
 const replace=data=>db.set('UPDATE archive SET payload=? WHERE thread=? AND ref=?',data,thread,ref)
 // 另一个合法进程更新预览后，必须重新读取新版。
 replace(db.pack({raw,preview:'最新预览'},thread+'/'+ref))
 assert.equal(check(row()).preview,'最新预览')
 assert.equal(verifies,4)
 // 模拟磁盘文件不完整：缓存不能掩盖读取失败。
 replace(old.payload.slice(0,7))
 assert.throws(()=>check(row()))
 assert.throws(()=>db.read(thread,{target:ref}))
 assert.equal(verifies,6)
 replace(old.payload)
 assert.equal(check(row()).preview,'原预览')
 assert.equal(verifies,7)
 assert.equal(bank.lookup(db,'preview_local_0002',row(),digest),null)
 assert.deepEqual(bank.hydrate({thread:'preview_local_0002',round:1,rows:[meta]},true).need,[0])
 const fullBytes=bank.bytes
 assert.ok(fullBytes>meta.bytes)
 bank.clearThread(thread)
 assert.equal(bank.bytes,0)
 assert.deepEqual(bank.hydrate({thread,round:1,rows:[meta]},true).need,[0])
 console.log('预览复核通过：写后、主动回读、其他进程更新、原件不完整、跨会话隔离和容量释放。')
}finally{db.close()}
