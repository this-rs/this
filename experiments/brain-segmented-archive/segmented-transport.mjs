/*
 * Isolated segmented archive candidate. Reuse actual Obrain OPFS snapshots
 * but never persist the full historical graph for one new turn.
 * Immutable segment files + two tiny Obrain head slots, same backend.
 * Only the inactive redundant HEAD SLOT is recycled; no archive segment,
 * legacy journal or existing #690 store is deleted or compacted.
 * Dedicated worker must already hold exclusive, scope-specific Web Lock.
 * Native authoritative capsule/proofs are unchanged.
 */
const rows=(db,q,p)=>JSON.parse(p===undefined?db.executer(q):db.executer_avec_parametres(q,JSON.stringify(p))).lignes;
const sort=(a)=>[...a].sort((a,b)=>a===b?0:a<b?-1:1);
const canonical=x=>Array.isArray(x)?x.map(canonical):x&&typeof x==='object'?Object.fromEntries(Object.keys(x).sort().map(k=>[k,canonical(x[k])])):x;
const eq=(a,b)=>JSON.stringify(canonical(a))===JSON.stringify(canonical(b));
const a=(test,msg)=>{if(!test)throw Error(msg)};
const validName=s=>typeof s==='string'&&/^[a-zA-Z0-9._-]{1,240}$/.test(s);
const validHead=(head,scope,epoch)=>head?.schema==='elun-resume-v1'&&head.scope===scope&&head.context_epoch===epoch&&Number.isSafeInteger(head.version)&&head.version>0&&/^[0-9a-f]{64}$/.test(head.archive_head)&&/^[0-9a-f]{64}$/.test(head.records_root)&&/^[0-9a-f]{64}$/.test(head.index_root);
async function exists(root,name){try{await root.getFileHandle(name,{create:false});return true}catch(e){if(e.name==='NotFoundError'||e.code==='ENOENT')return false;throw e;}}
export class HeadSlots{
 constructor({obrain,root,prefix,scope,epoch}){this.obrain=obrain;this.root=root;this.prefix=prefix;this.scope=scope;this.epoch=epoch;}
 name(slot){return this.prefix+'-head-'+slot+'.opfs'}
 async readSlot(slot){
  const name=this.name(slot);
  if(!await exists(this.root,name))return null;
  let db;try{
   db=await this.obrain.Base.ouvrir(name);
   const v=rows(db,'MATCH (h:ContextHead) RETURN h.payload AS p');
   // Empty means no valid publication (e.g. interruption creating inactive slot).
   if(v.length===0)return null;
   a(v.length===1,'multiple heads in one slot');
   const p=JSON.parse(v[0][0]);
   a(p?.schema==='segmented-head/v1'&&p.scope===this.scope&&p.epoch===this.epoch&&p.slot===slot&&Number.isSafeInteger(p.generation)&&p.generation>=0&&validName(p.segment)&&validHead(p.head,this.scope,this.epoch),'head metadata invalid');
   return p;
  }finally{db?.free()}
 }
 async read(){
  const A=await this.readSlot('A'),B=await this.readSlot('B');
  if(A&&B&&A.generation===B.generation){a(eq(A.head,B.head)&&A.segment===B.segment,'equivocation same generation');return A;}
  return !A?B:!B?A:A.generation>B.generation?A:B;
 }
 async publish(expected,head,segment,hooks={}){
  const observed=await this.read();a(eq(observed,expected),'head CAS conflict');
  a(validHead(head,this.scope,this.epoch)&&validName(segment),'candidate head invalid');
  if(expected)a(head.version>expected.head.version,'nonmonotonic archive version');
  const slot=expected?.slot==='A'?'B':'A',generation=expected?expected.generation+1:0;
  a(Number.isSafeInteger(generation),'generation exhausted');
  const candidate={schema:'segmented-head/v1',scope:this.scope,epoch:this.epoch,slot,generation,segment,head};
  const inactive=await this.readSlot(slot);a(!inactive||!expected||inactive.generation<expected.generation,'inactive slot not older');
  // Safe only under the worker's exclusive Web Lock. This deletes a redundant
  // HEAD metadata copy, never any data segment. The prior active slot remains.
  if(await exists(this.root,this.name(slot)))await this.root.removeEntry(this.name(slot));
  await hooks.afterInactiveRemoved?.();
  let db;try{
   db=await this.obrain.Base.ouvrir(this.name(slot));
   db.creer_noeud(['ContextHead'],JSON.stringify({payload:JSON.stringify(candidate)}));
   await hooks.beforeHeadPersist?.();
   db.persister();
  }finally{db?.free()}
  await hooks.afterHeadPersist?.();
  const actual=await this.read();a(eq(actual,candidate),'published head reread differs');
  return actual;
 }
}
export class SegmentedTransport{
 constructor({obrain,native,scope,epoch,name,root,maxOpen=6,hooks={}}){
  a(validName(scope)&&validName(name)&&Number.isSafeInteger(epoch),'bad scope/name');
  this.obrain=obrain;this.native=native;this.scope=scope;this.epoch=epoch;this.prefix='segv1-'+name;this.root=root;this.maxOpen=maxOpen;this.hooks=hooks;
  this.slots=new HeadSlots({obrain,root,prefix:this.prefix,scope,epoch});this.cache=new Map();this.chain=[];this.pointer=null;this.head=null;
 }
 segmentName(h){return this.prefix+'-s-'+h.archive_head+'.opfs'}
 async segment(file){
  a(validName(file)&&file.startsWith(this.prefix+'-s-'),'foreign segment');
  if(this.cache.has(file)){const v=this.cache.get(file);this.cache.delete(file);this.cache.set(file,v);return v;}
  a(await exists(this.root,file),'referenced segment missing');
  const db=await this.obrain.Base.ouvrir(file);let link;
  try{
   const r=rows(db,'MATCH (s:SegmentLink) RETURN s.payload AS p');a(r.length===1,'segment link absent/duplicated');link=JSON.parse(r[0][0]);this.validateLink(link,file);
  }catch(e){db.free();throw e;}
  this.cache.set(file,{db,link});this.evict();return {db,link};
 }
 evict(){while(this.cache.size>this.maxOpen){const [k,v]=this.cache.entries().next().value;v.db.free();this.cache.delete(k)}}
 validateLink(l,file){
  a(l?.schema==='immutable-segment/v1'&&l.file===file&&l.scope===this.scope&&l.epoch===this.epoch&&validHead(l.head,this.scope,this.epoch)&&this.segmentName(l.head)===file,'segment link invalid');
  a(Number.isSafeInteger(l.first)&&Number.isSafeInteger(l.end)&&l.first>=0&&l.end===l.head.version&&l.end>l.first,'segment interval invalid');
  if(l.previous===null){a(l.first===0&&l.generation===0,'genesis mismatch');}
  else {a(validName(l.previous.file)&&validHead(l.previous.head,this.scope,this.epoch)&&l.previous.head.version===l.first&&l.previous.generation+1===l.generation,'parent link invalid')}
 }
 async buildChain(pointer){
  let linkPointer={file:pointer.segment,head:pointer.head,generation:pointer.generation},reversed=[],seen=new Set();
  while(linkPointer){
   a(!seen.has(linkPointer.file),'segment cycle');seen.add(linkPointer.file);
   const {link}=await this.segment(linkPointer.file);
   a(eq(link.head,linkPointer.head)&&link.generation===linkPointer.generation,'parent/head mismatch');reversed.push(link);
   linkPointer=link.previous;
  }
  const chain=reversed.reverse();a(chain[0].first===0&&chain.at(-1).end===pointer.head.version,'chain range incomplete');
  for(let i=1;i<chain.length;i++)a(chain[i-1].end===chain[i].first,'segment gap');
  return chain;
 }
 find(chain,seq){let lo=0,hi=chain.length;while(lo<hi){const m=(lo+hi)>>1;if(chain[m].end<=seq)lo=m+1;else hi=m}const l=chain[lo];a(l&&l.first<=seq&&seq<l.end,'record interval absent');return l;}
 async readBatch(link,start,count){const end=Math.min(start+count,link.end),{db}=await this.segment(link.file);
  const aRows=rows(db,'MATCH (e:ArchiveEvent) WHERE e.scope=$scope AND e.seq >= $start AND e.seq < $end RETURN e.seq AS seq,e.payload AS payload ORDER BY seq',{scope:this.scope,start,end});
  a(aRows.length===end-start,'segment batch incomplete');
  return aRows.map(([seq,p],i)=>{const r=JSON.parse(p);a(r.seq===start+i&&r.seq===Number(seq),'invalid event sequence');return r});
 }
 async reopenNative(pointer,chain){
  this.native('open_begin',{head:pointer.head});
  for(const l of chain)for(let i=l.first;i<l.end;i+=128)this.native('open_batch',{records:await this.readBatch(l,i,128)});
  const r=this.native('open_finish');a(eq(r.head,pointer.head),'native reopen root differs');
 }
 async open(legacy){
  const p=await this.slots.read();
  if(p){this.pointer=p;this.head=p.head;this.chain=await this.buildChain(p);await this.reopenNative(p,this.chain);return {status:'opened',head:p.head}}
  const m=this.native('migrate',{records:legacy,scope:this.scope,context_epoch:this.epoch});
  const p0=m.projection;
  const link=await this.createSegment(p0.head,p0.records,p0.buckets,null);
  // One-time complete migration reread before publishing.
  const reread=await this.readBatchAll(link);a(eq(reread,p0.records),'legacy migration altered');
  const {db}=await this.segment(link.file);
  const bb=rows(db,'MATCH (b:RhizomeBucket) RETURN b.payload AS p').map(x=>JSON.parse(x[0])).sort((x,y)=>x.key.localeCompare(y.key));
  a(eq(bb,[...p0.buckets].sort((x,y)=>x.key.localeCompare(y.key))),'legacy index altered');
  const cap=await this.readCapsule(m.selector,[link]);a(eq(cap.entries,m.selector.entries),'migration capsule differs');
  this.pointer=await this.slots.publish(null,p0.head,link.file,this.hooks);this.chain=[link];this.head=p0.head;return {status:'migrated',head:p0.head,legacy_preserved:true};
 }
 async readBatchAll(link){const out=[];for(let i=link.first;i<link.end;i+=128)out.push(...await this.readBatch(link,i,128));return out}
 async createSegment(head,records,buckets,previousPointer){
  const file=this.segmentName(head),first=records[0]?.seq,generation=previousPointer?previousPointer.generation+1:0;
  a(records.length>0&&records.every((r,i)=>r.seq===first+i)&&first+records.length===head.version,'delta range invalid');
  const link={schema:'immutable-segment/v1',file,scope:this.scope,epoch:this.epoch,first,end:head.version,head,generation,previous:previousPointer?{file:previousPointer.segment,head:previousPointer.head,generation:previousPointer.generation}:null};
  this.validateLink(link,file);
  let db;
  try{
   // A previous attempt can leave an orphan. Reuse only an exact, durable,
   // fully verified segment; never edit, overwrite or silently delete it.
   if(await exists(this.root,file)){
    db=await this.obrain.Base.ouvrir(file);
    const old=rows(db,'MATCH (s:SegmentLink) RETURN s.payload AS p');
    if(old.length===1){
     a(eq(JSON.parse(old[0][0]),link),'orphan link divergent');db.free();db=null;
     const reread=await this.readBatchAll(link);a(eq(reread,records),'orphan records divergent');
     const {db:readDb}=await this.segment(file);
     const oldBuckets=rows(readDb,'MATCH (b:RhizomeBucket) RETURN b.payload AS p').map(x=>JSON.parse(x[0])).sort((x,y)=>x.key.localeCompare(y.key));
     a(eq(oldBuckets,[...buckets].sort((x,y)=>x.key.localeCompare(y.key))),'orphan index divergent');
     return link;
    }
    // Empty uncommitted file after interruption has no logical segment.
    a(old.length===0&&db.noeuds()===0,'partial or ambiguous orphan; refuse');
   }else db=await this.obrain.Base.ouvrir(file);
   db.creer_noeud(['SegmentLink'],JSON.stringify({payload:JSON.stringify(link)}));
   for(let i=0;i<records.length;i+=128){const batch=records.slice(i,i+128).map(r=>({key:this.scope+'/'+r.seq,scope:this.scope,seq:r.seq,payload:JSON.stringify(r),digest:r.digest}));a(db.importer_noeuds('ArchiveEvent',JSON.stringify(batch))===batch.length,'delta insert failed')}
   for(const b of buckets)db.creer_noeud(['RhizomeBucket',b.key.split('/')[0]],JSON.stringify({key:b.key,scope:this.scope,payload:JSON.stringify(b)}));
   const seq=new Set(buckets.flatMap(b=>b.seq));
   for(const s of seq)db.creer_noeud(['ArchiveRef'],JSON.stringify({key:this.scope+'/'+s,scope:this.scope,seq:s}));
   for(const b of buckets){
    for(const dep of b.dependencies)db.executer_avec_parametres('MATCH (a:RhizomeBucket),(b:RhizomeBucket) WHERE a.key=$from AND b.key=$to CREATE (a)-[:DEPENDS_ON]->(b)',JSON.stringify({from:b.key,to:dep}));
    for(const s of b.seq)db.executer_avec_parametres('MATCH (b:RhizomeBucket),(r:ArchiveRef) WHERE b.key=$bucket AND r.key=$ref CREATE (b)-[:REQUIRES_REF]->(r)',JSON.stringify({bucket:b.key,ref:this.scope+'/'+s}));
   }
   await this.hooks.beforeSegmentPersist?.();
   db.persister();
   db.free();db=null;
   // Reopen persisted segment before permitting the head publication.
   const persisted=await this.segment(file);a(eq(persisted.link,link),'reopened segment differs');
   const actual=await this.readBatchAll(link);a(eq(actual,records),'persisted delta differs');
   await this.hooks.afterSegmentPersist?.();
   return link;
  }finally{db?.free()}
 }
 async readCapsule(selector,chain){
  const link=chain.at(-1);a(eq(selector.head,link.head),'selector STALE');
  const {db}=await this.segment(link.file);
  let queue=['experience/frontier'];if(selector.subject)queue.push('knowledge/'+selector.subject);
  const visited=new Set(),records=new Map(),required=new Set(),index=[];
  while(queue.length){const target=queue.pop();if(visited.has(target))continue;visited.add(target);
   const proof=selector.index.find(e=>e.bucket.key===target);a(proof,'proof bucket absent');
   const br=rows(db,'MATCH (b:RhizomeBucket) WHERE b.key=$bucket AND b.scope=$scope RETURN b.payload AS p',{bucket:target,scope:this.scope});a(br.length===1,'bucket absent');const actual=JSON.parse(br[0][0]);
   const deps=rows(db,'MATCH (b:RhizomeBucket)-[:DEPENDS_ON]->(d:RhizomeBucket) WHERE b.key=$bucket RETURN d.key AS name',{bucket:target}).map(x=>x[0]);a(eq(sort(deps),sort(actual.dependencies)),'dependency edge mismatch');queue.push(...deps);
   const rr=rows(db,'MATCH (b:RhizomeBucket)-[:REQUIRES_REF]->(r:ArchiveRef) WHERE b.key=$bucket RETURN r.seq AS seq',{bucket:target}).map(x=>Number(x[0])).sort((a,b)=>a-b);a(eq(rr,actual.seq),'record ref mismatch');
   for(const seq of rr)required.add(seq);
   index.push({bucket:actual,proof:proof.proof});a(required.size<=64&&visited.size<=32,'capsule budget exceeded');
  }
  // Finish all reads from latest index before opening other segment handles
  // (LRU cannot evict an index handle still in use).
  for(const seq of required){const l=this.find(chain,seq),{db:source}=await this.segment(l.file);
    const r=rows(source,'MATCH (e:ArchiveEvent) WHERE e.key=$key AND e.scope=$scope RETURN e.payload AS payload',{key:this.scope+'/'+seq,scope:this.scope});a(r.length===1,'record missing in immutable segment');const value=JSON.parse(r[0][0]);a(value.seq===seq,'record sequence mismatch');records.set(seq,value);
  }
  const entries=[...records.values()].sort((a,b)=>a.seq-b.seq).map(record=>{const proof=selector.entries.find(x=>x.record.seq===record.seq);a(proof,'proof record absent');return {record,proof:proof.proof}});
  return {...selector,head:link.head,entries,index};
 }
 async turn(text){
  const old=await this.slots.read();a(eq(old,this.pointer),'canonical head advanced');
  const request=this.native('selector',{text});const readback=await this.readCapsule(request.selector,this.chain);
  const delta=this.native('stage',{text,readback});a(eq(delta.expected,old.head),'stage expected head differs');
  try{
   const link=await this.createSegment(delta.next,delta.records,delta.buckets,old),chain=[...this.chain,link];
   const actual=await this.readCapsule(delta.readback_selector,chain);
   for(const r of delta.records)a(actual.entries.some(x=>x.record.digest===r.digest),'delta not fully read back');
   const pointer=await this.slots.publish(old,delta.next,link.file,this.hooks);
   const commit=this.native('commit',{token:delta.token,readback:actual,published_head:pointer.head});
   a(eq(commit.head,pointer.head),'native commit mismatch');
   this.pointer=pointer;this.chain=chain;this.head=pointer.head;return {status:'committed',head:pointer.head,receipt:delta.receipt};
  }catch(e){
   // Never retry a potentially durable write. Canonical two slots decide.
   this.close();this.pointer=null;this.head=null;
   const pointer=await this.slots.read();a(pointer,'head missing after interruption');
   const chain=await this.buildChain(pointer);await this.reopenNative(pointer,chain);
   if(eq(pointer.head,delta.next)){
    const actual=await this.readCapsule(delta.readback_selector,chain);
    const verified=this.native('verify_readback',{readback:actual});
    a(verified.status==='verified'&&eq(verified.head,pointer.head),'unverified durable capsule');
    for(const r of delta.records)a(actual.entries.some(x=>x.record.digest===r.digest),'committed delta missing');
    this.pointer=pointer;this.chain=chain;this.head=pointer.head;
    return {status:'reconciled_committed',head:pointer.head,receipt:delta.receipt};
   }
   if(eq(pointer,old)){
    this.pointer=pointer;this.chain=chain;this.head=pointer.head;
    throw Error('Turn unpublished; previous head preserved: '+e.message);
   }
   throw Error('Canonical head changed; no retry.');
  }
 }
 close(){for(const{db}of this.cache.values())db.free();this.cache.clear()}
}
