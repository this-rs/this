//! Being in one piece, as a [`Rule`] of the open solver.
//!
//! "Every room can be reached from the entrance" takes too many clauses to write out: one per
//! way to be cut off. [`Reach`] looks at the values the search has given so far and hands over
//! the ones it breaks, as soon as a part is closed off — long before every value is chosen.
use crate::cdcl_open::{Rule, Values};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// The part of what surely hangs together with a root.
const SURE: usize = usize::MAX;

/// A link two places may have. Without a literal it is there whenever both places are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    pub ends: (usize, usize),
    pub open: Option<i32>,
}

/// Every place in use is reached from a root through places in use and open links.
///
/// `places[p]` is the literal "place `p` is in use". `roots` lists places with a literal
/// each: "the walk starts here". The clauses must make a root a place in use. Several roots
/// may hold; each place in use is then reached from one of them.
#[derive(Clone, Debug)]
pub struct Reach {
    places: Vec<i32>,
    links: Vec<Link>,
    roots: Vec<(usize, i32)>,
    guard: Option<i32>,
    /// What passing by each place costs when looking for a way: 1, unless it is to wander.
    toll: Vec<u32>,
    /// How many places it would put in use when nothing else says so, whether there are fewer
    /// yet, and a draw for which.
    aim: usize,
    short: bool,
    state: u64,
    around: Vec<Vec<usize>>,
    /// Scratch space: the part each place was found in, and by which link.
    part: Vec<usize>,
    from: Vec<usize>,
}

impl Reach {
    pub fn new(places: Vec<i32>, links: Vec<Link>, roots: Vec<(usize, i32)>) -> Self {
        let mut around = vec![vec![]; places.len()];
        for (i, l) in links.iter().enumerate() {
            around[l.ends.0].push(i);
            around[l.ends.1].push(i);
        }
        Self {
            part: vec![0; places.len()],
            from: vec![0; places.len()],
            places,
            links,
            roots,
            guard: None,
            toll: vec![1; around.len()],
            aim: 0,
            short: false,
            state: 1,
            around,
        }
    }

    /// Have the ways it suggests wander, differently for each seed, instead of going by the
    /// shortest: only what is suggested changes, never what is obeyed.
    pub fn wander(mut self, seed: u64) -> Self {
        self.state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        for i in 0..self.toll.len() {
            self.toll[i] = 1 + self.draw(5) as u32;
        }
        self
    }

    /// Have it suggest growing, next to what is already in use, up to this many places: for a
    /// map that must have at least so many. Scattered ones would then have to be joined.
    pub fn aim(mut self, places: usize) -> Self {
        self.aim = places;
        self
    }

    fn draw(&mut self, below: u64) -> u64 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        (self.state >> 33) % below
    }

    /// The same rule, only when a literal holds.
    pub fn when(mut self, guard: i32) -> Self {
        self.guard = Some(guard);
        self
    }

    /// Every literal the rule speaks of.
    pub fn literals(&self) -> impl Iterator<Item = i32> + '_ {
        let links = self.links.iter().filter_map(|l| l.open);
        let places = self.places.iter().copied();
        places.chain(links).chain(self.roots()).chain(self.guard)
    }

    pub fn places(&self) -> &[i32] {
        &self.places
    }

    /// Whether it suggests putting places in use by itself.
    pub fn grows(&self) -> bool {
        self.aim > 0
    }

    pub fn roots(&self) -> impl Iterator<Item = i32> + '_ {
        self.roots.iter().map(|r| r.1)
    }

    fn other(&self, link: usize, place: usize) -> usize {
        let (a, b) = self.links[link].ends;
        if a == place { b } else { a }
    }

    /// Whether a place found on the way out is still to be decided.
    fn grows_to(&self, values: &Values, p: usize) -> bool {
        self.part[p] == 1 && values.of(self.places[p]) == 0
    }

    /// The places that may still be used next to one, at what reaching them costs.
    fn outwards(
        &self,
        values: &Values,
        frontier: &mut BinaryHeap<Reverse<(u32, usize, usize)>>,
        cost: u32,
        here: usize,
    ) {
        for &l in &self.around[here] {
            let next = self.other(l, here);
            if values.of(self.places[next]) >= 0
                && self.links[l].open.is_none_or(|o| values.of(o) >= 0)
            {
                frontier.push(Reverse((cost + self.toll[next], next, l)));
            }
        }
    }

    /// Whether the rule implies a clause, by a walk that shares nothing with the search: with
    /// every literal of the clause false, a place it says is in use is cut off from every
    /// root.
    pub fn implies(&self, clause: &[i32]) -> bool {
        let no = |l: i32| clause.contains(&l);
        if self.guard.is_some_and(|g| !no(-g)) {
            return false;
        }
        self.places.iter().enumerate().any(|(start, &p)| {
            if !clause.contains(&-p) || no(p) {
                return false;
            }
            let mut seen = vec![false; self.places.len()];
            let mut stack = vec![start];
            seen[start] = true;
            while let Some(here) = stack.pop() {
                if self.roots.iter().any(|&(r, l)| r == here && !no(l)) {
                    return false;
                }
                for l in &self.links {
                    let next = match l.ends {
                        (a, b) if a == here => b,
                        (a, b) if b == here => a,
                        _ => continue,
                    };
                    if !seen[next] && !no(self.places[next]) && !l.open.is_some_and(no) {
                        seen[next] = true;
                        stack.push(next);
                    }
                }
            }
            true
        })
    }

    /// Whether the rule holds in a model, by the same kind of walk.
    pub fn holds(&self, on: impl Fn(i32) -> bool) -> bool {
        if self.guard.is_some_and(|guard| !on(guard)) {
            return true;
        }
        let mut seen = vec![false; self.places.len()];
        let mut stack: Vec<usize> = vec![];
        for &(r, l) in &self.roots {
            if on(l) && on(self.places[r]) && !seen[r] {
                seen[r] = true;
                stack.push(r);
            }
        }
        while let Some(here) = stack.pop() {
            for &l in &self.around[here] {
                let next = self.other(l, here);
                if !seen[next] && on(self.places[next]) && self.links[l].open.is_none_or(&on) {
                    seen[next] = true;
                    stack.push(next);
                }
            }
        }
        self.places.iter().zip(&seen).all(|(&p, &s)| s || !on(p))
    }
}

