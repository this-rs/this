//! An unresolved referent is a finite domain of versioned observations.
//! Keep the opening versions in the episode (not the generated answer).
//! Later turns refine that same domain. An unrelated insertion cannot
//! become a candidate and a revised value cannot silently authorize a write.
use super::*;

const LIMIT: usize = 12;
const HORIZON: u32 = 128;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(in crate::cognitive_native) struct Choice {
    version: u8,
    /// None only for the opening turn. Subsequent links cite its digest.
    root: Option<String>,
    movement: bool,
    versions: Vec<String>,
    eligible: Vec<String>,
    selected: Option<String>,
}

fn link(r: &Record) -> Option<&Choice> {
    match &r.body {
        Event::Episode { reading, .. } => reading.as_ref()?.choice.as_ref(),
        _ => None,
    }
}

fn observation<'a>(records: &'a [Record], id: &str) -> Option<&'a Prop> {
    records
        .iter()
        .rev()
        .find(|r| r.digest == id)
        .and_then(|r| match &r.body {
            Event::Observation {
                prop, truth: true, ..
            } if prop.predicate == "lieu" => Some(prop),
            _ => None,
        })
}

impl Choice {
    pub(in crate::cognitive_native) fn check(&self, before: &[Record]) -> Result<()> {
        let all = self.versions.iter().collect::<BTreeSet<_>>();
        let remaining = self.eligible.iter().collect::<BTreeSet<_>>();
        if self.version != 1
            || !(2..=LIMIT).contains(&self.versions.len())
            || self.versions.len() != all.len()
            || remaining.is_empty()
            || remaining.len() != self.eligible.len()
            || !remaining.is_subset(&all)
            || self
                .selected
                .as_ref()
                .is_some_and(|x| !remaining.contains(x))
            || self
                .versions
                .iter()
                .any(|id| observation(before, id).is_none())
        {
            return Err("domaine de référence invalide".into());
        }
        if let Some(id) = &self.root {
            let first = before
                .iter()
                .rev()
                .find(|r| r.digest == *id)
                .and_then(link)
                .ok_or("question d’origine absente")?;
            if first.root.is_some()
                || first.versions != self.versions
                || first.movement != self.movement
            {
                return Err("dépendances de la question modifiées".into());
            }
        } else if self.selected.is_some() || self.eligible != self.versions {
            return Err("choix initial non ouvert".into());
        }
        Ok(())
    }
}

/// Only the winning interpretation may be used for future projections.
/// Retain the parent operation when the result is a disambiguation question.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(in crate::cognitive_native) struct Reading {
    pub(super) operation: String,
    pub(super) parent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    choice: Option<Choice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) references: Option<reference::References>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) projection: Option<open::Projection>,
}

