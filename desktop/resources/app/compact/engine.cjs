'use strict'
const fs=require('node:fs'),path=require('node:path')
const {newQuickJSWASMModuleFromVariant}=require('quickjs-emscripten-core')
const variant=require('@jitl/quickjs-wasmfile-release-sync').default
const modules=['settings.js','plan.js','penro-estimators.js','penro-presets.js','penro-rates.js','penro-policy.js','penro-ingress.js']
const allowed=[...modules,'package.json','LICENSE','NOTICE','LICENSE-PENRO']
// 只在独立的 QuickJS 虚拟机中执行上游算法。它没有真实文件系统、网络、进程、主机对象或 Node 模块。
const facades={
 'node:path':'export const sep="/";export const resolve=v=>String(v);',
 'node:fs':'export function realpathSync(v){return String(v)}',
 'shadow.js':'export function shadowDirectory(){return "/studio-shadow"}',
 'penro-vault.js':'export function archive(){};export const validId=id=>typeof id==="string"&&id.length<256;'
}
let wasm
const runtime=()=>wasm??=(newQuickJSWASMModuleFromVariant(variant))
class Planner{
 static async open(directory,verified){
   const vm=(await runtime()).newContext()
   const planner=new Planner(vm)
   try{
    const sources={...facades}
    for(const name of modules) sources[name]=verified?verified.get(name).toString('utf8'):fs.readFileSync(path.join(directory,name),'utf8')
    sources['adapter.js']=fs.readFileSync(path.join(__dirname,'policy-adapter.mjs'),'utf8')
    vm.runtime.setMemoryLimit(64*1024*1024)
    vm.runtime.setMaxStackSize(1024*1024)
    vm.runtime.setInterruptHandler(()=>Date.now()>planner.deadline)
    vm.runtime.setModuleLoader(key=>{
      const name=key.replace(/^\.\//,'')
      if(!Object.hasOwn(sources,name))throw Error('不允许加载外部模块')
      return sources[name]
    })
    planner.exec('globalThis.process=Object.freeze({env:Object.freeze({})});globalThis.Buffer=Object.freeze({byteLength:s=>unescape(encodeURIComponent(s)).length})')
    planner.exec('import { decide } from "./adapter.js";globalThis.decide=decide;','module')
    return planner
   }catch(e){planner.close();throw e}
 }
 constructor(vm){this.vm=vm;this.deadline=0}
 exec(code,type='global'){
   this.deadline=Date.now()+1200
   const result=this.vm.evalCode(code,'studio.js',{type})
   if(result.error){
     const err=this.vm.dump(result.error);result.error.dispose()
     const failure=Error('隔离压缩策略未通过检查')
     failure.detail=(err.name||'Error')+' '+(err.message||'').slice(0,95)
     throw failure
   }
   result.value.dispose()
 }
 decide(data){
   const h=this.vm.newString(JSON.stringify(data))
   this.vm.setProp(this.vm.global,'inputJson',h);h.dispose()
   this.deadline=Date.now()+1250
   const op=this.vm.evalCode('JSON.stringify(decide(JSON.parse(inputJson)))')
   if(op.error){
     const e=this.vm.dump(op.error);op.error.dispose()
     const failure=Error('压缩策略执行失败，已保留原文')
     failure.detail=(e.name||'Error')+' '+(e.message||'').slice(0,100)
     throw failure
   }
   try{
      const text=this.vm.getString(op.value)
      if(text.length>1600000)throw Error('压缩决策过大')
      return JSON.parse(text)
   }finally{op.value.dispose()}
 }
 close(){if(this.vm?.alive)this.vm.dispose()}
}
module.exports={Planner,allowed,modules}
