//! Solve a factor graph, then bind the selected reading. A missing slot is
//! still an option at the coarse scale. A finer scale may refute its parent.
//! No confidence weight is ever used to certify a proposition.
use super::*;
use crate::descent::{self, Below, Limits, Question, Scales};

fn exclusive(q: &mut Question, group: Vec<u32>) {
    for (n, &a) in group.iter().enumerate() {
        q.apart.extend(group[n + 1..].iter().map(|&b| [a, b]));
    }
    q.one_of.push(group);
}

fn factor(q: &mut Question, labels: impl Iterator<Item = String>) {
    let mut groups = BTreeMap::<String, Vec<u32>>::new();
    for (i, key) in labels.enumerate() {
        groups.entry(key).or_default().push(i as u32);
    }
    if groups.len() <= 1 {
        return;
    }
    let mut axis = vec![];
    for members in groups.into_values() {
        let rank = q.worth.len() as u32;
        q.worth.push(0);
        for &i in &members {
            q.needs.push((i, vec![rank]))
        }
        q.needs.push((rank, members));
        axis.push(rank)
    }
    exclusive(q, axis);
}

fn features(i: &Idea) -> BTreeMap<&'static str, i64> {
    let mut by_axis = BTreeMap::new();
    for &(name, amount) in &i.signals {
        let entry = by_axis.entry(name).or_insert(0);
        *entry = amount.max(*entry);
    }
    by_axis
}
fn score(i: &Idea) -> i64 {
    features(i).values().sum()
}

/// An observation is shareable, a role binding is exclusive. Encode
/// the actual provenance edges. A missing required witness eliminates
/// its dependants, including ones with very high prior salience.
fn chart(ideas: &[Idea], v: &View<'_>) -> Question {
    let mut q = Question::default();
    let mut witnesses = BTreeMap::<String, Vec<u32>>::new();
    let mut signals = BTreeMap::<(&str, i64), Vec<u32>>::new();
    for (n, i) in ideas.iter().enumerate() {
        let rank = n as u32;
        // An explicit exclusion is a constraint, never a small negative
        // weight. Keep the row in the proof even if it cannot be selected.
        if i.get("incompatible").is_some() {
            q.needs.push((rank, vec![]));
        }
        let mut f = features(i);
        q.worth.push(f.remove("pattern").unwrap_or(0));
        for label in f {
            signals.entry(label).or_default().push(rank)
        }
        for &idx in &i.support {
            if let Some(t) = v.prior.get(idx) {
                witnesses.entry(t.id.clone()).or_default().push(rank)
            } else {
                q.needs.push((rank, vec![]))
            }
        }
        if let Some(version) = i.get("version") {
            if v.memory.obs.iter().any(|(id, p, b)| {
                id == version
                    && *b
                    && Some(p.subject.as_str()) == i.get("entity")
                    && p.predicate == "lieu"
            }) {
                witnesses.entry(version.into()).or_default().push(rank)
            } else {
                q.needs.push((rank, vec![]))
            }
        }
    }
    exclusive(&mut q, (0..ideas.len() as u32).collect());
    factor(&mut q, ideas.iter().map(|i| format!("{:?}", i.mode)));
    factor(
        &mut q,
        ideas
            .iter()
            .map(|i| i.origin.map_or_else(|| "current".into(), |n| n.to_string())),
    );
    factor(
        &mut q,
        ideas
            .iter()
            .map(|i| i.get("entity").unwrap_or_default().to_owned()),
    );
    for (value, members) in witnesses
        .into_values()
        .map(|m| (0, m))
        .chain(signals.into_iter().map(|((_, w), m)| (w, m)))
    {
        let rank = q.worth.len() as u32;
        q.worth.push(value);
        for &parent in &members {
            q.needs.push((parent, vec![rank]))
        }
        q.needs.push((rank, members));
    }
    q
}

#[derive(Clone, Debug)]
enum Part {
    Interpret,
    Bind(usize),
}
struct Search<'a, 'b> {
    view: &'a View<'b>,
    ideas: &'a [Idea],
    top: Question,
    /// Separate candidate values for every open variable. A value keeps
    /// its own evidence id, so a proposed reading may require several turns.
    forms: Vec<Vec<Idea>>,
    row: Option<usize>,
    binding: Option<usize>,
    refused: Vec<Vec<u32>>,
}

