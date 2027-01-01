//! Resolve contrastive nouns jointly. A clause cannot silently take the
//! object of a sibling clause. Membership, focus and attributes all have
//! distinct provenance; only selected, replayed speaker episodes contribute.
use super::*;
mod spans;
use spans::Edit;

struct Attribute {
    source: usize,
    value: String,
}
struct Member {
    label: String,
    attributes: BTreeMap<String, Attribute>,
}
struct Group {
    root: usize,
    class: String,
    members: Vec<Member>,
    focus: Option<(usize, usize)>,
}

fn key(indices: &[usize]) -> String {
    indices
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join("_")
}

impl Group {
    fn project(v: &View<'_>, root: usize) -> Option<Self> {
        let t = &v.prior[root];
        let (class, names) = spans::group(t)?;
        let mut group = Self {
            root,
            class,
            members: names
                .into_iter()
                .map(|label| Member {
                    label,
                    attributes: BTreeMap::new(),
                })
                .collect(),
            focus: None,
        };
        // Apply only the mapping that survived descent. A failed
        // alternative or a clarification has no authority to alter it.
        for (index, previous) in v.prior[..root].iter().enumerate().rev() {
            if previous.target.as_ref() != Some(&t.id)
                || !matches!(
                    previous.operation.as_str(),
                    "entity_assign" | "entity_substitute" | "entity_complete" | "entity_read"
                )
            {
                continue;
            }
            let positions = previous
                .key
                .as_ref()?
                .split('_')
                .map(|s| s.parse::<usize>().ok())
                .collect::<Option<Vec<_>>>()?;
            group.focus = match &positions[..] {
                [k] => Some((index, *k)),
                _ => None,
            };
            if previous.operation == "entity_read" {
                continue;
            }
            let edits = if previous.operation == "entity_complete" {
                let question = last_question(&v.prior[index + 1..], "entity_ask_edit")?;
                spans::edit(&v.prior[index + 1 + question])?
            } else {
                spans::edit(previous)?
            }
            .values();
            if positions.len() != edits.len() {
                return None;
            }
            for (k, (predicate, value)) in positions.into_iter().zip(edits) {
                group.members.get_mut(k)?.attributes.insert(
                    predicate,
                    Attribute {
                        source: index,
                        value,
                    },
                );
            }
        }
        Some(group)
    }

    fn class_name(&self) -> String {
        normal(&self.class).trim_end_matches('s').to_owned()
    }
    fn reference(&self, n: &str, k: usize) -> bool {
        let name = canonical_subject(&self.members[k].label);
        if n == "autre" {
            return self.focus.is_some_and(|(_, selected)| selected != k);
        }
        if let Some(position) = pending::ordinal(n) {
            return position.min(self.members.len() - 1) == k
                && (position == usize::MAX || position < self.members.len());
        }
        n == name || n == format!("{} {name}", self.class_name())
    }

    fn form(&self, v: &View<'_>, idea: &Idea, positions: &[usize]) -> Idea {
        let mut row = idea
            .clone()
            .via(self.root)
            .slot("target", &v.prior[self.root].id)
            .slot("key", key(positions))
            .slot("class", &self.class);
        row.origin = Some(self.root);
        let labels = positions
            .iter()
            .map(|k| self.members[*k].label.clone())
            .collect::<Vec<_>>();
        row = row.slot("entity", join(&labels, "et"));
        row
    }
}

impl Edit {
    fn values(&self) -> Vec<(String, String)> {
        match self {
            Edit::Assign(props) => props
                .iter()
                .map(|p| (p.predicate.clone(), p.object.clone()))
                .collect(),
            Edit::Substitute { instead, .. } => vec![("a".into(), instead.clone())],
        }
    }

