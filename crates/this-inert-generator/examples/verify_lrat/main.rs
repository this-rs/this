//! Verify a trusted small CNF and LRAT file offline. This example does not
//! call the solver. Supply trusted checker executables and a fresh directory.
//! Default and --interchange require all three readers. --certify requires
//! Rust and cake_lpr. Single-tool modes always identify their own results.
//! No fallback between profiles. See --help.
mod formal;
mod lrat;
mod normalize;
mod reference;
#[cfg(test)]
mod tests;
mod trim;
use reference::{Snapshot, cake, cake_ok, require, run, store, trim_positive};
use std::{env, fs, io, path::Path, process::Command};

const HELP: &str = "verify_lrat [--interchange] CNF PROOF OUT CAKE TRIM
  --certify CNF PROOF OUT CAKE                 Rust + cake_lpr
  --normalize-cake|--normalize-trim CNF PROOF OUT CAKE TRIM
  --cake CNF PROOF OUT CAKE                    cake_lpr alone
  --dump CNF OUT CAKE
  --transform CNF PROOF TARGET OUT CAKE
  --range CNF SUMMARY I-J PROOF OUT CAKE
  --cover CNF SUMMARY OUT CAKE I-J PROOF [I-J PROOF ...]
  --trim|--forward|--resolution|--prefix CNF PROOF OUT TRIM
  --trim-ascii|--trim-binary|--core CNF PROOF OUT TRIM [WRITER]
Use a fresh OUT and trusted executables. A prefix, range, coverage,
transformation or dump never certifies UNSAT. Discard OUT on error.";

fn main() -> io::Result<()> {
    let argv: Vec<_> = env::args_os().skip(1).collect();
    let (mode, args) = match argv.first().and_then(|s| s.to_str()) {
        Some("--help") => {
            println!("{HELP}");
            return Ok(());
        }
        Some("--cake" | "--dump" | "--transform" | "--range" | "--cover") => {
            return formal::dispatch(&argv);
        }
        Some(
            "--trim" | "--forward" | "--resolution" | "--prefix" | "--trim-ascii" | "--trim-binary"
            | "--core",
        ) => return trim::dispatch(&argv),
        Some("--normalize-cake" | "--normalize-trim") => return normalize::dispatch(&argv),
        Some("--certify") => ("certify", &argv[1..]),
        Some("--interchange") => ("interchange", &argv[1..]),
        Some(flag) if flag.starts_with("--") => return Err(io::Error::other(HELP)),
        _ => ("strict", &argv[..]),
    };
    let triple = mode != "certify";
    if args.len() != if triple { 5 } else { 4 } {
        return Err(io::Error::other(HELP));
    }
    let output = Path::new(&args[2]);
    fs::create_dir(output)?;
    let dir = output.canonicalize()?;
    let cnf = Snapshot::copy(&dir, "input.cnf", &args[0])?;
    let trace = Snapshot::copy(&dir, "input.lrat", &args[1])?;
    let input =
        std::str::from_utf8(&cnf.data).map_err(|_| io::Error::other("expected DIMACS text"))?;
    let checked = if mode != "strict" {
        lrat::verify_interchange(input, &trace.data)
    } else {
        std::str::from_utf8(&trace.data)
            .map_err(|_| String::from("expected ASCII proof in strict mode"))
            .and_then(|text| lrat::verify(input, text))
    };
    if let Err(why) = checked {
        store(
            &dir.join("rust.log"),
            format!("{mode} refused, {why}\n").as_bytes(),
        )?;
        return Err(io::Error::other(why));
    }
    store(
        &dir.join("rust.log"),
        format!("{mode} accepted\n").as_bytes(),
    )?;
    let out = run(
        &dir,
        "cake_lpr",
        &mut cake(Path::new(&args[3]), &cnf.path, &trace.path),
    )?;
    require(
        cake_ok(out.status.code(), &out.stdout, &out.stderr),
        "cake_lpr did not certify the proof",
    )?;
    cnf.unchanged()?;
    trace.unchanged()?;
    if triple {
        require(
            matches!(input.as_bytes().first(), Some(b'p' | b'c')),
            "expected initial p or c for LRAT-TRIM",
        )?;
        trim_positive(
            &dir,
            "lrat-trim",
            Command::new(&args[4]).arg(&cnf.path).arg(&trace.path),
        )?;
        cnf.unchanged()?;
        trace.unchanged()?;
        println!("VERIFIED  Rust + cake_lpr + LRAT-TRIM ({mode})");
    } else {
        println!("VERIFIED  Rust + cake_lpr ({mode})");
    }
    Ok(())
}
