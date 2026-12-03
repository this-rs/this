//! Hard limits and human decisions cannot be downgraded by a continuation policy.

use std::cell::Cell;

use async_trait::async_trait;
use serde_json::{Value, json};
use this_harness::exec::{Budget, DispatchError, Dispatcher, Pipeline, PipelineError, run};

#[derive(Default)]
struct Local {
    calls: Cell<usize>,
}

#[async_trait(?Send)]
impl Dispatcher for Local {
    async fn call(&self, tool: &str, args: Value) -> Result<Value, DispatchError> {
        self.calls.set(self.calls.get() + 1);
        match tool {
            "human" => Err(DispatchError::needs_human("approval required")),
            "refused" => Err(DispatchError::refused("read-only")),
            _ => Ok(args),
        }
    }
}

#[test]
fn derived_values_are_bounded_before_template_concat_and_projection_growth() {
    futures::executor::block_on(async {
        for operation in [
            json!({"template":"{{$blob}}{{$blob}}{{$blob}}{{$blob}}"}),
            json!({"concat":["$blob","$blob","$blob","$blob"]}),
            json!({"select":"$blob","fields":[
                {"from":"$blob","as":"a"}, {"from":"$blob","as":"b"},
                {"from":"$blob","as":"c"}, {"from":"$blob","as":"d"}
            ]}),
            json!({"call":"echo","args":["$blob","$blob","$blob","$blob"]}),
            json!({"map":"$records","call":"echo","args":["$blob","$blob","$blob","$blob"]}),
        ] {
            let dispatcher = Local::default();
            let p = pipeline(json!([
                {"concat":[[0]],"save":"records"},
                {"call":"echo","args":"x".repeat(4096),"save":"blob"},
                operation,
                {"call":"echo"}
            ]));
            let error = run(
                &p,
                &dispatcher,
                &Budget {
                    max_bytes: 16 * 1024,
                    ..Budget::default()
                },
            )
            .await
            .unwrap_err();
            assert!(
                matches!(
                    error,
                    PipelineError::Budget {
                        what: "intermediate bytes",
                        ..
                    }
                ),
                "{error}"
            );
            assert_eq!(
                dispatcher.calls.get(),
                1,
                "skip cannot continue after materialization exhaustion"
            );
        }
    });
}

