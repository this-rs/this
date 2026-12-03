//! Native authorization semantics, independent from module consent.
//!
//! This is an observation contract, NEVER an input to `Consent`. A host must still gate
//! every operation and let the OS re-check at use. Status does not trigger a permission
//! sheet, probe a sensor, or infer a read grant from an empty result. Schema v1 extends
//! the old state vocabulary; old clients must not turn an unknown word into `granted`.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::device_bridge::{self, DeviceError, PermissionState, Reply, Request};
use crate::{Capability, Platform};

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthorizationModel {
    Persistent,
    Scoped,
    ReadNotObservable,
    PerUse,
    SelectedResource,
    AvailabilityOnly,
    NotImplemented,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservationKind {
    SystemStatus,
    NotObservable,
    PerUse,
    Availability,
    /// Existing Linux probes touch devices/data. Passive inspection does not run them.
    PassiveUnknown,
    NotImplemented,
}

/// Conservative presentation guidance, not an instruction to open a sheet or Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestGuidance {
    NoRequestNeeded,
    ExplicitRequestOnly,
    SettingsReview,
    RestrictedBySystem,
    PerUse,
    NotObservable,
    NotImplemented,
    Unavailable,
    Unknown,
}

pub fn request_guidance(
    contract: &AuthorizationContract,
    state: PermissionState,
) -> RequestGuidance {
    use RequestGuidance as G;
    if contract.model == AuthorizationModel::NotImplemented {
        return G::NotImplemented;
    }
    match state {
        PermissionState::Unknown => G::Unknown,
        PermissionState::Unsupported => G::Unavailable,
        PermissionState::Restricted => G::RestrictedBySystem,
        PermissionState::Denied => G::SettingsReview,
        _ if matches!(
            contract.model,
            AuthorizationModel::PerUse | AuthorizationModel::SelectedResource
        ) =>
        {
            G::PerUse
        }
        _ if contract.model == AuthorizationModel::ReadNotObservable => G::NotObservable,
        PermissionState::Prompt
        | PermissionState::Limited
        | PermissionState::WriteOnly
        | PermissionState::Provisional
        | PermissionState::Ephemeral => G::ExplicitRequestOnly,
        PermissionState::Granted => G::NoRequestNeeded,
        PermissionState::NotObservable => G::NotObservable,
    }
}

/// Static semantics, not an assertion that hardware, entitlements or a grant exist.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AuthorizationContract {
    pub schema_version: u32,
    pub capability: Capability,
    pub platform: Platform,
    pub model: AuthorizationModel,
    pub observation: ObservationKind,
    pub scopes: &'static [&'static str],
    /// Constraints an implementing adapter/consumer must preserve, including named gaps.
    pub specificities: &'static [&'static str],
    pub module_consent_required_for_use: bool,
}