#[cfg(any(test, feature = "lab-durable-context", feature = "lab-archive-worker"))]
impl Reading {
    pub(in crate::cognitive_native) fn has_references(&self) -> bool {
        self.references.is_some()
    }
    pub(in crate::cognitive_native) fn check(&self, before: &[Record]) -> Result<()> {
        for token in [&self.parent, &self.operation] {
            if token.is_empty()
                || token.len() > 72
                || !token.bytes().all(|c| c.is_ascii_lowercase() || c == b'_')
            {
                return Err("opération de discours invalide".into());
            }
        }
        if let Some(q) = &self.choice {
            q.check(before)?;
        }
        Ok(())
    }
}
pub(in crate::cognitive_native) fn reading_from(proof: &Value) -> Result<Option<Box<Reading>>> {
    let linked = proof["schema"] == "this-discourse/6"
        || proof["schema"] == "this-discourse/7"
        || proof["schema"] == "this-discourse/8"
        || proof["schema"] == "this-discourse/9"
        || proof["schema"] == "this-discourse/10"
        || proof["schema"] == "this-discourse/11"
        || proof["schema"] == "this-discourse/12";
    if !linked && proof["schema"] != "this-discourse/5" {
        return Ok(None);
    }
    let i = &proof["interpretation"];
    let k = i["selection"]["selected"]
        .as_u64()
        .ok_or("branche absente")? as usize;
    let r = Reading {
        operation: i["conclusion"]["operation"]
            .as_str()
            .ok_or("opération absente")?
            .into(),
        parent: i["readings"][k]["operation"]
            .as_str()
            .ok_or("parent absent")?
            .into(),
        projection: if proof["schema"] == "this-discourse/8"
            || proof["schema"] == "this-discourse/9"
            || proof["schema"] == "this-discourse/10"
            || proof["schema"] == "this-discourse/11"
            || proof["schema"] == "this-discourse/12"
        {
            Some(
                serde_json::from_value(proof["projection"].clone())
                    .map_err(|_| "projection relationnelle invalide")?,
            )
        } else {
            None
        },
        references: if linked {
            Some(
                serde_json::from_value(proof["references"].clone())
                    .map_err(|_| "références invalides")?,
            )
        } else {
            None
        },
        choice: serde_json::from_value(proof["choice"].clone())
            .map_err(|_| "preuve de choix invalide")?,
    };
    Ok(Some(Box::new(r)))
}
struct Thread<'a> {
    root: usize,
    latest: usize,
    choice: &'a Choice,
}
fn threads(records: &[Record]) -> Vec<Thread<'_>> {
    let Some(last) = records.last() else {
        return vec![];
    };
    let mut groups = BTreeMap::new();
    let mut live = vec![];
    for (k, r) in records.iter().enumerate().rev() {
        if last.seq.saturating_sub(r.seq) >= HORIZON
            || matches!(&r.body,Event::Episode{act,..} if act=="context_shift")
        {
            break;
        }
        if let Some(ch) = link(r) {
            let root = ch.root.as_ref().unwrap_or(&r.digest);
            let (j, current) = *groups.entry(root).or_insert((k, ch));
            if root == &r.digest {
                live.push(Thread {
                    root: k,
                    latest: j,
                    choice: current,
                });
            }
        }
    }
    live.sort_by_key(|t| std::cmp::Reverse(t.latest));
    live
}

#[cfg(any(test, feature = "lab-durable-context", feature = "lab-archive-worker"))]
pub(in crate::cognitive_native) fn dependencies(records: &[Record]) -> Vec<(usize, &[String])> {
    threads(records)
        .into_iter()
        .flat_map(|t| [(t.root, t.choice.versions.as_slice()), (t.latest, &[][..])])
        .collect()
}

fn prior(v: &mut View<'_>, r: &Record) -> Option<usize> {
    if let Some(k) = v.prior.iter().position(|t| t.id == r.digest) {
        return Some(k);
    }
    let Event::Episode { input, act, .. } = &r.body else {
        return None;
    };
    let (_, source) = discourse::greeting_prefix(input);
    let next = v.prior.len();
    v.prior.push(Turn::new(source, &r.digest, act));
    Some(next)
}

#[derive(Default)]
struct Cue {
    repair: bool,
    exclude: bool,
    other: bool,
    ordinal: Option<usize>,
    keys: BTreeSet<String>,
}
pub(super) fn ordinal(n: &str) -> Option<usize> {
    match n {
        "premier" | "premiere" => Some(0),
        "second" | "seconde" | "deuxieme" => Some(1),
        "troisieme" => Some(2),
        "dernier" | "derniere" => Some(usize::MAX),
        _ => None,
    }
}
fn cue(t: &Turn) -> Option<Cue> {
    if t.n.split_whitespace().count() > 13
        || t.has(&[
            "peut",
            "pense",
            "ignore",
            "ou",
            "aucun",
            "ni",
            "je ne sais",
            "veux pas",
            "sais pas",
            "pourquoi",
            "comment",
            "et",
            "deux",
            "jamais",
            "crois",
            "probablement",
            "sans",
            "plus",
        ])
    {
        return None;
    }
    let repair = t.has(&[
        "non",
        "pardon",
        "plutot",
        "corrige",
        "correction",
        "en fait",
        "erreur",
        "finalement",
        "je voulais dire",
        "rectifie",
        "trompe",
        "trompee",
    ]);
    let mut n = t.n.as_str();
    let mut exclude = false;
    while let Some((word, rest)) = n.split_once(' ') {
        match word {
            "pas" => exclude = true,
            "non" | "pardon" | "plutot" | "en" | "fait" | "finalement" | "pour" | "erreur"
            | "correction" | "je" | "voulais" | "dire" | "parle" | "parlais" | "de" | "des"
            | "c" | "est" | "etais" | "veux" | "disais" | "a" | "propos" | "alors" | "bref"
            | "merci" | "reprenons" | "concerne" | "concernant" | "reviens" | "sur" | "donc"
            | "bien" | "celle" | "celui" | "du" | "la" | "le" | "l" | "les" | "ma" | "mon"
            | "mes" | "d" | "corrige" | "rectifie" => {}
            _ => break,
        }
        n = rest;
    }
    n = n
        .trim_end_matches(" s il te plait")
        .trim_end_matches(" s il vous plait")
        .trim_end_matches(" en fait")
        .trim_end_matches(" plutot")
        .trim_end_matches(" pardon");
    let other = n == "autre";
    let ordinal = ordinal(n);
    let keys = links::terms(n);
    if (!other && ordinal.is_none() && keys.is_empty())
        || n.split_whitespace().any(|s| {
            matches!(
                s,
                "pas"
                    | "jamais"
                    | "ne"
                    | "non"
                    | "ai"
                    | "est"
                    | "suis"
                    | "as"
                    | "tu"
                    | "il"
                    | "elle"
                    | "oui"
                    | "aucune"
            )
        })
    {
        return None;
    }
    Some(Cue {
        repair,
        exclude,
        other,
        ordinal,
        keys,
    })
}

