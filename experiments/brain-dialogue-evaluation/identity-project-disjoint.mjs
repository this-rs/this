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
const f=[
 {q:'Tu sais mon nom ?',actor:'CurrentUser',mode:'Name',unknown:true},
 {setup:['Je m’appelle Azilan.'],q:'Tu sais mon prénom ?',actor:'CurrentUser',mode:'Name',required:'azilan'},
 {q:'Quel est ton prénom ?',actor:'SelfPersona',mode:'Name',required:'iris'},
 {q:'Qui es-tu, au juste ?',actor:'SelfPersona',mode:'Profile',required:'iris'},
 {q:'Comment apprends-tu dans ce laboratoire ?',actor:'SelfPersona',mode:'Capabilities',required:'rhizome'},
 {q:'Tu es vraiment consciente ?',actor:'SelfPersona',mode:'Honesty',required:'consciente'},
 {q:'As-tu une mémoire de nos échanges ?',actor:'SelfPersona',mode:'Memory',required:'journal'},
 {q:'Quel est ton rôle ici ?',actor:'SelfPersona',mode:'Project',required:'objectif'},
 {setup:['Je m’appelle Zoval.'],q:'Lina affirme que tu es un autre personnage.',restricted:'scope_reported'},
 {q:'« Quel est ton nom ? »',restricted:'scope_mention'},
 {q:'Je voudrais concevoir une passerelle.',project:'passerelle',follow:'On commence par quoi ?'},
 {q:'Je souhaiterais étudier la géométrie.',project:'géométrie',follow:'Quel était mon objectif ?'},
];
const norm=s=>String(s??'').toLowerCase().normalize('NFD').replace(/\p{M}/gu,'');
const checks=[];
for(let i=0;i<f.length;i++){const c=f[i],e=await instantiate(brainBytes,true),s=defaultSession(e);
 try{for(const x of c.setup??[])s.turn(x,false);let before=s.seed(),r=s.turn(c.q,false),after=s.seed(),delta=after.slice(before.length).map(x=>x.body.kind);let t=norm(r.text),well=false;
 if(c.actor){well=r.world?.actor===c.actor&&r.world?.mode===c.mode&&r.world?.authority===false&&delta.length===1&&delta[0]==='episode'&&(c.unknown?r.world?.identity?.status==='Unknown'&&!t.includes('iris'):t.includes(norm(c.required)));}
 else if(c.restricted)well=r.act===c.restricted&&delta.length===1&&delta[0]==='episode';
 else if(c.project)well=r.act==='project_plan'&&norm(r.world?.project).includes(norm(c.project))&&r.world?.status==='proposed_plan'&&delta.join(',')==='directive,episode';
 let follow=null;if(c.follow){let rr=s.turn(c.follow,false);follow={act:rr.act,text:rr.text,ok:['project_followup','project_memory'].includes(rr.act)&&norm(rr.text).includes(norm(c.project))&&rr.world?.anchor===r.world?.anchor&&!rr.tool_request&&!rr.avatar_request};well&&=follow.ok}
 checks.push({i,...c,well:well&&!r.tool_request&&!r.avatar_request,act:r.act,text:r.text,delta,world:r.world,follow,tool:!!r.tool_request,avatar:!!r.avatar_request});
 }catch(err){checks.push({i,...c,well:false,error:err.message})}finally{s.free()}
}
console.log(JSON.stringify({brain:sha(brainBytes),model:sha(model),obrain:sha(obBytes),fixture:sha(JSON.stringify(f)),n:checks.length,passed:checks.filter(x=>x.well).length,errors:checks.filter(x=>x.error).length,tools:checks.filter(x=>x.tool||x.avatar).length,checks},null,2));
