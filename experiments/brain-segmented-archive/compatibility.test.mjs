// Original #723 and #725 archive workers, then the candidate. The historical
// modules must reproduce their divergent behavior before checking the bridge.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {ArchiveTransport, nativeAdapter} from '../../crates/this-brain/web/archive/archive-worker.mjs';
import {SegmentedTransport} from './segmented-transport.mjs';
import {openLegacyCopy} from './legacy-copy.mjs';
const modules = [];
const sha = bytes => createHash('sha256').update(bytes).digest('hex');
const log = (test, value) => console.log(JSON.stringify({test,...value}));
const binaryHashes = new Set();
const [old, base, candidate] = process.argv.slice(2).map((path,i) => {
  const b = readFileSync(path), module = new WebAssembly.Module(b);
  assert.deepEqual(WebAssembly.Module.imports(module), []);
  modules.push(module);
  const n = [723,725,726][i];
  assert(!binaryHashes.has(sha(b)), "Shared output or stale Cargo artifact");
  binaryHashes.add(sha(b));
  log('binary',{n, sha256:sha(b), bytes:b.length});
  return () => nativeAdapter(new WebAssembly.Instance(module).exports);
});
assert(old && base && candidate && modules.length === 3);
const scope = 'origin-iris', context_epoch = 7;
function refused(label, fn, cause) {
  let failure;
  try { fn(); } catch(error) { failure = error; }
  assert(failure && failure.constructor===Error, label+' did not fail in the native API');
  if(cause) assert.match(failure.message, cause, label);
  log('refused',{label, message:failure.message});
}
function inspect(make, records, graph) {
  const options = graph ? {actual_graph:graph,require_graph:true} : {};
  const result = make()('page',{op:'inspect',records,...options});
  assert.deepEqual(result.records,records);
  if(graph) assert.deepEqual(result.graph,graph);
  return result;
}
function dialogue(make, inputs, initial = []) {
  let state = inspect(make,initial), turns = [];
  for(const text of inputs) {
    const next = make()('dialogue',{op:'turn',text,input_mode:'text',
      records:state.records, require_graph:true, actual_graph:state.graph,
      allow_public_research:false});
    assert.deepEqual(next.records.slice(0,state.records.length),state.records);
    assert(next.tool_request == null && next.avatar_request == null);
    turns.push([text, next.act, next.text]);
    state = next;
  }
  inspect(make,state.records,state.graph);
  return {state,turns};
}
function migrate(make, records, identity = {scope,context_epoch}) {
  const {projection:p,external_effect} = make()('migrate',{records,...identity});
  assert.equal(external_effect,false);
  assert.deepEqual(p.records,records);
  assert.equal(p.head.scope,identity.scope);
  assert.equal(p.head.context_epoch,identity.context_epoch);
  assert.equal(p.head.version,records.length);
  assert.equal(p.head.archive_head,records.at(-1).digest);
  for(const [i,record] of records.entries()) {
    assert.equal(record.seq,i);
    assert.equal(record.previous,i ? records[i-1].digest : '');
  }
  return p;
}
function reopen(make,{head,records}) {
  const native = make();
  assert.equal(native('open_begin',{head}).status,'opening');
  for(let i=0; i<records.length; i+=2) {
    const batch = records.slice(i,i+2);
    const res = native('open_batch',{records:batch});
    assert.equal(res.accepted,i+batch.length);
    assert.equal(res.required,records.length);
  }
  const done = native('open_finish');
  assert.equal(done.status,'opened');
  assert.deepEqual(done.head,head);
  return native;
}
function admit(label,make,p,graph) {
  inspect(make,p.records,graph);
  const reopened = reopen(make,p);
  const identity = {scope:p.head.scope,context_epoch:p.head.context_epoch};
  assert.deepEqual(migrate(make,p.records,identity),p);
  const {selector,head} = reopened('selector',{text:'Merci.'});
  assert.deepEqual(head,p.head);
  assert.deepEqual(reopened('verify_readback',{readback:selector}).head,p.head);
  log('admitted',{label,head:p.head});
}
function reject723(label,p) {
  for(const [op,f] of [
    ['inspect',()=>inspect(old,p.records)],
    ['migrate',()=>migrate(old,p.records)],
    ['open',()=>reopen(old,p)]]) {
    refused(label+'/'+op,f,/unknown field .references./);
  }
}
function fixture(label,make,texts,prefix=[]) {
  const {state,turns} = dialogue(make,texts,prefix);
  const p = migrate(make,state.records);
  log('fixture',{label,turns,head:p.head});
  return {p,graph:state.graph};
}
const v5 = fixture('723-v5',old,[
  'Inès prend du thé et Jade du café.', 'Finalement, elle préfère une infusion.',
  'Merci !', 'Jade.', 'Et pour Jade ?']);
