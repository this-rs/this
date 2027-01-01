//! Extend directed edges to allocations. An actor can have several
//! objects and an object can have several actors. Neither is a global key.
use super::*;
use crate::cognitive_native::grounding::frontier::fragments::{Branch, Piece, pieces};

const OPEN: &str = "mem_allocation_open";
const EDIT: &str = "mem_allocation_edit";
const READ: &str = "mem_allocation_read";
const ASK: &str = "mem_allocation_ask";

pub(in crate::cognitive_native::grounding::frontier) fn cue(t: &Turn) -> bool {
    t.has(&[
        "apporte",
        "apportes",
        "apportera",
        "apporter",
        "amene",
        "emmene",
        "emporte",
        "ramene",
        "joue",
        "jouent",
        "interprete",
        "jouera",
        "role",
        "roles",
        "distribution",
        "repartition",
        "remplace",
        "charge",
        "occupe",
        "a la place de",
    ])
}
fn nominal(s: &str) -> bool {
    let n = normal(s);
    s.len()<=72 && !s.contains(['?','.',',',':',';','!']) && !s.contains(char::is_numeric)
        && re(r"^(?:(?:les|le|la|l|un|une|des|du|de|ma|mon|mes|son|sa|ses) )[\p{L}]+(?: [\p{L}]+){0,4}$").is_match(&n)
        && !re(r"\b(?:que|qui|qu|avant|si|je|elle|il|ou|chez|hier|demain|lundi|mardi|mercredi|jeudi|vendredi|samedi|dimanche|pour|par|avec|a|et|mais|finalement|plutot|aussi|autre|meme|place|reste|soir|matin|maintenant|alors)\b").is_match(&n)
}

fn speaker(s: &str) -> Option<String> {
    participant(s).filter(|a| {
        !matches!(
            normal(a).as_str(),
            "lui"
                | "elle"
                | "et"
                | "pour"
                | "en"
                | "au"
                | "de"
                | "le"
                | "la"
                | "les"
                | "qui"
                | "ici"
        )
    })
}
fn relation(s: &str, prior: Option<&'static str>) -> Option<Edge> {
    let s = tidy(s);
    let s=re(r"(?i)^(?:(?:et |non |finalement |en fait |plutôt |je corrige |correction |maintenant |désormais |en réalité )+)").replace(s,"");
    let c = re(r"(?i)^(?:c['’]est )?((?:(?:mon|ma) )?[\p{L}-]+)(?: qui)? (.+)$").captures(&s)?;
    let actor = speaker(&c[1])?;
    let verb=re(r"(?i)^(?:(?:va|vais|doit|dois) )?(?:(apporte[sz]?|apporter(?:a|ai)?|amène|emmène|emporte|ramène|amener|emporter)|(joue|jouera|jouer|interprète)) (?:finalement |plutôt |désormais )?").captures(&c[2]);
    let (role, obj) = match verb {
        Some(m) => (
            if m.get(1).is_some() {
                "carrier"
            } else {
                "cast"
            },
            &c[2][m.get(0)?.end()..],
        ),
        None => {
            if let Some(e) = assignment(&s, false).filter(|e| nominal(&e.object)) {
                return Some(e);
            }
            (prior?, &c[2])
        }
    };
    let (obj, old) = if let Some((new, name)) = obj.rsplit_once(" à la place de ") {
        (new, Some(speaker(name)?))
    } else {
        (obj, None)
    };
    if !nominal(obj) {
        return None;
    }
    let mut e = Edge::new(role, actor, obj, None)?;
    e.replaces = old;
    Some(e)
}

fn assignments(parts: &[Piece]) -> Vec<Edge> {
    let mut rows: Vec<Edge> = vec![];
    for p in parts {
        // Coordination propagates the role, never the subject.
        for clause in re(r"(?i)\s+et\s+").split(&p.turn.text) {
            let previous = rows.last().map(|e| e.role);
            if let Some(e) = relation(clause, previous) {
                rows.push(e)
            } else if previous.is_some() {
                return vec![];
            }
        }
    }
    rows
}

struct Slot {
    edge: Edge,
    index: usize,
    before: Vec<Edge>,
}

