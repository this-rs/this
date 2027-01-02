//! One solver, asked again at every scale.
//!
//! A thing made of parts, themselves made of parts, is not one problem: written whole it is
//! too large to solve, and cut in levels by hand it is a program per level. Here it is one
//! question, [`Question`] — what may be there, what each is worth, what cannot stand
//! together, what rests on what — asked of a part, answered by [`cdcl_open`](crate::cdcl_open),
//! and asked again of what that answer leaves open.
//!
//! [`descend`] knows nothing of the thing. The host says it through [`Scales`]:
//! - [`Scales::question`] : what is there to choose in this part, given all that is settled;
//! - [`Scales::settle`] : take the choice in, and name the parts below, each with how much is
//!   *left* in it. Below `enough`, nobody goes: detail is only paid for where something is left;
//! - [`Scales::unsettle`] : take it back.
//!
//! What goes down can come back up. A part that nothing can fill sends its refusal to the part
//! above, as the choices it hung from ([`Below::because`]); that one is asked again, those
//! choices no longer allowed together. A refusal at the top is the only one the caller sees.
//!
//! What is reported is checked: every answer against its question as it was asked, not as it was
//! written in clauses; `proved` only when a refutation of anything better replays. Where the work
//! allowed runs out first, the answer stands with [`Chosen::most`], which nothing can pass.
//! Same thing, same seed, same descent. A descent that refuses leaves the thing as it found it.
//!
//! [`DescentTool`] is the harness tool `descend_scales`, for a host whose parts answer to names
//! ([`Named`]); the feature `harness` brings it.

use crate::cdcl_open::{
    Budget, Error, Options, Solver, Source, Term, Witness, rup_replay, sum_implies,
};
use std::collections::BTreeMap;

#[cfg(feature = "composition")]
pub mod composition;
#[cfg(feature = "composition")]
pub mod instrument;
#[cfg(feature = "composition")]
pub mod research;
#[cfg(feature = "harness")]
mod tool;
#[cfg(feature = "harness")]
pub use tool::{DescentTool, Named, TOOL};

/// What one part is asked: things that may be there, by rank.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Question {
    /// What each is worth when it is there: nothing or more. The answer is worth the most.
    pub worth: Vec<i64>,
    /// Two that cannot both be there.
    pub apart: Vec<[u32; 2]>,
    /// One that is only there if one of these is: a branch, and what may bear it.
    pub needs: Vec<(u32, Vec<u32>)>,
    /// One of these is there, at least.
    pub one_of: Vec<Vec<u32>>,
}

/// An answer to a [`Question`], checked against it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chosen {
    /// The ranks of what is there, in order.
    pub taken: Vec<u32>,
    pub worth: i64,
    /// Nothing is worth more than this.
    pub most: i64,
    /// Nothing is worth more than `worth`: a refutation of it was replayed, or it reaches `most`
    /// by adding up.
    pub proved: bool,
    pub steps: u64,
}

/// Why a question has no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A rank that is not there, a worth below nothing or beyond adding up.
    Invalid,
    /// Nothing answers it: the refutation was replayed.
    Impossible,
    /// The work allowed ran out before an answer.
    Unknown,
    /// Every choice at the top was refused by something below it. It holds for the parts as they were
    /// asked, one after the other: another order could have found a way if they hang on one another.
    Exhausted,
}

/// A part below another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Below<P> {
    pub part: P,
    /// How much is left to do in it, in the measure of `enough`.
    pub left: i64,
    /// The ranks taken above without which this part would not be as it is. If nothing fills
    /// it, these are what is not allowed together any more. One that was not taken is refused.
    pub because: Vec<u32>,
}

/// A thing that is chosen scale after scale.
pub trait Scales {
    type Part: Clone;
    fn question(&mut self, part: &Self::Part) -> Question;
    fn settle(&mut self, part: &Self::Part, taken: &[u32]) -> Vec<Below<Self::Part>>;
    /// Take back what `settle` did for this part. Always the last one settled: whatever
    /// `settle` changed is as it left it.
    fn unsettle(&mut self, part: &Self::Part, taken: &[u32]);
}

