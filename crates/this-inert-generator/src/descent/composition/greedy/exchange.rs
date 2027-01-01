//! After a local stall, pool discounts blocked by the same compensations.
//! One proposed replacement per part. No enumeration of subsets or radii.
use super::{Choice, Fuel, Group, MAX_PARTS};

// The model already limits the number of parts. A support identifies a set
// of parts, not a combination of values: the replacement is fixed per part.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Support([u64; MAX_PARTS / 64]);

impl Support {
    fn insert(&mut self, i: usize) {
        self.0[i / 64] |= 1 << (i % 64);
    }

    fn has(self, i: usize) -> bool {
        self.0[i / 64] & (1 << (i % 64)) != 0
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

impl Group<'_> {
    pub(super) fn extend(
        &self,
        choice: &mut Choice,
        floor: i64,
        changed: bool,
        fuel: &mut Fuel,
    ) -> Option<()> {
        if choice.0 <= floor || fuel.exhausted || self.costs.len() < 3 {
            return Some(());
        }
        // An exchange can unlock an earlier part. Recheck small moves
        // first. Never widen after a sweep that still made progress.
        if changed {
            let before = fuel.repairs;
            self.repair(choice, floor, fuel)?;
            if fuel.repairs != before || choice.0 <= floor {
                return Some(());
            }
        }
        self.pool(choice, fuel)
    }

    fn pool(&self, (cost, picks): &mut Choice, fuel: &mut Fuel) -> Option<()> {
        // Positive = saving. Singleton domains cannot compensate a move.
        let mut switches = Vec::with_capacity(picks.len());
        for (prices, &old) in self.costs.iter().zip(picks.iter()) {
            fuel.pay(prices.len())?;
            let next = (0..prices.len())
                .filter(|&j| j != old)
                .min_by_key(|&j| prices[j]);
            switches.push(next.map_or((i64::MIN, old), |j| (prices[old] - prices[j], j)));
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
            let mut valid = true;
            'check: for i in moves.members() {
                for &r in self.affected((i, switches[i].1)) {
                    let row = &self.rows[r];
                    fuel.pay(row.len())?;
                    if row.iter().all(|&(k, v)| {
                        (if moves.has(k) {
                            switches[k].1
                        } else {
                            picks[k]
                        }) == v
                    }) {
                        valid = false;
                        break 'check;
                    }
                }
            }
            if valid {
                for i in moves.members() {
                    picks[i] = switches[i].1;
                }
                *cost -= gain;
                fuel.repairs += 1;
                fuel.widest = fuel.widest.max(width);
                break;
            }
        }
        Some(())
    }
}
