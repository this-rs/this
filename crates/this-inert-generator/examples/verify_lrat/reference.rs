use std::{
    ffi::OsStr,
    fs, io,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output},
};
pub(super) const VERSION: &str = "c LRAT-TRIM Version 0.2.1-rc3 trims LRAT proofs";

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

// LRAT-TRIM writes file names in comments. A directory such as
// "verified" must not turn a clean transcript into an error.
pub(super) fn trim_comment(line: &str) -> bool {
    if !line.starts_with("c ") || !line.bytes().all(|c| c.is_ascii_graphic() || c == 32) {
        return false;
    }
    for prefix in [
        "c reading CNF from '",
        "c reading proof from '",
        "c writing CNF to '",
        "c writing proof to '",
    ] {
        if let Some(path) = line.strip_prefix(prefix) {
            return path.strip_suffix('\'').is_some_and(|s| !s.is_empty());
        }
    }
    let upper = line.to_ascii_uppercase();
    ![
        "WARN",
        "ERROR",
        "VERIFIED",
        "FAILED",
        "UNSAT",
        "INVALID",
        "NO EMPTY CLAUSE",
        "INCOMPLETE",
        "NOT CHECKED",
        "ABORT",
    ]
    .iter()
    .any(|marker| upper.contains(marker))
}

pub(super) fn trim_ok(status: Option<i32>, stdout: &[u8], stderr: &[u8]) -> bool {
    if status != Some(20) || !stderr.is_empty() || !stdout.is_ascii() || !stdout.ends_with(b"\n") {
        return false;
    }
    let mut lines = std::str::from_utf8(stdout)
        .expect("ASCII checked")
        .split_terminator('\n');
    if lines.next() != Some(VERSION) {
        return false;
    }
    let mut verified = false;
    for line in lines {
        if line == "s VERIFIED" && !verified {
            verified = true;
        } else if line.starts_with("c LRAT-TRIM Version") || !trim_comment(line) {
            return false;
        }
    }
    verified
}

pub(super) fn trim_positive(folder: &Path, label: &str, cmd: &mut Command) -> io::Result<()> {
    let out = run(folder, label, cmd)?;
    require(
        trim_ok(out.status.code(), &out.stdout, &out.stderr),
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
    #[test]
    fn zero_exit_alone_is_never_certification() {
        assert!(!cake_ok(Some(0), b"", b""));
        assert!(!trim_ok(Some(0), b"s VERIFIED\n", b""));
        assert!(!trim_ok(
            Some(20),
            b"c no empty clause found and checked\n",
            b""
        ));
        assert!(!cake_ok(None, b"s VERIFIED UNSAT\n", b""));
        assert!(!trim_ok(None, b"s VERIFIED\n", b""));
    }
    #[test]
    fn reject_extra_or_ambiguous_messages() {
        assert!(cake_ok(Some(0), b"s VERIFIED UNSAT\n", b""));
        let check = |rest: &str| trim_ok(Some(20), format!("{VERSION}\n{rest}").as_bytes(), b"");
        assert!(check(
            "c reading proof from '/tmp/verified/error-check.lrat'\ns VERIFIED\n"
        ));
        assert!(!cake_ok(Some(0), b"s VERIFIED UNSAT\n", b"error"));
        for bad in [
            "s VERIFIED\nc WARNING incomplete\n",
            "s VERIFIED\ns VERIFIED\n",
            "s NOT VERIFIED\n",
            "c no empty clause found and checked\ns VERIFIED\n",
            "c proof not checked\ns VERIFIED\n",
            "s VERIFIED\nc INVALID proof\n",
            "c reading proof from 'bad' FAILED\ns VERIFIED\n",
        ] {
            assert!(!check(bad), "{bad}");
        }
        assert!(!trim_ok(Some(20), b"s VERIFIED\n", b""));
        assert!(!check(&format!("{VERSION}\ns VERIFIED\n")));
    }
}
