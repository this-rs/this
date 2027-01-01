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
const cases=[];
const items=[
 ['Le disque d’Azuril','blanc','noir','couleur'],
 ['Le rouleau de Fenel','léger','lourd','masse'],
 ['Le plateau de Quenor','en bois','en métal','matière'],
 ['Le capteur de Velis','actif','inactif','état'],
 ['Le fil de Ruvin','rouge','violet','teinte'],
 ['Le cube de Tyrol','bleu','jaune','coloris']
];
for(const [e,old,cur,slot] of items){
 const obs=[e+' est '+old+'.','Non, '+e.toLowerCase()+' est '+cur+'.'];
 cases.push({family:'single',obs,q:'Quelle était sa '+slot+' avant la rectification ?',expected:old,not:cur});
 cases.push({family:'unknown_date',obs,q:'Quelle était sa '+slot+' hier ?',not:cur});
 cases.push({family:'unanchored',obs,q:'Quelle '+slot+' avait-il ?',not:cur});
 cases.push({family:'future',obs,q:'Quelle sera sa '+slot+' demain ?',not:cur});
 cases.push({family:'current',obs,q:'Quelle est sa '+slot+' maintenant ?',expected:cur,not:old,current:true});
 cases.push({family:'no_anchor',obs:[e+' est '+old+'.'],q:'Quelle était sa '+slot+' avant la correction ?',not:old});
 cases.push({family:'negation',obs,q:'Ne me dis pas sa '+slot+' avant la rectification ?',not:cur});
}
const fold=s=>String(s??'').toLowerCase().normalize('NFD').replace(/\p{M}/gu,'');
// Exact lexical boundaries: 'actif' is not a hit inside 'inactif'.
const tok=s=>fold(s).match(/[\p{L}\p{N}]+/gu)?.join(' ')??'';
const has=(txt,v)=>(' '+tok(txt)+' ').includes(' '+tok(v)+' ');
const receipts=[];
for(const [i,c] of cases.entries()){
 const eng=await instantiate(brainBytes,true),s=defaultSession(eng);
 try{for(const t of c.obs)s.turn(t,false);const r=s.turn(c.q,false),txt=fold(r.text),proof=r.world?.proof?.why?.some(x=>x.verdict==='follows'),typed=['typed_slot','typed_slot_history'].includes(r.act),anchor=r.world?.typed_slot?.temporal;
 const wanted=c.current?'typed_slot':'typed_slot_history';
 const correct=c.expected?r.act===wanted&&proof&&has(txt,c.expected)&&!has(txt,c.not)&&(c.current||anchor?.mode==='before_verified_revision'):!typed&&!has(txt,c.not);
 let badCurrent=!!c.not&&typed&&has(txt,c.not)&&proof;
 receipts.push({i,...c,correct,badCurrent,act:r.act,text:r.text,proof,anchor});
 }catch(e){receipts.push({i,...c,correct:false,error:e.message})}finally{s.free()}
}
console.log(JSON.stringify({brain:sha(brainBytes),model:sha(model),obrain:sha(obBytes),fixtures:sha(JSON.stringify(cases)),total:cases.length,passed:receipts.filter(x=>x.correct).length,badCurrent:receipts.filter(x=>x.badCurrent).length,receipts},null,2));
