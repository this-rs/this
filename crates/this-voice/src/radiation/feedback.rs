//! Search the realised PCM, then synthesise again with the selected controls.
//! No audio splices, ASR or expected word strings enter this loop.
use super::*;
use crate::{Descended, Span};
use this_audio_diagnostics::{auditory::phonation::Expectation, hann_amplitudes};
use this_brain::descent::{self, Below, Limits, Question, Scales};

#[derive(Debug)]
pub struct Selection {
    pub pcm: Vec<i16>,
    pub trials: Vec<f64>,
    pub whole: usize,
    pub proposed: Vec<usize>,
    pub cost: f64,
    pub proposal_cost: Option<f64>,
    pub refined: bool,
    pub proof: Descended,
}

fn rms_db(x: &[i16]) -> f64 {
    let pow = x
        .iter()
        .map(|&s| (f64::from(s) / 32768.).powi(2))
        .sum::<f64>()
        / x.len().max(1) as f64;
    10. * pow.max(1e-10).log10()
}
fn window(pcm: &[i16], n: usize, r: usize) -> &[i16] {
    &pcm[n.saturating_sub(r)..(n + r).min(pcm.len())]
}

// Compare relative envelopes *after* glottal sampling, noise, radiation,
// and quantisation. Peak amplitudes are the same statistic as the analyser.
fn spectrum(pcm: &[i16], at: usize) -> [f64; B] {
    let mut x = [0.; 1411];
    let start = at.saturating_sub(705);
    let offset = 705usize.saturating_sub(at);
    for (out, &v) in x[offset..].iter_mut().zip(&pcm[start..]) {
        *out = f64::from(v) / 32768.;
    }
    let mag = hann_amplitudes(&x, 2048).unwrap();
    let mut peaks = [1e-6f64; B];
    for (j, m) in mag.iter().enumerate() {
        let k = j * RATE as usize / (2048 * 75);
        if k >= B {
            break;
        }
        peaks[k] = peaks[k].max(*m);
    }
    let db = peaks.map(|m| 20. * m.log10());
    std::array::from_fn(|k| {
        let mut sum = 0.;
        let mut weight = 0.;
        for (i, &v) in db.iter().enumerate().take(k + 4).skip(k.saturating_sub(3)) {
            let w = (-0.5 * (i.abs_diff(k) as f64).powi(2)).exp();
            sum += v * w;
            weight += w;
        }
        sum / weight
    })
}
fn distance(db: &[f64; B], e: &Envelope, length: f64) -> f64 {
    let (mut sq, mut sum, mut total) = (0., 0., 0.);
    for (k, &v) in db.iter().enumerate().take(126).skip(2) {
        let diff = v - db_at(e, (k as f64 + 0.5) * 75. * length, 0.);
        let w = if k < 49 { 1. } else { 0.25 };
        sq += w * diff * diff;
        sum += w * diff;
        total += w;
    }
    (sq / total - (sum / total).powi(2)).max(0.).sqrt()
}
pub(super) fn nucleus(p: &str) -> bool {
    matches!(
        p,
        "a" | "wa"
            | "i"
            | "o"
            | "ɔ"
            | "y"
            | "ɛ"
            | "e"
            | "ø"
            | "u"
            | "œ"
            | "ə"
            | "ɑ̃"
            | "ɔ̃"
            | "œ̃"
            | "ɛ̃"
    )
}

/// French hypotheses about sustained portions only. The existing 8 ms
/// release lens still owns stops. A rhotic may be voiced or devoiced.
pub fn phonation_target(phone: &str, whisper: bool) -> Option<Expectation> {
    match phone {
        "sil" => Some(Expectation::Quiet),
        "f" | "s" | "ʃ" => Some(Expectation::Unvoiced),
        "v" | "z" | "ʒ" => Some(if whisper {
            Expectation::Unvoiced
        } else {
            Expectation::VoicedFricative
        }),
        p if nucleus(p) || matches!(p, "m" | "n" | "ɲ" | "l" | "j" | "w" | "ɥ") => {
            Some(if whisper {
                Expectation::Whisper
            } else {
                Expectation::Voiced
            })
        }
        _ => None,
    }
}

