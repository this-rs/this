//! Piloter une session d'écoute depuis Rust, sans passer par la page.
//!
//! ## Le chemin existait déjà
//!
//! Aucune fonction Rust ne porte le nom d'une commande du pont, mais le **chemin** existe :
//! [`crate::answer`] prend un [`AppHandle`] et un [`Request::Call`], et c'est exactement ce que
//! traversent `microphoneStart`, `microphoneStop` et `speechTranscribeFile` quand une page les
//! appelle. Sur iOS il passe par `PluginHandle::run_mobile_plugin_async`, donc par l'état que
//! `setup` a posé ([`crate::ThisDevice`]) — **pas** par une webview : ni `invoke`, ni
//! permission de webview, ni page montée. Sur macOS et Linux, il passe par la FFI C et par le
//! backend D-Bus, sans webview davantage.
//!
//! Ce module est la façade typée qui manquait : [`crate::answer`] rend un `Value`, et un hôte
//! devait redériver à la main la forme de chaque réponse — c'est-à-dire recopier hors du crate
//! ce que `families/` déclare déjà, avec le risque qu'une copie dérive. Ici, la réponse se
//! décode dans les types de la famille ([`CaptureReply`], [`FaceSpeechReply`]).
//!
//! ## La séquence, et sa limite honnête
//!
//! `speechTranscribeFile` transcrit **un fichier**, pas un flux : il n'existe pas de
//! transcription d'un enregistrement en cours. Une écoute continue se fait donc par tranches —
//! [`microphone_start`], [`microphone_stop`], [`transcribe_file`], et l'hôte enchaîne. Rien ici
//! ne masque cette contrainte : le pont n'a pas de méthode de transcription vivante, et ce
//! module n'en invente pas.
//!
//! ## L'état de la session
//!
//! Il vit côté Swift (`AudioRecorder.shared` : l'enregistreur, le fichier, l'instant de départ,
//! et le résultat d'un enregistrement arrêté seul à la borne). **Aucune partie n'est lisible
//! depuis Rust** : il n'y a pas de `microphoneStatus`. Ce que Rust sait, c'est ce qu'il a
//! demandé. En particulier, un enregistrement arrêté seul à `max_ms` n'est pas perdu — le
//! fichier attend et [`microphone_stop`] le ramasse — mais Rust ne peut pas l'apprendre
//! autrement qu'en appelant `stop`.
//!
//! ## Le consentement
//!
//! Ce chemin n'est **pas** gaté, comme [`crate::answer`]. C'est celui de l'hôte, qui tient la
//! session au nom de la personne — même statut que [`crate::stream_start`]. Une requête d'un
//! **module** doit passer par `this_platform::device_bridge::gate` avant d'arriver ici ; le
//! plugin n'embarque pas ce contrôle, parce que `consent.rs` attend un `GrantStore` que seul
//! l'hôte possède (la base est à lui, pas au plugin).

use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Runtime};
// `Manager` n'est utilisé que sur iOS (`try_state`) : importé sans condition, il est
// « unused » sur macOS, et le hook pre-push compile en -D warnings. Importé sous cfg, il
// est juste sur les deux cibles. Mesuré à mes dépens le 01/12/2026 : l'enlever a cassé le
// build iOS (`no method named try_state`) alors que le build hôte passait.
#[cfg(target_os = "ios")]
use tauri::Manager;
use this_platform::device_bridge::Request;

use crate::families::camera_mic::{
    CaptureReply, MicrophoneStreamError, MicrophoneStreamReply, checked_microphone_stream,
    checked_record,
};
use crate::families::face_speech::{
    FaceSpeechReply, SpeechAudio, SpeechPartial, check_locale, check_seconds,
};

