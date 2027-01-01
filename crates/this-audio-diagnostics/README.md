# this-audio-diagnostics

Pure, reusable PCM measurements for This, This-3D and This Game. No dependency on a renderer, a voice provider, an agent or Obrain; those consumers may bind their own versioned evidence. The sole dependency is the existing workspace `sha2`. Neither speech synthesis, ASR nor voice cloning is provided.

`analyze_wav(&[u8]) -> Result<Analysis, &'static str>` admits strict RIFF PCM (mono/stereo, 16/24/32-bit PCM, float32, 8–96 kHz, 50 ms–60 s), producing immutable SHA-256 identity of complete WAV and raw PCM, digital sample peak and RMS, integrated gated K-weighted LUFS, 8/32/128 ms Hann STFT, autocorrelation F0 candidates and LPC pole candidates. `Analysis::delta` compares digital measurements; `json` is schema `this.speech-diagnostic/2`. It measures sample peak, **not true peak** or calibrated physical pressure. Stereo spectral estimates use mono downmix; LUFS uses two-channel energy. F0/formants are candidates, not Praat Burg, and absent on unreliable estimates. No absolute clinical or perceptual validation is implied.

`BoundPartition::new` requires exactly matching internally computed content identity, clock and partition coverage. Source provenance can be caller-declared but is not independently authenticated by this crate. `compare_partitions` proposes a bounded monotone matching of identical labels; it never certifies forced alignment, naturality or intelligibility, and `accepted_for_calibration` remains false. Flags identify atypical labels and simultaneous compounds. `hypotheses` supplies bounded descriptive possible causes and discriminatory experiments, never grants write authority or mutates a voice. A This solver can consume these observations in a separate training/heldout proof; a separate Obrain adapter should preserve the binding, revision, accepted/refused gate and replay receipt without redefining PCM measurement.

Run `cargo test -p this-audio-diagnostics`, `cargo build -p this-audio-diagnostics --target wasm32-unknown-unknown --lib` and the synthetic CI qualification `tests/qualify.mjs`. The command-line consumer `this-audio-diagnose file.wav` writes a local `.analysis.json`. Browser consumer may use the bounded WASM ABI exports `analyzer_input`, `analyzer_run`, `analyzer_output_len`. No network or audio playback inside the crate. User controls playback or upload in the separate UI.

