//! Joint covers of partial events. No two edits can consume the same slot.
use super::*;
use crate::descent::{Limits, Question, Refusal};
mod anchors;
mod conversation;
fn event_cover(s: &str) -> bool {
    matches!(s, "grounding_v11_cover" | "grounding_v12_cover")
}
mod events;
mod query;

#[derive(Default)]
struct Chart {
    groups: Vec<Vec<Edge>>,
}
impl Chart {
    fn given(&mut self, e: Edge) {
        self.groups.push(vec![e])
    }
    /// Each row covers a source obligation, not a whole-utterance label.
    /// Enumerate complete bindings, never infer certainty from a prefix.
    fn solve(&self) -> Option<(Vec<Vec<Edge>>, Value)> {
        let edges = self.groups.iter().flatten().collect::<Vec<_>>();
        if self.groups.is_empty() || edges.len() > 24 || self.groups.iter().any(Vec::is_empty) {
            return None;
        }
        let mut q = Question::default();
        for group in &self.groups {
            let from = q.worth.len() as u32;
            q.worth.extend(group.iter().map(|_| 1));
            let ranks: Vec<_> = (from..q.worth.len() as u32).collect();
            for (p, &a) in ranks.iter().enumerate() {
                for &b in &ranks[p + 1..] {
                    q.apart.push([a, b])
                }
                for b in 0..from {
                    let (x, y) = (edges[a as usize], edges[b as usize]);
                    if x.same_slot(y) || (x.replaces.is_some() && x.replaces == y.replaces) {
                        q.apart.push([a, b])
                    }
                }
            }
            q.one_of.push(ranks);
        }
        let mut visited = vec![];
        let mut assignments = vec![];
        let mut steps = 0;
        let mut budget = Limits::default().each;
        budget.steps = 30_000;
        loop {
            match q.choose_but(&visited, 0, budget) {
                Ok(c) if c.proved && q.allows(&c.taken) && visited.len() < prove::MAX => {
                    steps += c.steps;
                    assignments.push(c.taken.iter().map(|&i| edges[i as usize].clone()).collect());
                    visited.push(c.taken);
                }
                Err(Refusal::Impossible) if !assignments.is_empty() => break,
                _ => return None,
            }
        }
        Some((
            assignments,
            json!({"fragments":self.groups,"bindings":visited,"exclusions":q.apart,"steps":steps,"exhausted":true}),
        ))
    }
}
fn display(edge: &Edge) -> String {
    match edge.relation {
        Kind::Duty => format!(
            "{}, c’est {}",
            cap(&realize::article(&edge.subject)),
            edge.value
        ),
        Kind::Duration => format!(
            "{} prend {} min",
            cap(&realize::article(&edge.subject)),
            edge.value
        ),
        _ => surface::describe(edge),
    }
}
fn statement(edges: &[Edge]) -> String {
    edges
        .iter()
        .map(|e| format!("{}.", display(e)))
        .collect::<Vec<_>>()
        .join(" ")
}
fn finish(v: &View<'_>, h: &Timeline, o: Outcome, chart: Value) -> Option<Plan> {
    let mut p = o.finish(v, h)?;
    p.proof["interpretation"]["cover"] = chart;
    p.act = "grounding_v11_cover";
    p.decision["selected"] = json!(p.act);
    p.proof["schema"] = json!("this-discourse/11");
    Some(p)
}
fn source_rows<'a>(v: &View<'_>, h: &'a Timeline, edges: &[Edge]) -> Vec<&'a Entry> {
    h.live()
        .filter(|r| {
            edges
                .iter()
                .any(|e| e.replaces.as_ref() == Some(&r.link(v)))
        })
        .collect()
}

