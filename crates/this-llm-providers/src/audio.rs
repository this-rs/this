//! L'audio d'un message, rendu dans le dialecte OpenAI (`input_audio`).
//!
//! ## Pourquoi ce module existe déjà, et pourquoi il est mesuré
//!
//! Mesuré le 30/11/2026 sur le fork llama.cpp d'obrain :
//! `tools/server/server-common.cpp:999` accepte
//! `{"type":"input_audio","input_audio":{"data":"<url ou base64>"}}` dès que le
//! moteur sert un projecteur audio, et `tools/mtmd/clip-impl.h:346-350` porte
//! les encodeurs `qwen2a`, `qwen25o`, `voxtral`, `ultravox`. Un modèle audio
//! LOCAL se sert donc par le même corps que les autres : ce module n'invente
//! aucun transport, il écrit la partie média.
//!
//! ## Ce qu'il refuse, et à quel moment
//!
//! Avant tout appel réseau, comme [`render_openai`](crate::images::render_openai) :
//! un provider déclaré `audio: false` refuse le message au lieu de laisser
//! l'engine répondre n'importe quoi ; une source encore `ref` (l'hôte n'a pas
//! lu les octets) est refusée plutôt qu'envoyée vide ou retirée en silence ;
//! un type MIME qui n'est pas `audio/*` est refusé.
//!
//! ## Ce que l'estimation ne prétend pas
//!
//! Le budget doit réserver AVANT l'envoi, donc il faut un chiffre pour un son
//! qu'on n'a pas encore tokenisé. [`AUDIO_TOKENS_PER_SECOND`] est une
//! **estimation** nommée (ordre de grandeur des encodeurs à 40 ms par jeton),
//! pas une mesure : elle ne sert qu'à refuser un tour trop gros, jamais à
//! facturer. La facture, elle, vient du moteur.

use serde_json::{Value, json};

use this_llm::{AudioPart, AudioSource};

use crate::error::ProviderError;

/// La clé du média audio dans un message du harnais.
pub const AUDIO_KEY: &str = "audio";

/// La consigne système qui fait d'un modèle audio une **oreille** et pas un cerveau.
///
/// Mesuré le 30/11/2026 sur Voxtral-Mini-3B-2507 servi par `llama-server` (DGX,
/// port 9940), même segment de 6,8 s, même moteur :
///
/// | consigne | latence | sortie |
/// |---|---|---|
/// | aucune | 1,45 s | il RÉPOND — « je comprends que vous avez un problème avec le paiement échoué… » |
/// | celle-ci | 0,78 s | la transcription exacte, verbatim |
///
/// Il avait **entendu juste** dans les deux cas : le défaut n'est pas la
/// perception, c'est la **posture**. Un modèle audio laissé libre devient un
/// second cerveau qui répond à côté du vrai run — exactement ce qu'une
/// intégration propre doit empêcher. Cette consigne n'est donc pas un réglage
/// qu'on ajuste : c'est la pièce qui tient la frontière « l'audio est une
/// interface ».
///
/// Elle est écrite en anglais : les modèles suivent plus fidèlement une
/// consigne système en anglais, et la mesure ci-dessus a été faite avec ce
/// texte exact.
pub const OREILLE: &str = "You are a strict speech transcriber. Output ONLY the verbatim transcript in French. No commentary, no answer, no quotation marks.";

/// Jetons estimés par seconde d'audio.
///
/// **Estimation**, pas mesure : les encodeurs audio usuels produisent un jeton
/// toutes les ~40 ms, soit ~25 par seconde. Elle sert uniquement à ce qu'un
/// segment ne traverse pas un budget sans être vu.
pub const AUDIO_TOKENS_PER_SECOND: u32 = 25;

/// Jetons comptés pour un son dont la durée n'a pas été mesurée.
///
/// Pessimiste à dessein (trente secondes au rythme ci-dessus) : surestimer
/// refuse un tour, sous-estimer le laisse dépasser le budget. Le premier
/// défaut se voit, le second se paie.
pub const AUDIO_TOKENS_UNKNOWN_DURATION: u32 = 30 * AUDIO_TOKENS_PER_SECOND;

