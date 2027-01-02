// Exercise both recovery branches with the actual page and archive WASMs.
// Only persistence is simulated. The separate browser suite uses OBrain OPFS.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { ArchiveTransport, nativeAdapter } from '../../crates/this-brain/web/archive/archive-worker.mjs';
import { SegmentedTransport } from './segmented-transport.mjs';

const load = path => new WebAssembly.Module(readFileSync(path));
const page = nativeAdapter(new WebAssembly.Instance(load(process.argv[2])).exports);
const worker = load(process.argv[3]);
const seed = page('seed', {op:'turn', text:'Salut', records:[]}).records;

async function recover(Transport, damage) {
  const wasm = nativeAdapter(new WebAssembly.Instance(worker).exports);
  const scope = 'test', epoch = 1;
  const {projection} = wasm('migrate', {records:seed, scope, context_epoch:epoch});
  let head = projection.head, lost = false, stages = 0, checks = 0;
  let durable = [...seed];
  function native(action, body) {
    if (action === 'stage') stages++;
    if (action === 'verify_readback') checks++;
    const value = wasm(action, body);
    if (action === 'commit') {
      lost = true;
      throw Error('ack lost after publication');
    }
    return value;
  }
  const db = {free() {}, persister() {}, executer_avec_parametres(_query, params) {
    head = JSON.parse(JSON.parse(params).payload);
  }};
  const host = new Transport({obrain:{Base:{ouvrir:async () => db}}, native, scope, epoch, name:'test'});
  host.head = head;
  host.readCapsule = selector => {
    const cap = structuredClone(selector);
    if (lost && damage) {
      // The dependency set, records and all digests still match.
      const bucket = cap.index.find(e => e.bucket.key === 'experience/frontier').bucket;
      assert.ok(bucket.dependencies.length >= 2);
      bucket.dependencies.reverse();
    }
    return cap;
  };
  if (Transport === ArchiveTransport) {
    host.db = db;
    host.readHead = () => head;
    host.putRecords = (_h, records) => durable.push(...records);
    host.putCheckpoint = () => {};
    host.readBatch = () => durable;
  } else {
    host.pointer = {head};
    host.slots = {
      read: async () => ({head}),
      publish: async (_old, next) => { head = next; return {head}; },
    };
    host.createSegment = async (_h, records) => { durable.push(...records); return {file:'test'}; };
    host.buildChain = async () => [{first:0, end:durable.length}];
    host.readBatch = async () => durable;
  }
  const pending = host.turn('Merci');
  if (damage) {
    await assert.rejects(pending, /index altéré/);
    assert.equal(host.head, null);
    await assert.rejects(host.turn('Merci'), /head/);
  } else {
    const result = await pending;
    assert.equal(result.status, 'reconciled_committed');
    assert.deepEqual(result.head, head);
    assert.ok(result.receipt.text);
  }
  assert.equal(stages, 1);
  assert.equal(checks, 1);
  assert.equal(head.version, seed.length + 1);
  assert.equal(durable.length, head.version);
}
for (const transport of [ArchiveTransport, SegmentedTransport]) {
  await recover(transport, false);
  await recover(transport, true);
  console.log(transport.name + ' verified readback, refused altered index, no retry');
}
