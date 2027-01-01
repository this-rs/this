//! Late binding over the existing agenda. The utterance can identify a
//! phase, an actor, a prior slot value, or a combination of these. In
//! particular a replacement date is never evidence for its own target.
use super::*;

mod fragments;
pub(in crate::cognitive_native::grounding::frontier) use fragments::compose;
const START: &str = "event_introduce";
const READ: &str = "event_recall";
const REVISE: &str = "event_revise";
const ASK: &str = "event_ask";
const RESUME: &str = "event_resume";

fn phase(t: &Turn) -> Option<&'static str> {
    let cues = [
        (
            "retour",
            &[
                "retour",
                "je rentre",
                "tu rentres",
                "on rentre",
                "nous rentrons",
                "je rentrerai",
                "on rentrera",
                "nous rentrerons",
                "je reviens",
                "tu reviens",
                "on revient",
                "nous revenons",
                "on reviendra",
                "je reviendrai",
                "je serai de retour",
            ][..],
        ),
        (
            "départ",
            &[
                "je pars",
                "tu pars",
                "on part",
                "nous partons",
                "je partirai",
                "on partira",
                "nous partirons",
                "aller simple",
                "l aller",
            ][..],
        ),
        (
            "arrivée",
            &[
                "arrivee",
                "j arrive",
                "tu arrives",
                "on arrive",
                "nous arrivons",
                "j arriverai",
                "on arrivera",
                "nous arriverons",
            ][..],
        ),
    ];
    let mut hits = cues
        .iter()
        .filter(|(_, keys)| t.has(keys))
        .map(|(name, _)| *name);
    let first = hits.next()?;
    hits.next().is_none().then_some(first)
}
fn label(t: &Turn) -> Option<String> {
    // Prefer a distinct named meeting to its generic predicate.
    named(t).or_else(|| phase(t).map(String::from))
}
fn eligible(t: &Turn) -> bool {
    admissible(t)
        && !reference::uncorroborated(t)
        && (question(t) || !t.has(&["a dit"]))
        && !t.has(&[
            "envoie",
            "ecris",
            "redige",
            "demande",
            "disait",
            "annonce",
            "selon",
            "parait",
            "sais pas",
            "exemple",
            "message",
            "texte",
            "souhaite",
            "j aimerais",
            "voudrais",
            "espere",
            "possible",
            "probable",
            "annonce que",
            "pourrait",
            "pense",
            "ignore",
            "indique que",
            "envisage",
            "semble",
            "peut",
            "pas certain",
            "projet",
            "budget",
            "objectif",
            "commandes",
            "minutes",
            "duree",
            "trajet",
            "combien",
            "en avance",
            "plus tard",
            "plus tot",
        ])
}
// Separate the slot locator from the proposed value before scoring.
// In "de lundi à jeudi" both can be dates. In "de lundi à 14 h"
// there is only one date with a time, hence no such relation.
fn transition(t: &Turn) -> Option<(Turn, Turn)> {
    if !t.has(&[
        "passe",
        "passer",
        "decale",
        "decalee",
        "decaler",
        "reporte",
        "reportee",
        "reporter",
        "deplace",
        "deplacee",
        "avance",
        "avancee",
        "repousse",
        "repoussee",
        "change",
        "remplace",
        "remplacer",
        "finalement",
        "corrige",
    ]) {
        return None;
    }
    let begin = re(r"(?i)\b(?:de |du |d['’]|remplace(?:r)? )").find(&t.text)?;
    let suffix = &t.text[begin.end()..];
    let mut best = None;
    let mut score = 0;
    for sep in re(r"(?i)\s+(?:à|au|par)\s+").find_iter(suffix).take(6) {
        let left = Turn::new(&suffix[..sep.start()], "", "");
        let right = Turn::new(&suffix[sep.end()..], "", "");
        let (a, b) = (Change::new(&left), Change::new(&right));
        // A weekday followed by a clock has an internal "à". Prefer a
        // split preserving both axes over a match on just one of them.
        let aligned = usize::from(a.day.is_some() && b.day.is_some())
            + usize::from(a.time.is_some() && b.time.is_some());
        if aligned > score {
            score = aligned;
            best = Some((left, right));
        } else if aligned == score {
            best = None;
        }
    }
    best
}
fn slot_value(t: &Turn) -> Change {
    let mut patch = Change::new(t);
    if patch.time.is_none() {
        if let Some(part) = ["apres midi", "matin", "midi", "soir"]
            .into_iter()
            .find(|p| t.has(&[p]))
        {
            patch.day = patch
                .day
                .map(|s| format!("{s} {}", part.replace("apres midi", "après-midi")));
        }
    }
    patch
}
fn day_time(t: &Turn) -> Option<Change> {
    let mut patch = slot_value(t);
    if let Some((_, new)) = transition(t) {
        patch = slot_value(&new);
    } else if t.has(&["pas", "plutot", "au lieu", "et non", "a la place"]) {
        let s = &t.text;
        if let Some(m) = re(r"(?i)\s+(?:au lieu d[e’']|à la place d[e’']|et non|pas)\b").find(s)
        {
            patch = slot_value(&Turn::new(&s[..m.start()], "", ""));
        }
        if t.has(&["pas"]) {
            if let Some(m) = re(r"(?i)\bpas\b[^,;]+(?:[,;]|\bmais\b)\s*").find(s) {
                patch = slot_value(&Turn::new(&s[m.end()..], "", ""));
            } else if re(r"(?i)\bpas\b").find(s).is_some_and(|m| {
                let left = Turn::new(&s[..m.start()], "", "");
                weekday(&left).is_none() && wall(&left.text).is_none()
            }) {
                return None;
            }
        }
    }
    (!patch.empty()).then_some(patch)
}
fn prior_value(t: &Turn) -> Option<Turn> {
    if let Some((before, _)) = transition(t) {
        return Some(before);
    }
    let m = re(r"(?i)\b(?:au lieu d[e’']|à la place d[e’']|et non|pas)\b\s*([^,;.?!]+)")
        .captures(&t.text)?;
    let value = re(r"(?i)\s+mais\b").split(&m[1]).next()?;
    Some(Turn::new(value, "", ""))
}

