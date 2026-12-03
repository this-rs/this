//! The health family: HealthKit, read only. The pure part, as `wire.rs`: the closed list of
//! quantity types, the bounds, the arguments and the answers. No Tauri, no native code.
//!
//! The native side (`ios/Sources/health.swift`) holds the same list and refuses any name it
//! does not know. This module refuses first, so a name outside the list is never sent.
//!
//! Read only: nothing here writes to HealthKit, and no request asks for write (share) access.
//! HealthKit does not reveal whether a read was granted: the authorization observation is
//! `not_observable`, never `granted` by default. An empty samples list is not a refusal (it can
//! mean no data or no access). The legacy native status used `prompt` for this uncertainty.

use serde::{Deserialize, Serialize};
use this_platform::device_bridge::{DeviceError, PermissionState};

/// The quantity types the bridge may read. Closed: any other name is refused as not supported.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuantityType {
    /// Steps taken (`HKQuantityTypeIdentifierStepCount`), a count.
    StepCount,
    /// Heart rate (`HKQuantityTypeIdentifierHeartRate`), beats per minute.
    HeartRate,
    /// Body mass (`HKQuantityTypeIdentifierBodyMass`), kilograms.
    BodyMass,
}

impl QuantityType {
    /// The whole closed list, in the order the documentation gives it.
    pub const ALL: [QuantityType; 3] = [
        QuantityType::StepCount,
        QuantityType::HeartRate,
        QuantityType::BodyMass,
    ];

    /// The contract name of the type: the serde name, and the name the native side receives.
    pub fn name(self) -> &'static str {
        match self {
            QuantityType::StepCount => "step_count",
            QuantityType::HeartRate => "heart_rate",
            QuantityType::BodyMass => "body_mass",
        }
    }

    /// The unit every sample is expressed in. The native side converts to it before answering.
    pub fn unit(self) -> &'static str {
        match self {
            QuantityType::StepCount => "count",
            QuantityType::HeartRate => "count/min",
            QuantityType::BodyMass => "kg",
        }
    }

    /// The type named `name`, or `None` if the name is not in the closed list.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|quantity| quantity.name() == name)
    }
}

/// The look-back window of a sample request, in milliseconds: one minute at least, 24 hours at
/// most. A window outside the range is clamped into it.
pub const WINDOW_MS_MIN: u64 = 60_000;
pub const WINDOW_MS_MAX: u64 = 24 * 60 * 60 * 1000;
/// How many samples one answer may carry: one at least, ten at most (clamped into the range).
pub const LIMIT_MIN: u32 = 1;
pub const LIMIT_MAX: u32 = 10;

/// The window kept in the bounded range. Clamped rather than refused, as the scan duration.
pub fn clamp_window_ms(window_ms: u64) -> u64 {
    window_ms.clamp(WINDOW_MS_MIN, WINDOW_MS_MAX)
}

/// The sample count kept in the bounded range.
pub fn clamp_limit(limit: u32) -> u32 {
    limit.clamp(LIMIT_MIN, LIMIT_MAX)
}

/// The arguments of a status request: one quantity type, by name.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct StatusArgs {
    pub quantity: String,
}

/// The arguments of a permission request: only the quantity types and, explicitly, workouts
/// to ask read access for. Omitting `workouts` preserves the old wire shape and means false;
/// requesting a quantity never implicitly requests workouts (or write access).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestArgs {
    pub quantities: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workouts: Option<bool>,
}

/// An explicit family name for hosts that import several families' request arguments.
pub type HealthRequestArgs = RequestArgs;

impl RequestArgs {
    /// Whether this request includes the read-only workout type. Absence means false.
    pub fn requests_workouts(&self) -> bool {
        self.workouts.unwrap_or(false)
    }
}

/// The arguments of a sample request: one quantity type, a look-back window, a sample count.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct SampleArgs {
    pub quantity: String,
    pub window_ms: u64,
    pub limit: u32,
}

/// What the health family answers. `status` and `error` mirror the device contract; `samples`
/// is the health answer, which the device contract has no kind for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HealthReply {
    Status {
        state: PermissionState,
    },
    Error {
        code: DeviceError,
    },
    Samples {
        quantity: QuantityType,
        unit: String,
        samples: Vec<HealthSample>,
    },
}

