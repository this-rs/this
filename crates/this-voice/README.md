# this-voice

An opt-in Rust experiment. Both entry points take a complete half-open
phonetic schedule at 44,100 Hz. The historical `Plan::solve` also requires
an existing N8 mono PCM16 excitation. Do not send an arbitrary
recording, a text prompt or a target speaker's reference into this API.
There is no listener-dependent tuning, network, persistent persona, model
installation or automatic promotion. The source of N8 is outside this crate.

## Closed-loop experiment

`radiation::Drive` adds an offline path for a gesture-only plan. It takes
caller-owned statistics and reuses the plan clock, pressure, flow, constriction
and glottal phase. Capture samples geometry exactly once per output sample.
The optional five-knot diphone profiles have no waveform, phase or F0.
They taper to the shared phone at either end. Statistics are inputs to a
reduced model. This crate ships no voice, corpus or speaker estimates.

1. Use `Plan::from_gestures` with the full sample partition. Build the
   People articulation on the returned spans and sample count.
2. Call `Drive::capture` with a geometry callback and an envelope lookup.
   The lookup returns peak log-amplitude shapes at 37.5 + 75k Hz, k from
   0 to 159, normalized to 0 dB. Level is RMS dBFS. The two signed dB
   offsets describe approach and departure. The compound `wa` needs
   entries for `w` and `a`. Missing supported phones fail explicitly.
   `state` returns the mechanical trace before radiation, with PCM zero.
3. Optionally add `with_diphones`. Each directed pair may carry five
   aggregate sections from anchor to anchor. Periodicity is a normalized
   correlation used as a control. Omit unobserved pairs. Calling this twice
   replaces the previous table. Do not retain evaluation material in a lookup.
4. `render` accepts one control profile per span. `select` compares 2 to 10
   whole trajectories and returns signed mono PCM16. Use only its final
   buffer for playback and bind its hash and the final spans to the rig.

The pulse response uses a minimum-phase spectral factor at fractional
glottal closure. A second, seeded turbulence field uses overlapping Hann
windows. Pressure, outlet area, velum, flow, tongue and lip posture affect
the radiation. No sample normalization or limiter is applied. A whole
trial that clips fails selection. A local proposal that clips falls back
to the winning whole trial.

The feedback loop measures the quantized output. It includes a 32 ms
spectral envelope, relative contrast, short level changes, closure and
burst separation, period correlation and optional diphone midpoints.
The shared receiver supplies ERB band contrast and experimental masking
on supported durations (50 ms to 60 s). Extremely short phones can lack a
complete receiver frame. A missing measurement contributes no such term.
The weights are research hypotheses.

This Brain descent chooses among complete trials at the phrase, accent
group, vowel nucleus group and individual gesture scales. The groups are
derived from stress and vowel labels. They have no lexical parser.
The local searches include a small preference for the parent's control.
Their proofs have finite scope. After interpolation in control space,
the entire phrase is synthesized and measured again. Only a strictly
lower aggregate loss replaces the best whole trial. Inspect `trials`,
`whole`, `proposed`, `proposal_cost`, `refined`, `cost` and `proof` together.
No theorem about intelligibility or perceptual quality follows. Test
against fixed controls, independent recognition and blind listening.

The implementation retains the mechanical trace for the utterance.
Working memory scales with sample count. Search runs before playback and
has no real-time scheduling guarantee. See the executable synthetic
contract in `tests/continuous.rs` under `radiation_feedback`.

### Experimental voicing and jet separation

`Drive::capture` still selects `Phonation::Original`. Pass a mode as
the first argument of `Drive::capture_with` to test these interventions.

* `FlowSeparated` applies a 12 ms lag to laryngeal tension. Air pressure
  and sonority drive the level instead of a fixed amplitude oscillation.
  The stochastic path loses pressure in voiced stretches. Jet losses
  vary with the two current gestures and frequency. These losses use the
  incident energy budget so normalization cannot restore the removed hiss.
