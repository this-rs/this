//! The DIMACS CLI end to end: verdicts, exit codes, malformed input.

use std::io::Write;
use std::process::{Command, Stdio};

fn run(input: &str) -> (i32, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_dimacs-solve"))
        .arg("-")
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
