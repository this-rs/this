# Typed relation / conversational regression witness

This experiment is built on exact #691 head `97e711a99cf3de82177468a8a219a08bbb1c45ff` (tree `050c9c7fa3ff8bab5e556ca06c67de68c8b7f5d6`). The runtime module uses the verified legacy local journal + matching Obrain projection, explicit entity and relation identities and a small annotated four-relation seed. It performs native proofs before returning a value. It is not a general LLM or authenticated cross-user identity implementation. Archive admission with typed events remains distinct. No external actions, automatic learning of new lexemes, private data, model weights, page assets or deployed services are included in this repository.

## Native and WASM

Use `cargo test -p this-brain --no-default-features --features lab-dialogue,harness-cognition,lab-lenses` for native qualification. The private page runtime uses the **lab-dialogue only** feature: `cargo build -p this-brain --release --target wasm32-unknown-unknown --no-default-features --features lab-dialogue`. This avoids the unrelated harness re-export feature's raw wasm-bindgen JS imports. The raw page binary must expose `native_turn`, `native_input`, `native_output_len`, `intent_model_input`, `intent_model_install`, and have no imports. No JavaScript stubs.

Actual M4 local run (Rust 1.100.0, lock SHA256 `f744435527add946d02b4c808e021bea452d8aab3ae836e0bdc44c99a98c8718`, Obrain Git b238f84): 78/78 lib unit tests and 3/3 additional native interpretation witness tests. The earlier failed regression on unverified graph correction is preserved in the suite and corrected without weakening. Interpretation witness uses independent exhaustive oracle and actual prior Obrain-readback synthetic fixtures: fixed 10/46 vs explored 46/46, 36 improvements, 10 preserved, 86 native proof calls; this is structured interpretation, not a full parser. Runtime slot correction only narrows when the exact graph is verified and all candidate relations are classifiable. Unknown classification, contradictory or open evidence, stale focus and ambiguous identity must not grant an answer or tool.

## Actual page-adapter held-out regression, opt-in

Use an authorized local copy of the exact Iris page's `index.html` with `language/intent-model.bin.gz`; the page and model are not provided here. The default Brain SHA256 was `22c3aae2d1a59eb15a0c170d042c1902394f1d1efa5991414bde22a73892b5f0`, Obrain WASM `e814a1467eab9fda138ac52ad5f05d00ab839a7a3eda233b573253058fa0fade`, model raw `99538d5d0147b1eb0b121b0a3beeda205ec3bd390d279dbe63bf804b2c0aa9d5`. The locally qualified new release raw WASM SHA256 is `82cb3b8b3289ae48a93dcd02c3fa65468dc5ad694afab39bfe3f1c9a6e229153`, size 4,465,511 bytes. The local Rust source tree including interpretation witness tests before adding this benchmark documentation/workflow is `c73794922b329dd9cf5070d02b6c073ec10d1a5b`.

```sh
node dialogue.mjs /authorized/iris/dist default > baseline30.json
node dialogue.mjs /authorized/iris/dist candidate /built/this_brain.wasm > candidate30.json
node dialogue-146.mjs /authorized/iris/dist candidate /built/this_brain.wasm > candidate146.json
node slots-integrated.mjs /authorized/iris/dist candidate /built/this_brain.wasm > slots.json
node modal-heldout.mjs /authorized/iris/dist candidate /built/this_brain.wasm > modal.json
node throughput.mjs /authorized/iris/dist candidate /built/this_brain.wasm > timing.json
```

The scripts use the actual native ABI and actual Obrain graph roundtrip, independent fresh synthetic contexts and no external network request. Some source criteria measure authorized request routing, not information acquisition. Every clarification act (`clarify*`) is excluded as a successful answer, even when it mentions a correct name/value. First independent 30 criteria: old 6/30 -> release 12/30, +6 and no criterion regressions. Independent generated bank of 146 synthetic variants in 13 families (not 146 independent families): old default 44/146; prior #691 45/146; release 113/146, +68 to prior, zero individual regressions. All 68 gains were actual typed_slot actions with native follows verdicts. Six formerly zero-scoring families now passed all cases: slot value, pronoun focus, explicit topic, delayed recall (bounded distractors), open correction, deferred ambiguity. Remaining failures: identity 8, explanation 4, social 8, source routing 3, comparison 10. Separate WH holdout 12/12 +8/8 adverse refused; separate new modal request holdout 3/5 +7/7 adverse refused (two polite paraphrases remain unknown). No claim of general cognition or arbitrary lexical induction; known vocabulary is annotated seed data. No claim of deployment or test on browser DOM, hardware camera or physical world. Runtime full journal cap remains a legacy limit; the segmented archive is not upgraded by this source.

Single-worker Mac timed 10 actual turns with Obrain reread: prior default embedded debug emitted 175 native Unicode lexical tokens in 368.607ms wall; new release emitted 154 in 136.230ms wall; native calls 297.153ms vs 80.370ms. Different build profiles, not an algorithm-only gain, not token BPE equivalence, no streaming/TTFT. Separate severe machine load run is not maximum throughput. All results are limited synthetic fixtures and should be requalified on new families.

### Temporal proof gate (stacked on typed relations)

A historical answer is not a current fact: with a verified explicit correction, the native solver reconstructs the journal prefix immediately preceding the actual retraction, proves the relation there and returns both observation/retraction digests. Ambiguous corrections, unsupported dates and future state abstain. Old typed episodes whose historic answer was incorrectly current are revalidated only via compatibility replay of exactly their prior output; no new response uses that path. No physical timestamp is inferred.

