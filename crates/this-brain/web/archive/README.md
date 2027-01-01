# Continuité longue — laboratoire opt-in

This stacked draft extends the cognitive foundation head with a separate,
experimental archive path. The default lab_turn / V417 256-record guard is
unchanged. No network/voice/camera action is admitted by the new archive.

## Native host: existing RecoveryStore, not a second storage backend

Build the lab-durable-context feature. ContextSession takes the existing
authenticated this_harness::durable::RecoveryKey and RecoveryStore port.
The archive head lives in a domain-separated conversation key
context-head/<digest(principal,scope,conversation)> in that same store, with
monotonic CAS revision and context epoch. The actual archive graph is in Obrain.

1. migrate_old verifies the original journal without modifying it.
2. Persist migration_projection() into immutable Obrain records, checkpoint
   and rhizome buckets. Read back the entire migration **once** and the selector.
   publish_migration verifies them natively and CAS-publishes from absence.
3. On each turn read selector(subject) through Obrain, including all
   dependency/tombstone records and Merkle paths; pass to stage. This stages
   original Record digests, sequence and previous, not a renumbered journal.
4. Persist the tentative delta and its checkpoint; read back the selected
   closure and **all newly staged records**. publish_staged validates and
   uses RecoveryStore::compare_and_swap. Ambiguous errors reconcile by fresh
   load; a different head requires reopen. cancel_if_unpublished only
   rolls back when the authenticated previous head is still canonical.
5. Native process reopen loads trusted head through RecoveryStore, validates the
   original append-only records once, then retrieves bounded capsules per turn.

The exact old prefix and old V417 journal remain exportable. Supported archive
events are explicit in Rust; migration refuses an unsupported historical event
without modifying the legacy journal. Full old cognitive/scene/voice/skill
parity is **not** claimed. Capsule budget is 64 records/32 buckets per current
query; unresolved closure is UNKNOWN/refusal, not false. The archive itself has
no 256-record cap. A future hierarchical index must handle arbitrarily large
single-topic closure, not silently omit dependencies. Initial checkpoint and
reopen are linear; incremental record Merkle update hashes only affected branches,
but current metadata-index assembly and in-memory tree copies still scale.

## Read-only explicit multi-goal producer receipt (native host)

With `lab-durable-context`, `ContextSession::prepare_act_read(store, raw)`
can produce bounded proof bytes for the existing explicit multi-goal producer;
`qualify_act_read(store, raw, bytes)` verifies them against the session's current
canonical RecoveryStore envelope, read before and after the operation.
Both refuse an unpublished, pending, stale or foreign head and reuse the
existing outer speech-admission guard. This is a
producer-specific read-only proposal, not the global conversation selector,
a GoalLifecycle transition, any tool grant, or an execution Accord.

The producer readset is derived from the session's already validated archive
checkpoint: same archive identity, record root, sequence, scope and epoch.
It reuses the record Merkle tree, constructs a local index for the latest
record and the exact last social boundary (or its known absence), and
admits at most two records, three index buckets and 64 KiB of serialized
proof. A restored capsule never defines its own trusted head. The derived
index head is not published to RecoveryStore or Obrain; recomputing it on
host reopen requires the ordinary authenticated archive replay. Record-tree
cloning and index assembly are still not constant-time. No new store,
migration, browser RPC or default dialogue behavior is introduced.

## Browser worker: separately qualified owner-local persistence

archive-worker.mjs directly uses genuine Obrain Web Base.ouvrir/persister
inside a dedicated worker with exclusive Web Locks. One Obrain file holds archive,
versioned identity/cognition/knowledge/experience buckets and ContextHead.
No default site changes. Browser owner-local namespace is not authenticated
multi-user production authorization; native hosted applications use the
ContextSession RecoveryStore adapter above. The browser protocol performs the
same expected-head comparison under an exclusive lock, and reconciles ambiguous
publication by reopening actual Obrain journal. It does not claim to execute the
Rust async RecoveryStore trait from browser JS.

Compile This Brain WASM with lab-archive-worker, and provide its bytes and the
existing pinned Obrain WASM/glue from the host. The worker exposes only
init/turn/head/close. Native archive RPC is feature-gated. Restore batches are
limited to 128 records and verified once against the checkpoint head (no 1.5MB
single input requirement). Normal turn re-reads only selected graph records;
checkpoint metadata currently duplicates version-specific buckets and the
Obrain journal persistence cost must be measured, not assumed constant.

The page may load archive-client.js and instantiate IrisArchiveClient
with workerUrl, brainBytes, obrainBytes, obrainGlue, readLegacy, onState;
readLegacy obtains window.__nativePage.readDb().records.
An explicit trusted click starts migration; only after success may the page
route ask to client.turn(text) when active. Display receipt.text only
after outer status committed/reconciled_committed. Do not call the old
processNative (it would rewrite legacy records); render the committed text
through the existing safe bubble and optional speech output, update head/version
and capsule receipt. Unsupported turns must be shown as refused, never replayed
silently against the legacy backend. Closing archive mode preserves both stores;
the legacy journal does not include subsequent archive-only turns and must not
be silently called the current state.

## Qualification

- Rust synthetic 100/1k/10k append-only records: old fact recall, correction,
  cross-subject rule, stale focus, pending one-shot confirmation/consumption,
  wrong scope/epoch/version, missing bucket/event, incremental root vs full oracle.
- Native actual RecoveryStore trait adapter tests use a mock atomic store: race,
  ambiguous write reconciliation, refusal and rollback; independent actual Obrain
  persisted readback witness already exists. This workflow compiles full harness.
- Dedicated browser job builds exact pinned Obrain Web and Brain WASM, then
  uses existing Ubuntu ChromeDriver and actual localhost OPFS dedicated Worker.
  Synthetic old journal migration and fresh reopen, 10k native-generated archive
  seeded in a QA-only worker, new natural turns, correction, new fact, scope/lock
  refusal and reopen. Browser results are required before opt-in exposure.
- No active user database, microphone, camera, private assets, external tool
  actions, or site deployment.
