//! Open predicates over speaker episodes. An interpreter may propose a value
//! before it knows the subject, or a subject before it can type a relation.
//! Only a proved projection becomes available for later discourse. This
//! changes neither the observation store nor the host's authority.
use super::*;
mod competition;
fn joint_episode(act: &str) -> bool {
    act.starts_with("grounding_v9_")
        || act.starts_with("grounding_v10_")
        || act.starts_with("grounding_v11_")
        || act.starts_with("grounding_v12_")
}
mod cues;
mod join;
mod realize;
pub(in crate::cognitive_native) use competition::compete;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Name,
    Duty,
    Place,
    Colour,
    Count,
    Day,
    Holder,
    Recipient,
    Route,
    Property,
    Clock,
    Year,
    Owner,
    Role,
    Measure,
    Capacity,
    Preference,
    Attendance,
    // A plan and the setting of a dated event have their own lifetimes.
    // Neither can replace an observation about the present.
    PlannedColour,
    EventPlace,
    Duration,
    PerUnit,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Edge {
    subject: String,
    relation: Kind,
    value: String,
    // Source is the enclosing episode unless the speaker is answering
    // an open question about an earlier, unresolved value.
    span: [usize; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    replaces: Option<reference::Binding>,
    // A withdrawn value still witnesses a change for historical reads.
    #[serde(default)]
    withdrawn: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    per: Option<String>,
    // Same unit or direction need not designate the same journey or batch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    anchor: Option<String>,
}
impl Edge {
    fn new(subject: &str, relation: Kind, value: &str, span: [usize; 2]) -> Self {
        Self {
            subject: subject.into(),
            relation,
            value: value.into(),
            span,
            source: None,
            replaces: None,
            withdrawn: false,
            per: None,
            anchor: None,
        }
    }
    fn same_slot(&self, other: &Self) -> bool {
        self.relation == other.relation
            && self.per == other.per
            && self.anchor == other.anchor
            && cues::same(&self.subject, &other.subject)
    }
}
#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Projection {
    // Every source interval is checked by re-derivation, not host input.
    edges: Vec<Edge>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) admitted_end: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending: Option<Edge>,
    // These are mutually exclusive provisional assignments, never
    // inserted in live rows. Their order is the order actually spoken.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    options: Vec<Vec<Edge>>,
    // The versions on which this particular projection depended. Replayed
    // from the authenticated prefix, never supplied by the caller.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    dependencies: Vec<String>,
}