impl Scales for Search<'_, '_> {
    type Part = Part;
    fn question(&mut self, part: &Part) -> Question {
        match *part {
            Part::Interpret => self.top.clone(),
            Part::Bind(row) => chart(&self.forms[row], self.view),
        }
    }
    fn settle(&mut self, part: &Part, taken: &[u32]) -> Vec<Below<Part>> {
        let rank = taken[0] as usize;
        match *part {
            Part::Interpret => {
                self.row = Some(rank);
                let idea = &self.ideas[rank];
                if !idea.slots.contains_key("variable") {
                    return vec![];
                }
                if self.forms[rank].is_empty() {
                    self.forms[rank] = links::bind(self.view, idea);
                }
                if self.forms[rank].len() > 24 {
                    // Force an incomplete search, never a proof of absence.
                    return vec![Below {
                        part: Part::Bind(rank),
                        left: 0,
                        because: vec![rank as u32],
                    }];
                }
                vec![Below {
                    part: Part::Bind(rank),
                    left: 1,
                    because: vec![rank as u32],
                }]
            }
            Part::Bind(_) => {
                self.binding = Some(rank);
                vec![]
            }
        }
    }
    fn unsettle(&mut self, part: &Part, taken: &[u32]) {
        match part {
            Part::Interpret => {
                self.row = None;
                self.refused.push(vec![taken[0]])
            }
            Part::Bind(_) => self.binding = None,
        }
    }
}

pub(super) fn describe(i: &Idea, v: &View<'_>) -> Value {
    json!({"operation":i.kind,"mode":i.mode,"roles":i.slots,"features":i.signals,
       "antecedent":i.origin.and_then(|k|v.prior.get(k)).map(|t|&t.id),
       "evidence":i.support.iter().filter_map(|&k|v.prior.get(k).map(|p|&p.id)).collect::<Vec<_>>()})
}

/// Refute this interpretation only. Suppressing its evidence as well
/// would suppress competing readings which share an antecedent.
fn alternative(
    q: &Question,
    chosen: usize,
    mut never: Vec<Vec<u32>>,
) -> Option<(Option<usize>, Value)> {
    never.push(vec![chosen as u32]);
    let mut budget = Limits::default().each;
    budget.steps = 100_000;
    match q.choose_but(&never, 0, budget) {
        Ok(x) if x.proved && q.allows(&x.taken) => {
            let row = *x.taken.first()? as usize;
            Some((
                Some(row),
                json!({"index":row,"worth":x.worth,"most":x.most,"proved":x.proved,"steps":x.steps}),
            ))
        }
        Err(descent::Refusal::Impossible) => Some((None, json!({"alternative":"impossible"}))),
        _ => None,
    }
}
pub(super) fn solve(v: &View<'_>, ideas: Vec<Idea>) -> Option<(Idea, Value)> {
    let prepared = vec![vec![]; ideas.len()];
    solve_with(v, ideas, prepared)
}

