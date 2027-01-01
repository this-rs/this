# Native active collection witness
Separate synthetic experiment, no production or user assets; native This and
Obrain are pinned to the same public versions as #688/#694. It does not import
their experiment code or require the private Iris page. No browser/WASM
artifact, private database, executable code induction or tool authority.
The previously executed local WASM/Node pilot selected active probes in this
finite family; its observed results are not represented as a successful run
of this new native integration. A separate local rustc test of the math module
passed two tests, and an independent driver rechecked the predeclared fixture
counts (11 active / 200 exhaustive / 22 three-probe expert / 336 signed heldout).
The exact native Obrain/This integration is **pending dedicated CI**.

## Contract
48 explicitly enumerated positive planar quadratic forms:
a²x²+b²y²+cxy (a,b in 1..4; c in −1,0,1).
25 declared measurement locations and 48 disjoint signed holdout points per
admitted synthetic fixture. Integer coordinates within ±1000 mm; outputs
mm². The independent measurement oracle is a separate module. The learner
does not consume oracle coefficients: it requests observations only.
The generic reused operation is squared planar norm plus a bounded candidate
cross term. This is a declared finite experiment, not learned arbitrary laws,
real acoustics, body mechanics, control, or general cognition.

The native Rust histogram computes worst residual candidate count, collision
sum, location cost, deterministic tie break. Independent pair enumeration
checks the score. Actual This descent selects an optimal candidate under a
fixed resource budget; the native Theory certifies eligible / excluded /
unresolved final forms. Ambiguity is not authority, and exhaustion never
promotes. A native proof distinguishes stale dependent version from an open
unrelated claim (open is not false). Selection space and oracle are known
synthetic fixtures, not a general problem generator.

Actual Obrain substrate stores immutable collection, version and evidence
nodes; typed edges encode membership, dependencies, observations, rejections,
qualification and revision lineage. After every measurement, WAL flush and
reopen verify canonical record bytes, digest and edge equality and reconstruct
survivors from the persisted observations. New context signature is grouped
only after heldout qualification; a changed fixture invalidates only its
previous version while keeping original node contents. The same signed
holdouts are repeated after reopening, and native decisions are replayed from
persisted ranking data or eligibility predicates. SHA256 is integrity checking
in a controlled store, not an external attestation or access-control claim.

Compare to exhaustive scanning of all 25 locations, and a strong fixed
two-axis + diagonal expert. Counts and durations are separate for active
evaluation/replay/heldout and baseline training. No CPU speedup claimed;
host work, proof and WAL costs are not included in the baseline train-only
timings. Expected counts must be met exactly by the CI (not assumed).

## Run
Only a new temporary directory is allowed:
```sh
cargo generate-lockfile
cargo test --release --locked -- --nocapture
cargo run --release --locked -- /new/synthetic/path
```
The dedicated workflow records the exact checkout/tree, compiler, lockfile,
source hashes, executed tests and JSON witness; no merge or production wiring.