* `FlowPulse` also measures the signed slope of simulated flow around each
  closure. It uses that phase with a regularizing impulse and the existing
  tract magnitude. This requires lookahead in the precomputed trace.
  Accent and question contours aim at the last vowel before a pause.
  Stop hold, release, weak syllables and diphone taper also change.
* `AccentedFlow` expands pitch contrasts in log frequency with soft
  saturation. It increases attenuation of upper-band voiced energy
  and separates closure from release. The feedback score also penalizes
  insufficient late first-difference energy on stops. This cue is
  sensitive to clicks and depends on segment boundaries.
* `BoundedFlow` additionally limits the absolute change in glottal
  period to 0.012 samples per sample before advancing phase. The limit
  is an experimental control for rapid landings. The test on the last
  vowel measures the quantized waveform as well as the mechanical trace.

The optional `Drive::with_tract_release()` couples voiceless stop bursts
to the mechanical opening and flow trace. For /k/ it also estimates the
front cavity resonance using lip rounding and the following F2 target.
Use the same control and geometry with and without this switch to isolate
the effect. A spectral difference between /k/ and /t/ in a fixture is
insufficient evidence that listeners discriminate /k/, /t/ and /p/.

The flow modes use the shared receiver's integrated powers above 2798 Hz, split at
5544 and 8649 Hz. The penalty for excessive energy is relative to the
median nucleus level of this candidate. Whisper, missing voiced support
and missing receiver frames disable that comparison. Thresholds, damping,
and pulse shape are provisional. They were adjusted using development
comparisons to SIWIS French (Yamagishi, Honnet, Garner and Lazaridis,
[University of Edinburgh](https://doi.org/10.7488/ds/1705),
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)).
The pitch range and independent phone errors can regress even with a
closer match on sibilants and periodicity. No listening qualification.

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

## Outlet experiment

The optional `Drive::with_outlet()` replaces the mixed turbulence for
/p/ and /k/. The study uses it after `with_tract_release()`, preserving
the previous /t/ release. It observes the effective area on each sample,
including signed lip overlap and the tongue constriction. The outlet flow
proxy is bounded by the glottal supply and the ideal discharge at the
reservoir pressure. The latter is an upper bound, not an estimate of
local intraoral pressure. A damped mode follows the first difference of
the jet excitation. The dorsal locus uses the following F2 and lip rounding.
The transient and the return of phonation fit on the same timeline as
the rig. The gains, time constants and places are provisional.

With an audible vowel reference the search measures the first 8 ms of
quantized PCM after the opening. It scores the relative level, spectral
concentration near the expected place and contrast to the hold. Without
a vowel reference, the previous closure criterion still applies. These
priors can reward an incorrect percept. Separate phoneme and word
reception, human listening and independent recordings remain necessary.
The experiment is opt-in. The defaults and voice collections are unchanged.

## Checks

    cargo test -p this-voice
    cargo clippy -p this-voice --all-targets --no-deps -- -D warnings
    cargo fmt -p this-voice --check

Synthetic fixtures check clock bounds, proof completeness, signal
dependencies and unchanged memory at block boundaries. Real utterance
evaluation requires separate rights-cleared WAVs, matched and held-out
sentences, independent recognition and blind listening. No quality
qualification or collection entry follows from these tests.

## French phonation checks on rendered PCM

    cargo run --release -p this-voice --example phonation -- clip.wav schedule.tsv WAV_SHA256
    cargo run --release -p this-voice --example phonation -- breath.wav schedule.tsv WAV_SHA256 --whisper

Use the full WAV SHA-256 from the corresponding playback receipt.
The four tab-separated columns are start_sample, end_sample, phone, stress.
The schedule must cover the exact clip without gaps. Its labels remain
caller claims. The output shows local findings and separate formant
candidates from the existing diagnostics. A dash indicates no sustained
target (e.g. stop or variable rhotic). Use the release lens for stops.
Silence is checked in the report and excluded from profile search.

