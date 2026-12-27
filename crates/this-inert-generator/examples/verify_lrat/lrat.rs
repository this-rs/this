//! Offline reader for small, trusted proof fixtures.
//! Follow only the supplied hints, never infer missing justifications.
//! Strict RUP export profile and a separate LRAT/LPR interchange profile.
//! See https://arxiv.org/abs/1612.02353 and
//! https://satcompetition.github.io/2024/downloads/checkers/cakelpr.pdf.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

type Rows = Vec<Vec<i32>>;
type Check<T> = Result<T, String>;

fn lines(s: &str) -> Check<impl Iterator<Item = &str>> {
    if !s.ends_with('\n') || !s.is_ascii() || s.contains('\r') {
        return Err("expected complete ASCII lines ending in LF".into());
    }
    Ok(s.split_terminator('\n'))
}

fn number(s: &str) -> Check<i32> {
    s.parse::<i32>()
        .ok()
        .filter(|n| n.to_string() == s)
        .ok_or_else(|| format!("invalid integer {s:?}"))
}

fn clause<'a>(vars: usize, tokens: &mut impl Iterator<Item = &'a str>) -> Check<Vec<i32>> {
    read_row(vars, tokens, RowKind::Proof)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowKind {
    Proof,
    // Preserve duplicate literals for exact comparison with the input.
    CoreComparison,
}

fn read_row<'a>(
    vars: usize,
    tokens: &mut impl Iterator<Item = &'a str>,
    kind: RowKind,
) -> Check<Vec<i32>> {
    let mut row = vec![];
    let mut seen = BTreeSet::new();
    for token in tokens {
        let lit = number(token)?;
        if lit == 0 {
            return Ok(row);
        }
        let v = lit.unsigned_abs() as usize;
        if lit == i32::MIN || v > vars || (kind == RowKind::Proof && !seen.insert(v)) {
            return Err(format!("invalid or repeated variable {v}"));
        }
        row.push(lit);
    }
    Err("missing clause terminator".into())
}

fn rows<'a>(vars: usize, body: impl Iterator<Item = &'a str>) -> Check<Rows> {
    body.map(|line| {
        let mut tokens = line.split(' ');
        let row = clause(vars, &mut tokens)?;
        if tokens.next().is_some() {
            return Err("trailing fields after clause".into());
        }
        Ok(row)
    })
    .collect()
}

pub fn dimacs(text: &str) -> Check<(usize, Rows)> {
    let mut body = lines(text)?;
    let fields = body
        .next()
        .unwrap_or_default()
        .split(' ')
        .collect::<Vec<_>>();
    let ["p", "cnf", vars, count] = fields[..] else {
        return Err("expected p cnf header".into());
    };
    let vars = usize::try_from(number(vars)?).map_err(|_| "negative dimension")?;
    let count = usize::try_from(number(count)?).map_err(|_| "negative count")?;
    let input = rows(vars, body)?;
    if input.len() != count {
        return Err("wrong number of premises".into());
    }
    Ok((vars, input))
}

#[cfg(test)]
pub fn additions(vars: usize, text: &str) -> Check<Rows> {
    let proof = rows(vars, lines(text)?)?;
    if !proof.last().is_some_and(Vec::is_empty) {
        return Err("missing final empty DRAT clause".into());
    }
    Ok(proof)
}

type Database = BTreeMap<i32, Vec<i32>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Profile {
    Strict,
    Interchange,
}

/// Return true only if the final hint produced a conflict.
fn chain(db: &Database, facts: &mut BTreeSet<i32>, hints: &[i32], profile: Profile) -> Check<bool> {
    // This set lives for one lemma only. Only a clause already used to
    // justify a unit in this exact chain can be repeated without effect.
    let mut used = BTreeSet::new();
    for (i, id) in hints.iter().enumerate() {
        let row = db
            .get(id)
            .ok_or_else(|| format!("missing active clause {id}"))?;
        if profile == Profile::Interchange && used.contains(id) {
            continue;
        }
        let mut unit = None;
        for &lit in row {
            if facts.contains(&lit) {
                return Err(format!("hint {id} already satisfied"));
            }
            if !facts.contains(&-lit) && unit.replace(lit).is_some() {
                return Err(format!("hint {id} is not unit"));
            }
        }
        match unit {
            Some(lit) => {
                facts.insert(lit);
                if profile == Profile::Interchange {
                    used.insert(*id);
                }
            }
            None if i + 1 == hints.len() => return Ok(true),
            None => return Err(format!("unused hints after conflict at {id}")),
        }
    }
    Ok(false)
}

// LPR uses the second occurrence of the first literal to start the
// witness. Without one, the LRAT pivot itself is the one-literal witness.
fn addition<'a>(tokens: &mut impl Iterator<Item = &'a str>) -> Check<(Vec<i32>, Vec<i32>)> {
    let (mut lemma, mut witness) = (Vec::new(), Vec::new());
    let mut seen = BTreeSet::new();
    for token in tokens {
        let lit = number(token)?;
        if lit == 0 {
            return Ok((lemma, witness));
        }
        if witness.is_empty() && lemma.first() == Some(&lit) {
            seen.clear();
            witness.push(lit);
        } else if witness.is_empty() {
            lemma.push(lit);
        } else {
            witness.push(lit);
        }
        if lit == i32::MIN || !seen.insert(lit.unsigned_abs()) {
            return Err("invalid or repeated variable in clause or witness".into());
        }
    }
    Err("missing clause terminator".into())
}