/// Combien de sons porte ce fil.
pub fn count_audio(messages: &Value) -> usize {
    messages
        .as_array()
        .map(|all| all.iter().filter_map(audio_of).map(Vec::len).sum())
        .unwrap_or(0)
}

/// Les jetons estimés des sons du fil (voir [`AUDIO_TOKENS_PER_SECOND`]).
pub fn estimate_audio_tokens(messages: &Value) -> u32 {
    let Some(all) = messages.as_array() else {
        return 0;
    };
    let mut total = 0u32;
    for message in all {
        let Some(parts) = audio_of(message) else {
            continue;
        };
        for raw in parts {
            let Some(duration) = raw.get("duration_ms").and_then(Value::as_u64) else {
                total = total.saturating_add(AUDIO_TOKENS_UNKNOWN_DURATION);
                continue;
            };
            let seconds = duration.div_ceil(1_000) as u32;
            total = total.saturating_add(seconds.saturating_mul(AUDIO_TOKENS_PER_SECOND));
        }
    }
    total
}

fn audio_of(message: &Value) -> Option<&Vec<Value>> {
    message.get(AUDIO_KEY).and_then(Value::as_array)
}

/// Ce fil, sans ses sons — pour l'estimation, jamais pour l'envoi.
///
/// Même raison que [`without_images`](crate::images) : un WAV de six secondes
/// fait 290 000 caractères de base64, soit ~97 000 « jetons » pour
/// [`estimate_tokens`](crate::estimate_tokens), qui refuserait tout segment sur
/// une fenêtre de 8 192. Le son se compte par sa DURÉE
/// (voir [`estimate_audio_tokens`]), pas par ses octets.
///
/// DÉFAUT TROUVÉ par le raccordement réel du 30/11/2026 : sans ce retrait, le
/// client refusait un segment de 6,8 s d'un moteur qui l'aurait accepté
/// (`Context { needed: 97736, window: 8192 }`).
#[cfg(any(feature = "http", test))]
pub(crate) fn without_audio(messages: &Value) -> Value {
    let mut copy = messages.clone();
    if let Some(all) = copy.as_array_mut() {
        for message in all.iter_mut() {
            if let Some(object) = message.as_object_mut() {
                object.remove(AUDIO_KEY);
            }
        }
    }
    copy
}

fn label_of(raw: &Value) -> String {
    raw.get("name")
        .and_then(Value::as_str)
        .unwrap_or("audio")
        .to_string()
}

/// Le sous-type d'un MIME : `audio/wav` → `wav`, `audio/x-wav` → `wav`.
fn format_of(mime: &str) -> String {
    let subtype = mime.split('/').nth(1).unwrap_or("wav").trim();
    subtype.strip_prefix("x-").unwrap_or(subtype).to_string()
}

/// Le refus de `total` sons par un provider déclaré sans audio. Une seule
/// formulation, pour le rendu ci-dessous et pour le client, qui décide une fois le
/// modèle connu.
pub(crate) fn provider_without_audio(provider: &str, total: usize) -> ProviderError {
    ProviderError::Audio(format!(
        "le provider `{provider}` est déclaré sans audio (`audio: false`) : {total} son(s) joint(s) ne peuvent pas lui être envoyés. Choisis un provider qui lit l'audio, ou retire-les."
    ))
}

/// Le refus de `total` sons par un MODÈLE qui a annoncé ce qu'il lit, sans l'audio.
/// Il nomme le modèle et ce qu'il a annoncé : le remède est un autre modèle,
/// éventuellement derrière le même provider.
pub(crate) fn model_without_audio(
    provider: &str,
    model: &str,
    announced: &str,
    total: usize,
) -> ProviderError {
    ProviderError::Audio(format!(
        "le modèle `{model}` du provider `{provider}` s'annonce sans audio (il lit : {announced}) : {total} son(s) joint(s) ne peuvent pas lui être envoyés. Choisis un modèle qui lit l'audio, ou retire-les."
    ))
}