assert(v5.p.records.some(r=>r.body.act==='grounding_v5_ask'));
assert.match(v5.p.records.at(-1).body.output,/infusion/);
const v5project = fixture('723-project',old,['Je prépare mon mariage.', 'On commence par quoi ?']);
assert.match(v5project.p.records.at(-1).body.output,/mon mariage/);
for(const [n,f] of [['v5',v5],['project',v5project]]) {
  admit('723→723-'+n,old,f.p,f.graph);
  admit('723→725-'+n,base,f.p,f.graph);
}
const travel = ['Départ pour Rome mardi à 11 h.', 'Retour vendredi soir.',
  'Ah non, on part mercredi finalement.', 'Quel jour est le départ ?'];
const v6 = fixture('725-v6',base,travel,v5.p.records);
assert.equal(v6.p.records[v5.p.records.length].body.act,'grounding_v6_listen');
assert.equal(v6.p.records.at(-1).body.reading.references.selected.target,v6.p.records[v5.p.records.length].digest);
assert.match(v6.p.records.at(-1).body.output,/mercredi/);
admit('723+725→725',base,v6.p,v6.graph);
reject723('723+725→723',v6.p);
const solo = fixture('725-v6-alone',base,travel);
admit('725→725',base,solo.p,solo.graph);
reject723('725→723',solo.p);
const project = ['Je prépare mon mariage.', 'J’aimerais construire une table pour ma tante et mon cousin.', 'On commence par quoi ?'];
const v5mixed = fixture('725-project',base,project,v5.p.records);
assert.match(v5mixed.p.records.at(-1).body.output,/ma tante et mon cousin/);
admit('725-project→723',old,v5mixed.p,v5mixed.graph);
for(const [n,f] of [['723-v5',v5],['723-project',v5project],['725-v6',v6],['725-v6-alone',solo],['725-project',v5mixed]]) {
  admit(n+'→726',candidate,f.p,f.graph);
}
const current = fixture('726-v6',candidate,travel,v5.p.records);
assert.deepEqual(current,v6);
const now = fixture('726-project',candidate,project,v5.p.records);
assert.deepEqual(now.p.records.slice(0,v5.p.records.length),v5.p.records);
const updates = now.p.records.slice(v5.p.records.length).filter(r=>r.body.kind==='episode');
assert.equal(updates.length,3);
assert.match(updates[0].body.output,/ton mariage/);
for(const {body} of updates.slice(1)) assert.match(body.output,/ta tante et ton cousin/);
for(const [n,make] of [[723,old],[725,base]]) {
  refused('726-project→'+n+'/inspect',()=>inspect(make,now.p.records));
  refused('726-project→'+n+'/migrate',()=>migrate(make,now.p.records));
  refused('726-project→'+n+'/open',()=>reopen(make,now.p));
}
admit('726-project→726',candidate,now.p,now.graph);
function exportRequest(native) {
  const {head,selector:readback} = native('selector',{text:''});
  assert.equal(readback.subject,'');
  return {head,readback,scope:'safe-fork',context_epoch:head.context_epoch+1};
}
function bridge(label,p,expectedPrefix) {
  const source = reopen(candidate,p);
  const request = exportRequest(source);
  const original = JSON.stringify(p);
  assert.deepEqual(request.head,p.head);
  const result = source('export_723',request);
  assert.equal(result.status,'prefix_723');
  assert.equal(result.external_effect,false);
  assert.deepEqual(result.source,p.head);
  assert.equal(result.omitted,p.records.length - expectedPrefix.length);
  const {projection:{head,buckets},selector} = result;
  assert.equal(head.version,expectedPrefix.length);
  const records = p.records.slice(0,head.version);
  assert.deepEqual(records,expectedPrefix);
  const fork = {head,buckets,records};
  assert.deepEqual(fork,migrate(old,expectedPrefix,{scope:request.scope,context_epoch:request.context_epoch}));
  const legacy = reopen(old,fork);
  assert.deepEqual(legacy('verify_readback',{readback:selector}).head,head);
  assert.deepEqual(source('verify_readback',{readback:request.readback}).head,p.head);
  assert.deepEqual(source('export_723',request),result);
  assert.equal(JSON.stringify(p),original);
  admit(label+'→fork→723',old,fork);
  log('fork',{label,source:p.head,head,omitted:result.omitted});
  return {source,request,result,fork};
}
bridge('all-v5',v5.p,v5.p.records);
const choice = fixture('723-choice',old,[
  'J’ai mis ma clé rouge dans le tiroir.', 'J’ai rangé ma clé verte dans le salon.', 'Où est ma clé ?']);