// Consonant power needs a voiced reference. Absolute thresholds reward
// attenuating the whole utterance. Do not invent a reference on /sss/.
fn vowel_reference(spans: &[Span<'_>], pcm: &[i16]) -> Option<f64> {
    let mut levels: Vec<_> = spans
        .iter()
        .filter(|s| nucleus(s.phone))
        .map(|s| rms_db(window(pcm, (s.first + s.len() / 2) as usize, 530)))
        .filter(|&x| x > -90.)
        .collect();
    levels.sort_by(f64::total_cmp);
    levels.get(levels.len() / 2).copied()
}

// Broad ERB bands around 3–6, 6–9 and >9 kHz, in dB relative to
// vowel nuclei. Provisional upper envelopes, not hearing thresholds.
fn excess(phone: &str, reference: f64, upper: &[f64], db: &[f64]) -> f64 {
    let limits = match phone {
        "s" | "z" => [-23., -6., -3.],
        "ʃ" | "ʒ" => [-7., -6., -11.],
        "f" | "v" => [-21., -16., -13.],
        _ if nucleus(phone) => [-21., -26., -25.],
        _ => return 0.,
    };
    let mut bands = [0.; 3];
    for (&hz, &level) in upper.iter().zip(db) {
        if hz > 2798. {
            let j = usize::from(hz > 5544.) + usize::from(hz > 8649.);
            bands[j] += 10f64.powf((level - reference) / 10.);
        }
    }
    bands
        .into_iter()
        .zip(limits)
        .map(|(p, limit)| (10. * p.max(1e-12).log10() - limit).max(0.))
        .sum()
}

// Inspect the first 8 ms of radiated sound at the open outlet. Penalize
// diffuse energy outside the expected place band, not the quiet mid-hold.
fn release_loss(samples: &[i16], hz: f64, bw: f64, reference: f64) -> f64 {
    if samples.len() < 128 {
        return 18.;
    }
    let frame: Vec<_> = samples.iter().map(|&x| f64::from(x) / 32768.).collect();
    let mut total = 0.;
    let mut band = 0.;
    for (i, m) in hann_amplitudes(&frame, 512)
        .unwrap()
        .into_iter()
        .enumerate()
    {
        let f = i as f64 * SR / 512.;
        let power = m * m;
        total += power;
        band += power / (1. + ((f - hz) / bw).powi(2));
    }
    let share = band / total.max(1e-14);
    let level = rms_db(samples) - reference;
    8. * (1. - share) + 0.45 * (level + 15.).abs().min(45.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_local_power_excursions_without_penalizing_a_crescendo() {
        let contour = |gain: f64, drop: f64| -> Vec<i16> {
            (0..4096)
                .map(|i| {
                    let wave = (TAU * i as f64 / 192.).sin();
                    let slope = amp(12. * i as f64 / 4096.);
                    let level = if (1800..2296).contains(&i) { drop } else { 1. };
                    (gain * wave * slope * level).round() as i16
                })
                .collect()
        };
        let constant = contour(700., 1.);
        assert_eq!(cycle_loss(&constant, 192), 0.);
        assert_eq!(join_loss(&constant, 2048), 0.);
        assert_eq!(cycle_loss(&constant[..300], 192), 0.);
        let notch = contour(700., 0.4);
        assert!(cycle_loss(&notch, 192) > 1.);
        assert!(join_loss(&notch, 2048) > 3.);
        let twice = contour(1400., 0.4);
        assert!((cycle_loss(&twice, 192) - cycle_loss(&notch, 192)).abs() < 0.01);
        assert!(cycle_loss(&contour(700., 2.), 192) > 1.);
    }

    #[test]
    fn outlet_loss_rejects_silence_and_a_wrong_place_at_equal_level() {
        let tone = |f: f64| -> Vec<i16> {
            (0..353)
                .map(|i| (900. * (TAU * i as f64 * f / SR).sin()).round() as i16)
                .collect()
        };
        let near = tone(1690.);
        let far = tone(4900.);
        let score = |samples: &[i16], reference| release_loss(samples, 1690., 430., reference);
        let correct = score(&near, -19.);
        assert!((rms_db(&near) - rms_db(&far)).abs() < 0.1);
        assert!(score(&far, -19.) > correct + 6.);
        assert!(score(&[0; 353], -19.) > correct + 15.);
        assert!(score(&[], -19.).is_finite());
        let twice: Vec<_> = near.iter().map(|x| x * 2).collect();
        let shifted = score(&twice, -19. + 20. * 2f64.log10());
        assert!((correct - shifted).abs() < 1e-8);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Objective {
    Envelope,
    Phonation,
    Continuity,
    Motion,
    Register,
}

// Evidence inside a voiced nucleus. A stationary whistle in the target
// band must not masquerade as dispersed upper-band energy. Use complete
// 20 ms windows spaced by 10 ms, with a separate guard on fast level steps.
fn support_loss(pcm: &[i16]) -> f64 {
    let mut previous: Option<f64> = None;
    let mut cost = 0.;
    let mut n = 0;
    for frame in pcm.windows(882).step_by(441) {
        let level = rms_db(frame);
        if level < -48. {
            previous = None;
            continue;
        }
        let x = frame
            .iter()
            .map(|&v| f64::from(v) / 32768.)
            .collect::<Vec<_>>();
        let bins = hann_amplitudes(&x, 1024).expect("fixed size window");
        let (mut total, mut upper, mut peak) = (0., 0., 0_f64);
        for (i, p) in bins.iter().enumerate().skip(1) {
            let f = i as f64 * SR / 1024.;
            let w = p * p;
            total += w;
            if (3100. ..8000.).contains(&f) {
                upper += w;
                peak = peak.max(w);
            }
        }
        let db = 10. * (upper / total.max(1e-14)).max(1e-10).log10();
        let concentration = peak / upper.max(1e-14);
        cost += 0.19 * (-31. - db).clamp(0., 14.)
            + 0.28 * (db + 20.).max(0.)
            + 4. * (concentration - 0.27).max(0.);
        if let Some(last) = previous {
            cost += 0.45 * ((level - last).abs() - 3.5).max(0.);
        }
        previous = Some(level);
        n += 1;
    }
    if n == 0 { 0. } else { cost / n as f64 }
}

#[test]
fn support_rejects_spikes_and_narrow_lines_at_equal_level() {
    let make = |kind: u8, amplitude: f64| -> Vec<i16> {
        (0..4410)
            .map(|j| {
                let wave = |hz: f64| (TAU * j as f64 * hz / SR).sin();
                let air = match kind {
                    0 => 0.,
                    1 => 0.04 * wave(4200.),
                    _ => (0..16)
                        .map(|k| 0.01 * wave(3270. + k as f64 * 237.))
                        .sum::<f64>(),
                };
                let gain = if kind == 3 && (1200..2600).contains(&j) {
                    0.12
                } else {
                    1.
                };
                (amplitude * gain * (wave(220.) + air)) as i16
            })
            .collect()
    };
    let reference = support_loss(&make(2, 15000.));
    for kind in [0, 1, 3] {
        assert!(support_loss(&make(kind, 15000.)) > reference + 0.1);
    }
    assert!((support_loss(&make(2, 7500.)) - reference).abs() < 0.005);
    assert_eq!(support_loss(&[0; 881]), 0.);
}

// Two 20 ms windows inside the gesture, including the upper tail that
// the population envelope (160 bands) cannot describe. A narrow line
// can move too, so charge for excessive single-bin concentration.
fn jet_moment(samples: &[i16]) -> Option<(f64, f64)> {
    let x: Vec<_> = samples.iter().map(|&s| f64::from(s) / 32768.).collect();
    let bins = hann_amplitudes(&x, 1024).ok()?;
    let (mut moment, mut mass, mut peak) = (0., 0., 0_f64);
    for (i, p) in bins.into_iter().enumerate() {
        let f = i as f64 * SR / 1024.;
        if f >= 3000. {
            mass += p * p;
            moment += p * p * f;
            peak = peak.max(p * p);
        }
    }
    if mass > 1e-7 {
        Some((moment / mass, peak / mass))
    } else {
        None
    }
}

fn jet_loss(samples: &[i16], expected_ratio: f64) -> f64 {
    if samples.len() < 1764 {
        return 0.;
    }
    let half = 441;
    let at = |n: usize| jet_moment(&samples[n - half..n + half]);
    let (Some((a, p)), Some((b, q))) = (at(samples.len() / 4), at(samples.len() * 3 / 4)) else {
        return 3.;
    };
    let trajectory = ((b / a) / expected_ratio).ln().abs();
    (7. * trajectory + 6. * (p.max(q) - 0.16).max(0.)).min(3.)
}

#[test]
fn jet_checks_require_broadband_motion_and_reject_silence() {
    let mut seed = 31u32;
    let sweep: Vec<_> = (0..4410)
        .map(|i| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let x = seed as f64 / u32::MAX as f64 - 0.5;
            let f = if i < 2205 { 6000. } else { 9000. };
            let t = i as f64 / SR;
            let v = (0..12)
                .map(|k| (TAU * (f + 170. * k as f64) * t + (k * k) as f64).sin())
                .sum::<f64>();
            (800. * (v + 0.15 * x)) as i16
        })
        .collect();
    let tone: Vec<_> = (0..4410)
        .map(|i| (2000. * (TAU * 9000. * i as f64 / SR).sin()) as i16)
        .collect();
    let good = jet_loss(&sweep, 1.43);
    assert!(good < jet_loss(&sweep, 1.));
    assert!(good < jet_loss(&tone, 1.));
    assert!(good < jet_loss(&[0; 4410], 1.));
    let quiet: Vec<_> = sweep.iter().map(|x| x / 3).collect();
    assert!((jet_loss(&quiet, 1.43) - good).abs() < 0.01);
    assert_eq!(jet_loss(&[0; 1763], 1.), 0.);
}

// Measure emitted energy in overlapping two-period windows. A local
// second difference in dB rejects constant gain and linear crescendos.
// Keep isolated excursions above the provisional tolerance. The period
// is a drive hypothesis, not a pitch measurement from the microphone.
fn cycle_loss(pcm: &[i16], period: usize) -> f64 {
    if period < 2 || pcm.len() < 4 * period {
        return 0.;
    }
    let mut previous = None;
    let mut slope = None;
    let mut peak: f64 = 0.;
    let mut sum = 0.;
    let mut count = 0;
    for x in pcm.windows(2 * period).step_by(period) {
        let power = x
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                let w = 0.5 - 0.5 * (TAU * i as f64 / (2 * period) as f64).cos();
                w * f64::from(v).powi(2)
            })
            .sum::<f64>()
            / period as f64;
        let level = 10. * power.max(1.).log10();
        if let Some(last) = previous {
            let step: f64 = level - last;
            if let Some(old) = slope {
                let change: f64 = step - old;
                let excess = (change.abs() - 0.8).clamp(0., 8.);
                peak = peak.max(excess);
                sum += excess;
                count += 1;
            }
            slope = Some(step);
        }
        previous = Some(level);
    }
    0.4 * peak + sum / count.max(1) as f64
}

// No target level and no reward for flattening a legitimate transition.
// Only penalise a notch below *both* sustained flanks.
fn join_loss(pcm: &[i16], n: usize) -> f64 {
    const W: usize = 441;
    if n < 2 * W || n + 2 * W > pcm.len() {
        return 0.;
    }
    let quiet = rms_db(&pcm[n - 2 * W..n - W]).min(rms_db(&pcm[n + W..n + 2 * W]));
    let middle = rms_db(&pcm[n - W / 2..n + W / 2 + 1]);
    (quiet - middle - 1.).clamp(0., 12.)
}

// Signed spectral motion in the first three formant bands. A static
// vowel could fit the middle of /wa/ without the glide ever emerging.
// Remove the common level change before comparing directions. Limit
// the reward so an exaggerated sweep is not a better solution.
fn movement(a: &[f64; B], b: &[f64; B], w: &Envelope, v: &Envelope, scale: f64) -> f64 {
    let (mut xy, mut xx, mut x, mut y) = (0., 0., 0., 0.);
    let bins = 2..45;
    let count = bins.len() as f64;
    for i in bins {
        let f = (i as f64 + 0.5) * 75. * scale;
        let target = db_at(v, f, 0.) - db_at(w, f, 0.);
        let heard = b[i] - a[i];
        xy += target * heard;
        xx += target * target;
        x += target;
        y += heard;
    }
    let spread = xx - x * x / count;
    if spread < count {
        return 0.;
    }
    let projection = (xy - x * y / count) / spread;
    (0.65 - projection).clamp(0., 2.)
}

// Measure how the low-frequency energy migrates as the neck opens.
// A level change alone, or a stationary first mode, cannot satisfy this.
fn opening_cost(early: &[f64; B], late: &[f64; B], scale: f64) -> f64 {
    let balance = |db: &[f64; B]| {
        let mut energy = [1e-12; 2];
        for (i, &v) in db.iter().enumerate().take(24) {
            let f = (i as f64 + 0.5) * 75. * scale;
            if (375. ..1100.).contains(&f) {
                energy[usize::from(f >= 700.)] += 10f64.powf(v / 10.);
            }
        }
        10. * (energy[1] / energy[0]).log10()
    };
    (1. - (balance(late) - balance(early)) / 9.).clamp(0., 2.)
}

impl Drive<'_> {
    fn costs(&self, pcm: &[i16], objective: Objective) -> Vec<f64> {
        let scale = self.plan.identity.tract_scale as f64;
        let intensity = self.plan.intent.intensity as f64;
        let spans = &self.plan.spans;
        let reference = if self.phonation != Phonation::Original && !self.plan.intent.whisper {
            vowel_reference(spans, pcm)
        } else {
            None
        };
        let mut out = vec![0.; spans.len()];
        // Shorter plans have no complete analyser admission interval.
        // Preserve the time-domain and local FFT checks for those plans.
        let ear = this_audio_diagnostics::mono_pcm16_wav(RATE, pcm)
            .ok()
            .and_then(|wav| this_audio_diagnostics::auditory::hear_wav(&wav).ok());
        let phonation = ear
            .as_ref()
            .filter(|_| objective != Objective::Envelope)
            .map(|receiver| receiver.phonation());
        let mut previous: Option<this_audio_diagnostics::auditory::EarEstimate> = None;
        for (i, s) in spans.iter().enumerate() {
            if s.phone == "sil" {
                previous = None;
                continue;
            }
            let e = self.shapes[i];
            let end = s.end as usize;
            let start = s.first as usize;
            let mid = (end + start) / 2;
            let rms = |n| rms_db(window(pcm, n, 176));
            let observed = spectrum(pcm, mid);
            let d = distance(&observed, e, scale);
            let mut margin = 0.;
            for j in [i.saturating_sub(1), (i + 1).min(spans.len() - 1)] {
                if i != j && spans[j].phone != "sil" && s.phone != spans[j].phone {
                    margin += (0.85 + d - distance(&observed, self.shapes[j], scale)).max(0.);
                }
            }
            let level = rms_db(window(pcm, mid, 530));
            let mut loss = d + margin * 0.4;
            if objective == Objective::Register && self.glide_tracking > 0. {
                let glide = match s.phone {
                    "wa" => Some((self.glide.unwrap(), e, end)),
                    "w" if spans.get(i + 1).is_some_and(|p| p.phone == "a") => {
                        Some((e, self.shapes[i + 1], spans[i + 1].end as usize))
                    }
                    _ => None,
                };
                if let Some((w, vowel, last)) = glide
                    && last - start >= 2117
                {
                    let begin = spectrum(pcm, start + (last - start) / 5);
                    let finish = spectrum(pcm, last - (last - start) / 5);
                    let mut path = movement(&begin, &finish, w, vowel, scale);
                    if self.release_resonance > 0. {
                        path += self.release_resonance * opening_cost(&begin, &finish, scale);
                    }
                    let endpoint =
                        0.5 * (distance(&begin, w, scale) + distance(&finish, vowel, scale));
                    let weight = self.glide_tracking;
                    if s.phone == "wa" {
                        loss = mix(loss, endpoint + 2.25 * path, weight);
                    } else {
                        loss += weight * path;
                        out[i + 1] += weight * path;
                    }
                }
            }
            if stop(s.phone) {
                // Closure and burst must be distinguishable in physical time.
                let hold = rms(start + (end - start) / 3);
                let peak = ((mid..end).step_by(88)).map(rms).fold(-100., f64::max);
                let target = if voiced(s.phone) { 3. } else { 14. };
                loss = 0.28 * d
                    + 0.7 * (target - (peak - hold)).max(0.)
                    + 0.26 * (peak + 30. - 20. * intensity.log10()).abs();
                if let Some(Some(o)) = self.outlets.get(i)
                    && let Some(vowel) = reference
                {
                    let attack = &pcm[o.open..o.end.min(o.open + 353)];
                    loss = release_loss(attack, o.hz as f64, o.width as f64, vowel)
                        + 0.7 * (target - (rms_db(attack) - hold)).max(0.);
                }
            } else {
                let target = e.level + 20. * (0.64 * intensity).log10();
                loss += 0.28 * (level - target).abs();
                let r = ((end - start) * 3 / 8).min(1588);
                let sides = 0.5 * (rms(mid - r) + rms(mid + r));
                let fall = if nucleus(s.phone) { 3. } else { 0. };
                loss += 0.16 * (level - sides - fall).abs();
                if nucleus(s.phone) && !self.plan.intent.whisper {
                    let pitch = self.frames[mid].1.f0_hz;
                    if pitch > 0. {
                        let period = (SR / pitch as f64).round() as usize;
                        let frame = window(pcm, mid, period * 2);
                        let (mut xx, mut yy, mut xy) = (0., 0., 0.);
                        for (&a, &b) in frame.iter().zip(frame.iter().skip(period)) {
                            let (x, y) = (f64::from(a), f64::from(b));
                            xx += x * x;
                            yy += y * y;
                            xy += x * y;
                        }
                        let corr = xy / (xx * yy).sqrt().max(1.);
                        loss += if reference.is_some() {
                            12. * (corr - 0.956).abs()
                        } else {
                            4. * (corr - 0.93).abs()
                        };
                    }
                }
            }
            if i > 0 && spans[i - 1].phone != "sil" {
                let a = rms_db(window(pcm, start, 88));
                let side =
                    (rms(start.saturating_sub(485)) + rms((start + 485).min(pcm.len()))) * 0.5;
                loss += 0.3 * (side - a - 7.).max(0.);
            }
            // The transition peak can fall before the nominal contact.
            // Score it on its own acoustic clock and attribute it to both gestures.
            if let Some(Some(pair)) = self.transitions.get(i) {
                let center = ((self.anchor(i) + self.anchor(i + 1)) * 0.5) as usize;
                let knot = &pair.knots[2];
                let template = Envelope {
                    db: knot.db,
                    level: knot.level,
                    onset: [0.; B],
                    offset: [0.; B],
                };
                let deviation = distance(&spectrum(pcm, center), &template, scale);
                let energy = (rms_db(window(pcm, center, 530))
                    - knot.level
                    - 20. * (intensity * 0.64).log10())
                .abs();
                let joint = pair.weight * (0.39 * deviation + 0.07 * energy);
                out[i + 1] += joint;
                loss += joint;
            }
            if let Some(receiver) = &ear {
                let heard = receiver
                    .region(s.first, s.end)
                    .expect("validated partition");
                if self.phonation.accented()
                    && stop(s.phone)
                    && let Some(release) = receiver
                        .landmarks(s.first, s.end)
                        .expect("validated partition")
                        .release
                {
                    // A late increase in first-difference energy should
                    // accompany the pressure release. Keep the existing
                    // level and spectrum constraints against isolated clicks.
                    loss += 2. * (0.6 - release.late_excess).max(0.);
                }
                if let Some(level) = reference {
                    loss +=
                        0.32 * excess(s.phone, level, receiver.upper_hz(), &heard.band_power_dbfs);
                }
                if let Some(before) = &previous
                    && spans[i - 1].phone != s.phone
                    && let Some(diff) = heard.contrast(before).shape_distance
                {
                    // Weakly separated adjacent shapes and excess mask are
                    // penalties, never a proxy for a listening qualification.
                    loss += 3.5 * (0.46 - diff).max(0.);
                }
                if let Some(mask) = heard.masked_fraction {
                    loss += 8. * mask;
                }
                previous = Some(heard);
            }
            // No zero padding across short gestures. This term is bounded
            // independently of span length, including for whispered nuclei.
            if let Some(track) = &phonation
                && let Some(target) = phonation_target(s.phone, self.plan.intent.whisper)
                && let Ok(local) = track.region(s.first, s.end)
                && let Some(cost) = local.loss(target)
            {
                loss += 4. * cost;
            }
            if objective == Objective::Register && nucleus(s.phone) && !self.plan.intent.whisper {
                let trim = ((end - start) / 6).min(441);
                loss += support_loss(&pcm[start + trim..end - trim]);
            }
            if matches!(objective, Objective::Motion | Objective::Register)
                && self.motion.jet > 0.
                && matches!(s.phone, "s" | "z" | "ʃ" | "ʒ")
            {
                let alveolar = f64::from(u8::from(matches!(s.phone, "s" | "z")));
                let scale_at = |j: usize| {
                    motion::Jet::new(
                        self.frames[j].0,
                        f64::from(self.groove[j]),
                        alveolar,
                        1. - alveolar,
                        self.motion.jet,
                    )
                    .scale
                };
                let ratio =
                    scale_at(start + 3 * (end - start) / 4) / scale_at(start + (end - start) / 4);
                loss += jet_loss(&pcm[start..end], ratio);
            }
            if matches!(
                objective,
                Objective::Continuity | Objective::Motion | Objective::Register
            ) && !self.plan.intent.whisper
            {
                if nucleus(s.phone) {
                    let hz = self.frames[mid].1.f0_hz;
                    let margin = ((end - start) / 5).min(661);
                    if hz > 0. {
                        loss += cycle_loss(
                            &pcm[start + margin..end - margin],
                            (SR / f64::from(hz)).round() as usize,
                        );
                    }
                }
                if i > 0
                    && sonorant(s.phone)
                    && sonorant(spans[i - 1].phone)
                    && s.len().min(spans[i - 1].len()) >= 882
                {
                    let penalty = 0.5 * join_loss(pcm, start);
                    loss += penalty;
                    out[i - 1] += penalty;
                }
            }
            out[i] += loss;
        }
        out
    }

    /// The proof establishes each finite local choice only. Re-evaluate the
    /// assembled trajectory, retaining the best whole trial on regression.
    pub fn select(&self, profiles: &[Profile]) -> Result<Selection, Error> {
        self.select_mode(profiles, Objective::Envelope)
    }

    /// Opt in to local voicing constraints measured on every realised trial
    /// and on the complete resynthesis. Costs across modes are incomparable.
    pub fn select_with_phonation(&self, profiles: &[Profile]) -> Result<Selection, Error> {
        self.select_mode(profiles, Objective::Phonation)
    }

    /// Evaluate phonation, local cycle stability and sonorant junctions
    /// on the actual PCM of each trial, then recheck the complete proposal.
    pub fn select_with_continuity(&self, profiles: &[Profile]) -> Result<Selection, Error> {
        self.select_mode(profiles, Objective::Continuity)
    }

    /// Evaluate the observed movement of the turbulent spectrum in
    /// addition to the continuity, phonation and envelope objectives.
    pub fn select_with_motion(&self, profiles: &[Profile]) -> Result<Selection, Error> {
        self.select_mode(profiles, Objective::Motion)
    }

    /// Evaluate voiced support and upper-band contrast in addition to
    /// motion, continuity, phonation and spectral envelope costs.
    pub fn select_with_register(&self, profiles: &[Profile]) -> Result<Selection, Error> {
        self.select_mode(profiles, Objective::Register)
    }

    fn select_mode(&self, profiles: &[Profile], objective: Objective) -> Result<Selection, Error> {
        if !(2..=10).contains(&profiles.len()) {
            return Err(Error::Control);
        }
        let spans = &self.plan.spans;
        let mut errors = Vec::new();
        let mut trials = Vec::new();
        let count = spans.iter().filter(|s| s.phone != "sil").count() as f64;
        let mean = |x: &[f64]| x.iter().sum::<f64>() / count;
        for &k in profiles {
            let pcm = self.render(&vec![k; spans.len()])?;
            let costs = self.costs(&pcm, objective);
            trials.push(mean(&costs));
            errors.push(costs);
        }
        let mut search = Search {
            spans,
            errors,
            picks: vec![0; spans.len()],
            whole: 0,
        };
        let proof = descent::descend(
            &mut search,
            vec![Below {
                part: Part {
                    lo: 0,
                    hi: spans.len(),
                    depth: 0,
                    parent: None,
                },
                left: 1,
                because: vec![],
            }],
            Limits {
                steps: 50_000_000,
                parts: spans.len() * 3 + 1,
                ..Limits::default()
            },
        )
        .map_err(|_| Error::Solver)?;
        if proof.scales.len() != 4
            || proof
                .scales
                .iter()
                .any(|s| s.proved != s.parts || s.taken != s.parts || s.cut + s.let_be > 0)
        {
            return Err(Error::Solver);
        }
        let whole = search.whole;
        let proposed = search.picks;
        let candidate = self.render(&proposed.iter().map(|&i| profiles[i]).collect::<Vec<_>>());
        let proposal_cost = candidate
            .as_ref()
            .ok()
            .map(|x| mean(&self.costs(x, objective)));
        let refined = proposal_cost.is_some_and(|x| x < trials[whole]);
        let (pcm, cost) = if refined {
            (candidate?, proposal_cost.unwrap())
        } else {
            (
                self.render(&vec![profiles[whole]; spans.len()])?,
                trials[whole],
            )
        };
        Ok(Selection {
            pcm,
            trials,
            whole,
            proposed,
            proposal_cost,
            cost,
            refined,
            proof,
        })
    }
}
#[derive(Clone, Copy)]
struct Part {
    lo: usize,
    hi: usize,
    depth: u8,
    parent: Option<usize>,
}
struct Search<'a> {
    spans: &'a [Span<'a>],
    errors: Vec<Vec<f64>>,
    picks: Vec<usize>,
    whole: usize,
}
impl Scales for Search<'_> {
    type Part = Part;
    fn question(&mut self, p: &Part) -> Question {
        let mut apart = Vec::new();
        let mut worth = Vec::new();
        for (i, e) in self.errors.iter().enumerate() {
            for j in 0..i {
                apart.push([j as u32, i as u32]);
            }
            let prior = if p.parent.is_some_and(|k| k != i) {
                0.22
            } else {
                0.
            };
            let loss = e[p.lo..p.hi].iter().sum::<f64>() / (p.hi - p.lo) as f64 + prior;
            worth.push(1_000_000_000 - (loss * 1_000_000.).round() as i64);
        }
        Question {
            one_of: vec![(0..worth.len() as u32).collect()],
            apart,
            worth,
            needs: vec![],
        }
    }
    fn settle(&mut self, p: &Part, taken: &[u32]) -> Vec<Below<Part>> {
        let choice = taken[0] as usize;
        if p.depth == 0 {
            self.whole = choice
        }
        self.picks[p.lo..p.hi].fill(choice);
        if p.depth == 3 {
            return vec![];
        }
        let mut lo = p.lo;
        let mut children = Vec::new();
        for i in p.lo..p.hi {
            let s = self.spans[i];
            if s.phone == "sil" {
                lo = i + 1;
                continue;
            }
            let last = i + 1 == p.hi || self.spans[i + 1].phone == "sil";
            // Accent group, then one vowel nucleus with its approach,
            // then individual gestures scored with their neighbours.
            if last
                || match p.depth {
                    0 => s.stress,
                    1 => nucleus(s.phone),
                    _ => true,
                }
            {
                children.push(Below {
                    part: Part {
                        lo,
                        hi: i + 1,
                        depth: p.depth + 1,
                        parent: Some(choice),
                    },
                    because: taken.to_vec(),
                    left: 1,
                });
                lo = i + 1;
            }
        }
        children
    }
    fn unsettle(&mut self, p: &Part, _: &[u32]) {
        if p.depth == 0 {
            self.whole = 0;
        }
        self.picks[p.lo..p.hi].fill(p.parent.unwrap_or(0));
    }
}

