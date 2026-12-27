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
    let mut row = vec![];
    let mut seen = Variables::default();
    for token in tokens {
        let lit = number(token)?;
        if lit == 0 {
            return Ok(row);
        }
        let v = lit.unsigned_abs();
        if lit == i32::MIN || v as usize > vars || !seen.insert(&row, v) {
            return Err(format!("invalid or repeated variable {v}"));
        }
        row.push(lit);
    }
    Err("missing clause terminator".into())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowKind {
    Proof,
    // Preserve duplicate literals for exact comparison with the input.
    CoreComparison,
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

// End offsets are counts in a Vec<i32> and always fit in isize.
// A deleted or skipped row retains its offset for the next row. Equal
// offsets alone never imply deletion, as an empty row can be live.
const INACTIVE: usize = 1 << (usize::BITS - 1);

#[derive(Default)]
struct Database {
    literals: Vec<i32>,
    slots: Vec<usize>,
    sparse: BTreeMap<i32, Vec<i32>>,
    extra_ids: usize,
    extra_literals: usize,
}

impl Database {
    fn end_row(&mut self) {
        self.slots.push(self.literals.len());
    }

    fn from_rows(rows: Rows) -> Self {
        let mut db = Self::default();
        for row in rows {
            db.literals.extend(row);
            db.end_row();
        }
        db
    }

    // The dense prefix retains up to 65,536 extra slots and 262,144
    // extra literals, including deleted rows. These are counts, not a
    // bound on allocator capacity. Use the ordered map for overflow and
    // while any sparse ID is live. Sparse rows are freed on deletion.
    fn add(&mut self, id: i32, row: &mut Vec<i32>) {
        let n = id as usize;
        let gap = n - self.slots.len();
        if self.sparse.is_empty()
            && gap <= 16
            && self.extra_ids + gap <= 65_536
            && row.len() <= 262_144 - self.extra_literals
        {
            self.extra_ids += gap;
            self.extra_literals += row.len();
            self.slots.resize(n - 1, self.literals.len() | INACTIVE);
            self.literals.extend_from_slice(row);
            self.end_row();
        } else {
            self.sparse.insert(id, std::mem::take(row));
        }
    }

    #[inline]
    fn get(&self, id: i32) -> Option<&[i32]> {
        let index = id as usize - 1;
        if let Some(&end) = self.slots.get(index) {
            if end & INACTIVE != 0 {
                return None;
            }
            let start = if index == 0 {
                0
            } else {
                self.slots[index - 1] & !INACTIVE
            };
            Some(&self.literals[start..end])
        } else {
            self.sparse.get(&id).map(Vec::as_slice)
        }
    }

    fn remove(&mut self, id: i32) -> bool {
        match self.slots.get_mut(id as usize - 1) {
            Some(end) if *end & INACTIVE == 0 => {
                *end |= INACTIVE;
                true
            }
            Some(_) => false,
            None => self.sparse.remove(&id).is_some(),
        }
    }

    // RAT/LPR requires residuals in original ID order, even after deletions.
    fn active(&self) -> impl Iterator<Item = (i32, &[i32])> {
        (1..=self.slots.len() as i32)
            .filter_map(|id| self.get(id).map(|row| (id, row)))
            .chain(self.sparse.iter().map(|(&id, row)| (id, row.as_slice())))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Profile {
    Strict,
    Interchange,
}

// Positive lemma IDs strictly increase. Stamping dense facts with the
// current lemma ID makes every previous assignment invisible in O(1).
// Only local witness assignments need a rollback trail. Large variables
// use the sparse map, which is cleared at each lemma.
struct Scratch {
    lemma_id: i32,
    // The sign of a stamp is the assignment, its magnitude the lemma ID.
    dense: Vec<i32>,
    sparse: HashMap<u32, i32>,
    trail: Vec<u32>,
}

impl Scratch {
    fn new(rows: usize) -> Self {
        Self {
            lemma_id: 0,
            dense: vec![0; rows.saturating_mul(2).clamp(64, 262_144)],
            sparse: HashMap::new(),
            trail: Vec::new(),
        }
    }

    // Return (already satisfied, unassigned). The remaining state is false.
    #[inline]
    fn state(&self, lit: i32) -> (bool, bool) {
        let v = lit.unsigned_abs();
        if let Some(&stamp) = self.dense.get(v as usize) {
            let expected = if lit > 0 {
                self.lemma_id
            } else {
                -self.lemma_id
            };
            (stamp == expected, stamp.abs() != self.lemma_id)
        } else {
            let known = self.sparse.get(&v).copied().unwrap_or(0);
            (known == lit, known == 0)
        }
    }

    // Call only for an unassigned variable, so rollback never removes
    // a fact established before the checkpoint.
    #[inline]
    fn assign<const LOCAL: bool>(&mut self, lit: i32) {
        let v = lit.unsigned_abs();
        debug_assert!(self.state(lit).1);
        if let Some(slot) = self.dense.get_mut(v as usize) {
            *slot = if lit > 0 {
                self.lemma_id
            } else {
                -self.lemma_id
            };
        } else {
            self.sparse.insert(v, lit);
        }
        if LOCAL {
            self.trail.push(v);
        }
    }

    fn rollback(&mut self) {
        for v in self.trail.drain(..) {
            if let Some(slot) = self.dense.get_mut(v as usize) {
                *slot = 0;
            } else {
                self.sparse.remove(&v);
            }
        }
    }
}

/// Return true only if the final hint produced a conflict.
fn chain<const LOCAL: bool>(
    db: &Database,
    facts: &mut Scratch,
    hints: &[i32],
    profile: Profile,
) -> Check<bool> {
    // A previous hint in this chain had to be unit and the assignment
    // remains in force. Thus a repeated ID is necessarily satisfied.
    // Index the prefix only if that case occurs. Each hint enters the
    // index at most once, even on a long run of duplicates.
    let mut previous: Option<HashSet<i32>> = None;
    'hints: for (i, &id) in hints.iter().enumerate() {
        if previous.as_mut().is_some_and(|ids| !ids.insert(id)) {
            continue;
        }
        let row = db
            .get(id)
            .ok_or_else(|| format!("missing active clause {id}"))?;
        let mut unit = 0;
        for &lit in row {
            let (satisfied, unknown) = facts.state(lit);
            if satisfied {
                if profile == Profile::Interchange && previous.is_none() && hints[..i].contains(&id)
                {
                    previous = Some(hints[..i].iter().copied().collect());
                    continue 'hints;
                }
                return Err(format!("hint {id} already satisfied"));
            }
            if unknown & (unit != 0) {
                return Err(format!("hint {id} is not unit"));
            }
            unit = if unknown { lit } else { unit };
        }
        if unit != 0 {
            facts.assign::<LOCAL>(unit);
        } else if i + 1 == hints.len() {
            return Ok(true);
        } else {
            return Err(format!("unused hints after conflict at {id}"));
        }
    }
    Ok(false)
}

// Avoid building a tree for the common short rows. For longer clauses
// seed it once from the already checked prefix.
#[derive(Default)]
struct Variables(BTreeSet<u32>);

impl Variables {
    fn insert(&mut self, row: &[i32], v: u32) -> bool {
        const SMALL: usize = 12;
        if row.len() < SMALL {
            return !row.iter().any(|lit| lit.unsigned_abs() == v);
        }
        if row.len() == SMALL {
            self.0.extend(row.iter().map(|lit| lit.unsigned_abs()));
        }
        self.0.insert(v)
    }
}

// LPR uses the second occurrence of the first literal to start the
// witness. Without one, the LRAT pivot itself is the one-literal witness.
fn addition(lemma: &mut Vec<i32>, mut next: impl FnMut() -> Check<i32>) -> Check<Vec<i32>> {
    lemma.clear();
    let mut witness = Vec::new();
    let mut seen = Variables::default();
    loop {
        let lit = next()?;
        if lit == 0 {
            return Ok(witness);
        }
        let row = if !witness.is_empty() {
            &mut witness
        } else if lemma.first() == Some(&lit) {
            seen = Variables::default();
            &mut witness
        } else {
            &mut *lemma
        };
        if lit == i32::MIN || !seen.insert(row, lit.unsigned_abs()) {
            return Err("invalid or repeated variable in clause or witness".into());
        }
        row.push(lit);
    }
}

fn justify(
    db: &Database,
    facts: &mut Scratch,
    lemma: &[i32],
    witness: &[i32],
    hints: &[i32],
    profile: Profile,
) -> Check<()> {
    for &lit in lemma {
        facts.assign::<false>(-lit);
    }
    let split = hints.iter().position(|&id| id < 0).unwrap_or(hints.len());
    let (prefix, mut blocks) = hints.split_at(split);
    if chain::<false>(db, facts, prefix, profile)? {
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
        let mut blocked = false;
        for &lit in row {
            if w.contains(&-lit) {
                continue;
            }
            let (satisfied, unknown) = facts.state(lit);
            if satisfied {
                blocked = true;
                break;
            }
            if unknown {
                facts.assign::<true>(-lit);
            }
        }
        if blocked {
            if !local.is_empty() {
                return Err(format!("unused hints for blocked clause {id}"));
            }
        } else if !chain::<true>(db, facts, local, profile)? {
            return Err(format!("no conflict in block {id}"));
        }
        facts.rollback();
    }
    if !blocks.is_empty() {
        return Err("unexpected or out-of-order block".into());
    }
    Ok(())
}

// Interchange only. Skip precisely the separators used by
// split_ascii_whitespace. Consume an entire canonical decimal token in
// one pass, including the boundary check after its last digit.
struct Fields<'a>(&'a [u8]);

impl Fields<'_> {
    #[inline]
    fn more(&mut self) -> bool {
        while let Some((&b, tail)) = self.0.split_first() {
            if !b.is_ascii_whitespace() {
                return true;
            }
            self.0 = tail;
        }
        false
    }

    #[inline(always)]
    fn integer(&mut self) -> Check<i32> {
        if !self.more() {
            return Err("missing integer".into());
        }
        self.token()
    }

    // A frequent run of four digits followed by a space or a fifth
    // digit and a space. Fall back on the full parser without consuming
    // any bytes unless all digits and the separator have been checked.
    #[inline]
    fn reference(&mut self) -> Check<i32> {
        let [a, b, c, d, e, f, ..] = *self.0 else {
            return self.token();
        };
        if (b'1'..=b'9').contains(&a)
            && b.is_ascii_digit()
            && c.is_ascii_digit()
            && d.is_ascii_digit()
        {
            let left = i32::from(a - b'0') * 10 + i32::from(b - b'0');
            let right = i32::from(c - b'0') * 10 + i32::from(d - b'0');
            if e == b' ' {
                self.0 = &self.0[5..];
                return Ok(left * 100 + right);
            }
            if e.is_ascii_digit() && f == b' ' {
                self.0 = &self.0[6..];
                return Ok(left * 1000 + right * 10 + i32::from(e - b'0'));
            }
        }
        self.token()
    }

    // The caller has already skipped whitespace and checked for EOF.
    #[inline(always)]
    fn token(&mut self) -> Check<i32> {
        let sign = self.0[0] == b'-';
        if sign {
            self.0 = &self.0[1..];
        }
        let Some((&first, mut rest)) = self.0.split_first() else {
            return Err("missing digits".into());
        };
        if !first.is_ascii_digit() || (first == b'0' && sign) {
            return Err("invalid integer".into());
        }
        if first == b'0' {
            if let Some((&delimiter, tail)) = rest.split_first() {
                if !delimiter.is_ascii_whitespace() {
                    return Err("non-canonical zero".into());
                }
                rest = tail;
            }
            self.0 = rest;
            return Ok(0);
        }
        let mut value = u32::from(first - b'0');
        while let Some((&b, tail)) = rest.split_first() {
            let digit = b.wrapping_sub(b'0');
            if digit > 9 {
                if !b.is_ascii_whitespace() {
                    return Err("invalid integer separator".into());
                }
                rest = tail;
                break;
            }
            // No valid literal, hint or ID can have magnitude > i32::MAX.
            if value > 214_748_364 {
                return Err("non-canonical or oversized integer".into());
            }
            value = value * 10 + u32::from(digit);
            rest = tail;
        }
        self.0 = rest;
        let n = i32::try_from(value).map_err(|_| "integer out of range")?;
        Ok(if sign { -n } else { n })
    }
}

