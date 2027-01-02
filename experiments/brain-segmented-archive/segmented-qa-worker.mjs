// QA-only worker: seed native fixture or suspend at exact crash boundaries.
// No production UI imports this module.
import {nativeAdapter} from './archive-worker.mjs';
import {SegmentedTransport} from './segmented-transport.mjs';
const a=(v,m)=>{if(!v)throw Error(m)};
self.onmessage=async({data})=>{
 try{
  const {obrainBytes,obrainModuleUrl,brainBytes,seed,scope,epoch,phase,text}=data;
  const u=new URL(obrainModuleUrl,self.location.href);a(u.origin===self.location.origin&&u.pathname==='/assets/obrain_web.js','same-origin Obrain required');
  const obrain=await import(u.href);await obrain.default({module_or_path:obrainBytes});
  const native=nativeAdapter((await WebAssembly.instantiate(brainBytes)).instance.exports);
  const root=await navigator.storage.getDirectory();
  await navigator.locks.request('iris-segmented-context/'+scope,{ifAvailable:true},async lock=>{
   a(lock,'QA archive lock unavailable');
   const hooks=phase?{[phase]:async()=>{self.postMessage({ok:true,suspended:phase});await new Promise(()=>{})}}:{};
   const t=new SegmentedTransport({obrain,native,scope,epoch,name:'iris-context-'+scope,root,maxOpen:6,hooks});
   try{
    if(seed){
     const s=seed.snapshots.find(x=>x.phase==='initial');a(s.head.scope===scope&&s.head.context_epoch===epoch,'seed scope mismatch');
     a(!await t.slots.read(),'fixture must use fresh segmented namespace');
     const l=await t.createSegment(s.head,seed.records.slice(0,s.head.version),s.buckets,null);
     await t.slots.publish(null,s.head,l.file);
     self.postMessage({ok:true,head:s.head,seeded:true});
    }else{
     await t.open([]);const result=await t.turn(text);
     self.postMessage({ok:true,result});
    }
   }finally{t.close()}
  });
 }catch(e){self.postMessage({ok:false,error:String(e.message||e)})}
};
