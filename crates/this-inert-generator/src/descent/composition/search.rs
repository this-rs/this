use super::*;
use crate::descent::{Limits, Question, Refusal};
use std::collections::{BTreeSet, VecDeque};

/// A relation is a hyperedge, not a set of pairwise exclusions. A star
/// suffices for connectivity. The forbidden tuples themselves remain intact.
pub(super) struct Index<'a> {
    neighbors: Vec<Vec<usize>>,
    consumers: Vec<Vec<usize>>,
    costs: Vec<i64>,
    offsets: Vec<usize>,
    pub(super) excluded: Vec<Vec<&'a [Pick]>>,
}

impl<'a> Index<'a> {
    pub(super) fn costs(&self, part: usize) -> &[i64] {
        &self.costs[self.offsets[part]..self.offsets[part + 1]]
    }

    /// The standalone greedy pass needs connected components but never
    /// invalidates a cache. Compile costs and rows once in either case.
    pub(super) fn compile(p: &'a Problem) -> Self {
        let n = p.parts.len();
        let mut index = Self {
            neighbors: Vec::new(),
            consumers: Vec::new(),
            costs: Vec::with_capacity(p.parts.iter().map(|p| p.options.len()).sum()),
            offsets: Vec::with_capacity(n + 1),
            excluded: vec![vec![]; n],
        };
        for part in &p.parts {
            index.offsets.push(index.costs.len());
            index
                .costs
                .extend(part.options.iter().map(|v| i64::from(v.cost)));
        }
        index.offsets.push(index.costs.len());
        for tuple in &p.forbidden {
            index.excluded[tuple[0].0].push(tuple);
        }
        for obs in &p.observations {
            for pick @ &(i, j) in &obs.rejects {
                match obs.standing {
                    Standing::Known => index.excluded[i].push(std::slice::from_ref(pick)),
                    Standing::Assumed(weight) => {
                        index.costs[index.offsets[i] + j] += i64::from(weight)
                    }
                }
            }
        }
        // Bucket by the first part, then order within each bucket. This is
        // the original lexicographic traversal, including the neighbor order
        // used to assign ranks. A firm observation adds no edge.
        for rows in &mut index.excluded {
            rows.sort_unstable();
            rows.dedup();
        }
        index
    }

    fn new(p: &'a Problem) -> Self {
        let mut index = Self::compile(p);
        index.neighbors.resize_with(p.parts.len(), Vec::new);
        index.consumers.resize_with(p.parts.len(), Vec::new);
        for (i, part) in p.parts.iter().enumerate() {
            for port in part.inputs.values() {
                index.consumers[port.part].push(i);
            }
        }
        for (root, rows) in index.excluded.iter().enumerate() {
            for tuple in rows {
                for &(i, _) in tuple.iter().skip(1) {
                    index.neighbors[root].push(i);
                    index.neighbors[i].push(root);
                }
            }
        }
        index
    }

    fn components(&self, order: &[usize]) -> Vec<Vec<usize>> {
        let mut seen = vec![false; order.len()];
        let mut groups = vec![];
        for &root in order {
            if seen[root] {
                continue;
            }
            seen[root] = true;
            let mut group = vec![root];
            let mut next = 0;
            while next < group.len() {
                for &j in &self.neighbors[group[next]] {
                    if !seen[j] {
                        seen[j] = true;
                        group.push(j);
                    }
                }
                next += 1;
            }
            groups.push(group);
        }
        groups
    }

    /// The problem revision identifies a whole receipt. Cache entries
    /// instead depend on the exact slice they read, including removed edges.
    fn dirty(&self, p: &Problem, old: &Problem) -> Vec<bool> {
        let mut dirty: Vec<_> = p
            .parts
            .iter()
            .enumerate()
            .map(|(i, part)| old.parts.get(i) != Some(part))
            .collect();
        let mut touch = |picks: &[Pick]| {
            for &(i, _) in picks {
                if let Some(changed) = dirty.get_mut(i) {
                    *changed = true;
                }
            }
        };
        let a: BTreeSet<_> = old.forbidden.iter().collect();
        let b: BTreeSet<_> = p.forbidden.iter().collect();
        for tuple in a.symmetric_difference(&b) {
            touch(tuple);
        }
        for (a, b) in [(old, p), (p, old)] {
            let by_id: BTreeMap<_, _> = a.observations.iter().map(|o| (&o.id, o)).collect();
            for obs in &b.observations {
                if by_id.get(&obs.id).copied() != Some(obs) {
                    touch(&obs.rejects);
                }
            }
        }
        // A changed choice can affect all members of its joint component
        // and any later consumer. Producers do not depend on consumers.
        let mut pending: VecDeque<_> = (0..dirty.len()).filter(|&i| dirty[i]).collect();
        while let Some(i) = pending.pop_front() {
            for &j in self.neighbors[i].iter().chain(&self.consumers[i]) {
                if !dirty[j] {
                    dirty[j] = true;
                    pending.push_back(j);
                }
            }
        }
        dirty
    }