fn justify(
    db: &Database,
    lemma: &[i32],
    witness: &[i32],
    hints: &[i32],
    profile: Profile,
) -> Check<()> {
    let mut facts: BTreeSet<_> = lemma.iter().map(|lit| -lit).collect();
    let split = hints.iter().position(|&id| id < 0).unwrap_or(hints.len());
    let (prefix, mut blocks) = hints.split_at(split);
    if chain(db, &mut facts, prefix, profile)? {
        return if blocks.is_empty() {
            Ok(())
        } else {
            Err("blocks after conflict".into())
        };
    }
    if profile == Profile::Strict || lemma.is_empty() || (!prefix.is_empty() && blocks.is_empty()) {
        return Err("hint list ends without conflict".into());
    }
    // Any model falsifying the lemma satisfies 'facts'. Overwriting its
    // witness variables satisfies the pivot. Check every active clause
    // that can lose a true literal without gaining one. Under the same
    // facts, its residual must follow by the supplied local chain.
    let w = if witness.is_empty() {
        &lemma[..1]
    } else {
        witness
    };
    for (&id, row) in db {
        if row.iter().any(|lit| w.contains(lit)) || !row.iter().any(|lit| w.contains(&-lit)) {
            continue;
        }
        if blocks.first() != Some(&-id) {
            return Err(format!("expected block for active clause {id}"));
        }
        let rest = &blocks[1..];
        let end = rest.iter().position(|&key| key < 0).unwrap_or(rest.len());
        let (local, tail) = rest.split_at(end);
        blocks = tail;
        let mut branch = facts.clone();
        let mut blocked = false;
        for &lit in row {
            if w.contains(&-lit) {
                continue;
            }
            if branch.contains(&lit) {
                blocked = true;
                break;
            }
            branch.insert(-lit);
        }
        if blocked {
            if !local.is_empty() {
                return Err(format!("unused hints for blocked clause {id}"));
            }
        } else if !chain(db, &mut branch, local, profile)? {
            return Err(format!("no conflict in block {id}"));
        }
    }
    if !blocks.is_empty() {
        return Err("unexpected or out-of-order block".into());
    }
    Ok(())
}

fn interchange_dimacs(text: &str) -> Check<(usize, Rows)> {
    read_dimacs(text, RowKind::Proof)
}

fn read_dimacs(text: &str, kind: RowKind) -> Check<(usize, Rows)> {
    if !text.is_ascii() {
        return Err("non-ASCII DIMACS".into());
    }
    let mut input = text
        .lines()
        .map(str::trim_ascii)
        .filter(|s| !s.is_empty() && !s.starts_with('c'));
    let fields = input
        .next()
        .unwrap_or_default()
        .split_ascii_whitespace()
        .collect::<Vec<_>>();
    let ["p", "cnf", vars, count] = fields[..] else {
        return Err("expected p cnf header".into());
    };
    let vars = usize::try_from(number(vars)?).map_err(|_| "negative dimension")?;
    let count = usize::try_from(number(count)?).map_err(|_| "negative count")?;
    let mut tokens = input.flat_map(str::split_ascii_whitespace).peekable();
    let mut rows = Vec::new();
    while tokens.peek().is_some() {
        rows.push(read_row(vars, &mut tokens, kind)?);
    }
    if rows.len() != count {
        return Err("wrong number of premises".into());
    }
    Ok((vars, rows))
}

/// The pinned writer retains variable numbers, clause order and literal
/// order. Demand an exact subsequence, including signs and multiplicity.
/// This is a provenance check only. The core proof still needs replay.
pub(super) fn check_core(input: &[u8], reduced: &[u8]) -> Check<()> {
    fn parse(data: &[u8]) -> Check<(usize, Rows)> {
        let text = std::str::from_utf8(data).map_err(|_| "invalid core DIMACS")?;
        read_dimacs(text, RowKind::CoreComparison)
    }
    let (vars, rows) = parse(input)?;
    let (declared, core) = parse(reduced)?;
    if vars != declared {
        return Err("core changed the DIMACS variable count".into());
    }
    let mut available = rows.iter();
    for (i, row) in core.iter().enumerate() {
        if !available.any(|source| source == row) {
            return Err(format!("core clause {} is not in source order", i + 1));
        }
    }
    Ok(())
}

/// Keep the original text-only admission contract for exported certificates.
pub fn verify(cnf: &str, lrat: &str) -> Check<()> {
    verify_text(cnf, lrat, Profile::Strict)
}

