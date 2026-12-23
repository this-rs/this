//! The Face ID and speech-recognition family: the pure part, checked on the host.
//!
//! Face ID is an authentication of one action, not an identity read: the native side answers
//! a verdict and nothing else. [`FaceIdVerdict`] has two values, and [`FaceSpeechReply`] refuses
//! unknown fields, so a native answer that tried to carry biometric data would not decode.
//!
//! Speech is the transcription of one audio file the app already holds, bounded in duration and
//! run on device only. The microphone is another family and is not here.
//!
//! No Tauri, no native code: the wire answers and the argument checks, tested without a phone.

use serde::{Deserialize, Serialize};
use this_platform::device_bridge::PermissionState;

use crate::wire::base64_bytes;

/// Longest motif the system shows for a Face ID confirmation, in Unicode scalars.
pub const FACE_ID_REASON_MAX: usize = 120;
/// Shortest and longest audio file accepted, in seconds.
pub const SPEECH_SECONDS_MIN: u32 = 1;
pub const SPEECH_SECONDS_MAX: u32 = 60;

/// The verdict of a Face ID confirmation. Nothing else comes back: no template, no match score.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaceIdVerdict {
    Granted,
    /// Refused, cancelled, failed, locked out, or no usable biometry: all the same answer.
    NotAuthorized,
}

/// The biometry the device offers, read without prompting the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Biometry {
    FaceId,
    TouchId,
    /// No biometry usable right now.
    #[serde(rename = "none")]
    NoBiometry,
}

/// Why a speech transcription was not run, or did not answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeechRefusal {
    /// The recognizer cannot run on the device for this language. There is no server fallback.
    /// This is the macOS path (and any platform without the locale cascade); iOS answers the
    /// richer [`SpeechRefusal::UnsupportedLocale`] instead.
    Unsupported,
    /// The cascade of locales — the asked one, then the device's preferred languages, then
    /// `en-US` — found none that the device can transcribe on device. The refusal names the
    /// locale the cascade tried first and the on-device locales the device does serve.
    UnsupportedLocale,
    NotAuthorized,
    /// The speech permission was already denied (or restricted) at the system level, so a
    /// prompt would show nothing: the person must allow it in Settings. Distinct from
    /// [`SpeechRefusal::NotAuthorized`], which is a refusal on the prompt that was just shown.
    Denied,
    /// The file is longer than the bound the caller asked for.
    TooLong,
    /// The file is outside the app's container, or cannot be read as audio.
    Unreadable,
    /// The file exists and no bytes of audio came out of it: nothing to transcribe. Named
    /// rather than left to the engine, which answered a failure indistinguishable from a dead
    /// service (measured on an iPhone, 01/12/2026). Carries `file_bytes`.
    EmptyAudio,
    /// The recognizer exists but the service does not answer right now (`isAvailable == false`).
    /// Nothing was attempted, so there is no error to quote — and retrying is the right answer.
    Unavailable,
    /// The service answered, then the recognition task failed. Distinct from
    /// [`SpeechRefusal::Unavailable`], which never got as far as a task. Carries the raw cause
    /// (`cause_domain`, `cause_code`, `cause_description`).
    RecognitionFailed,
    Timeout,
}