/// Une demande refusée avant d'atteindre l'appareil, ou une panne du pont.
///
/// Deux familles de refus, et les confondre était le défaut que ce module évite : le pont
/// refuse (`not_supported`, `missing_argument`, une panne) avant ou pendant l'appel natif, et
/// la famille refuse avec **ses** mots (`not_authorized`, `nothing_recording`,
/// `speech_refused`…). Les refus de la famille restent dans la réponse typée ; ceux du pont
/// sont ici.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Le chemin du fichier est vide : il n'y a rien à transcrire.
    Path,
    /// La langue n'a pas la forme BCP 47 simple que le moteur accepte (`fr`, `fr-FR`).
    Locale,
    /// La borne de transcription sort de `1..=60` secondes. Refusée, pas ramenée : un appelant
    /// qui demande une transcription non bornée a un défaut à voir.
    Seconds,
    /// Le pont ne sert pas cette méthode sur cette plateforme.
    NotSupported,
    /// Un argument requis manque. Le pont les nomme **tous**, pour éviter un aller-retour par clé.
    MissingArgument(Vec<String>),
    /// Le natif n'a pas répondu dans la borne du pont (10 s).
    Timeout,
    /// Le pont a échoué : ni une réponse de l'appareil, ni un refus de contrat.
    Internal,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Path => write!(f, "chemin vide : rien à transcrire"),
            Refusal::Locale => write!(f, "langue hors de la forme BCP 47 simple"),
            Refusal::Seconds => write!(f, "borne de transcription hors de 1..=60 s"),
            Refusal::NotSupported => write!(f, "méthode non servie sur cette plateforme"),
            Refusal::MissingArgument(keys) => {
                write!(f, "argument(s) requis absent(s) : {}", keys.join(", "))
            }
            Refusal::Timeout => write!(f, "le natif n'a pas répondu dans la borne"),
            Refusal::Internal => write!(f, "panne du pont"),
        }
    }
}

impl std::error::Error for Refusal {}

/// Les arguments de `microphoneStart`, borne ramenée dans le domaine de la famille.
///
/// Ramenée et non refusée : [`checked_record`] est le contrôle qu'applique déjà le chemin de la
/// page, et une borne qui ne vivrait que dans un test ne borne rien.
fn recording_args(max_ms: u32) -> Value {
    let max_ms = checked_record(&json!({ "max_ms": max_ms }));
    json!({ "max_ms": max_ms })
}

/// Les arguments de `speechTranscribeFile`, bornés et vérifiés **avant** le natif.
///
/// `locale` est facultative : le natif retombe sur la langue de l'appareil, et lui seul la
/// connaît. Nommée, elle est vérifiée.
fn transcription_args(
    path: &str,
    locale: Option<&str>,
    max_seconds: u32,
) -> Result<Value, Refusal> {
    if path.trim().is_empty() {
        return Err(Refusal::Path);
    }
    let seconds = check_seconds(max_seconds).map_err(|_| Refusal::Seconds)?;
    let mut args = json!({ "path": path, "max_seconds": seconds });
    if let Some(tag) = locale {
        let tag = check_locale(tag).map_err(|_| Refusal::Locale)?;
        args["locale"] = json!(tag);
    }
    Ok(args)
}

/// Démarre un enregistrement borné, sans webview.
///
/// Réponse : `{"kind":"recording","max_ms":N}`, ou un refus de la famille — `not_authorized`
/// (la personne n'a pas accordé le micro), `unavailable` (un enregistrement tourne déjà : un
/// seul à la fois), `unsupported` (pas de micro, ou session refusée par le système).
pub async fn microphone_start<R: Runtime>(
    app: &AppHandle<R>,
    max_ms: u32,
) -> Result<CaptureReply, Refusal> {
    call(app, "microphoneStart", recording_args(max_ms)).await
}

/// Arrête l'enregistrement en cours, ou **ramasse** celui qui s'est arrêté seul à la borne.
///
/// Réponse : `{"kind":"audio","path":…,"bytes":…,"duration_ms":…}`, ou `nothing_recording` s'il
/// n'y a rien à ramasser. Le chemin, pas les octets : une minute de parole est un fichier, et
/// c'est ce chemin que [`transcribe_file`] attend.
pub async fn microphone_stop<R: Runtime>(app: &AppHandle<R>) -> Result<CaptureReply, Refusal> {
    call(app, "microphoneStop", json!({})).await
}

/// Open one continuous PCM capture on macOS, after microphone permission was granted.
/// Poll at least once every three seconds; otherwise the native lease closes the engine.
/// The PCM ring is bounded to twelve seconds and reports overload rather than dropping
/// samples. This is capture, not streaming speech recognition. The system echo canceller is
/// asked for; the reply's `aec` says whether it is really on (see `MICROPHONE-STREAM.md`).
/// iOS/Linux explicitly return `unsupported`; existing speech streams are unaffected.
pub async fn microphone_stream_start<R: Runtime>(
    app: &AppHandle<R>,
    session: &str,
    chunk_ms: u32,
) -> Result<MicrophoneStreamReply, Refusal> {
    if !checked_microphone_stream(session, chunk_ms) {
        return Ok(MicrophoneStreamReply::Error {
            code: MicrophoneStreamError::InvalidArgument,
        });
    }
    call(
        app,
        "microphoneStreamStart",
        json!({"session": session, "chunk_ms": chunk_ms}),
    )
    .await
}

