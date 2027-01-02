import {SegmentedTransport} from './segmented-transport.mjs';import {makePack,openPacked} from './range-pack.mjs';import {assert} from './witness-assert.mjs';
export async function runCold({ob,root,native,projection,name,maxDeltas=1000,sizes,onProgress=()=>{}}){
 const initial=projection.snapshots.find(s=>s.phase==='initial'),width=100;assert(initial&&initial.head.version>=10000,'native 10k projection missing');assert(Number.isInteger(maxDeltas)&&maxDeltas>=101&&maxDeltas<=10000,'bounded witness size');let done=0,negativeRefused=false,stats=[],hot=[],packTimes=[];
 const fresh=async()=>new SegmentedTransport({obrain:ob,native:await native(),scope:initial.head.scope,epoch:initial.head.context_epoch,name,root,maxOpen:6});let t=await fresh();const genesis=await t.createSegment(initial.head,projection.records.slice(0,initial.head.version),initial.buckets,null);await t.slots.publish(null,initial.head,genesis.file);t.close();t=await fresh();await t.open([]);
 async function compare(){const expected=t.head;t.close();let q=await fresh(),s=performance.now();await q.open([]);const originalMs=performance.now()-s;assert.deepEqual(q.head,expected);q.close();q=await fresh();s=performance.now();const fast=await openPacked(q,width),packedMs=performance.now()-s;assert.deepEqual(q.head,expected);assert.equal(fast.records,expected.version);q.close();t=q;const entry={deltas:done,version:t.head.version,originalMs,packedMs,speedup:originalMs/packedMs,packReads:fast.packReads,segmentReads:fast.segmentReads,storage:await sizes(name)};stats.push(entry);onProgress({checkpoint:entry});}
 const boundaries=new Set([100,101,1000,1001,10000,maxDeltas]);
 for(let i=1;i<=maxDeltas;i++){const s=performance.now(),r=await t.turn('Le relais peut transmettre ?');hot.push(performance.now()-s);assert.equal(r.status,'committed');assert.equal(r.receipt.world.proof.why[0].verdict,'follows');done=i;
  if(i%width===0){const s=performance.now();await makePack(t,width);packTimes.push(performance.now()-s);onProgress({deltas:i});}
  if(boundaries.has(i))await compare();
  if(i===100){const bad=await makePack(t,width,{corrupt:true});const q=await fresh();try{await assert.rejects(openPacked(q,width,{badPack:{generation:100,file:bad.file}}));negativeRefused=true;}finally{q.close();}}
 }
 const final=t.head;t.close();const med=x=>[...x].sort((a,b)=>a-b)[Math.floor(x.length/2)];return{initialVersion:initial.head.version,completedDeltas:done,final,negativeRefused,stats,hotMedianMs:med(hot),packMedianMs:med(packTimes),cacheOnly:true,fullNativeReplay:true,publicationUntouched:true};
}
