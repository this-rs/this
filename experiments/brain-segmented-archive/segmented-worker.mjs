// Production candidate transport only. Distinct namespace from #690 journal;
// never migrates/compacts/deletes an existing archive or V417/V419 journal.
import {nativeAdapter} from './archive-worker.mjs';
import {SegmentedTransport} from './segmented-transport.mjs';
const a=(v,m)=>{if(!v)throw Error(m)};
let transport=null,releaseLock=null,lockTask=null,queue=Promise.resolve();
async function init({brainBytes,obrainBytes,obrainGlue,obrainModuleUrl,scope,epoch,legacy}){
 a(self.navigator?.locks,'Web Locks indisponible : archive segmentée désactivée');
 a(typeof scope==='string'&&/^[a-zA-Z0-9._-]{1,128}$/.test(scope),'scope local invalide');
 const native=nativeAdapter((await WebAssembly.instantiate(brainBytes)).instance.exports);
 let obrain;
 if(obrainModuleUrl){
  const u=new URL(obrainModuleUrl,self.location.href);
  a(u.origin===self.location.origin&&u.pathname==='/assets/obrain_web.js'&&!u.search&&!u.hash,'Module Obrain non accordé');
  obrain=await import(u.href);await obrain.default({module_or_path:obrainBytes});
 }else{
  const glueUrl=URL.createObjectURL(new Blob([obrainGlue],{type:'text/javascript'}));
  try{obrain=await import(glueUrl);await obrain.default({module_or_path:obrainBytes})}finally{URL.revokeObjectURL(glueUrl)}
 }
 const root=await self.navigator.storage.getDirectory();
 let ok,fail;const ready=new Promise((r,j)=>{ok=r;fail=j});
 lockTask=self.navigator.locks.request('iris-segmented-context/'+scope,{ifAvailable:true},async lock=>{
  if(!lock){fail(Error('Archive déjà ouverte dans un autre onglet'));return}
  try{
   transport=new SegmentedTransport({obrain,native,scope,epoch,name:'iris-context-'+scope,root,maxOpen:6});
   ok(await transport.open(legacy));
   await new Promise(r=>releaseLock=r);
  }catch(e){fail(e)}finally{transport?.close();transport=null}
 }).catch(fail);
 return ready;
}
self.onmessage=({data:{id,op,args={}}})=>{
 queue=queue.then(async()=>{
  try{
   let r;if(op==='init')r=await init(args);
   else if(op==='turn'){a(transport,'archive non ouverte');r=await transport.turn(args.text)}
   else if(op==='head'){a(transport,'archive non ouverte');r=transport.head}
   else if(op==='close'){releaseLock?.();await lockTask;r={status:'closed'}}
   else throw Error('Action non accordée');
   self.postMessage({id,ok:true,result:r});
  }catch(e){self.postMessage({id,ok:false,error:String(e.message||e)})}
 });
};
