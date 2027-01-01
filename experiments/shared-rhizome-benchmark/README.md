# Synthetic shared rhizome benchmark (prepared, not yet measured)

Actual pinned sources: Obrain b238f84b78e7d89a45e7b9117ab142aa77b6847b,
This d242c83b37dbbc5722845c26351bf563ff5d3f20.
The Obrain pin contains engine tests multi_writer_invariants.rs
(Arc<ObrainDB::open_substrate>, concurrent sessions, WAL reopen, first writer
wins conflicts) and multi_writer_bulk.rs (distinct bulk property slots).
This workload uses the first path, **one store and one graph**. It does not
test distinct databases or the internal solver parallelization. The user
rhizome, user databases, images, audio and third-party data are never read.

Each synthetic lens has one stable id and a versioned tree:
Rhizome -> Lens -> LensVersion -> Constraint -> Evidence -> Replay.
Train and held-out examples are disjoint, simple exact affine fixtures,
not physical measurements. The actual This resolver creates a receipt;
the exact theory JSON, result JSON and SHA-256 are persisted. Every third
lens receives a new measurement and revision. The old version is marked
inactive, historical receipt preserved and a new refutation linked to
prior version and new evidence. Every worker writes the same shared graph
through its own Obrain Session + transactions through the real engine.
No invented storage or credential handling.

An independent inventory oracle checks actual logical IDs, revision,
active flag, coefficient, held-out samples, proof status, counts, links,
receipt digest and native proof replay before and after revision, then
twice after WAL flush/drop/reopen. Explicit competing writes to the
same root must reject the second writer. Any failed write, unexpected
conflict, inconsistent result or partial replay rejects the case; no
hidden retries. 1/2/4/8 worker snapshots must match the sequential baseline.
Wall time includes real lens fit, native solver proof, graph transaction
write and worker synchronization, but excludes setup, graph-read
validation, replay verification, conflict witness and WAL flush
(which is measured separately). Throughput is proofs/commits per wall second,
not lexical tokens, not model generation. No distributed or physical claim.
GPU, TTS, photos, user DB, network services are not used.

Run on an isolated cloud environment with exact pinned crates:
    cargo test --release --locked --offline
    cargo run --release --locked --offline -- 128 3
Initial lock may need generation using authorized source/dependency access;
when no lock exists, run cargo generate-lockfile first then archive it.
Use bounded build jobs and compile once; do not run on the user Mac without
coordination. All databases are temporary and no user path can be supplied.
No measured result is claimed until native compilation and the executable
pass. Rustfmt was checked; exact engine API signatures and pin verified
read-only from local source. Runtime graph query support is still to qualify.

The dedicated CI job resolves a lock for this pinned independent experiment,
archives exact source SHA/tree, compiler, host CPU/cgroup quota and generated
lock before execution, and emits twelve per-run JSON measurements plus four
median/speedup rows only when all cases match the oracle. Initial local
offline lock generation reported that the exact This git revision was not
present in Cargo's cache. No compilation or benchmark was run on Mac.
The first CI result is a qualification gate, not a result predicted in advance.