/// Read real input levels and, when ready, drain one PCM WAV without stopping capture.
/// Copy the returned file before the next read/stop. A file belongs to this stream, not
/// to the caller, until copied. Reads/stop with a stale session cannot affect a new one.
pub async fn microphone_stream_read<R: Runtime>(
    app: &AppHandle<R>,
    session: &str,
) -> Result<MicrophoneStreamReply, Refusal> {
    call(app, "microphoneStreamRead", json!({"session": session})).await
}

/// Remove the tap and stop the engine. Any final PCM shorter than the configured chunk is
/// returned as `audio`; copy it before the next start. A repeated successful stop for the
/// same session returns no duplicate chunk and preserves the final borrowed file. If the lease
/// already expired or the ring refused samples, stop reports that failure without a final chunk.
pub async fn microphone_stream_stop<R: Runtime>(
    app: &AppHandle<R>,
    session: &str,
) -> Result<MicrophoneStreamReply, Refusal> {
    call(app, "microphoneStreamStop", json!({"session": session})).await
}

/// Like [`microphone_stream_start`], with a continuous on-device speech recognizer fed by the
/// SAME capture (macOS). One recognition request per utterance, not per snapshot: the engine
/// hears the whole phrase, punctuates it, and reports each word with its confidence, offsets
/// and alternatives. Results arrive in the `reconnaissance` field of every read; close an
/// utterance with [`microphone_stream_conclude`].
///
/// `vocabulaire` is passed to the engine as `contextualStrings` (at most
/// [`VOCABULAIRE_MAX`] non-empty forms). A recognition refusal (`not_authorized`,
/// `unsupported`) never stops the capture: it is reported in `reconnaissance_refus`.
pub async fn microphone_stream_start_avec_reconnaissance<R: Runtime>(
    app: &AppHandle<R>,
    session: &str,
    chunk_ms: u32,
    locale: Option<&str>,
    vocabulaire: &[String],
) -> Result<MicrophoneStreamReply, Refusal> {
    if !checked_microphone_stream(session, chunk_ms) {
        return Ok(MicrophoneStreamReply::Error {
            code: MicrophoneStreamError::InvalidArgument,
        });
    }
    let mut reconnaissance = json!({ "vocabulaire": formes_de_vocabulaire(vocabulaire) });
    if let Some(tag) = locale {
        let tag = check_locale(tag).map_err(|_| Refusal::Locale)?;
        reconnaissance["locale"] = json!(tag);
    }
    call(
        app,
        "microphoneStreamStart",
        json!({"session": session, "chunk_ms": chunk_ms, "reconnaissance": reconnaissance}),
    )
    .await
}

/// Close the current utterance of the continuous recognizer and open the next one on the same
/// capture, with no gap. The closed utterance's final arrives in a later read (`finale: true`).
/// Conclude before stopping: what was neither concluded nor read is lost at stop. Concluding
/// does not renew the capture lease: only a read within the deadline does.
pub async fn microphone_stream_conclude<R: Runtime>(
    app: &AppHandle<R>,
    session: &str,
) -> Result<MicrophoneStreamReply, Refusal> {
    call(app, "microphoneStreamConclude", json!({"session": session})).await
}

/// The non-empty, trimmed forms of a vocabulary, bounded to [`VOCABULAIRE_MAX`].
fn formes_de_vocabulaire(vocabulaire: &[String]) -> Vec<&str> {
    vocabulaire
        .iter()
        .map(|forme| forme.trim())
        .filter(|forme| !forme.is_empty())
        .take(VOCABULAIRE_MAX)
        .collect()
}

