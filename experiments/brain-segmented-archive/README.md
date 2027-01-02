# Segmented browser context laboratory (opt-in only)

Stacked on the durable context lab (#690), preserving its Rust/native contracts and the old journal. Uses immutable Obrain segment snapshots with range-indexed replay, two bounded redundant metadata heads under Web Locks, and same-origin local modules. No user database or existing namespace is opened, migrated or removed. Only inactive head metadata of the new namespace is replaced. Interrupted unpublished segments remain unreachable; committed heads are reconciled on restart.

Node filesystem OPFS fixture, genuine Brain release and Obrain: 10,006 initial records; 100 new native turns; 30,809,460→36,253,926 bytes; median +56,192 bytes per turn; max head slots 27,860 bytes; median 67.2 ms. Five injected failures checked, actual Chromium Worker termination still required. Test fresh 10k projection, 100 native turns, old recall, corrections, stale writer, restart and five crash boundaries under real OPFS. Reopen cost is linear; segment index and new knowledge grow. This is not a claim of unlimited cognition or broader conversation parity.

The hosted application stays unchanged. No external actions, no publication of user data, no migration by default.
## Replay across reader generations

The original #723 worker rejects the `reading.references` field carried by #725.
An unmodified reader cannot verify newer reference bindings or newly rendered
project replies. Removing those fields breaks the record chain. Keep the modern
journal and its authenticated head. Never switch its worker in place.

The opt-in `export_723` action computes a separate recovery point. It requires
the current head, the re-read empty-subject capsule, a distinct scope and a
higher context epoch. It includes all records through the last complete episode
before the first unsupported producer. It excludes any writes attached to that
producer, reports the number of records left on the source in `omitted`, and
refuses an empty prefix. It never advances an OBrain head.

In the laboratory, call `openLegacyCopy` from `legacy-copy.mjs` while holding
the source transport's exclusive lock. Supply the authenticated source head,
a fresh destination identity and pinned, trusted WebAssembly modules. The helper
streams the stored records in batches to fresh workers, verifies the entire
source including the suffix, reopens the prefix on #723, checks both indices
and rechecks the published source pointer. The returned reader is a private
in-memory copy. Any change to that copy is independent of the authoritative
journal. There is no automatic writeback, publication or reconciliation between
the two histories. A consistent hash chain alone does not authenticate its owner.

The optional `speaker_v2` marker distinguishes newly rendered project episodes
from their original producer. The original directive, quoted input and anchors
are unchanged. Replay verifies the specified producer and rejects a mixed
rendering. The French grammar covers a limited set of possessives and explicit
negative imperatives. Free replies keep their existing evidence contract.

Run the paired test from a checkout containing the pinned ancestors with Node
and a Rust toolchain supporting wasm32-unknown-unknown.

```sh
cargo build -p this-brain --release --no-default-features --features lab-archive-worker --target wasm32-unknown-unknown
mkdir -p target/brain-receipts
cp target/wasm32-unknown-unknown/release/this_brain.wasm target/brain-receipts/lab-archive-worker.wasm
bash experiments/brain-segmented-archive/qualify-compat.sh target/brain-receipts
```

The test builds #723 and #725 in isolated target directories, records both
locks, and reproduces the initial refusal before checking migrations,
concurrent revisions and the compatible copy. It uses real Rust modules with
synthetic dialogues and an in-memory storage fixture. A browser interruption
test on real OPFS and the private Iris evaluation are separate qualifications.
