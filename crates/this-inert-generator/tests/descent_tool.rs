//! `descend_scales`: what a model asking for a descent reads, and what the thing it descends
//! into is left like.
#![cfg(feature = "harness")]

use futures::executor::block_on;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;
use this_harness::{ToolCall, Toolbox};
use this_inert_generator::descent::{Below, DescentTool, Limits, Named, Question, Scales};

/// A length cut in two at each scale: the middle is taken, the two ends are cut again. What is
/// left in a part is its length, so a descent stops where little is left.
#[derive(Default)]
struct Cuts {
    settled: Vec<i64>,
}
impl Scales for Cuts {
    type Part = i64;
    fn question(&mut self, length: &i64) -> Question {
        // Three pieces; the middle one is worth the most, and the ends cannot both be taken.
        let _ = length;
        Question {
            worth: vec![1, 3, 1],
            apart: vec![[0, 2]],
            ..Question::default()
        }
    }
    fn settle(&mut self, length: &i64, taken: &[u32]) -> Vec<Below<i64>> {
        self.settled.push(*length);
        taken
            .iter()
            .map(|r| Below {
                part: length / 3,
                left: length / 3,
                because: vec![*r],
            })
            .collect()
    }
    fn unsettle(&mut self, length: &i64, _: &[u32]) {
        assert_eq!(self.settled.pop(), Some(*length), "taken back out of order");
    }
}
impl Named for Cuts {
    fn tops(&mut self) -> Vec<String> {
        vec!["whole".into()]
    }
    fn named(&mut self, name: &str) -> Option<(i64, i64)> {
        (name == "whole").then_some((81, 81))
    }
}

fn tool() -> DescentTool<Cuts> {
    DescentTool::over(Rc::new(RefCell::new(Cuts::default())))
}

fn called(tool: &DescentTool<Cuts>, arguments: Value) -> this_harness::Outcome {
    block_on(tool.call(&ToolCall {
        id: "c1".into(),
        name: "descend_scales".into(),
        arguments,
    }))
}

#[test]
fn what_a_model_is_offered_says_where_it_may_start() {
    let specs = tool().specs();
    assert_eq!(specs.len(), 1);
    assert_eq!(specs[0].name, "descend_scales");
    assert!(
        specs[0].description.contains("starts from: whole"),
        "{}",
        specs[0].description
    );
    // A descent settles into the thing: it writes, and never two at once.
    assert!(!specs[0].parallel_safe);
    let declared = tool().declarations();
    assert_eq!(declared.len(), 1);
    assert_eq!(declared[0].effect, this_harness::Effect::Write);
}

#[test]
fn a_descent_says_every_scale_and_what_it_let_be() {
    let out = called(&tool(), json!({"from": ["whole"], "enough": 3}));
    assert!(out.refused.is_none() && out.failed.is_none(), "{out:?}");
    assert!(
        out.text.starts_with("DESCENDED from whole."),
        "{}",
        out.text
    );
    assert!(out.text.contains("proved the best"), "{}", out.text);
    assert!(out.text.contains("let be"), "{}", out.text);
    let said = out.structured.unwrap();
    assert_eq!(said["descended"], json!(true));
    let scales = said["scales"].as_array().unwrap();
    // 81 → 27 → 9 → 3, and below `enough` nobody goes down.
    assert!(scales.len() >= 3, "{scales:?}");
    assert_eq!(scales[0]["parts"], json!(1));
    // Nothing is reported as the best without being proved so.
    for s in scales {
        assert_eq!(s["parts"], s["proved"], "{s}");
        assert_eq!(s["worth"], s["most"], "{s}");
    }
}

#[test]
fn going_down_further_than_the_host_allows_is_refused_quietly() {
    let narrow = tool().within(Limits {
        enough: 27,
        ..Limits::default()
    });
    let out = called(&narrow, json!({"from": ["whole"], "enough": 1}));
    let said = out.structured.unwrap();
    let scales = said["scales"].as_array().unwrap();
    // The host said 27: asking for 1 settles 81 and 27, and no deeper. What is below is let be,
    // and the answer says how much is left in it rather than passing it over in silence.
    assert_eq!(scales[0]["parts"], json!(1));
    assert_eq!(scales[1]["parts"], json!(2));
    assert_eq!(scales[2]["parts"], json!(0), "{}", out.text);
    assert_eq!(scales[2]["let_be"], json!(4), "{}", out.text);
    assert!(scales[2]["let_be_left"].as_i64().unwrap() > 0);
}

#[test]
fn a_part_that_is_not_there_is_said_before_anything_is_settled() {
    let thing = Rc::new(RefCell::new(Cuts::default()));
    let tool = DescentTool::over(thing.clone());
    for arguments in [json!({}), json!({"from": []}), json!({"from": ["elbow"]})] {
        let out = called(&tool, arguments.clone());
        assert!(out.invalid_arguments, "{arguments} {out:?}");
        assert!(
            out.text.contains("start from one of: whole"),
            "{}",
            out.text
        );
    }
    assert!(thing.borrow().settled.is_empty());
}

#[test]
fn another_tool_is_not_this_one() {
    let out = block_on(tool().call(&ToolCall {
        id: "c2".into(),
        name: "something_else".into(),
        arguments: json!({"from": ["whole"]}),
    }));
    assert_eq!(out.refused.as_deref(), Some("unknown tool"));
}
