//! Adding constraints up: "nothing can cost less than this", or "these contradict each
//! other", shown by whole multiples of the constraints of the request.
//!
//! Each constraint that says `sum >= least` may be multiplied by a whole number, 0 or more,
//! and all of them added. Whatever a solution is, what it costs is then at least what that
//! sum leaves when every fact, choice and number takes its better end. A search with clauses
//! needs very many steps to see it; here it is one line of arithmetic, done in whole numbers
//! ([`Tally::shown`]). The multiples themselves come from a rough ascent in floating point,
//! which nothing rests on: bad ones only show less.
//!
//! What is left out (a map in one piece, blocks apart, parities, `allowed`) only makes the
//! bound lower, never wrong.
use super::{Atom, Item, Kind, Lit, Problem, Role, Sense};
use std::collections::{BTreeMap, HashMap};

/// `terms` add up to at least `least`.
struct Row {
    terms: Vec<(usize, i64)>,
    least: i64,
    /// The group it comes from; none for what a comparison with a number means.
    role: Option<Role>,
    /// The sum of the squares of its weights.
    norm: f64,
}

/// What a sum of constraints shows: the cost is at least `cost`, by the constraints and
/// choices listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Shown {
    pub cost: i64,
    pub by: Vec<Role>,
}

pub(super) struct Tally {
    /// The ends of each variable: facts, values of choices, numbers, then comparisons.
    ends: Vec<(i64, i64)>,
    rows: Vec<Row>,
    /// What each variable costs, and what is paid anyway.
    costs: Vec<i64>,
    paid: i64,
    /// Every cost is a multiple of this.
    unit: i64,
    multiples: Vec<f64>,
}

struct Writer<'p> {
    p: &'p Problem,
    picks: Vec<usize>,
    numbers: usize,
    ends: Vec<(i64, i64)>,
    comparisons: BTreeMap<Atom, usize>,
    rows: Vec<Row>,
}

/// A sum being written: a weight per variable, and a constant.
#[derive(Default)]
struct Total {
    terms: BTreeMap<usize, i128>,
    constant: i128,
}