/// What a descent may spend.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub seed: u64,
    /// For one question.
    pub each: Budget,
    /// Hard limit on search steps across questions, retries and proof searches.
    /// Construction, the greedy pass and replay checks (separately bounded by
    /// CHECKS) are not search steps.
    pub steps: u64,
    /// How many parts may be settled, those settled again counted again.
    pub parts: usize,
    /// How little is left when a part is let be.
    pub enough: i64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            seed: 0,
            each: Budget {
                conflicts: 2_000,
                decisions: 100_000,
                propagations: 1_000_000,
                steps: 4_000_000,
            },
            steps: 4_000_000_000,
            parts: 1 << 20,
            enough: 1,
        }
    }
}

/// What a descent did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Descended {
    /// By scale, from the top.
    pub scales: Vec<Scale>,
    /// How many times a refusal came back up.
    pub returned: usize,
    pub steps: u64,
}

/// What stands at one scale at the end of a descent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scale {
    pub parts: usize,
    /// Those of them whose answer is proved the best.
    pub proved: usize,
    pub taken: usize,
    pub worth: i64,
    pub most: i64,
    /// Parts let be because little was left in them, and those that the limits left out: how
    /// many, and how much is left in all.
    pub let_be: usize,
    pub let_be_left: i64,
    pub cut: usize,
    pub cut_left: i64,
}

/// Lemmas are replayed within this many checks.
const CHECKS: u64 = 4_000_000;
/// Literals a proof may hold.
const PROOF: u64 = 400_000;
/// The worths of one question, together.
const WHOLE: i64 = i64::MAX / 8;

impl Question {
    fn sound(&self) -> bool {
        let n = self.worth.len();
        let there = |r: &u32| (*r as usize) < n;
        n < (i32::MAX / 2) as usize
            && self
                .worth
                .iter()
                .try_fold(0i64, |s, w| (*w >= 0).then(|| s.checked_add(*w))?)
                .is_some_and(|s| s < WHOLE)
            && self.apart.iter().flatten().all(there)
            && self.apart.iter().all(|[a, b]| a != b)
            && self
                .needs
                .iter()
                .all(|(a, of)| there(a) && of.iter().all(there))
            && self.one_of.iter().flatten().all(there)
    }

    /// Whether this is an answer, as the question was asked.
    pub fn allows(&self, taken: &[u32]) -> bool {
        let mut on = vec![false; self.worth.len()];
        for t in taken {
            match on.get_mut(*t as usize) {
                Some(x) if !*x => *x = true,
                _ => return false,
            }
        }
        let is = |r: &u32| on[*r as usize];
        !self.apart.iter().any(|[a, b]| is(a) && is(b))
            && self.needs.iter().all(|(a, of)| !is(a) || of.iter().any(is))
            && self.one_of.iter().all(|of| of.iter().any(is))
    }

    fn clauses(&self, never: &[Vec<u32>]) -> Vec<Vec<i32>> {
        let lit = |r: &u32| *r as i32 + 1;
        let mut c: Vec<Vec<i32>> = self
            .apart
            .iter()
            .map(|[a, b]| vec![-lit(a), -lit(b)])
            .collect();
        c.extend(self.needs.iter().map(|(a, of)| {
            std::iter::once(-lit(a))
                .chain(of.iter().map(lit))
                .collect::<Vec<_>>()
        }));
        c.extend(self.one_of.iter().map(|of| of.iter().map(lit).collect()));
        c.extend(
            never
                .iter()
                .map(|all| all.iter().map(|r| -lit(r)).collect()),
        );
        c
    }

    /// The best answer that can be found with this much work.
    pub fn choose(&self, seed: u64, budget: Budget) -> Result<Chosen, Refusal> {
        self.choose_but(&[], seed, budget)
    }

    /// The same, none of `never` being there whole.
    pub fn choose_but(
        &self,
        never: &[Vec<u32>],
        seed: u64,
        budget: Budget,
    ) -> Result<Chosen, Refusal> {
        self.searched(never, seed, budget).0
    }

