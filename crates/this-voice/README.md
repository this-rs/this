# this-voice

An opt-in Rust experiment. Both entry points take a complete half-open
phonetic schedule at 44,100 Hz. The historical `Plan::solve` also requires
an existing N8 mono PCM16 excitation. Do not send an arbitrary
recording, a text prompt or a target speaker's reference into this API.
There is no listener-dependent tuning, network, persistent persona, model
installation or automatic promotion. The source of N8 is outside this crate.

## Reproducible interventions

The legacy `Plan::solve(...).source()` path (after successful planning)
keeps `this.voice.n8-coupled/1`. The independent entry point
`Plan::from_gestures(...)` takes no signal and cannot select a branch
requiring it. Its default source uses `this.voice.constriction/1`.
The input labels can still have an external provenance. Record how they
were produced. A plan with a dry signal can still use dry edge steps in
the solver even if the source ignores the waveform.

Use `plan.branch(branch)?` with the same geometry and clock. Record the
exact `branch.revision()`, the plan input type, and waveform and label
digests alongside measurements.

| Branch | Intervention |
|---|---|
| Coupled | Reproduce the original dual excitation |
| WithoutDirect, WithoutDrive, WithoutJetResidual | Disable one dry route at a time, retaining both others |
| SingleSource | Disable all three dry signal paths |
| Resonances | Change the fold return and use first-difference driven parallel modes |
| Release | Add a bounded release interval and shape jet noise |
| Cascade | Test four oral cavities in series, a parallel nasal mode and revised jet gain |
| Constriction | Include an internal area proxy, place-specific formant loci and a band-limited release jet |

The later variants change multiple physical assumptions together. Their
relative performance cannot identify individual causes. For Constriction,
`aperture_m2` is the harmonic combination of the lip ellipse and an
internal aperture estimate. In earlier variants it is the lip ellipse
alone. Tongue weights and phonetic controls are proxies for internal
contact. Geometry has no measured acoustic calibration. A passing
synthetic test cannot certify discrimination of vowels or stop releases.
See `experiments/voice-boutures-witness` for offline review of versioned
criteria and dependent claims.

## Host contract

1. Verify the source annotations and any input PCM against their receipt before
   constructing `Span`s. A rest must denote exact zero. A simultaneous
   French w and a is represented as one `wa` span. Unrecognized labels,
   non-finite controls, gaps, aliasing of successive boundaries after
   rounding, excess duration and zero input are refused.
2. Pass the spans, identity, intent and a read-only Obrain persona to
   the selected constructor. Brain's rational clock rounds absolute boundaries once.
   Its existing descent solver chooses a phrase radius, then one radius per
   adjacent pair. A measured edge step increases demand for smoothing.
   Stops and rests shorten demand. Every radius is bounded by both half
   durations. Familiarity on nodes 0x560100 plus radius in milliseconds
   can only break integer cost ties. Use a dedicated process-local persona
   to avoid unrelated knowledge. A replayed proof concerns this discrete
   objective alone. A partial solution is refused.
3. Build People `timed_speech::Articulation` on **output** spans, including
   silence. Feed `Geometry` from its `at_sample(source.position())` into
   `Source::step`. The bridge uses the sum of lip funnel and pucker for
   rounding. Preserve the same cursor across all blocks. Discard the whole
   render on a signal error. There is no limiter or per-clip normalization.
4. Quantize once, bind the resulting bytes and annotation digest through
   `ClipClock` and `Articulation::bind`. Read `SampledPlay` at actual
   playback offsets. Keep any silent release separate. Recheck exported
   bytes with `this_audio_diagnostics::analyze_wav` and `auditory::hear_wav`.
   Log end, cancellation and missing display frames separately.

## Scope of the physical approximation

In the coupled model an uncalibrated pressure reservoir drives a periodically opening glottal
area. Flow in m³/s uses the positive transglottal pressure difference and
an assumed air density of 1.2 kg/m³. The derivative drives three damped
oral modes and a parallel nasal mode. The same geometry affects exit area,
back pressure, radiation and pole frequencies. A fifth mode shapes a jet at
constrictions and releases. N8 remains a damped input to the filters,
radiation and turbulent residual. Whisper suppresses the oscillator and
direct voiced path. The historical whisper jet retains dry residual
energy. The gesture-only path eliminates that dependency. Digital
level is relative. These are engineering
priors, without an energy calibration, tissue simulation, measured damping
or a validated vocal identity. The mouth is represented by two landmarks
and controls. The rate control interpolates the N8 residual, which may
alter its pitch or alias at high speed. The French anchors are fixed
hypotheses. Coarticulation is not a French liaison rule or a phonemizer.

## Checks

    cargo test -p this-voice
    cargo clippy -p this-voice --all-targets --no-deps -- -D warnings
    cargo fmt -p this-voice --check

Synthetic fixtures check clock bounds, proof completeness, signal
dependencies and unchanged memory at block boundaries. Real utterance
evaluation requires separate rights-cleared WAVs, matched and held-out
sentences, independent recognition and blind listening. No quality
qualification or collection entry follows from these tests.
