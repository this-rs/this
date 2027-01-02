/*
 * Experimental archive transport. Real Obrain Base.ouvrir/persister in a
 * dedicated Worker. One owner-local namespace and exclusive Web Lock.
 * Native hosted applications use ContextSession + this-harness RecoveryStore;
 * this browser adapter follows the same exact-head CAS invariant locally.
 * No external actions, no network fetch, no microphone/camera, no fallback LLM.
 */
const rows=(db,q,p)=>JSON.parse(p===undefined?db.executer(q):db.executer_avec_parametres(q,JSON.stringify(p))).lignes;
const canonical=x=>Array.isArray(x)?x.map(canonical):x&&typeof x==="object"?Object.fromEntries(Object.keys(x).sort().map(k=>[k,canonical(x[k])])):x;
const equal=(a,b)=>JSON.stringify(canonical(a))===JSON.stringify(canonical(b));
const compare=(a,b)=>a===b?0:a<b?-1:1;
const sorted=a=>[...a].sort(compare);
const assert=(x,msg)=>{if(!x)throw Error(msg)};
const key=(h)=>h.scope+'/'+h.version;
const role=(name)=>name.split('/')[0];
const enc=new TextEncoder,dec=new TextDecoder;
export function nativeAdapter(exports){
  assert(exports.native_input&&exports.native_turn&&exports.native_output_len,'ABI native absente');
  return (action,body={})=>{
    const b=enc.encode(JSON.stringify({op:'archive_worker',action,...body})),p=exports.native_input(b.length);
    assert(p,'lot native hors budget');
    new Uint8Array(exports.memory.buffer,p,b.length).set(b);
    const o=exports.native_turn(b.length),r=JSON.parse(dec.decode(new Uint8Array(exports.memory.buffer,o,exports.native_output_len())));
    if(r.error)throw Error(r.error);return r;
  };
}
export class ArchiveTransport {
  constructor({obrain,native,scope,epoch,name}){
    assert(/^[a-zA-Z0-9._-]{1,128}$/.test(scope),'namespace invalide');
    assert(Number.isSafeInteger(epoch)&&epoch>=0,'epoch invalide');
    this.obrain=obrain;this.native=native;this.scope=scope;this.epoch=epoch;this.name=name;this.db=null;this.head=null;
  }
  async open(legacy){
    this.db=await this.obrain.Base.ouvrir(this.name);
    const h=this.readHead();
    if(h){this.reopenNative(h);this.head=h;return {status:'opened',head:h}}
    // No implicit migration if the archived data is missing or malformed.
    // The existing legacy journal remains untouched at the caller.
    const m=this.native('migrate',{records:legacy,scope:this.scope,context_epoch:this.epoch});
    const p=m.projection;
    assert(p.head.scope===this.scope&&p.head.context_epoch===this.epoch,'migration hors portée');
    this.putRecords(p.head,p.records);
    this.putCheckpoint(p.head,p.buckets);
    this.db.creer_noeud(['ContextHead'],JSON.stringify({scope:this.scope,version:p.head.version,payload:JSON.stringify(p.head)}));
    // Full migration readback exactly once, not every hot turn.
    const actual=this.readProjection(p.head);
    assert(equal(actual,p),'migration relue divergente');
    this.db.persister();
    const readback=this.readCapsule(m.selector,p.head);
    assert(equal(readback.entries.map(x=>x.record),m.selector.entries.map(x=>x.record)),'migration capsule divergente');
    assert(equal(this.readHead(),p.head),'head migration non publié');
    this.head=p.head;return {status:'migrated',head:p.head,legacy_preserved:true};
  }
  readHead(){
    const a=rows(this.db,'MATCH (h:ContextHead) WHERE h.scope=$scope RETURN h.payload AS p,h.version AS version',{scope:this.scope});
    assert(a.length<=1,'plusieurs heads actifs');if(!a.length)return null;
    const h=JSON.parse(a[0][0]);
    assert(h.schema==='elun-resume-v1'&&h.scope===this.scope&&h.context_epoch===this.epoch&&h.version===Number(a[0][1]),'head invalide');
    return h;
  }
  putRecords(h,records){
    for(let i=0;i<records.length;i+=128){
      const batch=records.slice(i,i+128).map(r=>({key:h.scope+'/'+r.seq,scope:h.scope,seq:r.seq,payload:JSON.stringify(r),digest:r.digest}));
      assert(this.db.importer_noeuds('ArchiveEvent',JSON.stringify(batch))===batch.length,'archive partiellement écrite');
    }
  }
  putCheckpoint(h,buckets){
    const base=key(h);
    this.db.creer_noeud(['ArchiveCheckpoint'],JSON.stringify({key:base,scope:h.scope,version:h.version,payload:JSON.stringify(h)}));
    for(const b of buckets){
      const id=base+'/'+b.key;
      this.db.creer_noeud(['RhizomeBucket',role(b.key)],JSON.stringify({key:id,scope:h.scope,version:h.version,name:b.key,payload:JSON.stringify(b)}));
      this.db.executer_avec_parametres('MATCH (h:ArchiveCheckpoint),(b:RhizomeBucket) WHERE h.key=$head AND b.key=$bucket CREATE (h)-[:HAS_RHIZOME]->(b)',JSON.stringify({head:base,bucket:id}));
    }
    for(const b of buckets){
      const id=base+'/'+b.key;
      for(const dep of b.dependencies)this.db.executer_avec_parametres('MATCH (a:RhizomeBucket),(b:RhizomeBucket) WHERE a.key=$from AND b.key=$to CREATE (a)-[:DEPENDS_ON]->(b)',JSON.stringify({from:id,to:base+'/'+dep}));
      for(const seq of b.seq)this.db.executer_avec_parametres('MATCH (b:RhizomeBucket),(e:ArchiveEvent) WHERE b.key=$bucket AND e.key=$event CREATE (b)-[:REQUIRES_EVENT]->(e)',JSON.stringify({bucket:id,event:h.scope+'/'+seq}));
    }
  }
  readBatch(h,start,count){
    const end=Math.min(start+count,h.version);
    assert(Number.isSafeInteger(start)&&Number.isSafeInteger(end)&&end>start,'intervalle invalide');
    const a=rows(this.db,'MATCH (e:ArchiveEvent) WHERE e.scope=$scope AND e.seq >= $start AND e.seq < $end RETURN e.seq AS seq,e.payload AS payload ORDER BY seq',{scope:h.scope,start,end});
    assert(a.length===end-start,'archive manquante');
    return a.map(([seq,p],i)=>{let r=JSON.parse(p);assert(r.seq===start+i&&r.seq===Number(seq),'séquence invalide');return r});
  }
  readProjection(h){
    const records=[];for(let i=0;i<h.version;i+=128)records.push(...this.readBatch(h,i,128));
    const b=rows(this.db,'MATCH (h:ArchiveCheckpoint)-[:HAS_RHIZOME]->(b:RhizomeBucket) WHERE h.key=$key RETURN b.payload AS payload',{key:key(h)}).map(x=>JSON.parse(x[0])).sort((a,b)=>compare(a.key,b.key));
    assert(b.length===h.buckets,'index incomplet');
    return {head:h,records,buckets:b};
  }
  reopenNative(h){
    this.native('open_begin',{head:h});
    for(let i=0;i<h.version;i+=128)this.native('open_batch',{records:this.readBatch(h,i,128)});
    const r=this.native('open_finish');
    assert(equal(r.head,h),'rejeu durable invalide');
  }
  readCapsule(selector,head){
    assert(equal(selector.head,head),'selector STALE');
    const h=rows(this.db,'MATCH (h:ArchiveCheckpoint) WHERE h.key=$key AND h.scope=$scope RETURN h.payload AS p',{key:key(head),scope:head.scope});
    assert(h.length===1&&equal(JSON.parse(h[0][0]),head),'checkpoint Obrain divergent');
    const visited=new Set(),records=new Map(),index=[];
    let queue=['experience/frontier'];if(selector.subject)queue.push('knowledge/'+selector.subject);
    while(queue.length){const target=queue.pop();if(visited.has(target))continue;visited.add(target);
      const proof=selector.index.find(e=>e.bucket.key===target);assert(proof,'branche de preuve absente');
      const bucket=key(head)+'/'+target;
      const br=rows(this.db,'MATCH (h:ArchiveCheckpoint)-[:HAS_RHIZOME]->(b:RhizomeBucket) WHERE h.key=$head AND b.key=$bucket RETURN b.payload AS p',{head:key(head),bucket});
      assert(br.length===1,'bucket absent');const actual=JSON.parse(br[0][0]);
      const deps=rows(this.db,'MATCH (b:RhizomeBucket)-[:DEPENDS_ON]->(d:RhizomeBucket) WHERE b.key=$bucket RETURN d.name AS name',{bucket}).map(x=>x[0]);
      assert(equal(sorted(deps),sorted(actual.dependencies)),'arêtes de dépendance divergentes');queue.push(...deps);
      const rr=rows(this.db,'MATCH (b:RhizomeBucket)-[:REQUIRES_EVENT]->(e:ArchiveEvent) WHERE b.key=$bucket RETURN e.seq AS seq,e.payload AS payload',{bucket});
      assert(equal(rr.map(x=>Number(x[0])).sort((a,b)=>a-b),actual.seq),'records requis divergents');
      for(const [seq,p] of rr){const r=JSON.parse(p);assert(r.seq===Number(seq),'record divergence');records.set(r.seq,r)}
      index.push({bucket:actual,proof:proof.proof});
      assert(records.size<=64&&visited.size<=32,'capsule hors budget');
    }
    const entries=[...records.values()].sort((a,b)=>a.seq-b.seq).map(record=>{
      const proof=selector.entries.find(x=>x.record.seq===record.seq);assert(proof,'preuve record absente');return {record,proof:proof.proof}
    });
    return {...selector,head,entries,index};
  }
  async turn(text){
    const old=this.readHead();assert(equal(old,this.head),'head avancé : réouverture nécessaire');
    const request=this.native('selector',{text});
    const actual=this.readCapsule(request.selector,old);
    const delta=this.native('stage',{text,readback:actual});
    assert(equal(delta.expected,old),'publication STALE');
    try{
      // The Web Lock held by the dedicated worker serializes all writers.
      assert(equal(this.readHead(),old),'compare_and_swap refusé');
      this.putRecords(delta.next,delta.records);this.putCheckpoint(delta.next,delta.buckets);
      this.db.executer_avec_parametres('MATCH (h:ContextHead) WHERE h.scope=$scope AND h.version=$expected SET h.payload=$payload,h.version=$next',JSON.stringify({scope:this.scope,expected:old.version,payload:JSON.stringify(delta.next),next:delta.next.version}));
      assert(equal(this.readHead(),delta.next),'compare_and_swap non appliqué');
      this.db.persister();
      const reread=this.readCapsule(delta.readback_selector,delta.next);
      for(const r of delta.records)assert(reread.entries.some(x=>x.record.digest===r.digest),'delta non relu');
      const ack=this.native('commit',{token:delta.token,readback:reread,published_head:delta.next});
      assert(equal(ack.head,delta.next),'ACK divergent');
      this.head=ack.head;return {status:'committed',head:ack.head,receipt:delta.receipt};
    }catch(error){
      // Never rerun a possibly committed turn. Reload actual journal and
      // reconcile exact old/next head; preserve old legacy data regardless.
      this.head=null;
      this.db.free();this.db=await this.obrain.Base.ouvrir(this.name);
      const h=this.readHead();assert(h,'head perdu');
      this.reopenNative(h);
      if(equal(h,delta.next)){
        const actual=this.readCapsule(delta.readback_selector,h);
        const verified=this.native('verify_readback',{readback:actual});
        assert(verified.status==='verified'&&equal(verified.head,h),'capsule durable non vérifiée');
        for(const r of delta.records)assert(actual.entries.some(x=>x.record.digest===r.digest),'delta durable incomplet');
        this.head=h;
        return {status:'reconciled_committed',head:h,receipt:delta.receipt};
      }
      if(equal(h,old)){
        this.head=h;
        throw Error('Tour non publié ; journal précédent conservé : '+error.message);
      }
      throw Error('Head différent après reprise ; aucun nouveau tour exécuté.');
    }
  }
  close(){if(this.db){this.db.free();this.db=null}}
}
let transport=null,releaseLock=null,lockTask=null,queue=Promise.resolve();
async function init({brainBytes,obrainBytes,obrainGlue,obrainModuleUrl,scope,epoch,legacy}){
  assert(self.navigator?.locks,'Web Locks indisponible : archive désactivée');
  const native=nativeAdapter((await WebAssembly.instantiate(brainBytes)).instance.exports);
  // Inline glue is the existing page path. The exact CI-generated binding
  // has relative snippets, so load it from its verified same-origin asset URL.
  let obrain;
  if(obrainModuleUrl){
    const u=new URL(obrainModuleUrl,self.location.href);
    assert(u.origin===self.location.origin&&u.pathname==='/assets/obrain_web.js'&&!u.search&&!u.hash,'Module Obrain non accordé');
    obrain=await import(u.href);await obrain.default({module_or_path:obrainBytes});
  }else{
    const glueUrl=URL.createObjectURL(new Blob([obrainGlue],{type:'text/javascript'}));
    try{obrain=await import(glueUrl);await obrain.default({module_or_path:obrainBytes})}finally{URL.revokeObjectURL(glueUrl)}
  }
  let readyResolve,readyReject;const ready=new Promise((a,b)=>{readyResolve=a;readyReject=b});
  lockTask=self.navigator.locks.request('iris-context/'+scope,{ifAvailable:true},async lock=>{
    if(!lock){readyReject(Error('Archive déjà ouverte dans un autre onglet'));return}
    try{
      transport=new ArchiveTransport({obrain,native,scope,epoch,name:'iris-context-'+scope+'.opfs'});
      const result=await transport.open(legacy);readyResolve(result);
      await new Promise(r=>releaseLock=r);
    }catch(e){readyReject(e)}finally{transport?.close();transport=null}
  }).catch(readyReject);
  return ready;
}
if(typeof self!=='undefined'&&typeof self.postMessage==='function'){
  self.onmessage=({data:{id,op,args={}}})=>{
    queue=queue.then(async()=>{
      try{
        let r;if(op==='init')r=await init(args);
        else if(op==='turn'){assert(transport,'archive non ouverte');r=await transport.turn(args.text)}
        else if(op==='head'){assert(transport,'archive non ouverte');r=transport.head}
        else if(op==='close'){releaseLock?.();await lockTask;r={status:'closed'}}
        else throw Error('Action non accordée');
        self.postMessage({id,ok:true,result:r});
      }catch(e){self.postMessage({id,ok:false,error:String(e.message||e)})}
    });
  };
}
