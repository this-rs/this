//! Counter-examples for the generic authorization adapter, without an app or a device.
//!
//! Generic Request::Status may carry metadata; strict family calls must not. Source guards
//! cover the wiring which cannot be exercised on a Mac as an iOS/Linux runtime test.

use std::path::Path;

use serde_json::{Value, json};
use this_device_tauri::families::face_speech::FaceSpeechReply;
use this_platform::authorization::{normalize_status, project_status};
use this_platform::device_bridge::{DeviceError, PermissionState, Reply};
use this_platform::{Capability, Platform};

#[test]
fn native_errors_survive_the_rich_adapter_and_do_not_become_absence() {
    for (code, expected) in [
        ("timeout", DeviceError::Timeout),
        ("internal", DeviceError::Internal),
        ("unavailable", DeviceError::Unavailable),
        ("not_authorized", DeviceError::NotAuthorized),
        ("future_native_error", DeviceError::Internal),
    ] {
        let raw = json!({"kind":"error", "code":code, "detail":{"source":"native"}});
        let normalized = normalize_status(Capability::Camera, Platform::Ios, raw.clone());
        assert_eq!(
            normalized, raw,
            "{code}: the backend error must survive intact"
        );
        assert_eq!(project_status(&normalized), Reply::Error { code: expected });
        assert!(normalized.get("authorization").is_none());
    }
}

#[test]
fn future_permission_words_are_unknown_never_implicit_prompts_or_grants() {
    let normalized = normalize_status(
        Capability::Camera,
        Platform::Ios,
        json!({"kind":"status", "state":"a_future_os_state"}),
    );
    assert_eq!(normalized["state"], "unknown");
    assert_eq!(
        project_status(&normalized),
        Reply::Status {
            state: PermissionState::Unknown
        }
    );
    assert_eq!(
        normalized["authorization"]["native_state"],
        "a_future_os_state"
    );
}

#[test]
fn malformed_or_unrelated_payloads_do_not_invent_an_authorization() {
    for raw in [
        Value::Null,
        json!([]),
        json!({}),
        json!({"state":"granted"}),
        json!({"kind":"future_event", "state":"granted"}),
        json!({"kind":"status", "state":true}),
        json!({"kind":"status", "state":null}),
        json!({"kind":"status"}),
    ] {
        assert_eq!(
            project_status(&raw),
            Reply::Error {
                code: DeviceError::Internal
            },
            "raw: {raw}"
        );
        let normalized = normalize_status(Capability::Camera, Platform::Ios, raw.clone());
        assert_eq!(
            project_status(&normalized),
            Reply::Error {
                code: DeviceError::Internal
            },
            "normalized: {raw} -> {normalized}"
        );
    }
}

#[test]
fn strict_family_replies_are_separate_from_enriched_generic_observations() {
    let family = json!({"kind":"face_id_biometry", "state":"granted", "biometry":"touch_id"});
    let decoded: FaceSpeechReply =
        serde_json::from_value(family.clone()).expect("legacy family reply");
    assert_eq!(serde_json::to_value(decoded).unwrap(), family);
    let rich = normalize_status(Capability::FaceId, Platform::Ios, family.clone());
    assert_eq!(rich["kind"], "face_id_biometry");
    assert_eq!(rich["biometry"], "touch_id");
    assert_eq!(
        rich["state"], "not_observable",
        "canEvaluate is not authentication"
    );
    assert!(rich.get("authorization").is_some());
    assert!(
        serde_json::from_value::<FaceSpeechReply>(rich).is_err(),
        "strict family schema deliberately does not accept generic authorization metadata"
    );
    assert!(family.get("authorization").is_none());
}

#[test]
fn hidden_health_read_and_cached_network_outcomes_are_not_os_promises() {
    let health = normalize_status(
        Capability::Health,
        Platform::Ios,
        json!({"kind":"status", "state":"prompt"}),
    );
    assert_eq!(health["state"], "not_observable");
    let network = normalize_status(
        Capability::LocalNetwork,
        Platform::Ios,
        json!({"kind":"status", "state":"granted"}),
    );
    assert_eq!(
        network["state"], "unknown",
        "a cached browse is not a current grant"
    );
    for capability in [
        Capability::Clipboard,
        Capability::Share,
        Capability::PhotosPick,
        Capability::FilesPick,
    ] {
        let observed = normalize_status(
            capability,
            Platform::Ios,
            json!({"kind":"status", "state":"not_observable"}),
        );
        assert_eq!(observed["state"], "not_observable");
        assert_eq!(observed["authorization"]["grants_module_consent"], false);
    }
}

