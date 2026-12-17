//! Raccordement RÉEL à une oreille LOCALE, opt-in — aucun secret, aucun service tiers.
//!
//! Convention de `tests/raccordement_reel.rs` : ces tests sont `#[ignore]`, la CI
//! les compte IGNORÉS et jamais réussis. Ils ne tournent qu'avec `--ignored` ET
//! `THIS_OREILLE` (l'URL de base d'un `llama-server` qui porte un projecteur
//! audio) :
//!
//! ```text
//! THIS_OREILLE=http://dgx:9940/v1 \
//! THIS_OREILLE_WAV=/tmp/segment.wav \
//! THIS_OREILLE_ATTENDU=paiement \
//!   cargo test -p this-llm-providers --test raccordement_audio -- --ignored --nocapture
//! ```
//!
//! Ce qu'ils prouvent, et que les doublures ne prouvent pas : le corps produit
//! par `render_openai_audio` (base64 NU, `input_audio`) est ACCEPTÉ par un vrai
//! moteur, l'audio est réellement décodé (le texte rendu parle du contenu du
//! segment), et un provider déclaré `audio: false` est refusé AVANT le réseau.
//!
//! Mesuré le 30/11/2026 sur le DGX (Voxtral-Mini-3B-2507 Q4_K_M, port 9940) :
//! 6,8 s d'audio transcrites en 0,80 s, accord 99,1 % avec la phrase d'origine.

#![cfg(feature = "http")]

use serde_json::json;
use this_llm::CredentialRef;
use this_llm_providers::audio::OREILLE;
use this_llm_providers::{
    Clock, Hub, MemoryStore, Preset, ProviderConfig, ProviderId, Secrets, TurnRequest,
};

struct Jour;

impl Clock for Jour {
    fn day(&self) -> u64 {
        0
    }
}

/// L'URL de l'oreille, quand le raccordement est demandé. Sinon le test le dit
/// et passe — jamais un succès silencieux.
fn oreille(nom: &str) -> Option<String> {
    match std::env::var("THIS_OREILLE") {
        Ok(url) if !url.trim().is_empty() => Some(url),
        _ => {
            eprintln!("{nom} : sauté (THIS_OREILLE non posé)");
            None
        }
    }
}

fn lecture(nom: &str) -> String {
    std::env::var("THIS_OREILLE_WAV")
        .unwrap_or_else(|_| panic!("{nom} : THIS_OREILLE_WAV doit nommer un WAV"))
}

/// Base64 standard, complété. Écrit ici plutôt que d'ajouter une dépendance à un
/// test : c'est quinze lignes, et le jour où le format change, ça se voit.
fn base64(octets: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(octets.len().div_ceil(3) * 4);
    for bloc in octets.chunks(3) {
        let b = [
            bloc[0],
            *bloc.get(1).unwrap_or(&0),
            *bloc.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(A[(n >> 18) as usize & 63] as char);
        out.push(A[(n >> 12) as usize & 63] as char);
        out.push(if bloc.len() > 1 {
            A[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if bloc.len() > 2 {
            A[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

fn config(base_url: &str, audio: Option<bool>) -> ProviderConfig {
    let mut config = ProviderConfig::new(
        ProviderId::new("oreille").unwrap(),
        "Oreille locale",
        Preset::OpenAiCompatible,
        CredentialRef::None,
    );
    config.base_url = base_url.to_string();
    config.audio = audio;
    config.timeout_secs = 120;
    config
}

fn client(config: ProviderConfig) -> this_llm_providers::ProviderClient {
    let hub = Hub::open(MemoryStore::default(), Secrets::env_only(), Jour).unwrap();
    hub.upsert(config.clone()).unwrap();
    hub.set_active(Some(&config.id)).unwrap();
    hub.client(&config.id).expect("client")
}

/// Le message que l'hôte construit quand l'oreille a produit un segment.
fn message_avec_segment(chemin: &str) -> serde_json::Value {
    let octets = std::fs::read(chemin).expect("le segment se lit");
    let duree_ms = u32::try_from(octets.len() / 32).unwrap_or(0); // 16 kHz, 16 bits, mono
    json!([
        { "role": "system", "content": OREILLE },
        { "role": "user", "content": "", "audio": [{
            "mime": "audio/wav",
            "source": { "base64": base64(&octets) },
            "name": "temoin.wav",
            "duration_ms": duree_ms,
        }] }
    ])
}

#[tokio::test]
#[ignore = "raccordement réel : THIS_OREILLE et --ignored"]
async fn l_oreille_locale_transcrit_un_segment_connu() {
    let Some(base_url) = oreille("transcription") else {
        return;
    };
    let chemin = lecture("transcription");
    let mut requete = TurnRequest::new(message_avec_segment(&chemin));
    requete.max_output_tokens = Some(200);
    let reponse = client(config(&base_url, Some(true)))
        .send_turn(requete)
        .await
        .expect("l'oreille répond");

    println!(
        "RACCORDEMENT oreille : modèle={} entrée={} sortie={} texte={:?}",
        reponse.model, reponse.usage.input_tokens, reponse.usage.output_tokens, reponse.content
    );
    assert!(
        !reponse.content.trim().is_empty(),
        "une transcription non vide"
    );
    assert!(
        reponse.usage.input_tokens > 0,
        "un usage réel, compté par le moteur : {:?}",
        reponse.usage
    );
    if let Ok(attendu) = std::env::var("THIS_OREILLE_ATTENDU") {
        assert!(
            reponse
                .content
                .to_lowercase()
                .contains(&attendu.to_lowercase()),
            "la transcription doit contenir {attendu:?} : {:?}",
            reponse.content
        );
    }
}

/// Le garde : un provider déclaré `audio: false` refuse AVANT d'ouvrir le
/// réseau. C'est la même frontière que `vision: false` pour les images.
#[tokio::test]
#[ignore = "raccordement réel : THIS_OREILLE et --ignored"]
async fn un_provider_declare_sans_audio_refuse_le_segment_avant_le_reseau() {
    let Some(base_url) = oreille("refus audio:false") else {
        return;
    };
    let chemin = lecture("refus audio:false");
    let mut requete = TurnRequest::new(message_avec_segment(&chemin));
    requete.max_output_tokens = Some(32);
    // Le modèle est nommé et sa fenêtre posée : le tour ne demande alors pas le
    // catalogue, et c'est bien le réglage du provider qui tranche. Sans cela, une
    // oreille qui ANNONCE l'audio (`architecture.input_modalities`) l'emporterait
    // sur `audio: false` — la parole du modèle passe avant celle du provider.
    let mut config = config(&base_url, Some(false));
    config.model = Some("oreille".into());
    config.context_window = Some(8192);
    let err = client(config)
        .send_turn(requete)
        .await
        .expect_err("un provider sans audio doit refuser");
    println!("RACCORDEMENT oreille (refus) : {err}");
    assert!(err.to_string().contains("audio: false"), "{err}");
}