// Never drop a branch merely because its predecessor has expired.
// Invalidate the whole question. A subset could manufacture certainty.
fn frozen<'a>(v: &View<'_>, h: &'a Timeline) -> Option<(usize, &'a [Vec<Edge>])> {
    let (index, options) = h.choice.as_ref()?;
    if !event_cover(&v.prior.get(*index)?.act)
        || options.len() < 2
        || !options.iter().all(|world| {
            !world.is_empty()
                && world.iter().all(|edit| {
                    h.live().any(|r| {
                        !r.edge.withdrawn
                            && edit.same_slot(&r.edge)
                            && edit.replaces.as_ref() == Some(&r.link(v))
                    })
                })
        })
    {
        return None;
    }
    Some((*index, options))
}
fn alternatives(options: &[Vec<Edge>]) -> String {
    let labels = options
        .iter()
        .map(|world| world.iter().map(display).collect::<Vec<_>>().join(", "))
        .collect::<Vec<_>>();
    format!(
        "Quelle version faut-il garder ? {} ?",
        labels.join(" ou bien ")
    )
}
fn revise(v: &View<'_>, h: &Timeline, chart: Chart, question: Option<&Turn>) -> Option<Plan> {
    let Some((assignments, log)) = chart.solve() else {
        let mut o = Outcome::hold(Verdicts::unresolved());
        o.reply="Je n’arrive pas à attribuer toutes les modifications. Quelle répartition faut-il garder ?".into();
        return finish(v, h, o, json!({"exhausted":false,"fragments":chart.groups}));
    };
    let paths = assignments
        .iter()
        .enumerate()
        .map(|(i, group)| {
            let key = serde_json::to_string(group).ok()?;
            Some(Branch::new(i, key).needs("complete", group.len() == chart.groups.len()))
        })
        .collect::<Option<Vec<_>>>()?;
    let proof = prove(&paths);
    if proof.certain.is_none() {
        let all: Vec<_> = assignments.iter().flatten().cloned().collect();
        let rows = source_rows(v, h, &all);
        let mut o = Outcome::ask(v, &rows, proof);
        if chart.groups.len() == 1 && o.domain.len() > 1 {
            let mut patch = all.first()?.clone();
            patch.subject.clear();
            patch.replaces = None;
            let labels = rows
                .iter()
                .map(|r| realize::article(&r.edge.subject))
                .collect::<Vec<_>>();
            o.reply = format!("La correction concerne {} ?", labels.join(" ou "));
            o.projection.pending = Some(patch);
        } else if o.domain.len() > 1
            && assignments.len() == 2
            && assignments.iter().flatten().all(|e| e.replaces.is_some())
        {
            o.reply = alternatives(&assignments);
            o.projection.options = assignments;
        }
        return finish(v, h, o, log);
    }
    let edges = assignments.into_iter().next()?;
    let sources = source_rows(v, h, &edges);
    let mut o = Outcome::new(
        if sources.is_empty() {
            Mode::Tell
        } else {
            Mode::Revise
        },
        "bind_events",
        statement(&edges),
        proof,
    )
    .using(&sources);
    if let Some(t) = question {
        if let Some(query::Answer {
            reply,
            support,
            operands,
            proof,
        }) = query::answer(v, h, t, &edges)
        {
            o = o.using(&support);
            o.reply = reply;
            o.proof.trace["query"] = json!({"operands":operands,"effect":proof.trace});
        } else {
            o.reply
                .push_str(" Je ne peux pas encore en déduire la réponse.");
        }
    }
    for id in edges.iter().filter_map(|e| e.source.as_ref()) {
        o.support.insert(v.prior.iter().position(|t| t.id == *id)?);
    }
    o.projection.edges = edges;
    finish(v, h, o, log)
}
pub(in super::super) fn cover(
    v: &View<'_>,
    h: &Timeline,
    records: &[Record],
    plans: &[Plan],
    base: Option<&conversation_bridge::Plan>,
    anchors: bool,
) -> Option<Plan> {
    if anchors && anchors::outside_episode(&v.now) {
        let mut o = Outcome::hold(Verdicts::unresolved());
        o.reply = "Je garde ce récit à part, sans modifier les faits précédents.".into();
        return finish(v, h, o, json!({"excluded":"narrative_scope"}));
    }
    if v.now.n.starts_with("exemple ") && v.now.text.contains(':') && !v.now.question {
        let mut o = Outcome::hold(Verdicts::unresolved());
        o.reply = "Je garde cet exemple à part.".into();
        return finish(v, h, o, json!({"excluded":"example"}));
    }
    if records
        .windows(2)
        .rev()
        .take(96)
        .any(|p| p[0].seq.checked_add(1) != Some(p[1].seq))
        || v.now.has(&[
            "exemple",
            "dit que",
            "on dit",
            "selon",
            "apparemment",
            "raconte que",
            "a raconte",
            "sans certitude",
            "on m a dit",
            "pas encore",
            "a entendu",
            "j ai cru",
            "je suppose",
            "ne change rien",
            "on dirait",
            "il semble",
            "je crois",
            "j imagine",
            "j ai entendu",
            "il parait",
            "il faudrait",
        ])
    {
        return None;
    }
    let t = &v.now;
    let parts = fragments::pieces(&t.text)?;
    if parts.is_empty() {
        return None;
    }
    let question = parts.iter().position(|p| p.turn.text.contains('?'));
    let writing = &parts[..question.unwrap_or(parts.len())];
    if let Some(c) = events::expand(v, h, writing, anchors) {
        return revise(v, h, c, question.map(|i| &parts[i].turn));
    }
    if question.is_some() || t.question {
        if anchors && anchors::scope_conflict(t, h) {
            let mut o = Outcome::hold(Verdicts::unresolved());
            o.reply = "Quel trajet veux-tu utiliser pour ce calcul ?".into();
            return finish(v, h, o, json!({"excluded":"scope"}));
        }
        if let Some(p) = query::read(v, h) {
            return Some(p);
        }
    }
    conversation::respond(v, records, &parts, plans, base, anchors)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn enumeration_never_publishes_a_prefix_as_if_complete() {
        let options = (0..=prove::MAX)
            .map(|i| Edge::new(&format!("item {i}"), Kind::Duty, "A", [0, 1]))
            .collect::<Vec<_>>();
        let mut chart = Chart {
            groups: vec![options],
        };
        assert!(chart.solve().is_none());
        chart.groups[0].pop();
        assert_eq!(chart.solve().unwrap().0.len(), prove::MAX);
        chart.given(chart.groups[0][0].clone());
        assert_eq!(chart.solve().unwrap().0.len(), prove::MAX - 1);
        chart.given(chart.groups[0][0].clone());
        assert!(chart.solve().is_none());
    }
    // All bipartite graphs with three obligations and three slots. Oracles
    // are the six permutations, independent of descent and of enumeration order.
    #[test]
    fn every_three_by_three_domain_has_exactly_the_permitted_permutations() {
        let names = ["alpha", "beta", "gamma"];
        for mask in 0..512u16 {
            let permits = |row: usize, col: usize| mask & (1 << (row * 3 + col)) != 0;
            let groups = (0..3)
                .map(|row| {
                    (0..3)
                        .filter(|&col| permits(row, col))
                        .map(|col| {
                            Edge::new(names[col], Kind::Duty, &row.to_string(), [row, row + 1])
                        })
                        .collect()
                })
                .collect();
            let expected = [
                [0, 1, 2],
                [0, 2, 1],
                [1, 0, 2],
                [1, 2, 0],
                [2, 0, 1],
                [2, 1, 0],
            ]
            .into_iter()
            .filter(|perm| perm.iter().enumerate().all(|(r, &c)| permits(r, c)))
            .map(|perm| perm.map(|c| names[c].to_owned()))
            .collect::<BTreeSet<_>>();
            let solved = Chart { groups }.solve();
            assert_eq!(solved.is_none(), expected.is_empty());
            if let Some((worlds, _)) = solved {
                assert_eq!(worlds.len(), expected.len());
                for world in worlds {
                    assert_eq!(world.len(), 3);
                    let mut perm = [String::new(), String::new(), String::new()];
                    for edge in world {
                        perm[edge.span[0]] = edge.subject;
                    }
                    assert!(expected.contains(&perm), "mask {mask:09b}");
                }
            }
        }
    }
}
