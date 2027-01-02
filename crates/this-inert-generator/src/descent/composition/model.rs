use super::*;
use std::collections::BTreeSet;
use this_descriptor::{
    ModuleDescriptor,
    module::{ArgSource, MAX_USAGE_STEPS, UsageStep},
};

pub(super) const MAX_PARTS: usize = 256;

fn label(s: &str) -> bool {
    s.len() <= 256 && !s.trim_start().is_empty()
}

impl Problem {
    /// Check every branch, including alternatives the optimizer might skip.
    /// Strict dependencies concern data flow. Logical cycles are allowed.
    pub(super) fn order(&self) -> Result<Vec<usize>, String> {
        self.validate().map(|(order, _)| order)
    }

    /// The second result records whether the forbidden tuples have
    /// disjoint supports. Compute it while checking every pick anyway.
    pub(super) fn validate(&self) -> Result<(Vec<usize>, bool), String> {
        let n = self.parts.len();
        if !label(&self.id)
            || n > MAX_PARTS
            || self.target >= n
            || self.forbidden.len() > 8192
            || self.observations.len() > 2048
            || self.probes.len() > 256
            || self.parts.iter().map(|p| p.options.len()).sum::<usize>() > 2048
        {
            return Err("invalid composition or size limit exceeded".into());
        }
        let mut names = Vec::with_capacity(n);
        let wired = self.parts.iter().any(|p| !p.inputs.is_empty());
        let mut incoming = vec![0; if wired { n } else { 0 }];
        let mut consumers = vec![vec![]; incoming.len()];
        let mut ready = BTreeSet::new();
        for (i, part) in self.parts.iter().enumerate() {
            if !label(&part.id)
                || !label(&part.kind)
                || !(1..=u32::BITS as usize).contains(&part.options.len())
                || part.inputs.len() > 256
                || part
                    .options
                    .iter()
                    .any(|v| !label(&v.tool) || !label(&v.value))
            {
                return Err(format!("invalid part {i}"));
            }
            names.push(&part.id);
            for (arg, port) in &part.inputs {
                if !label(arg)
                    || self
                        .parts
                        .get(port.part)
                        .is_none_or(|p| p.kind != port.kind)
                {
                    return Err(format!("missing or mistyped producer for part {i}"));
                }
                consumers[port.part].push(i);
                incoming[i] += 1;
            }
            if wired && incoming[i] == 0 {
                ready.insert((part.scale, i));
            }
        }
        names.sort_unstable();
        if names.windows(2).any(|w| w[0] == w[1]) {
            return Err("duplicate part id".into());
        }
        let mut order = Vec::with_capacity(n);
        if !wired {
            order.extend(0..n);
            order.sort_unstable_by_key(|&i| (self.parts[i].scale, i));
        }
        while let Some((_, i)) = ready.pop_first() {
            order.push(i);
            for &j in &consumers[i] {
                incoming[j] -= 1;
                if incoming[j] == 0 {
                    ready.insert((self.parts[j].scale, j));
                }
            }
        }
        if order.len() != n {
            return Err("cycle in required data flow".into());
        }
        if self.forbidden.is_empty() && self.observations.is_empty() && self.probes.is_empty() {
            return Ok((order, true));
        }
        let invalid = |&(i, j): &Pick| self.parts.get(i).is_none_or(|p| j >= p.options.len());
        let mut size = 0;
        // A tuple may mention a part only once. Use its row number as a
        // generation, avoiding a fresh allocation per constraint.
        let mut disjoint = true;
        let mut seen = [0; MAX_PARTS];
        for (row, tuple) in self.forbidden.iter().enumerate() {
            size += tuple.len();
            if tuple.is_empty() || tuple.len() > n || size > 65536 {
                return Err("invalid forbidden tuple".into());
            }
            for v in tuple {
                if invalid(v) || seen[v.0] == row + 1 {
                    return Err("invalid forbidden tuple".into());
                }
                disjoint &= seen[v.0] == 0;
                seen[v.0] = row + 1;
            }
        }
        let mut ids = BTreeSet::new();
        for obs in &self.observations {
            // An observation can reject several different options of a part.
            let mut rejected = [0u32; MAX_PARTS];
            size += obs.rejects.len();
            if !label(&obs.id) || !ids.insert(&obs.id) || size > 65536 {
                return Err("invalid observation or too many literals".into());
            }
            for v in &obs.rejects {
                if invalid(v) || rejected[v.0] & (1 << v.1) != 0 {
                    return Err("invalid observation or too many literals".into());
                }
                rejected[v.0] |= 1 << v.1;
            }
        }
        if self.probes.is_empty() {
            return Ok((order, disjoint));
        }
        let values: BTreeSet<_> = self.parts[self.target]
            .options
            .iter()
            .map(|v| &v.value)
            .collect();
        ids.clear();
        for probe in &self.probes {
            if !label(&probe.id)
                || !ids.insert(&probe.id)
                || probe.outcomes.keys().ne(values.iter().copied())
                || !probe.outcomes.values().all(|s| label(s))
            {
                return Err("probe must partition the target domain".into());
            }
        }
        Ok((order, disjoint))
    }

    /// Check the original relations, separately from rank and clause generation.
    pub(super) fn read_cost(&self, selected: &[usize]) -> Option<u64> {
        if selected.len() != self.parts.len() {
            return None;
        }
        let holds = |&(i, j): &Pick| selected[i] == j;
        if self.forbidden.iter().any(|t| t.iter().all(holds)) {
            return None;
        }
        let mut total = 0;
        for (p, &j) in self.parts.iter().zip(selected) {
            total += u64::from(p.options.get(j)?.cost);
        }
        for o in &self.observations {
            for _ in o.rejects.iter().filter(|v| holds(v)) {
                match o.standing {
                    Standing::Known => return None,
                    Standing::Assumed(weight) => total += u64::from(weight),
                }
            }
        }
        Some(total)
    }

    /// Split only at the native descriptor limit. A cross-usage parameter
    /// part_N is the value of the (unique) producer at input index N.
    pub(super) fn wire(
        &self,
        selected: &[usize],
        order: &[usize],
    ) -> Result<Vec<UsageDesc>, String> {
        let mut module = ModuleDescriptor::new("composition", "1.0.0");
        for (group, chunk) in order.chunks(MAX_USAGE_STEPS).enumerate() {
            let mut local = BTreeMap::new();
            let mut params = BTreeSet::new();
            let mut steps = Vec::new();
            for &i in chunk {
                let p = &self.parts[i];
                let args = p
                    .inputs
                    .iter()
                    .map(|(arg, port)| {
                        let source = if let Some(&index) = local.get(&port.part) {
                            ArgSource::Step {
                                index,
                                field: "value".into(),
                            }
                        } else {
                            let name = format!("part_{}", port.part);
                            params.insert(name.clone());
                            ArgSource::Param { name }
                        };
                        (arg.clone(), source)
                    })
                    .collect();
                local.insert(i, steps.len());
                steps.push(UsageStep {
                    tool: p.options[selected[i]].tool.clone(),
                    args,
                });
            }
            module.usages.push(UsageDesc {
                name: format!("compose_{group}"),
                label: None,
                params: params.into_iter().collect(),
                steps,
            });
        }
        if !module.check_usages().is_empty() {
            return Err("invalid native usage".into());
        }
        Ok(module.usages)
    }
}
