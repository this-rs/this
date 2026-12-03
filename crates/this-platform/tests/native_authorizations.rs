//! Pure contract counterexamples: no OS, sensor or permission sheet is touched.
use serde_json::json;
use this_platform::authorization::*;
use this_platform::device_bridge::{
    self as bridge, Consent, Decision, DeviceError, PermissionState as S, Reply, Request,
};
use this_platform::{Capability as C, Platform as P};

fn call(method: &str, args: serde_json::Value) -> Request {
    Request::Call {
        method: method.into(),
        args,
    }
}

#[test]
fn all_22_capabilities_have_platform_specific_semantics_not_support_promises() {
    assert_eq!(C::ALL.len(), 22);
    for cap in C::ALL {
        for p in [P::Ios, P::Macos, P::Linux, P::Android, P::Windows, P::Web] {
            let c = contract(cap, p);
            assert_eq!(c.schema_version, 1);
            assert!(!c.scopes.is_empty());
            assert!(!c.specificities.is_empty());
            assert!(c.module_consent_required_for_use);
            if matches!(p, P::Android | P::Windows | P::Web) {
                assert_eq!(c.model, AuthorizationModel::NotImplemented);
                assert_eq!(c.observation, ObservationKind::NotImplemented);
            }
        }
    }
    assert_eq!(
        contract(C::FaceId, P::Ios).model,
        AuthorizationModel::PerUse
    );
    assert_eq!(
        contract(C::Gyroscope, P::Ios).observation,
        ObservationKind::Availability
    );
    assert_eq!(
        contract(C::PhotosPick, P::Ios).model,
        AuthorizationModel::SelectedResource
    );
}

#[test]
fn every_known_method_derives_a_capability_and_has_an_explicit_request_disposition() {
    assert_eq!(bridge::METHODS.len(), 85);
    for method in bridge::METHODS {
        let args = bridge::complete_args(method, &json!({"capability":"camera"}), 0.0);
        let args = if *method == "status" {
            json!({"capability":"camera"})
        } else if matches!(*method, "locationStatus" | "locationRequest") {
            json!({"capability":"location"})
        } else {
            args
        };
        let req = call(method, args);
        assert!(bridge::required_capability(&req).is_some(), "{method}");
        let _ = serde_json::to_value(request_disposition(P::Ios, &req)).unwrap();
    }
}

#[test]
fn normalization_never_converts_errors_or_unknowns_to_support_or_agreement() {
    let error = json!({"kind":"error","code":"new_native_error","detail":"preserve me"});
    for cap in C::ALL {
        assert_eq!(normalize_status(cap, P::Ios, error.clone()), error);
    }
    assert_eq!(
        project_status(&error),
        Reply::Error {
            code: DeviceError::Internal
        }
    );
    for v in [json!({}), json!(null), json!({"kind":"status","state":123})] {
        assert_eq!(
            project_status(&v),
            Reply::Error {
                code: DeviceError::Internal
            }
        );
    }
    assert_eq!(
        project_status(&json!({"kind":"status","state":"future_state"})),
        Reply::Status { state: S::Unknown }
    );
    let rich = normalize_status(
        C::Contacts,
        P::Ios,
        json!({"kind":"status","state":"restricted","scope":"selected"}),
    );
    assert_eq!(rich["state"], "restricted");
    assert_eq!(rich["scope"], "selected");
    assert_eq!(rich["authorization"]["grants_module_consent"], false);
    assert_eq!(
        project_status(&rich),
        Reply::Status {
            state: S::Restricted
        }
    );
}

#[test]
fn hidden_health_read_and_cached_network_are_not_prompts_or_current_grants() {
    let h = normalize_status(C::Health, P::Ios, json!({"kind":"status","state":"prompt"}));
    assert_eq!(h["state"], "not_observable");
    for p in [P::Ios, P::Macos] {
        let n = normalize_status(
            C::LocalNetwork,
            p,
            json!({"kind":"status","state":"granted"}),
        );
        assert_eq!(n["state"], "unknown");
        assert_eq!(n["authorization"]["native_state"], "granted");
    }
    let face = normalize_status(
        C::FaceId,
        P::Ios,
        json!({"kind":"status","state":"granted","biometry":"face_id"}),
    );
    assert_eq!(face["state"], "not_observable");
    assert_eq!(face["biometry"], "face_id");
    for cap in [
        C::Bluetooth,
        C::Camera,
        C::Microphone,
        C::Gyroscope,
        C::Location,
    ] {
        assert_eq!(
            normalize_status(cap, P::Linux, json!({"kind":"status","state":"granted"}))["state"],
            "unknown"
        );
    }
}

