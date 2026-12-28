//! Explicit delegation to the pinned cake_lpr checker. Only --cake may
//! certify UNSAT. A transformation, an interval or complete coverage alone
//! never implies that verdict. Intended for trusted inputs and executables.
use super::reference::{Snapshot, cake, cake_ok, require, run};
use std::{
    collections::BTreeSet,
    ffi::{OsStr, OsString},
    fs,
    io::{self, Write},
    path::Path,
    process::Command,
};

type Span = (usize, usize);

fn malformed() -> io::Error {
    io::Error::other("unexpected cake_lpr argument or output")
}

fn index(field: &str) -> io::Result<usize> {
    field
        .parse::<usize>()
        .ok()
        .filter(|n| n.to_string() == field)
        .ok_or_else(malformed)
}

fn span(field: &OsStr, count: usize) -> io::Result<Span> {
    let (a, b) = field
        .to_str()
        .and_then(|s| s.split_once('-'))
        .ok_or_else(malformed)?;
    let (a, b) = (index(a)?, index(b)?);
    require(a <= b && b <= count, "interval outside the summary")?;
    Ok((a, b))
}

// A chain, not just the union of the intervals, must reach the end.
// Sorting allows out-of-order reports without assuming all edges compose.
fn covers(mut edges: Vec<Span>, count: usize) -> bool {
    edges.sort_unstable();
    let mut reached = BTreeSet::from([0]);
    for (a, b) in edges {
        if reached.contains(&a) {
            reached.insert(b);
        }
    }
    reached.contains(&count)
}

// Only extract the two opaque file identifiers from an exact, single
// verdict for the requested interval. cake_lpr binds them to the staged
// files again when checking the range reports in --cover.
fn binding(bytes: &[u8], (a, b): Span) -> io::Result<&str> {
    let ids = std::str::from_utf8(bytes)
        .ok()
        .and_then(|s| s.strip_prefix("s VERIFIED RANGE "))
        .and_then(|s| s.strip_suffix(&format!(" {a}-{b}\n")))
        .ok_or_else(malformed)?;
    let (x, y) = ids.split_once(' ').ok_or_else(malformed)?;
    for token in [x, y] {
        require(
            token.len() == 32
                && token
                    .bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)),
            "invalid range identifiers",
        )?;
    }
    Ok(ids)
}

// This checks the shape of the checker's DIMACS output, not whether the
// input is satisfiable. Do not treat arbitrary stdout as a successful dump.
fn dump_ok(bytes: &[u8]) -> io::Result<()> {
    let mut lines = std::str::from_utf8(bytes)
        .ok()
        .and_then(|s| s.strip_suffix('\n'))
        .ok_or_else(malformed)?
        .split('\n');
    let header = lines
        .next()
        .ok_or_else(malformed)?
        .split_ascii_whitespace()
        .collect::<Vec<_>>();
    let ["p", "cnf", vars, count] = header[..] else {
        return Err(malformed());
    };
    let (vars, count) = (index(vars)?, index(count)?);
    let mut rows = 0;
    for line in lines {
        let mut fields = line.split_ascii_whitespace();
        if fields.next_back() != Some("0") {
            return Err(malformed());
        }
        for token in fields {
            let v = token.strip_prefix('-').unwrap_or(token);
            let v = index(v)?;
            if v == 0 || v > vars {
                return Err(malformed());
            }
        }
        rows += 1;
    }
    require(rows == count, "unexpected DIMACS row count")
}

fn clean(status: Option<i32>, stderr: &[u8]) -> io::Result<()> {
    require(
        status == Some(0) && stderr.is_empty(),
        "cake_lpr did not give a clean result, inspect its log",
    )
}

fn intervals(
    dir: &Path,
    tool: &Path,
    cnf: &Snapshot,
    summary: &Snapshot,
    pairs: &[OsString],
    cover: bool,
) -> io::Result<Vec<u8>> {
    let count = summary.data.split_inclusive(|&b| b == b'\n').count();
    let mut messages = Vec::new();
    let mut ids = None;
    let mut edges = Vec::new();
    for (k, pair) in pairs.as_chunks::<2>().0.iter().enumerate() {
        let bounds = span(&pair[0], count)?;
        let proof = Snapshot::copy(dir, &format!("proof-{k}.lpr"), &pair[1])?;
        let out = run(
            dir,
            &format!("range-{k}"),
            cake(tool, &cnf.path, &summary.path)
                .arg(&pair[0])
                .arg(&proof.path),
        )?;
        clean(out.status.code(), &out.stderr)?;
        proof.unchanged()?;
        cnf.unchanged()?;
        summary.unchanged()?;
        let actual = binding(&out.stdout, bounds)?;
        require(
            ids.get_or_insert_with(|| actual.to_owned()) == actual,
            "intervals refer to different files",
        )?;
        edges.push(bounds);
        messages.extend_from_slice(&out.stdout);
    }
    if !cover {
        return Ok(messages);
    }
    // No imported range attestations. Only our checked subprocess results.
    let reports = Snapshot::new(dir, "intervals.out", messages)?;
    let out = run(
        dir,
        "cover",
        cake(tool, &cnf.path, &summary.path)
            .arg("-check")
            .arg(&reports.path),
    )?;
    reports.unchanged()?;
    clean(out.status.code(), &out.stderr)?;
    require(covers(edges, count), "no verified chain covers the summary")?;
    require(
        out.stdout == format!("s VERIFIED INTERVALS COVER 0-{count}\n").as_bytes(),
        "unexpected coverage result",
    )?;
    Ok(out.stdout)
}