fn open(v: &View<'_>, ideas: &mut Vec<Idea>) {
    let t = &v.now;
    let base = if let Some(p) = memory::move_prop(t) {
        Idea::new("mem_move", Mode::Revise, None, 16)
            .slot("variable", "affected")
            .slot("entity", p.subject)
            .slot("place", p.object)
    } else if memory::place_request(t, v.memory) && memory::where_about(t) {
        Idea::new("mem_place", Mode::Read, None, 14).slot("variable", "place")
    } else {
        return;
    };
    let forms = memory::bind(v, &base);
    if !(2..=LIMIT).contains(&forms.len())
        || forms
            .iter()
            .any(|i| i.kind != base.kind || i.get("version").is_none())
    {
        return;
    }
    // A strict lexical match already has priority in the existing binder.
    if forms
        .iter()
        .filter(|i| i.signals.contains(&("full_name", 1)))
        .count()
        == 1
    {
        return;
    }
    let versions = forms
        .iter()
        .filter_map(|i| i.get("version"))
        .collect::<Vec<_>>();
    let candidates = versions.join(",");
    ideas.push(
        base.slot("variable", "referent")
            .slot("versions", &candidates)
            .slot("eligible", candidates),
    );
    ideas.push(Idea::new("mem_no_place", Mode::Abstain, None, 2));
}