    fn question(&self, group: &[usize]) -> (Question, Vec<Vec<u32>>, Vec<Pick>, i64) {
        let mut q = Question::default();
        let mut ranks = vec![0; self.excluded.len()];
        let mut picks = vec![];
        let mut base = 0;
        for &i in group {
            let costs = self.costs(i);
            let max = *costs.iter().max().expect("nonempty domain");
            base += max;
            let start = picks.len() as u32;
            ranks[i] = start;
            for (j, &cost) in costs.iter().enumerate() {
                let rank = picks.len() as u32;
                q.apart.extend((start..rank).map(|other| [other, rank]));
                picks.push((i, j));
                q.worth.push(max - cost);
            }
            q.one_of.push((start..picks.len() as u32).collect());
        }
        let never = group
            .iter()
            .flat_map(|&i| &self.excluded[i])
            .map(|tuple| tuple.iter().map(|&(i, j)| ranks[i] + j as u32).collect())
            .collect();
        (q, never, picks, base)
    }
}

#[derive(Default)]
pub(super) struct Cache {
    pub previous: Option<Arc<Problem>>,
    /// Only assignments proved optimal on their entire component.
    selected: Vec<Option<usize>>,
}

impl Cache {
    pub(super) fn optimize(
        &mut self,
        p: &Problem,
        order: Vec<usize>,
        steps: u64,
        strategy: Strategy,
        work: &mut Work,
    ) -> Result<Option<Plan>, String> {
        let index = Index::new(p);
        let groups = index.components(&order);
        work.components = groups.len();
        let dirty = match self.previous.as_deref() {
            Some(old) if old.id == p.id => index.dirty(p, old),
            _ => vec![true; order.len()],
        };
        let mut selected = vec![usize::MAX; order.len()];
        let mut saved = vec![None; order.len()];
        let (mut cost, mut lower) = (0, 0);
        let mut complete = true;
        let mut checks = steps;
        for group in &groups {
            if group
                .iter()
                .all(|&i| !dirty[i] && self.selected[i].is_some())
            {
                work.reused += 1;
                for &i in group {
                    let j = self.selected[i].expect("checked above");
                    saved[i] = Some(j);
                    selected[i] = j;
                    let paid = index.costs(i)[j] as u64;
                    cost += paid;
                    lower += paid;
                }
                continue;
            }

            // The extra greedy proposal can spend at most one eighth of
            // the plan allowance across all components, including failures.
            let left = steps - work.search_steps - work.greedy_steps;
            let slice = (steps / 8 - work.greedy_steps).min(left / 8);
            let proposal = match strategy {
                Strategy::Exact => None,
                _ => greedy::seed(&index, group, slice, strategy, work),
            };
            let (q, never, picks, base) = index.question(group);
            let proposal = proposal.map(|options| {
                options
                    .into_iter()
                    .zip(&q.one_of)
                    .map(|(j, ranks)| ranks[j])
                    .collect()
            });
            let mut budget = Limits::default().each;
            budget.steps = steps - work.search_steps - work.greedy_steps;
            let (result, spent) = q.searched_with_checks(
                &never,
                0,
                budget,
                &mut checks,
                proposal,
                &mut work.search_decisions,
            );
            work.search_steps += spent;
            let chosen = match result {
                Ok(chosen) => chosen,
                Err(Refusal::Invalid) => return Err("invalid compiled question".into()),
                Err(_) => {
                    complete = false;
                    continue;
                }
            };
            for rank in chosen.taken {
                let (i, j) = picks[rank as usize];
                selected[i] = j;
                if chosen.proved {
                    saved[i] = Some(j);
                }
            }
            cost += (base - chosen.worth) as u64;
            lower += (base - chosen.most).max(0) as u64;
        }
        work.checks += steps - checks;
        if !complete {
            self.selected = saved;
            return Ok(None);
        }
        if lower > cost || p.read_cost(&selected) != Some(cost) {
            return Err("composition failed source validation".into());
        }
        let mut packing = None;
        if strategy == Strategy::Cooperative && lower < cost {
            let before = checks;
            if let Some((bound, proof)) = Packing::check_gap(&index, &groups, &mut checks) {
                if bound > cost {
                    return Err("invalid packing bound".into());
                }
                if bound > lower {
                    lower = bound;
                    packing = Some(proof);
                }
            }
            work.bound_checks = before - checks;
            work.checks += work.bound_checks;
        }
        let usages = p.wire(&selected, &order)?;
        self.selected = saved;
        Ok(Some(Plan {
            selected,
            cost,
            lower_bound: lower,
            optimal: lower == cost,
            order,
            usages,
            packing,
        }))
    }
}