const originalChoice = choice.p.records.at(-1).body.reading.choice;
assert.equal(originalChoice.selected,null);
assert.deepEqual(originalChoice.versions, [choice.p.records[0].digest,choice.p.records[2].digest]);
admit('723-choice→726',candidate,choice.p,choice.graph);
const pending = bridge("pending-v5",choice.p,choice.p.records);
for(const [text,answer] of [['La rouge.',/tiroir/],['La verte.',/salon/]]) {
  const branch = dialogue(old,[text],choice.p.records).state;
  assert.deepEqual(dialogue(candidate,[text],pending.fork.records).state.records,branch.records);
  assert.match(branch.text,answer);
  const updated = branch.records.at(-1).body.reading.choice;
  assert.equal(updated.root,choice.p.head.archive_head);
  assert(originalChoice.versions.includes(updated.selected));
  admit('723-choice-'+text+'→726',candidate,migrate(old,branch.records),branch.graph);
}
bridge('project-v1',v5mixed.p,v5mixed.p.records);
bridge('project-v2',now.p,v5.p.records);
// Historical planning decisions stay replayable. A new veto can only
// close the current turn, even when it follows a plausible update.
const mixed = ['Je veux préparer ma réunion, mais ne change rien.'];
const past = fixture('725-conflicting-request',base,mixed,v5.p.records);
assert.equal(past.p.records.at(-1).body.act, 'project_plan');
admit('historical-conflicting-request→726',candidate,past.p,past.graph);
const declined = fixture('726-conflicting-request',candidate,mixed,v5.p.records);
assert.equal(declined.p.records.at(-1).body.act, 'scope_declined');
assert.equal(declined.p.records.length, v5.p.records.length+1);
bridge('declined',declined.p,v5.p.records);
const {source,request,result,fork} = bridge('v5+v6',v6.p,v5.p.records);
const onlyProject = fixture('726-project-without-prefix',candidate,[project[0]]);
for(const p of [solo.p,onlyProject.p]){
  const native = reopen(candidate,p);
  refused('no-complete-turn/'+p.head.version,()=>native('export_723',exportRequest(native)),/aucun tour/);
}
const invalid = {
  'same-scope':x=>x.scope=scope,
  'case-alias':x=>x.scope=scope.toUpperCase(),
  'path':x=>x.scope='../other',
  'stale-epoch':x=>x.context_epoch=context_epoch-1,
  'same-epoch':x=>x.context_epoch=context_epoch,
  'unsafe-epoch':x=>x.context_epoch=2**53,
  'wrong-source-epoch':x=>x.head.context_epoch++,
  'wrong-source-scope':x=>x.head.scope+='x',
  'wrong-source-version':x=>x.head.version--,
  'wrong-source-root':x=>x.head.records_root=x.head.index_root,
  'readback-revision':x=>x.readback.observed_version--,
  'readback-hole':x=>x.readback.entries.pop(),
  'readback-range':x=>x.readback.loaded_ranges=[],
  'readback-index':x=>x.readback.index.pop(),
  'readback-record':x=>x.readback.entries[0].record.body.output='altéré',
  'readback-extra':x=>x.readback.entries[0].record.ignored='extra',
  'fork-readback':x=>x.readback=result.selector,
};
for(const [label,damage] of Object.entries(invalid)) {
  const x = structuredClone(request);
  damage(x);
  refused('export/'+label,()=>source('export_723',x));
}
assert.deepEqual(source('export_723',request),result);
const delayed = reopen(candidate,v6.p);
delayed('open_begin',{head:v6.p.head});
refused('export/opening',()=>delayed('export_723',request),/cours/);
const changed = structuredClone(v6.p);
changed.records.at(-1).body.reading.references.selected.target=changed.records[1].digest;
refused('altered-proof/inspect',()=>inspect(candidate,changed.records));
refused('altered-proof/open',()=>reopen(candidate,changed));
const damagedFork = structuredClone(fork);
damagedFork.records.at(-1).body.output='pizza';
refused('altered-fork/723',()=>reopen(old,damagedFork));
// Real worker staging and native commit. The host storage is a copy in memory.
function append(label,make,p,text,guards=false) {
  const session = reopen(make,p);
  const stale = session('selector',{text}).selector;
  const send = () => session('stage',{text,readback:stale});
  if(guards) {
    const preview = send();
    refused('export/staging',()=>session('export_723',request),/attente/);
    refused('rollback/advanced',()=>session('rollback',{token:preview.token,persisted_head:preview.next}));
    const rolled = session('rollback',{token:preview.token,persisted_head:p.head});
    assert.deepEqual(rolled.head,p.head);
    assert.deepEqual(session('export_723',request),result);
  }
  const staged = send();
  assert.equal(staged.receipt.external_effect,false);
  assert.deepEqual(staged.expected,p.head);
  const next = {head:staged.next,buckets:staged.buckets,records:[...p.records,...staged.records]};
  const readback = reopen(make,next)('selector',{text}).selector;
  assert.deepEqual(readback,staged.readback_selector);
  const ack = {token:staged.token,published_head:next.head,readback};
  refused(label+'/bad-token',()=>session('commit',{...ack,token:ack.token+'0'}));
  refused(label+'/old-head',()=>session('commit',{...ack,published_head:p.head}));
  refused(label+'/old-readset',()=>session('commit',{...ack,readback:stale}),/STALE/);
  const status = session('commit',ack);
  assert.deepEqual(status.head,next.head);
  assert.equal(status.status,'committed');
  assert.equal(status.external_effect,false);
  refused(label+'/duplicate-ack',()=>session('commit',ack));
  if(guards) refused('export/advanced',()=>session('export_723',request),/divergente/);
  log('append',{label,text,answer:staged.receipt.text,head:next.head});
  return next;
}
// A newly recognized veto applies only to the new turn. Replay the
// historical plan unchanged and compare both current write paths.
for (const [label,text] of [
  ['elision', 'Je veux préparer ma réunion, mais n’enregistre rien.'],
  ['colon', 'Je veux préparer ma réunion : ne change rien.'],
]) {
  const prior = dialogue(base,[text],v5.p.records).state;
  assert.equal(prior.act,'project_plan');
  admit('veto-'+label+'-history',candidate,migrate(base,prior.records),prior.graph);
  const fresh = dialogue(candidate,[text],v5.p.records).state;
  assert.equal(fresh.act,'scope_declined');
  assert.equal(fresh.records.length,v5.p.records.length+1);
  const archived = append('veto-'+label,candidate,v5.p,text);
  assert.deepEqual(archived.records,fresh.records);
}
const oldNext = append('fork',old,fork,'Merci !');
admit('legacy-fork-after-write→726',candidate,oldNext);
const latest = append('source',candidate,v6.p,'Quel jour est le départ ?',true);
assert.match(latest.records.at(-1).body.output,/mercredi/);
assert.deepEqual(latest.records.slice(0,v6.p.records.length),v6.p.records);
assert.notEqual(latest.head.scope,oldNext.head.scope);
admit('current-after-write→726',candidate,latest);
bridge('current-after-write',latest,v5.p.records);
const persisted = append('new-project',candidate,v5.p,project[0]);
assert.match(persisted.records.at(-1).body.output,/ton mariage/);
admit('project-after-write→726',candidate,persisted);
bridge('project-after-write',persisted,v5.p.records);
// Two isolated sessions and one in-memory head. Each stages a different
// version of the same selected event. Only the published branch gets an ACK.
function contend(p, text) {
  const native = reopen(candidate,p);
  const staged = native('stage',{text,readback:native('selector',{text}).selector});
  assert.equal(staged.receipt.act,'grounding_v6_revise');
  assert.deepEqual(staged.expected,p.head);
  return {native,staged};
}
const a = contend(v6.p,'Le départ est repoussé à samedi.');
const b = contend(v6.p,'Le départ est repoussé à dimanche.');
assert.equal(a.staged.next.version,b.staged.next.version);
assert.notEqual(a.staged.next.records_root,b.staged.next.records_root);
assert.deepEqual(a.staged.receipt.world.references.selected,b.staged.receipt.world.references.selected);
const durable = structuredClone(v6.p);
function publish({staged}) {
  if(JSON.stringify(staged.expected)!==JSON.stringify(durable.head))return false;
  durable.records.push(...staged.records);
  durable.head=staged.next;
  durable.buckets=staged.buckets;
  return true;
}
assert.equal(publish(a),true);
assert.equal(publish(b),false);
const actual = reopen(candidate,durable)('selector',{text:''}).selector;
const publication = {published_head:durable.head,readback:actual};
refused('competing/other-head',()=>b.native('commit',{...publication,token:b.staged.token}),/divergente/);
refused('competing/other-capsule',()=>b.native('commit',{...publication,published_head:b.staged.next,token:b.staged.token}),/STALE/);
refused('competing/other-token',()=>b.native('commit',{...publication,token:a.staged.token}),/divergente/);
refused('competing/rollback-after-publication',()=>b.native('rollback',{persisted_head:durable.head,token:b.staged.token}),/avancé/);
assert.deepEqual(a.native('commit',{...publication,token:a.staged.token}).head,durable.head);
const restored = reopen(candidate,durable);
const query = 'Quel jour est le départ ?';
const recovered = restored('stage',{text:query,readback:restored('selector',{text:query}).selector});
assert.match(recovered.receipt.text,/samedi/);
assert.doesNotMatch(recovered.receipt.text,/dimanche/);
assert.deepEqual(restored('rollback',{token:recovered.token,persisted_head:durable.head}).head,durable.head);
log('same-version-race',{admitted:durable.head,rejected:b.staged.next,answer:recovered.receipt.text});
function longPrefix() {
  const producer = old();
  const seed = dialogue(old,['Salut']).state.records;
  const {projection:p} = producer('migrate',{records:seed,scope,context_epoch});
  while(p.records.length<260) {
    const text='Merci.';
    const {selector}=producer('selector',{text});
    const staged=producer('stage',{text,readback:selector});
    assert.deepEqual(staged.expected,p.head);
    p.records.push(...staged.records);
    assert.deepEqual(staged.readback_selector.entries.at(-1).record,p.records.at(-1));
    const ack=producer('commit',{token:staged.token,published_head:staged.next,readback:staged.readback_selector});
    assert.equal(ack.external_effect,false);
    p.head=ack.head;
    p.buckets=staged.buckets;
  }
  assert.equal(p.head.version,260);
  return p;
}
const large = longPrefix();
log('large-prefix',{head:large.head});
reopen(old,large);
reopen(base,large);
const longCurrent = append('large',candidate,large,'Départ pour Rome mardi à 11 h.');
assert.equal(longCurrent.records.at(-1).body.act,'grounding_v6_listen');
const longSource = reopen(candidate,longCurrent);
const split = longSource('export_723',exportRequest(longSource));
assert.deepEqual(split.source,longCurrent.head);
assert.equal(split.omitted,1);
assert.equal(split.projection.head.version,large.records.length);
const copied = longCurrent.records.slice(0,split.projection.head.version);
assert.deepEqual(copied,large.records);
const oldReader = reopen(old,{...split.projection,records:copied});
assert.deepEqual(oldReader('verify_readback',{readback:split.selector}).head,split.projection.head);
log('large-fork',{head:split.projection.head,source:split.source,omitted:split.omitted});

