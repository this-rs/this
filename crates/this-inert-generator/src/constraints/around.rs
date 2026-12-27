//! Improving on a solution by parts.
use super::*;

/// Something the solution gives a value to.
#[derive(Clone, Copy)]
pub(super) enum Unit {
    Fact(usize),
    Choice(usize),
    Number(usize),
}

/// Improving on a solution by parts: most of it is kept as it is, and what is left free — a
/// few things that the constraints tie together — is searched for something better. Each part
/// is quick to search, and many small gains add up to what a search of the whole misses.
pub(super) struct Around {
    pub(super) units: Vec<Unit>,
    /// Which units a constraint or a link of a map ties to each.
    pub(super) tied: Vec<Vec<u32>>,
    pub(super) state: u64,
}

impl Around {
    pub(super) fn new(engine: &Engine) -> Self {
        let p = engine.problem;
        let units: Vec<Unit> = (0..p.facts.len())
            .map(Unit::Fact)
            .chain((0..p.choices.len()).map(Unit::Choice))
            .chain((0..p.numbers.len()).map(Unit::Number))
            .collect();
        let of = |l: &Lit| match l.atom {
            Atom::Fact(i) => Some(i),
            Atom::Pick(c, _) => Some(p.facts.len() + c),
            Atom::AtLeast(n, _) | Atom::Equal(n, _) => Some(p.facts.len() + p.choices.len() + n),
            Atom::Always => None,
        };
        let number = |n: usize| p.facts.len() + p.choices.len() + n;
        let mut tied: Vec<BTreeSet<u32>> = vec![BTreeSet::new(); units.len()];
        let mut tie = |group: Vec<usize>| {
            // Each to the next few: a large constraint does not tie everything to everything.
            for (i, &a) in group.iter().enumerate() {
                for &b in group[i + 1..].iter().take(TIED) {
                    if a != b {
                        tied[a].insert(b as u32);
                        tied[b].insert(a as u32);
                    }
                }
            }
        };
        for c in &p.constraints {
            match &c.kind {
                Kind::Any(of_) | Kind::All(of_) | Kind::Parity { of: of_, .. } => {
                    tie(of_.iter().filter_map(of).collect())
                }
                Kind::If { when, then, .. } => {
                    tie(when.iter().chain(then).filter_map(of).collect())
                }
                Kind::Count { when, of: of_, .. } => {
                    tie(when.iter().chain(of_).filter_map(of).collect())
                }
                Kind::Sum { when, of: of_, .. } => {
                    let items = of_.iter().filter_map(|(_, item)| match item {
                        Item::Lit(l) => of(l),
                        Item::Number(n) => Some(number(*n)),
                    });
                    tie(when.iter().filter_map(of).chain(items).collect())
                }
                Kind::Connected { places, links, .. } => {
                    for (a, b, open) in links {
                        let ends = [of(&places[*a]), of(&places[*b])];
                        let open = open.as_ref().and_then(of);
                        tie(ends.into_iter().chain([open]).flatten().collect());
                    }
                }
                Kind::Apart { blocks, .. } => {
                    let of_block = |b: &Block| {
                        let measures = b.axes.iter().flat_map(|&(at, size)| [at, size]);
                        let numbers = measures.filter_map(|m| match m {
                            Measure::Number(n) => Some(number(n)),
                            Measure::Fixed(_) => None,
                        });
                        let present = b.present.as_ref().and_then(of);
                        numbers.chain(present).collect::<Vec<usize>>()
                    };
                    tie(blocks.iter().flat_map(of_block).collect());
                }
                Kind::AllDifferent(choices) | Kind::Allowed { choices, .. } => {
                    tie(choices.iter().map(|c| p.facts.len() + c).collect())
                }
            }
        }
        Self {
            units,
            tied: tied.into_iter().map(|t| t.into_iter().collect()).collect(),
            state: p.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
        }
    }

    pub(super) fn draw(&mut self, below: usize) -> usize {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        ((self.state >> 33) % below as u64) as usize
    }

    /// About `size` units to free: anywhere, or outwards from one along what ties them.
    pub(super) fn part(&mut self, size: usize) -> Vec<bool> {
        let n = self.units.len();
        let mut free = vec![false; n];
        let mut count = 0;
        let together = self.draw(3) > 0;
        let mut queue: Vec<usize> = vec![];
        while count < size.min(n) {
            let next = if together && !queue.is_empty() {
                let k = self.draw(queue.len());
                queue.swap_remove(k)
            } else {
                self.draw(n)
            };
            if std::mem::replace(&mut free[next], true) {
                continue;
            }
            count += 1;
            if together {
                queue.extend(
                    self.tied[next]
                        .iter()
                        .map(|&u| u as usize)
                        .filter(|&u| !free[u]),
                );
            }
        }
        free
    }

    pub(super) fn kept(&self, engine: &Engine, a: &Assignment, free: &[bool]) -> Vec<i32> {
        let mut out = vec![];
        for (unit, _) in self.units.iter().zip(free).filter(|(_, f)| !**f) {
            match *unit {
                Unit::Fact(i) => {
                    let v = engine.c.facts[i];
                    out.push(if a.facts[i] { v } else { -v });
                }
                Unit::Choice(c) => out.push(engine.c.picks[c][a.picks[c]]),
                Unit::Number(n) => {
                    let (number, v) = (&engine.c.numbers[n], a.numbers[n]);
                    out.extend(number.at_least(v));
                    out.extend(number.at_least(v + 1).map(|l| -l));
                }
            }
        }
        out
    }

    /// The best that comes of it, within half of the work left. Nothing when a solution
    /// fails its check.
    pub(super) fn improve(
        &mut self,
        engine: &mut Engine,
        mut best: Assignment,
        active: &[usize],
    ) -> Result<Option<Assignment>, cdcl_open::Error> {
        let floor = [engine.left.conflicts, engine.left.steps].map(|x| x / 2);
        let room = |e: &Engine| e.left.conflicts > floor[0] && e.left.steps > floor[1];
        if engine.branching != Branching::Activity {
            engine.branching = Branching::Activity;
            engine.load()?;
        }
        let n = self.units.len();
        let mut size = (n / 8).clamp(6.min(n), 40) as f64;
        let mut idle = 0;
        while room(engine) && idle < IDLE {
            let cost = engine.problem.cost(&best).unwrap_or(0);
            if engine.reached(cost).is_some() {
                break;
            }
            let g = engine.bound(cost - 1)?;
            let trial: Vec<usize> = active.iter().copied().chain([g]).collect();
            let free = self.part(size as usize);
            let kept = self.kept(engine, &best, &free);
            idle += 1;
            match engine.attempt(&trial, &kept, PART_SLICE)? {
                Found::Model(a) => match engine.checked(a) {
                    Some(a) => {
                        best = a;
                        idle = 0;
                    }
                    None => return Ok(None),
                },
                // Too small a part to find anything in, or too large to search.
                Found::Refuted(_) => size = (size * 1.05).min(n as f64),
                Found::Unknown => size = (size * 0.9).max(4.0),
            }
        }
        Ok(Some(best))
    }
}