    fn row(&self, group: &Group, v: &View<'_>, idea: &Idea, positions: &[usize]) -> Idea {
        let mut r = group.form(v, idea, positions);
        let mut prior = None;
        let mut roles = vec![];
        for (j, (predicate, value)) in self.values().into_iter().enumerate() {
            let k = positions[j];
            let member = &group.members[k];
            let existing = member.attributes.get(&predicate);
            match self {
                Edit::Assign(props) => {
                    let reference = canonical_subject(&props[j].subject);
                    if !group.reference(&reference, k) {
                        r = r.slot("incompatible", "wrong_member");
                    }
                    if let Some((source, _)) = group.focus.filter(|_| reference == "autre") {
                        r = r.via(source);
                    }
                    if existing.is_some_and(|a| normal(&a.value) != normal(&value))
                        && !v.now.has(&[
                            "finalement",
                            "en fait",
                            "non",
                            "erreur",
                            "corrige",
                            "correction",
                            "plutot",
                            "desormais",
                            "maintenant",
                            "pardon",
                            "rectifie",
                        ])
                    {
                        // Two possessions are not logically exclusive.
                        r = r.slot("incompatible", "not_a_replacement");
                    }
                }
                Edit::Substitute { rejected, .. } => {
                    r = r.slot("rejected", rejected);
                    if existing.is_none_or(|a| canonical_subject(&a.value) != *rejected) {
                        r = r.slot("incompatible", "different_current_value");
                    }
                }
            }
            if let Some(old) = existing {
                r = r.via(old.source);
                if prior.replace(old.source).is_some_and(|s| s != old.source) {
                    r = r.slot("incompatible", "several_predecessors");
                }
            }
            roles.push((predicate, value));
        }
        if let Some(index) = prior {
            r.mode = Mode::Revise;
            r = r.slot("predecessor", &v.prior[index].id);
        }
        r.slot("attributes", json!(roles))
    }

    fn assignments(&self, group: &Group, v: &View<'_>, i: &Idea) -> Vec<Idea> {
        // Bound the permutations before solving; never truncate a domain.
        let mut layouts = vec![vec![]];
        for _ in self.values() {
            let mut next = vec![];
            for prefix in layouts {
                for k in 0..group.members.len() {
                    if !prefix.contains(&k) {
                        let mut row = prefix.clone();
                        row.push(k);
                        next.push(row);
                    }
                }
            }
            layouts = next;
        }
        layouts
            .iter()
            .map(|layout| self.row(group, v, i, layout))
            .collect()
    }
}

/// A nominal head may stand for a longer described object. A different
/// modifier is not evidence that the object is the same.
fn identifies(t: &Turn, value: &str) -> bool {
    let key = canonical_subject(value);
    if t.has(&[&key]) {
        return true;
    }
    let Some((head, _)) = key.split_once(' ') else {
        return false;
    };
    if !t.has(&[head]) || head.len() < 3 {
        return false;
    }
    t.n.split_whitespace()
        .skip_while(|w| *w != head)
        .nth(1)
        .is_none_or(|w| matches!(w, "c" | "est" | "sur" | "il" | "elle" | "et" | "deja"))
}

pub(super) fn predicate_for(t: &Turn) -> Option<&'static str> {
    if t.has(&["poids", "pese", "kilos", "kg"]) {
        Some("pèse")
    } else if t.has(&["prix", "coute", "euros"]) {
        Some("coûte")
    } else if t.has(&["mesure", "longueur", "hauteur"]) {
        Some("mesure")
    } else if t.has(&[
        "a quoi",
        "ont quoi",
        "qu il a",
        "qu elle a",
        "dedans",
        "dessus",
    ]) {
        Some("a")
    } else {
        None
    }
}

// Ordinals in an answer index the alternatives actually presented,
// which can be a strict subset of the original group.
fn offered(question: &Turn, row: &Idea, position: Option<usize>) -> bool {
    question.domain.iter().enumerate().any(|(idx, b)| {
        position.is_none_or(|p| {
            if p == usize::MAX {
                idx + 1 == question.domain.len()
            } else {
                idx == p
            }
        }) && Some(b.target.as_str()) == row.get("target")
            && b.key.as_deref() == row.get("key")
            && b.predecessor.as_deref() == row.get("predecessor")
    })
}

fn last_question(prior: &[Turn], operation: &str) -> Option<usize> {
    let pos = prior
        .iter()
        .position(|t| t.operation.starts_with("entity_") || t.act.ends_with("_ask"))?;
    (prior[pos].operation == operation).then_some(pos)
}

fn request<'a>(v: &'a View<'_>, idea: &Idea) -> Option<(&'a Turn, Option<usize>)> {
    if idea.kind == "entity_complete" {
        let q = last_question(&v.prior, "entity_ask_edit")?;
        Some((&v.prior[q], Some(q)))
    } else {
        Some((&v.now, None))
    }
}

