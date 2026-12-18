//! In-memory MRV2 kernel. Raw witnesses are not verdicts; replay them
//! independently against the original CNF before rendering a verdict.
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub conflicts: usize,
    pub decisions: usize,
    pub propagations: usize,
    pub steps: usize,
    pub proof_literals: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Metrics {
    pub conflicts: usize,
    pub decisions: usize,
    pub propagations: usize,
    pub steps: usize,
    pub cover_picks: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Witness {
    Model(Vec<bool>),
    /// Addition-only RUP clauses, ending in an empty clause. Not general DRAT.
    Rup(Vec<Vec<i32>>),
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub witness: Witness,
    pub metrics: Metrics,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidInput,
    InternalInvariant,
}

struct Fuel {
    remaining: usize,
}
impl Fuel {
    fn spend(&mut self, n: usize) -> Option<()> {
        self.remaining = self.remaining.checked_sub(n)?;
        Some(())
    }
}

struct Solver {
    c: Vec<Vec<i32>>,
    w: Vec<Vec<usize>>,
    val: Vec<i8>,
    lev: Vec<usize>,
    why: Vec<Option<usize>>,
    trail: Vec<i32>,
    cuts: Vec<usize>,
    q: usize,
    activity: Vec<f64>,
    phase: Vec<bool>,
    bump: f64,
    cover: Vec<Vec<i32>>,
    cover_picks: usize,
    decisions: usize,
    conflicts: usize,
    propagations: usize,
    jumps: usize,
    skipped: usize,
}
fn vi(l: i32) -> usize {
    l.unsigned_abs() as usize
}
fn wi(l: i32) -> usize {
    2 * vi(l) + usize::from(l < 0)
}
impl Solver {
    fn new(n: usize) -> Self {
        Self {
            c: vec![],
            w: vec![vec![]; 2 * (n + 1)],
            val: vec![0; n + 1],
            lev: vec![0; n + 1],
            why: vec![None; n + 1],
            trail: vec![],
            cuts: vec![],
            q: 0,
            activity: vec![0.; n + 1],
            phase: vec![false; n + 1],
            bump: 1.,
            cover: vec![],
            cover_picks: 0,
            decisions: 0,
            conflicts: 0,
            propagations: 0,
            jumps: 0,
            skipped: 0,
        }
    }
    fn value(&self, l: i32) -> i8 {
        self.val[vi(l)] * if l > 0 { 1 } else { -1 }
    }
    fn add(&mut self, c: Vec<i32>) -> usize {
        let i = self.c.len();
        for &l in c.iter().take(2) {
            self.w[wi(l)].push(i)
        }
        self.c.push(c);
        i
    }
    fn put(&mut self, l: i32, r: Option<usize>) -> bool {
        let v = vi(l);
        if self.val[v] != 0 {
            return self.value(l) > 0;
        }
        self.val[v] = if l > 0 { 1 } else { -1 };
        self.phase[v] = l > 0;
        self.lev[v] = self.cuts.len();
        self.why[v] = r;
        self.trail.push(l);
        if r.is_some() {
            self.propagations += 1
        }
        true
    }
    fn propagate(&mut self, fuel: &mut Fuel, max_prop: usize) -> Option<Option<usize>> {
        while self.q < self.trail.len() {
            fuel.spend(1)?;
            let f = -self.trail[self.q];
            self.q += 1;
            let idx = wi(f);
            let todo = std::mem::take(&mut self.w[idx]);
            for (j, &i) in todo.iter().enumerate() {
                fuel.spend(self.c[i].len() + 1)?;
                if self.c[i].len() == 1 {
                    self.w[idx].extend_from_slice(&todo[j..]);
                    return Some(Some(i));
                }
                if self.c[i][1] != f {
                    self.c[i].swap(0, 1)
                }
                let keep = self.c[i][0];
                if self.value(keep) > 0 {
                    self.w[idx].push(i);
                    continue;
                }
                let alt = (2..self.c[i].len()).find(|&k| self.value(self.c[i][k]) >= 0);
                if let Some(k) = alt {
                    self.c[i].swap(1, k);
                    self.w[wi(self.c[i][1])].push(i);
                } else {
                    self.w[idx].push(i);
                    if self.val[vi(keep)] == 0 && self.propagations >= max_prop {
                        return None;
                    }
                    if !self.put(keep, Some(i)) {
                        self.w[idx].extend_from_slice(&todo[j + 1..]);
                        return Some(Some(i));
                    }
                }
            }
        }
        Some(None)
    }
    fn analyse(
        &mut self,
        mut clause: usize,
        fuel: &mut Fuel,
    ) -> Result<Option<(Vec<i32>, usize)>, Error> {
        let level = self.cuts.len();
        let mut seen = vec![false; self.val.len()];
        let mut learned = vec![0];
        let mut touched = 0usize;
        let mut pos = self.trail.len();
        let mut pivot = 0;
        loop {
            if fuel.spend(self.c[clause].len() + 1).is_none() {
                return Ok(None);
            }
            for &l in &self.c[clause] {
                let v = vi(l);
                if v == pivot || seen[v] || self.lev[v] == 0 {
                    continue;
                }
                seen[v] = true;
                self.activity[v] += self.bump;
                if self.lev[v] == level {
                    touched += 1
                } else {
                    learned.push(l)
                }
            }
            let p = loop {
                if fuel.spend(1).is_none() {
                    return Ok(None);
                }
                pos = pos.checked_sub(1).ok_or(Error::InternalInvariant)?;
                let x = self.trail[pos];
                if seen[vi(x)] {
                    break x;
                }
            };
            pivot = vi(p);
            seen[pivot] = false;
            touched = touched.checked_sub(1).ok_or(Error::InternalInvariant)?;
            if touched == 0 {
                learned[0] = -p;
                break;
            }
            clause = self.why[pivot].ok_or(Error::InternalInvariant)?;
        }
        if learned.len() == 1 {
            return Ok(Some((learned, 0)));
        }
        let i = (1..learned.len())
            .max_by_key(|&j| self.lev[vi(learned[j])])
            .unwrap();
        learned.swap(1, i);
        let back = self.lev[vi(learned[1])];
        Ok(Some((learned, back)))
    }
    fn undo(&mut self, level: usize) {
        if level >= self.cuts.len() {
            return;
        }
        let at = self.cuts[level];
        for &l in &self.trail[at..] {
            let v = vi(l);
            self.val[v] = 0;
            self.why[v] = None;
            self.lev[v] = 0;
        }
        self.trail.truncate(at);
        self.cuts.truncate(level);
        self.q = self.q.min(at);
    }
    fn recognize_cover(&mut self, fuel: &mut Fuel) -> Option<()> {
        // These are branch hints only. Recognition changes no CNF clause.
        fuel.spend(self.c.len())?;
        let canon = |a: i32, b: i32| if a < b { (a, b) } else { (b, a) };
        let pairs: BTreeSet<_> = self
            .c
            .iter()
            .filter(|v| v.len() == 2)
            .map(|v| canon(v[0], v[1]))
            .collect();
        let full_group = |c: &[i32], fuel: &mut Fuel| -> Option<bool> {
            for i in 0..c.len() {
                for j in i + 1..c.len() {
                    fuel.spend(1)?;
                    if !pairs.contains(&canon(-c[i], -c[j])) {
                        return Some(false);
                    }
                }
            }
            Some(true)
        };
        let mut sign = vec![0i32; self.val.len()];
        // Units and recognized 3+ alternatives are unambiguous in the
        // exact-cover dialect. Any other 3+ clause must trigger fallback.
        for c in self.c.iter().filter(|c| c.len() != 2) {
            if c.is_empty() || !full_group(c, fuel)? {
                return Some(());
            }
            for &l in c {
                let v = vi(l);
                if sign[v] != 0 && sign[v] != l.signum() {
                    return Some(());
                }
                sign[v] = l.signum();
            }
        }
        // A two-alternative row and its exclusion mirror are both binary.
        // Resolve its orientation through anchored variables; never guess
        // polarity in a disconnected binary-only component.
        loop {
            let mut changed = false;
            for &(a, b) in &pairs {
                fuel.spend(1)?;
                if !pairs.contains(&canon(-a, -b)) {
                    continue;
                }
                let (x, y) = (vi(a), vi(b));
                let (sx, sy) = (a.signum(), b.signum());
                if sign[x] != 0 && sign[y] != 0 {
                    if sign[x] * sx != sign[y] * sy {
                        return Some(());
                    }
                } else if sign[x] != 0 {
                    sign[y] = sign[x] * sx * sy;
                    changed = true;
                } else if sign[y] != 0 {
                    sign[x] = sign[y] * sy * sx;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        if sign[1..].contains(&0) {
            return Some(());
        }
        let mut multiplicity = vec![0usize; self.val.len()];
        let mut groups = Vec::new();
        for c in &self.c {
            fuel.spend(c.len() + 1)?;
            if c.iter().all(|l| sign[vi(*l)] == l.signum()) && full_group(c, fuel)? {
                groups.push(c.clone());
            }
        }
        for g in &groups {
            for &l in g {
                multiplicity[vi(l)] += 1;
            }
        }
        if groups.len() < 6 || multiplicity[1..].iter().any(|&x| x != 3) {
            return Some(());
        }
        let mut excludes = BTreeSet::new();
        for g in &groups {
            for i in 0..g.len() {
                for j in i + 1..g.len() {
                    fuel.spend(1)?;
                    excludes.insert(canon(-g[i], -g[j]));
                }
            }
        }
        for c in &self.c {
            if c.len() == 2 && excludes.contains(&canon(c[0], c[1])) {
                continue;
            }
            // Charge the worst permitted comparison per candidate.
            fuel.spend(groups.len() * (c.len() + 1))?;
            if !groups.contains(c) {
                return Some(());
            }
        }
        self.cover = groups;
        Some(())
    }
    fn pick(&mut self) -> Option<i32> {
        if let Some(g) = self
            .cover
            .iter()
            .filter(|g| !g.iter().any(|&l| self.value(l) > 0))
            .min_by_key(|g| g.iter().filter(|&&l| self.value(l) == 0).count())
        {
            let best = g
                .iter()
                .copied()
                .filter(|&l| self.value(l) == 0)
                .max_by(|&a, &b| {
                    self.activity[vi(a)]
                        .total_cmp(&self.activity[vi(b)])
                        .then_with(|| vi(b).cmp(&vi(a)))
                });
            if best.is_some() {
                self.cover_picks += 1;
                return best;
            }
        }
        (1..self.val.len())
            .filter(|&v| self.val[v] == 0)
            .max_by(|&a, &b| {
                self.activity[a]
                    .total_cmp(&self.activity[b])
                    .then_with(|| b.cmp(&a))
            })
            .map(|v| if self.phase[v] { v as i32 } else { -(v as i32) })
    }
}

/// Deterministic work counters, not a wall-clock guarantee. Includes bounded
/// preprocessing, watched propagation, heuristic comparisons and derivations.
/// Work ends with Unknown (without a partial witness) when any limit is reached.
pub fn solve(vars: usize, clauses: &[Vec<i32>], limits: Limits) -> Result<Attempt, Error> {
    if vars > 96
        || clauses.len() > 8192
        || clauses
            .iter()
            .any(|c| c.len() > 96 || c.iter().any(|&l| l == 0 || vi(l) > vars))
        || clauses.iter().map(Vec::len).sum::<usize>() > 65_536
        || limits.conflicts > 100_000
        || limits.decisions > 500_000
        || limits.propagations > 2_000_000
        || limits.steps > 500_000_000
        || limits.proof_literals > 1_000_000
    {
        return Err(Error::InvalidInput);
    }
    let mut s = Solver::new(vars);
    let mut fuel = Fuel {
        remaining: limits.steps,
    };
    let witness = search(&mut s, clauses, limits, &mut fuel)?;
    Ok(Attempt {
        witness,
        metrics: Metrics {
            conflicts: s.conflicts,
            decisions: s.decisions,
            propagations: s.propagations,
            steps: limits.steps - fuel.remaining,
            cover_picks: s.cover_picks,
        },
    })
}

fn search(
    s: &mut Solver,
    clauses: &[Vec<i32>],
    limits: Limits,
    fuel: &mut Fuel,
) -> Result<Witness, Error> {
    if limits.conflicts == 0 || limits.steps == 0 || limits.proof_literals == 0 {
        return Ok(Witness::Unknown);
    }
    let mut proof = Vec::new();
    let mut proof_size = 0;
    for original in clauses {
        if fuel.spend(original.len() * original.len() + 1).is_none() {
            return Ok(Witness::Unknown);
        }
        let mut c = original.clone();
        c.sort_unstable();
        c.dedup();
        if c.iter().any(|l| c.binary_search(&-l).is_ok()) {
            continue;
        }
        for &l in &c {
            s.activity[vi(l)] += 0.01
        }
        let len = c.len();
        let i = s.add(c);
        if len == 0 {
            return Ok(Witness::Rup(vec![vec![]]));
        }
        if len == 1 {
            let l = s.c[i][0];
            if s.val[vi(l)] == 0 && s.propagations >= limits.propagations {
                return Ok(Witness::Unknown);
            }
            if !s.put(l, Some(i)) {
                return Ok(Witness::Rup(vec![vec![]]));
            }
        }
    }
    if s.recognize_cover(fuel).is_none() {
        return Ok(Witness::Unknown);
    }
    loop {
        if s.conflicts >= limits.conflicts {
            return Ok(Witness::Unknown);
        }
        match s.propagate(fuel, limits.propagations) {
            None => return Ok(Witness::Unknown),
            Some(Some(c)) => {
                s.conflicts += 1;
                if s.cuts.is_empty() {
                    proof.push(vec![]);
                    return Ok(Witness::Rup(proof));
                }
                let Some((learned, target)) = s.analyse(c, fuel)? else {
                    return Ok(Witness::Unknown);
                };
                if fuel.spend(s.val.len() + learned.len()).is_none()
                    || proof_size + learned.len() + 2 > limits.proof_literals
                {
                    return Ok(Witness::Unknown);
                }
                let current = s.cuts.len();
                if current > target + 1 {
                    s.jumps += 1;
                    s.skipped += current - 1 - target
                }
                s.undo(target);
                proof_size += learned.len() + 1;
                proof.push(learned.clone());
                let assert = learned[0];
                let i = s.add(learned);
                if s.val[vi(assert)] == 0 && s.propagations >= limits.propagations {
                    return Ok(Witness::Unknown);
                }
                if !s.put(assert, Some(i)) {
                    return Err(Error::InternalInvariant);
                }
                s.bump *= 1.05;
                if s.bump > 1e90 {
                    for x in &mut s.activity {
                        *x *= 1e-90
                    }
                    s.bump *= 1e-90
                }
            }
            Some(None) => {
                let scan = s.val.len() + s.cover.iter().map(|g| g.len() * 3 + 1).sum::<usize>();
                if fuel.spend(scan).is_none() {
                    return Ok(Witness::Unknown);
                }
                let Some(l) = s.pick() else {
                    return Ok(Witness::Model(s.val[1..].iter().map(|v| *v > 0).collect()));
                };
                if s.decisions >= limits.decisions {
                    return Ok(Witness::Unknown);
                }
                s.decisions += 1;
                s.cuts.push(s.trail.len());
                if !s.put(l, None) {
                    return Err(Error::InternalInvariant);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NORMAL: Limits = Limits {
        conflicts: 1_000,
        decisions: 5_000,
        propagations: 5_000,
        steps: 1_000_000,
        proof_literals: 5_000,
    };
    fn formula() -> Vec<Vec<i32>> {
        vec![vec![1, 2], vec![-1, 2], vec![1, -2], vec![-1, -2]]
    }
    fn model_ok(cnf: &[Vec<i32>], model: &[bool]) -> bool {
        cnf.iter()
            .all(|c| c.iter().any(|&l| model[vi(l) - 1] == (l > 0)))
    }
    #[test]
    fn exact_problem_replays_deterministically() {
        let c = formula();
        let a = solve(2, &c, NORMAL).unwrap();
        assert_eq!(a, solve(2, &c, NORMAL).unwrap());
        assert!(matches!(a.witness, Witness::Rup(p) if p.last()==Some(&vec![]) && p.len()>1));
        let c = &c[..3];
        assert!(matches!(solve(2,c,NORMAL).unwrap().witness, Witness::Model(v) if model_ok(c,&v)));
    }
    #[test]
    fn every_search_cap_returns_no_partial_witness() {
        for limits in [
            Limits {
                conflicts: 1,
                ..NORMAL
            },
            Limits {
                decisions: 0,
                ..NORMAL
            },
            Limits {
                propagations: 0,
                ..NORMAL
            },
            Limits { steps: 1, ..NORMAL },
            Limits {
                proof_literals: 1,
                ..NORMAL
            },
        ] {
            let a = solve(2, &formula(), limits).unwrap();
            assert_eq!(a.witness, Witness::Unknown);
            assert!(a.metrics.conflicts <= limits.conflicts);
            assert!(a.metrics.decisions <= limits.decisions);
            assert!(a.metrics.propagations <= limits.propagations);
            assert!(a.metrics.steps <= limits.steps);
        }
    }
    #[test]
    fn malformed_or_overbound_input_fails_closed() {
        for l in [0, 3, -3, i32::MIN] {
            assert_eq!(solve(2, &[vec![l]], NORMAL), Err(Error::InvalidInput));
        }
        assert_eq!(solve(97, &[], NORMAL), Err(Error::InvalidInput));
        assert_eq!(
            solve(
                1,
                &[],
                Limits {
                    steps: usize::MAX,
                    ..NORMAL
                }
            ),
            Err(Error::InvalidInput)
        );
    }
    #[test]
    fn edge_cases_and_small_formulas_match_exhaustive_truth() {
        for seed in 0u32..256 {
            let mut rng = seed;
            let mut next = || {
                rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                rng >> 16
            };
            let cnf = (0..1 + next() % 10)
                .map(|_| {
                    (0..next() % 5)
                        .map(|_| {
                            let x = next() as i32;
                            (1 + x % 4) * if x & 4 == 0 { 1 } else { -1 }
                        })
                        .collect()
                })
                .collect::<Vec<Vec<i32>>>();
            let sat = (0..16)
                .any(|x| model_ok(&cnf, &(0..4).map(|i| x & (1 << i) != 0).collect::<Vec<_>>()));
            match solve(4, &cnf, NORMAL).unwrap().witness {
                Witness::Model(m) => assert!(sat && model_ok(&cnf, &m)),
                Witness::Rup(p) => assert!(!sat && p.last() == Some(&vec![])),
                Witness::Unknown => panic!("small problem exhausted normal fuel"),
            }
        }
        assert_eq!(
            solve(0, &[], NORMAL).unwrap().witness,
            Witness::Model(vec![])
        );
        assert_eq!(
            solve(0, &[vec![]], NORMAL).unwrap().witness,
            Witness::Rup(vec![vec![]])
        );
    }
}