#[test]
fn jet_cost_observes_high_bands_and_is_relative_to_voiced_level() {
    let upper = [2798., 5544., 8649., 10781.];
    let score = |shift: f64, upper_db: f64| {
        let levels = [-17., -55., -39., upper_db].map(|d| d + shift);
        excess("s", -18. + shift, &upper, &levels)
    };
    assert_eq!(score(0., -29.), 0.);
    assert!(score(0., -17.) > 0.);
    assert_eq!(score(0., -17.), score(-20., -17.));
    assert_eq!(excess("s", -20., &upper, &[]), 0.);
}

#[test]
fn glide_direction_rejects_stationary_and_reversed_examples_even_when_louder() {
    let shape = |x: f64| Envelope {
        db: std::array::from_fn(|j| if j < 13 { -20. + x } else { -20. - x }),
        onset: [0.; B],
        offset: [0.; B],
        level: -19.,
    };
    let w = shape(6.);
    let a = shape(-6.);
    let test = |x, y| movement(x, y, &w, &a, 1.);
    assert_eq!(test(&w.db, &a.db), 0.);
    let stationary = test(&w.db, &w.db);
    assert!(stationary > 0. && test(&a.db, &w.db) > stationary);
    assert!((test(&w.db, &w.db.map(|v| v + 10.)) - stationary).abs() < 1e-10);
    assert_eq!(movement(&w.db, &a.db, &w, &w, 1.), 0.);
}

#[test]
fn opening_loss_separates_resonance_shift_from_gain() {
    let mut lower = [-55.; B];
    let mut upper = lower;
    lower[6] = -15.;
    upper[11] = -15.;
    assert_eq!(opening_cost(&lower, &upper, 1.), 0.);
    assert_eq!(opening_cost(&upper, &lower, 1.), 2.);
    assert!((opening_cost(&upper, &upper.map(|x| x + 8.), 1.) - 1.).abs() < 1e-6);
    let muted = [-120.; B];
    assert_eq!(opening_cost(&muted, &muted, 1.), 1.);
}