    /// [`Question::choose_but`], and what the search cost. A question that nothing answers is
    /// paid for like any other: only its answer would have said so ([`Chosen::steps`]), and it
    /// has none. [`descend`] charges it to what a whole descent may spend.
    fn searched(
        &self,
        never: &[Vec<u32>],
        seed: u64,
        budget: Budget,
    ) -> (Result<Chosen, Refusal>, u64) {
        let mut checks = CHECKS;
        self.searched_with_checks(never, seed, budget, &mut checks, None, &mut 0)
    }

    /// The same question with a shared allowance for certificate replays.
    fn searched_with_checks(
        &self,
        never: &[Vec<u32>],
        seed: u64,
        budget: Budget,
        checks: &mut u64,
        proposal: Option<Vec<u32>>,
        decisions: &mut u64,
    ) -> (Result<Chosen, Refusal>, u64) {
        let n = self.worth.len();
        if !self.sound() || never.iter().flatten().any(|r| *r as usize >= n) {
            return (Err(Refusal::Invalid), 0);
        }
        let allowed = |t: &[u32]| {
            self.allows(t)
                && !never
                    .iter()
                    .any(|all| all.iter().all(|r| t.binary_search(r).is_ok()))
        };
        // (Asked for one of none: nothing to search.)
        if self.one_of.iter().chain(never).any(Vec::is_empty) {
            return (Err(Refusal::Impossible), 0);
        }
        let near = Near::of(self);
        let most = near.most(self);
        let (groups, sum_of, vars) = near.weighed(self);
        let mut clauses = self.clauses(never);
        clauses.extend(groups);
        let mut steps = 0;
        let mut best: Option<(i64, Vec<u32>)> = None;
        let keep = |t: Vec<u32>, best: &mut Option<(i64, Vec<u32>)>| {
            let w = t.iter().map(|r| self.worth[*r as usize]).sum::<i64>();
            if allowed(&t) && best.as_ref().is_none_or(|(b, _)| w > *b) {
                *best = Some((w, t));
            }
        };
        // What a hand would do: the one worth the most, then the next that still fits.
        keep(near.filled(self, never, &[]), &mut best);
        // An optional composition proposal competes with the ordinary start.
        // Validate it like any other witness. It never restricts the theory.
        if let Some(t) = proposal {
            if t.is_sorted() && t.iter().all(|&r| (r as usize) < n) {
                keep(t, &mut best);
            }
        }

        let failed = |_: Error| Refusal::Invalid;
        let build = |log: u64, above: Option<i64>| -> Result<(Solver, Option<usize>), Error> {
            let mut s = Solver::new(Options {
                seed,
                proof_literals: log,
                ..Options::default()
            });
            s.reserve(vars)?;
            for c in &clauses {
                s.add_clause(c)?;
            }
            let sum = match above {
                Some(b) => Some(s.add_linear(&sum_of, -(b + 1), None)?),
                None => None,
            };
            Ok((s, sum))
        };
        // Then better, and better again, until nothing is.
        let mut open = false;
        if best.as_ref().is_none_or(|(b, _)| *b < most) {
            let (s, mut sum) = match build(0, best.as_ref().map(|b| b.0)) {
                Ok(built) => built,
                Err(e) => return (Err(failed(e)), steps),
            };
            let mut slot = Some(s);
            while let Some(s) = &mut slot {
                let kept = best.as_ref().map_or(&[][..], |b| b.1.as_slice());
                for r in 0..n {
                    let v = r as i32 + 1;
                    let there = kept.binary_search(&(r as u32)).is_ok();
                    if let Err(e) = s.prefer(if there { v } else { -v }) {
                        return (Err(failed(e)), steps);
                    }
                }
                let left = less(budget, steps);
                let a = match Solver::solve_for_descent(&mut slot, left) {
                    Ok(a) => a,
                    Err(e) => return (Err(failed(e)), steps),
                };
                steps += a.metrics.steps;
                *decisions += a.metrics.decisions;
                match a.witness {
                    Witness::Model(m) => {
                        let Some(s) = &mut slot else {
                            return (Err(Refusal::Invalid), steps);
                        };
                        let t: Vec<u32> = (0..n as u32).filter(|r| m[*r as usize]).collect();
                        let was = best.as_ref().map(|b| b.0);
                        keep(near.filled(self, never, &t), &mut best);
                        keep(t, &mut best);
                        let now = best.as_ref().map(|b| b.0);
                        if now == was {
                            // (A model that does not answer the question: never reported.)
                            return (Err(Refusal::Invalid), steps);
                        }
                        let b = now.unwrap_or(0);
                        if b >= most {
                            break;
                        }
                        match sum {
                            Some(k) => {
                                s.tighten(k, -(b + 1));
                            }
                            None => match s.add_linear(&sum_of, -(b + 1), None) {
                                Ok(k) => sum = Some(k),
                                Err(e) => return (Err(failed(e)), steps),
                            },
                        }
                    }
                    Witness::Refuted { .. } => break,
                    Witness::Unknown => {
                        open = true;
                        break;
                    }
                }
            }
        }
        // Said again with its proof written down, and replayed.
        let mut proved = best.as_ref().is_some_and(|(b, _)| *b >= most);
        if !proved && !open {
            let above = best.as_ref().map(|b| b.0);
            let (s, _) = match build(PROOF, above) {
                Ok(built) => built,
                Err(e) => return (Err(failed(e)), steps),
            };
            let mut solver = Some(s);
            let a = match Solver::solve_for_descent(&mut solver, less(budget, steps)) {
                Ok(a) => a,
                Err(e) => return (Err(failed(e)), steps),
            };
            steps += a.metrics.steps;
            *decisions += a.metrics.decisions;
            if let Witness::Refuted {
                core,
                lemmas: Some(lemmas),
            } = a.witness
            {
                let Some(s) = solver else {
                    return (Err(Refusal::Invalid), steps);
                };
                let mut given = clauses;
                let mut own = core.is_empty();
                for (source, c) in s.axioms() {
                    own &= matches!((source, above), (Source::Sum(0), Some(b)) if sum_implies(&sum_of, -(b + 1), None, c));
                    given.push(c.clone());
                }
                proved = own && rup_replay(vars, &given, &core, &lemmas, checks) == Some(true);
            }
        }
        let found = match best {
            Some((worth, taken)) => Ok(Chosen {
                taken,
                worth,
                most: if proved { worth } else { most },
                proved,
                steps,
            }),
            None if proved => Err(Refusal::Impossible),
            None => Err(Refusal::Unknown),
        };
        (found, steps)
    }
}