#[derive(Clone, Debug)]
struct Entry {
    witness: usize,
    observation: Option<String>,
    key: usize,
    edge: Edge,
    live: bool,
}
impl Entry {
    fn link(&self, v: &View<'_>) -> reference::Binding {
        reference::Binding {
            target: v.prior[self.witness].id.clone(),
            key: Some(format!("edge_{}", self.key)),
            predecessor: None,
        }
    }
    fn bind(&self, v: &View<'_>, idea: Idea) -> Idea {
        idea.via(self.witness)
            .slot("variable", "relation")
            .slot("target", &v.prior[self.witness].id)
            .slot("key", format!("edge_{}", self.key))
            .slot("subject", &self.edge.subject)
            .slot("relation", format!("{:?}", self.edge.relation))
            .slot("value", &self.edge.value)
    }
}
#[derive(Clone)]
struct Waiting {
    index: usize,
    requested: Edge,
    domain: Vec<reference::Binding>,
}
#[derive(Default, Clone)]
struct Timeline {
    rows: Vec<Entry>,
    waiting: Vec<Waiting>,
    choice: Option<(usize, Vec<Vec<Edge>>)>,
}
impl Timeline {
    fn replay(v: &View<'_>, records: &[Record]) -> Self {
        let mut h = Self::default();
        for (index, t) in v.prior.iter().enumerate().rev() {
            if fragments::withdraws_pending(t) {
                h.waiting.clear();
                h.choice = None;
            }
            // Bridge an elementary proposition only with the actual
            // observation witness, never an arbitrary mention or reply.
            if t.act == "observe" && cues::colour(&t.text).is_some() && !blocked(t) {
                if let Some(observation) = records
                    .windows(2)
                    .rev()
                    .take(96)
                    .find(|pair| pair[1].digest == t.id && pair[1].seq == pair[0].seq + 1)
                    .map(|p| &p[0])
                {
                    if let Event::Observation {
                        prop,
                        truth: true,
                        source,
                    } = &observation.body
                    {
                        if prop.predicate == "est"
                            && cues::colour(&prop.object) == Some(prop.object.as_str())
                            && source == &t.text
                        {
                            let mut edge = Edge::new(
                                &prop.subject,
                                Kind::Colour,
                                &prop.object,
                                [0, t.text.len()],
                            );
                            if let Some(old) =
                                h.rows.iter_mut().rev().find(|r| r.edge.same_slot(&edge))
                            {
                                edge.replaces = Some(old.link(v));
                                old.live = false;
                            }
                            let live = v
                                .memory
                                .obs
                                .iter()
                                .any(|(id, _, ok)| *ok && id == &observation.digest);
                            h.rows.push(Entry {
                                observation: Some(observation.digest.clone()),
                                witness: index,
                                key: 0,
                                edge,
                                live,
                            });
                        }
                    }
                }
            }
            if !t.act.starts_with("grounding_v8_") && !joint_episode(&t.act) {
                continue;
            }
            let Some(Event::Episode {
                reading: Some(r), ..
            }) = records
                .iter()
                .rev()
                .take(96)
                .find(|r| r.digest == t.id)
                .map(|r| &r.body)
            else {
                continue;
            };
            let Some(pr) = &r.projection else { continue };
            if !pr.options.is_empty() {
                h.choice = Some((index, pr.options.clone()));
            }
            if let Some(patch) = &pr.pending {
                h.waiting.push(Waiting {
                    index,
                    requested: patch.clone(),
                    domain: t.domain.clone(),
                });
            }
            for (key, edge) in pr.edges.iter().enumerate() {
                if joint_episode(&t.act) {
                    if let Some(source) = &edge.source {
                        h.waiting.retain(|p| &v.prior[p.index].id != source);
                    }
                }
                if let Some(ref b) = edge.replaces {
                    if let Some(row) = h.rows.iter_mut().find(|x| x.link(v) == *b) {
                        row.live = false
                    }
                    h.waiting.retain(|pending| !pending.domain.contains(b));
                }
                h.rows.push(Entry {
                    observation: None,
                    witness: index,
                    key,
                    edge: edge.clone(),
                    live: true,
                });
            }
        }
        h
    }
    fn live(&self) -> impl Iterator<Item = &Entry> {
        self.rows.iter().rev().filter(|e| e.live)
    }
}

