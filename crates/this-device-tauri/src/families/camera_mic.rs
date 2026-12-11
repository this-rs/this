//! The camera and microphone family: the permission state of the two capabilities, the request
//! that asks the person for them, and — since the audit of 08/11/2026 — the capture itself.
//!
//! Before that audit, "camera" and "microphone" meant the permission and nothing else: an app
//! that could ask for the camera and never take a picture. The bridge now carries one photo and
//! one bounded audio recording, with the bounds checked HERE: a capture is expensive, and a
//! bound that only lives in a unit test bounds nothing.
//!
//! Not reachable from a webview: a request shows the system prompt, so a caller must pass the
//! consent gate ([`this_platform::device_bridge::gate`]) first.

use serde::{Deserialize, Serialize};
use this_platform::capability::Capability;

/// The native method that reads the state, without prompting the person.
pub const STATUS_METHOD: &str = "captureStatus";
/// The native method that asks the person for the permission if it is not decided yet.
pub const REQUEST_METHOD: &str = "captureRequest";

/// A capability of this family. Serialized as the catalogue names it (`"camera"`,
/// `"microphone"`), which is the word the native side reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureCapability {
    Camera,
    Microphone,
}

impl CaptureCapability {
    /// The catalogue capability this family covers.
    pub fn capability(self) -> Capability {
        match self {
            CaptureCapability::Camera => Capability::Camera,
            CaptureCapability::Microphone => Capability::Microphone,
        }
    }
}

/// The payload sent to [`STATUS_METHOD`] and [`REQUEST_METHOD`]: `{"capability": ...}`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureArgs {
    pub capability: CaptureCapability,
}

/// The smallest photo worth taking: below, the answer is a thumbnail, not a picture.
pub const PHOTO_PX_MIN: u32 = 64;
/// The largest side of a photo the bridge carries. Above, the base64 alone crosses several
/// megabytes of JSON for a detail nobody reads.
pub const PHOTO_PX_MAX: u32 = 4096;

/// Les bornes d'une vidéo : de 1 à 30 secondes, et un plus grand côté qui reste raisonnable.
pub const VIDEO_MS_MIN: u32 = 1_000;
pub const VIDEO_MS_MAX: u32 = 30_000;

/// Le délai d'une vidéo, borné. Une vidéo de trente secondes est déjà un fichier de plusieurs
/// mégaoctets : au-delà, ce n'est plus une capture, c'est un tournage.
pub fn checked_video(args: &serde_json::Value) -> (u32, u32) {
    let duration = args
        .get("duration_ms")
        .and_then(serde_json::Value::as_u64)
        .map(|ms| (ms as u32).clamp(VIDEO_MS_MIN, VIDEO_MS_MAX))
        .unwrap_or(VIDEO_MS_MIN * 5);
    let max_px = args
        .get("max_px")
        .and_then(serde_json::Value::as_u64)
        .map(|px| (px as u32).clamp(PHOTO_PX_MIN, PHOTO_PX_MAX))
        .unwrap_or(1280);
    (duration, max_px)
}

/// Une vidéo, écrite dans le dossier temporaire de l'app (le fichier, pas les octets).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Video {
    pub path: String,
    pub bytes: u64,
    pub duration_ms: u64,
}

/// The shortest recording. Below, the file is a click.
pub const RECORD_MS_MIN: u32 = 500;
/// The longest recording one call carries: a minute.
pub const RECORD_MS_MAX: u32 = 60_000;

/// The checked bounds of a photo: the largest side, and the JPEG quality.
///
/// Clamped rather than refused: the contract has no code for a silly quality, and the nearest
/// bound is what the caller meant. 0 would produce a black square, which is not a picture.
pub fn checked_photo(args: &serde_json::Value) -> (u32, f64) {
    let max_px = args
        .get("max_px")
        .and_then(serde_json::Value::as_u64)
        .map(|px| (px as u32).clamp(PHOTO_PX_MIN, PHOTO_PX_MAX))
        .unwrap_or(1280);
    let quality = args
        .get("quality")
        .and_then(serde_json::Value::as_f64)
        .map(|q| q.clamp(0.1, 1.0))
        .unwrap_or(0.8);
    (max_px, quality)
}

