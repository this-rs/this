# this-brain

Cognitive composition boundary shared by native hosts and WebAssembly. A response
is composed with the existing This resolvers; no second search engine,
provider, network access, sensor access, database instance, or model is started.

- **Default:** compose_semantics consumes explicit propositions and candidate
  forms, checking proof and selecting formulation with the native descent;
  clock exposes exact, checked rational offsets and rates, with explicit capture
  and clock-epoch identifiers. A matching timestamp alone is not capture identity.
- harness-cognition: reuses this-harness::cognition for explicit
  representations, formation and classification. A representation is not a
  knowledge proof. A host must provide a persisted class before claiming recall.
- lab-dialogue: controlled-language dialogue, perception aggregates, bounded
  public read-only requests, journal replay, and graph projection. The host
  supplies an authorized result and owns all permissions, persistence and device
  access. The caller must pass the real graph projection for host graph checking.
  Native callers use lab_turn / install_lab_intent_model; the pointer-based
  linear-memory ABI is exposed only for wasm32. No model weights, training corpus,
  personal conversations, avatar assets or graph data are included.
- lab-lenses: synthetic affine calibration and composition witness using the
  actual pinned obrain-cognitive::persona and native This descent. The synthetic
  units cannot be labeled physical or acoustic laws. Train, held-out and distinct
  observed feedback cases are checked. Familiarity breaks only ties between
  admissible candidates; it cannot establish a law. Process-local feedback is
  not persistent Obrain learning. This optional witness is qualified natively,
  not part of the default feature set.

Exact common clock arithmetic does not itself capture or synchronize hardware,
resample sound, infer phonemes, or animate a character. A host must establish
capture identity, epoch, sample rates and real receipts. Likewise graph
introspection does not establish semantic recognition, consciousness, provider
availability, or general language competence.

## Qualification

    cargo test -p this-brain --no-default-features
    cargo test -p this-brain --features lab-dialogue,harness-cognition,lab-lenses
    cargo check -p this-brain --target wasm32-unknown-unknown --no-default-features
    cargo check -p this-brain --target wasm32-unknown-unknown --features lab-dialogue,harness-cognition

This boundary is the common foundation; hosts must opt in to an experimental
capability until its actual end-to-end behavior is qualified. Existing This,
This-3D, This Game and Obrain production behavior is unchanged by merely adding
the crate to the workspace. An application must explicitly consume the API.

### Discourse grounding in the experimental turn contract

Both page entry points call `local_plan` after checking the outer speech act.
A host supplies the transcript, an isolated journal and readback. The model
installed by the page scores language features. Responses are composed from
local evidence, native This proof queries and bounded descent. The dialogue
planner has no tool or publication authority.

* The social planner checks spans against the prior question and speaker,
  proves the obligations and searches for a compatible response. Its local
  context spans up to six contiguous episodes. A reported mood remains an
  episode. Explicit address preferences can survive a topic boundary.
* The `this-discourse/2` world receipt records the input readings or candidate
  referents, their proof, and the observation digests used by a response.
  A singular unresolved reference can emit an `OpenQuestion`. The next
  unambiguous answer links back to its digest. Same-turn questions use a
  provisional journal extension. An observation establishes what the speaker
  declared. It cannot certify the corresponding state of the external world.
* Revisions append retractions and observations. A historical answer reads
  the prefix before a matching retraction. Comparisons consume active
  declarations, exact numbers and compatible units. Hypothetical prices and
  alternative plans remain scoped to a version of the active goal.
* On classic import, grounded episodes replay their writes, focus and
  formulation. In the segmented worker a trusted head binds the selector.
  The worker can reconstruct the earlier bdd00f2 frontier when reopening
  its exact trusted index. Only an acknowledged append advances that head.
  A sparse selection can still force refusal, including a partial aggregate.
  A successful migration alone does not establish language quality.

The grammar, fields, alternative counts and search budgets are finite.
A missing reading may delegate to a legacy planner. Pronouns, conjunctions
and reports outside the supported constructions are open failure modes.
Use the integration tests in `tests/{grounding,rapport,goal_flow}.rs`
and the archive unit tests for development. Freeze the code and WASM before
running an independent dialogue evaluation. Keep that evaluation separate
from the older fixed witnesses and compare identical inputs turn by turn.

### Resolving a reading across turns

With `lab-dialogue`, the shared planner in `cognitive_native.rs` computes
candidates for discourse, social acts and project continuations on the same
verified prefix. When several scopes compete, `select_native` compares them
before the bridge releases a delta. Priorities are explicit heuristics.
The result only compares candidates produced by the finite grammar.

The `grounding_v3_*` path reuses the existing spans, journal, evidence queries
and native This theory. Inspect `world.interpretation` and `world.answers`
when present. A binding tests actor, property, relation and value independently
on up to 24 relevant observations. A supported ambiguity can commit an
`OpenQuestion`. The selection then cites its digest and recomputes against
the live prefix. A write to the same subject can invalidate a pending edit.
A compound utterance tests its last question against provisional changes
and returns one transaction. Replaying a v3 episode recomputes the plan and
checks its changes, focus and response. Earlier grounding episodes retain
their original verifier.

Strict comparisons use a transitive closure on a single dimension for up
to seven subjects. Inventory updates depend on the previous position and
the stated change. Both share the journal representation of observations.
The v3 receipt distinguishes a computed quantity from a direct declaration
when its supporting edge is available. An export of the final proposition
alone loses this distinction. The host still controls storage, access and
tool authorization. No host action is implied by a calculation or draft.

Run `cargo test -p this-brain --locked --all-features --test interpretation_continuity`
for isolated prefixes, interruptions, unsupported claims, revisions and cycles.
The tests use local graph projections. Independently validate the page,
real OBrain readback, long archive and host integrations on pinned builds.
