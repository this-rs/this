//! From constraints to clauses, sums and maps for the solver.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Role {
    /// A choice takes a value.
    HasValue(usize),
    /// A choice takes no more than one value.
    OneValue(usize),
    Constraint(usize),
    /// The objective costs at most this much.
    Bound(i64),
    /// Rules out a solution already found.
    Block,
}

/// `terms` add up to at most `bound`, when `guard` holds.
#[derive(Clone, Debug)]
pub(super) struct Sum {
    pub(super) terms: Vec<(i64, Term)>,
    pub(super) bound: i64,
    pub(super) guard: Option<i32>,
    /// In the search, a literal for "`guard` and the selector of the group"; 0 without guard.
    pub(super) both: i32,
}

/// Clauses, sums and a map to keep in one piece, that hold or fail together: what a
/// refutation names is a set of groups.
#[derive(Default)]
pub(super) struct Written {
    pub(super) clauses: Vec<Vec<i32>>,
    pub(super) sums: Vec<Sum>,
    pub(super) reach: Option<Reach>,
}

pub(super) struct Group {
    pub(super) role: Role,
    pub(super) written: Written,
}

/// Clauses that only say what some variables mean, from the first to the last: they can
/// always be satisfied, so they stand outside the groups.
pub(super) struct Meaning {
    pub(super) vars: std::ops::RangeInclusive<i32>,
    pub(super) clauses: Vec<Vec<i32>>,
}

pub(super) struct Compiled {
    pub(super) vars: usize,
    pub(super) facts: Vec<i32>,
    pub(super) picks: Vec<Vec<i32>>,
    pub(super) numbers: Vec<Number>,
    pub(super) equal: BTreeMap<(usize, i64), i32>,
    pub(super) always: i32,
    pub(super) meanings: Vec<Meaning>,
    pub(super) groups: Vec<Group>,
}

pub(super) fn fresh(vars: &mut usize) -> i32 {
    *vars += 1;
    *vars as i32
}

impl Compiled {
    pub(super) fn new(p: &Problem) -> Self {
        let mut vars = 0;
        let facts = (0..p.facts.len()).map(|_| fresh(&mut vars)).collect();
        let mut picks = vec![];
        for choice in &p.choices {
            picks.push((0..choice.values.len()).map(|_| fresh(&mut vars)).collect());
        }
        let always = fresh(&mut vars);
        let mut meanings = vec![Meaning {
            vars: always..=always,
            clauses: vec![vec![always]],
        }];
        let mut numbers = vec![];
        for n in &p.numbers {
            let number = Number::over(vars as i32 + 1, n.min, n.max);
            let first = vars as i32 + 1;
            vars += (n.max - n.min) as usize;
            // Each value says the one before.
            if n.max > n.min {
                meanings.push(Meaning {
                    vars: first..=vars as i32,
                    clauses: (first + 1..=vars as i32).map(|v| vec![-v, v - 1]).collect(),
                });
            }
            numbers.push(number);
        }
        let mut c = Compiled {
            vars,
            facts,
            picks,
            numbers,
            equal: BTreeMap::new(),
            always,
            meanings,
            groups: vec![],
        };
        c.name_equals(p);
        for i in 0..p.choices.len() {
            let has = vec![c.picks[i].clone()];
            let mut one = vec![];
            at_most(&mut c.vars, &c.picks[i], 1, &mut one);
            for (role, clauses) in [(Role::HasValue(i), has), (Role::OneValue(i), one)] {
                let written = Written {
                    clauses,
                    ..Default::default()
                };
                c.groups.push(Group { role, written });
            }
        }
        for (i, constraint) in p.constraints.iter().enumerate() {
            let mut vars = c.vars;
            let mut written = Written::default();
            c.encode(p, &mut vars, &constraint.kind, &mut written);
            c.vars = vars;
            c.groups.push(Group {
                role: Role::Constraint(i),
                written,
            });
        }
        c
    }

