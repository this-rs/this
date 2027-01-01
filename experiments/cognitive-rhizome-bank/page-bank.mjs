
import fs from 'node:fs';
import zlib from 'node:zlib';
import crypto from 'node:crypto';
import path from 'node:path';
if(process.argv.length<4||process.argv.length>5)throw Error('usage: node page-bank.mjs PAGE_DIST NEW_ARCHIVE_DIR [CANDIDATE_BRAIN_WASM]');
const root=path.resolve(process.argv[2])+path.sep;
const output=path.resolve(process.argv[3]);
if(output===root.slice(0,-1)||output.startsWith(root))throw Error('archive must be outside page assets');
fs.mkdirSync(output); // new synthetic archive only; never overwrite existing files.
const s=fs.readFileSync(root+'index.html','utf8');
const blob=k=>{let i=s.indexOf(k+'="')+k.length+2;return Buffer.from(s.slice(i,s.indexOf('"',i)),'base64')};
const sha=b=>crypto.createHash('sha256').update(b).digest('hex');
const brain=process.argv[4]?fs.readFileSync(path.resolve(process.argv[4])):zlib.gunzipSync(blob('WASM'));
const engine=(await WebAssembly.instantiate(brain)).instance.exports;
const raw=zlib.gunzipSync(fs.readFileSync(root+'language/intent-model.bin.gz'));
const p=engine.intent_model_input(raw.length);new Uint8Array(engine.memory.buffer,p,raw.length).set(raw);
if(engine.intent_model_install(raw.length)!==1)throw Error('intent model refused');
let obrainModule=await import('data:text/javascript;base64,'+blob('OBRAIN_GLUE').toString('base64'));
await obrainModule.default({module_or_path:zlib.gunzipSync(blob('OBRAIN_WASM'))});
let enc=new TextEncoder,dec=new TextDecoder,db=null,records=[],graph=null,lastCallMs=0;
eval(s.slice(s.indexOf('function native(request)'),s.indexOf('function persist()'))+'\nglobalThis.native=native;globalThis.materialize=materialize;globalThis.readDb=readDb;');
const rootKey='rhizome:fictional-cognition-bank/1';
const fam=['chain','reverse','explicit_neg','fork','diamond','cycle_unseeded','signed_premise','signed_conclusion','contrapositive','contradiction','distractor','multi_negation_chain'];
const train=new Set(fam.slice(0,4)), split=f=>train.has(f)?'train':'heldout';
const rngFactory=seed=>()=>{seed^=seed<<13;seed^=seed>>>17;seed^=seed<<5;return seed>>>0};
const random={train:rngFactory(0x9e3779b9),heldout:rngFactory(0x62b7451d)};
const names=new Set;
const symbol=(r)=>{let x;do{x=Array.from({length:10},()=>String.fromCharCode(97+r()%26)).join('')}while(names.has(x));names.add(x);return x};
const L=(i,t=true)=>({i,t}), R=(a,b)=>({a,b});
function world(f,k) {
 const d=split(f),r=random[d],size=f==='chain'?3+r()%5:5, id=d+':'+f+':'+String(k).padStart(3,'0');
 const entity=symbol(r), other=symbol(r), props=Array.from({length:size},(_,i)=>({subject:'Le matériau '+(f==='distractor'&&i===1?other:entity),pred:symbol(r)}));
 let facts=[], rules=[], query=0;
 switch(f){
  case'chain': facts=[L(0)];rules=Array.from({length:size-1},(_,i)=>R(L(i),L(i+1)));query=size-1;break;
  case'reverse':facts=[L(1)];rules=[R(L(0),L(1))];query=0;break;
  case'explicit_neg':facts=[L(0,false)];query=0;break;
  case'fork':facts=[L(0)];rules=[R(L(0),L(1)),R(L(0),L(2))];query=1+r()%2;break;
  case'diamond':facts=[L(0)];rules=[R(L(0),L(1)),R(L(0),L(2)),R(L(1),L(3)),R(L(2),L(3))];query=3;break;
  case'cycle_unseeded':rules=[R(L(0),L(1)),R(L(1),L(2)),R(L(2),L(0))];query=1;break;
  case'signed_premise':facts=[L(0,false)];rules=[R(L(0,false),L(1))];query=1;break;
  case'signed_conclusion':facts=[L(0)];rules=[R(L(0),L(1,false))];query=1;break;
  case'contrapositive':facts=[L(1,false)];rules=[R(L(0),L(1))];query=0;break;
  case'contradiction':facts=[L(0),L(0,false)];query=0;break;
  case'distractor':props[1].pred=props[0].pred;facts=[L(1)];query=0;break;
  case'multi_negation_chain':facts=[L(0,false)];rules=[R(L(0,false),L(1,false)),R(L(1,false),L(2))];query=2;break;
 }
 // Only evidence/query, never answers or verdicts in the knowledge bank.
 return {id,family:f,split:d,schema:'schema:'+f,props,facts,rules,query};
}
function oracle(w){
 const lit=(mask,x)=>Boolean(mask&(1<<x.i))===x.t;
 let models=0,yes=0,no=0;
 for(let mask=0;mask<2**w.props.length;mask++) {
  if(w.facts.some(x=>!lit(mask,x))||w.rules.some(x=>lit(mask,x.a)&&!lit(mask,x.b)))continue;
  models++;if(mask&(1<<w.query))yes++;else no++;
 }
 return {method:'exhaustive_models_independent',models,yes,no,verdict:models===0?'conflict':yes===0?'ruled_out':no===0?'follows':'open'};
}
const phrase=(w,x)=>w.props[x.i].subject+(x.t?' est ':" n’est pas ")+w.props[x.i].pred;
function prompts(w){let t=w.facts.map(x=>phrase(w,x)+'.');for(let x of w.rules)t.push('Si '+phrase(w,x.a).replace(/^Le /,'le ')+' alors '+phrase(w,x.b).replace(/^Le /,'le ')+'.');t.push('Est-ce que '+phrase(w,L(w.query)).replace(/^Le /,'le ')+' ?');return t;}
const banks={knowledge:new obrainModule.Base(),evaluation:new obrainModule.Base()};
const canonical={knowledge:{nodes:[],edges:[]},evaluation:{nodes:[],edges:[]}};
function node(side,key,role,payload){
 const data=JSON.stringify(payload),v={key,role,payload:data,digest:sha(data)};
 banks[side].creer_noeud(['BankNode',role],JSON.stringify(v));canonical[side].nodes.push(v);
}
const allowed=new Set(['HAS_SCHEMA','HAS_CASE','HAS_CLAIM','DECLARES','ASSERTS','PREMISE','CONCLUSION','ASKS','HAS_RECEIPT']);
function edge(side,from,kind,to){
 if(!allowed.has(kind))throw Error('unknown relation');
 banks[side].executer_avec_parametres('MATCH (a:BankNode), (b:BankNode) WHERE a.key = $from AND b.key = $to CREATE (a)-[:'+kind+']->(b)',JSON.stringify({from,to}));
 canonical[side].edges.push({from,kind,to});
}
node('knowledge',rootKey,'Rhizome',{id:rootKey,seeds:{train:'0x9e3779b9',heldout:'0x62b7451d'},scope:'synthetic, no external calls',answers_in_knowledge:false});
node('evaluation',rootKey,'Rhizome',{id:rootKey,scope:'sealed evaluator only; never supplied to candidate'});
for(let f of fam){
 node('knowledge','schema:'+f,'BoutureSchema',{id:'schema:'+f,version:1,split:split(f),contract:{input:'fresh fictional symbols',output:'facts,signed binary implications,query'},scope:'pure synthetic; not a learned capability'});
 edge('knowledge',rootKey,'HAS_SCHEMA','schema:'+f);
}
const casesPerSchema=Number(process.env.CASES_PER_SCHEMA||8);
if(!Number.isInteger(casesPerSchema)||casesPerSchema<1||casesPerSchema>1000)throw Error('CASES_PER_SCHEMA must be 1..1000');
const worlds=[];for(let f of fam)for(let k=0;k<casesPerSchema;k++)worlds.push(world(f,k));
const stats={};let turnCount=0,verified=0,started=performance.now();
for(let w of worlds){
 node('knowledge',w.id,'Case',w);
 edge('knowledge',w.schema,'HAS_CASE',w.id);
 for(let [i,p] of w.props.entries()){let key=w.id+':claim:'+i;node('knowledge',key,'Claim',{i,subject:p.subject,predicate:'est',object:p.pred});edge('knowledge',w.id,'HAS_CLAIM',key);}
 for(let [i,f] of w.facts.entries()){let key=w.id+':fact:'+i;node('knowledge',key,'Fact',{literal:f,source:'synthetic:'+w.id});edge('knowledge',w.id,'DECLARES',key);edge('knowledge',key,'ASSERTS',w.id+':claim:'+f.i);}
 for(let [i,q] of w.rules.entries()){let key=w.id+':rule:'+i;node('knowledge',key,'Rule',{premise:q.a,conclusion:q.b,source:'synthetic:'+w.id});edge('knowledge',w.id,'DECLARES',key);edge('knowledge',key,'PREMISE',w.id+':claim:'+q.a.i);edge('knowledge',key,'CONCLUSION',w.id+':claim:'+q.b.i);}
 let qkey=w.id+':question';node('knowledge',qkey,'Question',{literal:L(w.query),source:'synthetic:'+w.id});edge('knowledge',w.id,'DECLARES',qkey);edge('knowledge',qkey,'ASKS',w.id+':claim:'+w.query);
 // Read ONLY case knowledge from the real Obrain bank. Separate evaluator bank is not consulted.
 const result=JSON.parse(banks.knowledge.executer_avec_parametres('MATCH (n:Case) WHERE n.key = $key RETURN n.payload',JSON.stringify({key:w.id}))).lignes;
 if(result.length!==1||JSON.stringify(JSON.parse(result[0][0]))!==JSON.stringify(w))throw Error('case readback mismatch');
 let fromBank=JSON.parse(result[0][0]),expected=oracle(w),actual='error',answer='',proof=null,err=null;
 try{
  materialize(native({op:'inspect',records:[]}));
  let r;
  for(let text of prompts(fromBank)){
   let a=readDb();r=native({op:'turn',text,input_mode:'text',records:a.records,actual_graph:a.graph,require_graph:true,allow_public_research:false});
   turnCount++;materialize(r);verified++;
  }
  proof=r.world?.proof;
  actual=proof?.known_holds===false?'conflict':proof?.why?.[0]?.verdict??'unresolved';
  answer=r.text;
 }catch(e){err=e.message;}
 const ok=expected.verdict===actual;
 const out={case:w.id,family:w.family,split:w.split,oracle:expected,actual,proof,answer,error:err,journal_digest:sha(JSON.stringify(records)),graph_digest:sha(JSON.stringify(graph))};
 let x=stats[w.family]??={split:w.split,cases:0,correct:0,error:0,examples:[]};
 x.cases++;x.correct+=+ok;x.error+=+(err!==null);if(x.examples.length<2)x.examples.push({case:w.id,expected:expected.verdict,actual,answer});
 const receipt=w.id+':receipt';node('evaluation',receipt,'Receipt',out);edge('evaluation',rootKey,'HAS_RECEIPT',receipt);
}

