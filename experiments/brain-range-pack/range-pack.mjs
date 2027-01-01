/* Synthetic lab: immutable range packs are redundant read accelerators;
   exact canonical HeadSlots and original segmented archives remain authoritative.
   Pack payload never authorizes or publishes a turn. Native open_finish checks
   the same sealed record/index roots after replay of packed records + suffix. */
const rows=(db,q,p)=>JSON.parse(p===undefined?db.executer(q):db.executer_avec_parametres(q,JSON.stringify(p))).lignes;
const canon=x=>Array.isArray(x)?x.map(canon):x&&typeof x==='object'?Object.fromEntries(Object.keys(x).sort().map(k=>[k,canon(x[k])])):x;
const eq=(a,b)=>JSON.stringify(canon(a))===JSON.stringify(canon(b)),a=(v,m)=>{if(!v)throw Error(m)};
const point=l=>({file:l.file,head:l.head,generation:l.generation});
async function exists(root,file){try{await root.getFileHandle(file,{create:false});return true}catch(e){if(e.name==='NotFoundError'||e.code==='ENOENT')return false;throw e;}}
function packName(t,end,width){return `${t.prefix}-pack-w${width}-g${end}.opfs`}
function verifyLinks(t,links,anchor,width){a(links.length===width,'pack width mismatch');for(let i=0;i<links.length;i++){const l=links[i];t.validateLink(l,l.file);a(l.generation===anchor.generation-width+1+i,'range generation mismatch');if(i){a(eq(l.previous,point(links[i-1]))&&l.first===links[i-1].end,'range chain mismatch')}}a(eq(point(links.at(-1)),anchor),'range anchor mismatch');a(links[0].previous!==null,'genesis pack not allowed');return links[0].previous;}
export async function makePack(t,width=100,{corrupt=false}={}){
 const pointer=await t.slots.read();a(eq(pointer,t.pointer),'head advanced before pack read');
 const end=pointer.generation;a(end>0&&end%width===0,'not pack boundary');
 const anchor={file:pointer.segment,head:pointer.head,generation:pointer.generation},links=t.chain.slice(-width);const previous=verifyLinks(t,links,anchor,width);a(links.at(-1).end-links[0].first<=width*8,'pack record budget exceeded');
 const file=packName(t,end,width)+(corrupt?'.negative':'');a(!await exists(t.root,file),'immutable pack already exists');
 const db=await t.obrain.Base.ouvrir(file);let count=0;
 try{
  const seal={schema:'iris-range-pack/v1',scope:t.scope,epoch:t.epoch,width,anchor,previous,first:links[0].first,end:links.at(-1).end};
  db.creer_noeud(['PackSeal'],JSON.stringify({payload:JSON.stringify(seal)}));
  for(const l of links){db.creer_noeud(['PackLink'],JSON.stringify({generation:l.generation,payload:JSON.stringify(l)}));for(let i=l.first;i<l.end;i+=128){let rs=await t.readBatch(l,i,128);if(corrupt&&count===0)rs[0]={...rs[0],digest:'0'.repeat(64)};const batch=rs.map(r=>({seq:r.seq,scope:t.scope,payload:JSON.stringify(r)}));a(db.importer_noeuds('PackEvent',JSON.stringify(batch))===batch.length,'pack rows incomplete');count+=batch.length;}}
  a(count===seal.end-seal.first,'pack record count mismatch');db.persister();
 }finally{db.free()}
 // The packed cache remains non-authoritative; validate all after durable read.
 const data=await readPack(t,file,anchor,width);a(data.records.length===count,'pack durable count differs');if(!corrupt){let k=0;for(const l of links)for(let i=l.first;i<l.end;i+=128){const rs=await t.readBatch(l,i,128);a(eq(data.records.slice(k,k+rs.length),rs),'pack readback differs original');k+=rs.length}}return {file,count,range:[links[0].first,links.at(-1).end],anchor};
}
async function readPack(t,file,anchor,width){const db=await t.obrain.Base.ouvrir(file);try{
 const s=rows(db,'MATCH (s:PackSeal) RETURN s.payload AS p');a(s.length===1,'pack seal missing');const seal=JSON.parse(s[0][0]);a(seal.schema==='iris-range-pack/v1'&&seal.scope===t.scope&&seal.epoch===t.epoch&&seal.width===width&&eq(seal.anchor,anchor),'pack scope/anchor invalid');
 const links=rows(db,'MATCH (l:PackLink) RETURN l.payload AS p ORDER BY l.generation').map(x=>JSON.parse(x[0]));const previous=verifyLinks(t,links,anchor,width);a(links.at(-1).end-links[0].first<=width*8,'pack record budget exceeded');a(eq(previous,seal.previous)&&seal.first===links[0].first&&seal.end===links.at(-1).end,'pack range invalid');
 // Each pack contains a bounded number of deltas; max records check prevents
 // an untrusted cache from silently expanding the per-read fixture budget.
 a(seal.end-seal.first<=width*8,'pack record budget exceeded');
 const rs=rows(db,'MATCH (e:PackEvent) WHERE e.scope=$scope RETURN e.seq AS seq,e.payload AS p ORDER BY e.seq',{scope:t.scope});a(rs.length===seal.end-seal.first,'pack rows incomplete');const records=rs.map(([seq,p],i)=>{const r=JSON.parse(p);a(Number(seq)===seal.first+i&&r.seq===Number(seq),'pack record seq invalid');return r;});
 return {seal,links,previous,records};
 }finally{db.free()}}
export async function openPacked(t,width=100,{badPack=null}={}){
 const pointer=await t.slots.read();a(pointer,'canonical head missing');let current={file:pointer.segment,head:pointer.head,generation:pointer.generation},chunks=[],packReads=0,segmentReads=0;
 // Discover packs only at exact canonical chain boundaries. Each range is
 // disjoint; no full-history repacking or archive deletion. Actual pointer
 // remains the trusted head, and its native root is always replayed.
 while(current){const file=packName(t,current.generation,width);if(current.generation>0&&current.generation%width===0&&await exists(t.root,file)){
   const actual=badPack&&current.generation===badPack.generation?badPack.file:file;
   const data=await readPack(t,actual,current,width);chunks.push({kind:'pack',links:data.links,file:actual,anchor:current});current=data.previous;packReads++;
  }else{const {link}=await t.segment(current.file);a(eq(point(link),current),'segment pointer differs');chunks.push({kind:'segment',links:[link]});current=link.previous;segmentReads++}}
 chunks.reverse();const chain=chunks.flatMap(c=>c.links);a(chain[0].first===0&&chain.at(-1).end===pointer.head.version,'full range incomplete');for(let i=1;i<chain.length;i++)a(chain[i-1].end===chain[i].first&&eq(chain[i].previous,point(chain[i-1])),'gap in full chain');
 t.native('open_begin',{head:pointer.head});let records=0;
 for(const c of chunks){if(c.kind==='pack'){const data=await readPack(t,c.file,c.anchor,width);for(let i=0;i<data.records.length;i+=128){const batch=data.records.slice(i,i+128);t.native('open_batch',{records:batch});records+=batch.length}}else for(const l of c.links)for(let i=l.first;i<l.end;i+=128){const batch=await t.readBatch(l,i,128);t.native('open_batch',{records:batch});records+=batch.length}}
 const result=t.native('open_finish');a(eq(result.head,pointer.head)&&records===pointer.head.version,'native packed replay root differs');t.pointer=pointer;t.head=pointer.head;t.chain=chain;return {head:t.head,packReads,segmentReads,records,cache_only:true};
}