`Drive::select_with_phonation` opts into a bounded additional cost on each
realised trial and on the complete resynthesis. For a supported interval
the term is 4 × (contradictions + 0.5 × unresolved) / complete windows.
It ranges from zero to four.
Keep `Drive::select` for the previous objective. Do not compare raw losses
between modes. Plain and projected speech can both be voiced. Neither
identity nor projection follows from voicing. Test them with paired
controls, real levels, independent recognition and blind listening.

In a six-sentence laboratory replay, 22 of 73 locally compatible target
phones were substituted or deleted by an independent decoder. Two local
contradictions disappeared with feedback, yet word errors stayed at
6/35 and phone errors at 31/103. No preset is admitted on this evidence.

## Oral and nasal pressure transfer (opt in)

    let drive = drive
        .with_cavities(0.30, Cavities::Relative)?
        .with_flow_spectrum(0.45)?;
    let selection = drive.select_with_phonation(&profiles)?;

Import `Cavities` from `this_voice::radiation`. Both blend factors must be
finite and in [0, 1]. Both default to zero. The numbers above identify
laboratory condition rad46. They are experimental, with no change to
existing call sites.

The gesture path requests a mechanical trace from `Source::advance`.
That path returns before the older standalone time-domain filter. The
new transfer belongs in `Drive::response`, before pulse and stochastic
pressure are accumulated. The renderer evaluates each control trial
and the complete multiscale proposal on the same captured geometry.
No phase, pressure or pitch reset occurs at a label boundary.

* Eight effective sections use a 346 m/s sound speed and nominal 157 mm
  total length. The internal prior comes from a step-down recursion on
  damped conjugate poles at the existing coarticulated formant anchors
  and a provisional fourth resonance. Internal areas are bounded. The
  jaw, tongue dorsum, blade and tip perturb distinct sections. The two
  measured lip axes determine the outlet area. Rounding and tract scale
  adjust effective length. People weights are dimensionless.
* Each section propagates pressure and volume flow through a complex
  transmission matrix using `num-complex`. At the velum the oral and
  nasal branches share pressure and draw additive flow. The nasal neck
  area follows the squared opening. Lip closure can leave a blind side
  branch while the nostrils still radiate. The two flows are summed
  coherently before measuring magnitude, preserving cancellations.
* `Oral` clamps the port shut for a control experiment. `Coupled` uses
  both paths. These two blend with the old analytic focus term.
  `Relative` applies only the change from the same internal prior at
  rest, reducing double counting of resonances in reference spectra.
  The correction tapers from 3.4 to 4.4 kHz. Above that range the
  existing response is unchanged. The outlet efficiency also affects
  gain outside spectral normalization. Downstream jets retain their own
  path. A partial blend is not a hard seal.
* The optional flow slope measures two Fourier components over one
  simulated glottal cycle after removing constant leak. A regularized
  amplitude ratio adjusts the low-frequency slope up to the second
  harmonic on periodic responses. It adds no periodic signal to whispers.
  The glottal clock remains independent of formant frequencies.

This is a quasi-static, reduced acoustic model. Internal areas, wall
losses, the nasal port and resistive end loads are hypotheses. The
pressure/flow calculation does not feed back into tissue vibration.
After summing outlet flows the renderer uses the magnitude with its
existing minimum-phase construction. It does not preserve absolute
propagation delays to a listener. No anatomical calibration is claimed.

    cargo test -p this-voice --lib resonance
    cargo test -p this-voice --test continuous tract_changes_emitted_samples

The first set checks passive propagation, inverse length scaling,
quarter waves, pressure cancellation, articulation and glottal slope.
The second checks PCM, controls, whispers and solver replay. In the
six-sentence paired French development lot, rad46 lowered phone errors
from 59 to 50 of 173 but increased word errors from 13 to 20 of 49.
On six new texts word errors went from 11 to 9 of 34. These small,
contradictory samples do not warrant a preset or a naturalness claim.

## Continuity experiment

