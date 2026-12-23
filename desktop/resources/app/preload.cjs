const {contextBridge,ipcRenderer,webUtils}=require('electron')
contextBridge.exposeInMainWorld('studio',{
 call:(op,data)=>ipcRenderer.invoke('call',op,data),
 event:fn=>ipcRenderer.on('notice',(_,message)=>fn(message)),
 window:action=>ipcRenderer.send('window',action),
 drop:files=>ipcRenderer.invoke('call','dropped',Array.from(files,f=>webUtils.getPathForFile(f)))
})