struct Candidate {
    idea: Idea,
    names: Vec<String>,
}
fn interpret(v: &mut View<'_>, records: &[Record], t: &Thread<'_>, cue: &Cue) -> Option<Candidate> {
    let set = t.choice;
    if set.selected.is_some() && (set.movement || !cue.repair && !cue.other) {
        return None;
    }
    if cue.other && (set.selected.is_none() || cue.exclude) {
        return None;
    }
    let first = &records[t.root];
    let mut eligible = vec![];
    let mut active = vec![];
    let mut names = vec![];
    let mut matched = false;
    let mut stale = false;
    let domain = if cue.repair || cue.other {
        &set.versions
    } else {
        &set.eligible
    };
    for id in &set.versions {
        let old = observation(records, id)?;
        let mut current = v
            .memory
            .obs
            .iter()
            .filter(|(_, p, b)| *b && p.subject == old.subject && p.predicate == old.predicate);
        let (live, _, _) = current.next()?;
        if current.next().is_some() {
            return None;
        }
        active.push(live.as_str());
        if !domain.contains(id) {
            continue;
        }
        let pos = domain.iter().position(|e| e == id)?;
        let hit = if let Some(index) = cue.ordinal {
            if index == usize::MAX {
                pos + 1 == domain.len()
            } else {
                index == pos
            }
        } else if cue.other {
            set.selected.as_ref() != Some(id)
        } else {
            cue.keys
                .is_subset(&links::terms(&canonical_subject(&old.subject)))
        };
        matched |= hit;
        if hit != cue.exclude {
            stale |= set.movement && id != live;
            eligible.push(id.as_str());
            names.push(hypotheses::frames::shift(&old.subject));
        }
    }
    if !matched || eligible.is_empty() || eligible.len() == domain.len() && set.selected.is_none() {
        return None;
    }
    let src = prior(v, first)?;
    let parent = prior(v, &records[t.latest])?;
    // A negative cue may disambiguate a read, never authorize a delayed
    // destructive update without naming its target explicitly.
    let mut i = if set.movement {
        let p = memory::move_prop(&v.prior[src])?;
        if stale || cue.exclude || cue.other || v.now.question {
            Idea::new("pending_check", Mode::Ask, Some(src), 24).slot("object", join(&names, "ou"))
        } else {
            Idea::new("mem_move", Mode::Revise, Some(src), 22).slot("place", p.object)
        }
    } else {
        Idea::new("mem_place", Mode::Read, Some(src), 22)
    };
    i = i
        .via(parent)
        .slot("root", &first.digest)
        .slot("versions", set.versions.join(","))
        .slot("eligible", eligible.join(","))
        .slot("active", active.join(","));
    if i.kind != "pending_check" {
        i = i.slot("variable", "referent")
    }
    Some(Candidate { idea: i, names })
}

pub(super) fn expand(v: &mut View<'_>, records: &[Record], out: &mut Vec<Idea>) {
    let start = out.len();
    open(v, out);
    if out.len() > start {
        return;
    }
    let Some(cue) = cue(&v.now) else { return };
    let mut candidates = vec![];
    let mut seen = BTreeSet::new();
    for t in threads(records) {
        if !seen.insert((t.choice.movement, t.choice.versions.clone())) {
            continue;
        }
        if let Some(r) = interpret(v, records, &t, &cue) {
            candidates.push(r)
        }
    }
    if let Some(c) = actor_reading(v, records, &cue) {
        candidates.push(c)
    }
    // A competing local operation can also consume this short answer.
    // Avoid a delayed write or a second implicit selection. Compare the
    // domains themselves before ranking a completion within a domain.
    if !candidates.is_empty()
        && out.iter().any(|i| {
            matches!(i.mode, Mode::Revise | Mode::Tell)
                && (i.kind.starts_with("task_")
                    || i.kind.starts_with("mem_choice_")
                    || i.kind == "social_name_repair")
        })
    {
        let mut ask = Idea::new("pending_conflict", Mode::Ask, None, 40).slot(
            "objects",
            join(
                &candidates
                    .iter()
                    .flat_map(|c| c.names.iter().cloned())
                    .collect::<Vec<_>>(),
                "ou",
            ),
        );
        for i in out.iter().chain(candidates.iter().map(|c| &c.idea)) {
            for &j in &i.support {
                ask = ask.via(j)
            }
        }
        out.push(ask)
    } else if candidates.len() > 1 {
        let subjects = candidates
            .iter()
            .map(|r| join(&r.names, "ou"))
            .collect::<Vec<_>>();
        let mut ask =
            Idea::new("pending_scope", Mode::Ask, None, 30).slot("objects", join(&subjects, "ou"));
        for c in &candidates {
            for &j in &c.idea.support {
                ask = ask.via(j)
            }
        }
        out.push(ask)
    }
    out.extend(candidates.into_iter().map(|c| c.idea));
}

pub(super) fn bind(v: &View<'_>, idea: &Idea) -> Vec<Idea> {
    let Some(all) = idea.get("versions") else {
        return vec![];
    };
    let Some(eligible) = idea.get("eligible") else {
        return vec![];
    };
    let mut rows = vec![];
    for (id, active) in all
        .split(',')
        .zip(idea.get("active").unwrap_or(all).split(','))
    {
        let Some((_, p, _)) = v.memory.obs.iter().find(|(key, _, _)| key == active) else {
            return vec![];
        };
        let mut row = idea
            .clone()
            .slot("candidate", id)
            .slot("entity", &p.subject);
        if idea.kind == "pending_actor" {
            if Some(field(&p.predicate)) != idea.get("predicate") {
                return vec![];
            }
            row = row.slot("actor_event", active).slot(
                "statement",
                hypotheses::frames::statement(p, true, v.memory),
            );
        } else {
            row = row.slot("version", active);
        }
        if !eligible.split(',').any(|s| s == id) {
            row = row.slot("incompatible", "incompatible_argument")
        }
        if idea.kind == "mem_place" {
            row = row
                .slot("place", &p.object)
                .slot("answer", normal(&p.object))
        }
        rows.push(row)
    }
    rows
}

