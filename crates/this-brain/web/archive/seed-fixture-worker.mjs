// Isolated browser QA only. No production operation seeds an existing archive.
import {ArchiveTransport} from './archive-worker.mjs';
self.onmessage=async({data})=>{
 try{
  const {obrainBytes,obrainModuleUrl,projection}=data;
  const url=new URL(obrainModuleUrl,self.location.href);
  if(url.origin!==self.location.origin||url.pathname!=='/assets/obrain_web.js'||url.search||url.hash)throw Error('Local Obrain module required');
  const obrain=await import(url.href);await obrain.default({module_or_path:obrainBytes});
  const initial=projection.snapshots.find(s=>s.phase==='initial');
  const h=initial.head;const name='iris-context-'+h.scope+'.opfs';
  const t=new ArchiveTransport({obrain,native:()=>{throw Error('fixture cannot answer')},scope:h.scope,epoch:h.context_epoch,name});
  t.db=await obrain.Base.ouvrir(name);
  if(t.readHead())throw Error('fixture namespace must be empty');
  t.putRecords(h,projection.records.slice(0,h.version));t.putCheckpoint(h,initial.buckets);
  t.db.creer_noeud(['ContextHead'],JSON.stringify({scope:h.scope,version:h.version,payload:JSON.stringify(h)}));
  t.db.persister();t.close();self.postMessage({ok:true,head:h});
 }catch(e){self.postMessage({ok:false,error:String(e.message||e)})}
};