The R9 controls are opt-in. Existing constructors and selectors preserve
their earlier behavior. For an independent intervention start from a
`Phonation::BoundedFlow` capture and call `with_fractional_closures()`.
For the full trial, use `Drive::capture_inertial(sensitivity, plan, geometry, lookup)`
in place of `Drive::capture_with`. This includes the fractional closure
and a two-pole actuator. Sensitivity ranges from zero to 0.20 per kPa.
It acts on the last completed transglottal pressure step. There is no
acoustic feedback of the radiated sound into tissue vibration.

The experiment kept the diphones, physical release, outlets and relative
cavities at 0.30. It then enabled the following controls.

* `with_connected_voicing()` carries level between sonorants, resolves
  /wa/ even during overlaps and gates the diphone voicing prior. The
  identity seed and gesture durations determine the noise realization.
  All profiles see the same noise on the same plan. Schedules with
  identical durations can still share it.
* `with_tract_phase()` reconstructs minimum phase before splitting the
  excitation power. A turbulent band becoming fully aperiodic no longer
  rotates the low harmonics through the logarithmic floor.
* `with_radiated_aspiration()` models the low-frequency efficiency of
  aspiration during voicing. Whispers, unvoiced jets and the periodic
  source bypass this term.
* `select_with_continuity()` augments the phonation objective with energy
  fluctuations around the local cycle and dips below both sides of
  sonorant joins. It scores rendered PCM again after the multiscale search.
  Never compare its absolute costs to those of another objective.

The last trial used sensitivity 0.065 and `with_flow_spectrum(0.60)`.
In six reserved French utterances, both arms had zero TinyASR word errors
out of 39. Independent phone errors rose from 28 to 35 out of 128, even
as median absolute cycle-level curvature fell from 0.450 to 0.290 dB on
112 matched vowel frames. On a previous lot, word errors rose from 9 to
11 out of 34. This is an experimental setting with unresolved regressions.
There is no validated voice preset.

Run `cargo test -p this-voice --lib` and
`cargo test -p this-voice --test continuous` for the analytic and rendered
signal checks, including negative controls.

## Optional French value readings

Enable `french-values` to call `french::expand("Elle a 21 ans.")`. Its
`Reading` contains the complete sentence (“Elle a vingt et un ans.”)
and the source and output byte ranges for each expansion. Keep the written
form for display. Give the complete expanded utterance to the existing
phonemizer so that it can handle liaison. Ranges include a contracted
preposition when necessary, as in “de 1 €” becoming “d’un euro”. Clock
variants use `expand_with_clock` and `ClockStyle`. At 21:15, the standard,
explicit and conversational options produce “vingt et une heures quinze”,
“vingt et une heures quinze minutes” and “neuf heures et quart du soir”.

The contract is fr-FR. It uses num2words for cardinals, chrono for calendar
validation and integer arithmetic for minor currency units. Numeric dates
use day first with a four-digit year, or ISO year-month-day. Group
thousands with spaces. A dot or comma is decimal. Put the currency symbol
after the amount. Compact cents take two digits. Leading zeros or the
explicit cue “code” allow digit sequences. Limits are 15 integral digits,
16 fractional digits or 32 digits in a code. Unknown units written as
separate words pass through. Arbitrary identifiers, fractions, full postal
addresses, telephone numbers and free-form calendar prose are outside
scope. Return reading failures to the caller with byte positions.

## Optional phrase direction

`Drive::capture_phrased` accepts a `Phrasing` on an inertial gesture plan.
Nearby accents share prominence according to time between vowel centres.
A directed focus raises one nucleus, then compresses later accents within
the breath. The caller must solve any directed pause or duration changes
before creating the shared anatomy and samples. No reference waveform or
recognizer is an input. This is separate from the French text option.
Keep `capture_inertial` available for controlled comparisons. A stronger
focus can overstate an accent, and short numerical expressions can become
less intelligible. No expression is promoted automatically.

## Finite breath and fold controls