#[test]
fn all_native_state_specificities_roundtrip_without_collapsing() {
    for word in [
        "granted",
        "denied",
        "limited",
        "prompt",
        "unsupported",
        "restricted",
        "unknown",
        "not_observable",
        "provisional",
        "ephemeral",
        "write_only",
    ] {
        let state: S = serde_json::from_value(json!(word)).unwrap();
        assert_eq!(serde_json::to_value(state).unwrap(), json!(word));
    }
    for state in [
        "limited",
        "provisional",
        "ephemeral",
        "write_only",
        "restricted",
    ] {
        assert_eq!(
            normalize_status(C::Calendar, P::Ios, json!({"kind":"status","state":state}))["state"],
            state
        );
    }
}

#[test]
fn health_requests_exact_types_and_calendar_create_never_escalates_to_full_read() {
    use RequestDisposition as D;
    assert_eq!(
        request_disposition(P::Ios, &call("healthWorkouts", json!({}))),
        D::Explicit {
            method: "healthRequest".into(),
            args: json!({"quantities":[],"workouts":true})
        }
    );
    assert_eq!(
        request_disposition(
            P::Ios,
            &call("healthQuantitySample", json!({"quantity":"heart_rate"}))
        ),
        D::Explicit {
            method: "healthRequest".into(),
            args: json!({"quantities":["heart_rate"],"workouts":false})
        }
    );
    assert_eq!(
        request_disposition(P::Ios, &call("calendarCreateEvent", json!({}))),
        D::Explicit {
            method: "calendarRequest".into(),
            args: json!({"access":"write_only"})
        }
    );
    assert_eq!(
        request_disposition(P::Ios, &call("calendarEvents", json!({}))),
        D::Explicit {
            method: "calendarRequest".into(),
            args: json!({"access":"full"})
        }
    );
    for args in [
        json!({"quantities":[]}),
        json!({"quantities":["unknown"]}),
        json!({"quantities":["step_count"],"workouts":"yes"}),
    ] {
        assert_eq!(
            request_disposition(P::Ios, &call("healthRequest", args)),
            D::InvalidScope
        );
    }
    for p in [P::Android, P::Windows, P::Web, P::Linux, P::Macos] {
        assert_eq!(
            request_disposition(p, &call("healthWorkouts", json!({}))),
            D::NotImplemented
        );
    }
}

#[test]
fn passive_status_never_plans_a_prompt_and_requests_are_not_assumed_portable() {
    for cap in C::ALL {
        assert_eq!(
            request_disposition(P::Ios, &Request::Status { capability: cap }),
            RequestDisposition::NotRequired
        );
    }
    for method in [
        "healthStatus",
        "captureStatus",
        "locationStatus",
        "faceIdStatus",
    ] {
        assert_eq!(
            request_disposition(
                P::Ios,
                &call(
                    method,
                    if method == "locationStatus" {
                        json!({"capability":"location"})
                    } else {
                        json!({"capability":"camera"})
                    }
                )
            ),
            RequestDisposition::NotRequired
        );
    }
    assert_eq!(
        request_disposition(
            P::Linux,
            &call("captureRequest", json!({"capability":"camera"}))
        ),
        RequestDisposition::NotImplemented
    );
}

struct MustNotAsk;
impl Consent for MustNotAsk {
    fn decide(&self, _: &str, _: C) -> Decision {
        panic!("wrong family must be refused before consent")
    }
}
#[test]
fn capability_arguments_cannot_select_an_unrelated_family_before_native_request() {
    for (method, allowed) in [
        ("captureRequest", vec![C::Camera, C::Microphone]),
        ("captureStatus", vec![C::Camera, C::Microphone]),
        ("locationRequest", vec![C::Location, C::LocationAlways]),
        ("locationStatus", vec![C::Location, C::LocationAlways]),
    ] {
        for cap in C::ALL {
            let req = call(method, json!({"capability":cap}));
            if allowed.contains(&cap) {
                assert_eq!(bridge::required_capability(&req), Some(cap));
            } else {
                assert_eq!(
                    bridge::gate("test", &req, &MustNotAsk),
                    Err(Reply::Error {
                        code: DeviceError::NotSupported
                    })
                );
            }
        }
    }
    assert_eq!(
        bridge::capability_of("captureRequest", &json!({})),
        Some(C::Camera)
    );
    assert_eq!(
        bridge::capability_of("locationRequest", &json!({})),
        Some(C::Location)
    );
}

