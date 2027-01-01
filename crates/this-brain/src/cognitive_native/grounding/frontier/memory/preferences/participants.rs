//! Resolve the recipient before revising a local choice. The parent
//! projection owns the order, old values, cancellations and pending edits.
//! A role cue restricts the solver's domain, it never creates a new fact.
use super::*;
mod relations;

const EDIT: &str = "participant_edit";
const RECALL: &str = "participant_recall";
const LIST: &str = "participant_list";
const INTRODUCE: &str = "participant_introduce";
const UNKNOWN: &str = "participant_unknown";

fn possessive(s: &str) -> Option<String> {
    let n = normal(s);
    match n.as_str() {
        "la mienne" | "le mien" | "les miennes" | "les miens" | "ma commande" | "mon choix" => {
            Some("toi".into())
        }
        "la sienne" | "le sien" | "les siennes" | "les siens" | "sa commande" | "son choix" => {
            Some("lui".into())
        }
        _ => {
            let c = re(r"(?i)^(?:celui|celle|ceux|celles|(?:le|la) (?:choix|commande|part)) (?:de |d['’])(.+)$").captures(s)?;
            participant(&c[1])
        }
    }
}

// Read the holder of a choice, not necessarily the speaker performing
// the edit. Only an overt choice verb or a possessive replacement scopes
// a new nominal argument. Date and quantity revisions have other lenses.
fn change(t: &Turn) -> Option<Choice> {
    let raw = tidy(&t.text);
    let s = unmarked(
        re(r"(?i)^(?:merci|bon|alors)[ ,!]+")
            .find(raw)
            .map_or(raw, |m| &raw[m.end()..]),
    );
    let select = re(
        r"(?i)^(?:(?:je )?(?:change|remplace|modifie) )?(.+?)\s*(?:[,;:]| pour | par | contre )\s*(.+)$",
    );
    let (recipient, value) = select
        .captures(s)
        .and_then(|c| Some((Some(possessive(&c[1])?), c.get(2)?.as_str())))
        .unwrap_or((None, s));
    // A future action alone need not edit any local choice. In particular
    // “je vais prendre …” may introduce a completely different activity.
    if recipient.is_none()
        && !t.has(&[
            "plutot",
            "finalement",
            "en fait",
            "correction",
            "je corrige",
            "je rectifie",
            "au final",
        ])
    {
        return None;
    }
    let value = unmarked(value);
    let prospect = re(
        r"(?i)^(?:et )?((?:(?:mon|ma) )?[\p{L}-]+) (?:va(?:is)? (?:plutôt )?(?:prendre|choisir)|prendrai?|prends?|choisi[st]) (?:finalement |plutôt )?(.+)$",
    );
    if let Some(c) = prospect.captures(value) {
        let subject = participant(&c[1])?;
        if recipient
            .as_ref()
            .is_some_and(|p| subject != "toi" && !matches_actor(p, &subject))
        {
            return None;
        }
        let who = recipient.unwrap_or(subject);
        let object = &c[2];
        return (nominal(object) && !object.starts_with("en charge "))
            .then(|| Choice::new(who, object));
    }
    let body = re(r"(?i)^(?:ce (?:sera|serait) |c['’]est |pour )").replace(value, "");
    let who = recipient?;
    nominal(&body).then(|| Choice::new(who, &body))
}

fn contextual_edit(state: &Choices, t: &Turn) -> Option<Update> {
    if !links::episode(t)
        || blocked(t)
        || t.has(&[
            "pas",
            "ne",
            "jamais",
            "peut",
            "pourrait",
            "pense",
            "voudrais",
            "aurais",
            "peut etre",
            "exemple",
            "dirait",
            "hesite",
            "aucun",
            "annule",
            "annulation",
            "sans",
            "il parait",
            "selon",
            "objectif",
            "projet",
            "budget",
            "essaie",
            "soin de",
            "en charge",
        ])
    {
        return None;
    }
    let row = change(t)?;
    let choices = state
        .active
        .iter()
        .filter(|p| matches_actor(&p.actor, &row.actor))
        .map(|p| p.revised(&row.value))
        .collect::<Vec<_>>();
    Some(Update::Revision(choices))
}