// Use actual workers and the two host APIs. Only persistent storage is
// simulated. Include damage outside the exported prefix and a moving head.
async function copy(Transport, fault) {
  const host = new Transport({native:reopen(candidate,v6.p),scope,epoch:context_epoch,name:'lab'});
  const data = structuredClone(v6.p);
  host.head = data.head;
  host.readHead = () => data.head;
  host.pointer = {head:host.head, generation:4};
  host.slots = {read:async () => ({head:data.head, generation:4})};
  host.buildChain = async () => [{end:2},{end:data.head.version}];
  host.readCapsule = selector => {
    if (fault === 'index') selector.index.pop();
    return selector;
  };
  host.readBatch = (_link, offset, count) => {
    if (fault === 'head') data.head = {...data.head, records_root:data.head.index_root};
    const batch = data.records.slice(offset, offset+count);
    if (fault === 'missing') batch.pop();
    return batch;
  };
  if (fault === 'suffix') data.records.at(-1).body.output = 'invalid';
  const result = await openLegacyCopy(host, {expected:v6.p.head, scope:fork.head.scope,
    epoch:fork.head.context_epoch, legacyModule:modules[0], currentModule:modules[2]});
  assert.deepEqual(result.projection.head, fork.head);
  assert.deepEqual(result.reader('selector',{text:'Merci.'}).head, fork.head);
  assert.deepEqual(data, v6.p);
  assert.deepEqual(host.native('selector',{text:''}).head, v6.p.head);
}
for (const Transport of [ArchiveTransport, SegmentedTransport]) {
  await copy(Transport);
  for (const [fault,reason] of [['head',/stale/], ['missing',/partial archive/],
    ['suffix',/chaîne archive invalide/], ['index',/index|preuve|incompl|absent/]]) {
    await assert.rejects(copy(Transport,fault), reason);
  }
  log('host-copy',{transport:Transport.name, refused:4});
}
log('matrix-complete',{status:'ok'});
