//! Two explicit adapters for positive-hint text proofs. The original must
//! pass its designated reference. The derived pair must pass all three
//! strict checks. No failed check can select another adapter.
use super::lrat;
use super::reference::{Snapshot, cake, cake_ok, require, run, store, trim_positive};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::{ffi::OsString, fs, io, path::Path, process::Command};

type Check<T> = Result<T, String>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Cake,
    Trim,
}

struct Pair {
    formula: String,
    proof: String,
    mapping: String,
}

fn records(s: &str) -> Check<impl Iterator<Item = &str>> {
    if !s.ends_with('\n') || !s.is_ascii() || s.contains('\r') {
        return Err("normalization expects complete ASCII lines ending in LF".into());
    }
    Ok(s.split_terminator('\n'))
}

fn integer(token: &str) -> Check<i32> {
    match token.parse::<i32>() {
        Ok(n) if n != i32::MIN && n.to_string() == token => Ok(n),
        _ => Err(format!("invalid decimal integer {token:?}")),
    }
}

fn list<'a>(tokens: &mut impl Iterator<Item = &'a str>) -> Check<Vec<i32>> {
    let mut row = Vec::new();
    for token in tokens {
        let n = integer(token)?;
        if n == 0 {
            return Ok(row);
        }
        row.push(n);
    }
    Err("missing terminator".into())
}

// None means the clause contains both signs. It is true under every
// assignment, hence cannot justify a unit or a conflict. Still check the
// complete row, including literals following the complementary pair.
fn clause(raw: Vec<i32>, vars: i32, source: Source) -> Check<Option<Vec<i32>>> {
    let mut seen = BTreeSet::new();
    let mut row = Vec::new();
    let mut tautology = false;
    for lit in raw {
        if lit.abs() > vars {
            return Err("variable outside the input header".into());
        }
        let fresh = seen.insert(lit);
        tautology |= seen.contains(&-lit);
        if source == Source::Cake && (!fresh || tautology) {
            return Err("repeated variable outside the trim adapter".into());
        }
        if fresh {
            row.push(lit);
        }
    }
    Ok((!tautology).then_some(row))
}

fn emit(out: &mut String, row: &[i32]) {
    for n in row {
        write!(out, "{n} ").unwrap();
    }
    out.push('0');
}

// A missing key is inactive. A live tautology has a key but no target.
// Renumbering never depends on the maximum source ID or on map length.
struct Index {
    active: BTreeMap<i32, Option<i32>>,
    next: i32,
    mapping: String,
}

impl Index {
    fn insert(&mut self, old: i32, kept: bool) -> Check<i32> {
        if kept {
            self.next = self.next.checked_add(1).ok_or("too many clauses")?;
        }
        let mapped = kept.then_some(self.next);
        self.active.insert(old, mapped);
        writeln!(self.mapping, "{old}\t{}", mapped.unwrap_or(0)).unwrap();
        Ok(self.next)
    }

    fn references(
        &mut self,
        raw: Vec<i32>,
        last: i32,
        delete: bool,
        source: Source,
    ) -> Check<Vec<i32>> {
        let mut refs = Vec::new();
        for id in raw {
            if id <= 0 || id > last {
                return Err(format!("unsupported reference {id}"));
            }
            let target = if delete {
                self.active.remove(&id)
            } else {
                self.active.get(&id).copied()
            };
            match target {
                Some(Some(n)) => refs.push(n),
                Some(None) => {}
                None if delete && source == Source::Cake => {}
                None => return Err(format!("inactive clause {id}")),
            }
        }
        Ok(refs)
    }
}

