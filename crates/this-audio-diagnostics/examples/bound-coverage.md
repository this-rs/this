# Opt-in short-event coverage audit

This companion example consumes the **same WAV + caller-bound TSV** contract
as `bound_regions`, and calls the existing native analysis, partition matching
and auditory region APIs. It does not replace the receiver or change either
historical report. It does not synthesize, resample, listen to or capture audio.

```sh
cargo test -p this-audio-diagnostics --example bound_coverage -- --nocapture
cargo run --release -p this-audio-diagnostics --example bound_coverage -- \
  reference.wav reference.bound.tsv baseline.wav baseline.bound.tsv \
  candidate.wav candidate.bound.tsv > coverage.tsv
```

All files are caller-selected local data. Labels remain unverified. The
first TSV header binds raw PCM SHA-256, rate and sample count; the second
header and complete ordered partition match the existing example.

The output has tagged rows: alignment counts, all original spans (including
silence and unmatched labels), matched pairs and the intersection of two
comparisons. It records span indices, exact labels/concurrent glides, sample
rate, width/hop, interval/modulo-hop, frame20 and frame40 support, spectral
shape availability, RMS and boundary/interior steps. Pair alignment is
symbolic: repeated-label ambiguities are not independently resolved.

* `NoCompleteFrame`: unavailable spectral support; never interpreted as silence.
* `NoFrameEnergy`: one or more complete frames, but their measured spectral
  energy is zero. Samples outside the frames can still carry energy.
* `Supported`: positive spectral frame energy; a cross-rate shared band
  comparison might still be unavailable.
* `rms_at_display_floor` is a digital display observation, **not an exact-zero
  certificate**. A tiny nonzero float or stereo phase cancellation could have
  the same floor. The synthetic true-zero control is known from its fixture,
  not inferred from that flag.

A pair is matched across baseline/candidate only when both original span
indices and the complete label match. Changes of labels or alignment are
reported separately. Common supported pairs with changed frame counts, sample
rate or shared frequency extent are distinguished. Equal counts alone do not
establish identical context or frame placement; no aggregate score or claimed
improvement is computed for any subset.

The two unit tests with actual public APIs use synthetic mono i16 at 22,050 Hz:
441-sample receiver windows/hop 110. Identically translated 441-sample transient
moves from sample interval [440,881) to [441,882); independent frame-start
enumeration gives 1→0 complete frames even though the same waveform's RMS,
onset and internal steps are unchanged. A second audible burst lies outside
the only complete frame, a >=25 ms region has support on both, and a known
all-zero region has complete frames but no energy. The tests also compare
stable/intersection and changed-support subsets and refuse bad binding/labels.
These are expected outcomes before native execution, not a measured result.
The frame enumeration was independently checked arithmetically.

No VOT or release-to-voicing estimator is introduced; such a tool would need
a separate sample-domain oracle, confidence and abstention. Neither a large
step nor unavailable F0 identifies a human stop release.

Source-only addition on This main `75f87316dd58d5d7b10cf007c444de8aa01162d3`.
No native execution, formatting gate, CI, private audio or playback was
performed during preparation. Existing reports, fixtures, hashes and source
files are unmodified.
