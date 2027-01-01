# Scalable recursive boutures witness

The exact #688 bounded recursive fixture (head 3cfb35fb, main.rs blob
9fab002e…) uses MAX_DEPTH=3, MAX_PATH=4, MAX_COST=8 and MAX_CANDIDATES=64.
Its five type states reject repeated types; its executor and candidate DFS
use native recursion. Reverse invalidation repeatedly scans all dependency
edges until fixed point. Those choices are reasonable for that fixture, not
a general rhizome schema ceiling. Removing MAX_DEPTH alone would risk the
native stack and exponential replay. This separate experiment reuses the
existing native UsageDesc, This Theory and descent, and real Obrain API at
the same public pins. It does not import unmerged #688 code or replace a
production catalogue.

## Native run (new directory only)

```sh
cargo generate-lockfile
cargo test --release --locked
cargo run --release --locked -- /new/synthetic/deep-bank
# Explicitly extend the resource budget and depth, not the schema:
cargo run --release --locked -- /new/synthetic/deep-bank-larger 16,256,1024,4096 5000 10000 20000000 5000
```

By default: two shapes (chain, shared Fibonacci-like dependency DAG) at
depths 3/16/64/256/1024, all 257 elements of an explicitly finite synthetic
residue domain. Each local usage has at most three steps and can refer to
another immutable version; descriptor arity is not a depth bound.

- The executor computes an iterative reachable closure, exact dependency
  IDs, Kahn topological order, memo slots and explicit node/edge/byte/
  operation resource limits. Logical unfolded expansion is accounted
  separately with a BigUint under the byte budget; no actual exponential
  traversal is performed beyond budget. Same-type composition is supported.
- The independent oracle computes symbolic affine coefficients from the
  fixture, not the graph or evaluator. Every admissible input is compared,
  before and after revision and after re-opening the real Obrain store.
- Native This descent chooses among actually qualified strategies, with an
  explicit same-cost memo preference. The expanded iterative alternative
  is evaluated exhaustively only when its exact logical cost fits the
  operation budget; a refusal is not a speed measurement.
- Native This proves representative invalidation endpoints from the actual
  stored dependency edges, correlated to item IDs; unrelated open stays
  open. Reverse adjacency closure must equal an independently known
  fixture set. Old versions are invalidated with an immutable receipt in
  an Obrain transaction. New versions are persisted inactive, re-read,
  exhaustively checked in an ephemeral candidate registry and promoted in
  one transaction with a qualification receipt. Historical versions and
  provenance remain. Actual cyclic executable dependencies, scope elevation
  and resource overrun are rejected without recursion or permission grant.
- Cyclic semantic implications are different: native This verifies an
  unseeded cycle open and a seeded cycle proving a consequence.
- Obrain native paths are new; flush/reopen compares the entire canonical
  archive of version payloads, active flags, dependencies, supersession
  and qualification/invalidation evidence links. No active user DB is used.
  Measurements include stage latencies, actual ops/input, queue and memo
  slots, serialized bytes and Linux process peak RSS (not isolated heap).
  A finite resource budget is not literal unbounded computation.

Native candidate is not yet locally compiled; exact CI is required.

## Executed independent Obrain WASM pilot

```sh
node page-dag.mjs /path/to/iris-V418/dist /new/synthetic/deep-wasm-archive
```

The measured in-memory pilot used the actual local Obrain WASM
e814a1467eab9fda138ac52ad5f05d00ab839a7a3eda233b573253058fa0fade.
Ten graph configurations, 257 inputs × three revisions/replays =
7,710/7,710 matches; every graph had six negative controls, all 60 refused.
This is JS graph mechanics plus real Obrain transactions/readback, not native
Rust qualification or physical disk durability. The new archive mode only
writes to a new directory outside the Iris page.

At depth 1024 shared DAG: 1,025 unique nodes, 2,047 edges, 1,023 shared
references; exact logical unfolded calls approximately 1.909 × 10^214, actual
memoized 1,025 operations/input and 1,025 slots. No claim of parallel
execution: the ready queue peaked at one. Before/after/fresh 257-value
exhaustive checks took 55.4/26.1/30.5 ms; reverse BFS 2.60 ms; actual
Obrain transaction invalidation 135.7 ms. Full lifecycle 14.68 s including
graph storage/readback/re-materialization. Archive 1,083,553 bytes, SHA
4fb1563a47f685fb48dfe3427e94e59e6f2345ee42907616a52a3fd890ed3e85.
All 1,025 old versions invalidated and refused, unrelated unaffected,
1,025 new version identities, fresh instance exact. Peak **sampled** Node
heap 44.9 MB for this scenario, not native RAM.

An independent actual V418 This Brain + Obrain semantic cycle run gave
A→B and B→A open/unproved without a seed, and B follows/proved after
asserting A. This is separate from rejecting cycles of executable calls.
No arbitrary autonomous schema synthesis, general intelligence or
indefinite execution is claimed.