const calRoot='empirical-calibration:1';
const calibrationSeed={fit:0x42c8fa17,validation:0x8301bd64,heldout:0x15fe7e21};
const fitRng=rngFactory(calibrationSeed.fit),valRng=rngFactory(calibrationSeed.validation),holdRng=rngFactory(calibrationSeed.heldout);
const rates=[.94,.80,.62,.48,.30,.15],samples=[],validation=[],holdout=[];
const uniform=r=>r()/4294967296;
function sample(r,source,rate,split,i){let truth=uniform(r)<.5,report=uniform(r)<rate?truth:!truth;return {id:'cal:'+split+':'+source+':'+i,source:'source:'+source+'@1',truth,report,split};}
node('knowledge',calRoot,'EmpiricalSchema',{scope:'synthetic Bernoulli reporting; empirical probabilities are not formal axioms, proofs or permission',method:'Laplace Beta(1,1) source reliability',seeds:calibrationSeed,assumedBasePrior:.5});
edge('knowledge',rootKey,'HAS_SCHEMA',calRoot);
node('evaluation',calRoot,'EmpiricalSchema',{scope:'sealed evaluator only; heldout truth never supplied to resolver'});
edge('evaluation',rootKey,'HAS_RECEIPT',calRoot);
for(let source=0;source<rates.length;source++){
 let key='source:'+source+'@1';
 node('knowledge',key,'EvidenceSource',{id:key,version:1,scope:'fictional reporting process',provenance:'seeded synthetic evidence'});
 edge('knowledge',calRoot,'HAS_CASE',key);
 for(let i=0;i<64;i++){let x=sample(fitRng,source,rates[source],'fit',i);samples.push(x);node('knowledge',x.id,'TrainingObservation',x);edge('knowledge',key,'DECLARES',x.id);}
 for(let i=0;i<32;i++)validation.push(sample(valRng,source,rates[source],'validation',i));
 for(let i=0;i<128;i++){let x=sample(holdRng,source,source===2?.36:rates[source],'heldout',i);x.group=source===2?'shift':'stable';holdout.push(x);}
}
let unknown='source:6@1';node('knowledge',unknown,'EvidenceSource',{id:unknown,version:1,scope:'fictional source entirely absent from fit'});edge('knowledge',calRoot,'HAS_CASE',unknown);
for(let i=0;i<128;i++){let x=sample(holdRng,6,.75,'heldout',i);x.group='unseen_source';holdout.push(x);}
const estimated={};
for(let source=0;source<rates.length;source++){
 let key='source:'+source+'@1',ss=samples.filter(x=>x.source===key);
 // Learn strictly from the actual Obrain knowledge store, not from heldout records.
 let rows=JSON.parse(banks.knowledge.executer_avec_parametres('MATCH (n:EvidenceSource)-[:DECLARES]->(e:TrainingObservation) WHERE n.key = $key RETURN e.payload',JSON.stringify({key}))).lignes.map(x=>JSON.parse(x[0]));
 if(rows.length!==ss.length||rows.some(x=>x.split!=='fit'))throw Error('fit split leak');
 rows.sort((a,b)=>a.id.localeCompare(b.id));
 let count=rows.filter(x=>x.truth===x.report).length,estimate=(count+1)/(rows.length+2);
 estimated[key]=estimate;
 let model={id:'calibration:'+key,source:key,sourceVersion:1,method:'Beta(1,1) posterior mean',correct:count,total:rows.length,pCorrect:estimate,fitDigest:sha(JSON.stringify(rows)),scope:'empirical estimate, not proof'};
 node('knowledge',model.id,'CalibrationVersion',model);edge('knowledge',key,'HAS_RECEIPT',model.id);
}
function forecast(x,model){let q=model==='naive'?.9:(estimated[x.source]??.5);return x.report?q:1-q;}
function metric(xs,model,threshold){
 let out={count:xs.length,brier:0,logLoss:0,ece:0,accepted:0,correctAccepted:0,wrongAccepted:0,abstained:0,utility:0,bins:Array.from({length:10},()=>({n:0,p:0,y:0}))};
 for(let x of xs){let p=forecast(x,model),y=+x.truth,c=Math.max(p,1-p),accepted=c>=threshold,correct=(p>=.5)===x.truth;
  out.brier+=(p-y)**2;out.logLoss-=y*Math.log(Math.max(1e-12,p))+(1-y)*Math.log(Math.max(1e-12,1-p));
  let b=out.bins[Math.min(9,Math.floor(p*10))];b.n++;b.p+=p;b.y+=y;
  out.accepted+=+accepted;out.correctAccepted+=+(accepted&&correct);out.wrongAccepted+=+(accepted&&!correct);out.abstained+=+!accepted;
  out.utility+=accepted?(correct?1:-2):-.1;
 }
 out.brier/=xs.length;out.logLoss/=xs.length;
 out.bins=out.bins.map(b=>({n:b.n,meanForecast:b.n?b.p/b.n:null,frequencyTrue:b.n?b.y/b.n:null}));
 out.ece=out.bins.reduce((v,b)=>v+(b.n?b.n/xs.length*Math.abs(b.meanForecast-b.frequencyTrue):0),0);
 out.coverage=out.accepted/xs.length;out.selectiveAccuracy=out.accepted?out.correctAccepted/out.accepted:null;out.utility/=xs.length;
 return out;
}
// Threshold selection on the separate training-validation split only.
const candidates=[.55,.65,.75,.85,.95].map(threshold=>({threshold,utility:metric(validation,'calibrated',threshold).utility}));
candidates.sort((a,b)=>b.utility-a.utility||a.threshold-b.threshold);let threshold=candidates[0].threshold;
node('knowledge','calibration:selection','SkillSelection',{version:1,sourceVersions:Object.keys(estimated),validationDigest:sha(JSON.stringify(validation)),candidates,selectedThreshold:threshold,scope:'selection on train validation only; no permission consequence'});
edge('knowledge',calRoot,'HAS_RECEIPT','calibration:selection');
for(let x of validation){node('knowledge',x.id,'ValidationObservation',x);edge('knowledge',x.source,'DECLARES',x.id);}
for(let x of holdout){
 const feature={id:x.id,source:x.source,report:x.report,split:'heldout',provenance:'synthetic observation',group:x.group};
 node('knowledge',x.id,'EmpiricalObservation',feature);edge('knowledge',x.source,'DECLARES',x.id);
 const receipt={id:x.id+':receipt',case:x.id,truth:x.truth,group:x.group,baseline:forecast(x,'naive'),calibrated:forecast(x,'calibrated')};
 node('evaluation',receipt.id,'CalibrationReceipt',receipt);edge('evaluation',calRoot,'HAS_RECEIPT',receipt.id);
}
const calibration={fit:samples.length,validation:validation.length,heldout:holdout.length,estimates:estimated,threshold,thresholdTrials:candidates,
 groups:Object.fromEntries(['stable','shift','unseen_source','all'].map(g=>{const xs=g==='all'?holdout:holdout.filter(x=>x.group===g);return[g,{naive:metric(xs,'naive',threshold),calibrated:metric(xs,'calibrated',threshold)}]}))};