/// One sample: its value in the type's unit, and its start and end in Unix epoch milliseconds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HealthSample {
    pub value: f64,
    pub start_ms: u64,
    pub end_ms: u64,
}

fn refused(code: DeviceError) -> HealthReply {
    HealthReply::Error { code }
}

/// The checked quantity type of a name, or the refusal to send back: `not_supported` for a name
/// outside the closed list.
pub fn checked_quantity(name: &str) -> Result<QuantityType, HealthReply> {
    QuantityType::from_name(name).ok_or_else(|| refused(DeviceError::NotSupported))
}

/// The checked types of a permission request. The whole request is refused if one name is not
/// in the list, and an empty request is refused as an internal error (nothing to ask for).
pub fn checked_quantities(names: &[String]) -> Result<Vec<QuantityType>, HealthReply> {
    if names.is_empty() {
        return Err(refused(DeviceError::Internal));
    }
    names.iter().map(|name| checked_quantity(name)).collect()
}

/// Checks the complete permission scope. A workout-only request is valid; a request for
/// nothing is not. One unknown quantity refuses the entire request, even with workouts.
/// Success says what may be requested, not whether HealthKit granted a read permission.
pub fn checked_request(args: &RequestArgs) -> Result<(Vec<QuantityType>, bool), HealthReply> {
    let workouts = args.requests_workouts();
    if args.quantities.is_empty() && !workouts {
        return Err(refused(DeviceError::Internal));
    }
    let quantities = args
        .quantities
        .iter()
        .map(|name| checked_quantity(name))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((quantities, workouts))
}