/// Comme [`transcribe_file_bounded`], avec un vocabulaire de domaine transmis au moteur natif
/// (`contextualStrings`). Une liste vide revient exactement au comportement sans vocabulaire.
///
/// Le vocabulaire est borné ici (au plus [`VOCABULAIRE_MAX`] formes) : la borne appartient au
/// contrat, pas à l'appelant, pour qu'une liste trop longue ne ralentisse pas chaque tranche.
pub async fn transcribe_file_bounded_avec_vocabulaire<R: Runtime>(
    app: &AppHandle<R>,
    path: &str,
    locale: Option<&str>,
    max_seconds: u32,
    timeout_ms: u32,
    vocabulaire: &[String],
) -> Result<FaceSpeechReply, Refusal> {
    if !cfg!(target_os = "macos") {
        return Err(Refusal::NotSupported);
    }
    let mut args = transcription_args(path, locale, max_seconds)?;
    args["timeout_ms"] = json!(timeout_ms.clamp(500, 120_000));
    let formes = formes_de_vocabulaire(vocabulaire);
    if !formes.is_empty() {
        args["vocabulaire"] = json!(formes);
    }
    call(app, "speechTranscribeFile", args).await
}

/// Nombre maximal de formes transmises au moteur natif par appel.
pub const VOCABULAIRE_MAX: usize = 100;

/// Transcribe a captured snapshot with a processing deadline on macOS. This preserves
/// `max_seconds` as a file-duration bound. Other platforms reject this helper rather
/// than silently ignoring its deadline. Microphone capture continues independently.
pub async fn transcribe_file_bounded<R: Runtime>(
    app: &AppHandle<R>,
    path: &str,
    locale: Option<&str>,
    max_seconds: u32,
    timeout_ms: u32,
) -> Result<FaceSpeechReply, Refusal> {
    if !cfg!(target_os = "macos") {
        return Err(Refusal::NotSupported);
    }
    let mut args = transcription_args(path, locale, max_seconds)?;
    args["timeout_ms"] = json!(timeout_ms.clamp(500, 120_000));
    call(app, "speechTranscribeFile", args).await
}

/// Transcrit un fichier audio **sur l'appareil**, sans repli serveur.
///
/// Réponse : `{"kind":"speech_transcript","text":…}`, ou `speech_refused` avec un code de la
/// famille (`unsupported` — le moteur ne sait pas faire cette langue sur l'appareil,
/// `not_authorized`, `denied`, `too_long`, `unreadable`, `empty_audio`, `unavailable`,
/// `recognition_failed`, `timeout`). Un refus peut porter la cause brute du système
/// (`cause_domain`, `cause_code`, `cause_description`), la taille mesurée du fichier
/// (`file_bytes`) et la langue que la cascade a retenue (`recognizer_locale`) : ce sont ces
/// champs qui disent POURQUOI, là où le seul code ne le pouvait pas.
pub async fn transcribe_file<R: Runtime>(
    app: &AppHandle<R>,
    path: &str,
    locale: Option<&str>,
    max_seconds: u32,
) -> Result<FaceSpeechReply, Refusal> {
    let args = transcription_args(path, locale, max_seconds)?;
    call(app, "speechTranscribeFile", args).await
}

/// Démarre un flux de reconnaissance en continu : le micro branché directement sur le
/// reconnaisseur, sans fichier.
///
/// Contrairement à [`transcribe_file`], `AVAudioEngine` alimente un
/// `SFSpeechAudioBufferRecognitionRequest` et `shouldReportPartialResults` fait arriver des
/// résultats partiels en continu. `on_partial` reçoit chacun d'eux (`SpeechPartial` : `texte`
/// et `finale`), le dernier portant `finale: true`. Le canal est un `tauri::ipc::Channel`
/// créé côté Rust : aucune webview n'est traversée.
///
/// Même résolution de locale et même `onDevice` par défaut que la transcription de fichier.
/// Hors iOS : `not_supported`.
pub async fn speech_stream_start<R: Runtime>(
    app: &AppHandle<R>,
    locale: Option<&str>,
    on_partial: impl Fn(SpeechPartial) + Send + Sync + 'static,
) -> Result<FaceSpeechReply, Refusal> {
    let args = args_de_parole(locale, &canal(partiel_lu, on_partial), None)?;
    ouvrir_la_parole(app, args).await
}