impl Rule for Reach {
    fn check(&mut self, values: &Values, broken: &mut Vec<Vec<i32>>) {
        if self.guard.is_some_and(|g| values.of(g) <= 0) {
            return;
        }
        let n = self.places.len();
        self.part.fill(0);
        values.spend((n / 4 + self.roots.len()) as u64 + 1);
        // From every root that may still be one, through all that is not ruled out.
        let mut stack: Vec<usize> = vec![];
        for &(r, l) in &self.roots {
            if values.of(l) >= 0 && values.of(self.places[r]) >= 0 && self.part[r] == 0 {
                self.part[r] = 1;
                stack.push(r);
            }
        }
        let mut steps = 0;
        let mut parts = 1;
        let mut start = 0;
        let mut inside: Vec<usize> = vec![];
        loop {
            while let Some(here) = stack.pop() {
                steps += self.around[here].len() as u64;
                for &l in &self.around[here] {
                    let next = self.other(l, here);
                    if self.part[next] == 0
                        && values.of(self.places[next]) >= 0
                        && self.links[l].open.is_none_or(|o| values.of(o) >= 0)
                    {
                        self.part[next] = parts;
                        stack.push(next);
                        if parts > 1 {
                            inside.push(next);
                        }
                    }
                }
            }
            if parts > 1 {
                // A closed part around a place in use, without a root: what would open it.
                let mut ways: Vec<i32> = vec![];
                for &here in &inside {
                    for &l in &self.around[here] {
                        let next = self.other(l, here);
                        if self.part[next] != parts {
                            ways.push(match self.links[l].open {
                                Some(o) if values.of(o) < 0 => o,
                                _ => self.places[next],
                            });
                        }
                    }
                }
                ways.extend(
                    self.roots
                        .iter()
                        .filter(|(r, _)| self.part[*r] == parts)
                        .map(|&(_, l)| l),
                );
                ways.sort_unstable();
                ways.dedup();
                // One place in use is enough to say it: the first.
                ways.push(-self.places[start]);
                ways.extend(self.guard.map(|g| -g));
                steps += ways.len() as u64;
                broken.push(ways);
            }
            // The next place in use that nothing has reached.
            while start < n && (self.part[start] != 0 || values.of(self.places[start]) <= 0) {
                start += 1;
            }
            if start == n {
                break;
            }
            parts += 1;
            self.part[start] = parts;
            inside.clear();
            inside.push(start);
            stack.push(start);
        }
        values.spend(steps);
    }