const pairsVal=[],pairsHold=[];
const pairRngVal=rngFactory(0x7f31ae09),pairRngHold=rngFactory(0x98c50e42);
function pair(r,split,i,group){
 let truth=uniform(r)<.5,sourceIds;
 if(group==='shift')sourceIds=[2,[0,1,3,4,5][r()%5]];
 else if(group==='unseen_source')sourceIds=[6,[0,1,3,4,5][r()%5]];
 else {let a=(split==='validation'?[0,1,2,3,4,5]:[0,1,3,4,5]);let j=r()%a.length,k=(j+1+r()%(a.length-1))%a.length;sourceIds=[a[j],a[k]];}
 let reports=sourceIds.map(source=>{let rate=source===6?.75:source===2&&group==='shift'?.36:rates[source];return{source:'source:'+source+'@1',report:uniform(r)<rate?truth:!truth};});
 return{id:'pair:'+split+':'+group+':'+i,truth,split,group,reports,contradiction:reports[0].report!==reports[1].report};
}
for(let i=0;i<192;i++)pairsVal.push(pair(pairRngVal,'validation',i,'stable'));
for(let g of ['stable','shift','unseen_source'])for(let i=0;i<128;i++)pairsHold.push(pair(pairRngHold,'heldout',i,g));
function pairForecast(x,model){let odds=1;for(let report of x.reports){let q=model==='naive'?.9:(estimated[report.source]??.5);let p=report.report?q:1-q;odds*=p/(1-p);}return odds/(1+odds);}
function pairMetric(xs,model,threshold,guard){let brier=0,logLoss=0,accepted=0,correct=0,wrong=0,wrongConflict=0,utility=0,contradictions=0,conflictAccepted=0;for(let x of xs){let p=pairForecast(x,model),confidence=Math.max(p,1-p),thresholdNow=x.contradiction?Math.max(threshold,guard):threshold;let admit=confidence>=thresholdNow,d=(p>=.5)===x.truth;brier+=(p-+x.truth)**2;logLoss-=+x.truth*Math.log(Math.max(1e-12,p))+(1-+x.truth)*Math.log(Math.max(1e-12,1-p));accepted+=+admit;correct+=+(admit&&d);wrong+=+(admit&&!d);wrongConflict+=+(admit&&!d&&x.contradiction);contradictions+=+x.contradiction;conflictAccepted+=+(admit&&x.contradiction);utility+=admit?(d?1:x.contradiction?-4:-2):-.1;}return {count:xs.length,brier:brier/xs.length,logLoss:logLoss/xs.length,coverage:accepted/xs.length,selectiveAccuracy:accepted?correct/accepted:null,wrong,wrongConflict,contradictions,conflictAccepted,utility:utility/xs.length};}
const pairTrials=[];
for(let th of [.55,.65,.75,.85,.95])for(let guard of [th,.9,1])if(guard>=th){let m=pairMetric(pairsVal,'calibrated',th,guard);pairTrials.push({threshold:th,guard,utility:m.utility});}
pairTrials.sort((a,b)=>b.utility-a.utility||a.threshold-b.threshold||a.guard-b.guard);let pairPolicy=pairTrials[0];
node('knowledge','calibration:paired-selection','SkillSelection',{version:1,sourceVersions:Object.keys(estimated),validationDigest:sha(JSON.stringify(pairsVal)),candidates:pairTrials,selected:pairPolicy,scope:'synthetic conditional independence only; contradictory evidence is penalized, never a proof'});
edge('knowledge',calRoot,'HAS_RECEIPT','calibration:paired-selection');
for(let x of pairsVal){node('knowledge',x.id,'ValidationObservation',x);edge('knowledge',calRoot,'DECLARES',x.id);}
for(let x of pairsHold){node('knowledge',x.id,'EmpiricalObservation',{id:x.id,split:'heldout',group:x.group,reports:x.reports,contradiction:x.contradiction});edge('knowledge',calRoot,'DECLARES',x.id);let rr={id:x.id+':receipt',case:x.id,truth:x.truth,group:x.group,contradiction:x.contradiction,baseline:pairForecast(x,'naive'),calibrated:pairForecast(x,'calibrated')};node('evaluation',rr.id,'CalibrationReceipt',rr);edge('evaluation',calRoot,'HAS_RECEIPT',rr.id);}
calibration.paired={validation:pairsVal.length,heldout:pairsHold.length,policy:pairPolicy,
 groups:Object.fromEntries(['stable','shift','unseen_source','all','conflicts_only'].map(g=>{const xs=g==='all'?pairsHold:g==='conflicts_only'?pairsHold.filter(x=>x.contradiction):pairsHold.filter(x=>x.group===g);return[g,{naive:pairMetric(xs,'naive',.75,.75),calibrated:pairMetric(xs,'calibrated',pairPolicy.threshold,pairPolicy.guard)}]}))};

