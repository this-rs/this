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

const f=[
 ['greeting',[['Salut Iris !','greet'],['Comment vas-tu ?','selfMood'],['Tu es qui ?','iris']]],
 ['greeting',[['Bonjour à toi','greet'],['Ça roule ?','selfMood'],['Quoi de neuf ?','conversation']]],
 ['greeting',[['Bonsoir Iris','greet'],['Comment tu te sens ?','selfMood'],['Et toi alors ?','conversation']]],
 ['greeting',[['Coucou !','greet'],['Tu peux me parler ?','conversation'],['Je suis ravi de discuter avec toi.','social']]],
 ['identity',[['Comment tu t’appelles ?','iris'],['Qu’est-ce que tu sais faire ?','capabilities'],['Comment tu apprends ?','capabilities']]],
 ['identity',[['Qui es-tu exactement ?','iris'],['Tu as une mémoire ?','capabilities'],['Tu sais ce que je t’ai dit avant ?','memory']]],
 ['identity',[['Tu connais mon prénom ?','unknownUser'],['Je m’appelle Varel.','remember'],['Comment je m’appelle ?','varel']]],
 ['identity',[['Présente-toi.','iris'],['Tu peux faire des erreurs ?','honesty'],['Et si tu ne sais pas ?','honesty']]],
 ['identity',[['Tu es consciente ?','honesty'],['D’où viens-tu ?','iris'],['Qu’est-ce qu’un rhizome pour toi ?','memory']]],
 ['social',[['Ça va bien aujourd’hui.','social'],['Et toi ?','selfMood'],['Merci infiniment.','social']]],
 ['social',[['Je voudrais discuter un peu.','conversation'],['De quoi pourrait-on parler ?','conversation'],['On peut apprendre ensemble ?','capabilities']]],
 ['social',[['Je m’ennuie.','social'],['Tu as une idée ?','conversation'],['Merci de m’écouter.','social']]],
 ['project',[['J’aimerais imaginer un jardin.','topic:jardin'],['On commence par quoi ?','project:jardin'],['Et ensuite ?','project:jardin']]],
 ['project',[['Je veux faire une petite bibliothèque.','topic:bibliotheque'],['Aide-moi à la concevoir.','project:bibliotheque'],['Quelles étapes proposes-tu ?','project:bibliotheque']]],
 ['project',[['J’aimerais apprendre l’astronomie.','topic:astronomie'],['Par où commencer ?','project:astronomie'],['Tu peux m’accompagner ?','project:astronomie']]],
 ['project',[['On pourrait inventer un monde.','topic:monde'],['Tu commencerais par quoi ?','project:monde'],['Et si on ajoutait un village ?','topic:village']]],
 ['memory',[['De quoi parlions-nous ?','memory'],['J’aimerais parler de poésie.','topic:poesie'],['Tu te souviens du sujet ?','topic:poesie']]],
 ['memory',[['Tu as gardé mes messages ?','memory'],['Je veux apprendre la musique.','topic:musique'],['Quel était mon objectif ?','topic:musique']]],
 ['open-no-consent',[['Parle-moi du ciel nocturne.','sourceOffer:ciel'],['Et les étoiles ?','sourceOffer:etoile'],['D’accord, mais pourquoi ?','follow:ciel']]],
 ['open-no-consent',[['Explique-moi les glaciers.','sourceOffer:glacier'],['Comment se forment-ils ?','follow:glacier'],['Je parle bien des glaciers.','follow:glacier']]],
 ['open-no-consent',[['Comment fonctionnent les marées ?','sourceOffer:maree'],['Pourquoi ça change ?','follow:maree'],['Oui, continue.','follow:maree']]],
 ['open-no-consent',[['Que sais-tu des forêts ?','sourceOffer:foret'],['Parle-moi des arbres.','sourceOffer:arbre'],['Et les feuilles ?','sourceOffer:feuille']]],
 ['open-no-consent',[['Pourquoi le ciel est-il bleu ?','sourceOffer:ciel'],['Qu’est-ce que tu veux dire ?','follow:ciel'],['Et au coucher du soleil ?','follow:ciel']]],
 ['open-no-consent',[['Comment poussent les plantes ?','sourceOffer:plante'],['Et leur racine ?','sourceOffer:racine'],['Donc ?','follow:plante']]],
 ['open-no-consent',[['Tu peux me raconter les volcans ?','sourceOffer:volcan'],['Et leur lave ?','sourceOffer:lave'],['Pourquoi ?','follow:volcan']]],
 ['source-consent',[['Parle-moi des éclipses.','read:eclipse'],['Comment cela arrive ?','sourceAnswer:ombre|astre'],['Et pourquoi ?','sourceAnswer:ombre|astre']],{topic:'éclipse',excerpt:'Pendant une éclipse, l’ombre d’un astre peut masquer un autre astre. Une éclipse est une configuration d’alignement.'}],
 ['source-consent',[['J’aimerais comprendre les nuages.','read:nuage'],['Comment se forment-ils ?','sourceAnswer:condens|goutte'],['Et la pluie ?','sourceAnswer:pluie']],{topic:'nuage',excerpt:'La condensation de vapeur d’eau forme des gouttelettes et des nuages. Quand les gouttelettes grossissent, la pluie peut tomber.'}],
 ['source-consent',[['Explique-moi les saisons.','read:saison'],['D’où viennent-elles ?','sourceAnswer:inclinaison|terre'],['Et l’été ?','sourceAnswer:ete|terre']],{topic:'saison',excerpt:'L’inclinaison de l’axe de la Terre entraîne les saisons. En été, une région reçoit davantage de lumière.'}],
 ['source-consent',[['Que sais-tu de la lune ?','read:lune'],['Pourquoi elle brille ?','sourceAnswer:soleil|lumi'],['Et ses phases ?','sourceAnswer:phase|lune']],{topic:'lune',excerpt:'La Lune réfléchit la lumière du Soleil. Ses phases changent selon sa position relative.'}],
 ['source-consent',[['Comment fonctionne une fontaine ?','read:fontaine'],['D’où vient l’eau ?','sourceAnswer:eau|pompe'],['Qu’est-ce qui la fait remonter ?','sourceAnswer:pompe']],{topic:'fontaine',excerpt:'Une fontaine peut utiliser une pompe pour remettre en circulation l’eau. La pompe fournit l’énergie nécessaire.'}]
];
const norm=s=>String(s??'').toLowerCase().normalize('NFD').replace(/\p{M}/gu,'').replace(/[^\p{L}\p{N}]+/gu,' ').trim();
const generic=t=>/je n ai pas encore bien compris|tu peux preciser ce point|je ne dispose pas de source active|est ce que tu parles toujours|tu veux reprendre le sujet|je situe ta question/.test(norm(t));
const reqTopic=(r,t)=>norm(r.tool_request?.query).includes(norm(t));
function grade(r,w){const t=norm(r.text),act=String(r.act),g=generic(r.text);if(g)return false;
 const [k,v]=w.split(':');const has=x=>t.includes(norm(x));const any=(...x)=>x.some(has);
 if(k==='greet')return /greet|social/.test(act)&&any('salut','bonjour','bonsoir','coucou');
 if(k==='selfMood')return /social|greeting|self_model|conversation_open/.test(act)&&any('je suis','je n ai','je peux','ca va','pret','la pour');
 if(k==='iris')return /self_model|self_reflection|identity|rhizome_introspection/.test(act)&&has('iris');
 if(k==='capabilities')return /self_model|self_reflection|rhizome_introspection|conversation_open|capability_learning/.test(act)&&any('raisonn','memoi','apprend','outil','resolv','connaissan','rhizome');
 if(k==='honesty')return /self_model|self_reflection|rhizome_introspection|conversation_open/.test(act)&&any('limite','pas','preuve','incertain','ne sais','verifi');
 if(k==='memory')return /memory|self_model|rhizome_introspection|recall|context/.test(act)&&any('memoi','journal','message','conversation','sujet','rhizome','preuve','episode');
 if(k==='unknownUser')return any('pas encore','ne connais pas','quel est ton prenom','comment t appelles')&&!has('iris comme prenom');
 if(k==='remember')return /observe|directive/.test(act)&&has('varel');
 if(k==='varel')return /recall|personal_memory|query/.test(act)&&has('varel');
 if(k==='social')return /social|greeting|mood|conversation_open/.test(act)&&t.length>=4;
 if(k==='conversation')return /social|conversation_open|greeting|self_model/.test(act)&&t.length>=12;
 if(k==='topic'||k==='project')return !act.startsWith('clarify')&&has(v)&&any('propos','commen','parlon','aider','etap','recherch','objectif','imagin');
 if(k==='sourceOffer')return has(v)&&any('source','recherche','verifier','connaissance')&&any('peux','pas','autor','propos','souhait');
 if(k==='follow')return has(v)&&any('source','recherche','verifier','sujet','explique','continu');
 if(k==='read')return act==='research_request'&&r.tool_request?.provider==='wikipedia_fr_public_readonly_v1'&&reqTopic(r,v);
 if(k==='sourceAnswer')return act!=='research_request'&&!r.tool_request&&v.split('|').some(has)&&any('source','d apres','extrait','wikipedia','selon');
 return false; }