fn interchange_dimacs(text: &str) -> Check<(usize, Database)> {
    read_dimacs(text, RowKind::Proof)
}

fn read_dimacs(text: &str, kind: RowKind) -> Check<(usize, Database)> {
    if !text.is_ascii() {
        return Err("non-ASCII DIMACS".into());
    }
    let mut body = text;
    let header = loop {
        let (line, tail) = body.split_once('\n').unwrap_or((body, ""));
        body = tail;
        let line = line.trim_ascii();
        if !line.is_empty() && !line.starts_with('c') {
            break line;
        }
        if body.is_empty() {
            return Err("expected p cnf header".into());
        }
    };
    let fields = header.split_ascii_whitespace().collect::<Vec<_>>();
    let ["p", "cnf", vars, count] = fields[..] else {
        return Err("expected p cnf header".into());
    };
    let vars = usize::try_from(number(vars)?).map_err(|_| "negative dimension")?;
    let count = usize::try_from(number(count)?).map_err(|_| "negative count")?;
    let mut db = Database::default();
    // Bound preallocation by observed bytes as well as declared size.
    db.slots.reserve(count.min(body.len() / 4).min(262_144));
    db.literals.reserve((body.len() / 4).min(1_048_576));
    let mut start = 0;
    // Generation zero is unused. Index small variables directly and keep
    // genuinely sparse IDs separate. Never allocate from the header alone.
    let mut seen = vec![0usize; (vars + 1).min(text.len()).min(262_144)];
    let mut overflow = BTreeSet::new();
    // DIMACS allows a clause to span lines. Only comment lines need
    // special treatment, and removing one must retain token separation.
    let mut filtered = String::new();
    if body.as_bytes().contains(&b'c') {
        for line in body.split_inclusive('\n') {
            if !line.trim_ascii_start().starts_with('c') {
                filtered.push_str(line);
            }
        }
        body = &filtered;
    }
    let mut fields = Fields(body.as_bytes());
    while fields.more() {
        let lit = fields.token()?;
        if lit == 0 {
            db.end_row();
            start = db.literals.len();
            overflow.clear();
            continue;
        }
        let v = lit.unsigned_abs() as usize;
        if v > vars {
            return Err(format!("invalid or repeated variable {v}"));
        }
        if kind == RowKind::Proof {
            let stamp = db.slots.len() + 1;
            let fresh = if let Some(mark) = seen.get_mut(v) {
                std::mem::replace(mark, stamp) != stamp
            } else {
                overflow.insert(v)
            };
            if !fresh {
                return Err(format!("invalid or repeated variable {v}"));
            }
        }
        db.literals.push(lit);
    }
    if start != db.literals.len() {
        return Err("missing clause terminator".into());
    }
    if db.slots.len() != count {
        return Err("wrong number of premises".into());
    }
    Ok((vars, db))
}