// On reopening, an unrelated row which happens to have become the most
// recent one cannot replace the original event. Check both the root and
// the effective predecessor, even when two people share a single root.
fn links_to(prior: &[Turn], row: &Choice, t: &Turn) -> bool {
    let Some((&first, &last)) = row.evidence.first().zip(row.evidence.last()) else {
        return false;
    };
    t.target.as_ref() == Some(&prior[first].id)
        && t.predecessor.as_ref() == Some(&prior[last].id)
        && t.key.as_ref() == hash(&row.actor).ok().as_ref()
}
fn project(prior: &[Turn]) -> Choices {
    Choices::replay_with(prior, |state, t| {
        if t.parent == INTRODUCE && t.act == "grounding_v6_listen" {
            return state.update(t);
        }
        if t.parent != EDIT
            || !matches!(
                t.act.as_str(),
                "grounding_v6_ask"
                    | "grounding_v6_revise"
                    | "grounding_v7_revise"
                    | "grounding_v7_ask"
            )
        {
            return None;
        }
        let Update::Revision(edits) = contextual_edit(state, t).or_else(|| state.update(t))? else {
            return None;
        };
        match edits.as_slice() {
            [row]
                if matches!(
                    t.act.as_str(),
                    "grounding_v6_revise" | "grounding_v7_revise"
                ) && state
                    .active
                    .iter()
                    .any(|old| old.actor == row.actor && links_to(prior, old, t)) =>
            {
                Some(Update::Revision(edits))
            }
            [_, _, ..] if matches!(t.act.as_str(), "grounding_v6_ask" | "grounding_v7_ask") => {
                Some(Update::Revision(edits))
            }
            _ => None,
        }
    })
}

fn question(t: &Turn) -> Option<Request> {
    if !t.question && !t.has(&["redis", "rappelle", "recapitule", "resume", "redonne"]) {
        return None;
    }
    if t.has(&[
        "pourquoi",
        "combien",
        "prix",
        "coute",
        "ou",
        "quand",
        "pourrais",
        "annuler",
        "dois",
        "allergique",
        "aime",
    ]) {
        return None;
    }
    if t.has(&[
        "les deux",
        "chacun",
        "chacune",
        "tout le monde",
        "tous les choix",
        "les commandes",
    ]) && t.has(&[
        "choix",
        "pris",
        "prendre",
        "prend",
        "veux",
        "veut",
        "redis",
        "rappelle",
        "resume",
        "parfums",
        "commandes",
        "redonne",
        "recapitule",
    ]) {
        return Some(Request::All);
    }
    if let Some(c) = re(r"(?i)\b(?:choix|parfum|goût|plat|boisson|part|commande|option|menu|celle|celui) (?:de |d['’])((?:(?:mon|ma) )?[\p{L}-]+)\b").captures(&t.text) {
        return participant(&c[1]).map(Request::For);
    }
    if let Some(c) = re(r"(?i)\b(?:(?:le|la|les) (?:mien(?:ne)?s?|sien(?:ne)?s?)|(?:ma|sa) commande|(?:mon|son) choix)\b").find(&t.text) {
        return possessive(c.as_str()).map(Request::For);
    }
    None
}

fn list(rows: &[Choice], mode: Mode) -> Idea {
    let mut group = summary(rows, mode);
    group.kind = if mode == Mode::Tell { INTRODUCE } else { LIST };
    group
}