/// Every answer the native side sends for this family, tagged by `kind`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FaceSpeechReply {
    /// `state` est ce que lit le pont pour `Request::Status { FaceId }`. Il est arrivé APRÈS
    /// `biometry` (mesuré le 13/11/2026 : sans lui, `faceIdStatus` se lisait toujours
    /// `unsupported`) et reste facultatif pour qu'un natif plus ancien décode encore.
    FaceIdBiometry {
        #[serde(default)]
        state: Option<this_platform::device_bridge::PermissionState>,
        biometry: Biometry,
    },
    FaceId {
        verdict: FaceIdVerdict,
    },
    SpeechStatus {
        state: PermissionState,
    },
    SpeechTranscript {
        text: String,
    },
    SpeechRefused {
        code: SpeechRefusal,
        /// The locale the cascade tried first when it ran out of on-device candidates: the one
        /// asked, otherwise the device's first preferred language. Carried only by
        /// `unsupported_locale`; absent from the other codes and from an older native.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        locale: Option<String>,
        /// The locales the device can transcribe on device, in identifier form. Carried only by
        /// `unsupported_locale`, so the person knows what she can ask for.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on_device_locales: Option<Vec<String>>,
        /// The domain of the `NSError` the engine answered with (`kAFAssistantErrorDomain`,
        /// `SFSpeechErrorDomain`, `NSCocoaErrorDomain`…). Absent when no error was received:
        /// `unavailable` never has one, because nothing was attempted.
        ///
        /// These five fields exist because a refusal without its cause is a refusal one has to
        /// rediscover on every attempt: « la reconnaissance vocale ne répond pas maintenant »
        /// was the fourth message of one single failure that never named its reason.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cause_domain: Option<String>,
        /// The numeric code of that error inside its domain. Zero is a real code, hence an
        /// `Option`: `None` means « no error », not « error zero ».
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cause_code: Option<i64>,
        /// The error's `localizedDescription`, verbatim. No interpretation.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cause_description: Option<String>,
        /// The size of the file in bytes, measured before the engine was called.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file_bytes: Option<u64>,
        /// The locale of the recognizer the cascade actually picked — not necessarily the one
        /// that was asked for.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        recognizer_locale: Option<String>,
    },
    /// Une commande de flux de parole a été acceptée : le flux tourne, ou s'est arrêté.
    SpeechStream {
        state: SpeechStreamState,
    },
}

/// L'état d'un flux de parole, comme le natif le dit (`speech_stream_start` /
/// `speech_stream_stop`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeechStreamState {
    Started,
    Stopped,
}

/// Un résultat partiel de la reconnaissance en flux, porté par le canal natif.
///
/// `texte` est le meilleur énoncé reconnu jusqu'ici ; `finale` dit si c'est le dernier. Un
/// partiel (`finale: false`) arrive en continu pendant que la personne parle ; le dernier
/// (`finale: true`) arrive à l'arrêt, ou quand le moteur a conclu.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeechPartial {
    pub texte: String,
    #[serde(rename = "final")]
    pub finale: bool,
    /// Pourquoi le moteur a clos de lui-même une capture qui ne rendait plus de son
    /// (`capture_muette`, `moteur_arrete`). Absente d'un final ordinaire.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
}

/// Une tranche du son que le reconnaisseur entend, pour l'hôte qui l'a demandée (iOS) : PCM
/// 16 bits, une voie, à la fréquence du micro.
///
/// Les positions comptent les frames depuis l'ouverture de `capture`. Le réarmement ordinaire de
/// la reconnaissance sur le même micro ne crée pas de trou. Sans écouteur, ou si un tampon est
/// illisible, la position suivante conserve le trou ; un changement de fréquence ne mélange jamais
/// deux fréquences dans une même tranche. Un moteur rouvert est une nouvelle captation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpeechAudio {
    pub capture: u64,
    /// Échantillons par seconde.
    pub taux: u32,
    /// Position du premier échantillon depuis l'ouverture de cette captation.
    pub debut: u64,
    pub echantillons: Vec<i16>,
}

impl SpeechAudio {
    /// Une tranche dure un quart de seconde ; au-delà de deux secondes, ce n'en est pas une.
    const SECONDES_MAX: usize = 2;

    /// La tranche telle que `SpeechStream.deliver` l'écrit. Hors contrat : `None`, jamais une
    /// tranche réparée, dont les positions mentiraient.
    pub fn depuis_le_fil(valeur: &serde_json::Value) -> Option<Self> {
        let entier = |cle: &str| valeur.get(cle).and_then(serde_json::Value::as_u64);
        let taux = u32::try_from(entier("taux")?).ok()?;
        let octets = base64_bytes(valeur.get("pcm")?.as_str()?)?;
        if !(8_000..=192_000).contains(&taux)
            || !octets.len().is_multiple_of(2)
            || octets.len() / 2 > taux as usize * Self::SECONDES_MAX
        {
            return None;
        }
        Some(Self {
            capture: entier("capture")?,
            taux,
            debut: entier("debut")?,
            echantillons: octets
                .chunks_exact(2)
                .map(|paire| i16::from_le_bytes([paire[0], paire[1]]))
                .collect(),
        })
    }
}

/// An argument refused before the native side is touched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    Reason,
    Locale,
    Seconds,
}

