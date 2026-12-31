//! The DIMACS CLI end to end: verdicts, exit codes, malformed input.

use std::io::Write;
use std::process::{Command, Stdio};

fn run(input: &str) -> (i32, String, String) {
    run_args(&["-"], input)
}

fn run_args(args: &[&str], input: &str) -> (i32, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_dimacs-solve"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

#[test]
fn sat_verdict_model_and_exit_code() {
    let (code, stdout, _) = run("p cnf 2 2\n1 2 0\n-1 2 0\n");
    assert_eq!(code, 10);
    assert!(stdout.contains("s SATISFIABLE"), "{stdout}");
    assert!(stdout.contains("v "), "{stdout}");
    assert!(stdout.contains("c time_ms"), "{stdout}");
}

#[test]
fn unsat_verdict_and_exit_code() {
    let (code, stdout, _) = run("p cnf 1 2\n1 0\n-1 0\n");
    assert_eq!(code, 20);
    assert!(stdout.contains("s UNSATISFIABLE"), "{stdout}");
}

#[test]
fn malformed_input_is_refused_cleanly() {
    let (code, stdout, stderr) = run("p cnf 2 1\n1 3 0\n");
    assert_eq!(code, 2);
    assert!(!stdout.contains("s "), "{stdout}");
    assert!(stderr.contains("line 2"), "{stderr}");
}

#[test]
fn unsat_refutation_is_replayed_before_the_verdict() {
    let (code, stdout, _) = run("p cnf 1 2\n1 0\n-1 0\n");
    assert_eq!(code, 20);
    assert!(stdout.contains("c refutation replayed"), "{stdout}");
}

#[test]
fn edge_cases_from_review() {
    // Empty clause: UNSAT. No variables, no clauses: SAT.
    let (code, stdout, _) = run("p cnf 1 1\n0\n");
    assert_eq!(code, 20, "{stdout}");
    assert!(stdout.contains("s UNSATISFIABLE"), "{stdout}");
    let (code, stdout, _) = run("p cnf 0 0\n");
    assert_eq!(code, 10, "{stdout}");
    assert!(stdout.contains("s SATISFIABLE"), "{stdout}");
    // Tautology and repeated literal: correct models.
    let (code, stdout, _) = run("p cnf 1 1\n1 -1 0\n");
    assert_eq!(code, 10, "{stdout}");
    assert!(
        stdout.contains("v 1 0") || stdout.contains("v -1 0"),
        "{stdout}"
    );
    let (code, stdout, _) = run("p cnf 1 1\n1 1 0\n");
    assert_eq!(code, 10, "{stdout}");
    assert!(stdout.contains("v 1 0"), "{stdout}");
}

#[test]
fn bounded_search_ends_unknown_with_exit_zero() {
    // Pigeonhole 5 into 4: far past one step, so the bound decides.
    let mut input = String::from("p cnf 20 45\n");
    for pigeon in 0..5 {
        for hole in 0..4 {
            input.push_str(&format!("{} ", pigeon * 4 + hole + 1));
        }
        input.push_str("0\n");
    }
    for hole in 0..4 {
        for a in 0..5 {
            for b in a + 1..5 {
                input.push_str(&format!("-{} -{} 0\n", a * 4 + hole + 1, b * 4 + hole + 1));
            }
        }
    }
    let (code, stdout, _) = run_args(&["--steps", "1", "-"], &input);
    assert_eq!(code, 0, "{stdout}");
    assert!(stdout.contains("s UNKNOWN"), "{stdout}");
}

#[test]
fn usage_and_io_errors_exit_two() {
    for (args, needle) in [
        (vec![], "missing instance path"),
        (vec!["--steps"], "--steps needs a number"),
        (vec!["--steps", "x", "-"], "--steps needs a number"),
        (vec!["--seed"], "--seed needs a number"),
        (
            vec!["--proof-literals"],
            "--proof-literals needs a positive number",
        ),
        (
            vec!["--proof-literals", "0", "-"],
            "--proof-literals needs a positive number",
        ),
        (vec!["a.cnf", "b.cnf"], "one instance at a time"),
        (
            vec!["/nonexistent/nope.cnf"],
            "reading /nonexistent/nope.cnf",
        ),
    ] {
        let (code, stdout, stderr) = run_args(&args, "");
        assert_eq!(code, 2, "{args:?}: {stdout} {stderr}");
        assert!(
            stderr.contains(needle),
            "{args:?}: {stderr} lacks {needle:?}"
        );
        assert!(!stdout.contains("s "), "{args:?}: {stdout}");
    }
    let (code, _, stderr) = run_args(&["--help"], "");
    assert_eq!(code, 2);
    assert!(stderr.contains("usage: dimacs-solve"), "{stderr}");
}

#[test]
fn strict_parser_refusals_name_line_and_column() {
    for (input, needle) in [
        ("p cnf 2 1\n+1 0\n", "line 2"),
        ("p cnf 2 1\n1 -0\n", "column 3"),
        ("p cnf 2 1\np cnf 2 1\n1 0\n", "duplicate header"),
        ("p cnf 2 1\n1 0\n-2 0\n", "line 3"),
    ] {
        let (code, stdout, stderr) = run(input);
        assert_eq!(code, 2, "{input:?}: {stdout} {stderr}");
        assert!(
            stderr.contains(needle),
            "{input:?}: {stderr} lacks {needle:?}"
        );
    }
}

#[test]
fn proof_log_bound_ends_unknown_named_never_unreplayed_unsat() {
    // Pigeonhole 5 into 4 is UNSAT, but its refutation needs far more
    // than ten proof literals: the bounded log must end the search
    // UNKNOWN and say so, not print an unreplayed verdict.
    let mut input = String::from("p cnf 20 45\n");
    for pigeon in 0..5 {
        for hole in 0..4 {
            input.push_str(&format!("{} ", pigeon * 4 + hole + 1));
        }
        input.push_str("0\n");
    }
    for hole in 0..4 {
        for a in 0..5 {
            for b in a + 1..5 {
                input.push_str(&format!("-{} -{} 0\n", a * 4 + hole + 1, b * 4 + hole + 1));
            }
        }
    }
    let (code, stdout, _) = run_args(&["--proof-literals", "10", "-"], &input);
    assert_eq!(code, 0, "{stdout}");
    assert!(stdout.contains("s UNKNOWN"), "{stdout}");
    assert!(stdout.contains("c proof log bound reached"), "{stdout}");
    assert!(!stdout.contains("UNSATISFIABLE"), "{stdout}");
    // The same instance under the default bound still refutes, replayed.
    let (code, stdout, _) = run(&input);
    assert_eq!(code, 20, "{stdout}");
    assert!(stdout.contains("c refutation replayed"), "{stdout}");
}
