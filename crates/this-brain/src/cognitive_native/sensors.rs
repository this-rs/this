//! Sensor summaries received locally, never raw image/audio and never semantic claims.
use super::*;
pub fn inspect(v: &Value) -> Result<(Vec<String>, Value)> {
    let camera = &v["camera"];
    let mic = &v["mic"];
    let cam_active = camera["active"].as_bool().ok_or("état caméra absent")?;
    let mic_active = mic["active"].as_bool().ok_or("état micro absent")?;
    let mut parts = vec![];
    let mut evidence = json!({"scope":"mesures techniques locales, pas perception sémantique","camera_active":cam_active,"mic_active":mic_active});
    if cam_active {
        let frames = camera["frames"].as_u64().unwrap_or(0);
        let width = camera["width"].as_u64().unwrap_or(0);
        let height = camera["height"].as_u64().unwrap_or(0);
        if width > 16384 || height > 16384 || frames > 100_000_000 {
            return Err("mesures caméra hors contrat".into());
        }
        if let Some(fps) = camera["fps"].as_f64() {
            if !(0.0..=1000.0).contains(&fps) {
                return Err("fréquence vidéo hors contrat".into());
            }
        }
        if frames > 0 && width > 0 && height > 0 {
            parts.push(format!(
                "Caméra : {width} × {height}, {frames} images observées."
            ));
        } else {
            parts.push("Caméra active ; aucune image complète confirmée.".into());
        }
        evidence["camera"] =
            json!({"frames":frames,"width":width,"height":height,"fps":camera["fps"]});
    } else {
        parts.push("Caméra inactive.".into());
    }
    if mic_active {
        let windows = mic["windows"].as_u64().unwrap_or(0);
        let rate = mic["sampleRate"].as_u64().unwrap_or(0);
        let rms = mic["rmsDbfs"].as_f64();
        let peak = mic["peakDbfs"].as_f64();
        if rate > 384000
            || windows > 100_000_000
            || rms.is_some_and(|x| !(-200.0..=20.0).contains(&x))
            || peak.is_some_and(|x| !(-200.0..=20.0).contains(&x))
            || matches!((rms,peak),(Some(a),Some(b)) if a>b+0.001)
        {
            return Err("mesure micro incohérente".into());
        }
        if windows > 0 && rate > 0 {
            parts.push(format!("Micro : {rate} Hz, {windows} fenêtres mesurées."));
            if let Some(r) = rms {
                parts.push(format!(
                    "Niveau RMS : {r:.1} dBFS ; ce n’est pas un niveau physique en dB SPL."
                ));
            }
        } else {
            parts.push("Micro actif ; aucune mesure complète confirmée.".into());
        }
        evidence["mic"] =
            json!({"windows":windows,"sample_rate":rate,"rms_dbfs":rms,"peak_dbfs":peak});
    } else {
        parts.push("Micro inactif.".into());
    }
    parts.push(
        "Je n’identifie pas encore ce qui est visible ni ce qui est dit à partir de ces mesures."
            .into(),
    );
    Ok((parts, evidence))
}