impl Slot {
    fn at(&self, t: &Turn) -> &Edge {
        if t.has(&["a l origine", "au debut", "initialement"]) {
            self.before.first().unwrap_or(&self.edge)
        } else if t.has(&["avant", "auparavant"]) {
            self.before.last().unwrap_or(&self.edge)
        } else {
            &self.edge
        }
    }
    fn key(&self) -> String {
        format!("allocation_{}", self.index)
    }
    fn captures(&self, t: &Turn, prior: &[Turn]) -> bool {
        let first = self.edge.parents[0];
        let last = *self.edge.parents.last().unwrap();
        t.target.as_ref() == Some(&prior[first].id)
            && t.predecessor.as_ref() == Some(&prior[last].id)
            && t.key.as_ref() == Some(&self.key())
    }
    fn bind(&self, v: &View<'_>, i: Idea) -> Idea {
        let first = self.edge.parents[0];
        let last = *self.edge.parents.last().unwrap();
        self.edge
            .insert(i)
            .slot("target", &v.prior[first].id)
            .slot("key", self.key())
            .slot("predecessor", &v.prior[last].id)
            .slot("before", line(&self.edge))
    }
}
fn line(e: &Edge) -> String {
    let item = shift(&e.object);
    match (e.actor.as_str(), e.role) {
        ("toi", "cast") => format!("tu joues {item}"),
        ("toi", "carrier") => format!("tu apportes {item}"),
        ("toi", _) => format!("{item} est à ta charge"),
        (a, "cast") => format!("{a} joue {item}"),
        (a, "carrier") => format!("{a} apporte {item}"),
        (a, _) => format!("{item} est à la charge de {a}"),
    }
}

fn history(prior: &[Turn]) -> Vec<Slot> {
    let mut slots: Vec<Slot> = vec![];
    for (j, t) in prior.iter().enumerate().rev() {
        if t.operation == OPEN {
            let Some(parts) = pieces(&t.text) else {
                continue;
            };
            for (index, mut edge) in assignments(&parts).into_iter().enumerate() {
                edge.parents.push(j);
                slots.push(Slot {
                    edge,
                    index,
                    before: vec![],
                })
            }
        } else if t.operation == EDIT {
            let Some(slot) = slots.iter_mut().find(|s| s.captures(t, prior)) else {
                continue;
            };
            if let Some(mut new) = replacement(t, &slot.edge) {
                new.parents.clone_from(&slot.edge.parents);
                new.parents.push(j);
                slot.before.push(std::mem::replace(&mut slot.edge, new));
            }
        }
    }
    slots
}

fn identifies(t: &Turn, e: &Edge) -> bool {
    if e.actor == "toi" {
        t.has(&["je", "j", "moi", "mon role", "ma part", "a moi"])
    } else {
        contains_term(&normal(&shift(&t.n)), &normal(&e.actor))
    }
}

fn replacement(t: &Turn, e: &Edge) -> Option<Edge> {
    if let Some(full) = relation(&t.text, None) {
        return Some(full);
    }
    // A copula alone never supplies a subject. Retain the former
    // endpoints only if another fragment provides the discriminator.
    let m = re(
        r"(?i)^(?:(?:en fait|finalement|maintenant|plutôt) )?(?:c['’]est |ce sera |plutôt )(.+)$",
    )
    .captures(tidy(&t.text))?;
    if !nominal(&m[1]) {
        return None;
    }
    Edge::new(e.role, e.actor.clone(), &m[1], None)
}