fn source(path: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(path))
        .unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn body<'a>(source: &'a str, signature: &str) -> &'a str {
    let start = source
        .find(signature)
        .unwrap_or_else(|| panic!("missing function: {signature}"));
    let rest = &source[start..];
    let end = rest
        .find("\n}\n")
        .expect("top-level function closing brace");
    &rest[..end]
}

#[test]
fn generic_answer_is_enriched_but_family_calls_are_forwarded_unchanged() {
    let source = source("src/lib.rs");
    let answer = body(&source, "pub async fn answer<R: Runtime>(");
    assert!(
        answer.contains("Request::Status { capability } => authorization(app, *capability).await")
    );
    assert!(
        answer.contains("Request::Call { method, args } => call_native(app, method, args).await")
    );
    let ios = source
        .split("#[cfg(target_os = \"ios\")]\nasync fn raw_status")
        .nth(1)
        .expect("raw iOS status adapter")
        .split("#[cfg(target_os = \"macos\")]")
        .next()
        .unwrap();
    assert!(
        ios.contains("run_mobile_plugin_async::<Value>"),
        "preserve native kind, code and details"
    );
    assert!(!ios.contains("run_mobile_plugin_async::<Reply>"));
    assert!(!ios.contains("unwrap_or(PermissionState::Unsupported)"));
    assert_eq!(
        source.matches("project_status(&authorization(").count(),
        4,
        "each platform's perform(Status) must share the rich status path"
    );
}

#[test]
fn passive_linux_authorization_does_not_probe_devices_or_read_bluez_data() {
    let source = source("src/linux/mod.rs");
    let status = body(
        &source,
        "pub async fn status(capability: Capability) -> Reply {",
    );
    for capability in ["Gyroscope", "Bluetooth", "Camera", "Microphone", "Location"] {
        assert!(
            status.contains(&format!(
                "Capability::{capability} => PermissionState::Unknown"
            )),
            "{capability}"
        );
    }
    for probe in [
        "state_of(",
        "gyroscope_status(",
        "permission_state(",
        "spawn_blocking",
        "system_bus(",
        "OpenOptions",
        "std::fs",
        ".await",
    ] {
        assert!(
            !status.contains(probe),
            "passive status must not invoke {probe}"
        );
    }
    let explicit = body(
        &source,
        "pub async fn call(method: &str, args: &Value) -> Value {",
    );
    assert!(
        explicit.contains("camera_mic::state_of(args.capability).await"),
        "explicit consented family operation remains available"
    );
}

#[cfg(feature = "banc")]
#[test]
fn bench_reports_observation_failures_and_hidden_states_without_fabricated_absence() {
    use this_device_tauri::banc::authorization_entry;
    for raw in [
        json!({"kind":"error", "code":"timeout"}),
        json!({"kind":"status"}),
        json!({"kind":"status", "state":7}),
    ] {
        let entry = authorization_entry(Capability::Camera, &raw);
        assert_eq!(entry["etat"], "error", "{raw}");
        assert_ne!(entry["etat"], "unsupported");
    }
    for state in [
        "unknown",
        "not_observable",
        "restricted",
        "write_only",
        "provisional",
        "ephemeral",
    ] {
        let entry =
            authorization_entry(Capability::Camera, &json!({"kind":"status", "state":state}));
        assert_eq!(entry["etat"], state);
    }
    let malformed = json!({"kind":"contacts", "contacts":[{"name":"private"}], "authorization":{"untrusted":"private"}});
    let entry = authorization_entry(Capability::Camera, &malformed);
    assert_eq!(entry["etat"], "error");
    assert!(entry.get("contacts").is_none());
    assert!(entry.get("authorization").is_none());
}