    /// A variable for each "number is exactly v" the request speaks of.
    pub(super) fn name_equals(&mut self, p: &Problem) {
        let mut wanted = BTreeSet::new();
        let mut note = |l: &Lit| {
            if let Atom::Equal(n, v) = l.atom {
                wanted.insert((n, v));
            }
        };
        let items = |of: &[(i64, Item)], note: &mut dyn FnMut(&Lit)| {
            for (_, item) in of {
                if let Item::Lit(l) = item {
                    note(l);
                }
            }
        };
        for c in &p.constraints {
            match &c.kind {
                Kind::Any(of) | Kind::All(of) | Kind::Parity { of, .. } => {
                    of.iter().for_each(&mut note)
                }
                Kind::If { when, then, .. } => when.iter().chain(then).for_each(&mut note),
                Kind::Count { when, of, .. } => when.iter().chain(of).for_each(&mut note),
                Kind::Sum { when, of, .. } => {
                    when.iter().for_each(&mut note);
                    items(of, &mut note);
                }
                Kind::Connected { places, links, .. } => {
                    places.iter().for_each(&mut note);
                    links
                        .iter()
                        .filter_map(|l| l.2.as_ref())
                        .for_each(&mut note);
                }
                Kind::Apart { blocks, .. } => blocks
                    .iter()
                    .filter_map(|b| b.present.as_ref())
                    .for_each(&mut note),
                Kind::AllDifferent(_) | Kind::Allowed { .. } => {}
            }
        }
        if let Some((_, of)) = &p.objective {
            items(of, &mut note);
        }
        for d in p.draw.iter().flat_map(|d| d.cells.iter().flatten()) {
            note(&d.1);
        }
        for (n, v) in wanted {
            // Strictly inside the range: an end is said by one comparison.
            let (Some(from), Some(past)) =
                (self.numbers[n].at_least(v), self.numbers[n].at_least(v + 1))
            else {
                continue;
            };
            let e = fresh(&mut self.vars);
            self.meanings.push(Meaning {
                vars: e..=e,
                clauses: vec![vec![-e, from], vec![-e, -past], vec![e, -from, past]],
            });
            self.equal.insert((n, v), e);
        }
    }

    /// How many places of a map a count asks for, somewhere between its two ends.
    pub(super) fn wanted(&self, p: &Problem, rule: &Reach) -> usize {
        let places: BTreeSet<i32> = rule.places().iter().copied().collect();
        p.constraints
            .iter()
            .filter_map(|c| match &c.kind {
                Kind::Count { when, min, max, of } if when.is_empty() && *min > 1 => {
                    let of = self.lits(of);
                    let room = (*max).min(of.len()).saturating_sub(*min);
                    of.iter()
                        .all(|l| places.contains(l))
                        .then(|| min + room * (p.seed % 5) as usize / 8)
                }
                _ => None,
            })
            .max()
            .unwrap_or(0)
    }

    /// The meanings of the variables some clauses use, and of those these use in turn.
    pub(super) fn meant(&self, used: &mut BTreeSet<i32>) -> Vec<&Vec<i32>> {
        let mut taken = vec![false; self.meanings.len()];
        let mut out = vec![];
        loop {
            let before = out.len();
            for (m, taken) in self.meanings.iter().zip(&mut taken) {
                if *taken || used.range(m.vars.clone()).next().is_none() {
                    continue;
                }
                *taken = true;
                for c in &m.clauses {
                    used.extend(c.iter().map(|l| l.abs()));
                    out.push(c);
                }
            }
            if out.len() == before {
                return out;
            }
        }
    }

    pub(super) fn lit(&self, l: &Lit) -> i32 {
        let v = match l.atom {
            Atom::Fact(i) => self.facts[i],
            Atom::Pick(c, j) => self.picks[c][j],
            // Both are strictly within the range of the number: reading made sure.
            Atom::AtLeast(n, v) => self.numbers[n].at_least(v).unwrap_or(self.always),
            Atom::Equal(n, v) => self.equal.get(&(n, v)).copied().unwrap_or(self.always),
            Atom::Always => self.always,
        };
        if l.holds { v } else { -v }
    }

    pub(super) fn terms(&self, of: &[(i64, Item)], sign: i64) -> Vec<(i64, Term)> {
        of.iter()
            .map(|&(weight, item)| {
                let term = match item {
                    Item::Lit(l) => Term::Literal(self.lit(&l)),
                    Item::Number(n) => Term::Number(self.numbers[n]),
                };
                (sign * weight, term)
            })
            .collect()
    }

    pub(super) fn lits(&self, of: &[Lit]) -> Vec<i32> {
        of.iter().map(|l| self.lit(l)).collect()
    }

    /// One literal for "all of these hold", which the clauses may only make true.
    pub(super) fn both(vars: &mut usize, when: &[i32], out: &mut Vec<Vec<i32>>) -> Option<i32> {
        match when {
            [] => None,
            [one] => Some(*one),
            _ => {
                let all = fresh(vars);
                let mut clause: Vec<i32> = when.iter().map(|l| -l).collect();
                clause.push(all);
                out.push(clause);
                Some(all)
            }
        }
    }

