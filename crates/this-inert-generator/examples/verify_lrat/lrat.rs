//! Offline reader for small, trusted proof fixtures.
//! Follow only the supplied hints, never infer missing justifications.
//! Strict RUP export profile and a separate LRAT/LPR interchange profile.
//! See https://arxiv.org/abs/1612.02353 and
//! https://satcompetition.github.io/2024/downloads/checkers/cakelpr.pdf.
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

type Rows = Vec<Vec<i32>>;
type Check<T> = Result<T, String>;

fn lines(s: &str) -> Check<impl Iterator<Item = &str>> {
    if !s.ends_with('\n') || !s.is_ascii() || s.contains('\r') {
        return Err("expected complete ASCII lines ending in LF".into());
    }
    Ok(s.split_terminator('\n'))
}

fn number(s: &str) -> Check<i32> {
    // parse() checks the range and the remaining digits. Preserve the
    // canonical spelling without formatting every integer a second time.
    match s.as_bytes() {
        b"0" => return Ok(0),
        [b'1'..=b'9', ..] | [b'-', b'1'..=b'9', ..] => {
            if let Ok(n) = s.parse::<i32>() {
                return Ok(n);
            }
        }
        _ => {}
    }
    Err(format!("invalid integer {s:?}"))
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

// A premise ID is its one-based position in the input. Deleting a
// premise leaves a hole. Later IDs can be sparse, so keep only active
// additions in an ordered map. Neither a large gap nor a long sequence
// of deleted additions can grow the premise vector.
struct Database {
    premises: Vec<Option<Vec<i32>>>,
    additions: BTreeMap<i32, Vec<i32>>,
}

impl Database {
    fn new(rows: Rows) -> Self {
        Self {
            premises: rows.into_iter().map(Some).collect(),
            additions: BTreeMap::new(),
        }
    }

    fn get(&self, id: i32) -> Option<&[i32]> {
        let index = usize::try_from(id).ok()?.checked_sub(1)?;
        match self.premises.get(index) {
            Some(row) => row.as_deref(),
            None => self.additions.get(&id).map(Vec::as_slice),
        }
    }

    fn remove(&mut self, id: i32) -> Option<Vec<i32>> {
        let index = usize::try_from(id).ok()?.checked_sub(1)?;
        match self.premises.get_mut(index) {
            Some(row) => row.take(),
            None => self.additions.remove(&id),
        }
    }

    // RAT/LPR requires residuals in original ID order, even after deletions.
    fn active(&self) -> impl Iterator<Item = (i32, &[i32])> {
        (1..=self.premises.len() as i32)
            .zip(&self.premises)
            .filter_map(|(id, row)| row.as_deref().map(|r| (id, r)))
            .chain(self.additions.iter().map(|(&id, row)| (id, row.as_slice())))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Profile {
    Strict,
    Interchange,
}

/// Return true only if the final hint produced a conflict.
fn chain(
    db: &Database,
    facts: &mut HashMap<u32, i32>,
    hints: &[i32],
    profile: Profile,
) -> Check<bool> {
    // A chain can only continue past a hint that justified a unit.
    // The set is local to this chain, including for each witness block.
    // Facts store the signed literal under its variable. A unit is added
    // only when the variable has no known sign.
    let mut used = HashSet::new();
    for (i, id) in hints.iter().enumerate() {
        let row = db
            .get(*id)
            .ok_or_else(|| format!("missing active clause {id}"))?;
        if profile == Profile::Interchange && !used.insert(*id) {
            continue;
        }
        let mut unit = None;
        for &lit in row {
            if let Some(&known) = facts.get(&lit.unsigned_abs()) {
                if known == lit {
                    return Err(format!("hint {id} already satisfied"));
                }
            } else if unit.replace(lit).is_some() {
                return Err(format!("hint {id} is not unit"));
            }
        }
        match unit {
            Some(lit) => {
                facts.insert(lit.unsigned_abs(), lit);
            }
            None if i + 1 == hints.len() => return Ok(true),
            None => return Err(format!("unused hints after conflict at {id}")),
        }
    }
    Ok(false)
}

// LPR uses the second occurrence of the first literal to start the
// witness. Without one, the LRAT pivot itself is the one-literal witness.
fn addition(mut next: impl FnMut() -> Check<i32>) -> Check<(Vec<i32>, Vec<i32>)> {
    let (mut lemma, mut witness) = (Vec::new(), Vec::new());
    let mut seen = BTreeSet::new();
    loop {
        let lit = next()?;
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
}

fn justify(
    db: &Database,
    lemma: &[i32],
    witness: &[i32],
    hints: &[i32],
    profile: Profile,
) -> Check<()> {
    let mut facts: HashMap<_, _> = lemma.iter().map(|lit| (lit.unsigned_abs(), -lit)).collect();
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
    for (id, row) in db.active() {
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
            if branch.get(&lit.unsigned_abs()) == Some(&lit) {
                blocked = true;
                break;
            }
            branch.insert(lit.unsigned_abs(), -lit);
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
        verify_binary(cnf, proof)
    } else {
        let text = std::str::from_utf8(proof).map_err(|_| "invalid LRAT text")?;
        verify_text(cnf, text, Profile::Interchange)
    }
}

// Both encodings share the same state transitions. Only the reader knows
// whether a deletion ID was explicit (ASCII) or implicit (binary).
struct Replay {
    db: Database,
    last: i32,
    closed: bool,
    profile: Profile,
}

impl Replay {
    fn new(premises: Rows, profile: Profile) -> Self {
        let last = premises.len() as i32;
        // The export profile requires an explicit final step even if a
        // DIMACS premise is already empty.
        let closed = profile == Profile::Interchange && premises.iter().any(Vec::is_empty);
        Self {
            db: Database::new(premises),
            last,
            closed,
            profile,
        }
    }

    fn record(&mut self, id: i32, added: Option<(Vec<i32>, Vec<i32>)>, refs: &[i32]) -> Check<()> {
        let strict = self.profile == Profile::Strict;
        let deletion = added.is_none();
        if self.closed && (strict || !deletion) {
            return Err("trailing record after LRAT conclusion".into());
        }
        if id <= 0
            || id < self.last
            || (deletion && strict && id != self.last)
            || (!deletion && id == self.last)
        {
            return Err(format!("invalid record id {id} after {}", self.last));
        }
        if refs
            .iter()
            .any(|&r| r == 0 || r == i32::MIN || ((deletion || strict) && r < 0))
        {
            return Err(format!(
                "record {id} has invalid references or no final zero"
            ));
        }
        if let Some((lemma, witness)) = added {
            justify(&self.db, &lemma, &witness, refs, self.profile)
                .map_err(|e| format!("lemma {id}, {e}"))?;
            self.closed = lemma.is_empty();
            self.db.additions.insert(id, lemma);
        } else {
            for r in refs {
                if self.db.remove(*r).is_none() {
                    return Err(format!("cannot remove inactive clause {r}"));
                }
            }
        }
        // Deletions can reserve an ID gap, but no addition may reuse it.
        self.last = id;
        Ok(())
    }

    fn finish(self) -> Check<()> {
        if !self.closed {
            return Err("missing final empty LRAT clause".into());
        }
        Ok(())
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
    let mut replay = Replay::new(premises, profile);
    let mut refs = Vec::new();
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
        let added = if tokens.next_if_eq(&"d").is_some() {
            None
        } else if strict {
            Some((clause(vars, &mut tokens)?, vec![]))
        } else {
            Some(addition(|| {
                number(tokens.next().ok_or("missing clause terminator")?)
            })?)
        };
        refs.clear();
        for token in tokens {
            refs.push(number(token)?);
        }
        if refs.pop() != Some(0) {
            return Err(format!(
                "record {id} has invalid references or no final zero"
            ));
        }
        replay.record(id, added, &refs)?;
    }
    replay.finish()
}

fn verify_binary(cnf: &str, proof: &[u8]) -> Check<()> {
    let (_, premises) = interchange_dimacs(cnf)?;
    let mut replay = Replay::new(premises, Profile::Interchange);
    let mut bytes = proof.iter();
    let mut refs = Vec::new();
    while let Some(&tag) = bytes.next() {
        let (id, added) = match tag {
            b'a' => (
                read_int(&mut bytes)?,
                Some(addition(|| read_int(&mut bytes))?),
            ),
            b'd' => (replay.last, None),
            _ => return Err(format!("unknown binary record {tag}")),
        };
        refs.clear();
        loop {
            let value = read_int(&mut bytes)?;
            if value == 0 {
                break;
            }
            refs.push(value);
        }
        replay.record(id, added, &refs)?;
    }
    replay.finish()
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
#[cfg(test)]
pub fn binary_to_ascii(cnf: &str, proof: &[u8]) -> Check<String> {
    use std::fmt::Write;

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
