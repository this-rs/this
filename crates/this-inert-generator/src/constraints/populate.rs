//! Populate a map with local headcounts and spaced objects before building a search.
//! One seeded pass, no retries. A missed placement says nothing about feasibility.
//! Only a complete layout checked against the original request may leave this module.
use super::*;

fn site(l: Lit) -> Option<usize> {
    match l.atom {
        Atom::Fact(i) if l.holds => Some(i),
        _ => None,
    }
}

/// Keep the order reproducible across native and wasm hosts.
fn shuffle(rooms: &mut [usize], state: &mut u64) {
    for i in (1..rooms.len()).rev() {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        rooms.swap(i, (*state % (i as u64 + 1)) as usize);
    }
}

/// A placement reserves its site and every site excluded by it, including
/// those in other areas. Each adjacency list is visited at most once.
fn place(i: usize, layout: &mut Assignment, closed: &mut [bool], adjacent: &[Vec<usize>]) {
    layout.facts[i] = true;
    closed[i] = true;
    for &j in &adjacent[i] {
        closed[j] = true;
    }
}

impl Problem {
    pub(super) fn populate_map(&self) -> Option<Assignment> {
        if self.largest_map.is_none()
            || self.numbers.is_empty()
            || self.facts.is_empty()
            || !self.choices.is_empty()
            || self.objective.is_some()
            || self.solutions != 1
        {
            return None;
        }
        let mut layout = Assignment {
            facts: vec![false; self.facts.len()],
            numbers: self.numbers.iter().map(|n| n.min).collect(),
            picks: vec![],
        };
        let mut capacity: Vec<_> = self.numbers.iter().map(|n| n.max).collect();
        let mut closed = vec![false; self.facts.len()];
        let mut adjacent = vec![Vec::new(); self.facts.len()];
        let mut crews = vec![];
        let mut objects = vec![];
        let mut protections = vec![];
        // Read local restrictions before allocating anything, irrespective of input order.
        for c in &self.constraints {
            match &c.kind {
                Kind::All(required) => {
                    for &l in required {
                        match l.atom {
                            Atom::Fact(i) if !l.holds => closed[i] = true,
                            Atom::AtLeast(i, v) if !l.holds => capacity[i] = capacity[i].min(v - 1),
                            Atom::AtLeast(i, v) => layout.numbers[i] = layout.numbers[i].max(v),
                            Atom::Equal(i, v) if l.holds => {
                                layout.numbers[i] = layout.numbers[i].max(v);
                                capacity[i] = capacity[i].min(v);
                            }
                            Atom::Always if l.holds => {}
                            _ => return None,
                        }
                    }
                }
                Kind::Sum { when, min, max, of } if when.is_empty() => match of.as_slice() {
                    [(1, Item::Number(i))] => {
                        if let Some(lo) = min {
                            layout.numbers[*i] = layout.numbers[*i].max(*lo);
                        }
                        if let Some(hi) = max {
                            capacity[*i] = capacity[*i].min(*hi);
                        }
                    }
                    _ if min == max => crews.push((of, (*min)?)),
                    _ => return None,
                },
                Kind::Count { when, min, max, of } if when.is_empty() => {
                    if *min == 0 && *max == 1 && of.len() == 2 {
                        let (a, b) = (site(of[0])?, site(of[1])?);
                        adjacent[a].push(b);
                        adjacent[b].push(a);
                    } else if min == max {
                        objects.push((of, *min));
                    } else {
                        return None;
                    }
                }
                Kind::If {
                    when,
                    then,
                    any: true,
                } if when.len() == 1 => {
                    protections.push((site(when[0])?, then));
                }
                _ => return None,
            }
        }
        if crews.is_empty()
            || objects.is_empty()
            || layout.numbers.iter().zip(&capacity).any(|(lo, hi)| lo > hi)
        {
            return None;
        }
        let mut state = self.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut rooms = vec![];
        for (area, mut left) in crews {
            rooms.clear();
            for &(weight, item) in area {
                let (1, Item::Number(i)) = (weight, item) else {
                    return None;
                };
                left = left.checked_sub(layout.numbers[i])?;
                rooms.push(i);
            }
            shuffle(&mut rooms, &mut state);
            for &i in &rooms {
                if left <= 0 {
                    break;
                }
                let space = capacity[i] - layout.numbers[i];
                let add = left.min(space);
                layout.numbers[i] += add;
                left -= add;
            }
            if left != 0 {
                return None;
            }
        }
        for (area, mut left) in objects {
            rooms.clear();
            for &l in area {
                rooms.push(site(l)?);
            }
            shuffle(&mut rooms, &mut state);
            for &i in &rooms {
                if left == 0 {
                    break;
                }
                if !closed[i] {
                    place(i, &mut layout, &mut closed, &adjacent);
                    left -= 1;
                }
            }
            if left != 0 {
                return None;
            }
        }
        // If a staffed room already protects its object, no extra trap is needed.
        for (i, options) in protections {
            if layout.facts[i] && !options.iter().any(|l| self.truth(&layout, l)) {
                let trap = options
                    .iter()
                    .copied()
                    .filter_map(site)
                    .find(|&j| !closed[j])?;
                place(trap, &mut layout, &mut closed, &adjacent);
            }
        }
        self.satisfied(&layout).then_some(layout)
    }
}