fn convert(cnf: &str, proof: &str, source: Source) -> Check<Pair> {
    let mut rows = records(cnf)?;
    let fields = rows
        .next()
        .unwrap_or_default()
        .split_ascii_whitespace()
        .collect::<Vec<_>>();
    let ["p", "cnf", vars, count] = fields[..] else {
        return Err("expected p cnf header".into());
    };
    let (vars, count) = (integer(vars)?, integer(count)?);
    if !cnf.starts_with('p') || vars < 0 || count < 0 {
        return Err("invalid formula header".into());
    }
    let mut ids = Index {
        active: BTreeMap::new(),
        next: 0,
        mapping: "original\tnormalized\n".into(),
    };
    let mut body = String::new();
    for id in 1..=count {
        let mut tokens = rows
            .next()
            .ok_or("missing premise")?
            .split_ascii_whitespace();
        let row = clause(list(&mut tokens)?, vars, source)?;
        if tokens.next().is_some() {
            return Err("trailing fields on premise".into());
        }
        ids.insert(id, row.is_some())?;
        if let Some(row) = row {
            emit(&mut body, &row);
            body.push('\n');
        }
    }
    if rows.next().is_some() {
        return Err("wrong number of premises".into());
    }
    let formula = format!("p cnf {vars} {}\n{body}", ids.next);
    let mut trace = String::new();
    let mut last = count;
    let mut closed = false;
    for line in records(proof)? {
        if closed {
            return Err("record after empty conclusion".into());
        }
        let mut tokens = line.split_ascii_whitespace().peekable();
        let id = integer(tokens.next().ok_or("missing record ID")?)?;
        let delete = tokens.next_if_eq(&"d").is_some();
        if id <= 0 || id < last || (delete && id != last) {
            return Err(format!("invalid record ID {id}"));
        }
        let row = if delete {
            None
        } else {
            clause(list(&mut tokens)?, vars, source)?
        };
        let raw = list(&mut tokens)?;
        if tokens.next().is_some() {
            return Err("trailing fields on proof record".into());
        }
        // Resolve every hint against the *old* map. Only cake's final
        // empty addition may alias the most recent live addition. It gets
        // a fresh target ID, so no assignment can leak across the two.
        let refs = ids.references(raw, last, delete, source)?;
        if delete {
            if !refs.is_empty() {
                write!(trace, "{} d ", ids.next).unwrap();
                emit(&mut trace, &refs);
                trace.push('\n');
            }
            continue;
        }
        closed = row.as_ref().is_some_and(Vec::is_empty);
        if id == last
            && !(source == Source::Cake && closed && last > count && ids.active.contains_key(&last))
        {
            return Err("cannot reuse this record ID".into());
        }
        let dest = ids.insert(id, row.is_some())?;
        if let Some(row) = row {
            write!(trace, "{dest} ").unwrap();
            emit(&mut trace, &row);
            trace.push(' ');
            emit(&mut trace, &refs);
            trace.push('\n');
        } else if !refs.is_empty() {
            return Err("unused ordinary hint on a tautology".into());
        }
        last = id;
    }
    if !closed {
        return Err("expected an explicit empty conclusion".into());
    }
    lrat::verify(&formula, &trace)?;
    Ok(Pair {
        formula,
        proof: trace,
        mapping: ids.mapping,
    })
}

fn check_cake(
    dir: &Path,
    label: &str,
    exe: &Path,
    cnf: &Snapshot,
    proof: &Snapshot,
) -> io::Result<()> {
    let out = run(dir, label, &mut cake(exe, &cnf.path, &proof.path))?;
    require(
        cake_ok(out.status.code(), &out.stdout, &out.stderr),
        "no clean cake_lpr verdict",
    )
}

fn check_trim(
    dir: &Path,
    label: &str,
    exe: &Path,
    cnf: &Snapshot,
    proof: &Snapshot,
) -> io::Result<()> {
    trim_positive(
        dir,
        label,
        Command::new(exe).arg(&cnf.path).arg(&proof.path),
    )
}