`Drive::capture_body` accepts a `physiology::Body` and an optional phrasing.
This is opt-in. The previous captures do not allocate a respiratory trace.
The effective length and linear mass change the first transverse mode at
the same control tension, relative to 14 mm and 8 g/m. The string model
uses `f = sqrt(T / mu) / (2 L)`. Tension in the trace is the equivalent
tension for the commanded mode. Measure pitch separately in the waveform.
These parameters cannot be read from a face mesh.

The pressure drop across the glottis depends on the oral constriction.
Oscillation builds up above a pressure threshold. It stops during silence
and is absent in a whisper. Available air changes by the integrated flow
on the sample clock. An explicitly silent span of at least 250 ms enables
a bounded external refill. The effective expiratory area excludes that
supply. This does not model an audible inspiration, tissue collision or
the full respiratory tract. `Drive::physiology(n)` reports end-of-sample
state, including cumulative transglottal work in joules. This work is
mechanical and cannot be equated to acoustic power.

## Optional spatial reception

With the `listening` feature, provide the mouth PCM and timestamped
`Emission` keys to `Scene::receive`. All positions are in metres in one
world frame. Set both ear coordinates in left/right anatomical order.
The head is stationary during a render. A single key is stationary,
otherwise space keys at most 10 ms apart, starting at sample zero.
Keep the mouth at least 25 cm from both ears. The 60 second limit
includes propagation and the filter tail. Invalid geometry, bad clocks
and overload return errors. No output gain is fitted.

The mono signal represents a relative on-axis pressure at one metre.
Each ear sums the direct path and six first-order image paths with
fractional delays. Set the six pressure coefficients to zero for free
field. Directional radiation and head shadow are approximate shelves.
The model excludes late reverberation, individual pinna filters,
occluders and calibration of pressure at the eardrum. Inspect
`Scene::paths` for the geometry and `this_audio_diagnostics::interaural_pcm16`
for the lag and level difference in the rendered pair. Filter phase and
reflections can shift the correlation peak away from the direct delay.
The listener never changes source selection or the speaker's motor state.

```sh
cargo test -p this-voice --test body
cargo test -p this-voice --features listening --test listening
```

### Optional coupling below the glottis

Use `Drive::capture_coupled` with a `Body` and a `physiology::Coupling`.
The default coupling preserves the output of `capture_body`. Enable each
mechanism separately to compare its effect at the same sample clock.

- `airway_m` sets the one-way effective length. A damped reflection
  returns after twice that distance. The flow and pressure boundary
  are solved together at each sample. The slow flow belongs to breathing.
- `margin_lag_s` sets a relaxation time for the upper margin. A harmonic
  mean of the openings limits the effective jet area. The radiation path
  also changes high partials and the phase of the flow derivative.
- `motor_variation` controls bounded, correlated pitch fluctuations
  during oscillation. The identity seed makes repeated runs deterministic.
- `with_glottal_aspiration` changes the division of power between coherent
  and turbulent excitation on voiced sonorants. Flow modulates aspiration
  at audio rate. Check the residual separately from the harmonics.

The geometry and coefficients are reduced hypotheses. There is no
measurement of an individual's trachea, mucosal wave or calibrated sound
pressure. The controls are experimental. Run `cargo test -p this-voice
--test coupling` and `cargo test -p this-voice --lib subglottal` for the
source, acoustic, zero-coupling and counterexample checks.

For a separate aspiration control, `with_aspiration_length` gives the
effective correlation length L in metres (0 to 4 mm). At jet velocity u,
the source power factor is u² / (u² + (2πfL)²), blended by sonority and
oscillation. The transglottal pressure and periodic excitation remain unchanged
for a fixed profile. The default length of zero bypasses this branch.

### Moving the noise source and the vocal folds

Use `Drive::capture_moving` with `SourceMotion` to opt in. With both
controls at zero and no relaxation override, the coupled path is unchanged.
The oral jet follows tongue posture, lip rounding and pressure. It takes
time to establish a groove. Effective aperture and pulse amplitude follow
slower motor fluctuations and recent glottal area. These are reduced source
models, with no sample from a reference voice in the renderer.