Technical references: EBU R128 / BS.1770 (https://tech.ebu.ch/publications/r128/), Praat pitch-method guidance (https://www.fon.hum.uva.nl/praat/manual/how_to_choose_a_pitch_analysis_method.html) and Burg documentation (https://www.fon.hum.uva.nl/praat/manual/Sound__To_Formant__burg____.html) for comparison, not the implemented LPC algorithm. Forced alignment guidance: https://github.com/MontrealCorpusTools/Montreal-Forced-Aligner/blob/main/docs/source/first_steps/index.rst. No reference waveform or personal data in this crate or CI.

Spectral bands retain the original schema and numeric display floors, with additive `fftSize`, `fftBinHz`, `bandBinCounts` and `bandSemantics` fields. Each native FFT center is represented once in its true frequency band, including the final endpoint when in range. A zero count means **unobserved**, not silence; consumers must mask that band rather than draw a measured value. One-sided DC/Nyquist amplitude is not doubled. `meanDb` is the temporal mean squared peak-amplitude statistic; neither this nor `high_band_db` (mean squared occupied-band peak proxy) is integrated power, energy or spectral density (PSD). Valid PSD would require a separately defined window-energy and bandwidth normalization. Candidate alignment keeps `index_a`/`index_b` as legacy non-silence indices; new `span_index_a`/`span_index_b` identify the exact original partition span including silence.

## Stereo observations

`mono_pcm16_wav(rate, samples)` and `stereo_pcm16_wav(rate, frames)` wrap
signed PCM16 in a little-endian WAV using the decoder's rate and duration
bounds. Each stereo frame holds `[left, right]`. The encoder preserves all
samples, including silence, at their original level and position.

`interaural_pcm16(rate, frames)` observes the same stereo PCM directly.
It removes each channel's mean and rejects a constant or silent channel.

| Field | Interpretation |
|---|---|
| `right_delay_samples` | Positive when the right channel arrives later. Divide by the rate for seconds. |
| `right_minus_left_db` | Whole-clip AC RMS difference in dB. Positive when the right channel is louder. |
| `correlation` | Signed cross-correlation normalized by full-clip energies at the strongest integer lag by magnitude. A polarity reversal can give −1. |
| `at_limit` | Peak at the edge of the ±1 ms search, rounded to the nearest sample. Treat this delay with caution. |

The estimate uses zero extension and a parabolic fit around an interior
peak. It describes one dominant delay over the supplied interval. For
moving sources, inspect successive shorter intervals as well. Periodic
signals and room reflections can yield competing peaks. These digital
measurements alone cannot locate a listener or establish a sound pressure
level at the ear.

## Experimental receiver

Run `this-audio-diagnose --auditory file.wav` to also write
`file.wav.auditory.json` (schema `this.auditory/1`). The original report and
default invocation are unchanged. In WASM, use `analyzer_run_auditory(n)` with
the same input buffer and output length function. Copy the output before
another call. Native consumers can keep the signal in memory.

```rust
use this_audio_diagnostics::{analyze_wav, auditory::hear_wav};

fn inspect(wav: &[u8]) -> Result<(), &'static str> {
    let a = analyze_wav(wav)?;
    let ear = hear_wav(wav)?;
    let periods = ear.periods(&a)?;
    let total = ear.summary();
    println!("{:?} {:?}", total.max_step_sample, periods.first());
    Ok(())
}
```

- The receiver uses the analyzer's strict decoder, mono downmix and Hann
  FFT. Opposite stereo phases can cancel. Always inspect the original
  multichannel peak and loudness alongside this channel.
- It groups FFT centers on a two-ERB-rate grid, rounded to integer Hz
  (Glasberg & Moore, [1990](https://doi.org/10.1016/0378-5955(90)90170-T)).
  It retains DC through Nyquist, even outside human hearing. Each frame sums
  squared magnitudes divided by FFT length and window energy. Interior bins
  count twice, DC and Nyquist once. Summing all bands in linear units recovers
  the Hann-weighted mean square. Band dBFS uses a −200 dB display floor.
- Frames start at sample zero on a shared grid. Width and hop are the
  integer floors of 20 ms and 5 ms in samples. `partition` requires the
  exact WAV and PCM binding. `region(first, end)` uses all samples in that
  half-open interval for RMS and steps, only complete frames for bands. The
  onset step crosses the left boundary. The largest interior step excludes
  that crossing. A sharp physical onset can also create a large step.
  Short intervals without a complete frame have empty bands. No zero padding
  or synthesized labels fill those gaps.
- `maskedFraction` is the share of summed frame power in bands below an
  experimental threshold. For each band the threshold is the maximum of
  10% of the lower neighbor's power, 2.5% of the upper neighbor's power and
  10% of the band's prior maximum decayed exponentially with a 40 ms time
  constant. The memory spans label boundaries. Silence yields null.
  Even a constant DC input at 8 kHz gives about 8.9% under this mask
  because the window leaks energy into adjacent bands.
  These coefficients are hypotheses for sensitivity tests. They have no
  validation as an anatomical ear, intelligibility score or listening test.
- `periods` uses each measured F0 candidate to compare one rounded period
  before its center with one after it. The residual is sensitive to rounding,
  pitch change, amplitude and noise. `contrast` separates duration and level
  from total variation of normalized spectral power over shared bands. Call
  it on bound phones or on consecutive sample ranges for diphones, syllables,
  words and phrases. Different rates use complete shared bands only.
  Missing support or zero power gives no shape score. A shared spectral
  shape alone cannot establish speaker identity.
- `with_noise` takes two known synchronized mono-downmixed stems. It reports
  their digital SNR and the fraction of signal power in time-frequency cells
  where the noise is at least as strong. A single mixed recording cannot
  provide those stems. The caller must establish synchronization independently
  of the rate and sample-count checks.

The native tests include Parseval checks at five rates, an exact step across
a label boundary, mismatched bindings, a gain-only control, a change of band
at constant SNR, silence, and a known period. `tests/qualify.mjs` checks both
JSON outputs byte for byte between the CLI and WASM on synthetic inputs. The seven
historical report hashes from exact #702 CI run 53035690804 (Rust 1.101.0,
Node 24.24.0) must remain unchanged on the same input bytes. A separate
synthetic transient compares receiver band edges and power against a
direct DFT (no shared FFT), and tests the explicit mask-memory hypothesis
against the same reference with history removed. This is numerical
qualification only, not a perceptual experiment.

### Comparing bound regions

```sh
cargo run --release -p this-audio-diagnostics --example bound_regions -- \
  left.wav left.bound.tsv right.wav right.bound.tsv > candidates.tsv
```

Each UTF-8 TSV starts with four tab-separated fields, the literal
`pcmSha256`, the lowercase PCM hash, sample rate and sample count. The
second line is `start_sample`, `end_sample`, `phone`, `concurrent_glide`.
Keep the final tab when the glide is absent. Use the same alphabet on both
sides and `sil` for silence. Bind labels at capture where possible. If the
hash was added later it only guards against subsequent substitution.

The example applies the native partition checks and symbolic matcher.
Standard error gives the number of pairs and both non-silence counts. The
output TSV uses zero-based original span indices, including intervening
silences in the numbering. It reports candidate frequencies in Hz, counts
of supported windows, mean residual across supported period pairs and
second-minus-first duration and level differences. Shape distance for two
successive phones requires adjacency in both original partitions.
Empty cells indicate unavailable values. Inputs are explicitly unverified.

### Testing articulation on observed samples

```sh
cargo run --release -p this-audio-diagnostics --example articulation -- \
  left.wav left.bound.tsv right.wav right.bound.tsv > landmarks.tsv
```

This example accepts one or more WAV/TSV pairs in the same bound format as
`bound_regions`. The output contains every span in order. Clip indices start at
zero. A missing value is an empty cell. The 12 comma-separated numbers in
`entry`, `nucleus` and `exit` describe intervals of
`auditory::articulation::NUCLEUS_EDGES_HZ` in ascending frequency order.

`Auditory::articulation` checks the partition identity before taking the
measurements. `Auditory::landmarks` accepts a single half-open interval.
Neither method uses the requested phone to infer the observed spectrum.

- The nucleus uses the middle 20 ms (floor of rate/50 in samples). Entry
  and exit require two disjoint windows of that width at the outer edges.
  The middle may overlap both. No window extends into adjacent phones.
  Each window is mean-centered. The receiver integrates Hann power over
  12 common bands between 55 and 3,525 Hz. Dividing by the sum removes
  constant gain. If the in-band sum is at most 0.01% of total power, the
  measurement is absent. This leakage guard is a numerical convention.
- `Nucleus::distance` is the Hellinger distance on these fractions.
  `transition_distance` compares entry to exit. Retain the vectors as
  well, since the scalar alone is symmetric under time reversal.
  `x.abx_margin(&a, &b)` returns d(X,B) minus d(X,A). A positive sign
  favors A. Use separate utterances for A/B and X, preserve missing
  trials, permute identities as a negative control and test the human
  reference against other human clips before interpreting a score.
  Highly repeatable synthesized classes can still be unintelligible.
- For intervals of at least 15 ms, `late_excess` is (L−E)/(L+E).
  E and L sum squared first differences wholly inside the first and last
  thirds, rounded down to equal sample counts. If both sums vanish the
  result is absent. `peak_step_sample` refers to the largest absolute
  difference in the entire interval, using its second sample. A positive
  sign also occurs on an isolated late click. The measure depends on
  sample rate, so compare like clocks. It cannot certify a stop release.

The measurements are local to the supplied intervals. Temporal order,
gain and silence tests constrain the calculations. All phone labels,
articulation hypotheses and perceptual claims require independent checks.

## Check digital playback

`this-audio-diagnose --playback source.wav output.wav` writes one
`this.playback/1` JSON report to stdout. Require `.exact == true` in a
bit-preservation test. A valid comparison can exit successfully with
`exact: false`. Use a mono source and a mono or dual-mono delivery with
identical sample rate and frame count. A clock mismatch is an error.
The comparator preserves silence, delays and level changes.

The Rust API is `auditory::playback::compare_playback`. For WASM, copy
the two complete WAV files in order into `analyzer_input(n)`, checking
for null. The shared 48,000,000 byte limit applies to their sum `n`.
Call `analyzer_run_playback(n, source_bytes)` and copy the returned
`analyzer_output_len()` bytes before another call.

* Each channel is checked against the mono source before averaging.
  `exact` requires equal decoded amplitudes on every channel. Container
  hashes can differ. Sample positions start at zero.
* Signed gain is the dot product divided by reference energy. Signal
  over error in dB uses the unadjusted squared differences. Undefined
  quantities, including the ratio for a perfect copy, are null. The
  worst block includes a final partial 10 ms block.
* The downmix ERB error divides the sum of absolute power differences
  by total power across both sets of complete frames. Equal power can
  hide phase inversion. Two silent signals can also compare exactly.
  Neither result establishes audibility, intelligibility or device fidelity.

## Local phonation evidence (experimental)

    cargo run -p this-audio-diagnostics --release --bin this-audio-diagnose -- --phonation clip.wav
    cargo test -p this-audio-diagnostics --test phonation

`auditory::phonation::measure_wav`, `Auditory::phonation()` and the WASM
`analyzer_run_phonation(n)` export use the same downmix and absolute sample
clock. The separate `this.phonation/1` report preserves the historical ABI.
Allocate input and read output in the same way as for `analyzer_run`.
No labels or expected pitch enter frame measurement.

Each frame covers [floor(k rate / 100), floor((k+4) rate / 100)).
DC is removed locally. The quiet boundary is −72 dBFS. This is a digital
floor, not a threshold of hearing. A single spectral line containing at
least 94% of AC power within ±50 Hz is tagged tonal even if pitch exists.
Two autocorrelation views (broad and smoothed) propose a period. The
full-rate Hann spectrum must corroborate it with at least 63% of the
55–4000 Hz energy near harmonics. Voiced and mixed retain an F0 candidate.
Mixed means periodic support with weaker broadband periodicity or high
upper-band energy. It does not prove turbulent flow. Aperiodic requires
low periodicity. Ambiguous frames stay uncertain. Share denominators use
the whole AC spectrum up to Nyquist except for harmonicShare. Compare
upperShare and bandShare only at matched rates. Null estimates are missing.

`Track::region` and `Track::partition` count only fully contained windows.
A bound partition from another recording is refused. The local finding
needs at least two overlapping windows and a two-thirds vote. A single
frame can still inform the experimental loss. Zero windows give no loss.
A whispered nucleus needs active aperiodic energy with at least 18% of
AC power in one 250 Hz band below 4 kHz. Filtered noise can satisfy this
condition. Quiet is incompatible with a required whisper. A voiced
fricative needs mixed evidence. Periodicity alone leaves it unresolved.

Inspect channel rails (clippedSamples counts |x| ≥ 0.9999), cancellation
(>20 dB downmix loss) and stationary carriers separately. A harmonic buzz
can satisfy every local voiced check. The stationary flag searches 300 ms
with pitch range below 0.1 semitone and level range below 0.5 dB. It can
also flag a sustained vowel. A reversed utterance can preserve nearly all
local counts. These thresholds are hypotheses, with no SPL calibration,
phone recognition, register identification or listener validation.