/// The motif for a Face ID confirmation: trimmed, non-empty, at most [`FACE_ID_REASON_MAX`]
/// characters, with no control character. Refused rather than cut, so the person reads what the
/// app wrote. The content itself must carry no personal data: this checks shape, not meaning.
pub fn check_reason(reason: &str) -> Result<&str, Invalid> {
    let trimmed = reason.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > FACE_ID_REASON_MAX
        || trimmed.chars().any(char::is_control)
    {
        return Err(Invalid::Reason);
    }
    Ok(trimmed)
}

/// A language tag in the simple BCP 47 form the recognizer takes: a 2- or 3-letter lowercase
/// language, optionally followed by a 2-letter uppercase region (`fr`, `fr-FR`, `en-US`).
/// Scripts, variants and extensions are refused: the accepted set is closed on purpose.
pub fn check_locale(tag: &str) -> Result<&str, Invalid> {
    let (language, region) = match tag.split_once('-') {
        Some((language, region)) => (language, Some(region)),
        None => (tag, None),
    };
    let language_ok =
        (2..=3).contains(&language.len()) && language.bytes().all(|b| b.is_ascii_lowercase());
    let region_ok =
        region.is_none_or(|r| r.len() == 2 && r.bytes().all(|b| b.is_ascii_uppercase()));
    if language_ok && region_ok {
        Ok(tag)
    } else {
        Err(Invalid::Locale)
    }
}

