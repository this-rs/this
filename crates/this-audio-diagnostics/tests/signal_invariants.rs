//! Independent, synthetic controls of the public measurement APIs.
//! No target labels, recorded voice or external DSP implementation.
use std::f64::consts::{PI, TAU};
use this_audio_diagnostics::{
    analyze_wav, auditory::hear_wav, forward_fft, hann_amplitudes, mono_pcm16_wav,
};

fn near(got: f64, expected: f64, tolerance: f64) {
    assert!(
        (got - expected).abs() <= tolerance,
        "got {got:e}, expected {expected:e} within {tolerance:e}"
    );
}

// Direct scalar inner product, with implicit zero padding. Small n only.
fn coefficient(signal: &[(f64, f64)], n: usize, k: usize) -> (f64, f64) {
    let (mut cos_part, mut sin_part) = (0., 0.);
    for (j, &(x, y)) in signal.iter().enumerate() {
        let phase = TAU * ((j * k) % n) as f64 / n as f64;
        cos_part += x * phase.cos() + y * phase.sin();
        sin_part += y * phase.cos() - x * phase.sin();
    }
    (cos_part, sin_part)
}

fn windowed(x: &[f64]) -> Vec<(f64, f64)> {
    x.iter()
        .enumerate()
        .map(|(i, v)| {
            let t = PI * i as f64 / (x.len() - 1) as f64;
            (v * t.sin().powi(2), 0.)
        })
        .collect()
}

#[test]
fn complex_phase_orientation_and_parseval_across_lengths() {
    for n in [1, 2, 8, 32, 128] {
        let x: Vec<_> = (0..n)
            .map(|i| {
                let t = TAU * i as f64 / n as f64;
                (0.25 + (3. * t).cos(), (3. * t).sin() - (5. * t).cos())
            })
            .collect();
        let (mut re, mut im): (Vec<_>, Vec<_>) = x.iter().copied().unzip();
        forward_fft(&mut re, &mut im).unwrap();
        for k in 0..n {
            let (a, b) = coefficient(&x, n, k);
            near(re[k], a, 2e-12);
            near(im[k], b, 2e-12);
        }
        let energy: f64 = x.iter().map(|(a, b)| a * a + b * b).sum();
        let spectral: f64 = re.iter().chain(&im).map(|v| v * v).sum();
        near(spectral / n as f64, energy, 2e-11);
    }
}

#[test]
fn fractional_bin_leakage_and_zero_padding_use_the_unpadded_coherent_gain() {
    let x: Vec<_> = (0..128)
        .map(|i| 0.6 * (TAU * 19.5 * i as f64 / 128. + 0.17).cos())
        .collect();
    let w = windowed(&x);
    let coarse = hann_amplitudes(&x, 128).unwrap();
    let fine = hann_amplitudes(&x, 512).unwrap();
    // A symmetric Hann of length L has sum (L-1)/2.
    for (k, &amplitude) in coarse.iter().enumerate() {
        let (a, b) = coefficient(&w, 128, k);
        let factor = if k == 0 || k == 64 { 1. } else { 2. };
        near(amplitude, factor * a.hypot(b) / 63.5, 1e-12);
        near(fine[4 * k], amplitude, 1e-12);
    }
    near(fine[78], 0.6, 1e-5);
    assert!(coarse[19] > 0.49 && coarse[19] < 0.53);
    assert!(coarse[20] > 0.49 && coarse[20] < 0.53);
    let bare: Vec<_> = x.iter().map(|&v| (v, 0.)).collect();
    let (a, b) = coefficient(&bare, 128, 26);
    // Off-bin energy survives Hann weighting but the distant sidelobe
    // should be much smaller than with a rectangular window.
    assert!(coarse[26] > 1e-5 && coarse[26] < a.hypot(b) / 64. / 20.);
}

#[test]
fn quarter_duty_train_distinguishes_peak_rms_and_loudness_gain() {
    let observe = |gain: i16| {
        let pattern = [4096 * gain, 0, 0, 0, -4096 * gain, 0, 0, 0];
        let wav = mono_pcm16_wav(8000, &pattern.repeat(600)).unwrap();
        analyze_wav(&wav).unwrap()
    };
    let a = observe(1);
    let b = observe(-3);
    // Two samples of absolute amplitude 1/8 in each group of eight.
    near(a.summary().sample_peak_dbfs, -18.06179973983887, 1e-11);
    near(a.summary().rms_dbfs_mono, -24.082399653118497, 1e-11);
    let gain_db = 20. * 3f64.log10();
    let d = a.delta(&b);
    near(d.sample_peak_dbfs, gain_db, 1e-11);
    near(d.rms_dbfs_mono, gain_db, 1e-11);
    near(d.integrated_lufs.unwrap(), gain_db, 1e-9);
    assert_eq!(b.summary().full_scale_samples, 0);
}

#[test]
fn pitch_tracks_the_common_period_even_without_a_fundamental_bin() {
    // Harmonics 2 and 3 share the full period. Harmonic 2 alone has
    // half the period. There is no spectral component at 8000/42 Hz.
    for (third, cycles) in [(0., 2.), (4800., 1.)] {
        let pcm: Vec<_> = (0..1680)
            .map(|i| {
                let phase = TAU * (i % 42) as f64 / 42.;
                (6000. * (2. * phase).sin() + third * (3. * phase).cos()).round() as i16
            })
            .collect();
        let wav = mono_pcm16_wav(8000, &pcm).unwrap();
        let a = analyze_wav(&wav).unwrap();
        let frames = &a.frames()[1..a.frames().len() - 1];
        assert!(frames.len() >= 8);
        for f in frames {
            near(f.f0_hz_candidate.unwrap(), 8000. * cycles / 42., 0.35);
            assert!(f.periodicity > 0.999);
        }
    }
}