#[test]
fn always_alone_requires_both_usage_strings_without_enabling_background_execution() {
    let keys = C::LocationAlways.keys().ios_usage;
    assert!(keys.contains(&"NSLocationWhenInUseUsageDescription"));
    assert!(keys.contains(&"NSLocationAlwaysAndWhenInUseUsageDescription"));
    assert!(C::LocationAlways.keys().ios_flags.is_empty());
    assert!(
        C::Calendar
            .keys()
            .ios_usage
            .contains(&"NSCalendarsWriteOnlyAccessUsageDescription")
    );
}

#[test]
fn live_speech_needs_both_module_consents_but_file_transcription_never_touches_microphone() {
    struct SpeechOnly;
    impl Consent for SpeechOnly {
        fn decide(&self, _: &str, cap: C) -> Decision {
            if cap == C::Speech {
                Decision::Allow
            } else {
                Decision::Deny
            }
        }
    }
    let live = call("speechStreamStart", json!({}));
    assert_eq!(
        bridge::required_capabilities(&live),
        vec![C::Speech, C::Microphone]
    );
    assert_eq!(
        bridge::gate("module", &live, &SpeechOnly),
        Err(Reply::Error {
            code: DeviceError::NotAuthorized
        })
    );
    let plans = permission_requirements(P::Ios, &live);
    assert_eq!(plans.len(), 2);
    assert_eq!(
        plans[1].request,
        RequestDisposition::Explicit {
            method: "captureRequest".into(),
            args: json!({"capability":"microphone"})
        }
    );
    let file = call("speechTranscribeFile", json!({"path":"owned.m4a"}));
    assert_eq!(bridge::gate("module", &file, &SpeechOnly), Ok(C::Speech));
    assert_eq!(bridge::required_capabilities(&file), vec![C::Speech]);
    // Current native video sessions add only a video input; do not demand an unused mic.
    assert_eq!(
        bridge::required_capabilities(&call("cameraRecordVideo", json!({}))),
        vec![C::Camera]
    );
}

#[test]
fn guidance_does_not_turn_restriction_or_uncertainty_into_a_prompt() {
    let c = contract(C::Contacts, P::Ios);
    for (state, guidance) in [
        (S::Restricted, RequestGuidance::RestrictedBySystem),
        (S::Unknown, RequestGuidance::Unknown),
        (S::Denied, RequestGuidance::SettingsReview),
        (S::Limited, RequestGuidance::ExplicitRequestOnly),
        (S::Prompt, RequestGuidance::ExplicitRequestOnly),
    ] {
        let raw = normalize_status(C::Contacts, P::Ios, json!({"kind":"status","state":state}));
        assert_eq!(request_guidance(&c, state), guidance);
        assert_eq!(
            raw["authorization"]["request_guidance"],
            serde_json::to_value(guidance).unwrap()
        );
    }
    let face = normalize_status(
        C::FaceId,
        P::Ios,
        json!({"kind":"status","state":"unsupported"}),
    );
    assert_eq!(face["state"], "unknown");
    assert_eq!(face["authorization"]["request_guidance"], "unknown");
    assert_eq!(
        request_guidance(&contract(C::Health, P::Ios), S::NotObservable),
        RequestGuidance::NotObservable
    );
}

#[test]
fn a_health_permission_scope_is_never_filled_with_unrequested_quantities() {
    assert!(bridge::permission_request(C::Health).is_none());
    let completed = bridge::complete_args("healthRequest", &json!({}), 0.0);
    assert_eq!(completed, json!({}));
    assert_eq!(
        bridge::missing_args("healthRequest", &completed),
        vec!["quantities"]
    );
    let scoped = bridge::complete_args(
        "healthRequest",
        &json!({"quantities":[],"workouts":true}),
        0.0,
    );
    assert_eq!(scoped, json!({"quantities":[],"workouts":true}));
}