/// Le tableau `messages` dans le dialecte OpenAI, audio inclus.
///
/// Un message sans son est copié tel quel. Un message utilisateur qui en porte
/// reçoit `content: [{type:"text"…}, {type:"image_url"…}, {type:"input_audio"…}]` :
/// un `content` déjà en tableau (images rendues avant, par
/// [`render_openai`](crate::images::render_openai)) est **repris**, pas écrasé —
/// c'est ce qui permet aux deux médias de cohabiter dans un même tour.
///
/// Refusé, avec le motif, quand :
/// - un son est joint à un message qui n'est pas `user` ;
/// - `accepts_audio` vaut `Some(false)` (provider déclaré sans audio) ;
/// - une source est encore `ref` (l'hôte ne l'a pas résolue) ;
/// - le MIME n'est pas `audio/*` ou le son est mal formé.
pub fn render_openai_audio(
    messages: &Value,
    provider: &str,
    accepts_audio: Option<bool>,
) -> Result<Value, ProviderError> {
    let total = count_audio(messages);
    if total == 0 {
        return Ok(messages.clone());
    }
    if accepts_audio == Some(false) {
        return Err(provider_without_audio(provider, total));
    }
    let Some(all) = messages.as_array() else {
        return Ok(messages.clone());
    };
    let mut out = Vec::with_capacity(all.len());
    for message in all {
        let Some(parts) = audio_of(message) else {
            out.push(message.clone());
            continue;
        };
        let role = message.get("role").and_then(Value::as_str).unwrap_or("");
        if role != "user" {
            return Err(ProviderError::Audio(format!(
                "des sons sont joints à un message `{role}` : seul un message utilisateur en porte"
            )));
        }
        // Le contenu déjà rendu (texte nu, ou tableau d'images) est REPRIS.
        let mut content: Vec<Value> = match message.get("content") {
            Some(Value::String(text)) if !text.is_empty() => {
                vec![json!({ "type": "text", "text": text })]
            }
            Some(Value::Array(items)) => items.clone(),
            _ => Vec::new(),
        };
        for raw in parts {
            let part: AudioPart = serde_json::from_value(raw.clone()).map_err(|error| {
                ProviderError::Audio(format!("son `{}` mal formé : {error}", label_of(raw)))
            })?;
            if !part.mime.starts_with("audio/") {
                return Err(ProviderError::Audio(format!(
                    "`{}` n'est pas un son (type `{}`)",
                    part.label(),
                    part.mime
                )));
            }
            let rendered = match &part.source {
                AudioSource::Base64(data) => json!({
                    "type": "input_audio",
                    "input_audio": { "data": data, "format": format_of(&part.mime) },
                }),
                // Une adresse : le moteur la lit lui-même (`input_audio.url` est
                // lu par llama-server). Un engine hébergé qui ne l'accepte pas le
                // dira — c'est SA réponse, on ne la devine pas ici.
                AudioSource::Url(url) => json!({
                    "type": "input_audio",
                    "input_audio": { "url": url },
                }),
                AudioSource::Ref(reference) => {
                    return Err(ProviderError::Audio(format!(
                        "son `{}` non résolu : la référence `{reference}` n'a pas été lue par l'hôte avant l'envoi",
                        part.label()
                    )));
                }
            };
            content.push(rendered);
        }
        let mut rendered = message.clone();
        if let Some(object) = rendered.as_object_mut() {
            object.remove(AUDIO_KEY);
        }
        rendered["content"] = Value::Array(content);
        out.push(rendered);
    }
    Ok(Value::Array(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thread_with(audio: Value) -> Value {
        json!([{ "role": "user", "content": "écoute", "audio": audio }])
    }

    fn part(source: Value) -> Value {
        json!({ "mime": "audio/wav", "source": source })
    }

    #[test]
    fn un_fil_sans_son_traverse_intact() {
        let thread = json!([{ "role": "user", "content": "bonjour" }]);
        assert_eq!(render_openai_audio(&thread, "p", None).unwrap(), thread);
        assert_eq!(count_audio(&thread), 0);
        assert_eq!(estimate_audio_tokens(&thread), 0);
    }

    #[test]
    fn un_segment_base64_devient_un_input_audio() {
        let thread = thread_with(json!([part(json!({ "base64": "UklGRg==" }))]));
        let rendered = render_openai_audio(&thread, "p", None).unwrap();
        assert_eq!(
            rendered,
            json!([{ "role": "user", "content": [
                { "type": "text", "text": "écoute" },
                { "type": "input_audio", "input_audio": { "data": "UklGRg==", "format": "wav" } },
            ]}])
        );
        // La clé du média a disparu : le corps envoyé ne porte plus de champ maison.
        assert!(rendered[0].get("audio").is_none());
    }

    /// Le défaut qui compte le plus : les images rendues AVANT ne sont pas
    /// écrasées quand un son arrive après.
    #[test]
    fn un_son_n_ecrase_pas_une_image_deja_rendue() {
        let thread = json!([{ "role": "user", "content": [
            { "type": "text", "text": "regarde et écoute" },
            { "type": "image_url", "image_url": { "url": "data:image/png;base64,AA" } },
        ], "audio": [part(json!({ "base64": "UklGRg==" }))] }]);
        let rendered = render_openai_audio(&thread, "p", None).unwrap();
        let content = rendered[0]["content"].as_array().unwrap();
        assert_eq!(content.len(), 3);
        assert_eq!(content[1]["type"], "image_url");
        assert_eq!(content[2]["type"], "input_audio");
    }

    #[test]
    fn un_provider_declare_sans_audio_refuse_avant_l_envoi() {
        let thread = thread_with(json!([part(json!({ "base64": "AA" }))]));
        let error = render_openai_audio(&thread, "deepseek", Some(false)).unwrap_err();
        let said = error.to_string();
        assert!(said.contains("audio: false"), "{said}");
        assert!(said.contains("deepseek"), "{said}");
    }

    #[test]
    fn une_reference_non_resolue_est_refusee_jamais_retiree() {
        let thread = thread_with(json!([part(json!({ "ref": "seg-42" }))]));
        let error = render_openai_audio(&thread, "p", None).unwrap_err();
        assert!(error.to_string().contains("seg-42"), "{error}");
    }

    #[test]
    fn un_mime_qui_n_est_pas_un_son_est_refuse() {
        let thread = thread_with(json!([json!({
            "mime": "image/png",
            "source": { "base64": "AA" }
        })]));
        assert!(render_openai_audio(&thread, "p", None).is_err());
    }

    #[test]
    fn un_son_sur_un_message_assistant_est_refuse() {
        let thread = json!([{ "role": "assistant", "content": "x",
            "audio": [part(json!({ "base64": "AA" }))] }]);
        assert!(render_openai_audio(&thread, "p", None).is_err());
    }

    /// L'estimation ne lit pas les octets, elle lit la DURÉE — et une durée
    /// inconnue coûte le plafond pessimiste.
    #[test]
    fn l_estimation_compte_la_duree_pas_les_octets() {
        let mesuree = json!([{ "role": "user", "content": "",
            "audio": [{ "mime": "audio/wav", "source": { "base64": "A" }, "duration_ms": 4_000 }] }]);
        assert_eq!(estimate_audio_tokens(&mesuree), 4 * AUDIO_TOKENS_PER_SECOND);
        let inconnue = json!([{ "role": "user", "content": "",
            "audio": [{ "mime": "audio/wav", "source": { "base64": "A" } }] }]);
        assert_eq!(
            estimate_audio_tokens(&inconnue),
            AUDIO_TOKENS_UNKNOWN_DURATION,
            "une durée inconnue est comptée au plafond, jamais à zéro"
        );
    }

    /// Le témoin du défaut trouvé en raccordement réel : l'estimation ne doit
    /// JAMAIS voir les octets base64 d'un son.
    #[test]
    fn l_estimation_ignore_le_payload_audio() {
        let messages = json!([{ "role": "user", "content": "",
            "audio": [{ "mime": "audio/wav", "source": { "base64": "A".repeat(200_000) } }] }]);
        assert!(
            without_audio(&messages).to_string().len() < 200,
            "le base64 est retiré avant l'estimation"
        );
        // Et le texte, lui, reste : on ne jette pas la question avec le média.
        let mixte = json!([{ "role": "user", "content": "écoute ceci",
            "audio": [{ "mime": "audio/wav", "source": { "base64": "A".repeat(1_000) } }] }]);
        assert!(without_audio(&mixte).to_string().contains("écoute ceci"));
    }

    #[test]
    fn le_format_est_le_sous_type_du_mime() {
        assert_eq!(format_of("audio/wav"), "wav");
        assert_eq!(format_of("audio/x-wav"), "wav");
        assert_eq!(format_of("audio/mpeg"), "mpeg");
    }
}
