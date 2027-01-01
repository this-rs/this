# Synthetic cognitive rhizome bank

Independent executable witness. It uses the same pinned This Theory, existing
`UsageDesc` type and Obrain native substrate APIs as the separate recursive
bouture (#688) and indexed cognition (#689) witnesses. Those experiments are
not merged prerequisites and no implementation or claim is imported from an
unmerged PR. This bank does not implement a second production resolver or
autonomous learning engine.

## Native run (Rust)

```sh
cargo generate-lockfile
cargo test --release --locked
cargo run --release --locked -- /new/synthetic/bank-96 8
# explicit larger run; 12 × 834 = 10,008 worlds
cargo run --release --locked -- /new/synthetic/bank-10008 834
```

The output path must not exist; no existing data stores are opened. The
knowledge substrate, independent evaluation substrate and conditional publication
head are separate. The generator builds 12 versioned declared schemas: four
training topologies and eight topology-held-out families, different seeds and
symbols. The solver reads the case via the genuine Obrain text index and typed
graph relations, not from evaluator labels. It evaluates hard synthetic facts and
signed implications using the actual This Theory. The independent oracle counts
all satisfying assignments of the bounded world and distinguishes entails,
refutes, open and inconsistent. Proof items identify actual input facts/rules.
The proof is about declared premises, not objective truth or natural language.

For empirical reliability, the bank stores source versions, fitting observations,
validation-only threshold selection, held-out **reports without answers**, and
physically separate held-out outcomes/metrics. It measures Brier, log loss,
reliability error, abstention coverage, selective accuracy, and wrong-conflict
penalty. The synthetic pair model assumes conditional independence only here.
No weights modify hard formal evidence or permissions. Distribution shifts and
unseen sources are measured independently, not edited out. The model is a
Bayesian count estimator, not a demonstration of general learning.

After both stores are flushed and reopened their entire canonical payload/hash
and relation snapshots must match. The publication head uses a one-writer
conditional update on the exact expected sentinel and rejects a stale expected
head; a reopened head is checked. This is not a multiwriter or cross-store
atomicity claim. Both archive JSONs and both actual native databases are saved
as synthetic evidence, including mismatches. No production data is used.
The native witness is unqualified until exact CI passes.

## Actual Iris page/WASM comparison (JS bridge only)

```sh
node page-bank.mjs /path/to/iris-V418/dist /new/synthetic/page-archive
# To compare an exact candidate WASM against the same page/Obrain/model bytes:
node page-bank.mjs /path/to/iris-V418/dist /new/synthetic/candidate-archive /path/to/this_brain.wasm
```

This executes the original page's actual `native`, `readDb`, `materialize`
functions using local WASM and local learned-intent weights, without a UI,
network or active browser storage. The new archive directory must be outside
the page assets. It uses genuine in-memory Obrain instances and exact
re-materialization from the canonical archive, **not** durable OPFS. The
default 96 worlds are the same split scheme as above. The archive and receipt
record exact input SHA-256s and all outcomes. To raise the count set
`CASES_PER_SCHEMA` (1..1000); 10,008 is opt-in and not already qualified.

A pre-candidate V418 execution (page 02cfb35373b6b0656e363023223782d8c2bdebc4a529b767e6816a74d6b8ddd2, Brain
22c3aae2d1a59eb15a0c170d042c1902394f1d1efa5991414bde22a73892b5f0,
Obrain e814a1467eab9fda138ac52ad5f05d00ab839a7a3eda233b573253058fa0fade)
executed 96 formal worlds, 341 actual page-path turns with 341 verified Obrain
readbacks, 96/96 formal verdicts. The separate wider language benchmark
(146 scenarios, 450 actual turns) exposed major implicit-language, correction
and explanation failures. These formal results are not LLM parity.

The combined in-memory bank (including empirical pairs) had knowledge 2,991
nodes / 3,480 edges and evaluator 1,378 nodes / 1,377 edges, exact canonical
re-materialization, knowledge SHA 6b94e97591f64a630c732520fe6e7b99382c545681edec5b68ef231061949d10,
evaluation SHA 24cd6e0634b422a137d3fdb246f48db3a1c396ed1d4169f78a2566f1acaa706a.
384 fit, 192 single-source validation, 896 single-source held-out: stable
Brier 0.364 -> 0.169, log loss 1.077 -> 0.511, selective accuracy 55.8% ->
86.2% with coverage 100% -> 60%. Shifted source remained poorly calibrated;
unseen source abstained. For 192 paired validation and 384 held-out pairs,
184 reports disagreed: calibrated accepted 119, of which 12 were wrong.
Those counterexamples are retained; empirical confidence is not a proof.

## Fair future comparison

Offer competing systems the same read-only indexed evidence and question within
each case, not oracle labels, evaluator access or another system's answer.
Freeze the held-out topologies, language constructions and scoring oracle prior
to evaluation; use new unseen splits after development. Report formal
correctness separately from comprehension, expression, provenance, uncertainty,
long-dialogue continuity and latency. These schema instances are reusable
declared structures; no proof of system-generated schema induction is claimed.

### Calibration decimal readback regression

The failed native CI at e15c91f4d8a73f486c873341f4c895d71d98ab50 retained exact synthetic calibration payloads (artifact 18348458310, SHA-256 5f91b133b4a6b2dbbb2e4e5c9d9e0c173ec066d7aa1846f2c18296f0f9a362d2). The source:0@1 posterior 65/66 was stored as decimal JSON 0.9848484848484849; the default serde_json 1.0.158 parser read it one binary64 ULP below the calculated value. Direct Rust reproduction on all six exact archived payloads and all 65 possible successes out of 64 observations shows 1/6 and 8/65 mismatches with default parsing, 0/6 and 0/65 with `float_roundtrip`. The feature is scoped to this independent workspace; no epsilon, fit/holdout/oracle or publication change. New native tests run the same model-loading path for all 65 probabilities through the real Obrain store, exact payload/digest snapshot, WAL flush and reopen, rejecting a one-ULP discrepancy. The dedicated full CI must execute these tests and the original executable independently; local parser reproduction alone does not establish native graph replay.