/// What is left of a budget once so many steps are spent.
fn less(b: Budget, spent: u64) -> Budget {
    Budget {
        steps: b.steps.saturating_sub(spent),
        ..b
    }
}

/// Who cannot stand beside whom.
struct Near {
    apart: Vec<Vec<u32>>,
    /// By worth, the most first.
    order: Vec<u32>,
    /// All of them, in groups where none stands beside another: of each, one at most is there.
    /// In a group too, the most first.
    groups: Vec<Vec<u32>>,
}

impl Near {
    fn of(q: &Question) -> Self {
        let mut apart = vec![Vec::new(); q.worth.len()];
        for [a, b] in &q.apart {
            apart[*a as usize].push(*b);
            apart[*b as usize].push(*a);
        }
        for v in &mut apart {
            v.sort_unstable();
            v.dedup();
        }
        let mut order: Vec<u32> = (0..q.worth.len() as u32).collect();
        order.sort_by_key(|r| (std::cmp::Reverse(q.worth[*r as usize]), *r));
        let mut groups: Vec<Vec<u32>> = Vec::new();
        for r in &order {
            let apart = &apart[*r as usize];
            match groups
                .iter_mut()
                .find(|g| g.iter().all(|o| apart.binary_search(o).is_ok()))
            {
                Some(g) => g.push(*r),
                None => groups.push(vec![*r]),
            }
        }
        Self {
            apart,
            order,
            groups,
        }
    }

