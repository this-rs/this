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

### Comparing partial readings over a speaker journal

The opt-in dialogue and archive ABIs share the same Rust implementation.
The parent version still verifies its own receipts. The new
`this-discourse/4` lens recomputes a bounded window from up to eight
speaker episodes among the last 32 records. A context shift closes it.
A proposal, a trial, or a request for a draft is not an observation.
A correction of an identified location can write a versioned declaration.
An ambiguous edit asks first. Replaying a journal rechecks the generated
answer and the exact delta. Storage and tool access remain with the host.

* `grounding/frontier.rs` collects partial roles after the existing
  segmentation and speech admission checks. Domain planners for existing
  projects, social exchanges and typed evidence still own their contracts.
* `frontier/choose.rs` uses This descent. Readings require compatible modes,
  antecedents, witnesses and feature ranks. An empty binding retracts
  the candidate through `Below::because`. A separate exclusion search
  checks the strongest competing assignment at each visited scale.
  The score describes a preference among generated readings. It is
  neither a probability nor evidence of truth.
* `frontier/links.rs` partitions surviving bindings by the information
  a speaker could supply, minimizing the largest remaining set and
  then the sum of squared set sizes and display cost. A shared location
  can be reported without selecting an arbitrary object.
* The receipt exposes readings, refinement, invalidated ranks, selected
  operation, support digests and solver work. An unresolved actor can
  also use the existing journaled open question and resume path.

The search caps are 20 coarse candidates, 24 bindings, 12 settled parts
and 300,000 search steps for descent. Competitor checks each have a
separate 100,000 step limit. Construction and replay have additional
cost. On incomplete descent this route yields no proved interpretation.
The candidate vocabulary, supported relations, temporal scope and
realization are finite. The window does not reconstruct missing history
from a sparse archive. A scored reading is not a guarantee of reference
resolution, naturalness or general conversation quality.

Run `cargo test -p this-brain --locked --all-features --test partial_readings`
and `cargo test -p this-brain --locked --all-features --lib grounding::frontier`.
They are development checks. Independent conversations and actual host
readback must be evaluated separately after freezing both modules.

### Scoped revisions in the speaker journal

The v7 route starts with whole-turn speech admission and subdivides the
existing clause spans. The clock, choice and allocation readers attach
arguments to a source interval before asking the existing This descent
to compare candidate bindings. Incompatible values remain visible in
the refinement trace. A tied event patch can be resolved later against
the displayed domain, subject to the original versions still being live.
The bounded search uses 24 speaker episodes within 96 records, up to 12
fragments, four calendar events, eight allocations and 24 refined forms.
A day, a time and a speaker can come from different spans. Unsupported
constructions may still fail upstream of the solver.

In a v7 episode the optional `reading.references.fragment` holds a
half-open UTF-8 byte interval relative to the body after greeting removal.
It selects the evidence used to reconstruct a patch. The original input
and its hash remain intact. The verifier regenerates the selection on the
verified prefix, including for archive publication. No public ABI has
changed. The earlier reader cannot verify v7 outputs or new project
replies with projected possessives. A host should retain an independent
snapshot and use a compatible reader for all subsequent journal writes.

Run `cargo test -p this-brain --locked --all-features --test scoped_revisions`
and `cargo test -p this-brain --locked --all-features --lib fragment_integrity`.
