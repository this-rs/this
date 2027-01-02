//! After a local stall, pool discounts blocked by the same compensations.
//! One proposed replacement per part. Optional cooperation grows connected
//! unions while keeping the unmodified witness until validation finishes.
use super::{Choice, Fuel, Group, MAX_PARTS};

// The model already limits the number of parts. A support identifies a set
// of parts, not a combination of values: the replacement is fixed per part.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Support([u64; MAX_PARTS / 64]);

impl Support {
    fn insert(&mut self, i: usize) {
        self.0[i / 64] |= 1 << (i % 64);
    }

    fn has(&self, i: usize) -> bool {
        self.0[i / 64] & (1 << (i % 64)) != 0
    }

    fn contains_all(&self, other: &Self) -> bool {
        self.0.iter().zip(&other.0).all(|(a, b)| a & b == *b)
    }

    fn intersects(&self, other: &Self) -> bool {
        self.0.iter().zip(&other.0).any(|(a, b)| a & b != 0)
    }

    fn union(&self, other: &Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] | other.0[i]))
    }

    fn minus(&self, other: &Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] & !other.0[i]))
    }

    fn members(self) -> impl Iterator<Item = usize> {
        self.0.into_iter().enumerate().flat_map(|(i, mut bits)| {
            std::iter::from_fn(move || {
                if bits == 0 {
                    return None;
                }
                let bit = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                Some(64 * i + bit)
            })
        })
    }
}

pub(super) struct Offers {
    savings: i64,
    switches: Vec<(i64, usize)>,
    blocked: Vec<(Support, usize)>,
}

impl Group<'_> {
    // Outer None is an interruption. Return priced offers only if the
    // assignment on which they were computed is still current.
    pub(super) fn extend(
        &self,
        choice: &mut Choice,
        floor: i64,
        changed: bool,
        fuel: &mut Fuel,
    ) -> Option<Option<Offers>> {
        if choice.0 <= floor || fuel.exhausted || self.costs.len() < 3 {
            return Some(None);
        }
        // An exchange can unlock an earlier part. Recheck small moves
        // first. Never widen after a sweep that still made progress.
        if changed {
            let before = fuel.repairs;
            self.repair(choice, floor, fuel)?;
            if fuel.repairs != before || choice.0 <= floor {
                return Some(None);
            }
        }
        self.pool(choice, fuel)
    }

    fn offers(&self, picks: &[usize], fuel: &mut Fuel) -> Option<Offers> {
        // Positive = saving. Singleton domains cannot compensate a move.
        let mut switches = Vec::with_capacity(picks.len());
        let mut savings = 0;
        for (prices, &old) in self.costs.iter().zip(picks.iter()) {
            fuel.pay(prices.len())?;
            let next = (0..prices.len())
                .filter(|&j| j != old)
                .min_by_key(|&j| prices[j]);
            let switch = next.map_or((i64::MIN, old), |j| (prices[old] - prices[j], j));
            savings += switch.0.max(0);
            switches.push(switch);
        }

        // Every newly violated tuple needs another change in its support.
        // Reuse a selected compensation or choose the least expensive one.
        let mut offers = Vec::new();
        'offer: for (i, &(saving, j)) in switches.iter().enumerate() {
            if saving <= 0 {
                continue;
            }
            let mut required = Support::default();
            for &r in self.affected((i, j)) {
                let row = &self.rows[r];
                fuel.pay(row.len())?;
                let mut best = (i64::MIN, 0);
                for &(k, v) in row.iter() {
                    if k == i {
                        continue;
                    }
                    if picks[k] != v || required.has(k) {
                        best = (i64::MAX, 0);
                        break;
                    }
                    best = best.max((switches[k].0, k));
                }
                match best {
                    (i64::MAX, _) => continue,
                    (i64::MIN, _) => continue 'offer,
                    (_, k) => required.insert(k),
                }
            }
            offers.push((required, i));
        }
        Some(Offers {
            savings,
            switches,
            blocked: offers,
        })
    }

    fn pool(&self, (cost, picks): &mut Choice, fuel: &mut Fuel) -> Option<Option<Offers>> {
        let mut priced = self.offers(picks, fuel)?;
        let switches = &priced.switches;
        let offers = &mut priced.blocked;
        offers.sort_unstable();
        for group in offers.chunk_by(|a, b| a.0 == b.0) {
            let mut moves = group[0].0;
            for &(_, i) in group {
                moves.insert(i);
            }
            let mut width = 0;
            let mut gain = 0;
            for i in moves.members() {
                width += 1;
                gain += switches[i].0;
            }
            if width <= 2 || gain <= 0 {
                continue;
            }
            fuel.wide_trials += 1;
            // A common compensation may activate a different relation.
            // Check the union before changing even one part of the witness.
            if self.conflict(picks, switches, moves, fuel)? == Conflict::None {
                for i in moves.members() {
                    picks[i] = switches[i].1;
                }
                *cost -= gain;
                fuel.repairs += 1;
                fuel.widest = fuel.widest.max(width);

                // A smaller offer may now have all its compensations.
                // Reuse the priced alternatives once. A subset test is
                // only a filter: a new tuple may still block the saving.
                for &(required, i) in offers.iter() {
                    if moves.has(i) || !moves.contains_all(&required) {
                        continue;
                    }
                    let (saving, j) = switches[i];
                    if self.blocker(picks, (i, j), None, fuel)?.is_none() {
                        picks[i] = j;
                        *cost -= saving;
                        fuel.repairs += 1;
                    }
                }
                return Some(None);
            }
        }
        Some(Some(priced))
    }
}