#[test]
fn oversized_literals_fail_preflight_without_any_tool_effect() {
    futures::executor::block_on(async {
        let dispatcher = Local::default();
        let p = pipeline(json!([
            {"call":"echo"},
            {"concat":["x".repeat(20_000)]}
        ]));
        let error = run(
            &p,
            &dispatcher,
            &Budget {
                max_bytes: 16 * 1024,
                ..Budget::default()
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(
            error,
            PipelineError::Budget {
                what: "intermediate bytes",
                ..
            }
        ));
        assert_eq!(dispatcher.calls.get(), 0);
    });
}

fn pipeline(steps: Value) -> Pipeline {
    serde_json::from_value(json!({"on_error": "skip", "steps": steps})).unwrap()
}

#[test]
fn a_human_decision_stops_even_under_skip() {
    futures::executor::block_on(async {
        let dispatcher = Local::default();
        let p = pipeline(json!([{"call":"human"}, {"call":"echo"}]));
        let error = run(&p, &dispatcher, &Budget::default()).await.unwrap_err();
        assert!(matches!(error, PipelineError::NeedsHuman { step: 0, .. }));
        assert_eq!(dispatcher.calls.get(), 1);
    });
}

#[test]
fn a_human_decision_in_a_map_stops_even_under_skip() {
    futures::executor::block_on(async {
        let dispatcher = Local::default();
        let p = pipeline(json!([
            {"call":"echo", "args":[1,2], "save":"rows"},
            {"map":"$rows", "call":"human"},
            {"call":"echo"}
        ]));
        let error = run(&p, &dispatcher, &Budget::default()).await.unwrap_err();
        assert!(matches!(error, PipelineError::NeedsHuman { step: 1, .. }));
        assert_eq!(dispatcher.calls.get(), 2);
    });
}

#[test]
fn hard_call_and_byte_budgets_cannot_be_swallowed() {
    futures::executor::block_on(async {
        for budget in [
            Budget {
                max_calls: 0,
                ..Budget::default()
            },
            Budget {
                max_bytes: 0,
                ..Budget::default()
            },
        ] {
            let dispatcher = Local::default();
            let p = pipeline(json!([{"call":"echo", "args":{}}, {"call":"echo"}]));
            let error = run(&p, &dispatcher, &budget).await.unwrap_err();
            assert!(matches!(error, PipelineError::Budget { .. }));
            assert!(dispatcher.calls.get() <= 1);
        }
    });
}

#[test]
fn a_map_call_budget_stops_instead_of_appending_budget_errors() {
    futures::executor::block_on(async {
        let dispatcher = Local::default();
        let p = pipeline(json!([
            {"call":"echo", "args":[1,2,3], "save":"rows"},
            {"map":"$rows", "call":"echo", "args":"$"},
            {"call":"echo"}
        ]));
        let budget = Budget {
            max_calls: 2,
            ..Budget::default()
        };
        let error = run(&p, &dispatcher, &budget).await.unwrap_err();
        assert!(matches!(
            error,
            PipelineError::Budget {
                what: "tool calls",
                ..
            }
        ));
        assert_eq!(dispatcher.calls.get(), 2);
    });
}

#[test]
fn a_skipped_permission_refusal_is_still_visible() {
    futures::executor::block_on(async {
        let dispatcher = Local::default();
        let p = pipeline(json!([{"call":"refused"}, {"call":"echo", "args":"ok"}]));
        let out = run(&p, &dispatcher, &Budget::default()).await.unwrap();
        assert_eq!(out.value, json!("ok"));
        assert_eq!(out.stats.calls, 2);
        assert!(
            out.to_json()["kept_out"]["skipped"][0]["error"]
                .as_str()
                .unwrap()
                .starts_with("tool_refused:")
        );
    });
}

#[test]
fn malformed_operands_are_rejected_before_any_effect() {
    futures::executor::block_on(async {
        for invalid in [
            json!({"map":"$rows"}),
            json!({"filter":"$rows"}),
            json!({"select":"$rows", "call":"echo"}),
            json!({"call":"echo", "fields":["x"]}),
        ] {
            let dispatcher = Local::default();
            let p = pipeline(json!([{"call":"echo", "args":[]}, invalid]));
            assert!(run(&p, &dispatcher, &Budget::default()).await.is_err());
            assert_eq!(dispatcher.calls.get(), 0, "preflight must precede effects");
        }
    });
}

#[test]
fn predicate_operators_and_unicode_count_are_portable() {
    futures::executor::block_on(async {
        let dispatcher = Local::default();
        let mut p = pipeline(json!([
            {"call":"echo", "args":[
                {"n":1,"text":"préfixe-fin","present":true,"empty":[]},
                {"n":2,"text":"other","present":true,"empty":[]}
            ], "save":"rows"},
            {"filter":"$rows", "when":{"and":[
                {"ne":["$.n",2]}, {"gt":["$.n",0]}, {"ge":["$.n",1]},
                {"lt":["$.n",2]}, {"le":["$.n",1]},
                {"contains":["$.text","fixe"]}, {"starts_with":["$.text","pré"]},
                {"ends_with":["$.text","fin"]}, {"exists":"$.present"},
                {"empty":"$.empty"}, {"not":{"exists":"$.missing"}},
                {"or":[false,{"eq":["$.n",1]}]}
            ]}, "save":"kept"},
            {"select":"$kept", "fields":[{"from":"text","as":"name"}], "first":true},
            {"count":"$.name"}
        ]));
        p.on_error = None;
        let out = run(&p, &dispatcher, &Budget::default()).await.unwrap();
        assert_eq!(out.value, json!(11));
    });
}