    /// These, and all that still fits, the most first.
    fn filled(&self, q: &Question, never: &[Vec<u32>], start: &[u32]) -> Vec<u32> {
        let mut on = vec![false; q.worth.len()];
        for &r in start {
            on[r as usize] = true;
        }
        let mut bearers: BTreeMap<u32, Vec<&Vec<u32>>> = BTreeMap::new();
        for (a, of) in &q.needs {
            bearers.entry(*a).or_default().push(of);
        }
        // (Once more while one that was waiting for its bearer comes in.)
        loop {
            let mut more = false;
            for r in &self.order {
                let k = *r as usize;
                if on[k]
                    || self.apart[k].iter().any(|o| on[*o as usize])
                    || bearers
                        .get(r)
                        .is_some_and(|all| all.iter().any(|of| !of.iter().any(|b| on[*b as usize])))
                    || never
                        .iter()
                        .any(|all| all.contains(r) && all.iter().all(|o| o == r || on[*o as usize]))
                {
                    continue;
                }
                on[k] = true;
                more = true;
            }
            if !more || q.needs.is_empty() {
                break;
            }
        }
        (0..on.len() as u32).filter(|r| on[*r as usize]).collect()
    }

    /// What nothing can pass: the first of each group, and no more.
    fn most(&self, q: &Question) -> i64 {
        self.groups.iter().map(|g| q.worth[g[0] as usize]).sum()
    }

    /// The worth of an answer, added up so that a search sees what it cannot reach any more.
    ///
    /// Thing by thing, two that cannot stand together still count as if they could, until one is
    /// taken: the search goes far down before it finds that a branch is lost. Group by group, it
    /// is seen at once. For a group worth `w1 >= w2 >= ...`, a variable `y_j` says that one of its
    /// first `j` is there, and weighs `w_j - w_(j+1)`: with the first gone, the group is worth
    /// `w2` at the most. The clauses only say `y_j` needs one of them, which is all a bound from
    /// above asks: any answer gives the `y` that make the sum its worth, and no `y` makes it more.
    ///
    /// Returns the clauses, the terms (against the worth: at most so much below nothing), and how
    /// many variables there are in all.
    fn weighed(&self, q: &Question) -> (Vec<Vec<i32>>, Vec<(i64, Term)>, usize) {
        let (mut clauses, mut terms, mut vars) = (Vec::new(), Vec::new(), q.worth.len());
        for g in &self.groups {
            let worth = |j: usize| g.get(j).map_or(0, |r| q.worth[*r as usize]);
            for j in 0..g.len() {
                let step = worth(j) - worth(j + 1);
                if step == 0 {
                    continue;
                }
                if j == 0 {
                    terms.push((-step, Term::Literal(g[0] as i32 + 1)));
                    continue;
                }
                vars += 1;
                let y = vars as i32;
                clauses.push(
                    std::iter::once(-y)
                        .chain(g[..=j].iter().map(|r| *r as i32 + 1))
                        .collect(),
                );
                terms.push((-step, Term::Literal(y)));
            }
        }
        (clauses, terms, vars)
    }
}

/// A part that waits.
struct Waits<P> {
    part: P,
    because: Vec<u32>,
    above: Option<usize>,
    never: Vec<Vec<u32>>,
}
/// A part that is settled.
struct Settled<P> {
    at: Key,
    waited: Waits<P>,
    chosen: Chosen,
}
/// From the top down; at one scale, where the most is left first; then as they came.
type Key = (usize, std::cmp::Reverse<i64>, u64);

/// What a descent settled, taken back the way it came: the last one first.
fn taken_back<T: Scales>(thing: &mut T, done: &mut Vec<Settled<T::Part>>) {
    while let Some(s) = done.pop() {
        thing.unsettle(&s.waited.part, &s.chosen.taken);
    }
}