// A short answer is constrained by the last unanswered question. Never
// reopen an older question through an intervening choice or a new person.
fn continuation(v: &View<'_>, state: &Choices) -> Option<Idea> {
    let s = unmarked(tidy(&v.now.text));
    let name = re(r"(?i)^(?:pour |je (?:te )?parl(?:e|ais) de |je voulais dire )").replace(s, "");
    let actor = participant(&name)?;
    if pronoun(&actor) || !state.active.iter().any(|r| r.actor == actor) {
        return None;
    }
    let (idx, q) = v.prior.iter().enumerate().find(|(_, p)| {
        p.parent.starts_with("participant_") || p.parent.starts_with("mem_choice_")
    })?;
    if q.parent != RECALL || q.act != "grounding_v6_ask" {
        return None;
    }
    let Request::For(previous) = question(q).or_else(|| request(q))? else {
        return None;
    };
    if !matches_actor(&actor, &previous) {
        return None;
    }
    let mut i = Idea::new(RECALL, Mode::Read, Some(idx), 16)
        .slot("variable", "participant")
        .slot("person", actor);
    if past(q) {
        i = i.slot("past", true)
    }
    Some(i)
}

fn past(t: &Turn) -> bool {
    t.has(&[
        "avant",
        "au depart",
        "au debut",
        "auparavant",
        "a l origine",
    ])
}

fn intent(v: &View<'_>, state: &Choices, live: bool) -> Option<Idea> {
    let t = &v.now;
    if state.active.is_empty() || state.options.is_some() || state.active.len() > 12 {
        return None;
    }
    let coarse = |kind, mode| Idea::new(kind, mode, None, 16).slot("variable", "participant");
    if !t.question {
        if let Some(Update::Revision(edits)) = contextual_edit(state, t) {
            // A plain choice by a previously unmentioned person belongs
            // to the existing distribution reader. Never assign a new
            // person on the basis of an unmatched possessive.
            if !edits.is_empty()
                && (live
                    || state.update(t).is_none()
                    || t.has(&["change", "remplace", "modifie", "corrige"]))
            {
                return Some(coarse(EDIT, Mode::Revise));
            }
        }
        if let Some(item) = live.then(|| state.update(t)).flatten() {
            return match item {
                Update::Revision(_) => Some(coarse(EDIT, Mode::Revise)),
                Update::Group(group) => Some(list(&group, Mode::Tell)),
                _ => None,
            };
        }
    }
    let Some(asked) = question(t).or_else(|| live.then(|| request(t)).flatten()) else {
        return continuation(v, state);
    };
    let mut i = coarse(RECALL, Mode::Read);
    if past(t) {
        i = i.slot("past", true);
    }
    match asked {
        Request::All
            if i.get("past").is_none() && (!t.has(&["les deux"]) || state.active.len() == 2) =>
        {
            Some(list(&state.active, Mode::Read))
        }
        Request::For(actor) if state.active.iter().any(|p| matches_actor(&p.actor, &actor)) => {
            Some(i.slot("person", actor))
        }
        Request::Who(value) => {
            let peers = state
                .active
                .iter()
                .filter(|row| key(&row.value) == value)
                .cloned()
                .collect::<Vec<_>>();
            if !past(t) && peers.len() > 1 {
                Some(list(&peers, Mode::Read))
            } else {
                Some(i.slot("wanted", value))
            }
        }
        _ => None,
    }
}

pub(in crate::cognitive_native::grounding::frontier) fn extend(v: &View<'_>, out: &mut Vec<Idea>) {
    if let Some(i) = relations::expand(v) {
        out.push(i);
    }
    let live = v
        .prior
        .iter()
        .any(|t| matches!(t.parent.as_str(), EDIT | INTRODUCE));
    if !live && !v.prior.iter().any(|t| t.parent.starts_with("mem_choice_")) {
        return;
    }
    if v.prior
        .iter()
        .any(|t| t.act.contains("goal_") || t.act.starts_with("project_"))
    {
        return;
    }
    let state = project(&v.prior);
    if let Some(i) = intent(v, &state, live) {
        if i.get("variable").is_some() {
            out.push(Idea::new(UNKNOWN, Mode::Abstain, None, 10));
        }
        out.push(i)
    }
}

