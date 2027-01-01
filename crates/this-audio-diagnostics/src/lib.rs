//! Local speech diagnostic, not ASR/forced alignment or a voice model.
pub mod auditory;
pub mod modulation;
mod stereo;
pub use stereo::{Interaural, interaural_pcm16};

use sha2::{Digest, Sha256};
#[cfg(target_arch = "wasm32")]
use std::cell::RefCell;
use std::f64::consts::PI;
#[derive(Debug)]
struct Wav {
    wav_sha256: [u8; 32],
    pcm_sha256: [u8; 32],
    rate: usize,
    channels: usize,
    interleaved: Vec<f64>,
    mono: Vec<f64>,
}
fn u16at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}
fn u32at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}
fn parse(b: &[u8]) -> Result<Wav, &'static str> {
    if b.len() < 44
        || &b[..4] != b"RIFF"
        || &b[8..12] != b"WAVE"
        || u64::from(u32at(b, 4).ok_or("RIFF invalide")?) + 8 != b.len() as u64
    {
        return Err("WAV RIFF strict attendu");
    }
    let (mut i, mut fmt, mut data) = (12, None, None);
    while i + 8 <= b.len() {
        let n = u32at(b, i + 4).ok_or("chunk invalide")? as usize;
        let at = i + 8;
        let z = at.checked_add(n).ok_or("chunk invalide")?;
        let v = b.get(at..z).ok_or("chunk tronqué")?;
        match &b[i..i + 4] {
            b"fmt " => {
                if fmt.replace(v).is_some() {
                    return Err("fmt répété");
                }
            }
            b"data" => {
                if data.replace(v).is_some() {
                    return Err("data répété");
                }
            }
            _ => {}
        }
        i = z + (n % 2);
    }
    if i != b.len() {
        return Err("fin WAV invalide");
    }
    let f = fmt.ok_or("fmt absent")?;
    let d = data.ok_or("PCM absent")?;
    let t = u16at(f, 0).ok_or("fmt invalide")?;
    let c = u16at(f, 2).ok_or("canaux invalides")? as usize;
    let r = u32at(f, 4).ok_or("fréquence invalide")? as usize;
    let bits = u16at(f, 14).ok_or("profondeur invalide")? as usize;
    let width = bits / 8;
    if ![1, 2].contains(&c)
        || !(8000..=96000).contains(&r)
        || !((t == 1 && [16, 24, 32].contains(&bits)) || (t == 3 && bits == 32))
        || u16at(f, 12) != Some((c * width) as u16)
        || u32at(f, 8) != Some((r * c * width) as u32)
        || d.len() % (c * width) != 0
    {
        return Err("PCM mono/stéréo 16/24/32 bits ou float32, 8–96 kHz requis");
    }
    let n = d.len() / (c * width);
    if n < r / 20 || n > r * 60 {
        return Err("durée admise 50 ms à 60 s");
    }
    let mut x = Vec::with_capacity(n * c);
    for v in d.chunks_exact(width) {
        let p = match (t, bits) {
            (1, 16) => i16::from_le_bytes(v.try_into().unwrap()) as f64 / 32768.,
            (1, 24) => {
                let a = i32::from_le_bytes([0, v[0], v[1], v[2]]);
                a as f64 / 2147483648.
            }
            (1, 32) => i32::from_le_bytes(v.try_into().unwrap()) as f64 / 2147483648.,
            (3, 32) => f32::from_le_bytes(v.try_into().unwrap()) as f64,
            _ => unreachable!(),
        };
        if !p.is_finite() || p.abs() > 16. {
            return Err("PCM non fini / amplitude hors limite");
        }
        x.push(p)
    }
    let mono = x
        .chunks_exact(c)
        .map(|p| p.iter().sum::<f64>() / c as f64)
        .collect();
    Ok(Wav {
        wav_sha256: Sha256::digest(b).into(),
        pcm_sha256: Sha256::digest(d).into(),
        rate: r,
        channels: c,
        interleaved: x,
        mono,
    })
}
fn db(x: f64) -> f64 {
    20. * x.max(1e-10).log10()
}
fn powdb(x: f64) -> f64 {
    10. * x.max(1e-20).log10()
}
fn rms(x: &[f64]) -> f64 {
    (x.iter().map(|x| x * x).sum::<f64>() / x.len().max(1) as f64).sqrt()
}
fn full_scale_samples(x: &[f64]) -> usize {
    x.iter().filter(|v| v.abs() >= 0.9999).count()
}
fn peak(x: &[f64]) -> f64 {
    x.iter().copied().map(f64::abs).fold(0., f64::max)
}
#[derive(Clone, Copy)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}
impl Biquad {
    fn sample(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}
fn k_shelf(r: usize) -> Biquad {
    let q = 0.7071752369554196;
    let k = (PI * 1681.974450955533 / r as f64).tan();
    let vh = 10f64.powf(3.99984385397 / 20.);
    let vb = vh.powf(0.499666774155);
    let d = 1. + k / q + k * k;
    Biquad {
        b: [
            (vh + vb * k / q + k * k) / d,
            2. * (k * k - vh) / d,
            (vh - vb * k / q + k * k) / d,
        ],
        a: [2. * (k * k - 1.) / d, (1. - k / q + k * k) / d],
        z: [0.; 2],
    }
}
fn k_hp(r: usize) -> Biquad {
    let q = 0.5003270373238773;
    let k = (PI * 38.13547087602444 / r as f64).tan();
    let d = 1. + k / q + k * k;
    Biquad {
        b: [1., -2., 1.],
        a: [2. * (k * k - 1.) / d, (1. - k / q + k * k) / d],
        z: [0.; 2],
    }
}
fn loudness(w: &Wav) -> Option<f64> {
    let mut a = vec![k_shelf(w.rate); w.channels];
    let mut b = vec![k_hp(w.rate); w.channels];
    let mut sum = vec![0.];
    for f in w.interleaved.chunks_exact(w.channels) {
        let p = f
            .iter()
            .enumerate()
            .map(|(i, x)| b[i].sample(a[i].sample(*x)).powi(2))
            .sum::<f64>();
        sum.push(sum.last().unwrap() + p);
    }
    let win = w.rate * 4 / 10;
    let hop = w.rate / 10;
    if w.mono.len() < win {
        return None;
    }
    let z: Vec<_> = (0..=w.mono.len() - win)
        .step_by(hop)
        .map(|i| (sum[i + win] - sum[i]) / win as f64)
        .filter(|x| -0.691 + powdb(*x) >= -70.)
        .collect();
    if z.is_empty() {
        return None;
    }
    let prelim = z.iter().sum::<f64>() / z.len() as f64;
    let rel = (-0.691 + powdb(prelim) - 10.).max(-70.);
    let q: Vec<_> = z
        .into_iter()
        .filter(|x| -0.691 + powdb(*x) >= rel)
        .collect();
    if q.is_empty() {
        None
    } else {
        Some(-0.691 + powdb(q.iter().sum::<f64>() / q.len() as f64))
    }
}
/// Shared unnormalised forward transform. Both halves must have the
/// same nonzero power-of-two length. Reject before modifying either half.
pub fn forward_fft(real: &mut [f64], imag: &mut [f64]) -> Result<(), &'static str> {
    if !real.len().is_power_of_two() || real.len() != imag.len() {
        return Err("invalid FFT shape");
    }
    fft(real, imag);
    Ok(())
}
fn fft(r: &mut [f64], im: &mut [f64]) {
    let n = r.len();
    let mut j = 0;
    for i in 1..n {
        let mut b = n >> 1;
        while j & b != 0 {
            j ^= b;
            b >>= 1;
        }
        j ^= b;
        if i < j {
            r.swap(i, j);
            im.swap(i, j)
        }
    }
    let mut w = 2;
    while w <= n {
        let p = -2. * PI / w as f64;
        let (c, s) = (p.cos(), p.sin());
        for k in (0..n).step_by(w) {
            let (mut a, mut b) = (1., 0.);
            for l in 0..w / 2 {
                let i = k + l;
                let j = i + w / 2;
                let x = r[j] * a - im[j] * b;
                let y = r[j] * b + im[j] * a;
                r[j] = r[i] - x;
                im[j] = im[i] - y;
                r[i] += x;
                im[i] += y;
                let t = a * c - b * s;
                b = a * s + b * c;
                a = t
            }
        }
        w *= 2
    }
}
// Share the actual window and complex spectrum. Amplitude and band power
// require distinct normalizations, in particular at DC and Nyquist.
fn hann_fft(x: &[f64], n: usize) -> (Vec<f64>, Vec<f64>, f64, f64) {
    let mut r = vec![0.; n];
    let mut im = vec![0.; n];
    let mut sum = 0.;
    let mut sum_sq = 0.;
    for (i, &v) in x.iter().enumerate() {
        let w = 0.5 - 0.5 * (2. * PI * i as f64 / (x.len() - 1).max(1) as f64).cos();
        sum += w;
        sum_sq += w * w;
        r[i] = v * w;
    }
    fft(&mut r, &mut im);
    (r, im, sum, sum_sq)
}
/// Peak amplitudes, one-sided, using the same Hann window as the WAV
/// spectrogram. Bins are spaced at sample_rate / n. This is not a PSD.
pub fn hann_amplitudes(x: &[f64], n: usize) -> Result<Vec<f64>, &'static str> {
    if !n.is_power_of_two() || x.len() < 3 || x.len() > n || x.iter().any(|a| !a.is_finite()) {
        return Err("invalid spectrum input");
    }
    Ok(spectrum(x, n))
}
fn spectrum(x: &[f64], n: usize) -> Vec<f64> {
    let (r, im, sum, _) = hann_fft(x, n);
    (0..=n / 2)
        .map(|i| {
            let one_sided = if i == 0 || i == n / 2 { 1. } else { 2. };
            (r[i] * r[i] + im[i] * im[i]).sqrt() * one_sided / sum.max(1.)
        })
        .collect()
}
/// Assign each represented FFT bin by its actual center frequency. No repeated
/// bins or fabricated sub-bin information; the last band includes max_hz.
fn spectral_bands(rate: usize, nfft: usize, max_hz: usize, bands: usize) -> Vec<Vec<usize>> {
    let mut groups = vec![Vec::new(); bands];
    for k in 0..=nfft / 2 {
        let f_num = k as u64 * rate as u64;
        let f_den = nfft as u64 * max_hz as u64;
        if f_num > f_den {
            break;
        }
        let j = ((f_num * bands as u64) / f_den).min(bands as u64 - 1) as usize;
        groups[j].push(k);
    }
    groups
}
fn slice_center(x: &[f64], i: usize, win: usize) -> Vec<f64> {
    (0..win)
        .map(|j| {
            x.get((i as isize + j as isize - win as isize / 2) as usize)
                .copied()
                .unwrap_or(0.)
        })
        .collect()
}
fn downsample(x: &[f64], rate: usize, target: usize) -> (Vec<f64>, f64) {
    let step = (rate / target).max(1);
    (
        x.chunks(step)
            .map(|a| a.iter().sum::<f64>() / a.len() as f64)
            .collect(),
        rate as f64 / step as f64,
    )
}
fn pitch(x: &[f64], rate: usize) -> (Option<f64>, f64) {
    let (y, r) = downsample(x, rate, 8000);
    if rms(&y) < 0.00015 {
        return (None, 0.);
    }
    let m = y.iter().sum::<f64>() / y.len() as f64;
    let lo = (r / 500.).floor().max(2.) as usize;
    let hi = ((r / 65.).ceil() as usize).min(y.len() / 2);
    if hi <= lo + 2 {
        return (None, 0.);
    }
    let ac: Vec<_> = (lo..=hi)
        .map(|l| {
            let (mut a, mut b, mut c) = (0., 0., 0.);
            for i in l..y.len() {
                let u = y[i] - m;
                let v = y[i - l] - m;
                a += u * v;
                b += u * u;
                c += v * v;
            }
            a / (b * c).sqrt().max(1e-12)
        })
        .collect();
    let best = ac.iter().copied().fold(0., f64::max);
    if best < 0.7 {
        return (None, best);
    }
    let Some(i) =
        (1..ac.len() - 1).find(|&i| ac[i] >= best * 0.9 && ac[i] >= ac[i - 1] && ac[i] > ac[i + 1])
    else {
        return (None, best);
    };
    let d = (ac[i - 1] - ac[i + 1]) / (2. * (ac[i - 1] - 2. * ac[i] + ac[i + 1])).min(-1e-12);
    (Some(r / (lo as f64 + i as f64 + d.clamp(-0.5, 0.5))), ac[i])
}
fn formants(x: &[f64], rate: usize, period: f64) -> ([Option<f64>; 3], usize) {
    if period < 0.7 || rms(x) < 0.0005 {
        return ([None; 3], 0);
    }
    let (y, r) = downsample(x, rate, 11000);
    if y.len() < 100 {
        return ([None; 3], 0);
    }
    let n = (r / 1000.) as usize + 8;
    let sig: Vec<_> = y
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let p = if i > 0 { y[i - 1] } else { 0. };
            (v - 0.95 * p) * (0.5 - 0.5 * (2. * PI * i as f64 / (y.len() - 1) as f64).cos())
        })
        .collect();
    let ac: Vec<_> = (0..=n)
        .map(|j| sig[j..].iter().zip(&sig).map(|(a, b)| a * b).sum::<f64>())
        .collect();
    let mut a = vec![0.; n + 1];
    a[0] = 1.;
    let mut e = ac[0];
    if e < 1e-12 {
        return ([None; 3], 0);
    }
    for i in 1..=n {
        let k = -(ac[i] + (1..i).map(|j| a[j] * ac[i - j]).sum::<f64>()) / e;
        if !k.is_finite() || k.abs() >= 0.999 {
            return ([None; 3], 0);
        }
        let old = a.clone();
        a[i] = k;
        for j in 1..i {
            a[j] = old[j] + k * old[i - j];
        }
        e *= 1. - k * k;
    }
    let hi = (r * 0.45).min(5000.) as usize;
    let ps: Vec<_> = (150..=hi)
        .step_by(25)
        .map(|f| {
            let t = 2. * PI * f as f64 / r;
            let (re, im) = a.iter().enumerate().fold((0., 0.), |(x, y), (i, v)| {
                (x + v * (i as f64 * t).cos(), y + v * (i as f64 * t).sin())
            });
            -powdb(re * re + im * im)
        })
        .collect();
    let mut found = Vec::new();
    for i in 1..ps.len().saturating_sub(1) {
        if ps[i] > ps[i - 1] && ps[i] >= ps[i + 1] {
            let left = (0..i).rev().find(|&j| ps[j] <= ps[i] - 3.);
            let right = (i + 1..ps.len()).find(|&j| ps[j] <= ps[i] - 3.);
            if let (Some(l), Some(z)) = (left, right) {
                let bw = (z - l) * 25;
                let f = 150 + i * 25;
                if (25..=500).contains(&bw)
                    && found.last().is_none_or(|&v: &f64| f as f64 - v > 150.)
                {
                    found.push(f as f64)
                }
            }
        }
    }
    let count = found.len();
    if !(3..=5).contains(&count) || found[0] > 1200. || found[1] < 650. || found[2] < 1500. {
        return ([None; 3], count);
    }
    ([Some(found[0]), Some(found[1]), Some(found[2])], count)
}
fn num(v: f64) -> String {
    if v.is_finite() {
        format!("{v:0.5}")
    } else {
        "null".into()
    }
}
fn opt(v: Option<f64>) -> String {
    v.map_or("null".into(), num)
}
fn array(x: &[f64]) -> String {
    x.iter().map(|&v| num(v)).collect::<Vec<_>>().join(",")
}
/// Measurements are digital quantities; no calibrated acoustic pressure or ASR claims.
#[derive(Clone, Debug)]
pub struct Summary {
    pub rate: usize,
    pub channels: usize,
    pub samples: usize,
    pub duration: f64,
    pub rms_dbfs_mono: f64,
    pub sample_peak_dbfs: f64,
    pub mono_peak_dbfs: f64,
    pub integrated_lufs: Option<f64>,
    pub full_scale_samples: usize,
}
#[derive(Clone, Debug)]
pub struct Frame {
    pub seconds: f64,
    pub rms_dbfs: f64,
    pub peak_dbfs: f64,
    pub f0_hz_candidate: Option<f64>,
    pub periodicity: f64,
    pub formants_hz_candidate: [Option<f64>; 3],
    pub lpc_peak_count: usize,
}
#[derive(Clone, Debug)]
pub struct Spectrogram {
    pub window_ms: usize,
    pub hop_seconds: f64,
    pub max_hz: usize,
    pub bins: usize,
    /// Actual FFT resolution; display bands can be narrower than this.
    pub fft_bin_hz: f64,
    pub fft_size: usize,
    /// Number of native FFT centers in each display band. Zero = unobserved, not silence.
    pub band_bin_counts: Vec<usize>,
    /// Mean squared peak *amplitude* per display band, in dB. Not band power or PSD.
    pub mean_db: Vec<f64>,
    /// Peak amplitude in each observed band; -100 is a display floor, including empty bands.
    pub frames: Vec<Vec<f64>>,
}
#[derive(Clone, Debug)]
pub struct Analysis {
    binding: ClipBinding,
    summary: Summary,
    frames: Vec<Frame>,
    spectrograms: Vec<Spectrogram>,
}
#[derive(Clone, Debug)]
pub struct Delta {
    pub duration_seconds: f64,
    pub rms_dbfs_mono: f64,
    pub sample_peak_dbfs: f64,
    pub integrated_lufs: Option<f64>,
}
impl Analysis {
    pub fn binding(&self) -> ClipBinding {
        self.binding
    }
    pub fn summary(&self) -> &Summary {
        &self.summary
    }
    pub fn frames(&self) -> &[Frame] {
        &self.frames
    }
    pub fn spectrograms(&self) -> &[Spectrogram] {
        &self.spectrograms
    }
    pub fn delta(&self, other: &Self) -> Delta {
        let (a, b) = (&self.summary, &other.summary);
        Delta {
            duration_seconds: b.duration - a.duration,
            rms_dbfs_mono: b.rms_dbfs_mono - a.rms_dbfs_mono,
            sample_peak_dbfs: b.sample_peak_dbfs - a.sample_peak_dbfs,
            integrated_lufs: a.integrated_lufs.zip(b.integrated_lufs).map(|(a, b)| b - a),
        }
    }
    pub fn json(&self) -> String {
        let s = &self.summary;
        let frm = self
            .frames
            .iter()
            .map(|f| {
                format!(
                    "[{},{},{},{},{},{},{},{},{}]",
                    num(f.seconds),
                    num(f.rms_dbfs),
                    num(f.peak_dbfs),
                    opt(f.f0_hz_candidate),
                    num(f.periodicity),
                    opt(f.formants_hz_candidate[0]),
                    opt(f.formants_hz_candidate[1]),
                    opt(f.formants_hz_candidate[2]),
                    f.lpc_peak_count
                )
            })
            .collect::<Vec<_>>();
        let specs=self.spectrograms.iter().map(|q|{let frames=q.frames.iter().map(|v|format!("[{}]",array(v))).collect::<Vec<_>>();format!("{{\"windowMs\":{},\"hopSeconds\":{},\"maxHz\":{},\"bins\":{},\"fftBinHz\":{},\"fftSize\":{},\"bandBinCounts\":[{}],\"bandSemantics\":\"peak_amplitude_not_psd_or_band_power\",\"meanDb\":[{}],\"frames\":[{}]}}",q.window_ms,num(q.hop_seconds),q.max_hz,q.bins,num(q.fft_bin_hz),q.fft_size,q.band_bin_counts.iter().map(usize::to_string).collect::<Vec<_>>().join(","),array(&q.mean_db),frames.join(","))}).collect::<Vec<_>>();
        format!(
            "{{\"schema\":\"this.speech-diagnostic/2\",\"wavSha256\":\"{}\",\"pcmSha256\":\"{}\",\"rate\":{},\"channels\":{},\"samples\":{},\"duration\":{},\"rmsDbfsMono\":{},\"samplePeakDbfs\":{},\"monoPeakDbfs\":{},\"integratedLufs\":{},\"fullScaleSamples\":{},\"frameColumns\":[\"seconds\",\"rmsDbfs\",\"peakDbfs\",\"f0HzCandidate\",\"periodicity\",\"f1HzCandidate\",\"f2HzCandidate\",\"f3HzCandidate\",\"lpcPeakCount\"],\"frames\":[{}],\"spectrograms\":[{}]}}",
            hex(&self.binding.wav_sha256),
            hex(&self.binding.pcm_sha256),
            s.rate,
            s.channels,
            s.samples,
            num(s.duration),
            num(s.rms_dbfs_mono),
            num(s.sample_peak_dbfs),
            num(s.mono_peak_dbfs),
            opt(s.integrated_lufs),
            s.full_scale_samples,
            frm.join(","),
            specs.join(",")
        )
    }
}
pub fn analyze_wav(b: &[u8]) -> Result<Analysis, &'static str> {
    Ok(analyze(&parse(b)?))
}
impl Wav {
    fn binding(&self) -> ClipBinding {
        ClipBinding {
            wav_sha256: self.wav_sha256,
            pcm_sha256: self.pcm_sha256,
            rate: self.rate as u32,
            samples: self.mono.len() as u32,
        }
    }
}
fn hex(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn analyze(w: &Wav) -> Analysis {
    let r = w.rate;
    let n = w.mono.len();
    let mut frm = Vec::new();
    let hop = (r / 50).max(1);
    let win = (r * 40 / 1000).max(100);
    for i in (0..n).step_by(hop) {
        let s = slice_center(&w.mono, i, win);
        let (f, p) = pitch(&s, r);
        let (form, pc) = formants(&s, r, p);
        frm.push(Frame {
            seconds: i as f64 / r as f64,
            rms_dbfs: db(rms(&s)),
            peak_dbfs: db(peak(&s)),
            f0_hz_candidate: f,
            periodicity: p,
            formants_hz_candidate: form,
            lpc_peak_count: pc,
        });
    }
    let mut specs = Vec::new();
    for ms in [8, 32, 128] {
        let width = (r * ms / 1000).max(16);
        let step = (width / 4).max(r / 50);
        let nfft = width.next_power_of_two();
        let max_hz = (r / 2).min(12000);
        let bins = 160;
        let groups = spectral_bands(r, nfft, max_hz, bins);
        let mut frames = Vec::new();
        let mut avg = vec![0.; bins];
        let mut count = 0;
        for i in (0..n).step_by(step) {
            let sig = slice_center(&w.mono, i, width);
            let s = spectrum(&sig, nfft);
            let v: Vec<_> = (0..bins)
                .map(|j| {
                    let x = groups[j].iter().map(|&k| s[k]).fold(0., f64::max);
                    avg[j] += x * x;
                    db(x).clamp(-100., 20.)
                })
                .collect();
            frames.push(v);
            count += 1;
        }
        let avg = avg
            .into_iter()
            .map(|x| powdb(x / count as f64))
            .collect::<Vec<_>>();
        specs.push(Spectrogram {
            window_ms: ms,
            hop_seconds: step as f64 / r as f64,
            max_hz,
            bins,
            fft_bin_hz: r as f64 / nfft as f64,
            fft_size: nfft,
            band_bin_counts: groups.iter().map(Vec::len).collect(),
            mean_db: avg,
            frames,
        });
    }
    let summary = Summary {
        rate: r,
        channels: w.channels,
        samples: n,
        duration: n as f64 / r as f64,
        rms_dbfs_mono: db(rms(&w.mono)),
        sample_peak_dbfs: db(peak(&w.interleaved)),
        mono_peak_dbfs: db(peak(&w.mono)),
        integrated_lufs: loudness(w),
        full_scale_samples: full_scale_samples(&w.interleaved),
    };
    Analysis {
        binding: w.binding(),
        summary,
        frames: frm,
        spectrograms: specs,
    }
}

#[cfg(target_arch = "wasm32")]
thread_local! {static INPUT:RefCell<Vec<u8>>=const{RefCell::new(Vec::new())};static OUTPUT:RefCell<Vec<u8>>=const{RefCell::new(Vec::new())};}
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn analyzer_input(n: u32) -> *mut u8 {
    INPUT.with(|v| {
        let mut v = v.borrow_mut();
        if n < 44 || n > 48_000_000 {
            return std::ptr::null_mut();
        }
        v.resize(n as usize, 0);
        v.as_mut_ptr()
    })
}
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn analyzer_run(n: u32) -> *const u8 {
    run_report(n, |w| analyze(&w).json())
}
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn analyzer_run_auditory(n: u32) -> *const u8 {
    run_report(n, |w| auditory::Auditory::new(w).json())
}
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn analyzer_run_phonation(n: u32) -> *const u8 {
    run_bytes(n, |b| auditory::phonation::measure_wav(b).map(|p| p.json()))
}
/// Concatenate the two WAV files in analyzer_input(n). Pass the total
/// byte count and the byte count of the complete first file.
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn analyzer_run_playback(n: u32, split: u32) -> *const u8 {
    run_bytes(n, |input| {
        let (source, output) = input
            .split_at_checked(split as usize)
            .ok_or("invalid playback split")?;
        auditory::playback::compare_playback(source, output).map(|p| p.json())
    })
}
#[cfg(target_arch = "wasm32")]
fn run_report(n: u32, report: fn(Wav) -> String) -> *const u8 {
    run_bytes(n, |input| parse(input).map(report))
}
#[cfg(target_arch = "wasm32")]
fn run_bytes(n: u32, report: impl FnOnce(&[u8]) -> Result<String, &'static str>) -> *const u8 {
    INPUT.with(|v| {
        let v = v.borrow();
        let result = if v.len() != n as usize {
            Err("entrée incohérente")
        } else {
            report(&v)
        };
        let s = match result {
            Ok(s) => s,
            Err(e) => format!("{{\"error\":\"{e}\"}}"),
        };
        OUTPUT.with(|o| {
            let mut o = o.borrow_mut();
            *o = s.into_bytes();
            o.as_ptr()
        })
    })
}
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn analyzer_output_len() -> u32 {
    OUTPUT.with(|o| o.borrow().len() as u32)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pitch_tone() {
        let x: Vec<_> = (0..1920)
            .map(|i| 0.1 * (2. * PI * 220. * i as f64 / 48000.).sin())
            .collect();
        let (p, c) = pitch(&x, 48000);
        assert!((p.unwrap() - 220.).abs() < 1. && c > 0.98);
    }
    #[test]
    fn fft_tone() {
        let x: Vec<_> = (0..1024)
            .map(|i| 0.5 * (2. * PI * 32. * i as f64 / 1024.).sin())
            .collect();
        let y = spectrum(&x, 1024);
        assert!((y[32] - 0.5).abs() < 0.001);
    }
    #[test]
    fn invalid_wav() {
        assert!(parse(&[0; 44]).is_err());
    }
    #[test]
    fn silence() {
        let w = Wav {
            wav_sha256: [1; 32],
            pcm_sha256: [2; 32],
            rate: 48000,
            channels: 1,
            interleaved: vec![0.; 48000],
            mono: vec![0.; 48000],
        };
        assert!(loudness(&w).is_none());
        assert_eq!(pitch(&w.mono[..1920], 48000).0, None);
    }
    #[test]
    fn k_loudness_tone() {
        let x: Vec<_> = (0..48000)
            .map(|i| 0.1 * (2. * PI * 1000. * i as f64 / 48000.).sin())
            .collect();
        let w = Wav {
            wav_sha256: [1; 32],
            pcm_sha256: [2; 32],
            rate: 48000,
            channels: 1,
            interleaved: x.clone(),
            mono: x,
        };
        assert!((loudness(&w).unwrap() + 23.0).abs() < 0.2);
    }
}

#[cfg(test)]
mod contract_tests {
    use super::*;
    fn wav(freq: f64) -> Vec<u8> {
        let rate = 44100u32;
        let n = 4410u32;
        let mut b = Vec::new();
        b.extend(b"RIFF");
        b.extend((36 + 2 * n).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(rate.to_le_bytes());
        b.extend((2 * rate).to_le_bytes());
        b.extend(2u16.to_le_bytes());
        b.extend(16u16.to_le_bytes());
        b.extend(b"data");
        b.extend((2 * n).to_le_bytes());
        for i in 0..n {
            b.extend(
                ((2000. * (2. * PI * freq * i as f64 / rate as f64).sin()) as i16).to_le_bytes(),
            );
        }
        b
    }
    #[test]
    fn exact_identity_and_provisional_alignment() {
        let a = analyze_wav(&wav(220.)).unwrap();
        let b = analyze_wav(&wav(330.)).unwrap();
        assert_ne!(a.binding(), b.binding());
        assert_eq!(a.binding().samples, b.binding().samples);
        let span = PhoneSpan {
            first: 0,
            end: a.binding().samples,
            phone: "a".into(),
            concurrent_glide: None,
        };
        let good = BoundPartition::new(
            &a,
            a.binding(),
            vec![span.clone()],
            LabelProvenance::ProviderCallback,
        )
        .unwrap();
        assert!(
            BoundPartition::new(
                &b,
                a.binding(),
                vec![span.clone()],
                LabelProvenance::CallerBoundUnverified
            )
            .is_err()
        );
        let other = BoundPartition::new(
            &b,
            b.binding(),
            vec![span.clone()],
            LabelProvenance::HumanReferenceUnverified,
        )
        .unwrap();
        assert!(compare_partitions(&b, &b, &good, &other).is_err());
        let pair = compare_partitions(&a, &b, &good, &other).unwrap();
        assert_eq!(pair.pairs.len(), 1);
        assert!(!pair.accepted_for_calibration);
        assert!(hypotheses(&a, &b).iter().all(|h| !h.admitted_as_cause));
        let mut bad = span;
        bad.first = 1;
        assert!(
            BoundPartition::new(
                &a,
                a.binding(),
                vec![bad],
                LabelProvenance::CallerBoundUnverified
            )
            .is_err()
        );
    }
    #[test]
    fn high_frequency_axis_128ms() {
        let a = analyze_wav(&wav(8000.)).unwrap();
        let q = &a.spectrograms()[2];
        let mut k = 0;
        for i in 1..q.bins {
            if q.mean_db[i] > q.mean_db[k] {
                k = i;
            }
        }
        let hz = k * q.max_hz / q.bins;
        assert!((7800..=8200).contains(&hz), "bin={k} hz={hz}");
    }
    #[test]
    fn hostile_riff_length() {
        let mut b = wav(220.);
        b[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(analyze_wav(&b).is_err());
    }
}

/// SHA-256 binding calculated from the exact complete WAV and raw PCM chunk.
/// This identifies bytes, not the truth of an externally supplied phone label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipBinding {
    pub wav_sha256: [u8; 32],
    pub pcm_sha256: [u8; 32],
    pub rate: u32,
    pub samples: u32,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhoneSpan {
    pub first: u32,
    pub end: u32,
    pub phone: String,
    pub concurrent_glide: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelProvenance {
    CallerBoundUnverified,
    ProviderCallback,
    HumanReferenceUnverified,
}
#[derive(Clone, Debug)]
pub struct BoundPartition {
    binding: ClipBinding,
    spans: Vec<PhoneSpan>,
    provenance: LabelProvenance,
}
impl BoundPartition {
    pub fn new(
        analysis: &Analysis,
        claimed_pcm: ClipBinding,
        spans: Vec<PhoneSpan>,
        provenance: LabelProvenance,
    ) -> Result<Self, &'static str> {
        let verified_pcm = analysis.binding();
        if verified_pcm != claimed_pcm
            || verified_pcm.pcm_sha256 == [0; 32]
            || verified_pcm.rate as usize != analysis.summary.rate
            || verified_pcm.samples as usize != analysis.summary.samples
        {
            return Err("PCM binding mismatch");
        }
        if spans.is_empty() || spans.len() > 8192 {
            return Err("span count");
        }
        let mut cursor = 0;
        for s in &spans {
            if s.first != cursor
                || s.end <= s.first
                || s.end > verified_pcm.samples
                || s.phone.trim().is_empty()
                || s.phone.chars().count() > 32
                || s.concurrent_glide
                    .as_ref()
                    .is_some_and(|x| x.trim().is_empty() || x.chars().count() > 32)
            {
                return Err("invalid partition");
            }
            cursor = s.end;
        }
        if cursor != verified_pcm.samples {
            return Err("incomplete partition");
        }
        Ok(Self {
            binding: verified_pcm,
            spans,
            provenance,
        })
    }
    pub fn binding(&self) -> ClipBinding {
        self.binding
    }
    pub fn spans(&self) -> &[PhoneSpan] {
        &self.spans
    }
    /// Evaluate a single bound schedule without inventing a comparison clip.
    pub fn estimates(&self, analysis: &Analysis) -> Result<Vec<SegmentEstimate>, &'static str> {
        if self.binding() != analysis.binding() {
            return Err("PCM binding mismatch");
        }
        Ok(self
            .spans
            .iter()
            .map(|s| segment_estimate(analysis, s))
            .collect())
    }

    pub fn provenance(&self) -> LabelProvenance {
        self.provenance
    }
}
#[derive(Clone, Debug)]
pub struct SegmentEstimate {
    pub first: u32,
    pub end: u32,
    pub rms_dbfs: Option<f64>,
    pub f0_hz_candidate: Option<f64>,
    pub formants_hz_candidate: [Option<f64>; 3],
    pub periodic_fraction: Option<f64>,
    /// Mean squared display-band peak-amplitude proxy (3–9.5 kHz).
    /// Not integrated spectral energy, power, PSD, or calibrated SPL.
    pub high_band_db: Option<f64>,
    pub onset_energy_delta_db: Option<f64>,
    pub usable_frames: usize,
    pub flags: Vec<&'static str>,
}
fn median(mut x: Vec<f64>) -> Option<f64> {
    x.retain(|v| v.is_finite());
    x.sort_by(f64::total_cmp);
    if x.is_empty() {
        None
    } else {
        let i = x.len() / 2;
        Some(if x.len() % 2 == 0 {
            (x[i - 1] + x[i]) / 2.
        } else {
            x[i]
        })
    }
}
fn segment_estimate(a: &Analysis, s: &PhoneSpan) -> SegmentEstimate {
    let rate = a.summary.rate as f64;
    let start = s.first as f64 / rate;
    let end = s.end as f64 / rate;
    let frames: Vec<_> = a
        .frames
        .iter()
        .filter(|f| f.seconds >= start + 0.02 && f.seconds < end - 0.02)
        .collect();
    let p = if frames.is_empty() {
        None
    } else {
        Some(
            frames
                .iter()
                .filter(|f| f.f0_hz_candidate.is_some())
                .count() as f64
                / frames.len() as f64,
        )
    };
    let mut flags = Vec::new();
    if end - start < 0.045 {
        flags.push("interval too short for 40 ms frame");
    }
    if end - start > 0.3 {
        flags.push("atypical label duration; verify boundary");
    }
    if ["p", "t", "k"].contains(&s.phone.as_str()) && p.is_some_and(|p| p > 0.6) {
        flags.push("periodic unvoiced plosive label; verify boundary");
    }
    if s.concurrent_glide.is_some() {
        flags.push("simultaneous compound; no sub-boundary asserted");
    }
    let high = a.spectrograms.get(1).and_then(|q| {
        if q.max_hz < 9500 {
            return None;
        }
        let lo = (3000 * q.bins).div_ceil(q.max_hz);
        let hi = (9500 * q.bins / q.max_hz).min(q.bins);
        if hi <= lo {
            return None;
        }
        let occupied = (lo..hi)
            .filter(|&j| q.band_bin_counts[j] != 0)
            .collect::<Vec<_>>();
        if occupied.is_empty() {
            return None;
        }
        let energies: Vec<_> = q
            .frames
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                *i as f64 * q.hop_seconds >= start + 0.02
                    && (*i as f64) * q.hop_seconds < end - 0.02
            })
            .map(|(_, v)| {
                occupied
                    .iter()
                    .map(|&j| 10f64.powf(v[j] / 10.))
                    .sum::<f64>()
                    / occupied.len() as f64
            })
            .collect();
        if energies.is_empty() {
            None
        } else {
            Some(powdb(energies.iter().sum::<f64>() / energies.len() as f64))
        }
    });
    let lead = median(
        a.frames
            .iter()
            .filter(|f| f.seconds >= start - 0.04 && f.seconds < start)
            .map(|f| f.rms_dbfs)
            .collect(),
    );
    let after = median(
        a.frames
            .iter()
            .filter(|f| f.seconds >= start && f.seconds < start + 0.04)
            .map(|f| f.rms_dbfs)
            .collect(),
    );
    SegmentEstimate {
        first: s.first,
        end: s.end,
        rms_dbfs: median(frames.iter().map(|f| f.rms_dbfs).collect()),
        f0_hz_candidate: median(frames.iter().filter_map(|f| f.f0_hz_candidate).collect()),
        formants_hz_candidate: std::array::from_fn(|i| {
            median(
                frames
                    .iter()
                    .filter_map(|f| f.formants_hz_candidate[i])
                    .collect(),
            )
        }),
        periodic_fraction: p,
        high_band_db: high,
        onset_energy_delta_db: lead.zip(after).map(|(l, r)| r - l),
        usable_frames: frames.len(),
        flags,
    }
}
#[derive(Clone, Debug)]
pub struct CandidatePair {
    /// Index among non-silence spans (legacy behavior).
    pub index_a: usize,
    /// Index among non-silence spans (legacy behavior).
    pub index_b: usize,
    /// Index into the exact original admitted partition, including silence.
    pub span_index_a: usize,
    /// Index into the exact original admitted partition, including silence.
    pub span_index_b: usize,
    pub a: SegmentEstimate,
    pub b: SegmentEstimate,
}
#[derive(Clone, Debug)]
pub struct ProvisionalAlignment {
    pub a: ClipBinding,
    pub b: ClipBinding,
    pub provenance_a: LabelProvenance,
    pub provenance_b: LabelProvenance,
    pub pairs: Vec<CandidatePair>,
    pub count_a: usize,
    pub count_b: usize,
    pub accepted_for_calibration: bool,
}
/// Candidate LCS symbol alignment, never forced alignment or a calibration certificate.
pub fn compare_partitions(
    a: &Analysis,
    b: &Analysis,
    la: &BoundPartition,
    lb: &BoundPartition,
) -> Result<ProvisionalAlignment, &'static str> {
    if a.binding() != la.binding || b.binding() != lb.binding {
        return Err("analysis content or clock mismatch");
    }
    let aa: Vec<_> = la
        .spans
        .iter()
        .enumerate()
        .filter(|(_, s)| s.phone != "sil")
        .collect();
    let bb: Vec<_> = lb
        .spans
        .iter()
        .enumerate()
        .filter(|(_, s)| s.phone != "sil")
        .collect();
    let (m, n) = (aa.len(), bb.len());
    if m * n > 400000 {
        return Err("alignment budget");
    }
    let eq = |a: &PhoneSpan, b: &PhoneSpan| {
        a.phone == b.phone && a.concurrent_glide == b.concurrent_glide
    };
    let mut d = vec![vec![0u16; n + 1]; m + 1];
    for i in 1..=m {
        for j in 1..=n {
            d[i][j] = if eq(aa[i - 1].1, bb[j - 1].1) {
                1 + d[i - 1][j - 1]
            } else {
                d[i - 1][j].max(d[i][j - 1])
            }
        }
    }
    let (mut i, mut j) = (m, n);
    let mut pairs = Vec::new();
    while i > 0 && j > 0 {
        if eq(aa[i - 1].1, bb[j - 1].1) {
            pairs.push(CandidatePair {
                index_a: i - 1,
                index_b: j - 1,
                span_index_a: aa[i - 1].0,
                span_index_b: bb[j - 1].0,
                a: segment_estimate(a, aa[i - 1].1),
                b: segment_estimate(b, bb[j - 1].1),
            });
            i -= 1;
            j -= 1;
        } else if d[i - 1][j] >= d[i][j - 1] {
            i -= 1
        } else {
            j -= 1
        }
    }
    pairs.reverse();
    Ok(ProvisionalAlignment {
        a: la.binding,
        b: lb.binding,
        provenance_a: la.provenance,
        provenance_b: lb.provenance,
        pairs,
        count_a: m,
        count_b: n,
        accepted_for_calibration: false,
    })
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HypothesisKind {
    DigitalLevel,
    Periodicity,
    Pitch,
    SourceTractOrTiming,
}
#[derive(Clone, Debug)]
pub struct DiscriminatingExperiment {
    pub kind: HypothesisKind,
    pub observation: &'static str,
    pub competing_causes: &'static str,
    pub test: &'static str,
    pub admitted_as_cause: bool,
}
/// Safe descriptive hypotheses from independently measured differences; never
/// changes voice parameters, trains a model, or grants authority.
pub fn hypotheses(a: &Analysis, b: &Analysis) -> Vec<DiscriminatingExperiment> {
    let d = a.delta(b);
    let mut h = Vec::new();
    if d.integrated_lufs.is_some_and(|x| x.abs() > 1.) {
        h.push(DiscriminatingExperiment{kind:HypothesisKind::DigitalLevel,observation:"digital loudness differs",competing_causes:"source level, dynamic envelope, radiation, recording gain",test:"listen raw then attenuate only the louder sample; compare peak and phonetic class energy",admitted_as_cause:false});
    }
    let v = |x: &Analysis| {
        x.frames
            .iter()
            .filter(|f| f.f0_hz_candidate.is_some())
            .count() as f64
            / x.frames.len().max(1) as f64
    };
    if (v(a) - v(b)).abs() > 0.05 {
        h.push(DiscriminatingExperiment {
            kind: HypothesisKind::Periodicity,
            observation: "periodic fraction differs",
            competing_causes: "voicing, breath, noise, ambiguous pitch tracking",
            test: "inspect same verified phonetic intervals at 32 and 128 ms",
            admitted_as_cause: false,
        });
    }
    let f0 = |x: &Analysis| median(x.frames.iter().filter_map(|f| f.f0_hz_candidate).collect());
    if f0(a).zip(f0(b)).is_some_and(|(x, y)| (x - y).abs() > 15.) {
        h.push(DiscriminatingExperiment {
            kind: HypothesisKind::Pitch,
            observation: "median F0 candidate differs",
            competing_causes: "glottal tension, prosody, octave ambiguity",
            test: "compare reliable vowel nuclei and preserve speaker identity",
            admitted_as_cause: false,
        });
    }
    h.push(DiscriminatingExperiment {
        kind: HypothesisKind::SourceTractOrTiming,
        observation: "spectra are diagnostic observations",
        competing_causes: "source, tract, microphone, articulation, timing",
        test: "same verified phoneme across contexts and independent heldout sentences",
        admitted_as_cause: false,
    });
    h
}
/// Lossless mono wrapper for an in-memory receiver trial. Length bounds
/// match the decoder. No resampling, gain adjustment or metadata.
pub fn mono_pcm16_wav(rate: u32, pcm: &[i16]) -> Result<Vec<u8>, &'static str> {
    encode_pcm16(rate, 1, pcm)
}