/// The checked bounds of a recording, in milliseconds.
pub fn checked_record(args: &serde_json::Value) -> u32 {
    args.get("max_ms")
        .and_then(serde_json::Value::as_u64)
        .map(|ms| (ms as u32).clamp(RECORD_MS_MIN, RECORD_MS_MAX))
        .unwrap_or(RECORD_MS_MAX)
}

/// One photo, as the native side sends it back. The bytes cross as base64 because they cross
/// JSON; the size is checked by the caller, not here.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Photo {
    pub data_base64: String,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
}

/// The native method that opens the system viewfinder: the person frames, shoots, or cancels.
pub const PICK_PHOTO_METHOD: &str = "cameraPickPhoto";

/// The most bytes a photo may weigh once decoded: the same bound as a picked image
/// ([`crate::families::photos::MAX_IMAGE_BYTES`]). Mirrored by `CameraPickBytes.maxImage` in
/// `ios/Sources/CameraPick.swift`: the native side shrinks below it, this side refuses above.
pub const SHOT_BYTES_MAX: u64 = crate::families::photos::MAX_IMAGE_BYTES;

/// One photo the person took, with the MIME type of its bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shot {
    pub mime: crate::families::photos::ImageMime,
    pub data_base64: String,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
}

/// What [`PICK_PHOTO_METHOD`] answers. `picked` with `items`, like `photosPick`; a cancel is
/// its own kind, because a viewfinder closed without a photo is an answer, not a failure.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PickPhotoReply {
    Picked { items: Vec<Shot> },
    Cancelled,
    Error { code: CaptureError },
}

/// Holds a native `cameraPickPhoto` answer to the contract before a caller sees it: one photo,
/// within [`SHOT_BYTES_MAX`]. Anything else is `internal` rather than a payload nobody bounded.
pub fn check_pick_reply(reply: serde_json::Value) -> serde_json::Value {
    let bounded = match serde_json::from_value::<PickPhotoReply>(reply.clone()) {
        Ok(PickPhotoReply::Picked { items }) => {
            matches!(items.as_slice(), [shot] if crate::families::files::decoded_len(&shot.data_base64)
                .is_some_and(|bytes| bytes <= SHOT_BYTES_MAX))
        }
        Ok(PickPhotoReply::Cancelled) => true,
        // Any error code passes through: the bridge's own (`not_supported`, `timeout`,
        // `missing_argument`) are not all in `CaptureError`.
        _ => reply.get("kind").and_then(serde_json::Value::as_str) == Some("error"),
    };
    if bounded {
        reply
    } else {
        serde_json::json!({ "kind": "error", "code": "internal" })
    }
}

/// One recording, already written to a file in the app's container.
///
/// The path, not the bytes: a minute of audio is a file, and the graph keeps facts, not
/// payloads. Whoever needs the content reads it through the document path.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Audio {
    pub path: String,
    pub bytes: u64,
    pub duration_ms: u64,
}

/// Every answer of the family after the permission pair, tagged by `kind`.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CaptureReply {
    Photo(Photo),
    Video(Video),
    Audio(Audio),
    /// A recording is running: it stops on `microphoneStop`, or alone at `max_ms`.
    Recording {
        max_ms: u32,
    },
    Error {
        code: CaptureError,
    },
}

/// Why a capture was refused or failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureError {
    /// The person has not granted the camera or the microphone.
    NotAuthorized,
    /// The microphone permission was already denied (or restricted) at the system level, so a
    /// prompt would show nothing: the person must allow it in Settings. Distinct from
    /// [`CaptureError::NotAuthorized`], which is a refusal on the prompt that was just shown.
    Denied,
    /// No camera, no microphone, or the system refuses the session.
    Unsupported,
    /// Already recording: one recording at a time, or the files would overlap.
    Unavailable,
    /// `microphoneStop` with nothing running: there is no file to hand back.
    NothingRecording,
    Timeout,
    Internal,
}

/// A snapshot drained from a continuous capture. The native file is borrowed until the
/// next read/stop (or the three-second lease expiry). Copy it before calling again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MicrophoneChunk {
    pub path: String,
    pub bytes: u64,
    pub sequence: u64,
    /// Sample position relative to this session, not a wall-clock timestamp.
    pub debut_ms: u64,
    pub duration_ms: u64,
}

