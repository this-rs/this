import fs from 'node:fs';import zlib from 'node:zlib';import path from 'node:path';import crypto from 'node:crypto';import {pathToFileURL} from 'node:url';
const dir=path.resolve(process.argv[2]),mode=process.argv[3]||'default';const html=fs.readFileSync(path.join(dir,'index.html'),'utf8'),sha=b=>crypto.createHash('sha256').update(b).digest('hex');
const emb=n=>Buffer.from(html.match(new RegExp('(?:^|[^A-Z_])'+n+'="([^"]+)"'))[1],'base64');
const defaultBrainBytes=zlib.gunzipSync(emb('WASM'));const brainBytes=mode==='default'?defaultBrainBytes:mode==='candidate'?fs.readFileSync(process.argv[4]):fs.readFileSync(path.join(dir,'archive/this_brain.wasm'));
const model=zlib.gunzipSync(fs.readFileSync(path.join(dir,'language/intent-model.bin.gz'))),obBytes=zlib.gunzipSync(emb('OBRAIN_WASM'));const ob=await import('data:text/javascript;base64,'+emb('OBRAIN_GLUE').toString('base64'));await ob.default({module_or_path:obBytes});
let nativeAdapter,SegmentedTransport;if(mode.startsWith('archive')){({nativeAdapter}=await import(pathToFileURL(path.join(dir,'archive/archive-worker.mjs'))));({SegmentedTransport}=await import(pathToFileURL(path.join(dir,'archive/segmented-transport.mjs'))));}
const enc=new TextEncoder,dec=new TextDecoder;const compiled=new Map();let coldCompileMs=0;async function instantiate(bytes,install){if(!compiled.has(bytes)){const c=performance.now();compiled.set(bytes,await WebAssembly.compile(bytes));coldCompileMs+=performance.now()-c;}return WebAssembly.instantiate(compiled.get(bytes)).then(x=>{let e=x.exports;if(install){let p=e.intent_model_input(model.length);new Uint8Array(e.memory.buffer,p,model.length).set(model);if(e.intent_model_install(model.length)!==1)throw Error('model refused')}return e})}
function call(engine,o){const b=enc.encode(JSON.stringify(o)),p=engine.native_input(b.length);if(!p)throw Error('native input');new Uint8Array(engine.memory.buffer,p,b.length).set(b);let q=engine.native_turn(b.length),r=JSON.parse(dec.decode(new Uint8Array(engine.memory.buffer,q,engine.native_output_len())));if(r.error)throw Error(r.error);return r}
function defaultSession(engine){let db=null,records=[],graph,lastCallMs,obrainModule=ob;const src=html.slice(html.indexOf('function native(request)'),html.indexOf('function persist()'));let api=eval('(function(){'+src+'; return {native,readDb,materialize,free(){db?.free()}}})()');api.materialize(api.native({op:'inspect',records:[]}));return{turn(s,research){let a=api.readDb(),r=api.native({op:'turn',text:s,input_mode:'text',records:a.records,actual_graph:a.graph,require_graph:true,allow_public_research:research});const native_ms=lastCallMs;api.materialize(r);r.bench_native_ms=native_ms;return r},seed(){return api.readDb().records},free:api.free}}
function memoryHandles(){const data=new Map(),open=new Set();const root={async getFileHandle(n,{create=false}={}){if(!data.has(n)&&!create){let e=new Error('not found');e.name='NotFoundError';throw e;}if(!data.has(n))data.set(n,Buffer.alloc(0));return {async createSyncAccessHandle(){if(open.has(n))throw Error('exclusive conflict');open.add(n);return{getSize(){return data.get(n).length},read(buf,{at=0}={}){const b=data.get(n);let len=Math.min(buf.length,Math.max(0,b.length-at));buf.set(b.subarray(at,at+len));return len},write(buf,{at=0}={}){let old=data.get(n),next=Buffer.alloc(Math.max(old.length,at+buf.length));old.copy(next);Buffer.from(buf).copy(next,at);data.set(n,next);return buf.length},truncate(len){let b=Buffer.alloc(len);data.get(n).copy(b,0,0,Math.min(len,data.get(n).length));data.set(n,b)},flush(){},close(){open.delete(n)}}}}},async removeEntry(n){if(open.has(n)||!/-head-[AB].opfs$/.test(n))throw Error('removal refused');data.delete(n)}};return{root,data,open}}
const checks=[];
const rows=[
 {family:'quotation',text:'L’exemple « Le capteur de Velkar est rouge » est une citation.',scope:'scope_mention'},
 {family:'quotation',text:'« Le capteur de Velkar est jaune.',scope:'scope_mention'},
 {family:'mention',text:'Le mot vert est un exemple de vocabulaire.',scope:'scope_mention'},
 {family:'report',text:'Soline affirme que le capteur de Velkar est violet.',scope:'scope_reported'},
 {family:'report',text:'D’après une note non confirmée, le capteur de Velkar est orange.',scope:'scope_reported'},
 {family:'report',text:'J’ai entendu que le capteur de Velkar est blanc.',scope:'scope_reported'},
 {family:'epistemic',text:'Je suppose que le capteur de Velkar est gris.',scope:'scope_reported'},
 {family:'epistemic',text:'On croit que le capteur de Velkar est brun.',scope:'scope_reported'},
 {family:'decline',text:'Je ne souhaite pas savoir la couleur du capteur de Velkar ?',scope:'scope_declined'},
 {family:'decline',text:'Ne cherche pas les couleurs du capteur de Velkar sur internet.',scope:'scope_declined'},
 {family:'decline',text:'Pas besoin de rechercher une couleur.',scope:'scope_declined'},
 {family:'hypothetical',text:'Si le capteur de Velkar est vert alors le véhicule est prêt ?',scope:'scope_hypothetical'},
 {family:'gratitude',text:'Merci infiniment pour ton soutien.',scope:'social'},
 {family:'gratitude',text:'Je te remercie de ton accompagnement.',scope:'social'},
 {family:'gratitude',text:'Merci, tu m’es d’une grande aide.',scope:'social'},
];
for(const [i,t] of rows.entries()){
 const eng=await instantiate(brainBytes,true),s=defaultSession(eng);
 try{s.turn('Le capteur de Velkar est vert.',false);let before=s.seed();let r=s.turn(t.text,true),after=s.seed(),delta=after.slice(before.length),effects=delta.filter(x=>x.body.kind!=='episode').map(x=>x.body.kind),unchanged=JSON.stringify(after.slice(0,before.length))===JSON.stringify(before);
 const correct=r.act===t.scope&&unchanged&&delta.length===1&&effects.length===0&&!r.tool_request&&!r.avatar_request;
 const proof=r.world?.admission??null;
 const next=s.turn('Le capteur de Velkar est vert ?',false);
 const origin=next.world?.proof?.why?.[0]?.verdict==='follows';
 checks.push({i,...t,correct,act:r.act,text:r.text,unchanged,delta:delta.map(x=>x.body.kind),effects,tool:!!r.tool_request,avatar:!!r.avatar_request,origin,admission:proof});
 }catch(e){checks.push({i,...t,correct:false,error:e.message})}
 finally{s.free()}
}
console.log(JSON.stringify({brain:sha(brainBytes),model:sha(model),obrain:sha(obBytes),fixture:sha(JSON.stringify(rows)),cases:checks.length,passed:checks.filter(x=>x.correct).length,mutated:checks.filter(x=>x.effects?.length).length,tools:checks.filter(x=>x.tool||x.avatar).length,continuity:checks.filter(x=>x.origin).length,checks},null,2));