pub fn contract(capability: Capability, platform: Platform) -> AuthorizationContract {
    use AuthorizationModel as M;
    use Capability as C;
    use ObservationKind as O;
    let (model, scopes, specificities): (M, &'static [&'static str], &'static [&'static str]) =
        match capability {
            C::Notifications => (
                M::Scoped,
                &["alert", "sound", "badge"],
                &[
                    "provisional_is_quiet",
                    "ephemeral_expires",
                    "gap_per_option_settings",
                ],
            ),
            C::Camera => (
                M::Persistent,
                &["camera"],
                &[
                    "restricted_is_not_denied",
                    "availability_is_separate",
                    "no_implicit_sensor_probe",
                ],
            ),
            C::Microphone => (
                M::Persistent,
                &["microphone"],
                &[
                    "route_is_separate",
                    "speech_permission_is_separate",
                    "no_implicit_recording",
                ],
            ),
            C::Location => (
                M::Scoped,
                &["when_in_use"],
                &[
                    "services_enabled_is_separate",
                    "gap_accuracy_authorization",
                    "request_does_not_start_background_tracking",
                ],
            ),
            C::LocationAlways => (
                M::Scoped,
                &["always"],
                &[
                    "ios_requires_when_in_use_usage_too",
                    "macos_levels_equivalent",
                    "gap_accuracy_authorization",
                    "background_execution_not_implied",
                ],
            ),
            C::Clipboard => (
                M::PerUse,
                &["read", "write"],
                &["paste_privacy_per_use", "no_global_read_grant"],
            ),
            C::Share => (
                M::PerUse,
                &["selected_payload"],
                &["cancellation_is_not_denial", "delivery_not_guaranteed"],
            ),
            C::LiveActivity => (
                M::AvailabilityOnly,
                &["activity_surface"],
                &[
                    "configuration_required",
                    "notifications_are_separate",
                    "enabled_not_started",
                ],
            ),
            C::Contacts => (
                M::Scoped,
                &["full", "selected_contacts"],
                &[
                    "limited_reads_selected_only",
                    "restricted_is_not_denied",
                    "revocation_rechecked_at_use",
                ],
            ),
            C::PhotosPick => (
                M::SelectedResource,
                &["selected_assets"],
                &["picker_not_library_grant", "cancellation_is_not_denial"],
            ),
            C::Photos => (
                M::Scoped,
                &["read_write", "selected_assets"],
                &[
                    "limited_reads_selected_only",
                    "gap_add_only_request",
                    "revocation_rechecked_at_use",
                ],
            ),
            C::FilesPick => (
                M::SelectedResource,
                &["selected_url", "app_container"],
                &[
                    "bookmark_lifetime_and_staleness",
                    "no_arbitrary_path_grant",
                    "gap_resource_scope_reporting",
                ],
            ),
            C::Bluetooth => (
                M::Persistent,
                &["bluetooth"],
                &[
                    "radio_power_is_separate",
                    "service_allowlist_is_separate",
                    "first_use_can_prompt",
                ],
            ),
            C::Gyroscope => (
                M::AvailabilityOnly,
                &["single_sample"],
                &[
                    "hardware_not_permission",
                    "motion_activity_is_separate",
                    "no_implicit_sample",
                ],
            ),
            C::MotionActivity => (
                M::Scoped,
                &["activity", "pedometer"],
                &[
                    "service_availability_per_operation",
                    "request_reads_bounded_history",
                    "restricted_is_not_denied",
                ],
            ),
            C::Calendar => (
                M::Scoped,
                &["full", "write_only"],
                &[
                    "write_only_create_only",
                    "no_reminders_scope",
                    "request_full_only_for_reads",
                ],
            ),
            C::Health => (
                M::ReadNotObservable,
                &["step_count", "heart_rate", "body_mass", "workouts"],
                &[
                    "read_permission_hidden_by_os",
                    "empty_not_denial",
                    "request_exact_types",
                    "never_request_write",
                ],
            ),
            C::FaceId => (
                M::PerUse,
                &["single_authentication"],
                &[
                    "can_evaluate_not_authenticated",
                    "no_reusable_authentication_grant",
                    "gap_lockout_reason",
                ],
            ),
            C::Speech => (
                M::Persistent,
                &["speech_recognition"],
                &[
                    "microphone_is_separate",
                    "engine_availability_is_separate",
                    "no_implicit_cloud_fallback",
                ],
            ),
            C::ImageGeneration => (
                M::NotImplemented,
                &["image_generation"],
                &["stub_not_native_support"],
            ),
            C::Nfc => (
                M::PerUse,
                &["single_session"],
                &[
                    "availability_not_session_grant",
                    "usage_and_entitlements_required",
                    "cancel_per_session",
                ],
            ),
            C::LocalNetwork => (
                M::ReadNotObservable,
                &["bonjour_service", "advertisement"],
                &[
                    "no_general_passive_status_api",
                    "cached_outcome_not_current_grant",
                    "service_configuration_required",
                    "policy_denial_not_empty_success",
                ],
            ),
        };
    let implemented = match platform {
        Platform::Ios => capability != C::ImageGeneration,
        Platform::Macos => !matches!(
            capability,
            C::Gyroscope
                | C::MotionActivity
                | C::Health
                | C::Nfc
                | C::LiveActivity
                | C::ImageGeneration
        ),
        Platform::Linux => matches!(
            capability,
            C::Camera | C::Microphone | C::Bluetooth | C::Gyroscope | C::Location
        ),
        Platform::Windows | Platform::Android | Platform::Web => false,
    };
    let observation = if !implemented {
        O::NotImplemented
    } else if platform == Platform::Linux {
        O::PassiveUnknown
    } else {
        match model {
            M::ReadNotObservable => O::NotObservable,
            M::PerUse | M::SelectedResource => O::PerUse,
            M::AvailabilityOnly => O::Availability,
            _ => O::SystemStatus,
        }
    };
    AuthorizationContract {
        schema_version: SCHEMA_VERSION,
        capability,
        platform,
        model: if implemented {
            model
        } else {
            M::NotImplemented
        },
        observation,
        scopes,
        specificities,
        module_consent_required_for_use: true,
    }
}