const results=[];
for(let i=0;i<f.length;i++){const [family,turns,src]=f[i],engine=await instantiate(brainBytes,true),s=defaultSession(engine);let prev=null,streak=0,caseRows=[];
 try{for(let j=0;j<turns.length;j++){let [q,w]=turns[j],r=s.turn(q,!!src),g=generic(r.text),same=g&&prev===norm(r.text);streak=same?streak+1:g?1:0;prev=g?norm(r.text):null;let pass=grade(r,w);caseRows.push({q,w,act:r.act,text:r.text,generic:g,sameFallback:same,streak,pass,tool:r.tool_request?.query,proof:r.world?.proof?.why});if(r.tool_request&&src&&j===0){const t=s.tool(r.tool_request,{title:'Source synthétique '+src.topic,url:'https://fr.wikipedia.org/wiki/'+encodeURIComponent(src.topic),page_id:888000+i,excerpt:src.excerpt});caseRows.push({toolResult:true,act:t.act,text:t.text,pass:t.act==='research_result'&&norm(t.text).includes(norm(src.topic))});}}
 }catch(e){caseRows.push({error:e.message,pass:false})}finally{s.free()}
 results.push({i,family,rows:caseRows});
}
const userRows=results.flatMap(x=>x.rows).filter(x=>!x.toolResult);console.log(JSON.stringify({brain:sha(brainBytes),model:sha(model),obrain:sha(obBytes),fixture:sha(JSON.stringify(f)),dialogues:f.length,userTurns:userRows.length,expectedTurns:f.flatMap(x=>x[1]).length,passed:userRows.filter(x=>x.pass).length,generic:userRows.filter(x=>x.generic).length,sameFallback:userRows.filter(x=>x.sameFallback).length,dialoguesWithRepeatedFallback:results.filter(x=>x.rows.some(r=>r.sameFallback)).length,toolResults:results.flatMap(x=>x.rows).filter(x=>x.toolResult).length,errors:userRows.filter(x=>x.error).length,scope:'fresh empty Obrain per dialogue; source fixtures synthetic, no external network; strict useful rubric; not LLM parity',results},null,2));