/// Read ASCII or binary LRAT/LPR. The only post-conclusion records
/// admitted here are deletions of still-active clauses.
pub fn verify_interchange(cnf: &str, proof: &[u8]) -> Check<()> {
    if matches!(proof.first(), Some(b'a' | b'd')) {
        let text = binary_to_ascii(cnf, proof)?;
        verify_text(cnf, &text, Profile::Interchange)
    } else {
        let text = std::str::from_utf8(proof).map_err(|_| "invalid LRAT text")?;
        verify_text(cnf, text, Profile::Interchange)
    }
}

fn verify_text(cnf: &str, lrat: &str, profile: Profile) -> Check<()> {
    let strict = profile == Profile::Strict;
    let (vars, premises) = if strict {
        dimacs(cnf)?
    } else {
        interchange_dimacs(cnf)?
    };
    if strict {
        let _ = lines(lrat)?;
    } else if !lrat.is_ascii() {
        return Err("non-ASCII LRAT".into());
    }
    let mut last = premises.len() as i32;
    let mut db: Database = (1..=last).zip(premises).collect();
    // A DIMACS premise may already close the proof. Keep the export
    // profile's explicit final-step requirement unchanged.
    let mut closed = !strict && db.values().any(Vec::is_empty);
    for line in lrat.lines() {
        let mut canonical = line.split(' ');
        let mut spaced = line.split_ascii_whitespace();
        let fields: &mut dyn Iterator<Item = &str> = if strict {
            &mut canonical
        } else {
            let line = line.trim_ascii();
            if line.is_empty() || line == "c" || line.starts_with("c ") || line.starts_with("c\t") {
                continue;
            }
            &mut spaced
        };
        let mut tokens = fields.peekable();
        let id = number(tokens.next().unwrap_or_default())?;
        let deletion = tokens.next_if_eq(&"d").is_some();
        if closed && (profile == Profile::Strict || !deletion) {
            return Err("trailing record after LRAT conclusion".into());
        }
        if id <= 0 || id < last || (deletion && strict && id != last) || (!deletion && id == last) {
            return Err(format!("invalid record id {id} after {last}"));
        }
        let (lemma, witness) = if deletion {
            (vec![], vec![])
        } else if strict {
            (clause(vars, &mut tokens)?, vec![])
        } else {
            addition(&mut tokens)?
        };
        let mut refs = tokens.map(number).collect::<Check<Vec<_>>>()?;
        if refs.pop() != Some(0)
            || refs
                .iter()
                .any(|&r| r == 0 || r == i32::MIN || ((deletion || strict) && r < 0))
        {
            return Err(format!(
                "record {id} has invalid references or no final zero"
            ));
        }
        if deletion {
            // A deletion marker may advance across an ID gap, but an
            // addition cannot reuse a reserved or previously deleted ID.
            last = id;
            for r in refs {
                if db.remove(&r).is_none() {
                    return Err(format!("cannot remove inactive clause {r}"));
                }
            }
        } else {
            justify(&db, &lemma, &witness, &refs, profile)
                .map_err(|e| format!("lemma {id}, {e}"))?;
            closed = lemma.is_empty();
            db.insert(id, lemma);
            last = id;
        }
    }
    if !closed {
        return Err("missing final empty LRAT clause".into());
    }
    Ok(())
}

// Binary LRAT uses an unsigned variable-byte value with the sign in bit 0.
// Keep the signed 32-bit range of the existing ASCII reader. Reject overlong
// encodings, negative zero and truncation rather than repairing the bytes.
fn read_int(bytes: &mut std::slice::Iter<'_, u8>) -> Check<i32> {
    let mut raw = 0u32;
    for shift in (0..=28).step_by(7) {
        let b = *bytes.next().ok_or("truncated binary integer")?;
        if shift == 28 && b > 15 {
            return Err("binary integer out of range".into());
        }
        raw |= u32::from(b & 127) << shift;
        if b & 128 == 0 {
            if (shift != 0 && b == 0) || raw == 1 {
                return Err("non-canonical binary integer".into());
            }
            let magnitude = (raw >> 1) as i32;
            return Ok(if raw & 1 == 0 { magnitude } else { -magnitude });
        }
    }
    Err("binary integer out of range".into())
}

/// Decode the binary 'a' and 'd' records emitted by LRAT-TRIM. For these
/// small fixtures, comparing the ASCII rendering is an independent format test.
pub fn binary_to_ascii(cnf: &str, proof: &[u8]) -> Check<String> {
    let mut last = interchange_dimacs(cnf)?.1.len() as i32;
    let mut out = String::new();
    let mut bytes = proof.iter();
    while let Some(&tag) = bytes.next() {
        let lists = match tag {
            b'a' => {
                last = read_int(&mut bytes)?;
                write!(&mut out, "{last}").unwrap();
                2
            }
            b'd' => {
                write!(&mut out, "{last} d").unwrap();
                1
            }
            _ => return Err(format!("unknown binary record {tag}")),
        };
        for _ in 0..lists {
            loop {
                let v = read_int(&mut bytes)?;
                write!(&mut out, " {v}").unwrap();
                if v == 0 {
                    break;
                }
            }
        }
        out.push('\n');
    }
    Ok(out)
}
