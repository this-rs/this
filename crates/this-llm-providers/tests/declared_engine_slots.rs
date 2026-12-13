use std::num::NonZeroU32;

use serde_json::{Value, json};
use this_llm_providers::declared_engine_slots;

#[test]
fn positive_counts_are_not_a_per_model_default_or_an_application_cap() {
    for n in [1, 4, u32::MAX] {
        assert_eq!(
            declared_engine_slots(200, &json!({"total_slots": n, "other": true})),
            NonZeroU32::new(n)
        );
    }
}

#[test]
fn malformed_or_out_of_range_counts_are_unknown_not_coerced() {
    for value in [
        json!(0),
        json!(-1),
        json!(1.5),
        json!(4.0),
        json!("4"),
        json!(true),
        Value::Null,
        json!([4]),
        json!({}),
        json!(u64::from(u32::MAX) + 1),
        json!(u64::MAX),
    ] {
        assert_eq!(
            declared_engine_slots(200, &json!({"total_slots": value})),
            None
        );
    }
}

#[test]
fn absent_or_foreign_shapes_never_imply_capacity() {
    for props in [
        Value::Null,
        json!({}),
        json!([{"id": 0}]),
        json!({"models": [{"total_slots": 4}]}),
        json!({"error": {"message": "unavailable"}, "total_slots": 4}),
    ] {
        assert_eq!(declared_engine_slots(200, &props), None);
    }
}

#[test]
fn an_unsuccessful_status_wins_over_a_plausible_count() {
    for status in [101, 301, 404, 429, 503] {
        assert_eq!(
            declared_engine_slots(status, &json!({"total_slots": 4})),
            None
        );
    }
}