/// Measured input, computed from the most recent PCM window. Bands are linear
/// amplitudes at 24 logarithmically spaced frequencies (80 Hz to min(8 kHz, Nyquist)).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MicrophoneSignal {
    pub debut_ms: u64,
    pub duree_ms: u64,
    pub rms: f32,
    pub bandes: [f32; 24],
}

/// Acoustic echo cancellation actually enabled by the capture implementation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MicrophoneAec {
    /// No acoustic echo cancellation. Energy alone must not trigger an interruption.
    None,
    /// The system echo canceller (Apple voice processing) is on: what the loudspeaker plays is
    /// removed from the capture by an adaptive filter. Residual echo is still possible.
    VoiceProcessing,
}

/// Responses of the continuous microphone primitive (currently macOS only).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
pub enum MicrophoneStreamReply {
    AudioStream {
        session: String,
        /// Monotone captured-frame count, unchanged when no new samples arrived.
        sequence: u64,
        running: bool,
        sample_rate: u32,
        aec: MicrophoneAec,
        signal: Option<MicrophoneSignal>,
        audio: Option<MicrophoneChunk>,
        /// Continuous recognition of the same capture, when requested at start: the unread
        /// finals in order, then the latest partial of the current utterance. Absent from
        /// the wire when empty.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        reconnaissance: Vec<MicrophoneRecognition>,
        /// Why recognition could not be opened (`not_authorized`, `unsupported`). The capture
        /// itself keeps running.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reconnaissance_refus: Option<String>,
    },
    Error {
        code: MicrophoneStreamError,
    },
}

/// One recognized word of an utterance. Offsets are relative to the start of the utterance.
/// The engine fills `confiance` on final results only (0 on a partial).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecognizedWord {
    pub texte: String,
    pub confiance: f32,
    pub debut_ms: u64,
    pub duree_ms: u64,
    #[serde(default)]
    pub alternatives: Vec<String>,
}

/// Why the engine ended an utterance without a result (often: no speech after it was
/// concluded). Verbatim from the system, so that a refusal says its cause.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecognitionRefusal {
    pub domain: String,
    pub code: i64,
    pub description: String,
}

/// One utterance of the continuous recognizer: a whole phrase, punctuated by the engine, with
/// its words. `enonce` numbers utterances within the capture session, from 1.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MicrophoneRecognition {
    pub enonce: u64,
    pub texte: String,
    pub finale: bool,
    #[serde(default)]
    pub segments: Vec<RecognizedWord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refus: Option<RecognitionRefusal>,
}

/// Named failures; overload never silently overwrites unread input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MicrophoneStreamError {
    NotAuthorized,
    Unsupported,
    Unavailable,
    SessionMismatch,
    InvalidArgument,
    Overloaded,
    Discontinuous,
    Expired,
    Timeout,
    Internal,
}