impl Writer<'_> {
    /// Add `weight` for each literal that holds.
    fn literal(&mut self, total: &mut Total, weight: i128, l: Lit) {
        // One that must fail counts for all but what it speaks of.
        let sign = if l.holds { weight } else { -weight };
        total.constant += if l.holds { 0 } else { weight };
        match self.variable(l.atom) {
            Some(x) => *total.terms.entry(x).or_default() += sign,
            None => total.constant += sign,
        }
    }

    /// The variable of a fact, a value or a comparison; none for what always holds.
    fn variable(&mut self, atom: Atom) -> Option<usize> {
        let (n, v) = match atom {
            Atom::Fact(i) => return Some(i),
            Atom::Pick(c, j) => return Some(self.picks[c] + j),
            Atom::Always => return None,
            Atom::AtLeast(n, v) | Atom::Equal(n, v) => (n, v),
        };
        if let Some(&x) = self.comparisons.get(&atom) {
            return Some(x);
        }
        let x = self.ends.len();
        self.ends.push((0, 1));
        self.comparisons.insert(atom, x);
        let (min, max) = (self.p.numbers[n].min, self.p.numbers[n].max);
        let number = self.numbers + n;
        // When it holds the number is at least `v`…
        self.row(None, [(number, 1), (x, min - v)], min);
        if let Atom::Equal(..) = atom {
            // …and at most `v`;
            self.row(None, [(number, -1), (x, v - max)], -max);
        } else {
            // when it does not, the number is less.
            self.row(None, [(number, -1), (x, max - v + 1)], 1 - v);
        }
        Some(x)
    }

    fn row(
        &mut self,
        role: Option<Role>,
        terms: impl IntoIterator<Item = (usize, i64)>,
        least: i64,
    ) {
        let terms: Vec<(usize, i64)> = terms.into_iter().filter(|t| t.1 != 0).collect();
        let norm = terms.iter().map(|&(_, w)| (w as f64).powi(2)).sum();
        self.rows.push(Row {
            terms,
            least,
            role,
            norm,
        });
    }

    fn total(&mut self, of: &[(i64, Item)], sign: i128) -> Total {
        let mut total = Total::default();
        for &(weight, item) in of {
            let weight = sign * i128::from(weight);
            match item {
                Item::Lit(l) => self.literal(&mut total, weight, l),
                Item::Number(n) => {
                    *total.terms.entry(self.numbers + n).or_default() += weight;
                }
            }
        }
        total
    }

    /// `sign * of` adds up to at least `least` when all of `when` hold.
    fn at_least(&mut self, i: usize, when: &[Lit], of: &[(i64, Item)], sign: i128, least: i128) {
        let mut total = self.total(of, sign);
        // Each of `when` that fails makes up for the most that can be missing.
        let lowest: i128 = total
            .terms
            .iter()
            .map(|(&x, &w)| lower_end(w, self.ends[x]))
            .sum();
        let missing = (least - total.constant - lowest).max(0);
        for &l in when {
            let fails = Lit {
                holds: !l.holds,
                ..l
            };
            self.literal(&mut total, missing, fails);
        }
        let Ok(least) = i64::try_from(least - total.constant) else {
            return;
        };
        let terms: Option<Vec<(usize, i64)>> = total
            .terms
            .iter()
            .map(|(&x, &w)| Some((x, i64::try_from(w).ok()?)))
            .collect();
        // Figures too large to be safe: this one is left out.
        if let Some(terms) = terms {
            self.row(Some(Role::Constraint(i)), terms, least);
        }
    }

    fn constraint(&mut self, i: usize, kind: &Kind) {
        let plain =
            |of: &[Lit]| -> Vec<(i64, Item)> { of.iter().map(|&l| (1, Item::Lit(l))).collect() };
        match kind {
            Kind::Any(of) => self.at_least(i, &[], &plain(of), 1, 1),
            Kind::All(of) => {
                for l in of {
                    self.at_least(i, &[], &plain(&[*l]), 1, 1);
                }
            }
            Kind::If { when, then, any } => {
                if *any {
                    self.at_least(i, when, &plain(then), 1, 1);
                } else {
                    for l in then {
                        self.at_least(i, when, &plain(&[*l]), 1, 1);
                    }
                }
            }
            Kind::Count { when, min, max, of } => {
                let terms = plain(of);
                if *min > 0 {
                    self.at_least(i, when, &terms, 1, *min as i128);
                }
                if *max < of.len() {
                    self.at_least(i, when, &terms, -1, -(*max as i128));
                }
            }
            Kind::Sum { when, min, max, of } => {
                if let Some(min) = min {
                    self.at_least(i, when, of, 1, i128::from(*min));
                }
                if let Some(max) = max {
                    self.at_least(i, when, of, -1, -i128::from(*max));
                }
            }
            Kind::AllDifferent(choices) => {
                let mut takers: BTreeMap<&str, Vec<Lit>> = BTreeMap::new();
                for &c in choices {
                    for (j, v) in self.p.choices[c].values.iter().enumerate() {
                        takers.entry(v).or_default().push(Lit {
                            atom: Atom::Pick(c, j),
                            holds: true,
                        });
                    }
                }
                for takers in takers.values().filter(|t| t.len() > 1) {
                    self.at_least(i, &[], &plain(takers), -1, -1);
                }
            }
            Kind::Parity { .. }
            | Kind::Connected { .. }
            | Kind::Apart { .. }
            | Kind::Allowed { .. } => {}
        }
    }
}

fn lower_end(weight: i128, (min, max): (i64, i64)) -> i128 {
    (weight * i128::from(min)).min(weight * i128::from(max))
}

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