fn repair(t: &Turn) -> bool {
    t.has(&[
        "en fait",
        "finalement",
        "plutot",
        "corrige",
        "correction",
        "rectifie",
        "en realite",
        "maintenant",
        "trompe",
        "trompee",
        "a la place de",
        "erreur",
        "non",
        "changement",
    ])
}
fn revise(v: &View<'_>, parts: &[Piece], slots: &[Slot]) -> Option<Branch> {
    let mut forms = vec![];
    let mut value = None;
    for (n, p) in parts.iter().enumerate() {
        let q = &p.turn;
        // A sentence about another task cannot revise this edge.
        let adjacent = n
            .checked_sub(1)
            .map(|k| &parts[k].turn)
            .filter(|x| repair(x) && !cue(x) && !x.text.contains(char::is_numeric));
        if !repair(q) && adjacent.is_none() {
            continue;
        }
        let explicit = relation(&q.text, None);
        if slots.iter().all(|s| replacement(q, &s.edge).is_none()) {
            continue;
        }
        let locator = n
            .checked_sub(1)
            .map(|k| &parts[k])
            .filter(|x| x.turn.has(&["pour", "concernant", "role", "part", "choix"]));
        // A copula must be governed by the role, not just by a person's
        // name. Do not infer the predicate of an unrelated noun phrase.
        if explicit.is_none()
            && !locator.is_some_and(|x| {
                x.turn
                    .has(&["role", "apporte", "amene", "emporte", "distribution"])
            })
        {
            continue;
        }
        if value.replace(p.lo).is_some() {
            return Some(Branch::single(Idea::new(ASK, Mode::Ask, None, 18)));
        }
        for s in slots {
            let e = &s.edge;
            let proposed = replacement(q, e)?;
            let previous = proposed.replaces.as_ref().unwrap_or(&proposed.actor);
            let mut row = p
                .mark(s.bind(v, Idea::new(EDIT, Mode::Revise, None, 14)))
                .slot("variable", "allocation")
                .slot("line", line(&proposed));
            if let Some(addr) = locator {
                row = row
                    .slot("locator_start", addr.lo)
                    .slot("locator_end", addr.hi);
            }
            if e.role != proposed.role {
                row = row.slot("incompatible", "different_relation");
            } else if explicit.is_some() && e.actor != *previous
                || locator.is_some_and(|x| !identifies(&x.turn, e))
            {
                row = row.slot("incompatible", "different_actor");
            } else if proposed.replaces.is_some()
                && normal(object_label(&e.object)) != normal(object_label(&proposed.object))
            {
                row = row.slot("incompatible", "different_object");
            } else {
                row = row.signal("role_holder", 4);
            }
            forms.push(row)
        }
    }
    forms
        .iter()
        .any(|r| r.get("incompatible").is_none())
        .then(|| Branch {
            parent: Idea::new(EDIT, Mode::Revise, None, 18).slot("variable", "allocation"),
            forms,
        })
}