/// Comme [`speech_stream_start`], et remet aussi à `on_audio` le son que le reconnaisseur entend.
///
/// C'est la **même** captation : aucun second micro ne s'ouvre, rien ne s'écrit sur le disque, et
/// la reconnaissance n'attend jamais l'hôte. Ce que l'hôte fait de ce son relève du consentement
/// qu'il a obtenu : l'ouvrir sans raison, c'est copier la voix de la personne pour rien.
///
/// `on_audio` est appelée sur le fil du micro, environ quatre fois par seconde : elle range la
/// tranche et rend la main. Elle vaut jusqu'à l'ouverture suivante, qui peut nommer un autre
/// écouteur ou aucun. Au réarmement ordinaire avec écouteur, les positions restent contiguës.
/// Un retrait de l'écoute, un format illisible ou un changement de fréquence peut laisser un trou
/// visible dans les positions ([`SpeechAudio`]) ; à l'arrêt, une tranche partielle peut manquer.
pub async fn speech_stream_start_avec_audio<R: Runtime>(
    app: &AppHandle<R>,
    locale: Option<&str>,
    on_partial: impl Fn(SpeechPartial) + Send + Sync + 'static,
    on_audio: impl Fn(SpeechAudio) + Send + Sync + 'static,
) -> Result<FaceSpeechReply, Refusal> {
    let audio = canal(|message| SpeechAudio::depuis_le_fil(&message), on_audio);
    let args = args_de_parole(locale, &canal(partiel_lu, on_partial), Some(&audio))?;
    ouvrir_la_parole(app, args).await
}

/// Le canal du natif vers une fonction de l'hôte. Un message que `lire` ne reconnaît pas est tu :
/// un natif plus récent peut en envoyer d'autres.
fn canal<T: 'static>(
    lire: fn(Value) -> Option<T>,
    rendre: impl Fn(T) + Send + Sync + 'static,
) -> Channel<Value> {
    Channel::new(move |corps| {
        if let InvokeResponseBody::Json(texte) = corps
            && let Ok(message) = serde_json::from_str::<Value>(&texte)
            && let Some(message) = lire(message)
        {
            rendre(message);
        }
        Ok(())
    })
}

fn partiel_lu(message: Value) -> Option<SpeechPartial> {
    serde_json::from_value(message).ok()
}

/// Les arguments de `speechStreamStart`. Sans écouteur, la clé `audio` n'existe pas : le natif
/// ne copie alors rien.
fn args_de_parole(
    locale: Option<&str>,
    partiels: &Channel<Value>,
    audio: Option<&Channel<Value>>,
) -> Result<Value, Refusal> {
    let mut args = json!({ "channel": partiels });
    if let Some(tag) = locale {
        let tag = check_locale(tag).map_err(|_| Refusal::Locale)?;
        args["locale"] = json!(tag);
    }
    if let Some(audio) = audio {
        args["audio"] = json!(audio);
    }
    Ok(args)
}

async fn ouvrir_la_parole<R: Runtime>(
    app: &AppHandle<R>,
    args: Value,
) -> Result<FaceSpeechReply, Refusal> {
    #[cfg(target_os = "ios")]
    {
        let Some(plugin) = app.try_state::<crate::ThisDevice<R>>() else {
            return Err(Refusal::Internal);
        };
        match tokio::time::timeout(
            crate::NATIVE_TIMEOUT,
            plugin
                .handle
                .run_mobile_plugin_async::<serde_json::Value>("speechStreamStart", args),
        )
        .await
        {
            Ok(Ok(value)) => decode(value),
            Ok(Err(_)) => Err(Refusal::Internal),
            Err(_) => Err(Refusal::Timeout),
        }
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = (app, args);
        Err(Refusal::NotSupported)
    }
}

/// Arrête le flux de reconnaissance en continu. Le natif émet le dernier partiel
/// (`finale: true`) avant de répondre ; arrêter un flux qui ne tourne pas n'est pas une erreur.
pub async fn speech_stream_stop<R: Runtime>(
    app: &AppHandle<R>,
) -> Result<FaceSpeechReply, Refusal> {
    #[cfg(target_os = "ios")]
    {
        let Some(plugin) = app.try_state::<crate::ThisDevice<R>>() else {
            return Err(Refusal::Internal);
        };
        match tokio::time::timeout(
            crate::NATIVE_TIMEOUT,
            plugin
                .handle
                .run_mobile_plugin_async::<serde_json::Value>("speechStreamStop", json!({})),
        )
        .await
        {
            Ok(Ok(value)) => decode(value),
            Ok(Err(_)) => Err(Refusal::Internal),
            Err(_) => Err(Refusal::Timeout),
        }
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = app;
        Err(Refusal::NotSupported)
    }
}