    /// Dig towards the nearest place in use that is still apart, by the cheapest way from
    /// what already hangs together with the roots.
    fn suggest(&mut self, values: &Values) -> Vec<i32> {
        if self.guard.is_some_and(|g| values.of(g) <= 0) {
            return vec![];
        }
        let used = |l: i32| values.of(l) > 0;
        self.part.fill(0);
        let mut steps = self.places.len() as u64 / 4 + 1;
        // First what is held together for sure, then outwards through what may still be.
        let mut sure: Vec<usize> = vec![];
        for &(r, l) in &self.roots {
            if used(l) && self.part[r] == 0 {
                self.part[r] = SURE;
                sure.push(r);
            }
        }
        let mut at = 0;
        while at < sure.len() {
            let here = sure[at];
            at += 1;
            steps += self.around[here].len() as u64;
            for &l in &self.around[here] {
                let next = self.other(l, here);
                if self.part[next] == 0
                    && used(self.places[next])
                    && self.links[l].open.is_none_or(used)
                {
                    self.part[next] = SURE;
                    sure.push(next);
                }
            }
        }
        self.short = sure.len() < self.aim;
        if sure.is_empty() && self.aim > 0 {
            // Nowhere to start from yet. With a root per place, the first place in use is the
            // one: no further than that, and not always at the very beginning.
            let may = |r: &&(usize, i32)| values.of(r.1) == 0 && values.of(self.places[r.0]) >= 0;
            let first = self.places.iter().position(|&p| used(p));
            let near = first.unwrap_or(self.places.len() / 8);
            let open: Vec<(usize, i32)> = self.roots.iter().filter(may).copied().collect();
            let some = open.iter().take_while(|r| r.0 <= near).count().max(1);
            values.spend(steps + self.roots.len() as u64);
            if open.is_empty() {
                return vec![];
            }
            let (place, root) = open[self.draw(some.min(open.len()) as u64) as usize];
            return vec![root, self.places[place]];
        }
        let mut frontier: BinaryHeap<Reverse<(u32, usize, usize)>> = BinaryHeap::new();
        for &here in &sure {
            self.outwards(values, &mut frontier, 0, here);
        }
        while let Some(Reverse((cost, here, l))) = frontier.pop() {
            steps += 4;
            if self.part[here] != 0 {
                continue;
            }
            self.part[here] = 1;
            self.from[here] = l;
            if !used(self.places[here]) {
                self.outwards(values, &mut frontier, cost, here);
                continue;
            }
            // Back to where the way left what was sure.
            let mut way = vec![];
            let mut here = here;
            while self.part[here] != SURE {
                let l = self.from[here];
                way.extend(self.links[l].open);
                way.push(self.places[here]);
                here = self.other(l, here);
            }
            way.retain(|&l| values.of(l) == 0);
            way.reverse();
            values.spend(steps + way.len() as u64);
            return way;
        }
        // All in one piece. Grow by a few places, rather one that touches a single one in use:
        // it winds, where any other would fill in.
        let mut grown: Vec<i32> = vec![];
        if !self.short {
            values.spend(steps);
            return grown;
        }
        let mut edge: Vec<usize> = vec![];
        for &here in &sure {
            let next = self.around[here].iter().map(|&l| self.other(l, here));
            edge.extend(next.filter(|&p| self.grows_to(values, p)));
        }
        let wanted = (self.aim - sure.len()) / 16 + 1;
        let mut added = 0;
        for turn in 0.. {
            if added >= wanted || edge.is_empty() || turn >= 16 * wanted && added > 0 {
                break;
            }
            // Half of the time from the far end: tunnels that go somewhere, then rooms.
            let last = if self.draw(2) == 0 { 6 } else { edge.len() };
            let k = edge.len() - 1 - self.draw(last.min(edge.len()) as u64) as usize;
            let p = edge[k];
            if !self.grows_to(values, p) {
                edge.swap_remove(k);
                continue;
            }
            let touching = |&&l: &&usize| {
                self.part[self.other(l, p)] == SURE
                    && self.links[l].open.is_none_or(|o| values.of(o) >= 0)
            };
            let by: Vec<usize> = self.around[p].iter().filter(touching).copied().collect();
            steps += self.around[p].len() as u64;
            let Some(&way) = by.first() else {
                edge.swap_remove(k);
                continue;
            };
            // Better filled in than not at all.
            if by.len() > 1 && turn < 8 * wanted && self.draw(8) > 0 {
                continue;
            }
            edge.swap_remove(k);
            self.part[p] = SURE;
            added += 1;
            grown.extend(self.links[way].open.filter(|&o| values.of(o) == 0));
            grown.push(self.places[p]);
            let next = self.around[p].iter().map(|&l| self.other(l, p));
            edge.extend(next.filter(|&p| self.grows_to(values, p)));
        }
        values.spend(steps);
        grown
    }

