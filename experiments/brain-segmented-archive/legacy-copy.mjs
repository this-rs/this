// Laboratory only. Hold the source transport's exclusive Web Lock. Load both
// trusted modules from the host, never from an untrusted journal.
import { ArchiveTransport, nativeAdapter } from '../../crates/this-brain/web/archive/archive-worker.mjs';
import { SegmentedTransport } from './segmented-transport.mjs';

const canonical = x => Array.isArray(x) ? x.map(canonical) :
  x && typeof x === 'object' ? Object.fromEntries(Object.keys(x).sort().map(k => [k, canonical(x[k])])) : x;
function check(same, reason) {
  if (!same) throw Error(reason);
}
function equal(a, b) {
  return JSON.stringify(canonical(a)) === JSON.stringify(canonical(b));
}

// Stream both views into isolated readers. The old one must verify its own
// checkpoint. The current one also verifies every record *after* the split.
// No slot is published and no staged token ever leaves the source worker.
export async function openLegacyCopy(host, {expected, scope, epoch, currentModule, legacyModule}) {
  const segmented = host instanceof SegmentedTransport;
  check(segmented || host instanceof ArchiveTransport, 'unsupported archive transport');
  const source = structuredClone(expected);
  check(source && source.scope === host.scope && source.context_epoch === host.epoch,
        'wrong owner or epoch');
  const pointer = segmented ? structuredClone(host.pointer) : null;
  async function checkSource() {
    check(equal(host.head, source), 'stale local head');
    if (segmented) {
      check(equal(pointer?.head, source) && equal(host.pointer, pointer) &&
            equal(await host.slots.read(), pointer), 'stale segmented head');
    } else {
      check(equal(host.readHead(), source), 'stale archive head');
    }
  }
  await checkSource();
  const chain = segmented ? await host.buildChain(pointer) : [source];
  const {selector} = host.native('selector', {text:''});
  const readback = await host.readCapsule(selector, segmented ? chain : source);
  const plan = host.native('export_723', {head:source, readback, scope, context_epoch:epoch});
  const head = plan.projection.head;
  check(plan.status === 'prefix_723' && plan.external_effect === false && equal(plan.source, source)
        && head.scope === scope && head.context_epoch === epoch
        && head.version > 0 && head.version <= source.version
        && plan.omitted === source.version - head.version, 'invalid export plan');
  const current = nativeAdapter(new WebAssembly.Instance(currentModule).exports);
  const legacy = nativeAdapter(new WebAssembly.Instance(legacyModule).exports);
  current('open_begin', {head:source});
  legacy('open_begin', {head});
  let offset = 0;
  for (const link of chain) {
    const end = segmented ? link.end : source.version;
    while (offset < end) {
      const count = Math.min(128, end - offset);
      const records = await host.readBatch(link, offset, count);
      check(records.length === count, 'partial archive batch');
      current('open_batch', {records});
      if (offset < head.version) {
        legacy('open_batch', {records:records.slice(0, head.version - offset)});
      }
      offset += count;
    }
  }
  for (const [reader, target, capsule] of [[current, source, readback], [legacy, head, plan.selector]]) {
    check(equal(reader('open_finish').head, target), 'replay mismatch');
    const result = reader('verify_readback', {readback:capsule});
    check(result.status === 'verified' && equal(result.head, target), 'unverified index');
  }
  await checkSource();
  check(equal(host.native('verify_readback', {readback}).head, source), 'stale source');
  return {...plan, reader:legacy};
}