// A detached correction can reopen a distribution introduced by v5.
// Do not let a local intention to order become an unbound addition.
pub(in crate::cognitive_native::grounding::frontier) fn scoped(v: &View<'_>, out: &mut Vec<Idea>) {
    let state = project(&v.prior);
    if let Some(i) = intent(v, &state, true).filter(|i| i.kind == EDIT) {
        out.push(i)
    }
}

fn form(row: &Choice, idea: &Idea, prior: &[Turn]) -> Option<Idea> {
    let first = *row.evidence.first()?;
    let last = *row.evidence.last()?;
    Some(
        row.attach(idea.clone())
            .slot("key", hash(&row.actor).ok()?)
            .slot("target", &prior[first].id)
            .slot("predecessor", &prior[last].id),
    )
}

pub(in crate::cognitive_native::grounding::frontier) fn bind(
    v: &View<'_>,
    idea: &Idea,
) -> Vec<Idea> {
    if idea.kind.starts_with("participant_relation") {
        return relations::bind(v, idea);
    }
    let state = project(&v.prior);
    let edits = if idea.mode == Mode::Revise {
        let Some(Update::Revision(edits)) =
            contextual_edit(&state, &v.now).or_else(|| state.update(&v.now))
        else {
            return vec![];
        };
        Some(edits)
    } else {
        None
    };
    state
        .active
        .iter()
        .filter_map(|row| {
            let mut form = form(row, idea, &v.prior)?.slot("actor", &row.actor);
            if let Some(edits) = &edits {
                if let Some(edit) = edits.iter().find(|e| e.actor == row.actor) {
                    form = edit
                        .attach(form)
                        .slot("value", &edit.value)
                        .slot("previous", &row.value);
                    form = form.signal("recipient", 2);
                } else {
                    form = form
                        .slot("value", &row.value)
                        .slot("incompatible", "different_participant")
                }
            } else {
                let value = if idea.get("past").is_some() {
                    row.previous.as_deref()
                } else {
                    Some(row.value.as_str())
                };
                if let Some(x) = value {
                    form = form.slot("value", x)
                }
                if idea
                    .get("person")
                    .is_some_and(|a| !matches_actor(&row.actor, a))
                {
                    form = form.slot("incompatible", "different_participant")
                } else if value.is_none() {
                    form = form.slot("incompatible", "missing_history")
                } else if idea
                    .get("wanted")
                    .is_some_and(|x| Some(x) != value.map(key).as_deref())
                {
                    form = form.slot("incompatible", "different_value")
                } else {
                    form = form.signal("recipient", 2)
                }
            }
            Some(form)
        })
        .collect()
}

// The machine identifiers in a proof are never useful alternatives
// to ask the speaker about. Distinguish only by a human-facing role.
pub(in crate::cognitive_native::grounding::frontier) fn clarify(best: &[&Idea]) -> Option<Idea> {
    let mut question = Idea::new("participant_clarify", Mode::Ask, None, 1);
    let mut keys = vec![];
    for f in best {
        let who = f.get("actor")?.to_owned();
        if !keys.contains(&who) {
            keys.push(who)
        }
        for &idx in &f.support {
            question = question.via(idx)
        }
    }
    (keys.len() > 1).then(|| {
        question
            .slot("role", "actor")
            .slot("alternatives", join(&keys, "ou"))
    })
}
pub(in crate::cognitive_native::grounding::frontier) fn render(
    v: &View<'_>,
    i: &Idea,
) -> Option<String> {
    if i.kind.starts_with("participant_relation") {
        return relations::render(i);
    }
    let mut out = i.clone();
    out.kind = match i.kind {
        "participant_clarify" => return Some(format!("Pour qui, {} ?", i.get("alternatives")?)),
        EDIT => "mem_choice_edit",
        RECALL => "mem_choice_recall",
        LIST | INTRODUCE => "mem_choice_group",
        UNKNOWN => "mem_choice_missing",
        _ => return None,
    };
    super::render(v, &out)
}
