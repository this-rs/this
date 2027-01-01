# Speaking-capability diagnostic — bounded contract witness v1

The solver checks a proposed admission contract; the host supplies the contract and evidence.
This is **not** cognitive self-discovery, an evaluation of current Iris, a speech model, or
an authority to admit live evidence. It does not import private dialogue/audio or touch the
active #716 or #711 branches. It runs the current checkout's real This `Theory`, checked
`Answer`, and `descent` with a refused child returning to its parent.

## Frozen public observations and scope

* [#702 exact diagnostic CI](https://github.com/this-rs/this/actions/runs/53130217479),
  candidate 531c31e2db17e2090bb3478931872ec7d465ae24, integrated at main 75f87316:
  19 native tests and seven native/WASM report parities. Numerical measurements exist;
  this does not certify human audition or natural synthesis.
* [#710](https://github.com/this-rs/this/pull/710), bdd00f2c380ddf76fe810a741ffaa086c76dbd71,
  reports the independent D16 bank at 9/82 correct and no complete dialogue. The technical CI
  is separate. This is a negative observation on that frozen candidate only.
* [#711](https://github.com/this-rs/this/pull/711), c73b663af0ad41da133e3fa07c19af54a6e5b3b2,
  reports six new heldout phrases, zero exact syntheses for each tested variant; no blind
  human perception test. This is a negative observation on that candidate only.

The historical negative results do **not** become axioms of a new integrated revision.
The fixture admits a fixed, exact manifest of reviewed public statements; equality rejects a
changed revision, dropped receipt, changed verdict or dependency. This is a test of manifest
binding, not cryptographic authenticity of future evidence, an OBrain adapter, or a dynamic
evidence store. A future host needs versioned graph and receipts, explicit authority, scope,
and exact artifact identities. No production state is read.

## Proposed acceptance gates (all initially unknown for a new integrated candidate)

* **Text:** freeze a new heldout conversational bank before tuning, covering multi-act social
  response ("ça va et toi ?"), corrections/references, independent vs subordinate questions,
  goals across interruption and return, explicit closure/change of topic, and cited/reported
  claims. Require correct, relevant contextual responses with no generic recurring fallback,
  no invention, no lost goal or authorization, and old-bank non-regression. Compare on the
  same engine, data and budget; retain per-turn transcripts and verdicts. Do not equate replay
  or a synthetic structured subset with free conversation.
* **Voice intelligibility/naturalness:** same previously unseen French material, matched
  reference recordings under appropriate license, output actual synthesis, exact phoneme
  timeline and no target transcript given to independent receivers. Record WER/CER, coverage
  and error per phoneme, A/B human blind listening, including whisper/emotion/normal speech.
  Pre-register acceptance and reference dispersion; mere spectral improvement is insufficient.
* **PCM binding:** exact digital playback output, without resynthesis. Contiguous chunks,
  sample rate/channel/frame count, epoch / turn / track, PCM and annotations hashes; separate
  source vs postmix and reject gaps/mismatched clocks or unproven transforms.
* **Articulation:** bind the exact same playback and annotation to rational sample clock
  and actual People poses; test start, stop, interruption, mixed/unknown phones and both
  normal/load cases. Reject missing or reordered pose evidence; no implication of naturalness.
* **Auditory calibration:** paired source/output/reference on heldout controlled and spoken
  sounds; distinguish no complete frame, no energy and true silence; validate support,
  temporal/spectral cues vs independent oracles and blind perceptual evaluations. No metric
  may be counted as a human hearing result without human evidence.

"Text ready"/"Voice ready"/"Speaking ready" are conjunctions of those **proposed** gates.
The solver's conclusions are conditional on this contract, never claims about deployed
quality. The independent small oracle evaluates a separate Boolean truth table and all
32 hypothetical new-evidence combinations; checks partial known/unknown cases too.
Only a hypothetical complete set of five new passing measurements permits the target.
The six known premises of that conditional proof include the numerical diagnostic receipt.
Dropping a required edge, changing a receipt or importing a stale revision is refused.
 
Budgeted measurement planning uses illustrative costs and declared utilities, not measured
execution cost or expected quality gain. It proposes which diagnostic to run, not which
capability is true. The real multi-scale descent first chooses a bundle, then its child
checks the budget and can return a refusal to the root. The test independently exhausts all
32 subsets at each budget, checks optimal worth and that selected work fits budget. The
root selection and checked answer receipts are printed; no actual measurement is executed.

## Reproduction on exact candidate

```sh
cargo fmt -p this-inert-generator --check
# From a fresh checkout, this library workspace intentionally ignores Cargo.lock.
cargo generate-lockfile
sha256sum Cargo.lock
cargo test --locked -p this-inert-generator --no-default-features --test speaking_capability_contract -- --nocapture
cargo clippy --locked -p this-inert-generator --no-default-features --test speaking_capability_contract -- -D warnings
```

Source-only until the native gate actually runs. No new dependency, build tool, workflow,
production source, model or dataset. Existing workspace tests should remain intact.