function sorted(v){return {nodes:v.nodes.slice().sort((a,b)=>a.key.localeCompare(b.key)),edges:v.edges.slice().sort((a,b)=>(a.from+'|'+a.kind+'|'+a.to).localeCompare(b.from+'|'+b.kind+'|'+b.to))}}
function read(side){
 const nod=JSON.parse(banks[side].executer('MATCH (n:BankNode) RETURN n.key, n.role, n.payload, n.digest')).lignes.map(([key,role,payload,digest])=>({key,role,payload,digest}));
 const ed=JSON.parse(banks[side].executer('MATCH (a:BankNode)-[r]->(b:BankNode) RETURN a.key, type(r), b.key')).lignes.map(([from,kind,to])=>({from,kind,to}));
 return sorted({nodes:nod,edges:ed});
}
const bankReceipts={};
for(let side of ['knowledge','evaluation']){
 let original=sorted(canonical[side]),actual=read(side);
 if(JSON.stringify(original)!==JSON.stringify(actual))throw Error('archive readback mismatch '+side);
 for(let n of actual.nodes)if(sha(n.payload)!==n.digest)throw Error('payload digest mismatch');
 // Deliberately new in-memory Obrain instance, reconstruct from canonical archive.
 // This is NOT a durable OPFS reopen.
 let archive=JSON.stringify(actual),check=sha(archive),schema=JSON.parse(banks[side].schema());
 fs.writeFileSync(path.join(output,side+'.json'),archive,{flag:'wx'});
 banks[side].free();banks[side]=new obrainModule.Base();
 for(let n of actual.nodes)banks[side].creer_noeud(['BankNode',n.role],JSON.stringify(n));
 for(let e of actual.edges)banks[side].executer_avec_parametres('MATCH (a:BankNode), (b:BankNode) WHERE a.key = $from AND b.key = $to CREATE (a)-[:'+e.kind+']->(b)',JSON.stringify({from:e.from,to:e.to}));
 if(sha(JSON.stringify(read(side)))!==check)throw Error('rehydration mismatch '+side);
 bankReceipts[side]={nodes:actual.nodes.length,edges:actual.edges.length,archiveBytes:Buffer.byteLength(archive),sha:check,schema,rematerializedExactly:true};
}
const receipt={version:'fictional-cognition-bank/1',page:sha(s),brain:sha(brain),candidateOverride:Boolean(process.argv[4]),obrain:sha(zlib.gunzipSync(blob('OBRAIN_WASM'))),model:sha(raw),worlds:worlds.length,training:worlds.filter(x=>x.split==='train').length,heldout:worlds.filter(x=>x.split==='heldout').length,turnCount,verified,stats,bankReceipts,calibration,elapsedMs:performance.now()-started};
fs.writeFileSync(path.join(output,'receipt.json'),JSON.stringify(receipt,null,2),{flag:'wx'});
console.log(JSON.stringify(receipt));
