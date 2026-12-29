'use strict'
const crypto=require('node:crypto'),assert=require('node:assert/strict')
function websocket(server,reply,frames,errors,hint=''){
let connectionId=0
// 测试用标准 WebSocket 文本帧。上限 8 MiB，不接受非回环连接或任何外部请求。
function send(socket,type,body){
 const bytes=Buffer.from(body),large=bytes.length>=126
 assert.ok(bytes.length<65536)
 const head=large?Buffer.from([128|type,126,bytes.length>>8,bytes.length&255]):Buffer.from([128|type,bytes.length])
 socket.write(Buffer.concat([head,bytes]))
}
server.on('upgrade',(req,socket,head)=>{
 if(socket.remoteAddress!=='127.0.0.1'||!req.url.endsWith('/responses')){socket.destroy();return}
 const channel=++connectionId
 frames.add(socket);socket.on('error',()=>{});socket.once('close',()=>frames.delete(socket))
 const accept=crypto.createHash('sha1').update(req.headers['sec-websocket-key']+'258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest('base64')
 socket.write('HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: '+accept+'\r\n'+(hint?'openai-model: '+hint+'\r\n':'')+'\r\n')
 let remaining=head,segments=[]
 socket.on('data',chunk=>{
   try{
    remaining=Buffer.concat([remaining,chunk])
    while(remaining.length>=2){
      const opcode=remaining[0]&15,last=!!(remaining[0]&128),mask=remaining[1]&128
      let length=remaining[1]&127,offset=2
      if(length===126){if(remaining.length<4)return;length=remaining.readUInt16BE(2);offset=4}
      else if(length===127){if(remaining.length<10)return;length=Number(remaining.readBigUInt64BE(2));offset=10}
      assert.ok(mask&&length<=8*1024*1024)
      if(remaining.length<offset+length+4)return
      const key=remaining.subarray(offset,offset+4)
      offset+=4
      const part=Buffer.from(remaining.subarray(offset,offset+length))
      for(let i=0;i<part.length;i++)part[i]^=key[i%4]
      remaining=remaining.subarray(offset+length)
      if(opcode===8){socket.end();return}
      if(opcode===9){send(socket,10,part);continue}
      if(opcode===10)continue
      segments.push(part);if(!last)continue
      const text=Buffer.concat(segments).toString('utf8');segments=[]
      const body=JSON.parse(text)
      if(body.type!=='response.create')continue
      reply(body,d=>send(socket,1,JSON.stringify(d)),channel)
    }
   }catch(e){errors.push(e.name);socket.destroy()}
 })
})

}
module.exports={websocket}