    pub(super) fn encode(&self, p: &Problem, vars: &mut usize, kind: &Kind, written: &mut Written) {
        let out = &mut written.clauses;
        match kind {
            Kind::Any(of) => out.push(self.lits(of)),
            Kind::All(of) => out.extend(self.lits(of).into_iter().map(|l| vec![l])),
            Kind::If { when, then, any } => {
                let unless: Vec<i32> = self.lits(when).into_iter().map(|l| -l).collect();
                if *any {
                    out.push([unless, self.lits(then)].concat());
                } else {
                    for t in self.lits(then) {
                        let mut clause = unless.clone();
                        clause.push(t);
                        out.push(clause);
                    }
                }
            }
            Kind::Count { when, min, max, of }
                if count_weight(of.len(), *min, *max) > MAX_COUNT =>
            {
                let guard = Self::both(vars, &self.lits(when), out);
                let n = of.len() as i64;
                for (limit, sign) in [(*max.min(&of.len()) as i64, 1), (*min as i64, -1)] {
                    if (sign == 1 && limit < n) || (sign == -1 && limit > 0) {
                        written.sums.push(Sum {
                            terms: self
                                .lits(of)
                                .into_iter()
                                .map(|l| (sign, Term::Literal(l)))
                                .collect(),
                            bound: sign * limit,
                            guard,
                            both: 0,
                        });
                    }
                }
            }
            Kind::Count { when, min, max, of } => {
                let from = out.len();
                within(vars, &self.lits(of), *min, *max, out);
                let unless: Vec<i32> = self.lits(when).into_iter().map(|l| -l).collect();
                for clause in &mut out[from..] {
                    clause.extend(&unless);
                }
            }
            Kind::Sum { when, min, max, of } => {
                let guard = Self::both(vars, &self.lits(when), out);
                for (limit, sign) in [(max, 1), (min, -1)] {
                    if let Some(limit) = limit {
                        written.sums.push(Sum {
                            terms: self.terms(of, sign),
                            bound: sign * limit,
                            guard,
                            both: 0,
                        });
                    }
                }
            }
            Kind::Connected {
                places,
                links,
                from,
                ..
            } => {
                let places = self.lits(places);
                let roots = match from {
                    Some(f) => vec![(*f, places[*f])],
                    None => {
                        // The first place in use, so that there is one way to say it.
                        let mut roots = vec![];
                        let mut before: Option<i32> = None;
                        for (i, &p) in places.iter().enumerate() {
                            let root = fresh(vars);
                            out.push(vec![-root, p]);
                            if let Some(b) = before {
                                out.push(vec![-root, -b]);
                            }
                            roots.push((i, root));
                            let some = fresh(vars);
                            out.push(vec![-p, some]);
                            out.extend(before.map(|b| vec![-b, some]));
                            before = Some(some);
                        }
                        roots
                    }
                };
                let links = links
                    .iter()
                    .map(|&(a, b, open)| Link {
                        ends: (a, b),
                        open: open.map(|l| self.lit(&l)),
                    })
                    .collect();
                written.reach = Some(Reach::new(places, links, roots));
            }
            Kind::Apart { blocks, gap } => {
                let term = |weight: i64, m: Measure| match m {
                    Measure::Fixed(v) => (weight * v, None),
                    Measure::Number(n) => (0, Some((weight, Term::Number(self.numbers[n])))),
                };
                for (i, a) in blocks.iter().enumerate() {
                    for b in &blocks[i + 1..] {
                        let mut ways: Vec<i32> = [a.present, b.present]
                            .into_iter()
                            .flatten()
                            .map(|l| -self.lit(&l))
                            .collect();
                        for axis in 0..a.axes.len() {
                            for (first, second) in [(a, b), (b, a)] {
                                // first.at + first.size + gap - second.at <= 0
                                let way = fresh(vars);
                                ways.push(way);
                                let (at, size) = first.axes[axis];
                                let parts =
                                    [term(1, at), term(1, size), term(-1, second.axes[axis].0)];
                                let fixed: i64 = parts.iter().map(|t| t.0).sum();
                                written.sums.push(Sum {
                                    terms: parts.iter().filter_map(|t| t.1).collect(),
                                    bound: -fixed - gap,
                                    guard: Some(way),
                                    both: 0,
                                });
                            }
                        }
                        out.push(ways);
                    }
                }
            }
            Kind::Allowed { choices, rows } => {
                if let [a, b] = choices[..] {
                    // Two choices: what each value leaves to the other.
                    for (one, other, i, k) in [(a, b, 0, 1), (b, a, 1, 0)] {
                        for (j, &pick) in self.picks[one].iter().enumerate() {
                            let mut clause = vec![-pick];
                            let with = rows.iter().filter(|r| r[i] == j).map(|r| r[k]);
                            let with: BTreeSet<usize> = with.collect();
                            if with.len() == self.picks[other].len() {
                                continue;
                            }
                            clause.extend(with.iter().map(|&m| self.picks[other][m]));
                            out.push(clause);
                        }
                    }
                } else {
                    let mut some = vec![];
                    for row in rows {
                        let r = fresh(vars);
                        some.push(r);
                        for (&j, &c) in row.iter().zip(choices) {
                            out.push(vec![-r, self.picks[c][j]]);
                        }
                    }
                    out.push(some);
                }
            }
            Kind::AllDifferent(choices) => {
                let mut by_value: BTreeMap<&str, Vec<i32>> = BTreeMap::new();
                for &c in choices {
                    for (j, v) in p.choices[c].values.iter().enumerate() {
                        by_value.entry(v).or_default().push(self.picks[c][j]);
                    }
                }
                for lits in by_value.values() {
                    at_most(vars, lits, 1, out);
                }
            }
            Kind::Parity { odd, of } => parity(vars, &self.lits(of), *odd, out),
        }
    }
}

