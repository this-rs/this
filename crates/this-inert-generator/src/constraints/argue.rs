//! Arguments led on the request itself, at any size: choices too many for their values, and
//! parities that contradict each other.
use super::*;

/// Parities a request states, each as its constraint and its place among that one's.
pub(super) type Parities = Vec<(usize, usize)>;

impl Problem {
    /// Choices of an `all_different` with fewer values between them than they are, read from
    /// the request itself: no bound on the clauses applies. None of them can be dropped: the
    /// others, reached from the one left out by moving choices around, then all find a place.
    /// Work is taken from `fuel`; nothing is said when it runs out.
    pub(super) fn crowded(&self, choices: &[usize], fuel: &mut u64) -> Option<Vec<usize>> {
        let names: Vec<usize> = choices
            .iter()
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let mut ids: BTreeMap<&str, usize> = BTreeMap::new();
        let mut open: Vec<Vec<usize>> = Vec::with_capacity(names.len());
        for &c in &names {
            let values = &self.choices[c].values;
            *fuel = fuel.checked_sub(values.len() as u64)?;
            let mut row = Vec::with_capacity(values.len());
            for v in values {
                let next = ids.len();
                row.push(*ids.entry(v).or_insert(next));
            }
            open.push(row);
        }
        let mut taken: Vec<Option<usize>> = vec![None; ids.len()];
        for i in 0..names.len() {
            // Breadth first over the values within reach; `via[v]` is the choice that led to v.
            let mut via: Vec<Option<usize>> = vec![None; ids.len()];
            let mut place: Vec<Option<usize>> = vec![None; names.len()];
            for (v, holder) in taken.iter().enumerate() {
                if let Some(h) = holder {
                    place[*h] = Some(v);
                }
            }
            let mut reached = vec![i];
            let mut at = 0;
            let mut free = None;
            'reach: while at < reached.len() {
                let c = reached[at];
                at += 1;
                *fuel = fuel.checked_sub(open[c].len() as u64 + 1)?;
                for &v in &open[c] {
                    if via[v].is_some() {
                        continue;
                    }
                    via[v] = Some(c);
                    match taken[v] {
                        Some(holder) => reached.push(holder),
                        None => {
                            free = Some(v);
                            break 'reach;
                        }
                    }
                }
            }
            let Some(mut v) = free else {
                let mut set: Vec<usize> = reached.iter().map(|&c| names[c]).collect();
                set.sort_unstable();
                return self.is_crowded(&set).then_some(set);
            };
            while let Some(c) = via[v] {
                taken[v] = Some(c);
                match place[c] {
                    Some(left) => v = left,
                    None => break,
                }
            }
        }
        None
    }

    /// The certificate, checked without the matching: distinct choices, fewer values.
    pub(super) fn is_crowded(&self, set: &[usize]) -> bool {
        let distinct: BTreeSet<usize> = set.iter().copied().collect();
        let values: BTreeSet<&str> = distinct
            .iter()
            .flat_map(|&c| self.choices[c].values.iter().map(String::as_str))
            .collect();
        distinct.len() == set.len() && values.len() < set.len()
    }

    /// The parities a constraint states over facts, the facts it sets outright included:
    /// each a list of literals and whether an odd number of them hold. None when it names a
    /// choice or a number, whose values are not free of each other.
    pub(super) fn parities(&self, i: usize) -> Vec<(Vec<Lit>, bool)> {
        let (of, whole) = match &self.constraints[i].kind {
            Kind::Parity { odd, of } => (of, Some(*odd)),
            Kind::All(of) => (of, None),
            Kind::Any(of) if of.len() == 1 => (of, None),
            _ => return vec![],
        };
        if of.iter().any(|l| !matches!(l.atom, Atom::Fact(_))) {
            return vec![];
        }
        match whole {
            Some(odd) => vec![(of.clone(), odd)],
            None => of.iter().map(|&l| (vec![l], true)).collect(),
        }
    }

    /// Parities, each named by its constraint and its place there, that sum to `0 = 1`, among
    /// those of some constraints. Elimination on the request itself, so no bound on the
    /// clauses applies. Work is taken from `fuel`: `None` when it runs out, `Some(None)` when
    /// the parities are consistent.
    pub(super) fn contradiction(
        &self,
        among: &[usize],
        fuel: &mut u64,
    ) -> Option<Option<Parities>> {
        let mut column: BTreeMap<Atom, usize> = BTreeMap::new();
        let mut rows = vec![];
        for &i in among {
            for (k, (of, odd)) in self.parities(i).into_iter().enumerate() {
                for l in &of {
                    let next = column.len();
                    column.entry(l.atom).or_insert(next);
                }
                rows.push(((i, k), of, odd));
            }
        }
        let (left, sums) = (column.len().div_ceil(64), rows.len().div_ceil(64));
        *fuel = fuel.checked_sub((rows.len() * (left + sums)) as u64)?;
        // One row of the basis per leading column, each with the parities it is the sum of.
        type Row = (Vec<u64>, Vec<u64>, bool);
        let mut basis: Vec<Option<Row>> = vec![None; column.len()];
        for (at, (_, of, odd)) in rows.iter().enumerate() {
            let (mut set, mut sum, mut odd) = (vec![0u64; left], vec![0u64; sums], *odd);
            for l in of {
                let c = column[&l.atom];
                set[c / 64] ^= 1 << (c % 64);
                odd ^= !l.holds;
            }
            sum[at / 64] |= 1 << (at % 64);
            loop {
                let lead = set.iter().position(|&w| w != 0);
                let Some(lead) = lead.map(|w| w * 64 + set[w].trailing_zeros() as usize) else {
                    if odd {
                        let used = (0..rows.len()).filter(|j| sum[j / 64] >> (j % 64) & 1 == 1);
                        return Some(Some(used.map(|j| rows[j].0).collect()));
                    }
                    break;
                };
                let Some((other, parts, right)) = &basis[lead] else {
                    basis[lead] = Some((set, sum, odd));
                    break;
                };
                *fuel = fuel.checked_sub((left + sums) as u64)?;
                set.iter_mut().zip(other).for_each(|(a, b)| *a ^= b);
                sum.iter_mut().zip(parts).for_each(|(a, b)| *a ^= b);
                odd ^= right;
            }
        }
        Some(None)
    }

    /// The certificate, checked without the elimination: distinct parities of the request in
    /// which every fact comes an even number of times, and that ask for an odd total.
    pub(super) fn is_contradiction(&self, parities: &[(usize, usize)]) -> bool {
        let distinct: BTreeSet<_> = parities.iter().collect();
        let (mut left, mut total) = (BTreeSet::new(), false);
        for &(i, k) in parities {
            let Some((of, odd)) = self.parities(i).into_iter().nth(k) else {
                return false;
            };
            total ^= odd;
            for l in of {
                total ^= !l.holds;
                if !left.remove(&l.atom) {
                    left.insert(l.atom);
                }
            }
        }
        distinct.len() == parities.len() && left.is_empty() && total
    }

    /// Constraints over facts whose parities contradict each other, none of which can be
    /// dropped: without any one, elimination finds the others consistent, hence satisfiable.
    pub(super) fn odd_ones(&self, fuel: &mut u64) -> Option<(Vec<usize>, bool)> {
        let of = |p: Parities| -> Vec<usize> {
            let set: BTreeSet<usize> = p.into_iter().map(|(i, _)| i).collect();
            set.into_iter().collect()
        };
        let all: Vec<usize> = (0..self.constraints.len()).collect();
        let found = self.contradiction(&all, fuel)??;
        if !self.is_contradiction(&found) {
            return None;
        }
        let mut set = of(found);
        let mut smallest = true;
        for i in set.clone() {
            if !set.contains(&i) {
                continue;
            }
            let rest: Vec<usize> = set.iter().copied().filter(|&j| j != i).collect();
            match self.contradiction(&rest, fuel) {
                Some(Some(p)) if self.is_contradiction(&p) => set = of(p),
                Some(None) => {}
                _ => smallest = false,
            }
        }
        Some((set, smallest))
    }
}