#[test]
fn energetic_aperiodic_input_and_subthreshold_periods_do_not_force_voicing() {
    let mut state = 17u32;
    let noise: Vec<i16> = (0..2400)
        .map(|_| {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            (state >> 16) as i16 / 3
        })
        .collect();
    let quiet: Vec<i16> = (0..2400)
        .map(|i| if i % 40 < 20 { 3 } else { -3 })
        .collect();
    for (pcm, energetic) in [(noise, true), (quiet, false)] {
        let wav = mono_pcm16_wav(8000, &pcm).unwrap();
        let a = analyze_wav(&wav).unwrap();
        assert_eq!(a.summary().rms_dbfs_mono > -20., energetic);
        assert!(a.frames().iter().all(|f| f.f0_hz_candidate.is_none()));
        assert!(hear_wav(&wav).unwrap().periods(&a).unwrap().is_empty());
    }
}

#[test]
fn every_erb_band_matches_the_two_sided_dft_including_shared_edges() {
    // At 9344 Hz bin 22 is exactly on 803 Hz. At 11025 Hz Nyquist is
    // fractional. Both cases include strong Nyquist and DC components.
    for rate in [9344u32, 11025] {
        let width = rate as usize / 50;
        let pcm: Vec<_> = (0..width * 4)
            .map(|i| {
                let sign = if i % 2 == 0 { 1. } else { -1. };
                (2000. + sign * 5000. + 9000. * (TAU * 22. * i as f64 / 256.).sin()).round() as i16
            })
            .collect();
        let ear = hear_wav(&mono_pcm16_wav(rate, &pcm).unwrap()).unwrap();
        let frame = ear.region(0, width as u32).unwrap();
        assert_eq!(frame.usable_frames, 1);
        let mut edges: Vec<_> = (1..)
            .map(|i| ((10f64.powf(2. * i as f64 / 21.4) - 1.) / 0.00437).round())
            .take_while(|&x| x < rate as f64 / 2.)
            .collect();
        edges.push(rate as f64 / 2.);
        assert_eq!(ear.upper_hz(), edges);
        assert_eq!(frame.band_power_dbfs.len(), edges.len());

        let x: Vec<_> = pcm[..width].iter().map(|&s| s as f64 / 32768.).collect();
        let w = windowed(&x);
        let mut oracle = vec![0.; edges.len()];
        // Integrate all 256 signed frequencies. The negative-frequency image
        // folds onto the same band, and the Nyquist endpoint occurs once.
        for k in 0..256 {
            let hz = k.min(256 - k) as f64 * rate as f64 / 256.;
            let idx = edges
                .iter()
                .position(|&hi| hz < hi)
                .unwrap_or(edges.len() - 1);
            let (a, b) = coefficient(&w, 256, k);
            oracle[idx] += a * a + b * b;
        }
        let normalization = 256. * 3. * (width - 1) as f64 / 8.;
        for (i, &db) in frame.band_power_dbfs.iter().enumerate() {
            near(10f64.powf(db / 10.), oracle[i] / normalization, 1e-13);
        }
        if rate == 9344 {
            let edge = edges.iter().position(|&hz| hz == 803.).unwrap();
            assert!(oracle[edge + 1] > oracle[edge]);
        }
    }
}

#[test]
fn equal_spectrum_impulses_cross_the_predicted_forward_mask_horizon() {
    // A central impulse excites every bin equally. At 8 kHz the adjacent
    // bands' bin counts are close enough that none masks its neighbour.
    // The earlier pulse has 64 times the probe power. The 10% memory
    // threshold crosses unit power after 40 ln(6.4) ms, between hops.
    let horizon_ms = 40. * 6.4f64.ln();
    for delay_ms in [-70, 70, 75, 120] {
        let mut pcm = [0i16; 2400];
        pcm[1200] = 1024;
        pcm[(1200 - 8 * delay_ms) as usize] = 8192;
        let ear = hear_wav(&mono_pcm16_wav(8000, &pcm).unwrap()).unwrap();
        let probe = ear.region(1120, 1280).unwrap();
        assert_eq!(probe.usable_frames, 1);
        let expected = if delay_ms > 0 && (delay_ms as f64) < horizon_ms {
            1.
        } else {
            0.
        };
        near(probe.masked_fraction.unwrap(), expected, 1e-12);
    }
}

#[test]
fn equal_level_two_tone_mixtures_expose_directional_spreading() {
    // These tones are well inside two adjacent ERB bands. Same total
    // energy, same 1:25 power ratio, reverse which one is stronger.
    let measure = |low: f64, high: f64| {
        let pcm: Vec<_> = (0..800)
            .map(|i| {
                let t = TAU * i as f64 / 8000.;
                (low * (1950. * t).sin() + high * (2500. * t).sin()).round() as i16
            })
            .collect();
        let ear = hear_wav(&mono_pcm16_wav(8000, &pcm).unwrap()).unwrap();
        ear.region(0, 160).unwrap()
    };
    let upward = measure(10000., 2000.);
    let downward = measure(2000., 10000.);
    near(upward.rms_dbfs, downward.rms_dbfs, 0.001);
    // 4% exceeds the downward threshold of 2.5% but falls below 10%
    // upward. Allow small Hann sidelobes and PCM16 rounding.
    near(upward.masked_fraction.unwrap(), 1. / 26., 1e-4);
    near(downward.masked_fraction.unwrap(), 0., 1e-4);
}
