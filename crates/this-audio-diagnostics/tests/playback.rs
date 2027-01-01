use this_audio_diagnostics::{auditory::playback::compare_playback, mono_pcm16_wav};

fn mono(x: &[i16]) -> Vec<u8> {
    mono_pcm16_wav(11025, x).unwrap()
}

fn stereo(a: &[i16], b: &[i16]) -> Vec<u8> {
    let both: Vec<_> = a.iter().zip(b).flat_map(|(&x, &y)| [x, y]).collect();
    let mut wav = mono(&both);
    wav[22..24].copy_from_slice(&2u16.to_le_bytes());
    wav[28..32].copy_from_slice(&44100u32.to_le_bytes());
    wav[32..34].copy_from_slice(&4u16.to_le_bytes());
    wav
}

#[test]
fn agreement_in_silence_is_not_a_gain_or_an_audibility_measurement() {
    let w = mono(&[0; 1103]);
    let p = compare_playback(&w, &w).unwrap();
    assert!(p.exact());
    assert_eq!(p.downmix.first_difference, None);
    assert_eq!(p.downmix.max_error_sample, None);
    assert_eq!(p.downmix.signed_gain, None);
    assert_eq!(p.downmix.signal_to_error_db, None);
    assert_eq!(p.erb_error, None);
    assert!(!p.json().contains("NaN"));
}

#[test]
fn same_rms_and_spectrum_do_not_hide_an_inverted_channel() {
    let x: Vec<i16> = (0..2205)
        .map(|i| if i % 17 < 8 { 4096 } else { -4096 })
        .collect();
    let inv: Vec<_> = x.iter().map(|s| -s).collect();
    let a = mono(&x);
    let same = compare_playback(&a, &stereo(&x, &x)).unwrap();
    assert!(same.exact());
    assert_eq!(same.downmix.signed_gain, Some(1.));
    assert_ne!(same.source.pcm_sha256, same.output.pcm_sha256);
    let p = compare_playback(&a, &mono(&inv)).unwrap();
    assert_eq!(p.downmix.signed_gain, Some(-1.));
    assert_eq!(p.erb_error, Some(0.));
    assert!((p.downmix.signal_to_error_db.unwrap() + 6.020599913).abs() < 1e-8);
    let crossed = compare_playback(&a, &stereo(&x, &inv)).unwrap();
    assert_eq!(crossed.channels[0].changed_samples, 0);
    assert_eq!(crossed.channels[1].changed_samples, 2205);
    assert_eq!(crossed.downmix.signed_gain, Some(0.));
    assert_eq!(crossed.erb_error, Some(1.));
    assert!(!crossed.exact());
}

#[test]
fn identical_downmix_can_hide_a_fault_in_both_channels() {
    let a = [4096; 1103];
    let report = compare_playback(&mono(&a), &stereo(&[0; 1103], &[8192; 1103])).unwrap();
    assert_eq!(report.downmix.changed_samples, 0);
    assert_eq!(report.channels[0].signed_gain, Some(0.));
    assert_eq!(report.channels[1].signed_gain, Some(2.));
    assert!(!report.exact());
}

#[test]
fn single_bit_at_end_and_short_loss_survive_averaging() {
    // 11025 Hz is not an integer multiple of 100. Last block has one sample.
    let mut samples = [8192; 1103];
    let x = mono(&samples);
    samples[1102] += 1;
    let report = compare_playback(&x, &mono(&samples)).unwrap();
    assert_eq!(report.downmix.changed_samples, 1);
    assert_eq!(report.downmix.first_difference, Some(1102));
    assert_eq!(report.downmix.max_error, 1. / 32768.);
    assert_eq!(report.downmix.worst_block_first, Some(1102));
    assert_eq!(report.downmix.worst_block_rms, 1. / 32768.);
    samples[441..551].fill(0);
    let gap = compare_playback(&x, &mono(&samples)).unwrap();
    assert_eq!(gap.downmix.max_error_sample, Some(441));
    assert_eq!(gap.downmix.worst_block_first, Some(441));
    assert_eq!(gap.downmix.worst_block_rms, 0.25);
    samples[665] = i16::MIN;
    let click = compare_playback(&x, &mono(&samples)).unwrap();
    assert_eq!(click.downmix.full_scale_samples, 1);
    assert_eq!(click.downmix.max_error_sample, Some(665));
}

#[test]
fn known_gain_obeys_amplitude_and_power_laws() {
    let x = mono(&[8192; 2205]);
    let p = compare_playback(&x, &mono(&[4096; 2205])).unwrap();
    assert_eq!(p.downmix.signed_gain, Some(0.5));
    assert!((p.downmix.signal_to_error_db.unwrap() - 20. * 2f64.log10()).abs() < 1e-10);
    assert!((p.erb_error.unwrap() - 0.6).abs() < 1e-12);
}

#[test]
fn duration_rate_or_sequence_cannot_be_silently_realigned() {
    let mut samples = [0; 1103];
    samples[470] = 1200;
    let x = mono(&samples);
    assert!(compare_playback(&x, &mono(&samples[1..])).is_err());
    assert!(compare_playback(&x, &mono_pcm16_wav(16000, &samples).unwrap()).is_err());
    assert!(compare_playback(&stereo(&samples, &samples), &x).is_err());
    assert!(compare_playback(&x, &x[..x.len() - 1]).is_err());
    samples.rotate_right(1);
    let p = compare_playback(&x, &mono(&samples)).unwrap();
    assert_eq!(p.downmix.first_difference, Some(470));
    assert_eq!(p.downmix.changed_samples, 2);
    assert_eq!(p.downmix.signed_gain, Some(0.));
}