/// The checked arguments of a sample request: the type, the window and the count, bounded.
pub fn sample_args(args: &SampleArgs) -> Result<(QuantityType, u64, u32), HealthReply> {
    let quantity = checked_quantity(&args.quantity)?;
    Ok((
        quantity,
        clamp_window_ms(args.window_ms),
        clamp_limit(args.limit),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn not_supported() -> HealthReply {
        HealthReply::Error {
            code: DeviceError::NotSupported,
        }
    }

    #[test]
    fn the_closed_list_is_exactly_the_three_documented_types() {
        let names: Vec<&str> = QuantityType::ALL.iter().map(|q| q.name()).collect();
        assert_eq!(names, ["step_count", "heart_rate", "body_mass"]);
        assert_eq!(QuantityType::ALL.len(), 3);
    }

    #[test]
    fn each_name_is_the_serde_name_of_its_type() {
        for quantity in QuantityType::ALL {
            let value = serde_json::to_value(quantity).unwrap();
            assert_eq!(value, serde_json::Value::String(quantity.name().into()));
            assert_eq!(QuantityType::from_name(quantity.name()), Some(quantity));
        }
    }

    #[test]
    fn a_name_outside_the_closed_list_is_refused_as_not_supported() {
        for bad in [
            "",
            "sleep_analysis",
            "active_energy_burned",
            "STEP_COUNT",
            "stepCount",
            "bodyMass",
            "heart_rate ",
            " body_mass",
        ] {
            assert_eq!(QuantityType::from_name(bad), None, "{bad:?}");
            assert_eq!(checked_quantity(bad), Err(not_supported()), "{bad:?}");
        }
    }

    #[test]
    fn a_permission_request_with_one_unknown_name_is_refused_whole() {
        let names = ["heart_rate".to_string(), "sleep_analysis".to_string()];
        assert_eq!(checked_quantities(&names), Err(not_supported()));
    }

    #[test]
    fn an_empty_permission_request_is_refused_as_internal() {
        assert_eq!(
            checked_quantities(&[]),
            Err(HealthReply::Error {
                code: DeviceError::Internal
            })
        );
    }

    #[test]
    fn a_legacy_permission_request_does_not_add_workouts_to_its_wire_shape() {
        let value = serde_json::json!({"quantities": ["step_count"]});
        let args: HealthRequestArgs = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(args.workouts, None);
        assert!(!args.requests_workouts());
        assert_eq!(serde_json::to_value(&args).unwrap(), value);
        assert_eq!(
            checked_request(&args),
            Ok((vec![QuantityType::StepCount], false))
        );
    }

    #[test]
    fn a_workout_only_permission_request_is_a_valid_explicit_scope() {
        let value = serde_json::json!({"quantities": [], "workouts": true});
        let args: HealthRequestArgs = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(checked_request(&args), Ok((vec![], true)));
        assert_eq!(serde_json::to_value(args).unwrap(), value);
    }

    #[test]
    fn an_empty_scope_or_an_unknown_quantity_never_becomes_a_workout_grant() {
        for workouts in [None, Some(false)] {
            let args = RequestArgs {
                quantities: vec![],
                workouts,
            };
            assert_eq!(checked_request(&args), Err(refused(DeviceError::Internal)));
        }
        let args = RequestArgs {
            quantities: vec!["sleep_analysis".into()],
            workouts: Some(true),
        };
        assert_eq!(checked_request(&args), Err(not_supported()));
    }

    #[test]
    fn a_permission_request_refuses_mistyped_or_unknown_scope_fields() {
        for value in [
            serde_json::json!({"quantities": [], "workouts": "true"}),
            serde_json::json!({"quantities": [], "workouts": true, "write": true}),
        ] {
            assert!(serde_json::from_value::<HealthRequestArgs>(value).is_err());
        }
    }

    #[test]
    fn each_type_has_its_unit() {
        assert_eq!(QuantityType::StepCount.unit(), "count");
        assert_eq!(QuantityType::HeartRate.unit(), "count/min");
        assert_eq!(QuantityType::BodyMass.unit(), "kg");
    }

    #[test]
    fn sample_arguments_decode_from_the_contract_json() {
        let args: SampleArgs =
            serde_json::from_str(r#"{"quantity":"heart_rate","window_ms":3600000,"limit":5}"#)
                .unwrap();
        assert_eq!(
            args,
            SampleArgs {
                quantity: "heart_rate".into(),
                window_ms: 3_600_000,
                limit: 5,
            }
        );
    }

    #[test]
    fn sample_arguments_are_checked_and_bounded() {
        let args = SampleArgs {
            quantity: "body_mass".into(),
            window_ms: u64::MAX,
            limit: 1_000,
        };
        assert_eq!(
            sample_args(&args),
            Ok((QuantityType::BodyMass, WINDOW_MS_MAX, LIMIT_MAX))
        );
        let args = SampleArgs {
            quantity: "step_count".into(),
            window_ms: 0,
            limit: 0,
        };
        assert_eq!(
            sample_args(&args),
            Ok((QuantityType::StepCount, WINDOW_MS_MIN, LIMIT_MIN))
        );
    }

    #[test]
    fn sample_arguments_with_an_unknown_type_are_refused() {
        let args = SampleArgs {
            quantity: "sleep_analysis".into(),
            window_ms: 3_600_000,
            limit: 1,
        };
        assert_eq!(sample_args(&args), Err(not_supported()));
    }

    #[test]
    fn the_window_is_kept_at_most_24_hours() {
        assert_eq!(WINDOW_MS_MAX, 86_400_000);
        assert_eq!(clamp_window_ms(86_400_001), 86_400_000);
        assert_eq!(clamp_window_ms(3_000), WINDOW_MS_MIN);
    }

    #[test]
    fn the_sample_count_is_kept_between_one_and_ten() {
        assert_eq!(clamp_limit(0), 1);
        assert_eq!(clamp_limit(7), 7);
        assert_eq!(clamp_limit(11), 10);
    }

    #[test]
    fn the_native_samples_answer_decodes_into_the_contract() {
        let reply: HealthReply = serde_json::from_str(
            r#"{"kind":"samples","quantity":"heart_rate","unit":"count/min","samples":[{"value":72.0,"start_ms":1700000000000,"end_ms":1700000060000}]}"#,
        )
        .unwrap();
        assert_eq!(
            reply,
            HealthReply::Samples {
                quantity: QuantityType::HeartRate,
                unit: "count/min".into(),
                samples: vec![HealthSample {
                    value: 72.0,
                    start_ms: 1_700_000_000_000,
                    end_ms: 1_700_000_060_000,
                }],
            }
        );
    }

    #[test]
    fn an_empty_samples_answer_is_a_list_not_an_error() {
        let reply: HealthReply = serde_json::from_str(
            r#"{"kind":"samples","quantity":"body_mass","unit":"kg","samples":[]}"#,
        )
        .unwrap();
        assert_eq!(
            reply,
            HealthReply::Samples {
                quantity: QuantityType::BodyMass,
                unit: "kg".into(),
                samples: vec![],
            }
        );
    }

    #[test]
    fn a_legacy_prompt_status_still_decodes_without_claiming_a_read_grant() {
        let reply: HealthReply =
            serde_json::from_str(r#"{"kind":"status","state":"prompt"}"#).unwrap();
        assert_eq!(
            reply,
            HealthReply::Status {
                state: PermissionState::Prompt
            }
        );
    }

    #[test]
    fn the_read_permission_can_be_reported_as_deliberately_not_observable() {
        let value = serde_json::json!({"kind": "status", "state": "not_observable"});
        let reply: HealthReply = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(
            reply,
            HealthReply::Status {
                state: PermissionState::NotObservable
            }
        );
        assert_eq!(serde_json::to_value(reply).unwrap(), value);
    }

    #[test]
    fn a_samples_answer_encodes_to_the_wire_shape() {
        let reply = HealthReply::Samples {
            quantity: QuantityType::StepCount,
            unit: "count".into(),
            samples: vec![HealthSample {
                value: 4210.0,
                start_ms: 1,
                end_ms: 2,
            }],
        };
        assert_eq!(
            serde_json::to_value(reply).unwrap(),
            serde_json::json!({
                "kind": "samples",
                "quantity": "step_count",
                "unit": "count",
                "samples": [{"value": 4210.0, "start_ms": 1, "end_ms": 2}]
            })
        );
    }

    #[test]
    fn a_fractional_timestamp_is_refused_by_the_contract() {
        assert!(
            serde_json::from_str::<HealthReply>(
                r#"{"kind":"samples","quantity":"step_count","unit":"count","samples":[{"value":1,"start_ms":1700000000000.0,"end_ms":1}]}"#
            )
            .is_err()
        );
    }

    #[test]
    fn an_unknown_answer_kind_is_refused_not_guessed() {
        assert!(serde_json::from_str::<HealthReply>(r#"{"kind":"read_all","data":[]}"#).is_err());
    }
}

/// La plus longue fenêtre qu'une lecture de séances couvre : un an.
pub const WORKOUT_WINDOW_MS_MAX: i64 = 366 * 24 * 60 * 60 * 1000;
/// Le plus de séances qu'une lecture rend.
pub const WORKOUTS_MAX: u32 = 50;

/// Une séance, telle que le natif l'écrit : le type d'activité et ses bornes.
///
/// Pas de calories ni de distance : elles varient par type d'activité et par montre, et une
/// valeur absente serait lue comme un zéro. Ce que la personne a fait, et combien de temps.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workout {
    pub activity: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub duration_s: i64,
}

/// Les bornes d'une lecture de séances.
pub fn check_workouts(from_ms: i64, to_ms: i64, limit: u32) -> Result<u32, HealthReply> {
    let refus = || HealthReply::Error {
        code: DeviceError::Internal,
    };
    let Some(span) = to_ms.checked_sub(from_ms) else {
        return Err(refus());
    };
    if span <= 0 || span > WORKOUT_WINDOW_MS_MAX || limit == 0 || limit > WORKOUTS_MAX {
        return Err(refus());
    }
    Ok(limit)
}

#[cfg(test)]
mod workout_tests {
    use super::*;

    #[test]
    fn a_workout_window_is_bounded() {
        assert!(check_workouts(0, 1_000, 10).is_ok());
        assert!(check_workouts(1_000, 0, 10).is_err());
        assert!(check_workouts(0, WORKOUT_WINDOW_MS_MAX + 1, 10).is_err());
        assert!(check_workouts(0, 1_000, 0).is_err());
        assert!(check_workouts(0, 1_000, WORKOUTS_MAX + 1).is_err());
    }

    #[test]
    fn a_workout_decodes_with_its_duration() {
        let w: Workout = serde_json::from_str(
            r#"{"activity":"running","start_ms":1700000000000,"end_ms":1700002400000,"duration_s":2400}"#,
        )
        .unwrap();
        assert_eq!(w.duration_s, 2400);
    }
}