pub(super) fn state(trace: &Value) -> Option<Choice> {
    let k = trace["selection"]["selected"].as_u64()? as usize;
    let form = &trace["readings"][k];
    let roles = &form["roles"];
    if roles["variable"] != "referent" {
        return None;
    }
    let outcome = &trace["conclusion"];
    if !outcome["roles"]["consensus"].is_null() {
        return None;
    }
    let versions = roles["versions"]
        .as_str()?
        .split(',')
        .map(String::from)
        .collect();
    let eligible = roles["eligible"]
        .as_str()?
        .split(',')
        .map(String::from)
        .collect();
    let selected = outcome["roles"]["candidate"].as_str().map(String::from);
    Some(Choice {
        version: 1,
        root: roles["root"].as_str().map(String::from),
        movement: form["operation"] == "mem_move",
        versions,
        eligible,
        selected,
    })
}

pub(super) fn render(i: &Idea) -> Option<String> {
    match i.kind {
        "pending_actor" => Some(i.get("statement")?.into()),
        "pending_detail" => Some(format!(
            "Il y en a {}. Quel détail permet de les distinguer ?",
            i.get("count")?
        )),
        "pending_conflict" => Some(format!(
            "Est-ce que tu parles de {} ou de l’autre choix en cours ?",
            i.get("objects")?
        )),
        "pending_scope" => Some(format!("Tu parles de {} ?", i.get("objects")?)),
        "pending_check" => Some(format!(
            "Où faut-il placer {} maintenant ?",
            i.get("object")?
        )),
        _ => None,
    }
}

// Preserve presentation order for ordinal replies. If the names are too
// long to display together ask for an identifying detail without discarding
// alternatives. All the version ids still participate in the next turn.
pub(super) fn ask(best: &[&Idea]) -> Option<Idea> {
    let names = best
        .iter()
        .filter_map(|i| i.get("entity"))
        .map(hypotheses::frames::shift)
        .collect::<Vec<_>>();
    if names.len() != best.len() || names.len() < 2 {
        return None;
    }
    let label = join(&names, "ou");
    let mut ask = Idea::new("resolve_role", Mode::Ask, None, 1)
        .slot("role", "entity")
        .slot("alternatives", label);
    if ask.get("alternatives")?.len() > 375 {
        ask.kind = "pending_detail";
        ask = ask.slot("count", names.len());
    }
    for i in best {
        for &k in &i.support {
            ask = ask.via(k)
        }
    }
    Some(ask)
}

