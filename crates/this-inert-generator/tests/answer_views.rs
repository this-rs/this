//! Truncation and filtering apply to the text. Hosts still receive all the data.
use serde_json::json;
use this_inert_generator::resolve::{Limits, Theory};

#[test]
fn the_last_ground_can_be_omitted_from_text_but_must_still_explain_the_answer() {
    for n in [39, 40, 41] {
        let facts: Vec<_> = (0..n - 1).map(|i| format!("k{i}")).collect();
        let request = json!({
            "known": facts,
            "rules": [{"if":facts, "then":["a"]}],
            "why": ["a","!a","free","a"]
        });
        let (t, q) = Theory::parse(&request).unwrap();
        let answer = t.resolve(&q, Limits::DEFAULT);
        let text = answer.text(&t);
        let wire = answer.json(&t);
        assert_eq!(
            text.matches("- … 1 more in the structured result").count(),
            if n > 40 { 3 } else { 0 }
        );
        let why = wire["why"].as_array().unwrap();
        assert_eq!(why.len(), 4);
        assert_eq!(why[0], why[3]);
        assert_eq!(why[0]["verdict"], "follows");
        assert_eq!(why[1]["verdict"], "ruled_out");
        assert_eq!(why[2]["verdict"], "open");
        for entry in [&why[0], &why[1], &why[3]] {
            let from = entry["from"].as_array().unwrap();
            assert_eq!(from.len(), n);
            assert!(from.iter().all(|ground| ground["needed"] == true));
            assert_eq!(from.iter().filter(|g| g["kind"] == "rule").count(), 1);
        }
    }
}

#[cfg(feature = "harness")]
#[test]
fn a_display_filter_counts_only_visible_facts_and_keeps_both_arrays_in_order() {
    use this_inert_generator::constraints;
    for n in [39, 40, 41] {
        // The last visible fact can change whether false names are shown.
        let mut all: Vec<_> = (0..n - 1).map(|i| format!("!v{i:02}")).collect();
        all.extend(["visible".into(), "other".into(), "!secret".into()]);
        let outcome = constraints::run(&json!({"constraints":[{"all":all}],"show":["v*"]}));
        let body = &outcome.text;
        assert!(body.contains("Shown true facts: visible"));
        assert!(!body.contains("secret"));
        assert_eq!(
            body.contains("Shown false facts: 40 (names omitted)"),
            n > 40
        );
        assert_eq!(body.contains("Shown false facts: v00, v01"), n <= 40);
        let data = outcome.structured.unwrap();
        let model = &data["solutions"][0];
        let mut off: Vec<_> = (0..n - 1).map(|i| format!("v{i:02}")).collect();
        off.push("secret".into());
        assert_eq!(model["false"], json!(off));
        assert_eq!(model["true"], json!(["visible", "other"]));
        assert_eq!(model.get("cost"), Some(&serde_json::Value::Null));
    }
}