fn split(t: &Turn) -> Vec<Turn> {
    // The usual clause splitter leaves bare nominal clauses joined.
    // Split a pair only when both sides carry a distinct timed anchor.
    let mut parts = vec![];
    for s in &t.clauses {
        let mut start = 0;
        for sep in re(r"(?i),\s*|\s+(?:et|puis|mais)\s+").find_iter(s) {
            let lhs = Turn::new(&s[start..sep.start()], "", "");
            let rhs = Turn::new(&s[sep.end()..], "", "");
            if [&lhs, &rhs]
                .iter()
                .all(|p| label(p).is_some() && (weekday(p).is_some() || wall(&p.text).is_some()))
            {
                parts.push(lhs);
                start = sep.end()
            }
        }
        parts.push(Turn::new(&s[start..], "", ""));
    }
    parts
}
fn introductions(t: &Turn, source: Source) -> Vec<Appointment> {
    if question(t)
        || t.text.contains('?')
        || t.has(&[
            "pas",
            "ni",
            "jamais",
            "plus de",
            "n est plus",
            "ne",
            "ou",
            "aucun",
            "annule",
            "annulee",
            "hier",
            "soit",
            "peut etre",
            "entre",
        ])
        || edit_cue(t)
    {
        return vec![];
    }
    let parts = split(t);
    if !(1..=4).contains(&parts.len()) {
        return vec![];
    }
    let mut rows = vec![];
    for part in parts {
        let (Some(name), Some(change)) = (label(&part), day_time(&part)) else {
            return vec![];
        };
        if change.cancel || change.day.is_none() && change.time.is_none() {
            return vec![];
        }
        let mut event = Appointment::new(name, source, t);
        event.live.update(&change, source, None);
        rows.push(event)
    }
    rows
}

