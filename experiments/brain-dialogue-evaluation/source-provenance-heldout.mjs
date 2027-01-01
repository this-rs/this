import fs from 'node:fs';import zlib from 'node:zlib';import path from 'node:path';import crypto from 'node:crypto';import {pathToFileURL} from 'node:url';
const dir=path.resolve(process.argv[2]),mode=process.argv[3]||'default';const html=fs.readFileSync(path.join(dir,'index.html'),'utf8'),sha=b=>crypto.createHash('sha256').update(b).digest('hex');
const emb=n=>Buffer.from(html.match(new RegExp('(?:^|[^A-Z_])'+n+'="([^"]+)"'))[1],'base64');
const defaultBrainBytes=zlib.gunzipSync(emb('WASM'));const brainBytes=mode==='default'?defaultBrainBytes:mode==='candidate'?fs.readFileSync(process.argv[4]):fs.readFileSync(path.join(dir,'archive/this_brain.wasm'));
const model=zlib.gunzipSync(fs.readFileSync(path.join(dir,'language/intent-model.bin.gz'))),obBytes=zlib.gunzipSync(emb('OBRAIN_WASM'));const ob=await import('data:text/javascript;base64,'+emb('OBRAIN_GLUE').toString('base64'));await ob.default({module_or_path:obBytes});
let nativeAdapter,SegmentedTransport;if(mode.startsWith('archive')){({nativeAdapter}=await import(pathToFileURL(path.join(dir,'archive/archive-worker.mjs'))));({SegmentedTransport}=await import(pathToFileURL(path.join(dir,'archive/segmented-transport.mjs'))));}
const enc=new TextEncoder,dec=new TextDecoder;const compiled=new Map();let coldCompileMs=0;async function instantiate(bytes,install){if(!compiled.has(bytes)){const c=performance.now();compiled.set(bytes,await WebAssembly.compile(bytes));coldCompileMs+=performance.now()-c;}return WebAssembly.instantiate(compiled.get(bytes)).then(x=>{let e=x.exports;if(install){let p=e.intent_model_input(model.length);new Uint8Array(e.memory.buffer,p,model.length).set(model);if(e.intent_model_install(model.length)!==1)throw Error('model refused')}return e})}
function call(engine,o){const b=enc.encode(JSON.stringify(o)),p=engine.native_input(b.length);if(!p)throw Error('native input');new Uint8Array(engine.memory.buffer,p,b.length).set(b);let q=engine.native_turn(b.length),r=JSON.parse(dec.decode(new Uint8Array(engine.memory.buffer,q,engine.native_output_len())));if(r.error)throw Error(r.error);return r}
function defaultSession(engine){let db=null,records=[],graph,lastCallMs,obrainModule=ob;const src=html.slice(html.indexOf('function native(request)'),html.indexOf('function persist()'));let api=eval('(function(){'+src+'; return {native,readDb,materialize,free(){db?.free()}}})()');api.materialize(api.native({op:'inspect',records:[]}));return{turn(s,research){let a=api.readDb(),r=api.native({op:'turn',text:s,input_mode:'text',records:a.records,actual_graph:a.graph,require_graph:true,allow_public_research:research});const native_ms=lastCallMs;api.materialize(r);r.bench_native_ms=native_ms;return r},tool(req,source){const a=api.readDb(),r=api.native({op:'tool_result',request_id:req.id,sources:[source],received_at:'2026-01-01T00:00:00Z',records:a.records,actual_graph:a.graph,require_graph:true});api.materialize(r);return r},seed(){return api.readDb().records},free:api.free}}
function memoryHandles(){const data=new Map(),open=new Set();const root={async getFileHandle(n,{create=false}={}){if(!data.has(n)&&!create){let e=new Error('not found');e.name='NotFoundError';throw e;}if(!data.has(n))data.set(n,Buffer.alloc(0));return {async createSyncAccessHandle(){if(open.has(n))throw Error('exclusive conflict');open.add(n);return{getSize(){return data.get(n).length},read(buf,{at=0}={}){const b=data.get(n);let len=Math.min(buf.length,Math.max(0,b.length-at));buf.set(b.subarray(at,at+len));return len},write(buf,{at=0}={}){let old=data.get(n),next=Buffer.alloc(Math.max(old.length,at+buf.length));old.copy(next);Buffer.from(buf).copy(next,at);data.set(n,next);return buf.length},truncate(len){let b=Buffer.alloc(len);data.get(n).copy(b,0,0,Math.min(len,data.get(n).length));data.set(n,b)},flush(){},close(){open.delete(n)}}}}},async removeEntry(n){if(open.has(n)||!/-head-[AB].opfs$/.test(n))throw Error('removal refused');data.delete(n)}};return{root,data,open}}

const e=await instantiate(brainBytes,true),s=defaultSession(e);
const fake={title:'Note fictive de perception',url:'https://fr.wikipedia.org/wiki/Objet_fictif',page_id:991007,excerpt:'Une citation illustrant le vocabulaire: « Le fanal de Velkar est rouge ». Ceci est un exemple sans preuve indépendante.'};
const checks={};
try{
 s.turn('Le fanal de Velkar est vert.',false);
 let before=s.seed();try{s.tool({id:'unmatched-synthetic'},fake)}catch(err){checks.unmatched_refused=true}
 checks.unmatched_no_change=JSON.stringify(before)===JSON.stringify(s.seed());
 const request=s.turn('Recherche des informations sur les fanaux de navigation.',true);
 checks.request_scoped=request.act==='research_request'&&request.tool_request?.provider==='wikipedia_fr_public_readonly_v1';
 before=s.seed();try{s.tool(request.tool_request,{...fake,url:'https://example.invalid/fixture'})}catch(err){checks.outside_provider_refused=true}
 checks.outside_no_change=JSON.stringify(before)===JSON.stringify(s.seed());
 const r=s.tool(request.tool_request,fake),after=s.seed(),delta=after.slice(before.length);
 checks.source_only=delta.length===1&&delta[0].body.kind==='research_result'&&r.act==='research_result'&&!r.tool_request&&!r.avatar_request;
 checks.original_fact_preserved=after.filter(x=>x.body.kind==='observation').length===1;
 const question=s.turn('Le fanal de Velkar est vert ?',false);
 checks.original_proof=question.world?.proof?.why?.[0]?.verdict==='follows';
 const all=Object.values(checks).every(Boolean)&&Object.keys(checks).length===8;
 console.log(JSON.stringify({brain:sha(brainBytes),model:sha(model),obrain:sha(obBytes),scope:'synthetic tool_result only; no real network or external action',checks,all,source_receipt:delta[0]},null,2));
 if(!all)process.exitCode=1;
}finally{s.free()}