/// Lossless stereo wrapper. Each frame is [left, right] at one sample time.
pub fn stereo_pcm16_wav(rate: u32, pcm: &[[i16; 2]]) -> Result<Vec<u8>, &'static str> {
    encode_pcm16(rate, 2, pcm.as_flattened())
}

fn check_pcm_clock(rate: u32, frames: usize) -> Result<(), &'static str> {
    if !(8000..=96000).contains(&rate)
        || !(rate as usize / 20..=rate as usize * 60).contains(&frames)
    {
        return Err("unsupported PCM rate or duration");
    }
    Ok(())
}

fn encode_pcm16(rate: u32, channels: u16, pcm: &[i16]) -> Result<Vec<u8>, &'static str> {
    check_pcm_clock(rate, pcm.len() / usize::from(channels))?;
    let align = 2 * channels;
    let bytes = 2 * pcm.len() as u32;
    let mut b = Vec::with_capacity(44 + bytes as usize);
    b.extend(b"RIFF");
    b.extend((36 + bytes).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(channels.to_le_bytes());
    b.extend(rate.to_le_bytes());
    b.extend((u32::from(align) * rate).to_le_bytes());
    b.extend(align.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(bytes.to_le_bytes());
    for sample in pcm {
        b.extend(sample.to_le_bytes());
    }
    Ok(b)
}
#[cfg(test)]
mod review_regressions {
    use super::*;
    pub(super) fn tone_wav(rate: u32, n: u32, values: impl Fn(u32) -> i16) -> Vec<u8> {
        mono_pcm16_wav(rate, &(0..n).map(values).collect::<Vec<_>>()).unwrap()
    }
    #[test]
    fn public_spectrum_and_lossless_receiver_input() {
        let mut a = [1., 2., 3.];
        assert!(forward_fft(&mut a, &mut [0.; 3]).is_err());
        assert_eq!(a, [1., 2., 3.]);
        assert!(forward_fft(&mut [0.; 4], &mut a).is_err());
        assert!(hann_amplitudes(&[0., f64::NAN, 0.], 4).is_err());
        assert!(hann_amplitudes(&[0.; 5], 4).is_err());
        let x = [0.25; 32];
        assert_eq!(hann_amplitudes(&x, 64).unwrap(), spectrum(&x, 64));
        assert!(mono_pcm16_wav(8000, &[0; 399]).is_err());
        let pcm: Vec<_> = (0..400)
            .map(|i| if i % 2 == 0 { i16::MIN } else { i16::MAX })
            .collect();
        let b = mono_pcm16_wav(8000, &pcm).unwrap();
        assert_eq!(
            &b[44..],
            pcm.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>()
        );
        assert_eq!(auditory::hear_wav(&b).unwrap().binding().samples, 400);
    }
    #[test]
    fn one_sided_endpoint_amplitudes() {
        let n = 64;
        let dc = spectrum(&vec![0.25; n], n);
        let ny = spectrum(
            &(0..n)
                .map(|i| if i % 2 == 0 { 0.25 } else { -0.25 })
                .collect::<Vec<_>>(),
            n,
        );
        println!("endpoint DC={} Nyquist={} expected=0.25", dc[0], ny[n / 2]);
        assert!((dc[0] - 0.25).abs() < 1e-12 && (ny[n / 2] - 0.25).abs() < 1e-12);
    }
    #[test]
    fn original_span_indices_with_silence() {
        let a = analyze_wav(&tone_wav(8000, 800, |_| 0)).unwrap();
        let spans = vec![
            PhoneSpan {
                first: 0,
                end: 200,
                phone: "sil".into(),
                concurrent_glide: None,
            },
            PhoneSpan {
                first: 200,
                end: 600,
                phone: "a".into(),
                concurrent_glide: None,
            },
            PhoneSpan {
                first: 600,
                end: 800,
                phone: "sil".into(),
                concurrent_glide: None,
            },
        ];
        let part = BoundPartition::new(
            &a,
            a.binding(),
            spans,
            LabelProvenance::CallerBoundUnverified,
        )
        .unwrap();
        let m = compare_partitions(&a, &a, &part, &part).unwrap();
        println!(
            "legacy non-silence indexes expected 0, pair indexes {},{}",
            m.pairs[0].index_a, m.pairs[0].index_b
        );
        assert_eq!((m.pairs[0].index_a, m.pairs[0].index_b), (0, 0));
        assert_eq!((m.pairs[0].span_index_a, m.pairs[0].span_index_b), (1, 1));
    }
}
#[cfg(test)]
mod band_tests {
    use super::*;
    #[test]
    fn exact_frequency_centers_no_fabricated_bands_and_nyquist_included() {
        for rate in [8000, 11025, 44100, 48000, 96000] {
            for ms in [8, 32, 128] {
                let nfft = (rate * ms / 1000).max(16usize).next_power_of_two();
                let max_hz = (rate / 2).min(12000);
                let groups = spectral_bands(rate, nfft, max_hz, 160);
                let actual = groups.iter().flatten().copied().collect::<Vec<_>>();
                let expected = (0..=nfft / 2)
                    .filter(|&k| k as u64 * rate as u64 <= nfft as u64 * max_hz as u64)
                    .collect::<Vec<_>>();
                assert_eq!(actual, expected);
                for (j, group) in groups.iter().enumerate() {
                    for &k in group {
                        let f = k as f64 * rate as f64 / nfft as f64;
                        let lo = j as f64 * max_hz as f64 / 160.;
                        let hi = (j + 1) as f64 * max_hz as f64 / 160.;
                        assert!(f >= lo && (f < hi || (j == 159 && f == hi)));
                    }
                }
            }
        }
        let g = spectral_bands(8000, 64, 4000, 160);
        assert_eq!(g[0], vec![0]);
        assert!(g[1..5].iter().all(Vec::is_empty));
        assert_eq!(g[5], vec![1]);
        assert_eq!(g[159], vec![32]);
        assert_eq!(g.iter().filter(|v| !v.is_empty()).count(), 33);
    }
}
