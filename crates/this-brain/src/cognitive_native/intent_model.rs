//! Optional learned encoder data. Classification is a hypothesis, never a proof
//! that the utterance means the class, and never authorizes tools.
use super::*;
use crate::language_features::{BUCKETS, features, scores, top};
#[derive(Deserialize)]
struct Meta {
    labels: Vec<String>,
    buckets: usize,
    margin_threshold: f32,
    source: String,
    license: String,
}
struct Model {
    meta: Meta,
    weights: Vec<f32>,
    digest: String,
}
thread_local! {static MODEL:RefCell<Option<Model>>=const{RefCell::new(None)};static BLOB:RefCell<Vec<u8>>=const{RefCell::new(Vec::new())};}
const MAX: usize = 8_000_000;
pub fn install(blob: &[u8]) -> Result<String> {
    if blob.len() < 4 || blob.len() > MAX {
        return Err("taille modèle invalide".into());
    }
    let n = u32::from_le_bytes(blob[..4].try_into().unwrap()) as usize;
    if n > 16_384 || n + 4 > blob.len() {
        return Err("entête invalide".into());
    }
    let meta: Meta = serde_json::from_slice(&blob[4..4 + n]).map_err(|e| e.to_string())?;
    if meta.buckets != BUCKETS
        || meta.labels.len() != 60
        || meta.labels.iter().any(|l| l.is_empty() || l.len() > 80)
        || meta.labels.iter().collect::<BTreeSet<_>>().len() != 60
        || !meta.margin_threshold.is_finite()
        || meta.margin_threshold < 0.0
        || meta.source != "MASSIVE 1.0 fr-FR train"
        || meta.license != "CC BY 4.0"
    {
        return Err("métadonnées modèle non admises".into());
    }
    let raw = &blob[4 + n..];
    if raw.len() != 4 * BUCKETS * meta.labels.len() {
        return Err("poids incomplets".into());
    }
    let weights = raw
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(f32::from_le_bytes)
        .collect::<Vec<_>>();
    if weights.iter().any(|x| !x.is_finite()) {
        return Err("poids invalides".into());
    }
    let digest = Sha256::digest(blob)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect::<String>();
    MODEL.with(|m| {
        *m.borrow_mut() = Some(Model {
            meta,
            weights,
            digest: digest.clone(),
        })
    });
    Ok(digest)
}
pub fn classify(text: &str) -> Option<Value> {
    MODEL.with(|m|{let m=m.borrow();let a=m.as_ref()?;let f=features(text);if f.is_empty(){return None}
 let mut s=vec![0.;a.meta.labels.len()];scores(&a.weights,&f,a.meta.labels.len(),&mut s);let(i,j)=top(&s);let margin=s[i]-s[j];let admitted=margin>=a.meta.margin_threshold;
 // Reuse This native choice across learned candidates, not a truth proof.
 let mut ranked=(0..s.len()).collect::<Vec<_>>();ranked.sort_by(|&u,&v|s[v].total_cmp(&s[u]).then(u.cmp(&v)));ranked.truncate(4);
 let options=ranked.iter().map(|&k|(a.meta.labels[k].as_str(),((s[k]-s[ranked[3]])*10000.).round() as i64+1)).collect::<Vec<_>>();
 let (chosen,receipt)=select_native(options).ok()?;
 if chosen!=a.meta.labels[i]{return None}
 Some(json!({"label":a.meta.labels[i],"alternative":a.meta.labels[j],"margin":margin,"threshold":a.meta.margin_threshold,"admitted":admitted,"source":a.meta.source,"digest":a.digest,"scope":"hypothèse d’intention apprise, pas compréhension générale ni autorisation d’action","selection":receipt}))
 })
}

#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn intent_model_input(len: u32) -> u32 {
    if len < 4 || len as usize > MAX {
        return 0;
    }
    BLOB.with(|b| {
        let mut b = b.borrow_mut();
        b.resize(len as usize, 0);
        b.as_mut_ptr() as usize as u32
    })
}
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn intent_model_install(len: u32) -> u32 {
    BLOB.with(|b| {
        let mut b = b.borrow_mut();
        let result = if b.len() == len as usize {
            install(&b)
        } else {
            Err("taille".into())
        };
        b.fill(0);
        b.clear();
        u32::from(result.is_ok())
    })
}