`select_with_motion` compares changes of high-band energy distribution at
both ends of a sibilant with the moving cavity prediction. A concentration
penalty rejects a sweeping tone as evidence of frication. Use full-rate
audio for this measurement. Recognition at 16 kHz cannot validate detail
above 8 kHz. Neither this cost nor a transcript qualifies perceived quality.

### Breath groups and vocal-fold contact

`Drive::capture_register` accepts four independent experimental amounts.
`inflection` combines overlapping stress gestures and terminal motion in
log frequency before driving laryngeal tension. `compliance` varies fold
closure time with filtered pressure and frequency, keeping the return
centred on the same phase. `support` reduces the repeated level attacks
of voiced gestures. `radiation` relaxes the extra attenuation of upper
aspiration bands, with no change to the playback gain. At zero, these
controls reproduce `capture_moving`. The control values are provisional.

`select_with_register` also examines the distribution of upper-band power
and rapid level changes in full 20 ms windows of realised voiced nuclei.
A concentrated tone can have the same integrated power as a broad
spectrum. Test the penalty and its counterexamples with
`cargo test -p this-voice --lib support_rejects` and the public controls
with `cargo test -p this-voice --test register`. A lower cost cannot
establish intelligibility or perceptual quality.

### Pressure-driven phonation and glide tracking

`Drive::capture_self_excited` opts into a symmetric transverse fold
mode. Tension sets the stiffness. Mean pressure, relative displacement
of the two margins and contact govern the motion. There is no prescribed
pulse train. Leave both `Register::compliance` and
`Coupling::margin_lag_s` at zero so the tissue dynamics are applied once.
Set `motor_variation` to zero to isolate aerodynamic onset.

`Drive::vibration` exposes the two edge positions, equilibrium and
velocity. Negative displacement relative to the midline denotes
compression. A closing crossing of the **loaded equilibrium** times a
cycle and can precede contact. The reported frequency stays zero until
two eligible crossings and resets on loss of support. These are model
observables. Measure the radiated WAV independently.

After `with_connected_voicing`, `with_glide_tracking(0.55)?` is a trial
setting for /wa/ and adjacent /w/ + /a/. Mouth opening, rounding and
tongue movement guide the release. `select_with_register` checks the
change of spectral shape on the produced signal at both ends of the
glide. Zero disables this objective and the corresponding timing change.
The geometry provider owns the motor targets. No word, transcript or
test recording is an input to this search.

The model is reduced and uncalibrated. Tests exercise sustained motion
at constant pressure, extinction, observed periods, whisper and a
realised glide. Run `cargo test -p this-voice --lib --test register`.

### Reversible tissue loading and a moving posterior release

`Drive::capture_adaptive` accepts a `vibration::Adaptation` alongside
the body and tissue. Each control is independent in [0,1].

* `load` compares fast and slow strain responses. Pressure and dissipated
  contact work come from the preceding sample. Contact loss is estimated
  for one modal mass. `FoldState` reports effective tension and transit time.
* `recruitment` tracks recent abduction. Tension can change as a sustained
  vowel settles, including between adjoining gestures. The mechanical
  clock continues through the transition.
* `carry` retains some abduction during a uvular fricative after a voiceless
  obstruent. This separate experiment can impair recognition.

All three default to zero. The controls are hypotheses for a reduced
model. Their time constants and effective forces are uncalibrated.
`Coupling::motor_variation` remains a separate, optional source of
correlated tension fluctuations.

With connected voicing and nonzero glide tracking,
`with_release_resonance` moves two damped low modes using the effective lip
aperture, protrusion, jaw and tongue dorsum. The existing propagation
and energy budgeting then act on the changed spectrum. Both compound
and adjacent /w/ + /a/ gestures are supported. The register objective
checks the change in lower-band energy balance on the actual PCM.
The final complete render competes against every whole trial. A lower
cost is a property of that objective, not a listening result.