/// A composed reading compares bindings of different source fragments
/// within the same subproblem. Ordinary lenses still bind lazily.
pub(super) fn solve_with(
    v: &View<'_>,
    ideas: Vec<Idea>,
    prepared: Vec<Vec<Idea>>,
) -> Option<(Idea, Value)> {
    if prepared.len() != ideas.len() || ideas.is_empty() || ideas.len() > 20 {
        return None;
    }
    let mut search = Search {
        top: chart(&ideas, v),
        ideas: &ideas,
        view: v,
        forms: prepared,
        row: None,
        binding: None,
        refused: vec![],
    };
    let out = descent::descend(
        &mut search,
        vec![Below {
            part: Part::Interpret,
            left: 1,
            because: vec![],
        }],
        Limits {
            parts: 12,
            steps: 300_000,
            enough: 1,
            ..Default::default()
        },
    )
    .ok()?;
    if out
        .scales
        .iter()
        .any(|s| s.cut != 0 || s.let_be != 0 || s.parts != s.proved)
    {
        return None;
    }
    let row = search.row?;
    let (other, runner) = alternative(&search.top, row, search.refused.clone())?;
    let mut result = ideas[row].clone();
    let mut detail = Value::Null;
    if let Some(selected) = search.binding {
        let forms = &search.forms[row];
        let q = chart(forms, v);
        let (second, competitor) = alternative(&q, selected, vec![])?;
        result = forms[selected].clone();
        let mut presented = vec![];
        if second.is_some_and(|s| score(&forms[s]) == score(&forms[selected])) {
            let indices = forms
                .iter()
                .enumerate()
                .filter(|(k, i)| {
                    i.get("incompatible").is_none() && score(&forms[*k]) == score(&forms[selected])
                })
                .map(|(k, _)| k)
                .collect::<Vec<_>>();
            let best = indices.iter().map(|&k| &forms[k]).collect::<Vec<_>>();
            let invariant = result.get("answer").is_some()
                && best.iter().all(|i| i.get("answer") == result.get("answer"));
            if result.get("variable") == Some("assignment") {
                let mut ask = Idea::new("rel_many", Mode::Ask, None, 1);
                for form in &best {
                    for &index in &form.support {
                        ask = ask.via(index)
                    }
                }
                if best.len() == 2 {
                    ask = ask
                        .slot("first", best[0].get("projection")?)
                        .slot("second", best[1].get("projection")?)
                        .slot("a", best[0].get("assignment")?)
                        .slot("b", best[1].get("assignment")?);
                }
                result = ask;
            } else if result.get("variable") == Some("relation") {
                // In this chart, every edge requires an authenticated source.
                // Do not display a tie whose witness was refused.
                if best.iter().any(|i| {
                    i.support.iter().any(|&n| n >= v.prior.len()) || i.get("version").is_some()
                }) {
                    return None;
                }
                presented = indices;
                result = open::clarify(&best)?;
            } else if matches!(
                result.get("variable"),
                Some("event" | "participant" | "entity" | "mention" | "allocation")
            ) {
                presented = indices;
                result = match result.get("variable")? {
                    "event" => tasks::events::clarify(&best)?,
                    "allocation" => memory::roles::allocation::clarify(&best)?,
                    "participant" => memory::preferences::participants::clarify(&best)?,
                    "entity" => entities::clarify(&best)?,
                    _ => reference::clarify(&best)?,
                };
            } else if invariant && result.kind == "mem_place" {
                result = result.slot("consensus", best.len());
                result.slots.remove("entity");
                result.slots.remove("version");
                result = result.slot(
                    "versions",
                    best.iter()
                        .filter_map(|i| i.get("version"))
                        .collect::<Vec<_>>()
                        .join(","),
                );
            } else if !invariant {
                result = if result.get("variable") == Some("referent") {
                    pending::ask(&best)?
                } else {
                    links::discriminate(&best)?
                };
            }
        }
        detail = json!({"forms":forms.iter().map(|i|describe(i,v)).collect::<Vec<_>>(),
           "selected":selected,"alternative":competitor,"worth":score(&forms[selected]),"needs":q.needs,"weights":q.worth});
        if !presented.is_empty() && result.mode == Mode::Ask {
            detail["presented"] = json!(presented);
        }
    } else if other.is_some_and(|alt| score(&ideas[alt]) == score(&ideas[row])) {
        let ties = ideas
            .iter()
            .enumerate()
            .filter(|(k, i)| {
                score(&ideas[*k]) == score(&ideas[row])
                    && !search.refused.contains(&vec![*k as u32])
                    && i.kind == result.kind
            })
            .map(|(_, i)| i)
            .collect::<Vec<_>>();
        if let Some(ask) = links::discriminate(&ties) {
            result = ask
        }
    }
    let scales=out.scales.iter().map(|s|json!({"parts":s.parts,"proved":s.proved,"worth":s.worth,"most":s.most,"cut":s.cut,"let_be":s.let_be})).collect::<Vec<_>>();
    let proof = json!({"readings":ideas.iter().map(|i|describe(i,v)).collect::<Vec<_>>(),
        "selection":{"selected":row,"worth":score(&ideas[row]),"weights":search.top.worth,"runner":runner,"candidates":ideas.iter().map(|i|(i.kind,score(i))).collect::<Vec<_>>(),"needs":search.top.needs,
        "scales":scales,"steps":out.steps,"returned":out.returned,"invalidated":search.refused},
        "refinement":detail,"conclusion":describe(&result,v)});
    Some((result, proof))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_refinement_does_not_destroy_shared_premises() {
        let memory = Memory::default();
        let v = View {
            formal: false,
            now: Turn::new("Que veux-tu dire ?", "", ""),
            prior: vec![Turn::new("Quel objet ?", "1", "grounding_v4_ask")],
            memory: &memory,
        };
        let speculative =
            Idea::new("recover_span", Mode::Read, Some(0), 11).slot("variable", "source");
        let question = Idea::new("missing_role", Mode::Ask, Some(0), 3);
        let (answer, p) = solve(&v, vec![speculative, question]).unwrap();
        assert_eq!(answer.mode, Mode::Ask);
        assert_eq!(p["selection"]["invalidated"], json!([[0]]));
        assert_eq!(p["conclusion"]["evidence"], json!(["1"]));
        assert_eq!(p["selection"]["returned"], 1);
    }
    #[test]
    fn missing_support_dominates_any_amount_of_salience() {
        let m = Memory::default();
        let v = View {
            formal: false,
            now: Turn::new("Où ?", "", ""),
            prior: vec![],
            memory: &m,
        };
        let absent = Idea::new("mem_place", Mode::Read, None, 1000).slot("version", "old");
        let reserve = Idea::new("mem_no_place", Mode::Abstain, None, 1);
        let (i, _) = solve(&v, vec![absent, reserve]).unwrap();
        assert_eq!(i.mode, Mode::Abstain);
    }
    #[test]
    fn measure_separates_worlds_instead_of_repeating_the_ambiguous_value() {
        let options = (0..4)
            .map(|k| {
                Idea::new("row", Mode::Read, None, 5)
                    .slot("actor", if k == 0 { "A" } else { "B" })
                    .slot("entity", if k < 2 { "la trousse" } else { "la boîte" })
                    .slot("unit", "m")
            })
            .collect::<Vec<_>>();
        let ask = links::discriminate(&options.iter().collect::<Vec<_>>()).unwrap();
        assert_eq!(ask.get("role"), Some("entity"))
    }
}
