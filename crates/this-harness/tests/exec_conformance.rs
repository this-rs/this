//! The unchanged PO EXEC fixtures are the cross-runtime contract.
//! Compile-time fixtures keep the runner usable on wasm, without filesystem I/O.

use std::cell::Cell;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::Value;
use this_harness::exec::{Budget, DispatchError, Dispatcher, Pipeline, run};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    name: String,
    why: String,
    budget: Budget,
    stubs: Vec<Stub>,
    pipeline: Pipeline,
    expect: Expected,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stub {
    tool: String,
    args: Option<Value>,
    response: Option<Value>,
    error: Option<String>,
    reason: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Expected {
    result: Option<Value>,
    result_len: Option<usize>,
    error_prefix: Option<String>,
    calls: usize,
    skipped: Option<usize>,
}

struct Stubs {
    stubs: Vec<Stub>,
    // Deliberately non-Sync: this is also a test of the harness's ?Send port.
    calls: Cell<usize>,
}

#[async_trait(?Send)]
impl Dispatcher for Stubs {
    async fn call(&self, tool: &str, args: Value) -> Result<Value, DispatchError> {
        self.calls.set(self.calls.get() + 1);
        let stub = self
            .stubs
            .iter()
            .find(|stub| stub.tool == tool && stub.args.as_ref().is_none_or(|want| want == &args))
            .ok_or_else(|| DispatchError::failed(format!("no stub for {tool} with {args}")))?;
        let reason = stub.reason.as_deref().unwrap_or("fixture refusal");
        match stub.error.as_deref() {
            None => Ok(stub.response.clone().unwrap_or(Value::Null)),
            Some("refused") => Err(DispatchError::refused(reason)),
            Some("needs_human") => Err(DispatchError::needs_human(reason)),
            Some(_) => Err(DispatchError::failed(reason)),
        }
    }
}

const FIXTURES: &[(&str, &str)] = &[
    (
        "budget_calls",
        include_str!("conformance/budget_calls.json"),
    ),
    (
        "fanout_projection",
        include_str!("conformance/fanout_projection.json"),
    ),
    (
        "needs_a_human",
        include_str!("conformance/needs_a_human.json"),
    ),
    (
        "skip_on_error",
        include_str!("conformance/skip_on_error.json"),
    ),
];

async fn check(fixture: Fixture) -> Result<(), String> {
    if fixture.why.trim().is_empty() {
        return Err(format!(
            "{}: a fixture must explain its purpose",
            fixture.name
        ));
    }
    let stubs = Stubs {
        stubs: fixture.stubs,
        calls: Cell::new(0),
    };
    let outcome = run(&fixture.pipeline, &stubs, &fixture.budget).await;
    let fail = |what: &str| format!("{}: {what}", fixture.name);
    match (fixture.expect.error_prefix, outcome) {
        (Some(prefix), Err(error)) if error.to_string().starts_with(&prefix) => {}
        (Some(prefix), other) => {
            return Err(fail(&format!("expected {prefix}, got {other:?}")));
        }
        (None, Err(error)) => return Err(fail(&error.to_string())),
        (None, Ok(projection)) => {
            if fixture
                .expect
                .result
                .as_ref()
                .is_some_and(|want| want != &projection.value)
            {
                return Err(fail(&format!("result differs: {:?}", projection.value)));
            }
            if fixture
                .expect
                .result_len
                .is_some_and(|want| projection.value.as_array().map(Vec::len) != Some(want))
            {
                return Err(fail("result length differs"));
            }
            if fixture
                .expect
                .skipped
                .is_some_and(|want| want != projection.stats.skipped.len())
            {
                return Err(fail("skipped count differs"));
            }
        }
    }
    if stubs.calls.get() != fixture.expect.calls {
        return Err(fail(&format!(
            "expected {} calls, got {}",
            fixture.expect.calls,
            stubs.calls.get()
        )));
    }
    Ok(())
}

#[test]
fn unchanged_po_fixtures_hold_in_the_non_send_runtime() {
    futures::executor::block_on(async {
        for (name, raw) in FIXTURES {
            let fixture: Fixture = serde_json::from_str(raw).expect("fixture parses");
            assert_eq!(fixture.name, *name);
            check(fixture)
                .await
                .unwrap_or_else(|error| panic!("{error}"));
        }
    });
}

#[test]
fn an_altered_fixture_expectation_fails_the_same_runner() {
    futures::executor::block_on(async {
        let mut fixture: Fixture = serde_json::from_str(FIXTURES[1].1).unwrap();
        fixture.expect.result = Some(serde_json::json!({"silently_changed": true}));
        assert!(check(fixture).await.unwrap_err().contains("result differs"));
    });
}
