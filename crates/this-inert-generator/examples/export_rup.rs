//! Write a known RUP fixture and a log emitted by the existing solver.
//! Run with `cargo run --example export_rup -- NEW_OUTPUT_DIRECTORY`.
//! Each pair is DIMACS plus ASCII DRAT. Discard the directory on any error.

use std::{
    env,
    error::Error,
    ffi::OsString,
    fs::{self, File},
    io::{self, BufWriter},
    path::{Path, PathBuf},
};
use this_inert_generator::cdcl_open::{Budget, Options, Witness, drat::Certificate, solve};

const USAGE: &str = "Usage: export_rup NEW_OUTPUT_DIRECTORY\nWrite tiny.cnf, tiny.drat, pigeons.cnf and pigeons.drat to a new directory.";

fn output_dir(mut args: impl Iterator<Item = OsString>) -> io::Result<Option<PathBuf>> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidInput, USAGE);
    let arg = args.next().ok_or_else(invalid)?;
    if args.next().is_some() || arg.is_empty() {
        return Err(invalid());
    }
    if arg == "--help" || arg == "-h" {
        return Ok(None);
    }
    if arg.as_encoded_bytes().starts_with(b"-") {
        return Err(invalid());
    }
    Ok(Some(arg.into()))
}

fn export(
    dir: &Path,
    name: &str,
    vars: usize,
    clauses: &[Vec<i32>],
    witness: &Witness,
) -> Result<(), Box<dyn Error>> {
    let mut checks = 1_000_000;
    let cert = Certificate::check(vars, clauses, witness, &mut checks)?;
    cert.write_to(
        BufWriter::new(File::create_new(dir.join(format!("{name}.cnf")))?),
        BufWriter::new(File::create_new(dir.join(format!("{name}.drat")))?),
    )?;
    println!("{name} consumed {} replay checks", 1_000_000 - checks);
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let Some(dir) = output_dir(env::args_os().skip(1))? else {
        println!("{USAGE}");
        return Ok(());
    };
    fs::create_dir(&dir)?;

    // From this-harness's constraint_proof tests.
    let tiny = [vec![1, 2], vec![1, -2], vec![-1, 2], vec![-1, -2]];
    export(
        &dir,
        "tiny",
        2,
        &tiny,
        &Witness::Refuted {
            core: vec![],
            lemmas: Some(vec![vec![1], vec![]]),
        },
    )?;

    // A small fixed instance of the crate's pigeonhole fixture.
    let pigeons = [
        vec![1, 2, 3],
        vec![4, 5, 6],
        vec![7, 8, 9],
        vec![10, 11, 12],
        vec![-1, -4],
        vec![-1, -7],
        vec![-1, -10],
        vec![-4, -7],
        vec![-4, -10],
        vec![-7, -10],
        vec![-2, -5],
        vec![-2, -8],
        vec![-2, -11],
        vec![-5, -8],
        vec![-5, -11],
        vec![-8, -11],
        vec![-3, -6],
        vec![-3, -9],
        vec![-3, -12],
        vec![-6, -9],
        vec![-6, -12],
        vec![-9, -12],
    ];
    let attempt = solve(
        12,
        &pigeons,
        Budget {
            conflicts: 1_000,
            decisions: 10_000,
            propagations: 50_000,
            steps: 1_000_000,
        },
        Options {
            proof_literals: 10_000,
            ..Options::default()
        },
    )
    .map_err(|e| io::Error::other(format!("{e:?}")))?;
    export(&dir, "pigeons", 12, &pigeons, &attempt.witness)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_and_invalid_arguments_never_supply_an_output_path() {
        let parse = |values: &[&str]| output_dir(values.iter().map(OsString::from));
        for flag in ["--help", "-h"] {
            assert_eq!(parse(&[flag]).unwrap(), None);
        }
        for args in [
            &[][..],
            &[""],
            &["--unknown"],
            &["out", "extra"],
            &["--help", "out"],
        ] {
            assert_eq!(parse(args).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        }
        assert_eq!(parse(&["./-out"]).unwrap(), Some(PathBuf::from("./-out")));
    }
}