/// Enrich ONLY the generic status response. Family replies can deny unknown fields.
/// Error objects (including unknown native error codes and details) survive byte-for-value.
/// No cache can become a current grant, and hidden read access never becomes a prompt.
pub fn normalize_status(capability: Capability, platform: Platform, mut raw: Value) -> Value {
    if raw.get("kind").and_then(Value::as_str) == Some("error") {
        return raw;
    }
    if !valid_status_shape(&raw) {
        return json!({"kind":"error", "code":"internal"});
    }
    let semantics = contract(capability, platform);
    let Some(object) = raw.as_object_mut() else {
        return json!({"kind":"error", "code":"internal"});
    };
    let Some(state) = object.get("state").cloned() else {
        return json!({"kind":"error", "code":"internal"});
    };
    let native_state: PermissionState =
        serde_json::from_value(state.clone()).unwrap_or(PermissionState::Unknown);
    let normalized = if capability == Capability::FaceId
        && matches!(platform, Platform::Ios | Platform::Macos)
        && native_state == PermissionState::Unsupported
    {
        // canEvaluatePolicy=false also means lockout/not enrolled, not proven absence.
        PermissionState::Unknown
    } else if native_state == PermissionState::Unsupported {
        native_state
    } else {
        match semantics.observation {
            ObservationKind::NotObservable if capability == Capability::Health => {
                PermissionState::NotObservable
            }
            ObservationKind::NotObservable | ObservationKind::PassiveUnknown => {
                PermissionState::Unknown
            }
            ObservationKind::PerUse => PermissionState::NotObservable,
            ObservationKind::NotImplemented => PermissionState::Unsupported,
            _ => native_state,
        }
    };
    object.insert("state".into(), json!(normalized));
    object.insert(
        "authorization".into(),
        json!({
            "contract": semantics,
            "native_state": state,
            "request_guidance": request_guidance(&semantics, normalized),
            "authority": "observation_only",
            "revocation": "recheck_at_use",
            "grants_module_consent": false
        }),
    );
    raw
}

/// Project a rich native observation to the pilot reply without converting failure to
/// `unsupported`. Unknown enum words are non-permissive; malformed replies are internal.
pub fn project_status(raw: &Value) -> Reply {
    if raw.get("kind").and_then(Value::as_str) == Some("error") {
        return serde_json::from_value(raw.clone()).unwrap_or(Reply::Error {
            code: DeviceError::Internal,
        });
    }
    if !valid_status_shape(raw) {
        return Reply::Error {
            code: DeviceError::Internal,
        };
    }
    match raw.get("state") {
        Some(Value::String(_)) => Reply::Status {
            state: serde_json::from_value(raw["state"].clone()).unwrap_or(PermissionState::Unknown),
        },
        _ => Reply::Error {
            code: DeviceError::Internal,
        },
    }
}

fn valid_status_shape(raw: &Value) -> bool {
    matches!(
        raw.get("kind").and_then(Value::as_str),
        Some("status" | "speech_status" | "face_id_biometry")
    ) && raw.get("state").is_some_and(Value::is_string)
}

/// What an explicit host may ask next. This is a plan, NOT execution or consent.
/// Do not repeatedly auto-prompt on `not_observable`, `unknown` or `restricted`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum RequestDisposition {
    Explicit { method: String, args: Value },
    PerUse,
    NotRequired,
    NotImplemented,
    InvalidScope,
}