/// The longest transcription the caller asks for, in seconds. Refused when outside the bounds,
/// not clamped: a caller asking for an empty or unbounded transcription has a bug to see.
pub fn check_seconds(seconds: u32) -> Result<u32, Invalid> {
    if (SPEECH_SECONDS_MIN..=SPEECH_SECONDS_MAX).contains(&seconds) {
        Ok(seconds)
    } else {
        Err(Invalid::Seconds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // What the Swift side sends, byte for byte (ios/Sources/face_id.swift, speech.swift).

    #[test]
    fn an_audio_slice_out_of_contract_is_dropped_not_repaired() {
        let tranche = |cle: &str, valeur: serde_json::Value| {
            let mut fil = serde_json::json!({
                "capture": 1, "taux": 48_000, "debut": 12_000, "pcm": "AIABAP9/"
            });
            fil[cle] = valeur;
            SpeechAudio::depuis_le_fil(&fil)
        };
        let lue = tranche("debut", 12_000.into()).unwrap();
        assert_eq!(
            lue.echantillons,
            [i16::MIN, 1, i16::MAX],
            "little-endian, signed"
        );
        // Le code Swift écrit ces quatre clés, et rien d'autre ne porte une tranche.
        for (cle, valeur) in [
            ("taux", 4_000.into()),
            ("taux", 400_000.into()),
            ("debut", (-1).into()),
            ("capture", serde_json::Value::Null),
            ("pcm", "AIAB".into()), // trois octets : un échantillon coupé en deux
            ("pcm", "pas du base64".into()),
        ] {
            assert_eq!(tranche(cle, valeur.clone()), None, "{cle} = {valeur}");
        }
        let trop = "AAAA".repeat(8_000 * 2 * 2 / 3 + 4);
        let longue = serde_json::json!({ "capture": 1, "taux": 8_000, "debut": 0, "pcm": trop });
        assert_eq!(
            SpeechAudio::depuis_le_fil(&longue),
            None,
            "plus de deux secondes"
        );
    }

    /// Un refus sans aucun champ facultatif : exactement la forme qu'un natif plus ancien
    /// envoie, et celle qu'un refus sans cause reçoit encore.
    fn refused(code: SpeechRefusal) -> FaceSpeechReply {
        FaceSpeechReply::SpeechRefused {
            code,
            locale: None,
            on_device_locales: None,
            cause_domain: None,
            cause_code: None,
            cause_description: None,
            file_bytes: None,
            recognizer_locale: None,
        }
    }

    #[test]
    fn face_id_biometry_decodes_into_the_contract() {
        for (wire, biometry) in [
            ("face_id", Biometry::FaceId),
            ("touch_id", Biometry::TouchId),
            ("none", Biometry::NoBiometry),
        ] {
            let json = format!(r#"{{"kind":"face_id_biometry","biometry":"{wire}"}}"#);
            let reply: FaceSpeechReply = serde_json::from_str(&json).unwrap();
            assert_eq!(
                reply,
                FaceSpeechReply::FaceIdBiometry {
                    state: None,
                    biometry
                },
                "{wire}"
            );
        }
    }

    #[test]
    fn a_face_id_verdict_is_granted_or_not_authorized_and_nothing_else() {
        let granted: FaceSpeechReply =
            serde_json::from_str(r#"{"kind":"face_id","verdict":"granted"}"#).unwrap();
        assert_eq!(
            granted,
            FaceSpeechReply::FaceId {
                verdict: FaceIdVerdict::Granted
            }
        );
        let refused: FaceSpeechReply =
            serde_json::from_str(r#"{"kind":"face_id","verdict":"not_authorized"}"#).unwrap();
        assert_eq!(
            refused,
            FaceSpeechReply::FaceId {
                verdict: FaceIdVerdict::NotAuthorized
            }
        );
        assert!(
            serde_json::from_str::<FaceSpeechReply>(r#"{"kind":"face_id","verdict":"matched"}"#)
                .is_err()
        );
    }

    #[test]
    fn a_face_id_answer_carrying_biometric_data_is_refused() {
        // The contract carries a verdict only. Any extra field, a template or a score, is an
        // error, never silently dropped.
        for json in [
            r#"{"kind":"face_id","verdict":"granted","template":"AAEC"}"#,
            r#"{"kind":"face_id","verdict":"granted","score":0.97}"#,
            r#"{"kind":"face_id_biometry","biometry":"face_id","image":"AAEC"}"#,
        ] {
            assert!(
                serde_json::from_str::<FaceSpeechReply>(json).is_err(),
                "{json}"
            );
        }
    }

    #[test]
    fn an_unknown_biometry_is_refused_not_guessed() {
        assert!(
            serde_json::from_str::<FaceSpeechReply>(
                r#"{"kind":"face_id_biometry","biometry":"optic_id"}"#
            )
            .is_err()
        );
    }

    #[test]
    fn speech_status_uses_the_permission_states() {
        for (wire, state) in [
            ("granted", PermissionState::Granted),
            ("denied", PermissionState::Denied),
            ("prompt", PermissionState::Prompt),
        ] {
            let json = format!(r#"{{"kind":"speech_status","state":"{wire}"}}"#);
            let reply: FaceSpeechReply = serde_json::from_str(&json).unwrap();
            assert_eq!(reply, FaceSpeechReply::SpeechStatus { state }, "{wire}");
        }
    }

    #[test]
    fn a_transcript_decodes_as_its_text() {
        let reply: FaceSpeechReply =
            serde_json::from_str(r#"{"kind":"speech_transcript","text":"bonjour le monde"}"#)
                .unwrap();
        assert_eq!(
            reply,
            FaceSpeechReply::SpeechTranscript {
                text: "bonjour le monde".into()
            }
        );
    }

    #[test]
    fn every_refusal_the_native_side_sends_is_a_known_code() {
        for (wire, code) in [
            ("unsupported", SpeechRefusal::Unsupported),
            ("unsupported_locale", SpeechRefusal::UnsupportedLocale),
            ("not_authorized", SpeechRefusal::NotAuthorized),
            ("denied", SpeechRefusal::Denied),
            ("too_long", SpeechRefusal::TooLong),
            ("unreadable", SpeechRefusal::Unreadable),
            ("empty_audio", SpeechRefusal::EmptyAudio),
            ("unavailable", SpeechRefusal::Unavailable),
            ("recognition_failed", SpeechRefusal::RecognitionFailed),
            ("timeout", SpeechRefusal::Timeout),
        ] {
            let json = format!(r#"{{"kind":"speech_refused","code":"{wire}"}}"#);
            let reply: FaceSpeechReply = serde_json::from_str(&json).unwrap();
            assert_eq!(reply, refused(code), "{wire}");
        }
    }

    #[test]
    fn an_unsupported_locale_names_the_locale_and_the_on_device_set() {
        let reply: FaceSpeechReply = serde_json::from_str(
            r#"{"kind":"speech_refused","code":"unsupported_locale","locale":"en-FR","on_device_locales":["fr-FR","en-US"]}"#,
        )
        .unwrap();
        assert_eq!(
            reply,
            FaceSpeechReply::SpeechRefused {
                code: SpeechRefusal::UnsupportedLocale,
                locale: Some("en-FR".into()),
                on_device_locales: Some(vec!["fr-FR".into(), "en-US".into()]),
                cause_domain: None,
                cause_code: None,
                cause_description: None,
                file_bytes: None,
                recognizer_locale: None,
            }
        );
    }

    /// **La cause brute du moteur traverse le contrat.** C'est le livrable du 01/12/2026 : le
    /// natif jetait l'`NSError` (`if error != nil`), donc le domaine, le code et la phrase du
    /// système mouraient avec elle et le refus ne pouvait plus rien dire.
    #[test]
    fn a_failed_recognition_carries_the_raw_cause_of_the_engine() {
        let reply: FaceSpeechReply = serde_json::from_str(
            r#"{"kind":"speech_refused","code":"recognition_failed","cause_domain":"kAFAssistantErrorDomain","cause_code":1101,"cause_description":"The operation could not be completed. (kAFAssistantErrorDomain error 1101.)","file_bytes":41234,"recognizer_locale":"fr-FR"}"#,
        )
        .unwrap();
        assert_eq!(
            reply,
            FaceSpeechReply::SpeechRefused {
                code: SpeechRefusal::RecognitionFailed,
                locale: None,
                on_device_locales: None,
                cause_domain: Some("kAFAssistantErrorDomain".into()),
                cause_code: Some(1101),
                cause_description: Some(
                    "The operation could not be completed. (kAFAssistantErrorDomain error 1101.)"
                        .into()
                ),
                file_bytes: Some(41_234),
                recognizer_locale: Some("fr-FR".into()),
            }
        );
    }

    /// Zéro est un code d'erreur valide : il ne doit pas se confondre avec « pas de code ».
    #[test]
    fn a_cause_code_of_zero_is_carried_not_read_as_absent() {
        let reply: FaceSpeechReply = serde_json::from_str(
            r#"{"kind":"speech_refused","code":"recognition_failed","cause_domain":"SFSpeechErrorDomain","cause_code":0}"#,
        )
        .unwrap();
        match reply {
            FaceSpeechReply::SpeechRefused {
                code, cause_code, ..
            } => {
                assert_eq!(code, SpeechRefusal::RecognitionFailed);
                assert_eq!(cause_code, Some(0));
            }
            other => panic!("un refus attendu, pas {other:?}"),
        }
    }

    /// Un fichier vide est nommé, et pas confondu avec une panne du service : c'est la
    /// confusion que `unavailable` faisait, et elle coûtait trois jours de diagnostic.
    #[test]
    fn an_empty_file_is_named_rather_than_reported_as_a_service_failure() {
        let reply: FaceSpeechReply = serde_json::from_str(
            r#"{"kind":"speech_refused","code":"empty_audio","file_bytes":0}"#,
        )
        .unwrap();
        match reply {
            FaceSpeechReply::SpeechRefused {
                code, file_bytes, ..
            } => {
                assert_eq!(code, SpeechRefusal::EmptyAudio);
                assert_eq!(file_bytes, Some(0));
            }
            other => panic!("un refus attendu, pas {other:?}"),
        }
    }

    /// Les champs facultatifs ne s'écrivent pas quand ils sont nuls : un refus sans cause garde
    /// exactement la forme d'avant, et un pont plus ancien le lit tel quel.
    #[test]
    fn a_refusal_without_a_cause_is_written_exactly_as_before() {
        let value = serde_json::to_value(refused(SpeechRefusal::Unavailable)).unwrap();
        assert_eq!(
            value,
            serde_json::json!({ "kind": "speech_refused", "code": "unavailable" })
        );
    }

    #[test]
    fn an_unknown_kind_is_refused_not_guessed() {
        assert!(
            serde_json::from_str::<FaceSpeechReply>(r#"{"kind":"camera","frames":[]}"#).is_err()
        );
    }

    #[test]
    fn a_reason_is_trimmed_and_kept() {
        assert_eq!(
            check_reason("  Confirmer le virement  "),
            Ok("Confirmer le virement")
        );
    }

    #[test]
    fn an_empty_or_blank_reason_is_refused() {
        assert_eq!(check_reason(""), Err(Invalid::Reason));
        assert_eq!(check_reason("   \n\t "), Err(Invalid::Reason));
    }

    #[test]
    fn a_reason_is_bounded_in_characters_not_bytes() {
        let at_the_limit = "é".repeat(FACE_ID_REASON_MAX);
        assert_eq!(check_reason(&at_the_limit), Ok(at_the_limit.as_str()));
        let over = "é".repeat(FACE_ID_REASON_MAX + 1);
        assert_eq!(check_reason(&over), Err(Invalid::Reason));
    }

    #[test]
    fn a_reason_with_a_control_character_is_refused() {
        assert_eq!(check_reason("ligne 1\nligne 2"), Err(Invalid::Reason));
        assert_eq!(check_reason("nul\u{0}"), Err(Invalid::Reason));
    }

    #[test]
    fn the_simple_bcp47_locales_are_accepted() {
        for tag in ["fr", "fr-FR", "en-US", "de", "pt-BR"] {
            assert_eq!(check_locale(tag), Ok(tag), "{tag}");
        }
    }

    #[test]
    fn a_locale_outside_the_simple_form_is_refused() {
        for bad in [
            "",
            "FR",
            "fr_FR",
            "fr-fr",
            "english",
            "f",
            "fr-",
            "fr-FRA",
            "zh-Hant-TW",
            "fr-FR-x",
        ] {
            assert_eq!(check_locale(bad), Err(Invalid::Locale), "{bad:?}");
        }
    }

    #[test]
    fn the_transcription_duration_is_refused_outside_its_bounds() {
        assert_eq!(check_seconds(0), Err(Invalid::Seconds));
        assert_eq!(check_seconds(61), Err(Invalid::Seconds));
        assert_eq!(check_seconds(SPEECH_SECONDS_MIN), Ok(SPEECH_SECONDS_MIN));
        assert_eq!(check_seconds(SPEECH_SECONDS_MAX), Ok(SPEECH_SECONDS_MAX));
    }

    /// Le champ que le pont lit. Sans lui, une capacité que l'appareil a se lit `unsupported` :
    /// c'est exactement ce qui est arrivé à Face ID sur un iPhone 16 Pro Max (13/11/2026).
    #[test]
    fn a_biometry_answer_carries_the_state_the_bridge_reads() {
        let reply: FaceSpeechReply = serde_json::from_str(
            r#"{"kind":"face_id_biometry","state":"granted","biometry":"face_id"}"#,
        )
        .unwrap();
        assert_eq!(
            reply,
            FaceSpeechReply::FaceIdBiometry {
                state: Some(this_platform::device_bridge::PermissionState::Granted),
                biometry: Biometry::FaceId,
            }
        );
        let absent: FaceSpeechReply = serde_json::from_str(
            r#"{"kind":"face_id_biometry","state":"unsupported","biometry":"none"}"#,
        )
        .unwrap();
        assert_eq!(
            absent,
            FaceSpeechReply::FaceIdBiometry {
                state: Some(this_platform::device_bridge::PermissionState::Unsupported),
                biometry: Biometry::NoBiometry,
            }
        );
    }

    #[test]
    fn a_speech_stream_answer_decodes_into_started_or_stopped() {
        for (wire, state) in [
            ("started", SpeechStreamState::Started),
            ("stopped", SpeechStreamState::Stopped),
        ] {
            let json = format!(r#"{{"kind":"speech_stream","state":"{wire}"}}"#);
            let reply: FaceSpeechReply = serde_json::from_str(&json).unwrap();
            assert_eq!(reply, FaceSpeechReply::SpeechStream { state }, "{wire}");
        }
    }

    #[test]
    fn a_speech_partial_decodes_its_text_and_its_final_flag() {
        // Le contrat du canal natif : `{"texte":…,"final":false}` en continu, `final:true` en
        // dernier. Le champ `final` est réservé (mot-clé Rust) d'où `finale` côté Rust.
        let partial: SpeechPartial =
            serde_json::from_str(r#"{"texte":"bonjour","final":false}"#).unwrap();
        assert_eq!(
            partial,
            SpeechPartial {
                texte: "bonjour".into(),
                finale: false,
                cause: None,
            }
        );
        let fin: SpeechPartial =
            serde_json::from_str(r#"{"texte":"bonjour le monde","final":true}"#).unwrap();
        assert_eq!(
            fin,
            SpeechPartial {
                texte: "bonjour le monde".into(),
                finale: true,
                cause: None,
            }
        );
        assert!(serde_json::from_str::<SpeechPartial>(r#"{"texte":"x"}"#).is_err());
    }
}