/// Arguments include the mode, but not the name of the executable.
pub fn dispatch(args: &[OsString]) -> io::Result<()> {
    let mode = args
        .first()
        .and_then(|s| s.to_str())
        .ok_or_else(malformed)?;
    let dest = match (mode, args.len()) {
        ("--cake", 5) => 3,
        ("--dump", 4) => 2,
        ("--transform", 6) => 4,
        ("--range", 7) => 5,
        ("--cover", n) if n >= 7 && n % 2 == 1 => 3,
        _ => {
            return Err(io::Error::other(
                "expected --cake CNF PROOF OUT CAKE, --dump CNF OUT CAKE, --transform CNF PROOF TARGET OUT CAKE, --range CNF SUMMARY I-J PROOF OUT CAKE, or --cover CNF SUMMARY OUT CAKE I-J PROOF [I-J PROOF ...]",
            ));
        }
    };
    fs::create_dir(&args[dest])?;
    let dir = fs::canonicalize(&args[dest])?;
    let tool = Path::new(&args[dest + 1]);
    let cnf = Snapshot::copy(&dir, "input.cnf", &args[1])?;
    let result = match mode {
        "--dump" => {
            let out = run(
                &dir,
                "dump",
                Command::new(tool)
                    .args(["--CML_HEAP_SIZE=64", "--CML_STACK_SIZE=32"])
                    .arg(&cnf.path),
            )?;
            clean(out.status.code(), &out.stderr)?;
            dump_ok(&out.stdout)?;
            out.stdout
        }
        "--cake" | "--transform" => {
            let proof = Snapshot::copy(&dir, "input.lpr", &args[2])?;
            let mut cmd = cake(tool, &cnf.path, &proof.path);
            let out = if mode == "--cake" {
                let out = run(&dir, "cake", &mut cmd)?;
                require(
                    cake_ok(out.status.code(), &out.stdout, &out.stderr),
                    "cake_lpr did not certify UNSAT",
                )?;
                out
            } else {
                let target = Snapshot::copy(&dir, "target.cnf", &args[3])?;
                let out = run(&dir, "transform", cmd.arg(&target.path))?;
                clean(out.status.code(), &out.stderr)?;
                target.unchanged()?;
                require(
                    out.stdout == b"s VERIFIED TRANSFORMATION\n",
                    "no certified transformation",
                )?;
                out
            };
            proof.unchanged()?;
            out.stdout
        }
        "--range" | "--cover" => {
            let summary = Snapshot::copy(&dir, "summary.comp", &args[2])?;
            let cover = mode == "--cover";
            let pairs = if cover { &args[5..] } else { &args[3..5] };
            let out = intervals(&dir, tool, &cnf, &summary, pairs, cover)?;
            summary.unchanged()?;
            out
        }
        _ => return Err(malformed()),
    };
    cnf.unchanged()?;
    io::stdout().lock().write_all(&result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interval_requires_a_canonical_bounded_pair() {
        for value in ["-1", "1-0", "0-4", "0-01", "1-2-3", "+1-2", "0-2\n"] {
            assert!(span(OsStr::new(value), 3).is_err());
        }
        assert_eq!(span(OsStr::new("0-3"), 3).unwrap(), (0, 3));
    }
    #[test]
    fn coverage_requires_a_path() {
        assert!(covers(vec![(2, 3), (0, 1), (1, 2)], 3));
        assert!(!covers(vec![(0, 2), (1, 3)], 3));
        assert!(!covers(vec![(0, 1), (0, 1), (2, 3)], 3));
    }
    #[test]
    fn range_never_accepts_another_verdict() {
        let ids = "0123456789abcdef0123456789abcdef";
        let line = format!("s VERIFIED RANGE {ids} {ids} 0-1\n");
        assert!(binding(line.as_bytes(), (0, 1)).is_ok());
        assert!(binding(line.as_bytes(), (1, 2)).is_err());
        assert!(binding(line.repeat(2).as_bytes(), (0, 1)).is_err());
        assert!(binding(b"s VERIFIED UNSAT\n", (0, 1)).is_err());
        assert!(binding(b"s VERIFIED INTERVALS COVER 0-1\n", (0, 1)).is_err());
    }
    #[test]
    fn dump_never_accepts_a_verdict_or_diagnostic() {
        assert!(dump_ok(b"p cnf 1 2\n-1 0\n0\n").is_ok());
        for text in [
            "s VERIFIED UNSAT\n",
            "p cnf 1 2\n1 0\n",
            "p cnf 1 1\n1 0 2 0\n",
            "p cnf 1 1\n-2 0\n",
            "p cnf 0 0\nc WARNING\n",
        ] {
            assert!(dump_ok(text.as_bytes()).is_err());
        }
        assert!(clean(Some(0), b"warning").is_err());
        assert!(clean(None, b"").is_err());
        assert!(clean(Some(1), b"").is_err());
    }
    #[test]
    fn no_external_coverage_transcript_can_be_passed_instead_of_proofs() {
        let args = ["--cover", "a", "b", "out", "cake", "report"].map(OsString::from);
        assert!(dispatch(&args).is_err());
    }
}
