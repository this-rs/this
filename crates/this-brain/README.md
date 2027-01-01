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