// One parent competes at the discourse scale. Descending into a parent
// proves the arguments against the graph, including incompatible bindings.
#[derive(Default)]
struct Table {
    parents: Vec<Idea>,
    variants: Vec<Vec<Idea>>,
    projections: Vec<Projection>,
}
impl Table {
    fn add(&mut self, idea: Idea, variants: Vec<Idea>) {
        self.parents.push(idea);
        self.variants.push(variants);
    }
    fn attach(&mut self, idea: Idea, projection: Projection) -> Idea {
        self.projections.push(projection);
        idea.slot("projection", self.projections.len() - 1)
    }
    fn result(self, v: &View<'_>, admitted_end: Option<usize>) -> Option<Plan> {
        let Self {
            parents,
            variants,
            projections,
        } = self;
        let (choice, mut trace) = choose::solve_with(v, parents, variants)?;
        let mut projection = if let Some(index) = choice.get("projection") {
            let mut value = projections.get(index.parse::<usize>().ok()?)?.clone();
            if choice.mode == Mode::Ask {
                value.pending = value.edges.pop().map(|mut patch| {
                    patch.subject.clear();
                    patch.replaces = None;
                    patch
                });
                value.edges.clear();
            }
            value
        } else {
            Projection::default()
        };
        if choice.kind == "rel_many" && choice.get("a").is_some() {
            for field in ["first", "second"] {
                let option = choice.get(field)?.parse::<usize>().ok()?;
                projection
                    .options
                    .push(projections.get(option)?.edges.clone());
            }
        }
        projection.admitted_end = admitted_end;
        let mut text = if choice.kind.starts_with("exp_") {
            experience::render(v, &choice)?
        } else {
            realize::answer(&choice, &projection)?
        };
        if v.formal && !text.contains('«') {
            text = episode::polite(text)
        }
        if text.is_empty() || text.len() > 1000 {
            return None;
        }
        let refs = reference::references(&trace).ok()?;
        let act = match choice.mode {
            Mode::Ask => "grounding_v8_ask",
            Mode::Tell => "grounding_v8_listen",
            Mode::Revise => "grounding_v8_revise",
            Mode::Read => "grounding_v8_recall",
            Mode::Propose => "grounding_v8_propose",
            Mode::Abstain => "grounding_v8_reserve",
        };
        let sel = &trace["selection"];
        let decision = json!({"kind":"native_descent_choose","selected":act,"steps":sel["steps"],"scales":sel["scales"],
            "candidates":sel["candidates"],"interpretation":sel});
        trace["source_bytes"] = json!(v.now.text.len());
        let proof = json!({"schema":"this-discourse/8","local_only":true,"authority":false,"basis":"speaker_episode_only","writes":"episode_only",
            "window":v.prior.iter().map(|t|json!({"event":t.id,"act":t.act})).collect::<Vec<_>>(),
            "references":refs,"projection":projection,"interpretation":trace});
        Some(Plan {
            act,
            parts: vec![text],
            focus: None,
            changes: vec![],
            proof,
            decision,
        })
    }
}
pub(super) fn clarify(best: &[&Idea]) -> Option<Idea> {
    let mut names = vec![];
    let mut ask = Idea::new("rel_ask", Mode::Ask, None, 1);
    for f in best {
        let name = realize::article(f.get("subject")?);
        if !names.contains(&name) {
            names.push(name)
        }
        for &idx in &f.support {
            ask = ask.via(idx)
        }
    }
    if !(2..=6).contains(&names.len()) {
        return None;
    }
    if let Some(index) = best[0].get("projection") {
        if !best.iter().all(|i| {
            i.get("relation") == best[0].get("relation")
                && i.get("new_value") == best[0].get("new_value")
        }) {
            return None;
        }
        ask = ask.slot("projection", index);
    }
    Some(ask.slot("alternatives", names.join(" ou ")))
}

pub(in crate::cognitive_native) fn relate(text: &str, records: &[Record]) -> Option<Plan> {
    let now = Turn::new(text, "", "");
    if now.n.is_empty()
        || now.n.split_whitespace().count() > 80
        || context_core::topic_shift(&now.n)
        || fragments::veto(&now)
    {
        return None;
    }
    let admitted = !blocked(&now) && !reference::uncorroborated(&now);
    let primary = cues::admitted_body(&now, admitted)?;
    let memory = Memory::replay(records);
    let v = View {
        now,
        formal: social_exchange::formal(records),
        prior: episodes(records, 24, 96),
        memory: &memory,
    };
    let history = Timeline::replay(&v, records);
    let mut table = Table::default();
    let input = Turn::new(&primary, "", "");
    if !input.question && !input.text.contains('?') {
        join::assertions(&v, &input, &history, &mut table);
    } else if admitted {
        join::question(&v, &history, &mut table);
    }
    if admitted {
        let mut alternatives = vec![];
        experience::expand(&v, records, &mut alternatives);
        for i in alternatives {
            table.add(i, vec![])
        }
    }
    if table.parents.is_empty() {
        return None;
    }
    table.result(&v, (!admitted).then_some(primary.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rehashing_a_different_assignment_cannot_authorize_it() -> Result<()> {
        let mut s = json!({"records":[]});
        for text in [
            "La toile est jaune et la chaise est verte.",
            "Finalement rose, orange.",
        ] {
            s = turn(&json!({"op":"turn","records":s["records"],"text":text}))?;
        }
        let mut records: Vec<Record> = serde_json::from_value(s["records"].clone()).unwrap();
        verify(&records)?;
        let last = records.last_mut().unwrap();
        let Event::Episode {
            reading: Some(meta),
            ..
        } = &mut last.body
        else {
            panic!()
        };
        let options = &mut meta.projection.as_mut().unwrap().options;
        assert_eq!(options.len(), 2);
        options.swap(0, 1);
        *last = record(last.seq, last.previous.clone(), last.body.clone())?;
        assert!(verify(&records).is_err());
        Ok(())
    }
}
