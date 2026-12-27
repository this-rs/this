use std::{
    ffi::OsStr,
    fs, io,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output},
};
const VERSION: &str = "c LRAT-TRIM Version 0.2.1-rc3 trims LRAT proofs";

pub(super) fn store(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::File::create_new(path)?;
    file.write_all(bytes)?;
    file.flush()
}

pub(super) struct Snapshot {
    pub(super) path: PathBuf,
    pub(super) data: Vec<u8>,
}
impl Snapshot {
    pub(super) fn new(dir: &Path, name: &str, data: Vec<u8>) -> io::Result<Self> {
        let path = dir.join(name);
        store(&path, &data)?;
        Ok(Self { path, data })
    }
    pub(super) fn copy(dir: &Path, name: &str, source: &OsStr) -> io::Result<Self> {
        Self::new(dir, name, fs::read(source)?)
    }
    pub(super) fn unchanged(&self) -> io::Result<()> {
        require(
            fs::read(&self.path)? == self.data,
            "verification inputs changed",
        )
    }
}

pub(super) fn require(test: bool, message: impl Into<String>) -> io::Result<()> {
    if test {
        Ok(())
    } else {
        Err(io::Error::other(message.into()))
    }
}

pub(super) fn run(folder: &Path, label: &str, cmd: &mut Command) -> io::Result<Output> {
    let output = cmd.output()?;
    let mut f = fs::File::create_new(folder.join(format!("{label}.log")))?;
    writeln!(f, "{cmd:?}\nstatus = {:?}\n[stdout]", output.status.code())?;
    f.write_all(&output.stdout)?;
    writeln!(f, "\n[stderr]")?;
    f.write_all(&output.stderr)?;
    f.flush()?;
    require(
        output.status.code().is_some(),
        format!("interrupted process for {label}"),
    )?;
    Ok(output)
}

pub(super) fn cake_ok(status: Option<i32>, stdout: &[u8], stderr: &[u8]) -> bool {
    status == Some(0) && stdout == b"s VERIFIED UNSAT\n" && stderr.is_empty()
}

// The pinned binary reports paths verbatim. Compare these fields as bytes
// against the actual command, even for accents, apostrophes and non-UTF8
// names. A path containing a line break cannot be checked unambiguously.
fn file_line(line: &[u8], prefix: &[u8], path: &OsStr) -> Option<()> {
    let path = path.as_encoded_bytes();
    let observed = line.strip_prefix(prefix)?.strip_suffix(b"'")?;
    (!path.is_empty() && !path.iter().any(u8::is_ascii_control) && observed == path).then_some(())
}

// '#' stands for one or more decimal digits. Do not ignore unexpected
// lines or diagnostic text appended to statistics.
fn matches_line(mut line: &[u8], pattern: &str) -> bool {
    for (i, part) in pattern.split('#').enumerate() {
        if i != 0 {
            let digits = line.iter().take_while(|b| b.is_ascii_digit()).count();
            if digits == 0 {
                return false;
            }
            line = &line[digits..];
        }
        let Some(tail) = line.strip_prefix(part.as_bytes()) else {
            return false;
        };
        line = tail;
    }
    line.is_empty()
}

fn sizes(line: &[u8]) -> Option<()> {
    fn size(field: &str) -> bool {
        [
            "# bytes",
            "# bytes #.# KB",
            "# bytes #.# MB",
            "# bytes #.# GB",
        ]
        .iter()
        .any(|pattern| matches_line(field.as_bytes(), pattern))
    }
    let (from, rest) = std::str::from_utf8(line)
        .ok()?
        .strip_prefix("c trimmed ")?
        .split_once(" to ")?;
    let (to, percent) = rest.rsplit_once(' ')?;
    (size(from) && size(to) && matches_line(percent.as_bytes(), "#%")).then_some(())
}

