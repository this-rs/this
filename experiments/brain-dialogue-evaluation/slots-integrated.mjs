import fs from 'node:fs';import zlib from 'node:zlib';import path from 'node:path';import crypto from 'node:crypto';import {pathToFileURL} from 'node:url';
const dir=path.resolve(process.argv[2]),mode=process.argv[3]||'default';const html=fs.readFileSync(path.join(dir,'index.html'),'utf8'),sha=b=>crypto.createHash('sha256').update(b).digest('hex');
const emb=n=>Buffer.from(html.match(new RegExp('(?:^|[^A-Z_])'+n+'="([^"]+)"'))[1],'base64');
const defaultBrainBytes=zlib.gunzipSync(emb('WASM'));const brainBytes=mode==='default'?defaultBrainBytes:mode==='candidate'?fs.readFileSync(process.argv[4]):fs.readFileSync(path.join(dir,'archive/this_brain.wasm'));
const model=zlib.gunzipSync(fs.readFileSync(path.join(dir,'language/intent-model.bin.gz'))),obBytes=zlib.gunzipSync(emb('OBRAIN_WASM'));const ob=await import('data:text/javascript;base64,'+emb('OBRAIN_GLUE').toString('base64'));await ob.default({module_or_path:obBytes});
let nativeAdapter,SegmentedTransport;if(mode.startsWith('archive')){({nativeAdapter}=await import(pathToFileURL(path.join(dir,'archive/archive-worker.mjs'))));({SegmentedTransport}=await import(pathToFileURL(path.join(dir,'archive/segmented-transport.mjs'))));}
const enc=new TextEncoder,dec=new TextDecoder;const compiled=new Map();let coldCompileMs=0;async function instantiate(bytes,install){if(!compiled.has(bytes)){const c=performance.now();compiled.set(bytes,await WebAssembly.compile(bytes));coldCompileMs+=performance.now()-c;}return WebAssembly.instantiate(compiled.get(bytes)).then(x=>{let e=x.exports;if(install){let p=e.intent_model_input(model.length);new Uint8Array(e.memory.buffer,p,model.length).set(model);if(e.intent_model_install(model.length)!==1)throw Error('model refused')}return e})}
function call(engine,o){const b=enc.encode(JSON.stringify(o)),p=engine.native_input(b.length);if(!p)throw Error('native input');new Uint8Array(engine.memory.buffer,p,b.length).set(b);let q=engine.native_turn(b.length),r=JSON.parse(dec.decode(new Uint8Array(engine.memory.buffer,q,engine.native_output_len())));if(r.error)throw Error(r.error);return r}
function defaultSession(engine){let db=null,records=[],graph,lastCallMs,obrainModule=ob;const src=html.slice(html.indexOf('function native(request)'),html.indexOf('function persist()'));let api=eval('(function(){'+src+'; return {native,readDb,materialize,free(){db?.free()}}})()');api.materialize(api.native({op:'inspect',records:[]}));return{turn(s,research){let a=api.readDb(),r=api.native({op:'turn',text:s,input_mode:'text',records:a.records,actual_graph:a.graph,require_graph:true,allow_public_research:research});api.materialize(r);return r},seed(){return api.readDb().records},free:api.free}}
function memoryHandles(){const data=new Map(),open=new Set();const root={async getFileHandle(n,{create=false}={}){if(!data.has(n)&&!create){let e=new Error('not found');e.name='NotFoundError';throw e;}if(!data.has(n))data.set(n,Buffer.alloc(0));return {async createSyncAccessHandle(){if(open.has(n))throw Error('exclusive conflict');open.add(n);return{getSize(){return data.get(n).length},read(buf,{at=0}={}){const b=data.get(n);let len=Math.min(buf.length,Math.max(0,b.length-at));buf.set(b.subarray(at,at+len));return len},write(buf,{at=0}={}){let old=data.get(n),next=Buffer.alloc(Math.max(old.length,at+buf.length));old.copy(next);Buffer.from(buf).copy(next,at);data.set(n,next);return buf.length},truncate(len){let b=Buffer.alloc(len);data.get(n).copy(b,0,0,Math.min(len,data.get(n).length));data.set(n,b)},flush(){},close(){open.delete(n)}}}}},async removeEntry(n){if(open.has(n)||!/-head-[AB].opfs$/.test(n))throw Error('removal refused');data.delete(n)}};return{root,data,open}}