pub(super) fn dispatch(args: &[OsString]) -> io::Result<()> {
    let [flag, formula, proof, output, cake_tool, trim_tool] = args else {
        return Err(io::Error::other(
            "expected MODE CNF PROOF NEW_OUTPUT CAKE TRIM",
        ));
    };
    let source = match flag.to_str() {
        Some("--normalize-cake") => Source::Cake,
        Some("--normalize-trim") => Source::Trim,
        _ => return Err(io::Error::other("unknown normalization mode")),
    };
    fs::create_dir(output)?;
    let dir = Path::new(output).canonicalize()?;
    let original = Snapshot::copy(&dir, "input.cnf", formula)?;
    let trace = Snapshot::copy(&dir, "input.lrat", proof)?;
    fn text(file: &Snapshot) -> io::Result<&str> {
        std::str::from_utf8(&file.data).map_err(io::Error::other)
    }
    let pair = convert(text(&original)?, text(&trace)?, source).map_err(io::Error::other)?;
    let (cake_tool, trim_tool) = (Path::new(cake_tool), Path::new(trim_tool));
    let name = match source {
        Source::Cake => {
            check_cake(&dir, "original-cake", cake_tool, &original, &trace)?;
            "cake_lpr"
        }
        Source::Trim => {
            check_trim(&dir, "original-trim", trim_tool, &original, &trace)?;
            "LRAT-TRIM"
        }
    };
    original.unchanged()?;
    trace.unchanged()?;
    let cnf = Snapshot::new(&dir, "normalized.cnf", pair.formula.into_bytes())?;
    let proof = Snapshot::new(&dir, "normalized.lrat", pair.proof.into_bytes())?;
    let unchanged = || {
        for file in [&original, &trace, &cnf, &proof] {
            file.unchanged()?;
        }
        Ok::<(), io::Error>(())
    };
    check_cake(&dir, "normalized-cake", cake_tool, &cnf, &proof)?;
    unchanged()?;
    check_trim(&dir, "normalized-trim", trim_tool, &cnf, &proof)?;
    unchanged()?;
    store(&dir.join("mapping.tsv"), pair.mapping.as_bytes())?;
    store(&dir.join("rust.log"), b"strict accepted normalized pair\n")?;
    println!("VERIFIED  original by {name}, normalized by Rust + cake_lpr + LRAT-TRIM");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CNF: &str = "p cnf 2 4\n1 2 0\n-1 2 0\n1 -2 0\n-1 -2 0\n";
    const ALIAS: &str = "6 2 0 1 2 0\n6 d 1 2 0\n8 -2 0 3 4 0\n8 d 3 4 0\n8 d 7 0\n8 0 6 8 0\n";
    const REDELETE: &str = "5 2 0 1 2 0\n5 d 1 2 0\n6 -2 0 3 4 0\n6 d 3 4 1 2 0\n7 0 5 6 0\n";
    const DUP: &str = "p cnf 2 6\n1 2 1 0\n-1 2 -1 0\n1 2 -1 0\n-2 2 -1 0\n1 -2 -2 0\n-1 -2 -1 0\n";
    const TRIM: &str = "7 1 -1 0 0\n8 2 2 0 1 2 0\n8 d 1 2 0\n9 -2 2 0 3 4 0\n10 -2 -2 0 5 6 3 4 0\n10 d 3 4 0\n11 0 8 10 7 9 0\n";

    #[test]
    fn only_the_requested_dialect_can_change_a_record() {
        for proof in [ALIAS, REDELETE] {
            assert!(lrat::verify(CNF, proof).is_err());
            assert!(lrat::verify_interchange(CNF, proof.as_bytes()).is_err());
            assert!(convert(CNF, proof, Source::Trim).is_err());
            let pair = convert(CNF, proof, Source::Cake).unwrap();
            assert_eq!(pair.formula, CNF);
            assert_eq!(pair.proof, REDELETE.replace("6 d 3 4 1 2", "6 d 3 4"));
        }
        let pair = convert(CNF, ALIAS, Source::Cake).unwrap();
        assert!(pair.mapping.ends_with("8\t6\n8\t7\n"));
        assert!(lrat::verify_interchange(DUP, TRIM.as_bytes()).is_err());
        assert!(convert(DUP, TRIM, Source::Cake).is_err());
        let pair = convert(DUP, TRIM, Source::Trim).unwrap();
        assert_eq!(pair.formula, CNF);
        assert_eq!(
            pair.proof,
            "5 2 0 1 2 0\n5 d 1 2 0\n6 -2 0 3 4 0\n7 0 5 6 0\n"
        );
    }

    #[test]
    fn empty_alias_never_inherits_a_fact_or_reads_its_own_clause() {
        // The only premise is true when x is true. Reusing the scratch
        // state of the first addition would leave -x assigned.
        for id in [1, 2] {
            let proof = format!("2 1 0 1 0\n2 0 {id} 0\n");
            assert!(convert("p cnf 1 1\n1 0\n", &proof, Source::Cake).is_err());
        }
        for bad in [
            ALIAS.replace("8 d 7", "8 d 9"),
            ALIAS.replace("8 d 7", "8 d 8"),
            ALIAS.replace("8 0 6 8", "8 0 6 7"),
            ALIAS.replace("8 0 6 8", "6 0 6 8"),
            ALIAS.replace("8 0 6 8", "08 0 6 8"),
            ALIAS.replace("8 0 6 8", "8 -2 0 8 0\n9 0 6 8"),
            format!("{ALIAS}9 0 6 8 0\n"),
        ] {
            assert!(convert(CNF, &bad, Source::Cake).is_err(), "{bad}");
        }
    }

    #[test]
    fn tautologies_cannot_hide_bad_hints_or_replace_the_conflict() {
        for bad in [
            TRIM.replace("8 10 7 9", "8 10 3"),
            TRIM.replace("8 10 7 9", "8 10 5"),
            TRIM.replace("8 10 7 9", "8 10 -7"),
            TRIM.replace("8 10 7 9", "8 7 9"),
            TRIM.replace("1 -1 0 0", "1 -1 0 1 0"),
            TRIM.replace("1 -1 0 0", "1 -1 3 0 0"),
            TRIM.replace("1 -1 0 0", "1 -1 0 0 0"),
        ] {
            assert!(convert(DUP, &bad, Source::Trim).is_err(), "{bad}");
        }
        let sat = DUP.replace("-1 2 -1", "1 2 1");
        assert!(convert(&sat, TRIM, Source::Trim).is_err());
    }

    #[test]
    fn every_short_row_preserves_all_four_assignments() {
        // All sequences over two signed variables through length six.
        for len in 0..=6 {
            for mut key in 0..4usize.pow(len) {
                let mut raw = Vec::new();
                for _ in 0..len {
                    raw.push([1, -1, 2, -2][key % 4]);
                    key /= 4;
                }
                let normalized = clause(raw.clone(), 2, Source::Trim).unwrap();
                for x in [1, -1] {
                    for y in [2, -2] {
                        let holds = |row: &[i32]| row.contains(&x) || row.contains(&y);
                        assert_eq!(holds(&raw), normalized.as_deref().is_none_or(holds));
                    }
                }
            }
        }
    }
}