// Each expected row consumes exactly one line. An extra verdict, unknown
// mode or unsolicited diagnostic invalidates the transcript.
fn transcript(cmd: &Command, mode: &str, stdout: &[u8]) -> Option<()> {
    struct Lines<'a>(&'a [u8]);
    impl<'a> Lines<'a> {
        fn next(&mut self) -> Option<&'a [u8]> {
            let end = self.0.iter().position(|&b| b == b'\n')?;
            let (line, rest) = self.0.split_at(end);
            self.0 = &rest[1..];
            Some(line)
        }
        fn row(&mut self, pattern: &str) -> Option<()> {
            let saved = self.0;
            if matches_line(self.next()?, pattern) {
                Some(())
            } else {
                self.0 = saved;
                None
            }
        }
    }
    let mut lines = Lines(stdout);
    let mut args = cmd.get_args();
    let flag = match mode {
        "--prefix" | "--forward" => Some("-S"),
        "--resolution" => Some("-s"),
        "--trim-ascii" | "--core" => Some("-a"),
        "--trim-binary" | "--trim" => None,
        _ => return None,
    };
    if let Some(flag) = flag {
        (args.next()? == OsStr::new(flag)).then_some(())?;
    }
    let forward = flag == Some("-S");
    let export = matches!(mode, "--trim-ascii" | "--trim-binary" | "--core");
    lines.row(VERSION)?;
    lines.row("c Copyright (c) 2023-2026 A. Biere, F. Pollitt, Univ. Freiburg")?;
    lines.row(if mode == "--core" {
        "c reading CNF and LRAT files and writing them too"
    } else if export {
        "c reading CNF and LRAT files and writing LRAT file"
    } else {
        "c reading CNF and LRAT files"
    })?;
    lines.row(if forward {
        "c forward checking all clauses without trimming proof"
    } else {
        "c backward checking trimmed clauses after trimming proof"
    })?;
    file_line(lines.next()?, b"c reading CNF from '", args.next()?)?;
    lines.row("c found 'p cnf # #' header")?;
    lines.row("c parsed CNF with # added clauses")?;
    lines.row("c parsing original CNF took #.# seconds and needed # MB memory")?;
    file_line(lines.next()?, b"c reading proof from '", args.next()?)?;
    let prefix = mode == "--prefix";
    if prefix {
        lines.row("c WARNING no empty clause added in input CNF nor input proof")?;
    }
    lines.row("c parsed original proof with # added and # deleted clauses")?;
    lines.row("c parsing original proof took #.# seconds and needed # MB memory")?;
    let mut empty_premise = false;
    if !forward {
        let original = lines.next()?;
        let proof = lines.next()?;
        matches_line(
            original,
            "c trimmed # original clauses in CNF to # clauses #%",
        )
        .then_some(())?;
        matches_line(
            proof,
            "c trimmed # added clauses in original proof to # clauses #%",
        )
        .then_some(())?;
        lines.row("c trimming proof took #.# seconds")?;
        // An empty premise needs no backward pass.
        empty_premise = lines
            .row("c backward checking proof took #.# seconds")
            .is_none();
        if empty_premise {
            matches_line(
                original,
                "c trimmed # original clauses in CNF to 1 clauses #%",
            )
            .then_some(())?;
            matches_line(
                proof,
                "c trimmed # added clauses in original proof to 0 clauses 0%",
            )
            .then_some(())?;
        }
    }
    if export {
        file_line(lines.next()?, b"c writing proof to '", args.next()?)?;
        sizes(lines.next()?)?;
        lines.row("c writing proof took #.# seconds")?;
    }
    if mode == "--core" {
        file_line(lines.next()?, b"c writing CNF to '", args.next()?)?;
        lines.row("c wrote # clauses to CNF")?;
        sizes(lines.next()?)?;
        lines.row("c writing to CNF took #.# seconds")?;
    }
    lines.row(if prefix {
        "c no empty clause found and checked"
    } else {
        "s VERIFIED"
    })?;
    let checked = lines.next()?;
    matches_line(checked, "c checked # clauses # per second").then_some(())?;
    // A nonempty backward replay always checks at least the conclusion.
    if !forward && checked.starts_with(b"c checked 0") != empty_premise {
        return None;
    }
    // Only the resolution checker reports marked literals.
    if empty_premise {
        (checked == b"c checked 0 clauses 0 per second").then_some(())?;
        lines.row("c resolved 0 clauses 0.00 per checked clause")?;
        lines.row(if mode == "--resolution" {
            "c marked 0 literals 0.00 per checked clause"
        } else {
            "c assigned 0 literals 0.00 per checked clause"
        })?;
    } else {
        lines.row("c resolved # clauses #.# per checked clause")?;
        lines.row(if mode == "--resolution" {
            "c marked # literals #.# per checked clause"
        } else {
            "c assigned # literals #.# per checked clause"
        })?;
    }
    lines.row("c maximum-resident-set-size of # MB")?;
    lines.row("c process-time of #.# seconds (#.# %)")?;
    lines.row("c wall-clock-time of #.# seconds")?;
    (lines.0.is_empty() && args.next().is_none()).then_some(())
}