/// A read-only bridge to the already authenticated v1/v3 actor questions.
/// Keep their original names and presentation order. The query determines
/// the predicate, never the latest aside. A correction targets the binding,
/// not an observation (e.g. interpreting a first name as a new hometown).
fn actor_reading(v: &mut View<'_>, records: &[Record], cue: &Cue) -> Option<Candidate> {
    if v.now.question || !(cue.repair || cue.other || cue.ordinal.is_some() || cue.exclude) {
        return None;
    }
    let mut previous = None;
    let last = records.last()?;
    for (j, r) in records.iter().enumerate().rev() {
        if last.seq.saturating_sub(r.seq) >= 32 || j == 0 {
            break;
        }
        let Event::Episode {
            act,
            focus,
            reading,
            ..
        } = &r.body
        else {
            continue;
        };
        if act == "context_shift" {
            break;
        }
        if act == "grounding_v3_resumed"
            || act == "grounding_recall"
            || reading
                .as_ref()
                .is_some_and(|s| s.operation == "pending_actor")
        {
            if previous.is_none() {
                previous = Some((r, focus.as_ref()?));
            }
            continue;
        }
        let Event::OpenQuestion { topic, source } = &records[j - 1].body else {
            continue;
        };
        if !matches!(act.as_str(), "grounding_v3_ask" | "grounding_ask")
            || !question_text(source)
            || r.seq != records[j - 1].seq + 1
        {
            return None;
        }
        let n = normal(source);
        let mut keys = fields(&n);
        if has(
            &n.split_whitespace().collect::<Vec<_>>(),
            &["naissance", "nee", "ne"],
        ) {
            keys.insert("birth");
        }
        if keys.len() != 1
            || n.split_whitespace().any(|w| {
                matches!(
                    w,
                    "avant" | "origine" | "initialement" | "autrefois" | "auparavant"
                )
            })
        {
            return None;
        }
        let kind = keys.pop_first()?;
        if previous.is_some_and(|(_, p)| field(&p.predicate) != kind)
            || (cue.other && previous.is_none())
        {
            return None;
        }
        let order = topic
            .split(" ou ")
            .flat_map(|s| s.split(", "))
            .collect::<Vec<_>>();
        if !(2..=6).contains(&order.len()) {
            return None;
        }
        let mut all = vec![];
        let mut eligible = vec![];
        let mut names = vec![];
        let mut hit_any = false;
        for (k, name) in order.iter().enumerate() {
            let mut rows = v.memory.obs.iter().filter(|(_, p, b)| {
                *b && field(&p.predicate) == kind && display_name(v.memory, &p.subject) == *name
            });
            let (id, p, _) = rows.next()?;
            if rows.next().is_some() {
                return None;
            }
            all.push(id.as_str());
            let hit = if let Some(index) = cue.ordinal {
                index == k || index == usize::MAX && k + 1 == order.len()
            } else if cue.other {
                previous?.1.subject != p.subject
            } else {
                labels(v.memory, &p.subject)
                    .iter()
                    .any(|s| links::terms(s) == cue.keys)
            };
            hit_any |= hit;
            if hit != cue.exclude {
                eligible.push(id.as_str());
                names.push(name.to_string());
            }
        }
        if !hit_any || eligible.is_empty() || eligible.len() == all.len() {
            return None;
        }
        let mut idea = Idea::new("pending_actor", Mode::Read, Some(prior(v, r)?), 21)
            .slot("variable", "actor_reference")
            .slot("predicate", kind)
            .slot("versions", all.join(","))
            .slot("eligible", eligible.join(","))
            .slot("question", &records[j - 1].digest);
        if let Some((parent, _)) = previous {
            idea = idea.via(prior(v, parent)?)
        }
        return Some(Candidate { idea, names });
    }
    None
}

pub(super) fn project_actor(v: &View<'_>, idea: &Idea, plan: &mut Plan) -> Option<()> {
    if idea.kind != "pending_actor" {
        return Some(());
    }
    let fact = v
        .memory
        .obs
        .iter()
        .find(|f| Some(f.0.as_str()) == idea.get("actor_event"))?;
    plan.focus = Some(fact.1.clone());
    plan.proof["evidence"] = proof_for(v.memory, fact)?;
    plan.proof["basis"] = json!("speaker_declaration");
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rehashing_cannot_relabel_the_winning_operation_or_prune_its_siblings() -> Result<()> {
        let mut state = json!({"records":[]});
        for text in [
            "Ma valise rouge est chez Léa.",
            "Ma valise verte est chez Max.",
            "Où est ma valise ?",
        ] {
            state = turn(&json!({"op":"turn","records":state["records"],"text":text}))?;
        }
        let stored: Vec<Record> = serde_json::from_value(state["records"].clone()).unwrap();
        verify(&stored)?;
        for prune in [true, false] {
            let mut records = stored.clone();
            let last = records.last_mut().unwrap();
            let Event::Episode {
                reading: Some(meta),
                ..
            } = &mut last.body
            else {
                panic!()
            };
            if prune {
                meta.choice.as_mut().unwrap().eligible.pop();
            } else {
                meta.parent = "social_name_repair".into();
            }
            *last = record(last.seq, last.previous.clone(), last.body.clone())?;
            assert!(verify(&records).is_err());
        }
        Ok(())
    }
}