/// A bounded aggregate receipt, never frame pixels, identity, or a motion claim.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct VisionObservation {
    pub background: [u32; 4],
    pub temporal: [u32; 4],
    pub tiles: u32,
    pub parts: u32,
    pub proved: u32,
    pub cut: u32,
    pub unobserved: u32,
}
impl VisionObservation {
    pub fn validate(&self) -> Result<()> {
        let total = |a: &[u32; 4]| a.iter().map(|&x| u64::from(x)).sum::<u64>();
        if total(&self.background) != 3072
            || total(&self.temporal) != 3072
            || self.parts > 4096
            || self.proved != self.parts
            || self.tiles > self.parts
            || self.unobserved > 3072
            || self.background[3] != self.unobserved
            || self.temporal[3] != self.unobserved
        {
            return Err("agrégat visuel hors contrat".into());
        }
        Ok(())
    }
}
pub fn vision(v: &Value) -> Result<VisionObservation> {
    if v["version"] != 1 || v["flags"] != 0 || v["width"] != 64 || v["height"] != 48 {
        return Err("format visuel non admis".into());
    }
    fn count(v: &Value) -> Result<u32> {
        v.as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or("compteur visuel invalide".into())
    }
    fn row(v: &Value) -> Result<[u32; 4]> {
        Ok([
            count(&v["low"])?,
            count(&v["high"])?,
            count(&v["ambiguous"])?,
            count(&v["unknown"])?,
        ])
    }
    let obs = VisionObservation {
        background: row(&v["background"])?,
        temporal: row(&v["temporal"])?,
        tiles: count(&v["tiles"])?,
        parts: count(&v["parts"])?,
        proved: count(&v["proved"])?,
        cut: count(&v["cut"])?,
        unobserved: count(&v["unobserved"])?,
    };
    obs.validate()?;
    Ok(obs)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PerceptionKind {
    Vision,
    Audio,
}
/// Single shared lexical route for a question and its retrospective topic.
pub fn perception_kind(n: &str) -> Option<PerceptionKind> {
    let visual = [
        "que vois tu",
        "tu vois quoi",
        "qu est ce que tu vois",
        "tu me vois",
        "est ce que tu me vois",
        "tu vois",
        "decris ce que tu vois",
        "que vois tu a la camera",
        "qu est ce que tu vois a la camera",
    ]
    .contains(&n);
    let hearing = [
        "tu m entends",
        "est ce que tu m entends",
        "tu entends quoi",
        "qu est ce que tu entends",
        "que puis tu entendre",
        "que entends tu",
        "qu entends tu",
        "tu entends",
        "tu m as entendu",
        "qu as tu entendu",
        "quel bruit entends tu",
        "quels bruits entends tu",
        "est ce que tu entends un bruit",
    ]
    .contains(&n);
    if visual {
        Some(PerceptionKind::Vision)
    } else if hearing {
        Some(PerceptionKind::Audio)
    } else {
        None
    }
}

/// Respond about actual current technical measurements, not inferred people,
/// objects, room, speech, or physical movement. Host voice input is a transcript
/// event, not biometric speaker identity.
pub fn query_perception(
    n: &str,
    sensor: Option<&Value>,
    vision_summary: Option<&Value>,
    audio_summary: Option<&Value>,
    input_mode: Option<&str>,
) -> Option<(Vec<String>, Value)> {
    let visual = perception_kind(n)? == PerceptionKind::Vision;
    let mut parts = vec![];
    let mut evidence = json!({"scope":"mesures techniques ou transcription fournie ; aucune reconnaissance d’identité"});
    if visual {
        let c = sensor.map(|s| &s["camera"]);
        let ok = c.is_some_and(|s| s["active"] == true && s["frames"].as_u64().unwrap_or(0) > 0);
        if let Some(c) = c.filter(|_| ok) {
            parts.push(format!(
                "Je reçois des images de {} × {} pixels.",
                c["width"], c["height"]
            ));
            evidence["camera"] =
                json!({"width":c["width"],"height":c["height"],"frames":c["frames"]});
        } else {
            parts.push("Je n’ai pas reçu d’image confirmée de ta caméra pour ce tour.".into());
        }
        if ok {
            if let Some(v) = vision_summary.and_then(|x| vision(x).ok()) {
                parts.push(format!("Sur le dernier échantillon de 64 × 48, {} points changent fortement d’une image à l’autre.",v.temporal[1]));
                evidence["vision"] = json!(v);
            }
            parts.push("Je ne sais pas encore nommer les personnes, les objets ou leurs actions à partir de ces observations.".into());
        }
    } else {
        if input_mode == Some("local_speech") {
            parts.push(
                "Oui, ta phrase vient d’une transcription vocale locale que j’ai reçue.".into(),
            );
            evidence["transcription_received"] = json!(true);
        } else if let Some(m) = sensor
            .map(|s| &s["mic"])
            .filter(|s| s["active"] == true && s["windows"].as_u64().unwrap_or(0) > 0)
        {
            parts.push(format!("Le micro me fournit un signal mesuré à {} Hz ; je n’ai pas reçu de transcription de ce son.",m["sampleRate"]));
            evidence["mic"] = json!({"sample_rate":m["sampleRate"],"windows":m["windows"]});
            if let Some(obs) = audio_summary.and_then(|v| audio(v).ok()) {
                if let Some((f, _)) = obs.strongest() {
                    parts.push(format!("La bande numérique la plus forte est centrée vers {f:.0} Hz. Je ne peux pas encore identifier le bruit ou sa cause."));
                } else {
                    parts
                        .push("La fenêtre spectrale mesurée est silencieuse numériquement.".into());
                }
                evidence["audio"] = json!(obs);
            }
        } else {
            parts.push("Je n’ai pas reçu de signal audio confirmé pour ce tour.".into());
        }
    }
    Some((parts, evidence))
}

/// Quantized aggregate from local spectral lens. Integer canonical graph values
/// avoid JSON floating-point roundtrip ambiguity. Amplitude nearest 1e-9 FS;
/// band center nearest 1 mHz. Not calibrated SPL or semantic labels.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AudioObservation {
    pub sample_rate: u32,
    pub samples: u32,
    pub rms_q1e9: u32,
    pub peak_q1e9: u32,
    pub bands_q1e9: [u32; 24],
    pub centers_millihz: [u32; 24],
    pub captured_at_ms: u64,
    pub method: String,
}
impl AudioObservation {
    pub fn validate(&self) -> Result<()> {
        if !(8000..=192000).contains(&self.sample_rate)
            || self.samples == 0
            || self.samples > 1024
            || self.method != "hann-goertzel-digital-q1e9-v1"
            || self.captured_at_ms == 0
            || self.captured_at_ms > 4_102_444_800_000
            || self.peak_q1e9 > 1_000_000_000
            || self.rms_q1e9 > self.peak_q1e9
            || self.bands_q1e9.iter().any(|&v| v > 1_000_000_000)
        {
            return Err("spectre audio hors contrat".into());
        }
        let upper = 8000.0f64.min(self.sample_rate as f64 * 0.45);
        for (i, &f) in self.centers_millihz.iter().enumerate() {
            let expected = (1000. * 80. * (upper / 80.).powf(i as f64 / 23.)).round() as u32;
            if f.abs_diff(expected) > 1 {
                return Err("centres fréquentiels incompatibles".into());
            }
        }
        Ok(())
    }
    pub fn strongest(&self) -> Option<(f64, f64)> {
        self.bands_q1e9
            .iter()
            .enumerate()
            .max_by_key(|(_, a)| *a)
            .and_then(|(i, &a)| {
                if a > 0 {
                    Some((self.centers_millihz[i] as f64 / 1000., a as f64 / 1e9))
                } else {
                    None
                }
            })
    }
}
pub fn audio(v: &Value) -> Result<AudioObservation> {
    let obs: AudioObservation = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
    obs.validate()?;
    Ok(obs)
}