/// The pinned writer retains variable numbers, clause order and literal
/// order. Demand an exact subsequence, including signs and multiplicity.
/// This is a provenance check only. The core proof still needs replay.
pub(super) fn check_core(input: &[u8], reduced: &[u8]) -> Check<()> {
    fn parse(data: &[u8]) -> Check<(usize, Database)> {
        let text = std::str::from_utf8(data).map_err(|_| "invalid core DIMACS")?;
        read_dimacs(text, RowKind::CoreComparison)
    }
    let (vars, rows) = parse(input)?;
    let (declared, core) = parse(reduced)?;
    if vars != declared {
        return Err("core changed the DIMACS variable count".into());
    }
    let mut available = rows.active();
    for (i, row) in core.active() {
        if !available.any(|(_, source)| source == row) {
            return Err(format!("core clause {i} is not in source order"));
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
    facts: Scratch,
    last: i32,
    closed: bool,
    profile: Profile,
}

impl Replay {
    fn new(db: Database, profile: Profile) -> Self {
        let last = db.slots.len() as i32;
        // The export profile requires an explicit final step even if a
        // DIMACS premise is already empty.
        let closed = profile == Profile::Interchange && db.active().any(|(_, row)| row.is_empty());
        Self {
            facts: Scratch::new(db.slots.len()),
            db,
            last,
            closed,
            profile,
        }
    }

    fn record(
        &mut self,
        id: i32,
        added: Option<(&mut Vec<i32>, Vec<i32>)>,
        refs: &[i32],
    ) -> Check<()> {
        let strict = self.profile == Profile::Strict;
        let deletion = added.is_none();
        // An empty premise can finish a trace without additions, but it
        // does not prevent an explicit derivation. All addition IDs are
        // positive. The first addition replaces the implicit verdict below.
        if self.closed && self.facts.lemma_id != 0 && (strict || !deletion) {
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
            self.facts.lemma_id = id;
            self.facts.sparse.clear();
            justify(
                &self.db,
                &mut self.facts,
                lemma,
                &witness,
                refs,
                self.profile,
            )
            .map_err(|e| format!("lemma {id}, {e}"))?;
            self.closed = lemma.is_empty();
            self.db.add(id, lemma);
        } else {
            for r in refs {
                if !self.db.remove(*r) {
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
        let (vars, rows) = dimacs(cnf)?;
        (vars, Database::from_rows(rows))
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
    let mut lemma = Vec::new();
    for line in lrat.lines() {
        refs.clear();
        let (id, added) = if strict {
            let mut tokens = line.split(' ').peekable();
            let id = number(tokens.next().unwrap_or_default())?;
            let added = if tokens.next_if_eq(&"d").is_some() {
                None
            } else {
                lemma = clause(vars, &mut tokens)?;
                Some((&mut lemma, vec![]))
            };
            for token in tokens {
                refs.push(number(token)?);
            }
            (id, added)
        } else {
            let line = line.trim_ascii();
            if line.is_empty() || line == "c" || line.starts_with("c ") || line.starts_with("c\t") {
                continue;
            }
            let mut fields = Fields(line.as_bytes());
            let id = fields.integer()?;
            let added = if fields.more() && fields.0[0] == b'd' {
                fields.0 = &fields.0[1..];
                if !fields.0.first().is_some_and(u8::is_ascii_whitespace) {
                    return Err("invalid deletion marker".into());
                }
                None
            } else {
                let witness = addition(&mut lemma, || fields.integer())?;
                Some((&mut lemma, witness))
            };
            while fields.more() {
                refs.push(fields.reference()?);
            }
            (id, added)
        };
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
    let mut lemma = Vec::new();
    while let Some(&tag) = bytes.next() {
        let (id, added) = match tag {
            b'a' => {
                let id = read_int(&mut bytes)?;
                let witness = addition(&mut lemma, || read_int(&mut bytes))?;
                (id, Some((&mut lemma, witness)))
            }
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
#[inline]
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

    let mut last = interchange_dimacs(cnf)?.1.slots.len() as i32;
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
