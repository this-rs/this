
import fs from 'node:fs';import zlib from 'node:zlib';import crypto from 'node:crypto';
import path from 'node:path';
if(process.argv.length!==4)throw Error('usage: node page-dag.mjs IRIS_DIST NEW_ARCHIVE_DIR');
const root=path.resolve(process.argv[2])+path.sep;
const output=path.resolve(process.argv[3]);
if(output===root.slice(0,-1)||output.startsWith(root))throw Error('archive outside page assets required');
fs.mkdirSync(output);
const page=fs.readFileSync(root+'index.html','utf8');
const blob=k=>{let i=page.indexOf(k+'="')+k.length+2;return Buffer.from(page.slice(i,page.indexOf('"',i)),'base64')};
const sha=b=>crypto.createHash('sha256').update(b).digest('hex');
const obrain=await import('data:text/javascript;base64,'+blob('OBRAIN_GLUE').toString('base64'));await obrain.default({module_or_path:zlib.gunzipSync(blob('OBRAIN_WASM'))});
const P=257,depths=[3,16,64,256,1024],mod=x=>((x%P)+P)%P;
function build(shape,d,rev){
 const prefix=shape+':'+d+':',key=i=>prefix+i+'@'+rev;
 const m=new Map;
 for(let i=0;i<=d;i++){
  const op=i===0?'leaf':shape==='chain'||i===1?'affine':'join';
  const deps=op==='leaf'?[]:op==='affine'?[key(i-1)]:[key(i-1),key(i-2)];
  const n={key:key(i),version:rev,scope:'LocalPure',type:'Residue257',op,deps,a:(i%11)+1,b:i===0?(rev===1?5:7):(i%13)+1};
  m.set(n.key,{n,active:true});
 }
 return {m,key,root:key(d)};
}
function oracle(shape,d,rev){
 // Independent closed symbolic affine recurrence; consumes no graph, plan or registry.
 let before=[1,rev===1?5:7],prior=null;
 for(let i=1;i<=d;i++){
  let next;
  if(shape==='chain'||i===1){const a=i%11+1,b=i%13+1;next=[mod(a*before[0]),mod(a*before[1]+b)];}
  else{next=[mod(before[0]+prior[0]),mod(before[1]+prior[1]+i%13+1)];}
  prior=before;before=next;
 }
 return x=>mod(before[0]*x+before[1]);
}
const budget={nodes:3000,edges:6000,bytes:4000000,ops:3000};
function plan(reg,root,b){
 let todo=[root],seen=new Set,reverse=new Map,indeg=new Map,edges=0,bytes=0;
 for(let p=0;p<todo.length;p++){
  let id=todo[p];if(seen.has(id))continue;seen.add(id);
  const entry=reg.get(id);if(!entry||!entry.active||entry.n.key!==id||entry.n.scope!=='LocalPure'||entry.n.type!=='Residue257')throw Error('missing/stale/scope/type refusal');
  let n=entry.n;if(!['leaf','affine','join'].includes(n.op)||n.deps.length!==({leaf:0,affine:1,join:2})[n.op])throw Error('ungranted operation');
  bytes+=Buffer.byteLength(JSON.stringify(n));edges+=n.deps.length;
  if(seen.size>b.nodes||edges>b.edges||bytes>b.bytes)throw Error('closure budget exhausted');
  indeg.set(id,n.deps.length);
  for(let dep of n.deps){todo.push(dep);if(!reverse.has(dep))reverse.set(dep,[]);reverse.get(dep).push(id);}
 }
 let queue=[...indeg].filter(x=>x[1]===0).map(x=>x[0]).sort(),order=[],level=new Map,logical=new Map,maxQueue=queue.length;
 for(let i=0;i<queue.length;i++){
  let id=queue[i],n=reg.get(id).n;order.push(id);
  level.set(id,n.deps.length?1+Math.max(...n.deps.map(x=>level.get(x))):0);
  logical.set(id,n.deps.length?1n+n.deps.reduce((a,x)=>a+logical.get(x),0n):1n);
  for(let parent of reverse.get(id)||[]){let count=indeg.get(parent)-1;indeg.set(parent,count);if(count===0)queue.push(parent);}
  maxQueue=Math.max(maxQueue,queue.length-i-1);
 }
 if(order.length!==seen.size)throw Error('executable cycle refused');
 if(order.length>b.ops)throw Error('operation budget exhausted');
 return{order,root,depth:level.get(root),logical:logical.get(root),edges,bytes,maxQueue,reuse:edges-order.length+1};
}
function execute(reg,p,x,b){
 let memo=new Map,spent=0;
 for(let id of p.order){
  let e=reg.get(id);if(!e||!e.active)throw Error('stale execution plan');
  let n=e.n;if(++spent>b.ops)throw Error('op budget exhausted');
  let v=n.op==='leaf'?x+n.b:n.op==='affine'?n.a*memo.get(n.deps[0])+n.b:memo.get(n.deps[0])+memo.get(n.deps[1])+n.b;
  memo.set(id,mod(v));
 }return{value:memo.get(p.root),spent,memoSlots:memo.size};
}
function refuse(fn){try{fn();return false}catch{return true}}
function verifyAll(reg,p,shape,d,rev){
 let expected=oracle(shape,d,rev),maxOps=0,memoSlots=0,t=performance.now();
 for(let x=0;x<P;x++){const a=execute(reg,p,x,budget);if(a.value!==expected(x))throw Error('oracle mismatch');maxOps=Math.max(maxOps,a.spent);memoSlots=Math.max(memoSlots,a.memoSlots);}
 return{inputs:P,correct:P,maxOps,memoSlots,ms:performance.now()-t};
}
function add(db,reg){
 for(let [key,e] of reg){let payload=JSON.stringify(e.n);db.creer_noeud(['SkillVersion'],JSON.stringify({key,payload,digest:sha(payload),active:e.active?1:0}));}
 for(let [key,e] of reg)for(let [slot,dep] of e.n.deps.entries()){
  db.executer_avec_parametres('MATCH (a:SkillVersion),(b:SkillVersion) WHERE a.key=$from AND b.key=$to CREATE (a)-[:REQUIRES_'+slot+']->(b)',JSON.stringify({from:key,to:dep}));
 }
}
function read(db){
 let rows=JSON.parse(db.executer('MATCH (n:SkillVersion) RETURN n.key,n.payload,n.digest,n.active')).lignes;
 let reg=new Map,canon=[];
 for(let [key,payload,digest,active] of rows){let n=JSON.parse(payload);if(sha(payload)!==digest||key!==n.key||reg.has(key)||![0,1].includes(active))throw Error('node identity/readback');reg.set(key,{n,active:active===1});canon.push({key,payload,digest,active});}
 let edges=JSON.parse(db.executer('MATCH (a:SkillVersion)-[r]->(b:SkillVersion) RETURN a.key,type(r),b.key')).lignes.map(([from,kind,to])=>({from,kind,to}));
 const sort=x=>x.sort((a,b)=>JSON.stringify(a).localeCompare(JSON.stringify(b)));
 let dependencyEdges=edges.filter(x=>x.kind!=='SUPERSEDES'),expect=[];
 for(let [key,e]of reg)for(let [slot,dep]of e.n.deps.entries())expect.push({from:key,kind:'REQUIRES_'+slot,to:dep});
 if(JSON.stringify(sort(dependencyEdges))!==JSON.stringify(sort(expect)))throw Error('dependency exactness');
 return{reg,nodes:sort(canon),edges:sort(edges),snapshot:JSON.stringify({nodes:sort(canon),edges:sort(edges)})};
}
function staleClosure(actual,source){
 let reverse=new Map;for(let e of actual.edges){if(!e.kind.startsWith('REQUIRES_'))continue;if(!reverse.has(e.to))reverse.set(e.to,[]);reverse.get(e.to).push(e.from);}
 let q=[source],seen=new Set;
 for(let i=0;i<q.length;i++){let id=q[i];if(seen.has(id))continue;seen.add(id);for(let parent of reverse.get(id)||[])q.push(parent);}
 return seen;
}
let results=[];
for(let shape of ['chain','shared_dag'])for(let d of depths){
 let started=performance.now(),db=new obrain.Base(),old=build(shape,d,1),t=performance.now();
 let unrelated={n:{key:'unrelated@1',version:1,scope:'LocalPure',type:'Residue257',op:'leaf',deps:[],a:1,b:19},active:true};old.m.set(unrelated.n.key,unrelated);
 add(db,old.m);let load=read(db),storeReadbackMs=performance.now()-t;
 t=performance.now();let p=plan(load.reg,old.root,budget),planMs=performance.now()-t;
 if(p.depth!==d)throw Error('depth mismatch');
 let before=verifyAll(load.reg,p,shape,d,1);
 let cycle=new Map(load.reg);let leaf=cycle.get(old.key(0));cycle.set(old.key(0),{...leaf,n:{...leaf.n,op:'affine',deps:[old.root]}});
 let badScope=new Map(load.reg);badScope.set(old.key(0),{...leaf,n:{...leaf.n,scope:'External'}});
 let controls={cycle:refuse(()=>plan(cycle,old.root,budget)),scope:refuse(()=>plan(badScope,old.root,budget)),
 nodes:refuse(()=>plan(load.reg,old.root,{...budget,nodes:p.order.length-1})),edges:refuse(()=>plan(load.reg,old.root,{...budget,edges:p.edges-1})),bytes:refuse(()=>plan(load.reg,old.root,{...budget,bytes:p.bytes-1})),ops:refuse(()=>plan(load.reg,old.root,{...budget,ops:p.order.length-1}))};
 if(Object.values(controls).some(x=>!x))throw Error('negative gate failed');
 t=performance.now();let stale=staleClosure(load,old.key(0)),traversalMs=performance.now()-t;
 if(stale.size!==d+1||stale.has('unrelated@1'))throw Error('independent invalidation count mismatch');
 // Actual store transaction, no mutation before closure.
 let session=db.session();session.commencer();t=performance.now();
 try{for(let id of stale){let rows=JSON.parse(session.executer("MATCH (v:SkillVersion) WHERE v.key = '"+id+"' SET v.active = 0 RETURN v.key")).lignes;if(rows.length!==1)throw Error('invalidated ID absent');}session.valider();}
 catch(e){session.annuler();throw e}finally{session.free();}
 let invalidateMs=performance.now()-t;load=read(db);
 if(!refuse(()=>execute(load.reg,p,123,budget))||!load.reg.get('unrelated@1').active)throw Error('stale plan accepted or unrelated invalidated');
 let revised=build(shape,d,2);t=performance.now();add(db,revised.m);
 for(let i=0;i<=d;i++)db.executer_avec_parametres('MATCH (a:SkillVersion),(b:SkillVersion) WHERE a.key=$from AND b.key=$to CREATE (a)-[:SUPERSEDES]->(b)',JSON.stringify({from:revised.key(i),to:old.key(i)}));
 load=read(db);let requalificationStoreMs=performance.now()-t;
 let q=plan(load.reg,revised.root,budget),after=verifyAll(load.reg,q,shape,d,2);
 for(let id of stale)if(load.reg.get(id).active)throw Error('old version active');
 if([...revised.m.keys()].some(id=>!load.reg.get(id).active)||load.edges.filter(e=>e.kind==='SUPERSEDES').length!==d+1)throw Error('revision lineage mismatch');
 let snapshot=load.snapshot,hash=sha(snapshot),memory=JSON.parse(db.memoire());
 fs.writeFileSync(path.join(output,shape+'-'+d+'.json'),snapshot,{flag:'wx'});
 db.free();
 // Fresh instance exact re-materialization, not durable OPFS.
 db=new obrain.Base();for(let x of load.nodes)db.creer_noeud(['SkillVersion'],JSON.stringify(x));
 for(let e of load.edges)db.executer_avec_parametres('MATCH (a:SkillVersion),(b:SkillVersion) WHERE a.key=$from AND b.key=$to CREATE (a)-[:'+e.kind+']->(b)',JSON.stringify({from:e.from,to:e.to}));
 let reopened=read(db);if(sha(reopened.snapshot)!==hash)throw Error('fresh readback mismatch');
 let final=verifyAll(reopened.reg,plan(reopened.reg,revised.root,budget),shape,d,2);
 db.free();
 results.push({shape,depth:d,reachable:p.order.length,edges:p.edges,reuse:p.reuse,logicalExpanded:p.logical.toString(),actualOps:p.order.length,payloadBytes:p.bytes,maxQueue:p.maxQueue,
  before,after,final,invalidated:stale.size,unrelatedPreserved:true,controls,archiveBytes:Buffer.byteLength(snapshot),archiveHash:hash,exactFreshInstance:true,
  storeReadbackMs,planMs,traversalMs,invalidateMs,requalificationStoreMs,totalMs:performance.now()-started,heapUsedBytes:process.memoryUsage().heapUsed,memoryKeys:Object.keys(memory)});
 console.log('progress',shape,d,results.at(-1).totalMs);
}
const receipt={version:'scalable-dag-probe/1',obrain:sha(zlib.gunzipSync(blob('OBRAIN_WASM'))),results};
fs.writeFileSync(path.join(output,'receipt.json'),JSON.stringify(receipt,null,2),{flag:'wx'});
console.log(JSON.stringify(receipt));