/// Un appel de famille, décodé dans le type de la famille qui le possède.
async fn call<T: DeserializeOwned, R: Runtime>(
    app: &AppHandle<R>,
    method: &str,
    args: Value,
) -> Result<T, Refusal> {
    let value = crate::answer(
        app,
        &Request::Call {
            method: method.to_string(),
            args,
        },
    )
    .await;
    decode(value)
}

/// La réponse, décodée par la famille. Une forme qui ne décode pas est un refus du **pont**,
/// pas une réponse de l'appareil : c'est la distinction que `internal` seul effaçait.
fn decode<T: DeserializeOwned>(value: Value) -> Result<T, Refusal> {
    match serde_json::from_value::<T>(value.clone()) {
        Ok(answer) => Ok(answer),
        Err(_) => Err(refusal_of(&value)),
    }
}

/// Le refus du pont, classé par le code qu'il porte.
fn refusal_of(value: &Value) -> Refusal {
    match value.get("code").and_then(Value::as_str) {
        Some("not_supported") => Refusal::NotSupported,
        Some("missing_argument") => Refusal::MissingArgument(
            value
                .get("missing")
                .and_then(Value::as_array)
                .map(|keys| {
                    keys.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
        ),
        Some("timeout") => Refusal::Timeout,
        _ => Refusal::Internal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::families::camera_mic::CaptureError;
    use crate::families::face_speech::SpeechRefusal;

    // ---- Les arguments, vérifiés sans téléphone ---------------------------------------

    #[test]
    fn a_stream_asks_for_audio_only_when_the_host_listens() {
        let (textes, sons) = (canal(partiel_lu, |_| {}), canal(partiel_lu, |_| {}));
        let sans = args_de_parole(None, &textes, None).unwrap();
        assert_eq!(
            sans,
            json!({ "channel": textes }),
            "no other key: nothing is copied"
        );
        let avec = args_de_parole(Some("fr-FR"), &textes, Some(&sons)).unwrap();
        assert_eq!(
            avec,
            json!({ "channel": textes, "audio": sons, "locale": "fr-FR" })
        );
        assert_ne!(
            avec["channel"], avec["audio"],
            "text and audio never share a channel"
        );
        assert_eq!(
            args_de_parole(Some("français"), &textes, None),
            Err(Refusal::Locale)
        );
    }

    #[test]
    fn a_channel_hands_over_what_it_can_read_and_drops_the_rest() {
        let recues = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let garde = recues.clone();
        let sons = canal(
            |message| SpeechAudio::depuis_le_fil(&message),
            move |tranche| garde.lock().unwrap().push(tranche),
        );
        let tranche = json!({"capture": 2, "taux": 16_000, "debut": 4_000, "pcm": "AQD//w=="});
        sons.send(json!({ "texte": "pas du son", "final": false }))
            .unwrap();
        sons.send(tranche).unwrap();
        assert_eq!(
            *recues.lock().unwrap(),
            [SpeechAudio {
                capture: 2,
                taux: 16_000,
                debut: 4_000,
                echantillons: vec![1, -1],
            }]
        );
    }

    #[test]
    fn a_recording_bound_is_clamped_into_the_family_range() {
        // Une borne de zéro milliseconde n'est pas un enregistrement : même défaut que le
        // natif, même correction, à un seul endroit.
        assert_eq!(recording_args(0), json!({ "max_ms": 500 }));
        assert_eq!(recording_args(15_000), json!({ "max_ms": 15_000 }));
        assert_eq!(recording_args(u32::MAX), json!({ "max_ms": 60_000 }));
    }

    #[test]
    fn a_transcription_bound_is_refused_not_clamped() {
        // Contrairement à l'enregistrement : demander une transcription non bornée est un
        // défaut à voir, pas une intention qu'on devine.
        assert_eq!(
            transcription_args("/tmp/a.m4a", None, 0),
            Err(Refusal::Seconds)
        );
        assert_eq!(
            transcription_args("/tmp/a.m4a", None, 61),
            Err(Refusal::Seconds)
        );
        assert_eq!(
            transcription_args("/tmp/a.m4a", None, 60),
            Ok(json!({ "path": "/tmp/a.m4a", "max_seconds": 60 }))
        );
    }

    #[test]
    fn an_empty_path_is_refused_before_the_native_side() {
        assert_eq!(transcription_args("", None, 30), Err(Refusal::Path));
        assert_eq!(transcription_args("   ", None, 30), Err(Refusal::Path));
    }

    #[test]
    fn a_named_locale_is_checked_and_an_absent_one_stays_absent() {
        assert_eq!(
            transcription_args("/tmp/a.m4a", Some("fr-FR"), 30),
            Ok(json!({ "path": "/tmp/a.m4a", "max_seconds": 30, "locale": "fr-FR" }))
        );
        assert_eq!(
            transcription_args("/tmp/a.m4a", Some("français"), 30),
            Err(Refusal::Locale)
        );
        // Absente : le natif prend la langue de l'appareil, lui seul la connaît.
        let args = transcription_args("/tmp/a.m4a", None, 30).unwrap();
        assert!(args.get("locale").is_none());
    }

    // ---- Le décodage, sur les formes que le natif envoie vraiment ---------------------

    #[test]
    fn a_recording_answer_decodes_into_the_family_type() {
        let recording = decode::<CaptureReply>(json!({ "kind": "recording", "max_ms": 60_000 }));
        assert_eq!(recording, Ok(CaptureReply::Recording { max_ms: 60_000 }));

        let audio = decode::<CaptureReply>(json!({
            "kind": "audio",
            "path": "/var/mobile/Containers/Data/Application/X/tmp/atelier-1.m4a",
            "bytes": 42_000,
            "duration_ms": 12_000,
        }));
        assert!(matches!(audio, Ok(CaptureReply::Audio(_))));
    }

    #[test]
    fn a_family_refusal_keeps_the_familys_word() {
        // `unavailable` = un enregistrement tourne déjà. C'est une réponse de l'appareil, pas
        // une panne du pont : elle doit rester dans le type de la famille.
        assert_eq!(
            decode::<CaptureReply>(json!({ "kind": "error", "code": "unavailable" })),
            Ok(CaptureReply::Error {
                code: CaptureError::Unavailable
            })
        );
        assert_eq!(
            decode::<FaceSpeechReply>(json!({ "kind": "speech_refused", "code": "too_long" })),
            Ok(FaceSpeechReply::SpeechRefused {
                code: SpeechRefusal::TooLong,
                locale: None,
                on_device_locales: None,
                cause_domain: None,
                cause_code: None,
                cause_description: None,
                file_bytes: None,
                recognizer_locale: None,
            })
        );
    }

    #[test]
    fn a_transcript_answer_decodes() {
        assert_eq!(
            decode::<FaceSpeechReply>(json!({
                "kind": "speech_transcript",
                "text": "note vocale",
            })),
            Ok(FaceSpeechReply::SpeechTranscript {
                text: "note vocale".into()
            })
        );
    }

    #[test]
    fn a_bridge_refusal_is_named_instead_of_becoming_internal() {
        // Le défaut que ce module évite : `internal` pour trois causes différentes.
        assert_eq!(
            decode::<FaceSpeechReply>(json!({ "kind": "error", "code": "not_supported" })),
            Err(Refusal::NotSupported)
        );
        assert_eq!(
            decode::<CaptureReply>(json!({
                "kind": "error",
                "code": "missing_argument",
                "missing": ["max_ms", "quality"],
            })),
            Err(Refusal::MissingArgument(vec![
                "max_ms".to_string(),
                "quality".to_string()
            ]))
        );
        assert_eq!(
            decode::<FaceSpeechReply>(json!({ "kind": "error", "code": "timeout" })),
            Err(Refusal::Timeout)
        );
        // Une forme qu'on ne sait pas nommer n'est pas devinée.
        assert_eq!(
            decode::<FaceSpeechReply>(json!({ "kind": "quelque_chose" })),
            Err(Refusal::Internal)
        );
    }

    #[test]
    fn the_bridge_timeout_decodes_for_a_recording_because_the_family_has_the_word() {
        // `CaptureError::Timeout` existe : la réponse du pont et celle du natif disent la même
        // chose, et la famille garde son mot. Pour la parole, il n'y a pas d'équivalent, donc
        // c'est un refus du pont — les deux lectures sont honnêtes, et aucune n'invente un mot.
        assert_eq!(
            decode::<CaptureReply>(json!({ "kind": "error", "code": "timeout" })),
            Ok(CaptureReply::Error {
                code: CaptureError::Timeout
            })
        );
    }
}
