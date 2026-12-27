//! Optional single-checker modes for trusted local files and LRAT-TRIM 0.2.1-rc3.
//! No solver is invoked. Never use a partial output directory after an error.
use super::lrat;
use super::reference::{Snapshot, VERSION, require, run, trim_comment, trim_ok, trim_positive};
use std::{ffi::OsString, fs, io, path::Path, process::Command};

const FORWARD: &str = "c forward checking all clauses without trimming proof";
const WARNING: &str = "c WARNING no empty clause added in input CNF nor input proof";
const INCOMPLETE: &str = "c no empty clause found and checked";

fn prefix_ok(code: Option<i32>, stdout: &[u8], stderr: &[u8]) -> bool {
    if code != Some(0) || !stderr.is_empty() || !stdout.is_ascii() || !stdout.ends_with(b"\n") {
        return false;
    }
    let mut expected = [VERSION, FORWARD, WARNING, INCOMPLETE]
        .into_iter()
        .peekable();
    for line in std::str::from_utf8(stdout)
        .expect("ASCII checked")
        .split_terminator('\n')
    {
        if expected.next_if_eq(&line).is_some() {
            continue;
        }
        if !trim_comment(line) || [VERSION, FORWARD, WARNING, INCOMPLETE].contains(&line) {
            return false;
        }
    }
    expected.next().is_none()
}

pub fn dispatch(args: &[OsString]) -> io::Result<()> {
    let [flag, formula, proof, output, tool, extra @ ..] = args else {
        return Err(io::Error::other(
            "expected MODE CNF PROOF NEW_OUTPUT LRAT_TRIM",
        ));
    };
    let mode = flag.to_str().unwrap_or_default();
    let writer = match extra {
        [] => tool,
        [writer] if matches!(mode, "--trim-ascii" | "--trim-binary" | "--core") => writer,
        _ => return Err(io::Error::other("unexpected writer argument")),
    };
    let mut cmd = Command::new(writer);
    match mode {
        "--trim" | "--trim-binary" => {}
        "--forward" | "--prefix" => {
            cmd.arg("-S");
        }
        "--resolution" => {
            cmd.arg("-s");
        }
        "--trim-ascii" | "--core" => {
            cmd.arg("-a");
        }
        _ => return Err(io::Error::other("unknown LRAT-TRIM mode")),
    }

    fs::create_dir(output)?;
    let dir = Path::new(output).canonicalize()?;
    let source = Snapshot::copy(&dir, "input.cnf", formula)?;
    let proof_file = Snapshot::copy(&dir, "input.lrat", proof)?;
    // The pinned program determines the role of the second path
    // (input versus output) from the first byte of the first file.
    require(
        matches!(source.data.first(), Some(b'p' | b'c')),
        "expected DIMACS starting with p or c",
    )?;
    let cnf = &source.path;
    let trace = &proof_file.path;
    cmd.arg(cnf).arg(trace);
    let product = match mode {
        "--trim-ascii" => Some((cnf.clone(), dir.join("reduced.lrat"))),
        "--trim-binary" => Some((cnf.clone(), dir.join("reduced.lrit"))),
        "--core" => Some((dir.join("core.cnf"), dir.join("core.lrat"))),
        _ => None,
    };
    if let Some((premises, reduced)) = &product {
        cmd.arg(reduced);
        if mode == "--core" {
            cmd.arg(premises);
        }
    }
    // A separate writer never replaces the independent checker, even
    // on the source pair. The product is checked again below.
    if !extra.is_empty() {
        trim_positive(&dir, "original", Command::new(tool).arg(cnf).arg(trace))?;
        source.unchanged()?;
        proof_file.unchanged()?;
    }
    let out = run(&dir, "lrat-trim", &mut cmd)?;
    source.unchanged()?;
    proof_file.unchanged()?;
    if mode == "--prefix" {
        require(
            prefix_ok(out.status.code(), &out.stdout, &out.stderr),
            "expected a checked prefix without conclusion",
        )?;
        println!("INCOMPLETE  LRAT-TRIM checked a prefix without a conclusion");
        return Ok(());
    }
    require(
        trim_ok(out.status.code(), &out.stdout, &out.stderr),
        "no clean LRAT-TRIM verdict",
    )?;
    let messages = std::str::from_utf8(&out.stdout).expect("ASCII checked");

    if mode == "--resolution" {
        // A resolution-chain check is supplementary. The published
        // 'tautology' rejection fixture also has a total all-true model.
        trim_positive(&dir, "standard", Command::new(tool).arg(cnf).arg(trace))?;
        source.unchanged()?;
        proof_file.unchanged()?;
    }
    if mode == "--forward" {
        require(
            messages.lines().any(|l| l == FORWARD),
            "forward mode not confirmed",
        )?;
    }
    if let Some((premises, reduced)) = product {
        let data = fs::read(&reduced)?;
        let base = fs::read(&premises)?;
        require(
            matches!(base.first(), Some(b'p' | b'c')),
            "missing DIMACS output",
        )?;
        if mode == "--core" {
            lrat::check_core(&source.data, &base).map_err(io::Error::other)?;
        }
        require(!data.is_empty(), "missing trimmed proof")?;
        if mode == "--trim-binary" {
            require(
                matches!(data.first(), Some(b'a' | b'd')),
                "expected binary LRAT",
            )?;
        } else {
            require(
                data.is_ascii() && data.ends_with(b"\n"),
                "expected text LRAT",
            )?;
        }
        trim_positive(
            &dir,
            "replay",
            Command::new(tool).arg(&premises).arg(&reduced),
        )?;
        require(
            fs::read(&premises)? == base && fs::read(&reduced)? == data,
            "output changed during replay",
        )?;
        source.unchanged()?;
        proof_file.unchanged()?;
    }
    println!("VERIFIED  LRAT-TRIM ({mode})");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prefix_is_never_an_unsat_verdict() {
        let good = format!("{VERSION}\n{FORWARD}\n{WARNING}\n{INCOMPLETE}\n");
        assert!(prefix_ok(Some(0), good.as_bytes(), b""));
        assert!(!trim_ok(Some(0), good.as_bytes(), b""));
        for code in [None, Some(1), Some(20)] {
            assert!(!prefix_ok(code, good.as_bytes(), b""));
        }
        assert!(!prefix_ok(Some(0), good.as_bytes(), b"error"));
        for bad in [
            good.replace(FORWARD, "c backward"),
            good.replace(WARNING, "c no conclusion"),
            good.replace(INCOMPLETE, "c other"),
            format!("{good}s VERIFIED\n"),
            format!("{good}{WARNING}\n"),
            format!("{good}c WARNING unexpected\n"),
            format!("{good}c ERROR\n"),
            good.trim_end().to_owned(),
        ] {
            assert!(!prefix_ok(Some(0), bad.as_bytes(), b""));
        }
    }

    #[test]
    fn flags_and_arity_are_checked_before_io() {
        assert!(dispatch(&[]).is_err());
        let args = ["--other", "unknown", "unknown", "unknown", "unknown"].map(OsString::from);
        assert!(
            dispatch(&args)
                .unwrap_err()
                .to_string()
                .contains("unknown LRAT-TRIM mode")
        );
    }
}