impl Tally {
    pub fn new(p: &Problem) -> Self {
        let mut ends = vec![(0, 1); p.facts.len()];
        let mut picks = vec![];
        for c in &p.choices {
            picks.push(ends.len());
            ends.extend(c.values.iter().map(|_| (0, 1)));
        }
        let numbers = ends.len();
        ends.extend(p.numbers.iter().map(|n| (n.min, n.max)));
        let mut w = Writer {
            p,
            picks,
            numbers,
            ends,
            comparisons: BTreeMap::new(),
            rows: vec![],
        };
        for (c, choice) in p.choices.iter().enumerate() {
            let first = w.picks[c];
            let values = first..first + choice.values.len();
            w.row(Some(Role::HasValue(c)), values.clone().map(|x| (x, 1)), 1);
            w.row(Some(Role::OneValue(c)), values.map(|x| (x, -1)), -1);
        }
        for (i, c) in p.constraints.iter().enumerate() {
            w.constraint(i, &c.kind);
        }
        let (mut costs, mut paid, mut unit) = (vec![], 0, 1);
        if let Some((sense, of)) = &p.objective {
            let sign = match sense {
                Sense::Minimize => 1,
                Sense::Maximize => -1,
            };
            let total = w.total(of, sign);
            // From 0 where every term is at its better end: the ends of the variables may
            // say less when a literal comes with its contrary, never more.
            let ideal = i128::from(sign as i64) * i128::from(p.ideal().unwrap_or(0));
            costs = vec![0; w.ends.len()];
            let mut sound = p.ideal().is_some();
            for (&x, &weight) in &total.terms {
                match i64::try_from(weight) {
                    Ok(weight) => costs[x] = weight,
                    Err(_) => sound = false,
                }
            }
            paid = i64::try_from(total.constant - ideal).unwrap_or(0);
            sound &= i128::from(paid) == total.constant - ideal;
            if sound {
                // Costs are `paid + sum`: multiples of what divides all of it.
                let all = costs.iter().zip(&w.ends).fold(paid, |g, (&c, e)| {
                    let wide = e.0 != 0 || e.1 != 0;
                    if wide { gcd(g, c) } else { g }
                });
                unit = all.abs().max(1);
            } else {
                // Nothing is claimed about costs too large to add up.
                (costs, paid) = (vec![], 0);
                w.rows.clear();
            }
        }
        costs.resize(w.ends.len(), 0);
        Tally {
            multiples: vec![0.0; w.rows.len()],
            ends: w.ends,
            rows: w.rows,
            costs,
            paid,
            unit,
        }
    }

    /// The same constraints with nothing to pay: showing a cost shows that they contradict
    /// each other.
    pub fn free(mut self) -> Self {
        self.costs.fill(0);
        (self.paid, self.unit) = (0, 1);
        self
    }

    /// How many weights there are: about the steps one round of the ascent takes.
    pub fn size(&self) -> usize {
        self.ends.len() + self.rows.iter().map(|r| r.terms.len()).sum::<usize>()
    }

    /// What whole multiples of the rows show, over `scale` times the cost: the check, in
    /// whole numbers only. The cost shown is divided by `scale` and rounded up.
    fn shown(&self, multiples: &[i128], scale: i128) -> i128 {
        let mut left: Vec<i128> = self.costs.iter().map(|&c| scale * i128::from(c)).collect();
        let mut sum = scale * i128::from(self.paid);
        for (row, &m) in self.rows.iter().zip(multiples).filter(|(_, m)| **m > 0) {
            sum += m * i128::from(row.least);
            for &(x, w) in &row.terms {
                left[x] -= m * i128::from(w);
            }
        }
        sum += left
            .iter()
            .zip(&self.ends)
            .map(|(&w, &e)| lower_end(w, e))
            .sum::<i128>();
        let unit = scale * i128::from(self.unit);
        (sum + unit - 1).div_euclid(unit) * i128::from(self.unit)
    }

    /// The best cost some rounding of the multiples shows.
    fn round(&self, multiples: &[f64]) -> (i128, Vec<i128>) {
        let mut best = (i128::MIN, vec![]);
        for scale in [1, 2, 3, 12, 1_000, 1_000_000] {
            let whole: Vec<i128> = multiples
                .iter()
                .map(|m| (m * scale as f64).round().clamp(0.0, 1e12) as i128)
                .collect();
            let shown = self.shown(&whole, scale);
            if shown > best.0 {
                best = (shown, whole);
            }
        }
        best
    }

    /// First multiples, exact where the ascent would only come close: each row in turn as
    /// much as what its variables still cost allows, then the pairs of rows that say the
    /// contrary of each other, "at least 20 of these" and "at most 19".
    fn start(&mut self) {
        let mut left: Vec<f64> = self.costs.iter().map(|&c| c as f64).collect();
        let mut seen: HashMap<Vec<(usize, i64)>, usize> = HashMap::new();
        for (i, row) in self.rows.iter().enumerate() {
            let room = row.terms.iter().map(|&(x, w)| left[x] / w as f64);
            let room = room.fold(f64::INFINITY, |a, b| a.min(b.max(0.0)));
            if room > 0.0 && room.is_finite() && row.terms.iter().all(|t| t.1 > 0) {
                self.multiples[i] = room;
                for &(x, w) in &row.terms {
                    left[x] -= room * w as f64;
                }
            }
            let contrary: Vec<(usize, i64)> = row.terms.iter().map(|&(x, w)| (x, -w)).collect();
            match seen.get(&contrary) {
                Some(&j) if self.rows[j].least > -row.least => {
                    self.multiples[i] = self.multiples[i].max(1.0);
                    self.multiples[j] = self.multiples[j].max(1.0);
                }
                _ => {
                    let other = seen.entry(row.terms.clone()).or_insert(i);
                    if self.rows[*other].least < row.least {
                        *other = i;
                    }
                }
            }
        }
    }