/// A caller-supplied generation token and a 500..6000 ms snapshot size. Tokens never
/// become paths; the native side creates its own private temporary directory.
pub fn checked_microphone_stream(session: &str, chunk_ms: u32) -> bool {
    !session.is_empty()
        && session.len() <= 64
        && session
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        && (500..=6000).contains(&chunk_ms)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use this_platform::device_bridge::{DeviceError, PermissionState, Reply};

    use super::*;

    #[test]
    fn stream_requires_a_bounded_generation_and_chunk() {
        assert!(checked_microphone_stream("capture-123", 2000));
        for token in ["", "../a", "a b", "é", &"a".repeat(65)] {
            assert!(!checked_microphone_stream(token, 2000));
        }
        for duration in [0, 499, 6001, u32::MAX] {
            assert!(!checked_microphone_stream("capture", duration));
        }
    }

    #[test]
    fn stream_payload_distinguishes_signal_from_a_drained_file() {
        let value = json!({"kind":"audio_stream", "session":"s1", "sequence":96000,
            "running":true, "sample_rate":48000, "aec":"none",
            "signal":{"debut_ms":1979,"duree_ms":21,"rms":0.125,"bandes":vec![0.0;24]},
            "audio":{"path":"/tmp/s.wav","bytes":192044,"sequence":1,"debut_ms":0,"duration_ms":2000}});
        let decoded: MicrophoneStreamReply = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(serde_json::to_value(decoded).unwrap(), value);
        let mut malformed = value;
        malformed["signal"]["bandes"] = json!([0.0]);
        assert!(serde_json::from_value::<MicrophoneStreamReply>(malformed).is_err());
    }

    #[test]
    fn recognition_rides_on_the_stream_reply_and_is_absent_when_not_requested() {
        let value = json!({"kind":"audio_stream", "session":"s1", "sequence":48000,
            "running":true, "sample_rate":48000, "aec":"none", "signal":null, "audio":null,
            "reconnaissance":[
                {"enonce":1, "texte":"Bonjour Alya.", "finale":true, "segments":[
                    {"texte":"Bonjour","confiance":0.5,"debut_ms":120,"duree_ms":410,"alternatives":["Bon jour"]},
                    {"texte":"Alya","confiance":0.25,"debut_ms":560,"duree_ms":380,"alternatives":["Alia","Aliya"]}]},
                {"enonce":2, "texte":"on parle d'obrain", "finale":false, "segments":[]},
                {"enonce":3, "texte":"", "finale":true, "segments":[],
                 "refus":{"domain":"kAFAssistantErrorDomain","code":1110,"description":"No speech detected"}}]});
        let decoded: MicrophoneStreamReply = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(serde_json::to_value(&decoded).unwrap(), value);
        let MicrophoneStreamReply::AudioStream {
            reconnaissance,
            reconnaissance_refus,
            ..
        } = decoded
        else {
            panic!("audio_stream attendu");
        };
        assert_eq!(reconnaissance.len(), 3);
        assert_eq!(
            reconnaissance[0].segments[1].alternatives,
            vec!["Alia", "Aliya"]
        );
        assert!(reconnaissance[2].refus.is_some());
        assert_eq!(reconnaissance_refus, None);

        // A capture opened without recognition answers exactly as before.
        let sans = json!({"kind":"audio_stream", "session":"s1", "sequence":0, "running":true,
            "sample_rate":48000, "aec":"none", "signal":null, "audio":null});
        let decoded: MicrophoneStreamReply = serde_json::from_value(sans.clone()).unwrap();
        assert_eq!(serde_json::to_value(decoded).unwrap(), sans);

        let refusee = json!({"kind":"audio_stream", "session":"s1", "sequence":0, "running":true,
            "sample_rate":48000, "aec":"none", "signal":null, "audio":null,
            "reconnaissance_refus":"not_authorized"});
        let decoded: MicrophoneStreamReply = serde_json::from_value(refusee).unwrap();
        assert!(
            matches!(decoded, MicrophoneStreamReply::AudioStream { reconnaissance_refus: Some(ref c), .. } if c == "not_authorized")
        );
    }

    #[test]
    fn the_payload_is_the_catalogue_name_of_the_capability() {
        let camera = serde_json::to_value(CaptureArgs {
            capability: CaptureCapability::Camera,
        })
        .unwrap();
        assert_eq!(camera, json!({"capability": "camera"}));

        let microphone = serde_json::to_value(CaptureArgs {
            capability: CaptureCapability::Microphone,
        })
        .unwrap();
        assert_eq!(microphone, json!({"capability": "microphone"}));
    }

    #[test]
    fn the_family_names_the_same_words_as_the_catalogue() {
        // A rename in the catalogue must not drift away from the native side.
        for (family, catalogue) in [
            (CaptureCapability::Camera, Capability::Camera),
            (CaptureCapability::Microphone, Capability::Microphone),
        ] {
            assert_eq!(family.capability(), catalogue);
            assert_eq!(
                serde_json::to_value(family).unwrap(),
                serde_json::to_value(catalogue).unwrap()
            );
        }
    }

    #[test]
    fn the_native_side_payload_decodes_into_the_family() {
        let args: CaptureArgs = serde_json::from_str(r#"{"capability":"camera"}"#).unwrap();
        assert_eq!(args.capability, CaptureCapability::Camera);
        let args: CaptureArgs = serde_json::from_str(r#"{"capability":"microphone"}"#).unwrap();
        assert_eq!(args.capability, CaptureCapability::Microphone);
    }

    #[test]
    fn a_capability_outside_the_family_is_refused() {
        // Gyroscope and location are not this family: refused, not guessed.
        for bad in [
            r#"{"capability":"gyroscope"}"#,
            r#"{"capability":"location"}"#,
            r#"{"capability":"Camera"}"#,
            r#"{}"#,
        ] {
            assert!(serde_json::from_str::<CaptureArgs>(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_state_answers_decode_into_the_contract() {
        for (wire, state) in [
            ("granted", PermissionState::Granted),
            ("denied", PermissionState::Denied),
            ("prompt", PermissionState::Prompt),
            ("unsupported", PermissionState::Unsupported),
        ] {
            let json = format!(r#"{{"kind":"status","state":"{wire}"}}"#);
            let reply: Reply = serde_json::from_str(&json).unwrap();
            assert_eq!(reply, Reply::Status { state }, "{wire}");
        }
    }

    #[test]
    fn an_unknown_capability_is_answered_as_not_supported() {
        let reply: Reply =
            serde_json::from_str(r#"{"kind":"error","code":"not_supported"}"#).unwrap();
        assert_eq!(
            reply,
            Reply::Error {
                code: DeviceError::NotSupported
            }
        );
    }

    #[test]
    fn the_request_answer_is_a_status_not_a_grant_of_its_own() {
        // The answer to a request is the state after the prompt, as a status: the family
        // sends no other shape.
        let value: Value = serde_json::to_value(Reply::Status {
            state: PermissionState::Denied,
        })
        .unwrap();
        assert_eq!(value, json!({"kind": "status", "state": "denied"}));
    }

    #[test]
    fn the_method_names_are_the_ones_the_native_side_exposes() {
        assert_eq!(STATUS_METHOD, "captureStatus");
        assert_eq!(REQUEST_METHOD, "captureRequest");
    }

    // ---- La capture elle-même ---------------------------------------------------------

    #[test]
    fn a_photo_keeps_its_bounds_in_the_native_range() {
        // Les bornes existent pour que la base64 ne traverse pas des mégaoctets de JSON pour
        // un détail que personne ne lit.
        assert_eq!(checked_photo(&json!({"max_px": 1})).0, PHOTO_PX_MIN);
        assert_eq!(checked_photo(&json!({"max_px": 1280})).0, 1280);
        assert_eq!(checked_photo(&json!({"max_px": 99_999})).0, PHOTO_PX_MAX);
        // Sans argument : le défaut documenté, pas zéro.
        assert_eq!(checked_photo(&json!({})), (1280, 0.8));
    }

    #[test]
    fn a_quality_of_zero_is_not_a_picture() {
        assert_eq!(checked_photo(&json!({"quality": 0.0})).1, 0.1);
        assert_eq!(checked_photo(&json!({"quality": 1.0})).1, 1.0);
        assert_eq!(checked_photo(&json!({"quality": 7.0})).1, 1.0);
    }

    #[test]
    fn a_recording_is_bounded_to_a_minute() {
        assert_eq!(checked_record(&json!({"max_ms": 1})), RECORD_MS_MIN);
        assert_eq!(checked_record(&json!({"max_ms": 5_000})), 5_000);
        assert_eq!(checked_record(&json!({"max_ms": 600_000})), RECORD_MS_MAX);
        // Un enregistrement de zéro milliseconde n'est pas un enregistrement.
        assert_eq!(checked_record(&json!({})), RECORD_MS_MAX);
    }

    // Ce que le natif envoie, octet pour octet. Une forme qui dérive est un `internal` muet.
    #[test]
    fn every_capture_answer_decodes() {
        let photo: CaptureReply = serde_json::from_str(
            r#"{"kind":"photo","data_base64":"/9j/4AAQ","width":1280,"height":960,"bytes":98000}"#,
        )
        .unwrap();
        assert_eq!(
            photo,
            CaptureReply::Photo(Photo {
                data_base64: "/9j/4AAQ".into(),
                width: 1280,
                height: 960,
                bytes: 98_000,
            })
        );

        let audio: CaptureReply = serde_json::from_str(
            r#"{"kind":"audio","path":"/var/mobile/Containers/Data/Application/X/tmp/note.m4a","bytes":42000,"duration_ms":12000}"#,
        )
        .unwrap();
        assert_eq!(
            audio,
            CaptureReply::Audio(Audio {
                path: "/var/mobile/Containers/Data/Application/X/tmp/note.m4a".into(),
                bytes: 42_000,
                duration_ms: 12_000,
            })
        );

        let running: CaptureReply =
            serde_json::from_str(r#"{"kind":"recording","max_ms":60000}"#).unwrap();
        assert_eq!(running, CaptureReply::Recording { max_ms: 60_000 });
    }

    #[test]
    fn a_photo_without_its_size_is_refused() {
        // Sans largeur ni hauteur, l'appelant ne peut pas savoir ce qu'il a reçu : la forme
        // est refusée plutôt que devinée.
        let brut = r#"{"kind":"photo","data_base64":"/9j/4AAQ","bytes":98000}"#;
        assert!(serde_json::from_str::<CaptureReply>(brut).is_err());
    }

    #[test]
    fn every_capture_error_code_is_the_contract_word() {
        for (code, texte) in [
            (CaptureError::NotAuthorized, "not_authorized"),
            (CaptureError::Denied, "denied"),
            (CaptureError::Unsupported, "unsupported"),
            (CaptureError::Unavailable, "unavailable"),
            (CaptureError::NothingRecording, "nothing_recording"),
            (CaptureError::Timeout, "timeout"),
            (CaptureError::Internal, "internal"),
        ] {
            let valeur = serde_json::to_value(CaptureReply::Error { code }).unwrap();
            assert_eq!(valeur, json!({"kind":"error","code":texte}));
        }
    }

    #[test]
    fn a_video_duration_stays_in_the_native_range() {
        assert_eq!(
            checked_video(&serde_json::json!({"duration_ms": 1})).0,
            VIDEO_MS_MIN
        );
        assert_eq!(
            checked_video(&serde_json::json!({"duration_ms": 600_000})).0,
            VIDEO_MS_MAX
        );
        assert_eq!(checked_video(&serde_json::json!({})).0, 5_000);
    }

    #[test]
    fn a_video_answer_decodes_with_its_path() {
        let video: CaptureReply = serde_json::from_str(
            r#"{"kind":"video","path":"/var/tmp/atelier-x.mov","bytes":4200000,"duration_ms":5000}"#,
        )
        .unwrap();
        assert_eq!(
            video,
            CaptureReply::Video(Video {
                path: "/var/tmp/atelier-x.mov".into(),
                bytes: 4_200_000,
                duration_ms: 5_000,
            })
        );
    }

    fn shot(data: String) -> serde_json::Value {
        serde_json::json!({
            "kind": "picked",
            "items": [{"mime": "image/jpeg", "data_base64": data,
                       "width": 1280, "height": 960, "bytes": 3}],
        })
    }

    #[test]
    fn a_shot_a_cancel_and_a_refusal_pass_through_unchanged() {
        for reply in [
            shot("YWJj".into()),
            serde_json::json!({"kind": "cancelled"}),
            serde_json::json!({"kind": "error", "code": "not_authorized"}),
            serde_json::json!({"kind": "error", "code": "denied"}),
            serde_json::json!({"kind": "error", "code": "not_supported"}),
        ] {
            assert_eq!(check_pick_reply(reply.clone()), reply);
        }
        assert_eq!(
            serde_json::to_value(PickPhotoReply::Cancelled).unwrap(),
            serde_json::json!({"kind": "cancelled"})
        );
    }

    #[test]
    fn an_over_bound_or_malformed_shot_is_refused() {
        let internal = serde_json::json!({"kind": "error", "code": "internal"});
        let heavy = "YWJj".repeat(SHOT_BYTES_MAX as usize / 3 + 1);
        for reply in [
            shot(heavy),
            serde_json::json!({"kind": "picked", "items": []}),
            serde_json::json!({"kind": "photo", "data_base64": "YWJj"}),
        ] {
            assert_eq!(check_pick_reply(reply), internal);
        }
    }
}