pub(super) fn trim_ok(
    cmd: &Command,
    mode: &str,
    status: Option<i32>,
    stdout: &[u8],
    stderr: &[u8],
) -> bool {
    status == Some(if mode == "--prefix" { 0 } else { 20 })
        && stderr.is_empty()
        && transcript(cmd, mode, stdout).is_some()
}

pub(super) fn trim_positive(folder: &Path, label: &str, cmd: &mut Command) -> io::Result<()> {
    let out = run(folder, label, cmd)?;
    require(
        trim_ok(cmd, "--trim", out.status.code(), &out.stdout, &out.stderr),
        format!("no clean LRAT-TRIM verdict for {label}"),
    )
}

pub(super) fn cake(tool: &Path, cnf: &Path, proof: &Path) -> Command {
    let mut cmd = Command::new(tool);
    cmd.args(["--CML_HEAP_SIZE=64", "--CML_STACK_SIZE=32"])
        .arg(cnf)
        .arg(proof);
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;
    const CNF: &str = "/home/été d'avril/verified/error-check.cnf";
    const PROOF: &str = "/home/été d'avril/verified/error-check.lrat";
    const BACK: &str = "c backward checking trimmed clauses after trimming proof";
    const FORWARD: &str = "c forward checking all clauses without trimming proof";
    const TRIMMING: &str = "c trimmed 4 original clauses in CNF to 4 clauses 100%
c trimmed 2 added clauses in original proof to 2 clauses 100%
c trimming proof took 0.00 seconds
c backward checking proof took 0.00 seconds
";
    fn standard() -> String {
        format!(
            "{VERSION}
c Copyright (c) 2023-2026 A. Biere, F. Pollitt, Univ. Freiburg
c reading CNF and LRAT files
{BACK}
c reading CNF from '{CNF}'
c found 'p cnf 2 4' header
c parsed CNF with 4 added clauses
c parsing original CNF took 0.00 seconds and needed 0 MB memory
c reading proof from '{PROOF}'
c parsed original proof with 2 added and 0 deleted clauses
c parsing original proof took 0.00 seconds and needed 0 MB memory
{TRIMMING}s VERIFIED
c checked 2 clauses 1455 per second
c resolved 7 clauses 3.50 per checked clause
c assigned 4 literals 2.00 per checked clause
c maximum-resident-set-size of 0 MB
c process-time of 0.00 seconds (595.17 %)
c wall-clock-time of 0.00 seconds
"
        )
    }
    fn check(mode: &str, args: &[&str], out: &str) -> bool {
        trim_ok(
            Command::new("lrat-trim").args(args),
            mode,
            Some(20),
            out.as_bytes(),
            b"",
        )
    }
    #[test]
    fn zero_exit_alone_is_never_certification() {
        assert!(cake_ok(Some(0), b"s VERIFIED UNSAT\n", b""));
        assert!(!cake_ok(Some(0), b"s VERIFIED UNSAT\n", b"error"));
        assert!(!cake_ok(Some(0), b"", b""));
        assert!(!cake_ok(None, b"s VERIFIED UNSAT\n", b""));
        let mut cmd = Command::new("lrat-trim");
        cmd.args([CNF, PROOF]);
        let good = standard();
        for status in [None, Some(0), Some(1)] {
            assert!(!trim_ok(&cmd, "--trim", status, good.as_bytes(), b""));
        }
        assert!(!trim_ok(
            &cmd,
            "--trim",
            Some(20),
            good.as_bytes(),
            b"warning"
        ));
    }

    #[test]
    fn reject_extra_or_ambiguous_messages() {
        let good = standard();
        let accepts = |log: &str| check("--trim", &[CNF, PROOF], log);
        assert!(accepts(&good));
        for line in good.split_inclusive('\n') {
            assert!(!accepts(&good.replacen(line, "", 1)), "missing {line}");
            assert!(
                !accepts(&good.replacen(line, &line.repeat(2), 1)),
                "duplicate {line}"
            );
        }
        for bad in [
            good.replace(BACK, "c trimming proof without checking clauses"),
            good.replace("CNF and LRAT files", "LRAT file"),
            good.replace(CNF, PROOF),
            good.replace(PROOF, "bad' FAILED"),
            good.replace("s VERIFIED", "s NOT VERIFIED"),
            good.replace("c checked 2", "c checked two"),
            good.replace("3.50", "3.50 INVALID"),
            good.replace(
                "s VERIFIED",
                "c no empty clause found and checked\ns VERIFIED",
            ),
            format!("{good}c WARNING incomplete\n"),
            format!("{good}c proof not checked\n"),
            format!("{good}c INVALID proof\n"),
            format!("{VERSION}\ns VERIFIED\n"),
            good.trim_end().to_owned(),
        ] {
            assert!(!accepts(&bad), "{bad}");
        }
        let empty = good
            .replace("c backward checking proof took 0.00 seconds\n", "")
            .replace("c checked 2 clauses 1455", "c checked 0 clauses 0");
        assert!(!accepts(&empty));
        assert!(!accepts(
            &good.replace("c checked 2 clauses 1455", "c checked 0 clauses 0")
        ));
        let empty = empty
            .replace("to 4 clauses 100%", "to 1 clauses 25%")
            .replace("to 2 clauses 100%", "to 0 clauses 0%")
            .replace("7 clauses 3.50", "0 clauses 0.00")
            .replace("4 literals 2.00", "0 literals 0.00");
        assert!(accepts(&empty));
        assert!(!accepts(&empty.replace("0 literals", "1 literals")));
    }

    #[test]
    fn resolution_must_report_marks_and_not_assignments() {
        let args = ["-s", CNF, PROOF];
        let good = standard();
        let strict = good.replace("c assigned", "c marked");
        assert!(check("--resolution", &args, &strict));
        assert!(!check("--resolution", &args, &good));
        assert!(!check("--resolution", &[CNF, PROOF], &strict));
        assert!(!check("--trim", &[CNF, PROOF], &strict));
    }

    #[test]
    fn prefix_is_never_an_unsat_verdict() {
        let forward = standard().replace(BACK, FORWARD).replace(TRIMMING, "");
        let args = ["-S", CNF, PROOF];
        assert!(check("--forward", &args, &forward));
        assert!(!check("--trim", &[CNF, PROOF], &forward));
        let warning = "c WARNING no empty clause added in input CNF nor input proof";
        let incomplete = "c no empty clause found and checked";
        let good = forward
            .replace(
                "c parsed original",
                &format!("{warning}\nc parsed original"),
            )
            .replace("s VERIFIED", incomplete);
        let mut cmd = Command::new("lrat-trim");
        cmd.args(args);
        let prefix =
            |code, text: &str, err: &[u8]| trim_ok(&cmd, "--prefix", code, text.as_bytes(), err);
        assert!(prefix(Some(0), &good, b""));
        assert!(!check("--forward", &args, &good));
        for code in [None, Some(1), Some(20)] {
            assert!(!prefix(code, &good, b""));
        }
        assert!(!prefix(Some(0), &good, b"error"));
        for bad in [
            good.replace(FORWARD, BACK),
            good.replace(FORWARD, &format!("{FORWARD}\n{BACK}")),
            good.replace(
                VERSION,
                &format!("{VERSION}\n{}", VERSION.replace("rc3", "rc2")),
            ),
            good.replace(warning, "c no conclusion"),
            good.replace(incomplete, "c other"),
            format!("{good}s VERIFIED\n"),
            format!("{good}{warning}\n"),
            format!("{good}c WARNING unexpected\n"),
            format!("{good}c ERROR\n"),
            good.trim_end().to_owned(),
        ] {
            assert!(!prefix(Some(0), &bad, b""));
        }
    }

    #[test]
    fn export_binds_outputs_in_command_order() {
        let export = standard()
            .replace(
                "CNF and LRAT files",
                "CNF and LRAT files and writing them too",
            )
            .replace(
                "s VERIFIED",
                "c writing proof to 'core.lrat'
c trimmed 1024 bytes 1.0 KB to 46 bytes 4%
c writing proof took 0.00 seconds
c writing CNF to 'core.cnf'
c wrote 4 clauses to CNF
c trimmed 38 bytes to 38 bytes 100%
c writing to CNF took 0.00 seconds
s VERIFIED",
            );
        let args = ["-a", CNF, PROOF, "core.lrat", "core.cnf"];
        assert!(check("--core", &args, &export));
        assert!(!check(
            "--core",
            &args,
            &export.replace("core.cnf", "other.cnf")
        ));
        assert!(!check(
            "--core",
            &args,
            &export.replace("core.lrat", "other.lrat")
        ));
        assert!(!check("--trim-ascii", &args[..4], &export));
    }
}