    /// Raise the multiples until they show a cost of `wanted`, or for `rounds` rounds
    /// without gain: each round adds more of the constraints that the cheapest way out
    /// breaks, less of those it keeps with room to spare. Starts from where it was left.
    pub fn climb(&mut self, wanted: i64, rounds: usize, steps: &mut u64) -> Option<Shown> {
        let size = self.size() as u64;
        if self.multiples.iter().all(|&m| m == 0.0) && *steps > 4 * size {
            *steps -= 4 * size;
            self.start();
        }
        let (mut at, mut best) = (self.multiples.clone(), f64::NEG_INFINITY);
        let (mut pace, mut idle, mut since) = (1.0f64, 0, 0);
        let mut way = vec![0.0f64; self.rows.len()];
        let mut left = vec![0.0f64; self.ends.len()];
        while idle < rounds && *steps > size && !self.rows.is_empty() {
            *steps -= size;
            for (l, &c) in left.iter_mut().zip(&self.costs) {
                *l = c as f64;
            }
            let mut value = self.paid as f64;
            for (row, &m) in self.rows.iter().zip(&at).filter(|(_, m)| **m > 0.0) {
                value += m * row.least as f64;
                for &(x, w) in &row.terms {
                    left[x] -= m * w as f64;
                }
            }
            for (l, &(min, max)) in left.iter_mut().zip(&self.ends) {
                let end = if *l >= 0.0 { min } else { max } as f64;
                value += *l * end;
                *l = end;
            }
            if best.is_infinite() || value > best + 1e-9 * best.abs().max(1.0) {
                let gain = value - best;
                best = value;
                self.multiples.clone_from(&at);
                since = 0;
                if gain > 1e-3 * (wanted as f64 - value).abs() {
                    idle = 0;
                }
                if value > wanted as f64 - self.unit as f64 + 1e-6
                    && self.round(&at).0 >= i128::from(wanted)
                {
                    break;
                }
            } else {
                since += 1;
                if since == 12 {
                    (pace, since) = (pace * 0.6, 0);
                    at.clone_from(&self.multiples);
                    way.fill(0.0);
                }
            }
            idle += 1;
            let mut size = 0.0;
            for ((row, d), &m) in self.rows.iter().zip(&mut way).zip(&at) {
                let sum: f64 = row.terms.iter().map(|&(x, w)| w as f64 * left[x]).sum();
                let short = (row.least as f64 - sum) / row.norm.max(1.0);
                *d = 0.6 * short + 0.4 * *d;
                if m <= 0.0 && *d < 0.0 {
                    *d = 0.0;
                }
                size += *d * *d * row.norm;
            }
            if size <= 1e-12 {
                break;
            }
            let step = pace * (wanted as f64 - value).max(1.0) / size;
            for (m, d) in at.iter_mut().zip(&way) {
                *m = (*m + step * d).max(0.0);
            }
        }
        let (cost, whole) = self.round(&self.multiples);
        let cost = i64::try_from(cost).ok().filter(|c| *c > 0)?;
        let mut by: Vec<Role> = vec![];
        for (row, _) in self.rows.iter().zip(&whole).filter(|(_, m)| **m > 0) {
            // The rows of a group follow each other.
            by.extend(row.role.filter(|r| by.last() != Some(r)));
        }
        Some(Shown { cost, by })
    }

    /// Keep only the rows of these groups, and what comparisons mean.
    pub fn only(&mut self, roles: &[Role]) {
        let kept: Vec<bool> = self
            .rows
            .iter()
            .map(|r| r.role.is_none_or(|r| roles.contains(&r)))
            .collect();
        let mut keep = kept.iter();
        self.rows.retain(|_| *keep.next().unwrap_or(&false));
        self.multiples = vec![0.0; self.rows.len()];
    }
}