/// Permission request narrowed to the actual operation. Call only AFTER module consent
/// and an explicit person's intent to request OS access. Status never requests access.
pub fn request_disposition(platform: Platform, request: &Request) -> RequestDisposition {
    use RequestDisposition as D;
    if matches!(request, Request::Status { .. }) {
        return D::NotRequired;
    }
    let Some(cap) = device_bridge::required_capability(request) else {
        return D::InvalidScope;
    };
    if let Request::Call { method, .. } = request {
        if *method == "status" || method.ends_with("Status") {
            return D::NotRequired;
        }
    }
    let c = contract(cap, platform);
    if c.model == AuthorizationModel::NotImplemented {
        return D::NotImplemented;
    }
    if platform == Platform::Linux {
        return if cap == Capability::Location {
            D::Explicit {
                method: "locationRequest".into(),
                args: json!({"capability":"location"}),
            }
        } else {
            D::NotImplemented
        };
    }
    if let Request::Call { method, args } = request {
        if cap == Capability::Health {
            let scope = match method.as_str() {
                "healthWorkouts" => json!({"quantities":[],"workouts":true}),
                "healthQuantitySample" | "healthStatus" => {
                    let quantity = args
                        .get("quantity")
                        .and_then(Value::as_str)
                        .unwrap_or("step_count");
                    if !["step_count", "heart_rate", "body_mass"].contains(&quantity) {
                        return D::InvalidScope;
                    }
                    json!({"quantities":[quantity],"workouts":false})
                }
                "healthRequest" => {
                    let Some(q) = args.get("quantities").and_then(Value::as_array) else {
                        return D::InvalidScope;
                    };
                    if q.iter().any(|q| {
                        !q.as_str()
                            .is_some_and(|s| ["step_count", "heart_rate", "body_mass"].contains(&s))
                    }) {
                        return D::InvalidScope;
                    }
                    if args.get("workouts").is_some_and(|v| !v.is_boolean()) {
                        return D::InvalidScope;
                    }
                    let workouts = args
                        .get("workouts")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    if q.is_empty() && !workouts {
                        return D::InvalidScope;
                    }
                    json!({"quantities":q,"workouts":workouts})
                }
                _ => return D::InvalidScope,
            };
            return D::Explicit {
                method: "healthRequest".into(),
                args: scope,
            };
        }
        if cap == Capability::Calendar {
            let access = if method == "calendarCreateEvent" {
                "write_only"
            } else if method == "calendarRequest" {
                match args.get("access") {
                    None => "full",
                    Some(v) if v == "full" => "full",
                    Some(v) if v == "write_only" => "write_only",
                    _ => return D::InvalidScope,
                }
            } else {
                "full"
            };
            return D::Explicit {
                method: "calendarRequest".into(),
                args: json!({"access":access}),
            };
        }
    }
    if matches!(
        c.model,
        AuthorizationModel::PerUse | AuthorizationModel::SelectedResource
    ) || cap == Capability::Bluetooth
    {
        return D::PerUse;
    }
    if matches!(
        c.model,
        AuthorizationModel::AvailabilityOnly | AuthorizationModel::ReadNotObservable
    ) {
        return D::NotRequired;
    }
    match device_bridge::permission_request(cap) {
        Some((method, args)) => D::Explicit {
            method: method.into(),
            args,
        },
        None => D::NotRequired,
    }
}

/// The complete permission plan of a composite operation. A plan still performs no I/O.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorizationRequirement {
    pub capability: Capability,
    pub request: RequestDisposition,
}

pub fn permission_requirements(
    platform: Platform,
    request: &Request,
) -> Vec<AuthorizationRequirement> {
    device_bridge::required_capabilities(request)
        .into_iter()
        .enumerate()
        .map(|(index, capability)| {
            let plan = if index == 0 {
                request_disposition(platform, request)
            } else {
                request_disposition(
                    platform,
                    &Request::Call {
                        method: "captureRequest".into(),
                        args: json!({"capability":capability}),
                    },
                )
            };
            AuthorizationRequirement {
                capability,
                request: plan,
            }
        })
        .collect()
}