impl Group {
    fn read(&self, v: &View<'_>, idea: &Idea) -> Vec<Idea> {
        let t = &v.now;
        let follow = if !t.question {
            last_question(&v.prior, "entity_ask")
        } else {
            None
        };
        let request = follow.map_or(t, |k| &v.prior[k]);
        let wanted = predicate_for(request);
        let class = self.class_name();
        let other = t.has(&["l autre"]);
        let position = t.n.split_whitespace().find_map(pending::ordinal);
        let named = self
            .members
            .iter()
            .any(|m| t.has(&[&canonical_subject(&m.label)]));
        let by_name = t.has(&[&class, &normal(&self.class)]);
        // A shared adjective alone must not outrank a complete noun
        // phrase, even if the other group was introduced more recently.
        if !by_name
            && v.prior
                .iter()
                .filter(|p| p.operation == "entity_group")
                .filter_map(spans::group)
                .any(|(class, _)| {
                    let word = normal(&class);
                    t.has(&[&word, word.trim_end_matches('s')])
                })
        {
            return vec![];
        }
        let inverse = request.has(&[
            "lequel", "laquelle", "quel", "quelle", "couleur", "celui", "celle", "qui a", "avec",
        ]) && !request.has(&["quoi", "combien"]);
        let by_value = self
            .members
            .iter()
            .any(|m| m.attributes.values().any(|a| identifies(request, &a.value)));
        if !named && !by_name && !by_value && !other && position.is_none()
            || t.has(&["combien"]) && wanted.is_none()
        {
            return vec![];
        }
        if inverse && !by_value && wanted.is_none() {
            return vec![];
        }
        if other && self.focus.is_none() {
            return vec![];
        }
        let mut forms = vec![];
        for (k, member) in self.members.iter().enumerate() {
            let mut r = self.form(v, idea, &[k]);
            if named && !t.has(&[&canonical_subject(&member.label)])
                || follow.is_none()
                    && position.is_some_and(|p| {
                        k != if p == usize::MAX {
                            self.members.len() - 1
                        } else {
                            p
                        }
                    })
            {
                r = r.slot("incompatible", "wrong_label");
            }
            if let Some((idx, selected)) = self.focus.filter(|_| other) {
                r = r.via(idx);
                if selected == k {
                    r = r.slot("incompatible", "excluded_focus");
                }
            }
            let mut attrs = member.attributes.iter().filter(|(predicate, a)| {
                wanted.is_none_or(|w| predicate.as_str() == w)
                    && (!by_value || identifies(request, &a.value))
            });
            if let Some((verb, a)) = attrs.next() {
                r = r
                    .slot("predicate", verb)
                    .slot("object", &a.value)
                    .slot("predecessor", &v.prior[a.source].id)
                    .via(a.source);
                let cue = canonical_subject(&a.value);
                if by_value && request.has(&[&cue]) {
                    r = r.signal(
                        "specificity",
                        cue.split_whitespace().count().saturating_sub(1) as i64,
                    );
                }
                if attrs.next().is_some() {
                    r = r.slot("incompatible", "unclear_relation");
                }
            } else if by_value {
                r = r.slot("incompatible", "other_value");
            } else {
                r.mode = Mode::Abstain;
                r.kind = "entity_unknown";
            }
            if let Some(q) = follow {
                r = r.via(q);
                if !offered(request, &r, position) {
                    r = r.slot("incompatible", "outside_question");
                }
            }
            forms.push(r);
        }
        forms
    }
}

pub(super) fn extend(v: &View<'_>, out: &mut Vec<Idea>) {
    let t = &v.now;
    if let Some((class, names)) = spans::group(t) {
        out.push(
            Idea::new("entity_group", Mode::Tell, None, 17)
                .slot("class", class)
                .slot("members", join(&names, "et")),
        );
        return;
    }
    if !v.prior.iter().any(|p| p.operation == "entity_group")
        || t.has(&[
            "si",
            "pourquoi",
            "pas",
            "sans",
            "ou",
            "jamais",
            "avant",
            "hier",
            "la semaine",
            "etait",
            "avait",
            "plutot que",
            "combien de",
        ])
    {
        return;
    }
    let (kind, mode) = if t.question {
        if !(predicate_for(t).is_some()
            || t.has(&[
                "quoi", "quel", "quelle", "lequel", "laquelle", "combien", "autre", "pese",
                "coute", "mesure",
            ])
            || t.n.starts_with("et ") && t.n.split_whitespace().count() <= 5)
        {
            return;
        }
        ("entity_read", Mode::Read)
    } else if let Some(edit) = spans::edit(t) {
        match edit {
            Edit::Assign(_) => ("entity_assign", Mode::Tell),
            Edit::Substitute { .. } => ("entity_substitute", Mode::Revise),
        }
    } else if last_question(&v.prior, "entity_ask_edit").is_some()
        && t.n.split_whitespace().count() <= 4
    {
        ("entity_complete", Mode::Revise)
    } else if last_question(&v.prior, "entity_ask").is_some()
        && t.n.split_whitespace().count() <= 4
        && !t.has(&["je", "tu", "il", "on", "elle", "non"])
    {
        ("entity_read", Mode::Read)
    } else {
        return;
    };
    out.push(Idea::new(kind, mode, None, 17).slot("variable", "entity"));
}