// Train only annotated lexical roles, never complete held-out utterances.
// Noun phrases and proposition keys originate in the actual Obrain journal.
const norm=s=>String(s??'').toLowerCase().normalize('NFD').replace(/\p{M}/gu,'');
const tokens=s=>norm(s).match(/[\p{L}\p{N}]+/gu)||[];
const training={colour:{question:['couleur','teinte','coloris'],values:['bleu','bleue','rouge','vert','verte','jaune','noir','noire','blanc','blanche','violet','violette','orange']},mass:{question:['poids','masse','lourd','leger'],values:['lourd','lourde','léger','légère','massif','massive']},material:{question:['matiere','materiau','composition'],values:['en bois','en métal','en verre','en pierre','en tissu','en plastique']},status:{question:['etat','statut','condition'],values:['ouvert','ouverte','fermé','fermée','actif','active','inactif','inactive','prêt','prête']}};
const frequency=new Map;for(const [slot,examples] of Object.entries(training))for(const role of ['question','values'])for(const x of examples[role]){const k=role+'/'+tokens(x).join(' ');if(!frequency.has(k))frequency.set(k,new Set);frequency.get(k).add(slot)}
function classify(role,x){const t=tokens(x),r=new Set;for(let i=0;i<t.length;i++)for(let j=i+1;j<=Math.min(i+3,t.length);j++){const v=frequency.get(role+'/'+t.slice(i,j).join(' '));if(v)for(const z of v)r.add(z)}return r.size===1?[...r][0]:null}
const scenarios=[];const rows=[
['Le coquillage de Zadri','est','violet','est','lourd','Quelle est la teinte du coquillage de Zadri ?','violet'],
['Le panneau de Nemoza','est','en pierre','est','jaune','De quelle matière est le panneau de Nemoza ?','en pierre'],
['La malle de Tivra','est','fermée','est','verte','Quel est l’état de la malle de Tivra ?','fermée'],
['Le tube de Sarven','est','léger','est','en métal','Le poids du tube de Sarven ?','léger'],
['La figurine de Leran','est','blanche','est','fragile','Son coloris ?','blanche'],
['Le portail de Morun','est','ouvert','est','massif','Et son statut ?','ouvert'],
['Le coffre de Denar','est','en bois','est','noir','Et sa composition ?','en bois'],
['La bille de Rekon','est','lourde','est','rouge','Et sa masse ?','lourde'],
['Le taffetas de Bovar','est','bleu','est','léger','Je voudrais connaître la couleur du taffetas de Bovar ?','bleu'],
['Le bouton de Xevan','est','actif','est','orange','Quel est son état ?','actif'],
['La gourde de Navir','est','en verre','est','verte','La matière de la gourde de Navir ?','en verre'],
['Le pavé de Jorak','est','massif','est','blanc','Sa masse ?','massif']];
for(let i=0;i<rows.length;i++){let [subject,p1,a,p2,b,q,expected]=rows[i];scenarios.push({kind:'admissible',facts:[subject+' '+p1+' '+a+'.',subject+' '+p2+' '+b+'.'],q,expected});}
scenarios.push(
{kind:'ambiguous slot',facts:['Le verre de Halor est bleu.','Le verre de Halor est vert.'],q:'Quelle est sa couleur ?',expected:null},
{kind:'no active evidence',facts:['Le verre de Halor est bleu.','Non, le verre de Halor n’est pas bleu.'],q:'Quelle est sa couleur ?',expected:null},
{kind:'unseen lexical role',facts:['Le verre de Halor est bleu.'],q:'Quelle est sa nuance chromatique ?',expected:null},
{kind:'unseen value',facts:['Le verre de Halor est azurin.'],q:'Quelle est sa couleur ?',expected:null},
{kind:'two roles',facts:['Le verre de Halor est bleu.','Le verre de Halor est lourd.'],q:'Quelle est sa couleur et sa masse ?',expected:null},
{kind:'explicit unknown entity',facts:['Le verre de Halor est bleu.'],q:'Quelle est la couleur du vase de Mivar ?',expected:null},
{kind:'statement',facts:['Le verre de Halor est bleu.'],q:'La couleur est importante.',expected:null},
{kind:'negated question',facts:['Le verre de Halor est bleu.'],q:'Ne me dis pas sa couleur ?',expected:null});
const results=[];
for(const fixture of scenarios){
const nativeEngine=await instantiate(brainBytes,true),s=defaultSession(nativeEngine);try{for(const t of fixture.facts)s.turn(t,false);
const read=s.seed(),observations=read.filter(r=>r.body.kind==='observation'&&r.body.prop),latest=[...read].reverse().find(r=>r.body.kind==='episode'&&r.body.focus)?.body.focus;
let baseline=s.turn(fixture.q,false),bpass=fixture.expected===null?baseline.act!=='typed_slot':baseline.act==='typed_slot'&&!!baseline.world?.proof?.why?.some(x=>x.proved&&x.verdict==='follows')&&norm(baseline.text).includes(norm(fixture.expected));
let slot=classify('question',fixture.q),syntactic=fixture.q.endsWith('?')&&!tokens(fixture.q).some(x=>['ne','pas'].includes(x));let props=[],refusal=null;
if(!slot||!syntactic)refusal='unknown or non-admissible question role';
if(!refusal){let qs=tokens(fixture.q),unique=[...new Set(observations.map(o=>o.body.prop.subject))],explicit=unique.filter(sub=>{let words=tokens(sub).slice(1);return words.every(x=>qs.includes(x))});let focus=explicit.length===1?explicit[0]:explicit.length===0&&qs.some(t=>['son','sa','ses','il','elle'].includes(t))?latest?.subject:null;
if(!focus)refusal='no unambiguous entity';else{let keyed=new Map;for(const o of observations){let p=o.body.prop;if(p.subject===focus&&classify('values',p.object)===slot)keyed.set(JSON.stringify(p),p)}props=[...keyed.values()];if(!props.length)refusal='no typed candidate'}
}
let proved=[];if(!refusal){for(const p of props){const e=await instantiate(brainBytes,true),session=defaultSession(e);try{for(const t of fixture.facts)session.turn(t,false);let r=session.turn(p.subject+' '+p.predicate+' '+p.object+' ?',false);if(r.world?.proof?.why?.some(x=>x.proved&&x.verdict==='follows'))proved.push({p,text:r.text,proof:r.world.proof.why})}finally{session.free()}}if(proved.length!==1)refusal='no unique certified current value'}
let candidate=refusal?null:proved[0],pass=fixture.expected===null?candidate===null:!!candidate&&norm(candidate.p.object)===norm(fixture.expected);results.push({kind:fixture.kind,q:fixture.q,expected:fixture.expected,baseline:{act:baseline.act,text:baseline.text,pass:bpass},candidate,refusal,pass,slot,props,readback_count:read.length});
}finally{s.free()}}
const positive=results.filter(x=>x.kind==='admissible'),neg=results.filter(x=>x.kind!=='admissible');console.log(JSON.stringify({brain:sha(brainBytes),model:sha(model),obrain:sha(obBytes),training,positive:{integrated:positive.filter(x=>x.baseline.pass).length,external:positive.filter(x=>x.pass).length,total:positive.length},negative:{external_refused:neg.filter(x=>x.pass).length,integrated_refused:neg.filter(x=>x.baseline.pass).length,total:neg.length},scope:'synthetic lexical-role annotation, known vocabulary, independently declared new utterances, actual native Obrain query proof on ephemeral cloned contexts; not integrated nor arbitrary lexical induction',results},null,2));