/// Two appointments can have the same digest when introduced together.
/// The index in that utterance, not in the sliding window, distinguishes them.
fn key(events: &[Appointment], k: usize) -> String {
    let n = events[..k]
        .iter()
        .filter(|e| e.origin == events[k].origin)
        .count();
    format!("event_{n}")
}
fn find(events: &[Appointment], prior: &[Turn], id: &str, role: Option<&str>) -> Option<usize> {
    events.iter().enumerate().position(|(k, e)| {
        e.origin.is_some_and(|j| prior[j].id == id) && role == Some(&key(events, k))
    })
}
fn latest(e: &Appointment) -> Source {
    let s = &e.live;
    [
        e.origin,
        s.binding,
        s.clock.day.as_ref().and_then(|v| v.source),
        s.clock.target.as_ref().and_then(|v| v.source),
        s.place.as_ref().and_then(|v| v.source),
        s.actor.as_ref().and_then(|v| v.source),
        s.clock.cancelled.as_ref().and_then(|v| v.source),
    ]
    .into_iter()
    .flatten()
    .min()
}
fn update(e: &mut Appointment, t: &Turn, source: Source) -> Option<()> {
    let mut patch = day_time(t)?;
    // A named participant used to locate the event is not a new attendee.
    if e.live.actor.is_some() && !t.has(&["remplace", "a la place de", "changement de personne"]) {
        patch.actor = None;
    }
    if patch.empty() {
        return None;
    }
    e.revise(&patch, source, source);
    Some(())
}
pub(in crate::cognitive_native::grounding::frontier) fn withdrawn(t: &Turn) -> bool {
    !t.question
        && t.has(&[
            "laisse tomber",
            "annule cette correction",
            "abandonne",
            "ne change rien",
            "n en tiens pas compte",
            "on garde comme avant",
            "ne modifie rien",
            "ne touche a rien",
            "oublie ce changement",
            "on ne change rien",
        ])
}

fn replay<'a>(v: &'a View<'_>) -> Timeline<'a> {
    let mut timeline = Timeline::default();
    for (j, t) in v.prior.iter().enumerate().rev() {
        let src = Some(j);
        if withdrawn(t)
            || crate::cognitive_native::grounding::frontier::fragments::withdraws_pending(t)
        {
            timeline.pending = None;
            continue;
        }
        if t.act.starts_with("grounding_v7_") && t.operation == fragments::OPEN {
            if let Some(events) = fragments::open(t, src, &timeline) {
                timeline.events.extend(events);
                timeline.focus = timeline.events.len().checked_sub(1);
            }
            continue;
        }
        let scoped = t.act.starts_with("grounding_v7_");
        if !scoped && !eligible(t) {
            continue;
        }
        if scoped || t.act.starts_with("grounding_v6_") {
            if t.operation == START {
                timeline.events.extend(introductions(t, src));
                timeline.focus = timeline.events.len().checked_sub(1);
            } else if t.operation == ASK {
                let ids = t
                    .domain
                    .iter()
                    .filter_map(|b| find(&timeline.events, &v.prior, &b.target, b.key.as_deref()))
                    .collect::<Vec<_>>();
                if ids.len() == t.domain.len() && ids.len() > 1 {
                    timeline.pending = Some(Pending {
                        source: src,
                        request: t,
                        patch: if t.parent == REVISE {
                            if scoped {
                                fragments::patch(t)
                            } else {
                                day_time(t)
                            }
                        } else {
                            None
                        },
                        candidates: ids,
                        versions: timeline.events.iter().map(|e| e.revision).collect(),
                        resolved: None,
                    });
                }
            } else if let Some(k) = t
                .target
                .as_deref()
                .and_then(|id| find(&timeline.events, &v.prior, id, t.key.as_deref()))
            {
                if t.operation == RESUME {
                    timeline.resume(src, t, &mut vec![]);
                } else if t.operation == REVISE {
                    let e = &mut timeline.events[k];
                    if let Some(previous) = latest(e) {
                        if t.predecessor.as_ref() == Some(&v.prior[previous].id) {
                            if scoped {
                                if let Some(patch) = fragments::patch(t) {
                                    e.revise(&patch, src, src)
                                }
                            } else {
                                update(e, t, src);
                            }
                        }
                    }
                }
                timeline.focus = Some(k);
            }
        } else if t.parent.is_empty() || t.parent.starts_with("task_agenda") {
            if phase(t).is_some() && !question(t) && named(t).is_none() && !edit(t) {
                let new = introductions(t, src);
                if !new.is_empty() {
                    timeline.events.extend(new);
                    timeline.focus = timeline.events.len().checked_sub(1);
                    continue;
                }
            }
            timeline.step(src, t, &mut vec![]);
        }
    }
    timeline
}