    fn insists(&self) -> bool {
        self.short
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cdcl_open::{Budget, Options, Solver, Source, Witness, rup_refutes};

    const AMPLE: Budget = Budget {
        conflicts: 1_000_000,
        decisions: u64::MAX,
        propagations: u64::MAX,
        steps: 1_000_000_000,
    };

    struct Rng(u64);
    impl Rng {
        fn below(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % n
        }
    }

    /// Small maps against every assignment: the same answer, models in one piece, clauses the
    /// rule implies, refutations that replay from them.
    #[test]
    fn being_in_one_piece_matches_a_walk_and_its_proofs_replay() {
        let mut rng = Rng(909);
        let (mut models, mut refuted, mut cuts) = (0, 0, 0);
        for round in 0..1_200 {
            let n = 2 + rng.below(4) as usize;
            let mut vars = n as i32;
            let places: Vec<i32> = (1..=n as i32).collect();
            let mut links = vec![];
            for a in 0..n {
                for b in a + 1..n {
                    if rng.below(2) == 0 {
                        let open = (rng.below(2) == 0 && vars < 11).then(|| {
                            vars += 1;
                            if rng.below(4) == 0 { -vars } else { vars }
                        });
                        links.push(Link { ends: (a, b), open });
                    }
                }
            }
            let mut cnf: Vec<Vec<i32>> = vec![];
            let mut roots = vec![];
            for (r, &place) in places.iter().enumerate().take(1 + rng.below(2) as usize) {
                vars += 1;
                roots.push((r, vars));
                cnf.push(vec![-vars, place]);
            }
            for _ in 0..rng.below(7) {
                let l = |rng: &mut Rng| {
                    let v = 1 + rng.below(vars as u64) as i32;
                    if rng.below(2) == 0 { v } else { -v }
                };
                cnf.push((0..1 + rng.below(2)).map(|_| l(&mut rng)).collect());
            }
            let mut rule = Reach::new(places, links, roots);
            let mut s = Solver::new(Options {
                seed: round,
                proof_literals: (round % 2) * 100_000,
                ..Default::default()
            });
            s.reserve(vars as usize).unwrap();
            for c in &cnf {
                s.add_clause(c).unwrap();
            }
            let on = |bits: u32| move |l: i32| (bits >> (l.abs() - 1) & 1 == 1) == (l > 0);
            let truth = (0..1u32 << vars)
                .any(|b| cnf.iter().all(|c| c.iter().any(|&l| on(b)(l))) && rule.holds(on(b)));
            match s.solve_with(&mut [&mut rule], &[], AMPLE).unwrap().witness {
                Witness::Model(m) => {
                    let bits = m.iter().rev().fold(0, |b, &x| b << 1 | u32::from(x));
                    assert!(rule.holds(on(bits)));
                    assert!(cnf.iter().all(|c| c.iter().any(|&l| on(bits)(l))));
                    models += 1;
                }
                Witness::Refuted { lemmas, .. } => {
                    assert!(!truth, "{rule:?} {cnf:?}");
                    refuted += 1;
                    let Some(lemmas) = lemmas else { continue };
                    let mut all = cnf.clone();
                    for (source, clause) in s.axioms() {
                        assert_eq!(*source, Source::Rule(0));
                        assert!(rule.implies(clause), "{rule:?} {clause:?}");
                        cuts += 1;
                        all.push(clause.clone());
                    }
                    let replay = rup_refutes(vars as usize, &all, &[], &lemmas, u64::MAX);
                    assert_eq!(replay, Some(true), "{rule:?} {cnf:?}");
                }
                Witness::Unknown => panic!("an ample budget"),
            }
        }
        assert!(
            models > 200 && refuted > 200 && cuts > 100,
            "{models} {refuted} {cuts}"
        );
    }

    /// A cave: a third of a 24 by 24 map, dug in one piece from the entrance to the far end.
    #[test]
    fn a_cave_is_dug_in_one_piece() {
        let side = 24;
        let places: Vec<i32> = (1..=side * side).collect();
        let mut links = vec![];
        for y in 0..side as usize {
            for x in 0..side as usize {
                let here = y * side as usize + x;
                if x + 1 < side as usize {
                    links.push((here, here + 1));
                }
                if y + 1 < side as usize {
                    links.push((here, here + side as usize));
                }
            }
        }
        let links = links.into_iter().map(|ends| Link { ends, open: None });
        let mut rule = Reach::new(places.clone(), links.collect(), vec![(0, 1)]);
        for seed in 1..=4 {
            let mut s = Solver::new(Options {
                seed,
                ..Default::default()
            });
            s.reserve(places.len()).unwrap();
            s.add_clause(&[1]).unwrap();
            s.add_clause(&[side * side]).unwrap();
            s.add_exactly(&places, places.len() / 3).unwrap();
            let a = s.solve_with(&mut [&mut rule], &[], AMPLE).unwrap();
            let Witness::Model(m) = a.witness else {
                panic!("such caves exist")
            };
            assert!(rule.holds(|l| m[l.unsigned_abs() as usize - 1] == (l > 0)));
            println!("seed {seed}: {:?}", a.metrics);
        }
    }
}
