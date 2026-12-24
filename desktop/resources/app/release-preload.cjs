'use strict'
const {ipcRenderer}=require('electron')
window.addEventListener('DOMContentLoaded',()=>{
 const format=number=>(number/1048576).toFixed(1)+' MiB'
 document.getElementById('cancel').addEventListener('click',()=>window.close())
 ipcRenderer.on('studio-release-progress',(_,version,bytes,total)=>{
  if(!Number.isSafeInteger(bytes)||!Number.isSafeInteger(total)||bytes<0||bytes>total||!total)return
  document.getElementById('title').textContent=bytes===total?'正在校验 SHA-256':'正在下载 '+version
  document.getElementById('meter').value=bytes/total
  document.getElementById('summary').textContent=format(bytes)+' / '+format(total)
  document.getElementById('percent').textContent=Math.floor(100*bytes/total)+'%'
 })
})
