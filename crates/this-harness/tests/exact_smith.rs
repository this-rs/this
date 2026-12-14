use async_trait::async_trait;
use futures::executor::block_on;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use this_harness::exact_smith::{
    Operation, SmithError, SmithEvidenceSink, SmithReport, SmithStorageError, SmithTool,
    SmithWitness, TOOL, smith,
};
use this_harness::{
    Cancel, Delta, Failure, Finish, Harness, Limits, Reply, Request, ToolCall, Toolbox, Toolboxes,
    Transport,
};

fn gcd(mut a: i64, mut b: i64) -> i64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.abs()
}

#[test]
fn exact_invariants_agree_with_independent_minors() {
    for a in -2..=2 {
        for b in -2..=2 {
            for c in -2..=2 {
                for d in -2..=2 {
                    let matrix = vec![vec![a, b], vec![c, d]];
                    let result = smith(&matrix).unwrap();
                    let first = gcd(gcd(a, b), gcd(c, d));
                    let second = if first == 0 {
                        0
                    } else {
                        (a * d - b * c).abs() / first
                    };
                    assert_eq!(
                        result.diagonal,
                        [first.to_string(), second.to_string()],
                        "{matrix:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn rectangular_matrices_match_gcd_of_entries_and_all_maximal_minors() {
    for seed in 0..127_i64 {
        let v = |i: i64| (seed * (i * 11 + 23) + i * i * 31 + seed * seed * (i + 3)) % 109 - 54;
        let matrix = vec![vec![v(0), v(1), v(2)], vec![v(3), v(4), v(5)]];
        let first = matrix.iter().flatten().copied().fold(0, gcd);
        let mut maximal = 0;
        for i in 0..3 {
            for j in i + 1..3 {
                maximal = gcd(
                    maximal,
                    matrix[0][i] * matrix[1][j] - matrix[0][j] * matrix[1][i],
                );
            }
        }
        let second = if first == 0 { 0 } else { maximal / first };
        assert_eq!(
            smith(&matrix).unwrap().diagonal,
            [first.to_string(), second.to_string()]
        );
    }
}

#[test]
fn uncertified_diagonal_and_non_invertible_edits_are_rejected() {
    let matrix = vec![vec![4, 0], vec![0, 6]];
    let report = smith(&matrix).unwrap();
    assert_eq!(report.diagonal, ["2", "12"]);
    let mut bad = report.clone();
    bad.diagonal[1] = "14".into();
    assert_eq!(bad.verify(&matrix), Err(SmithError::Certificate));
    let mut bad = report.clone();
    bad.operations.splice(
        0..0,
        [Operation::AddRow {
            dst: 0,
            src: 0,
            factor: "1".into(),
        }],
    );
    assert_eq!(bad.verify(&matrix), Err(SmithError::Certificate));
    assert_ne!(
        report.verified_id(&matrix).unwrap(),
        smith(&[vec![2, 0], vec![0, 12]])
            .unwrap()
            .verified_id(&[vec![2, 0], vec![0, 12]])
            .unwrap()
    );
    assert_eq!(
        SmithReport { rows: 3, ..report }.verify(&matrix),
        Err(SmithError::Certificate)
    );
    let d = SmithReport {
        schema: "smith/v1".into(),
        rows: 2,
        cols: 2,
        diagonal: vec!["4".into(), "6".into()],
        operations: vec![],
    };
    assert_eq!(
        d.verify(&matrix),
        Err(SmithError::Certificate),
        "same diagonal is insufficient"
    );
}

#[test]
fn rejects_fractional_ragged_over_budget_and_extra_fields() {
    for input in [
        json!({"matrix":[[1.5]]}),
        json!({"matrix":[[1],[]]}),
        json!({"matrix":[[1000001]]}),
        json!({"matrix":[[1]],"graph":"untrusted"}),
        json!({"matrix":[[1,2],[3]]}),
        json!({"matrix":[]}),
    ] {
        let result = SmithTool::execute(&input);
        assert!(result.invalid_arguments, "{input}");
        assert!(result.structured.is_none());
    }
}

#[derive(Default)]
struct Recorder(RefCell<Vec<SmithWitness>>, Cell<bool>);
#[async_trait(?Send)]
impl SmithEvidenceSink for Recorder {
    async fn record_verified(
        &self,
        witness: &SmithWitness,
        cancel: &Cancel,
    ) -> Result<(), SmithStorageError> {
        assert!(!cancel.is_cancelled());
        witness.verify().unwrap();
        self.0.borrow_mut().push(witness.clone());
        if self.1.get() {
            Err(SmithStorageError)
        } else {
            Ok(())
        }
    }
}
fn call() -> ToolCall {
    ToolCall {
        id: "s1".into(),
        name: TOOL.into(),
        arguments: json!({"matrix":[[4,0],[0,6]]}),
    }
}
struct Script(Cell<usize>);
#[async_trait(?Send)]
impl Transport for Script {
    async fn stream(&self, request: &Request, _: &Cancel, emit: Delta) -> Result<Reply, Failure> {
        let tour = self.0.get();
        self.0.set(tour + 1);
        assert!(request.tools().iter().any(|tool| tool.name == TOOL));
        if tour == 0 {
            return Ok(Reply {
                calls: vec![call()],
                finish: Finish::Tools,
                ..Reply::default()
            });
        }
        assert_eq!(tour, 1);
        let m = request.openai_messages();
        let data = m
            .as_array()
            .unwrap()
            .iter()
            .find(|msg| msg["role"] == "tool")
            .unwrap()["content"]
            .as_str()
            .unwrap();
        assert!(
            data.contains("diagonal [2, 12]") && data.contains("Witness recorded by the host.")
        );
        assert!(
            !data.contains("swap_cols"),
            "do not stuff the transcript with the certificate"
        );
        emit("The certified invariants are 2 and 12.");
        Ok(Reply {
            text: "The certified invariants are 2 and 12.".into(),
            finish: Finish::Stop,
            ..Reply::default()
        })
    }
}

#[test]
fn real_harness_turn_verifies_and_records_typed_witness_before_reporting() {
    let sink = Rc::new(Recorder::default());
    let transport = Rc::new(Script(Cell::new(0)));
    let tools = Toolboxes::new().with(Rc::new(SmithTool::with_evidence(sink.clone())));
    let harness = Harness::new(
        "Exact calculator",
        Limits::default(),
        transport.clone(),
        Rc::new(tools),
        |_| {},
    );
    block_on(harness.send("Reduce an integer presentation."));
    assert_eq!(transport.0.get(), 2);
    let records = sink.0.borrow();
    assert_eq!(records.len(), 1);
    let witness = &records[0];
    assert_eq!(witness.report.diagonal, ["2", "12"]);
    witness.verify().unwrap();
    let mut tampered = witness.clone();
    tampered.matrix[1][1] = 8;
    assert!(tampered.verify().is_err());
    let roundtrip =
        serde_json::from_value::<SmithWitness>(serde_json::to_value(witness).unwrap()).unwrap();
    assert_eq!(&roundtrip, witness);
}

#[test]
fn defaults_to_no_recording_and_never_promises_a_failed_commit() {
    let no_store = block_on(SmithTool::default().call(&call()));
    assert!(!no_store.text.contains("recorded"));
    let sink = Rc::new(Recorder::default());
    sink.1.set(true);
    let tool = SmithTool::with_evidence(sink.clone());
    let out = block_on(tool.call(&call()));
    assert!(out.text.contains("storage not confirmed"));
    let witness =
        serde_json::from_value::<SmithWitness>(out.structured.unwrap_or(Value::Null)).unwrap();
    witness.verify().unwrap();
    let cancel = Cancel::new();
    cancel.cancel();
    assert!(
        block_on(tool.call_with_cancel(&call(), &cancel))
            .structured
            .is_none()
    );
    assert_eq!(sink.0.borrow().len(), 1);
}