/// Between `min` and `max` of `lits` are true, each position counted.
pub(super) fn within(
    vars: &mut usize,
    lits: &[i32],
    min: usize,
    max: usize,
    out: &mut Vec<Vec<i32>>,
) {
    let n = lits.len();
    if min > n {
        out.push(vec![]);
        return;
    }
    if min == 1 {
        out.push(lits.to_vec());
    } else if min > 1 {
        let negated: Vec<i32> = lits.iter().map(|l| -l).collect();
        at_most(vars, &negated, n - min, out);
    }
    at_most(vars, lits, max, out);
}

/// Literals of a count by halves up to `top`, estimated from above.
pub(super) fn halves_weight(n: usize, top: usize) -> usize {
    // At each depth, `n / size` counts, each from two halves of at most `min(size, top)`.
    let mut weight = 0usize;
    let mut size = 1;
    while size < n {
        let half = size.min(top) + 1;
        let whole = (2 * size).min(top) + 1;
        let pairs = (half * half).min(half.saturating_mul(whole) / 2 + whole);
        weight = weight.saturating_add((n / (2 * size) + 1).saturating_mul(3 * pairs));
        size *= 2;
    }
    weight
}

/// Literals of a count between `min` and `max` of `n`.
pub(super) fn count_weight(n: usize, min: usize, max: usize) -> usize {
    let least = if min > 1 && min <= n {
        at_most_weight(n, n - min)
    } else {
        n
    };
    least.saturating_add(at_most_weight(n, max))
}

pub(super) fn at_most_weight(n: usize, k: usize) -> usize {
    if k >= n {
        0
    } else if k == 0 {
        n
    } else if k == 1 && n <= PAIRWISE {
        n * n
    } else {
        halves_weight(n, k + 1)
    }
}

/// At most `k` of `lits` are true: pairwise for one of few, else by counting them.
pub(super) fn at_most(vars: &mut usize, lits: &[i32], k: usize, out: &mut Vec<Vec<i32>>) {
    let n = lits.len();
    if k >= n {
        return;
    }
    if k == 0 {
        out.extend(lits.iter().map(|&l| vec![-l]));
        return;
    }
    if k == 1 && n <= PAIRWISE {
        for a in 0..n {
            for b in a + 1..n {
                out.push(vec![-lits[a], -lits[b]]);
            }
        }
        return;
    }
    let counts = count(vars, lits, k + 1, true, false, out);
    out.push(vec![-counts[k]]);
}

/// An odd (or even) number of `lits` are true: a chain of three-variable exclusive-ors,
/// each written as its four clauses, the shape the Harnais's parity argument reads.
pub(super) fn parity(vars: &mut usize, lits: &[i32], odd: bool, out: &mut Vec<Vec<i32>>) {
    let Some((&last, rest)) = lits.split_last() else {
        if odd {
            out.push(vec![]);
        }
        return;
    };
    let Some((&first, middle)) = rest.split_first() else {
        out.push(vec![if odd { last } else { -last }]);
        return;
    };
    let mut sum = first;
    for &l in middle {
        let t = fresh(vars);
        // t = sum ^ l: no odd number of true among sum, l, t.
        out.push(vec![-sum, l, t]);
        out.push(vec![sum, -l, t]);
        out.push(vec![sum, l, -t]);
        out.push(vec![-sum, -l, -t]);
        sum = t;
    }
    if odd {
        out.push(vec![sum, last]);
        out.push(vec![-sum, -last]);
    } else {
        out.push(vec![-sum, last]);
        out.push(vec![sum, -last]);
    }
}