pub(in crate::cognitive_native::grounding::frontier) fn compose(
    v: &View<'_>,
    parts: &[Piece],
    out: &mut Vec<Branch>,
) {
    let t = &v.now;
    let live = v.prior.iter().any(|p| p.operation == OPEN);
    if !live && !cue(t) {
        return;
    }
    if t.question || t.has(&["resume", "redis", "rappelle", "recapitule"]) {
        if !live
            || t.has(&[
                "pourquoi",
                "comment",
                "quand",
                "ou",
                "combien",
                "pourrais",
                "peux",
                "donne moi une idee",
                "conseil",
            ])
        {
            return;
        }
        let slots = history(&v.prior);
        if slots.is_empty() || slots.len() > 8 {
            return;
        }
        let requested = if t.has(&["role", "roles", "joue", "jouait", "interprete"]) {
            Some("cast")
        } else if t.has(&["apporte", "amene", "apporter", "emporte", "apportait"]) {
            Some("carrier")
        } else {
            None
        };
        if requested.is_some_and(|r| slots.iter().all(|s| s.edge.role != r)) {
            return;
        }
        let who = slots.iter().any(|s| identifies(t, s.at(t)));
        let what = slots.iter().any(|s| matches_object(s.at(t), t));
        let list = t.has(&[
            "chacun",
            "tous",
            "les deux",
            "nos roles",
            "qui fait quoi",
            "qui apporte quoi",
            "repartition",
            "distribution",
            "qui joue quoi",
        ]);
        if list
            && slots.len() > 1
            && (!t.has(&["les deux"]) || slots.len() == 2)
            && !t.has(&["avant", "initialement"])
        {
            let mut i = Idea::new(READ, Mode::Read, None, 15);
            for s in &slots {
                for &j in &s.edge.parents {
                    i = i.via(j)
                }
            }
            out.push(Branch::single(i.slot(
                "line",
                join(
                    &slots.iter().map(|s| line(&s.edge)).collect::<Vec<_>>(),
                    "et",
                ),
            )));
            return;
        }
        if !(who || what)
            || !(cue(t)
                || t.has(&[
                    "quel", "qui", "quoi", "lequel", "mon role", "et moi", "rappelle", "avant",
                    "et pour",
                ]))
        {
            return;
        }
        let mut forms = vec![];
        for s in &slots {
            let e = s.at(t);
            let mut i = s
                .bind(v, Idea::new(READ, Mode::Read, None, 14))
                .slot("variable", "allocation");
            if who && !identifies(t, e) || what && !matches_object(e, t) {
                i = i.slot("incompatible", "different_endpoint")
            }
            if t.has(&[
                "avant",
                "a l origine",
                "initialement",
                "au debut",
                "auparavant",
            ]) {
                if !s.before.is_empty() {
                    i = i.slot("line", format!("Avant, {}", line(e)))
                } else {
                    i = i.slot("incompatible", "no_previous_value")
                }
            } else {
                i = i.slot("line", line(e))
            }
            forms.push(i)
        }
        if forms.iter().any(|i| i.get("incompatible").is_none()) {
            out.push(Branch {
                parent: Idea::new(READ, Mode::Read, None, 16).slot("variable", "allocation"),
                forms,
            });
        }
        return;
    }
    if !links::episode(t)
        || t.text.contains('?')
        || t.has(&[
            "pas",
            "ne",
            "ou",
            "jamais",
            "encore",
            "on dirait",
            "il faut",
            "peut",
            "pourrait",
            "doit",
            "dois",
            "essaie",
            "j espere",
            "a demande",
            "pense",
            "besoin",
            "va peut etre",
            "pouvait",
            "semble",
            "annule",
            "j aimerais",
            "sans",
            "dit",
            "demande",
            "a promis",
            "affirme",
            "incertain",
            "invitation",
            "exemple",
            "personne",
            "avant",
            "rien",
        ])
    {
        return;
    }
    let correction = repair(t);
    if live && correction {
        let slots = history(&v.prior);
        if parts.iter().any(|p| {
            p.turn
                .has(&["garde", "reste", "conserve", "aussi", "toujours", "encore"])
                && slots.iter().any(|s| matches_object(&s.edge, &p.turn))
        }) {
            out.push(Branch::single(Idea::new(
                "event_hold",
                Mode::Abstain,
                None,
                20,
            )));
            return;
        }
        if (1..=8).contains(&slots.len()) {
            out.extend(revise(v, parts, &slots))
        }
        return;
    }
    if correction || !cue(t) {
        return;
    }
    let rows = assignments(parts);
    if rows.is_empty()
        || rows.len() > 4
        || rows.iter().any(|e| e.replaces.is_some())
        || rows.iter().all(|e| e.role == "delegate")
    {
        return;
    }
    if rows.len() == 1
        && !live
        && rows[0].role == "cast"
        && !t.has(&["role", "piece", "scene", "spectacle", "theatre"])
    {
        return;
    }
    if rows.iter().any(|e| e.role != rows[0].role) {
        return;
    }
    if live {
        let earlier = history(&v.prior);
        if earlier.len() + rows.len() > 8 || earlier.iter().any(|s| s.edge.role != rows[0].role) {
            return;
        }
    }
    out.push(Branch::single(Idea::new(OPEN, Mode::Tell, None, 15).slot(
        "line",
        join(&rows.iter().map(line).collect::<Vec<_>>(), "et"),
    )))
}
pub(in crate::cognitive_native::grounding::frontier) fn clarify(rows: &[&Idea]) -> Option<Idea> {
    let mut q = Idea::new(ASK, Mode::Ask, None, 1);
    let mut labels = vec![];
    for row in rows {
        for &idx in &row.support {
            q = q.via(idx)
        }
        labels.push(row.get("before")?.to_owned());
    }
    Some(q.slot("alternatives", join(&labels, "ou")))
}
pub(super) fn render(i: &Idea) -> Option<String> {
    if i.kind == ASK {
        return Some(i.get("alternatives").map_or_else(
            || "Qu’est-ce qui change en premier ?".to_string(),
            |s| format!("Tu veux dire que {s} ?"),
        ));
    }
    Some(format!("{}.", cap(i.get("line")?)))
}