pub(super) fn bind(v: &View<'_>, idea: &Idea) -> Vec<Idea> {
    let Some((source, follow)) = request(v, idea) else {
        return vec![];
    };
    let edit = spans::edit(source);
    let mut forms = vec![];
    for (root, _) in v
        .prior
        .iter()
        .enumerate()
        .filter(|(_, t)| t.operation == "entity_group")
    {
        let Some(g) = Group::project(v, root) else {
            return vec![];
        };
        let mut candidates = if idea.kind == "entity_read" {
            g.read(v, idea)
        } else if let Some(edits) = &edit {
            edits.assignments(&g, v, idea)
        } else {
            return vec![];
        };
        // A clarification may restrict the opening domain, never add
        // a newly salient entity or bind a different property version.
        if let Some(q) = follow {
            let cue = canonical_subject(&v.now.text);
            candidates = candidates
                .into_iter()
                .map(|r| {
                    let mut row = r.via(q);
                    let named = row
                        .get("key")
                        .and_then(|k| k.parse::<usize>().ok())
                        .is_some_and(|k| g.reference(&cue, k));
                    let position = pending::ordinal(&cue);
                    if (position.is_none() && !named) || !offered(source, &row, position) {
                        row = row.slot("incompatible", "outside_edit_domain");
                    }
                    row
                })
                .collect();
        }
        if candidates.iter().any(|i| i.get("incompatible").is_none()) {
            forms.append(&mut candidates);
        }
        if forms.len() > 24 {
            return vec![];
        }
    }
    forms
}

pub(super) fn clarify(best: &[&Idea]) -> Option<Idea> {
    let operation = if best.iter().all(|i| i.kind == "entity_substitute") {
        "entity_ask_edit"
    } else if best
        .iter()
        .all(|i| matches!(i.mode, Mode::Read | Mode::Abstain))
    {
        "entity_ask"
    } else {
        return Some(Idea::new("entity_repeat", Mode::Ask, None, 1));
    };
    let mut q = Idea::new(operation, Mode::Ask, None, 1);
    let qualify = best
        .iter()
        .filter_map(|i| i.get("entity"))
        .collect::<BTreeSet<_>>()
        .len()
        != best.len();
    let mut labels = vec![];
    for i in best {
        for s in &i.support {
            q = q.via(*s);
        }
        let name = i.get("entity")?;
        let label = match name.split_once(' ') {
            Some((article, modifier)) if qualify => {
                let noun = i.get("class")?.trim_end_matches('s');
                format!("{article} {noun} {modifier}")
            }
            _ => name.to_owned(),
        };
        if labels.contains(&label) {
            return Some(Idea::new("entity_repeat", Mode::Ask, None, 1));
        }
        labels.push(label);
    }
    Some(q.slot("alternatives", join(&labels, "ou")))
}

pub(super) fn render(v: &View<'_>, i: &Idea) -> Option<String> {
    let sentence = |name: &str, verb: &str, value: &str| {
        phrase(
            &Prop {
                subject: name.into(),
                predicate: verb.into(),
                object: hypotheses::frames::shift(value),
            },
            true,
        )
    };
    Some(match i.kind {
        "entity_group" => format!("D’accord, on a donc {}.", i.get("members")?),
        "entity_read" => sentence(i.get("entity")?, i.get("predicate")?, i.get("object")?),
        "entity_unknown" => format!("Pour {}, je n’ai pas cette précision.", i.get("entity")?),
        "entity_repeat" => {
            "Peux-tu préciser de quel objet il s’agit et ce qu’il faut retenir pour lui ?".into()
        }
        "entity_ask" => format!("Tu veux dire {} ?", i.get("alternatives")?),
        "entity_ask_edit" => format!("La correction concerne {} ?", i.get("alternatives")?),
        "entity_assign" | "entity_substitute" | "entity_complete" => {
            let (_, members) = spans::group(v.prior.get(i.origin?)?)?;
            let edit = spans::edit(request(v, i)?.0)?;
            let phrases = i
                .get("key")?
                .split('_')
                .zip(edit.values())
                .map(|(key, (verb, value))| {
                    let member = members.get(key.parse::<usize>().ok()?)?;
                    Some(sentence(member, &verb, &value))
                })
                .collect::<Option<Vec<_>>>()?;
            phrases.join(" ")
        }
        _ => return None,
    })
}