/// Settles `tops`, then what each leaves below it, down to where little is left. An answer
/// means that every part that was settled obeys its question; a refusal means the thing is as
/// it was found, everything settled having been taken back.
pub fn descend<T: Scales>(
    thing: &mut T,
    tops: Vec<Below<T::Part>>,
    limits: Limits,
) -> Result<Descended, Refusal> {
    let mut out = Descended::default();
    let mut wait: BTreeMap<Key, Waits<T::Part>> = BTreeMap::new();
    let mut done: Vec<Settled<T::Part>> = Vec::new();
    let mut let_be: Vec<(usize, Option<usize>, i64)> = Vec::new();
    let mut came = 0u64;
    let mut parts = 0;
    let mut enter = |wait: &mut BTreeMap<Key, Waits<T::Part>>,
                     let_be: &mut Vec<(usize, Option<usize>, i64)>,
                     scale: usize,
                     above: Option<usize>,
                     b: Below<T::Part>| {
        if b.left < limits.enough {
            let_be.push((scale, above, b.left));
            return;
        }
        came += 1;
        wait.insert(
            (scale, std::cmp::Reverse(b.left), came),
            Waits {
                part: b.part,
                because: b.because,
                above,
                never: Vec::new(),
            },
        );
    };
    for b in tops {
        enter(&mut wait, &mut let_be, 0, None, b);
    }
    while let Some((at, w)) = wait.pop_first() {
        if parts >= limits.parts || out.steps >= limits.steps {
            wait.insert(at, w);
            break;
        }
        parts += 1;
        let q = thing.question(&w.part);
        // (Each part has its own chance, whatever was asked before it.)
        let seed = limits
            .seed
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .wrapping_add(at.2);
        // No question is given more than what is left of the whole: what it cost is spent whether
        // or not there was an answer.
        let each = Budget {
            steps: limits.each.steps.min(limits.steps - out.steps),
            ..limits.each
        };
        let (found, spent) = q.searched(&w.never, seed, each);
        debug_assert!(spent <= each.steps);
        out.steps += spent;
        match found {
            Ok(chosen) => {
                let below = thing.settle(&w.part, &chosen.taken);
                let own = done.len();
                done.push(Settled {
                    at,
                    waited: w,
                    chosen,
                });
                for b in below {
                    enter(&mut wait, &mut let_be, at.0 + 1, Some(own), b);
                }
            }
            Err(Refusal::Impossible) => {
                // Up to the choice this part hangs from, taking back all that came after it.
                let Some(above) = w.above else {
                    let why = if done.is_empty() && w.never.is_empty() {
                        Refusal::Impossible
                    } else {
                        Refusal::Exhausted
                    };
                    taken_back(thing, &mut done);
                    return Err(why);
                };
                // (What it hangs from was taken there. If not, forbidding it would change nothing,
                // and the same choice would be made and refused for ever.)
                let taken = &done[above].chosen.taken;
                if !w.because.iter().all(|r| taken.binary_search(r).is_ok()) {
                    taken_back(thing, &mut done);
                    return Err(Refusal::Invalid);
                }
                out.returned += 1;
                wait.retain(|_, x| x.above.is_none_or(|a| a < above));
                let_be.retain(|x| x.1.is_none_or(|a| a < above));
                while done.len() > above {
                    let Some(mut s) = done.pop() else { break };
                    thing.unsettle(&s.waited.part, &s.chosen.taken);
                    if done.len() == above {
                        s.waited.never.push(w.because.clone());
                        wait.insert(s.at, s.waited);
                    } else if s.waited.above.is_none_or(|a| a < above) {
                        wait.insert(s.at, s.waited);
                    }
                }
            }
            Err(e) => {
                taken_back(thing, &mut done);
                return Err(e);
            }
        }
    }
    let deepest = done
        .iter()
        .map(|s| s.at.0)
        .chain(wait.keys().map(|k| k.0))
        .chain(let_be.iter().map(|l| l.0))
        .max();
    out.scales = vec![Scale::default(); deepest.map_or(0, |d| d + 1)];
    for s in &done {
        let k = &mut out.scales[s.at.0];
        k.parts += 1;
        k.proved += usize::from(s.chosen.proved);
        k.taken += s.chosen.taken.len();
        k.worth = k.worth.saturating_add(s.chosen.worth);
        k.most = k.most.saturating_add(s.chosen.most);
    }
    for (scale, _, left) in let_be {
        let k = &mut out.scales[scale];
        k.let_be += 1;
        k.let_be_left = k.let_be_left.saturating_add(left);
    }
    for (scale, left, _) in wait.keys() {
        let k = &mut out.scales[*scale];
        k.cut += 1;
        k.cut_left = k.cut_left.saturating_add(left.0);
    }
    Ok(out)
}