Native Mac test: 80/80 + 3/3 interpretation witnesses. Actual page host/Obrain WASM synthetic evaluation: 42 fixed independent scenarios, V423 comparison 24/42 with 6 wrong current-as-historical answers; candidate 42/42 with none. Original 42 scenarios unchanged: an initially overbroad substring oracle distinguished `actif` from `inactif` using exact word boundaries, not runtime tuning. Existing 30/146 strict regression 12/30 and 113/146 unchanged. Migration witness reopens an actual synthetic V423 journal containing a wrong historical episode, preserves the journal and proves separate current/historical values. This does not establish unrestricted temporal-language cognition. Original 1k heldout was identified separately and not reused for optimization.

Reproduce with Node 24, exact licensed local page fixture/existing intent model and qualified previous and candidate Brain WASM:
```sh
node experiments/brain-dialogue-evaluation/temporal-heldout.mjs /path/to/fixture candidate /path/to/brain.wasm
node experiments/brain-dialogue-evaluation/temporal-migration.mjs /path/to/fixture candidate /path/to/new.wasm /path/to/previous.wasm
```
No private page, model, assets, traces or user data are checked into this repository.

### Outer act admission and actual empty-dialogue continuity

The native scope boundary distinguishes quotations/metalinguistic discussion, attributed reports, declined requests, questions about hypothetical rules, and standalone gratitude before proposing any observations, rules, directives or tools. These restricted contents remain exact episodes only. This is a bounded French grammar, not unrestricted semantic understanding, and does not retrospectively sanitize earlier journals. Positive and negative direct observations and explicit declared rules keep their prior contracts.

The source bridge selects an actual admitted source receipt and exact attributed passage via native descent; a continuation can reuse that receipt after replay, without a new public request or authority from the document. Open questions retain a named topic only when a preceding typed topic episode or a verified matching legacy question provides it. Unknown or private topics cannot silently become a new public search merely because an earlier topic was public. Source retrieval remains UI-opt-in. Quoted passages are attributed, not independently verified facts or causal proofs.

Local qualification on exact #698 parent: 84/84+3/3 tests; raw page ABI zero imports. On 30 fresh synthetic dialogues/90 turns with exact page adapter/Obrain, strict useful results 21→56, generic 59→29, consecutive exact fallback 22→15, dialogs with loops 16→10. 35 gains, no binary score losses. Source followups 0→10/10 after 5 actual synthetic tool-result receipts; no real networking. Existing strict 30/146 12→13 and113→115. On 15 retrospective scope cases after correcting morphological coverage, 0→15 clean scopes and 15→0 effects; separate new 12-case heldout 12/12 no effects and prior proof preserved. Source receipt perimeter 8/8. This does not establish general dialogue cognition; projects and identity are open deficits. No released assets or private input are embedded here.

The four .mjs witnesses use the same local fixture/arguments as the previous typed-relations benchmark. They do not execute external network requests.

### Quantitative proof, typed identity and explicit project continuity

The actual native dispatcher admits a comparison only after outer speech scope and verified exact Obrain projection. The dimension/unit lens reads active, source-anchored declared observations, compares rationals and obtains a native proof verdict. It refuses incompatible dimensions, unknown/ambiguous referents, conflict or unsupported temporal scope. A subsequent evidence question replays the exact original prefix; it never creates an inferred observation. Scope remains a local legacy journal, not authenticated cross-user identity. Identity realization is read-only and actor/mode-explicit, using manifest plus exact declared user facts and proofs. Existing legacy act semantics remain intact; no automatic historical name correction. Project interests are explicit user-selected subjects, and planning followups preserve the exact interest anchor. All project responses are proposals, not executed construction.

Local qualification exact #699 parent: 96/96+3/3 tests, raw page ABI zero imports. Actual synthetic page host/Obrain comparison 0/30→30/30 (24 proofs and 6 explicit refusals), 24/24 subsequent evidence questions on exact prefix, another independent 12/12 (8 proofs and4 refusals) and8/8 evidence followups; no tool/extra observation. Identity/project disjoint11/12, 0 runtime errors (one unrecognized desiderative conjugation remains). Existing scope15/15+12/12 no effects; temporal42/42; strict30/146 14/30+123/146. Empty 30 dialogs/90 turns 21→56→75 useful, generic59→29→4, same fallback22→15→1, 0 final runtime errors. First candidate's rendering length error was fixed by whitespace splitting into bounded inverse forms, not language-case tuning. Projects/identity/measurement interpretation remain bounded. No claims of scene execution or broad LLM equivalence.

Reproduce actual page/Obrain witnesses with exact local fixture and candidate raw WASM, using the synthetic archived turn setup (no private records; the harness constructs real observations anew):
```sh
node experiments/brain-dialogue-evaluation/actual-quantitative-dialogue.mjs /path/to/fixture candidate /path/to/brain.wasm crates/this-brain/src/cognitive_native/quantitative_turn_fixtures.json
node experiments/brain-dialogue-evaluation/actual-quantitative-disjoint.mjs /path/to/fixture candidate /path/to/brain.wasm experiments/brain-dialogue-evaluation/quantitative-disjoint-12.json
node experiments/brain-dialogue-evaluation/identity-project-disjoint.mjs /path/to/fixture candidate /path/to/brain.wasm
```