fn requests(t: &Turn) -> bool {
    question(t)
        || t.has(&[
            "quand",
            "quelle date",
            "c etait quel jour",
            "c est pour quand",
        ])
}
fn edit_cue(t: &Turn) -> bool {
    edit(t)
        || transition(t).is_some()
        || t.has(&[
            "erreur",
            "je me suis trompe",
            "ce n est pas",
            "et non",
            "repousse",
            "repoussee",
            "aura lieu plutot",
            "modifie",
            "avancee",
            "avance a",
            "change pour",
            "au final",
            "nouvelle date",
            "nouvel horaire",
            "a la place",
        ])
}
fn lookup(t: &Turn, agenda: &Timeline<'_>) -> bool {
    label(t).is_some() || agenda.events.iter().any(|e| e.affinity(t) > 0)
}

/// Do not turn a single wall time, a duration, or a proposed trip into
/// an assertion. Let the original arithmetic, RSVP and choice lenses work.
pub(in crate::cognitive_native::grounding::frontier) fn extend(v: &View<'_>, out: &mut Vec<Idea>) {
    let t = &v.now;
    if !eligible(t)
        || t.has(&[
            "ecrire",
            "rediger",
            "photo",
            "identite",
            "anniversaire",
            "j ai invite",
            "invitation",
            "j attends les reponses",
            "entre",
            "je dois",
            "au plus tard",
            "en avance",
            "a pied",
            "pour arriver",
            "faut partir",
            "dois partir",
            "pour etre",
            "partir",
            "commencer",
            "lequel choisir",
            "meteo",
            "heure est il",
            "comment",
            "pourquoi",
            "annule",
            "annulee",
            "annulation",
        ])
        || v.prior
            .iter()
            .any(|p| p.act.starts_with("project_") || p.act.contains("goal_"))
    {
        return;
    }
    // A proposition carrying a start time belongs to the existing
    // temporal comparison graph. Do not mask an order query with an
    // ordinal intended for an open clarification.
    if !edit_cue(t)
        && (t.has(&["commence", "termine", "debute"])
            || ordinal(t).is_some()
                && requests(t)
                && t.has(&["quel", "quelle", "lequel", "laquelle", "avant", "apres"]))
    {
        return;
    }
    let fresh = phase(t).is_some() || t.has(&["depart"]) && !old(t);
    if !fresh
        && named(t).is_none()
        && !v.prior.iter().any(|p| {
            p.operation.starts_with("event_")
                || p.has(&["rdv", "rendez vous", "depart"])
                || weekday(p).is_some()
                || wall(&p.text).is_some()
        })
    {
        return;
    }
    let mut timeline = replay(v);
    if timeline.events.len() > 4
        || timeline
            .events
            .iter()
            .any(|e| e.guests.is_some() || !e.options.is_empty() || e.selected)
    {
        return;
    }
    let correcting = edit_cue(t);
    // A time adjunct introducing an independent clause is not an edit
    // of an earlier appointment. Block fallback to recency-based writes.
    if correcting && !requests(t) && !timeline.events.is_empty()
        && label(t).is_none() && fragment(t)
        && re(r"\b(?:je|j|elle|il|elles|ils|nous|tu|vous|on) ").is_match(&t.n)
        && !re(r"^(?:(?:non|ah|finalement|en fait|pardon|correction) )*(?:je corrige|je me suis trompe|on passe|on decale|on reporte) ").is_match(&t.n)
    {
        out.push(Idea::new("event_unknown", Mode::Abstain, None, 18));
        return;
    }
    // Distinct timed clauses cannot be reduced to the first weekday or
    // assigned independently when there is a single revision witness.
    if !timeline.events.is_empty()
        && correcting
        && !requests(t)
        && prior_value(t).is_none()
        && split(t)
            .iter()
            .filter(|s| label(s).is_some() && (weekday(s).is_some() || wall(&s.text).is_some()))
            .count()
            > 1
    {
        out.push(Idea::new("event_multiple", Mode::Ask, None, 18));
        return;
    }
    // A negative statement can retract a proposal but it cannot supply
    // a replacement slot unless that value has its own positive clause.
    if !timeline.events.is_empty()
        && !requests(t)
        && !t.text.contains('?')
        && (t.has(&["ne", "n", "plus de", "jamais", "pas", "ni", "aucun"])
            || t.has(&["annuler", "plus lieu"]))
        && (label(t).is_some() || correcting)
        && (weekday(t).is_some() || wall(&t.text).is_some())
        && !(t.has(&["pas"])
            && prior_value(t).is_some_and(|x| weekday(&x).is_some() || wall(&x.text).is_some())
            && day_time(t).is_some_and(|x| x.day.is_some() || x.time.is_some()))
    {
        out.push(Idea::new("event_negative", Mode::Ask, None, 18));
        return;
    }
    let events = introductions(t, None);
    if !events.is_empty()
        && (fresh || events.len() > 1)
        && timeline.events.len() + events.len() <= 4
    {
        out.push(Idea::new(START, Mode::Tell, None, 14).slot(
            "events",
            join(
                &events.iter().map(Appointment::label).collect::<Vec<_>>(),
                "et",
            ),
        ));
        return;
    }
    if timeline.events.is_empty() {
        return;
    }
    let mut resumed = vec![];
    if timeline.resume(None, t, &mut resumed) && !resumed.is_empty() {
        out.push(Idea::new(RESUME, resumed[0].mode, None, 17).slot("variable", "event"));
        return;
    }
    let explicit = lookup(t, &timeline);
    let complex = timeline.events.len() > 1
        || fresh
        || v.prior.iter().any(|p| p.operation.starts_with("event_"));
    if requests(t) {
        if complex
            && (cues::query(t, explicit)
                || explicit
                    && t.has(&[
                        "quand",
                        "quel jour",
                        "quelle heure",
                        "horaire",
                        "a quelle date",
                        "c est pour",
                        "ou deja",
                    ])
                || fresh && t.n.split_whitespace().count() <= 6)
        {
            out.push(Idea::new(READ, Mode::Read, None, 14).slot("variable", "event"));
        }
    } else if !t.text.contains('?')
        && !t.has(&["ou", "ni", "jamais", "plus de", "ne sais", "aucun"])
        && correcting
        && (complex || label(t).is_some())
        && day_time(t).is_some_and(|c| c.time.is_some() || c.day.is_some())
        && (label(t).is_some() || fragment(t) || prior_value(t).is_some()
            || matches!(t.n.split_whitespace().next(),Some("reporte"|"reportee"|"decale"|"decalee"))
            || re(r"^(?:(?:non|ah|finalement|en fait|pardon|je corrige|correction) )*(?:il|elle|c est|ce sera|ca|on) (?:est |passe |sera |a |decale |reporte )").is_match(&t.n))
    {
        out.push(Idea::new(REVISE, Mode::Revise, None, 16).slot("variable", "event"));
    }
}
fn decorate(v: &View<'_>, agenda: &Timeline<'_>, k: usize, mut i: Idea) -> Option<Idea> {
    let event = &agenda.events[k];
    let origin = event.origin?;
    let previous = latest(event)?;
    i = i
        .via(origin)
        .via(previous)
        .slot("target", &v.prior[origin].id)
        .slot("predecessor", &v.prior[previous].id)
        .slot("key", key(&agenda.events, k))
        .slot("variable", "event")
        .slot("before", event.label());
    Some(i)
}
fn named_match(request: &str, event: &str) -> bool {
    let a = normal(request);
    let b = normal(event);
    a == b
        || b.strip_prefix(&a).is_some_and(|tail| tail.starts_with(' '))
        || (matches!(a.as_str(), "rendez vous" | "rdv")
            && matches!(b.as_str(), "rendez vous" | "rdv"))
}
fn bind_resume(v: &View<'_>, mut agenda: Timeline<'_>) -> Vec<Idea> {
    let Some(pending) = agenda.pending.as_ref() else {
        return vec![];
    };
    let mut out = pending
        .candidates
        .iter()
        .filter_map(|&k| {
            let e = &agenda.events[k];
            decorate(v, &agenda, k, e.project(&v.now, Mode::Read, true)).map(|form| (k, form))
        })
        .collect::<Vec<_>>();
    let Some(selected) = agenda.explicit_response(&v.now) else {
        return vec![];
    };
    let mut rows = vec![];
    if !agenda.resume(None, &v.now, &mut rows) {
        return vec![];
    }
    let Some(row) = rows.pop() else { return vec![] };
    for (k, i) in &mut out {
        if *k == selected {
            let mut answer = row.clone();
            for name in ["variable", "target", "predecessor", "key", "before"] {
                if let Some(value) = i.get(name) {
                    answer = answer.slot(name, value)
                }
            }
            for w in &i.support {
                answer = answer.via(*w);
            }
            *i = answer;
        } else {
            i.slots.insert("incompatible", "clarification".into());
        }
        i.kind = RESUME;
    }
    out.into_iter().map(|(_, i)| i).collect()
}
pub(in crate::cognitive_native::grounding::frontier) fn bind(v: &View<'_>, i: &Idea) -> Vec<Idea> {
    let t = &v.now;
    let mut agenda = replay(v);
    if i.kind == RESUME {
        return bind_resume(v, agenda);
    }
    let editing = i.kind == REVISE;
    let named = label(t);
    let (place, actor) = groups(&t.text);
    // A locative inside the subject identifies the appointment. A new
    // venue after the predicate is a proposed value, never a locator.
    let locator = if editing {
        let boundary = re(r"(?i)\b(?:est|sera|passe|devient|est-il|report[ée]e?|d[ée]cal[ée]e?|repouss[ée]e?|chang[ée]e?)\b").find(&t.text);
        boundary.and_then(|m| groups(&t.text[..m.start()]).0)
    } else {
        place
    };
    let prior = prior_value(t);
    let allowed = agenda.candidates(t);
    let mut forms = vec![];
    for k in 0..agenda.events.len() {
        let event = &agenda.events[k];
        let mut row = event.project(t, Mode::Read, true);
        let mut reason = None;
        if !allowed.contains(&k) {
            reason = Some("ordinal_or_focus")
        }
        if let Some(name) = &named {
            if named_match(name, &event.name) {
                row = row.signal("role", 5)
            } else {
                reason = Some("different_event")
            }
        }
        let state = if event.live.clock.cancelled.is_some() {
            event.past.last().unwrap_or(&event.live)
        } else {
            &event.live
        };
        if let Some(where_) = locator.as_ref() {
            if state
                .place
                .as_ref()
                .is_some_and(|p| normal(&p.value) == normal(where_))
            {
                row = row.signal("same_place", 4);
            } else {
                reason = Some("different_place");
            }
        }
        if let Some(who) = actor.as_ref() {
            if state
                .actor
                .as_ref()
                .is_some_and(|s| contains_term(&normal(&s.value), &normal(who)))
            {
                row = row.signal("same_actor", 4);
            } else {
                reason = Some("different_participant")
            }
        }
        if editing {
            if let Some(previous) = &prior {
                let before = slot_value(previous);
                if before.time.is_some() || before.day.is_some() {
                    if before.day.as_ref().is_none_or(|day| {
                        state
                            .clock
                            .day
                            .as_ref()
                            .is_some_and(|x| contains_term(&normal(&x.value), &normal(day)))
                    }) && before
                        .time
                        .is_none_or(|h| state.clock.target.as_ref().is_some_and(|x| x.value == h))
                    {
                        row = row.signal("replaced_value", 3)
                    } else {
                        reason = Some("different_version")
                    }
                }
            }
            if event.live.clock.cancelled.is_some() {
                reason = Some("cancelled")
            }
        } else {
            row = row.signal("matching_event", event.affinity(t).min(5) as i64);
            if weekday(t).is_some() && named.is_none() && !old(t) && !Change::new(t).matches(state)
            {
                reason = Some("different_day")
            }
        }
        let Some(mut linked) = decorate(v, &agenda, k, row) else {
            continue;
        };
        if editing {
            let event = &mut agenda.events[k];
            if update(event, t, None).is_none() {
                continue;
            }
            // Show each proposed patch with its own proof. Retain the old
            // label for the discriminating question, not the new value.
            let mut changed = event.project(t, Mode::Revise, true);
            for (name, value) in linked.slots {
                if matches!(
                    name,
                    "target" | "predecessor" | "key" | "variable" | "before"
                ) {
                    changed.slots.insert(name, value);
                }
            }
            for w in linked.support {
                changed = changed.via(w)
            }
            changed.signals = linked.signals;
            linked = changed;
        }
        linked.kind = i.kind;
        if let Some(reason) = reason {
            linked = linked.slot("incompatible", reason)
        }
        forms.push(linked);
    }
    if !forms.is_empty() && forms.iter().all(|i| i.get("incompatible").is_some()) {
        forms.push(Idea::new("event_unknown", Mode::Abstain, None, 1));
    }
    forms
}
pub(in crate::cognitive_native::grounding::frontier) fn clarify(best: &[&Idea]) -> Option<Idea> {
    let labels = best
        .iter()
        .map(|i| i.get("before").map(str::to_string))
        .collect::<Option<Vec<_>>>()?;
    let mut ask = Idea::new(ASK, Mode::Ask, None, 1).slot("alternatives", join(&labels, "ou"));
    for row in best {
        for &idx in &row.support {
            ask = ask.via(idx)
        }
    }
    Some(ask)
}
pub(in crate::cognitive_native::grounding::frontier) fn render(i: &Idea) -> Option<String> {
    match i.kind {
        ASK => Some(format!(
            "Tu parles de quel événement, {} ?",
            hypotheses::frames::shift(i.get("alternatives")?)
        )),
        "event_multiple" => Some(
            "Je vois plusieurs changements. Quel événement veux-tu modifier en premier ?".into(),
        ),
        "event_hold" => Some("Je laisse les indications précédentes en l’état.".into()),
        "event_negative" => Some("Quel horaire faut-il retenir, ou est-ce annulé ?".into()),
        "event_unknown" => {
            Some("Je n’ai pas identifié cet événement. Lequel as-tu en tête ?".to_string())
        }
        _ => super::render(i),
    }
}