// Complete violation of an original tuple, with or without an unchanged
// member. Only the former kind can be repaired by extending the move.
#[derive(PartialEq, Eq)]
enum Conflict {
    None,
    Fixed,
    Open,
}

impl Group<'_> {
    fn conflict(
        &self,
        picks: &[usize],
        switches: &[(i64, usize)],
        moves: Support,
        fuel: &mut Fuel,
    ) -> Option<Conflict> {
        for i in moves.members() {
            for &r in self.affected((i, switches[i].1)) {
                let row = &self.rows[r];
                fuel.pay(row.len())?;
                let mut fixed = true;
                if row.iter().all(|&(k, v)| {
                    if moves.has(k) {
                        switches[k].1 == v
                    } else {
                        fixed = false;
                        picks[k] == v
                    }
                }) {
                    return Some(if fixed {
                        Conflict::Fixed
                    } else {
                        Conflict::Open
                    });
                }
            }
        }
        Some(Conflict::None)
    }

    pub(super) fn coordinate(
        &self,
        choice: &mut Choice,
        floor: i64,
        priced: Option<Offers>,
        fuel: &mut Fuel,
    ) {
        if choice.0 <= floor || self.costs.len() < 3 || fuel.left == 0 {
            return;
        }
        let before = fuel.left;
        if let Some(offers) = priced.or_else(|| self.offers(&choice.1, fuel)) {
            let mut best = (0, Support::default());
            // Interruption may discard the frontier, never a checked union.
            self.combine(choice, floor, &offers, &mut best, fuel);
            if best.0 > 0 {
                for i in best.1.members() {
                    choice.1[i] = offers.switches[i].1;
                }
                choice.0 -= best.0;
                fuel.widest = fuel.widest.max(best.1.members().count());
                fuel.improvements += 1;
                fuel.repairs += 1;
            }
        }
        fuel.coordination_steps += before - fuel.left;
    }

    // A node is a union of priced transitions, not a solver state. Start
    // from each offer separately, including those with negative net gain.
    // Recombine through common parts. Bound the retained frontier by the
    // number of offers, with at most one round per additional offer.
    fn combine(
        &self,
        (cost, picks): &Choice,
        floor: i64,
        offers: &Offers,
        best: &mut (i64, Support),
        fuel: &mut Fuel,
    ) -> Option<()> {
        let switches = &offers.switches;
        let mut seeds = Vec::with_capacity(offers.blocked.len());
        for &(mut required, i) in &offers.blocked {
            fuel.pay(1)?;
            required.insert(i);
            seeds.push(required);
        }
        // A compensation can itself be a saving, including one that was
        // not available as a standalone offer. Count each possible saving.
        let mut frontier = vec![(0, offers.savings, Support::default())];
        for depth in 0..seeds.len() {
            let mut seen = std::collections::BTreeSet::new();
            let mut next = Vec::new();
            for (already, limit, parent) in frontier {
                for seed in &seeds {
                    fuel.pay(1)?;
                    if depth != 0 && !parent.intersects(seed) {
                        continue;
                    }
                    let moves = parent.union(seed);
                    if moves == parent || !seen.insert(moves) {
                        continue;
                    }
                    fuel.coalitions += 1;
                    let mut gain = already;
                    let mut ceiling = limit;
                    // Shared transitions were paid once by the parent.
                    for i in moves.minus(&parent).members() {
                        fuel.pay(1)?;
                        gain += switches[i].0;
                        ceiling += switches[i].0.min(0);
                    }
                    // Every extension pays at least these negative terms.
                    // This bound applies only to the fixed switch list.
                    if ceiling <= best.0 {
                        continue;
                    }
                    if gain > best.0 {
                        if moves.members().take(3).count() == 3 {
                            fuel.wide_trials += 1;
                        }
                        match self.conflict(picks, switches, moves, fuel)? {
                            Conflict::Fixed => continue,
                            Conflict::None => {
                                *best = (gain, moves);
                                if cost - gain <= floor {
                                    return Some(());
                                }
                            }
                            Conflict::Open => {}
                        }
                    }
                    if ceiling > best.0 {
                        next.push((gain, ceiling, moves));
                    }
                }
            }
            next.retain(|(_, ceiling, _)| *ceiling > best.0);
            next.sort_unstable_by(|a, b| b.cmp(a));
            frontier = Vec::with_capacity(seeds.len());
            // Optional early filtering must leave enough credit for at
            // least one further validation per retained prefix.
            let reserve = self.validation_limit * (next.len() + seeds.len()) as u64;
            let crowded = next.len() > seeds.len() && fuel.left >= reserve;
            for node @ (_, _, moves) in next {
                // A losing prefix may be the only route to a good union.
                // Before it displaces another one, reject a conflict
                // already fixed by transitions that cannot be undone.
                if crowded && self.conflict(picks, switches, moves, fuel)? == Conflict::Fixed {
                    continue;
                }
                frontier.push(node);
                if frontier.len() == seeds.len() {
                    break;
                }
            }
            if frontier.is_empty() {
                break;
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{borrow::Cow, cell::OnceCell};

    #[test]
    fn shared_compensations_can_release_a_smaller_offer() {
        // The last part only needs the first compensation. Before the
        // main exchange it cannot afford that change on its own.
        for guard in [false, true] {
            let mut rows = vec![
                Cow::Owned(vec![(0, 0), (2, 0)]),
                Cow::Owned(vec![(1, 0), (2, 0)]),
                Cow::Owned(vec![(0, 0), (3, 0)]),
                Cow::Owned(vec![(1, 0), (3, 0)]),
                Cow::Owned(vec![(0, 0), (4, 0)]),
            ];
            if guard {
                rows.push(Cow::Owned(vec![(0, 1), (1, 1), (4, 0)]));
            }
            let group = Group {
                costs: vec![&[0, 4], &[0, 3], &[0, 4], &[0, 4], &[0, 1]],
                rows,
                degree: vec![],
                validation_limit: 0,
                forced: false,
                safe_defaults: !guard,
                monotone: !guard,
                incident: OnceCell::new(),
            };
            let mut choice = (9, vec![0, 0, 1, 1, 1]);
            let mut fuel = Fuel::new(u64::MAX);
            group.repair(&mut choice, 0, &mut fuel).unwrap();
            assert_eq!(fuel.repairs, 0);
            group.extend(&mut choice, 0, false, &mut fuel).unwrap();
            assert_eq!(
                choice,
                (7 + i64::from(guard), vec![1, 1, 0, 0, usize::from(guard)])
            );
            assert_eq!((fuel.wide_trials, fuel.widest), (1, 4));
            assert_eq!(fuel.repairs, if guard { 1 } else { 2 });
        }
    }

    #[test]
    fn a_wide_exchange_is_atomic_across_mask_words() {
        // Start from a known local minimum so anticipation cannot mask
        // the behavior of the exchange itself. Each saving requires the
        // same two compensations, even across a word boundary.
        for n in [5, 65, MAX_PARTS] {
            let prices = [0, (n - 2) as i64];
            let discounted = [0, prices[1] - 1];
            let mut costs = vec![&[0, 2][..]; n];
            costs[0] = &prices;
            costs[n - 1] = &discounted;
            let mut rows = vec![];
            for i in 1..n - 1 {
                rows.push(Cow::Owned(vec![(0, 0), (i, 0)]));
                rows.push(Cow::Owned(vec![(i, 0), (n - 1, 0)]));
            }
            let mut picks = vec![1; n];
            picks[0] = 0;
            picks[n - 1] = 0;
            let original = (2 * prices[1], picks);
            for conflict in [false, true] {
                let mut rows = rows.clone();
                if conflict {
                    rows.push(Cow::Owned(vec![(0, 1), (1, 0), (n - 1, 1)]));
                }
                let group = Group {
                    costs: costs.clone(),
                    rows,
                    degree: vec![],
                    validation_limit: 0,
                    forced: false,
                    safe_defaults: !conflict,
                    monotone: !conflict,
                    incident: OnceCell::new(),
                };
                let mut choice = original.clone();
                let mut fuel = Fuel::new(u64::MAX);
                group.repair(&mut choice, 0, &mut fuel).unwrap();
                assert_eq!(choice, original);
                group.extend(&mut choice, 0, false, &mut fuel).unwrap();
                assert_eq!(fuel.wide_trials, 1);
                if conflict {
                    assert_eq!(choice, original);
                    assert_eq!(fuel.repairs, 0);
                } else {
                    assert_eq!(choice.0, original.0 - 1);
                    assert_eq!(fuel.widest, n);
                    assert!(choice.1.iter().zip(&original.1).all(|(a, b)| a != b));
                }
            }
        }
    }
    #[test]
    fn only_a_three_offer_union_pays_and_an_extra_tuple_can_veto_it() {
        // Each saving is four, the common expense is five and private
        // expenses are two each. Gains at widths one, two, three offers
        // are -3, -1, +1. A strictly improving prefix cannot get there.
        for veto in [false, true] {
            let mut rows = vec![];
            for i in 0..3 {
                rows.push(Cow::Owned(vec![(i, 0), (3, 0)]));
                rows.push(Cow::Owned(vec![(i, 0), (4 + i, 0)]));
            }
            if veto {
                rows.push(Cow::Owned(vec![(0, 0), (1, 0), (2, 0)]));
            }
            let group = Group {
                costs: vec![
                    &[0, 4],
                    &[0, 4],
                    &[0, 4],
                    &[0, 5],
                    &[0, 2],
                    &[0, 2],
                    &[0, 2],
                ],
                rows,
                degree: vec![],
                validation_limit: 0,
                forced: false,
                safe_defaults: true,
                monotone: true,
                incident: OnceCell::new(),
            };
            let original = (12, vec![1, 1, 1, 0, 0, 0, 0]);
            let mut complete = original.clone();
            let mut fuel = Fuel::new(10000);
            group.coordinate(&mut complete, 0, None, &mut fuel);
            assert!(!fuel.exhausted && fuel.coalitions > 0);
            assert_eq!(fuel.improvements, u64::from(!veto));
            assert_eq!(
                complete,
                if veto {
                    original.clone()
                } else {
                    (11, vec![0, 0, 0, 1, 1, 1, 1])
                }
            );
            for credit in 0..=fuel.coordination_steps {
                let mut candidate = original.clone();
                let mut short = Fuel::new(credit);
                group.coordinate(&mut candidate, 0, None, &mut short);
                assert!(short.coordination_steps <= credit);
                assert!(candidate == original || candidate == complete);
            }
        }
    }
}
