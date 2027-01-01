//! Scoped arguments for the existing timeline. A narrator, a calendar
//! subject, a displaced value and a new value can occupy different clauses.
//! Only the value span is replayed as a patch. An aside is never a venue.
use super::*;
use crate::cognitive_native::grounding::frontier::fragments::{Branch, Piece, pieces};
pub(super) const OPEN: &str = "event_frames";

fn relation(t: &Turn) -> Option<String> {
    // groups already handles proper names. Also allow a noun phrase
    // governed by a meeting verb, e.g. "je vois aussi la sage-femme".
    let cap=re(r"(?i)\b(?:vois|retrouve|rejoins|rencontre|avec) (?:aussi )?((?:le|la|ma|mon|notre) [\p{L}’-]+|l['’][\p{L}’-]+)\b").captures(&t.text)?;
    let value = &cap[1];
    let actor = Turn::new(value, "", "");
    if actor.has(&[
        "meme", "premier", "premiere", "dernier", "derniere", "fois", "semaine", "jour", "soir",
        "matin",
    ]) || weekday(&actor).is_some()
    {
        return None;
    }
    Some(value.into())
}

fn clear_edit(t: &Turn) -> bool {
    edit_cue(t)
        || t.has(&[
            "en realite",
            "je m etais trompe",
            "elle passe",
            "il passe",
            "je rectifie",
            "mal lu",
            "mauvaise heure",
            "rectification",
        ])
}

fn fixed(t: &Turn) -> bool {
    t.has(&[
        "ne change pas",
        "ne change rien",
        "ne modifie rien",
        "garde son horaire",
        "ne bouge pas",
        "ne changent pas",
        "rien ne change",
        "reste",
        "restent",
        "inchange",
        "inchangee",
        "comme prevu",
        "toujours a",
        "sans changement",
        "je garde",
        "on garde",
        "on maintient",
        "ne modifie pas",
        "ne touche pas",
    ])
}

fn safe(t: &Turn) -> bool {
    !question(t)
        && !t.text.contains('?')
        && admissible(t)
        && !reference::uncorroborated(t)
        && !t.has(&[
            "envoyer",
            "redige",
            "envoie",
            "souhaite",
            "voudrais",
            "espere",
            "veux",
            "pense",
            "ignore",
            "annuler",
            "annulation",
            "sais pas",
            "sais plus",
            "saurais",
            "peut",
            "pourrais",
            "voudrait",
            "aimerait",
            "devrait",
            "etait cense",
            "faudrait",
            "je pensais",
            "j hesite",
            "ou",
            "aucune",
            "soit",
            "annule",
            "annulee",
            "en avance",
            "plus tot",
            "en retard",
            "plus tard",
            "duree",
            "trajet",
            "a pied",
            "je dois",
            "d ici",
            "pour arriver",
            "avant de",
            "heure de",
            "combien",
            "environ",
            "pendant",
            "dans deux",
            "au plus tard",
            "au moins",
            "hier",
            "pas sur",
            "repete",
            "recopie",
            "exemple",
            "disait",
            "annonce",
            "selon",
            "parait",
            "hypothese",
            "imagine",
            "suppose",
        ])
}

fn temporal(c: &Change) -> bool {
    c.time.is_some() || c.day.is_some()
}

fn introductory(t: &Turn, detached: bool) -> Option<(String, Change)> {
    if !safe(t)
        || clear_edit(t)
        || fixed(t)
        || t.has(&[
            "ne",
            "pas",
            "ni",
            "jamais",
            "plus de",
            "n est plus",
            "pourrais",
            "suis alle",
            "suis passe",
            "je vais prendre",
            "arriver",
            "partir",
            "commencer",
            "commence",
            "termine",
            "dure",
            "anniversaire",
            "j ai invite",
            "invitation",
            "en train",
            "il y a",
            "on dirait",
        ])
    {
        return None;
    }
    let mut c = slot_value(t);
    if let Some(person) = relation(t) {
        c.actor = Some(person)
    }
    let name = label(t)
        .map(|n| {
            if normal(&n).ends_with(" de l") {
                t.text
                    .split_once(&n)
                    .and_then(|(_, tail)| tail.split_whitespace().next())
                    .filter(|w| w.starts_with(['’', '\'']))
                    .map_or(n.clone(), |w| format!("{n}{w}"))
            } else {
                n
            }
        })
        .or_else(|| {
            (meeting(t) && c.actor.is_some()
                || t.has(&["controle", "examen", "consultation"]) && t.has(&["chez"]))
            .then(|| "rendez-vous".into())
        })?;
    if c.cancel
        || !(detached
            || temporal(&c)
            || c.place.is_some()
                && t.has(&[
                    "prevue",
                    "prevu",
                    "se tient",
                    "a lieu",
                    "aura lieu",
                    "organise",
                    "organisee",
                ]))
    {
        return None;
    }
    if c.place.as_ref().is_some_and(|p| {
        normal(p)
            .split_whitespace()
            .skip(1)
            .collect::<Vec<_>>()
            .join(" ")
            == normal(&name)
    }) {
        c.place = None
    }
    Some((name, c))
}

// Supplement event introductions only where the existing timeline loses
// a role, a detached day, or a separately timed sub-event.
pub(super) fn open(t: &Turn, src: Source, a: &Timeline<'_>) -> Option<Vec<Appointment>> {
    if !safe(t)
        || clear_edit(t)
        || t.has(&[
            "ne",
            "pas",
            "annule",
            "ni",
            "ancien",
            "deja",
            "a dit",
            "heures de",
            "dure",
            "minutes",
            "il faut",
            "peux",
            "avant",
            "apres le",
            "des que",
            "pour etre",
            "il reste",
            "entre",
            "et si",
            "aussi longtemps",
            "invites",
        ])
    {
        return None;
    }
    let parts = pieces(&t.text)?;
    let mut rows = vec![];
    let mut detached: Option<(Option<String>, Option<u32>)> = None;
    let mut supplement = false;
    for part in &parts {
        let q = &part.turn;
        if let Some((name, mut delta)) = introductory(q, detached.is_some()) {
            if let Some((d, h)) = detached.take() {
                if delta.day.is_some() && d.is_some() || delta.time.is_some() && h.is_some() {
                    return None;
                }
                delta.day = delta.day.or(d);
                delta.time = delta.time.or(h);
                supplement = true;
            }
            if q.has(&["ce jour la", "le meme jour"]) && delta.day.is_none() {
                let active = a.events.get(a.focus?)?;
                let day = active.live.clock.day.as_ref()?;
                delta.day = Some(day.value.clone());
                supplement = true;
            }
            let mut e = Appointment::new(name, src, q);
            if e.guests.is_some() {
                return None;
            }
            supplement |= relation(q).is_some() || !temporal(&delta) || label(q).is_none();
            e.live.update(&delta, src, None);
            if q.has(&["ce jour la", "le meme jour"]) {
                e.live
                    .clock
                    .day
                    .clone_from(&a.events[a.focus?].live.clock.day);
            }
            rows.push(e)
        } else if fragment(q)
            && label(q).is_none()
            && q.n.split_whitespace().count() <= 6
            && (weekday(q).is_some() || wall(&q.text).is_some())
        {
            detached = Some((weekday(q), wall(&q.text)));
        } else {
            detached = None;
        }
    }
    if rows.is_empty() || detached.is_some() || rows.len() + a.events.len() > 4 {
        return None;
    }
    if !supplement && (rows.len() == 1 || introductions(t, src).len() == rows.len()) {
        return None;
    }
    Some(rows)
}

/// No evidence about the identity of an event can become a replacement
/// participant. A destination needs its own positive location predicate.
pub(super) fn patch(t: &Turn) -> Option<Change> {
    let mut change = day_time(t)?;
    change.actor = None;
    if change.cancel {
        return None;
    }
    change.place=re(r"(?i)\b(?:aura lieu|a lieu|se tiendra|se tient|se fera|on se retrouve|se retrouve|ce sera|sera|c['’]est|d[ée]plac[ée]e?|finalement|plutôt|on fera)\s+").find(&t.text)
        .and_then(|m|groups(&t.text[m.end()..]).0)
        .filter(|s|!normal(s).starts_with("dans ")||!temporal(&change));
    if temporal(&change)
        && !t.has(&[
            "aura lieu",
            "se tiendra",
            "on se retrouve",
            "se fera",
            "changement de lieu",
        ])
    {
        change.place = None;
    }
    (!change.empty()).then_some(change)
}

// Shortened noun heads are retrieval cues only. Conflicting
// completions stay in the domain and cause a clarification.
fn short_head(t: &Turn, name: &str) -> bool {
    let n = normal(name);
    let Some(head) = n.split_whitespace().next() else {
        return false;
    };
    t.n.split_whitespace()
        .any(|w| w.len() >= 4 && head.starts_with(w) && head.len() <= w.len() + 3)
}

fn phase_evidence(v: &View<'_>, event: &Appointment, word: &str) -> bool {
    let Some(t) = event.origin.and_then(|idx| v.prior.get(idx)) else {
        return false;
    };
    let phase = match normal(word).as_str() {
        "depart" => &["part", "partira", "demarre", "decolle"][..],
        "arrivee" => &["arrive", "arrivera", "atterrit"][..],
        _ => return false,
    };
    // Never borrow a verb from a different event in the same episode.
    pieces(&t.text).is_some_and(|parts| {
        parts
            .iter()
            .any(|p| p.turn.has(phase) && named(&p.turn).is_some_and(|name| name == event.name))
    })
}

fn refers(e: &Appointment, t: &Turn) -> bool {
    let actor = e
        .live
        .actor
        .as_ref()
        .is_some_and(|x| contains_term(&t.n, &normal(&x.value)));
    let name =
        label(t).is_some_and(|s| named_match(&s, &e.name)) || contains_term(&t.n, &normal(&e.name));
    let place = e.live.place.as_ref().is_some_and(|p| {
        let place = normal(&p.value);
        contains_term(&t.n, &place)
            || place
                .strip_prefix("chez ")
                .is_some_and(|a| contains_term(&t.n, a))
    });
    name || actor || place || short_head(t, &e.name)
}

fn version_matches(prior: &Change, state: &State) -> bool {
    prior.day.as_ref().is_none_or(|d| {
        state
            .clock
            .day
            .as_ref()
            .is_some_and(|x| contains_term(&normal(&x.value), &normal(d)))
    }) && prior
        .time
        .is_none_or(|h| state.clock.target.as_ref().is_some_and(|x| x.value == h))
}

fn guarded(parts: &[Piece], k: usize, a: &Timeline<'_>) -> bool {
    parts.iter().enumerate().any(|(j, p)| {
        if !fixed(&p.turn) {
            return false;
        }
        if a.events.iter().any(|e| refers(e, &p.turn)) {
            return refers(&a.events[k], &p.turn);
        }
        j > 0
            && parts[j - 1].turn.n.starts_with("pour ")
            && refers(&a.events[k], &parts[j - 1].turn)
    })
}

// Locators outside the predicate are weak until their role is clear.
// "Avec Léa, j'ai pris le bus" is a different relation from "Pour Léa".
// A retained marker must occur in the very same part as its subject.
fn address(t: &Turn) -> bool {
    !fixed(t)
        && (t.n.starts_with("pour ")
            || t.has(&[
                "en ce qui concerne",
                "a propos de",
                "concernant",
                "vient de m",
                "vient de nous",
                "vient d appeler",
                "m a appele",
                "m a contacte",
                "m a ecrit",
                "vient d ecrire",
                "vient d envoyer",
                "au sujet de",
            ])
            || t.n.split_whitespace().count() <= 3
                && !t.has(&[
                    "avec", "chez", "dans", "puis", "vu", "apres", "avant", "aussi", "suis", "au",
                    "je", "il", "elle", "pas", "et",
                ]))
}

fn candidate_piece(t: &Turn, p: &Turn) -> bool {
    // Reject an independent event in an aside even with a timestamp.
    if fixed(p)
        || p.has(&[
            "ne",
            "pas",
            "jamais",
            "ni",
            "aucun",
            "annule",
            "annulee",
            "hier",
            "auparavant",
            "duree",
            "trajet",
            "minutes",
            "chaque",
            "pendant",
            "apres",
            "avant",
            "en retard",
            "il y a",
            "en avance",
            "a dit",
            "on peut",
            "pour arriver",
            "dois",
            "dernierement",
            "ai croise",
            "suis rentre",
            "j etais",
            "je voyais",
            "j ai vu",
            "je vais",
            "je dois",
            "je suis",
        ])
        || !safe(p)
    {
        return false;
    }
    let framed=label(p).is_some() && (clear_edit(p) || p.has(&["est","sera","a lieu","aura lieu","est prevu","a","passe","passe de"])|| p.n.split_whitespace().count()<=6)
        || fragment(p) && !p.has(&["je","j","nous","tu","ils","il","elle","vous"])
        || p.has(&["ce sera","on reporte","on decale","on passe de","je corrige","on se retrouve","on se voit","il passe","elle passe","c est","au lieu","changement de lieu"])
        || re(r"^(?:(?:en fait|finalement|non|bon) )*(?:reporte|reportee|decale|decalee|repousse|repoussee|plutot|on part|on rentre|on arrive)\b").is_match(&p.n);
    framed && (clear_edit(p) || clear_edit(t))
}

struct Reading<'a> {
    fragment: &'a Piece,
    patch: Change,
    old: Option<Change>,
    actor: Option<String>,
    name: Option<String>,
    venue: Option<String>,
    anchor: Option<&'a Piece>,
    excluded: Option<&'static str>,
}
impl<'a> Reading<'a> {
    fn build(
        v: &View<'_>,
        parts: &'a [Piece],
        p: &'a Piece,
        agenda: &Timeline<'_>,
    ) -> Option<Self> {
        let t = &p.turn;
        let delta = patch(t)?;
        let mut excluded = if candidate_piece(&v.now, t) {
            None
        } else if temporal(&delta) {
            Some(if fixed(t) {
                "retained_value"
            } else {
                "narrative_time"
            })
        } else {
            return None;
        };
        let name = label(t);
        let actor = groups(&t.text).1.or_else(|| relation(t));
        let venue=re(r"(?i)\b(?:est|sera|passe|devient|report[ée]e?|d[ée]cal[ée]e?|repouss[ée]e?|chang[ée]e?)\b").find(&t.text)
            .and_then(|m|groups(&t.text[..m.start()]).0);
        let old = prior_value(t).map(|p| slot_value(&p)).filter(temporal);
        if !temporal(&delta)
            && name.is_none()
            && !t.has(&[
                "ce sera",
                "on se retrouve",
                "on se voit",
                "aura lieu",
                "se tiendra",
            ])
        {
            return None;
        }
        // A direct address must be resolved even if it is unfamiliar.
        // Match it *before* filtering by the known domain. A narrator
        // in an earlier sentence must not win in place of a new person.
        let explicit = parts.iter().rfind(|q| {
            q.hi <= p.lo
                && !fixed(&q.turn)
                && (q.turn.has(&["concernant", "au sujet de", "a propos de"])
                    || q.turn.n.starts_with("pour ")
                        && !q.turn.has(&["pour finir", "pour info", "pour information"]))
        });
        let anchor = explicit.or_else(|| {
            let mut candidates = parts.iter().filter(|q| {
                q.hi <= p.lo && address(&q.turn) && agenda.events.iter().any(|e| refers(e, &q.turn))
            });
            let first = candidates.next()?;
            candidates.next().is_none().then_some(first)
        });
        if explicit.is_some_and(|q| !agenda.events.iter().any(|e| refers(e, &q.turn)))
            || name.is_none()
                && actor.is_none()
                && old.is_none()
                && anchor.is_none()
                && parts.iter().any(|q| {
                    q.hi <= p.lo
                        && q.turn
                            .has(&["vient de m", "m a appele", "m a ecrit", "m a contacte"])
                })
        {
            excluded = Some("unknown_locator");
        }
        Some(Self {
            excluded,
            fragment: p,
            patch: delta,
            name,
            venue,
            old,
            actor,
            anchor,
        })
    }

    fn form(&self, v: &View<'_>, parts: &[Piece], a: &Timeline<'_>, k: usize) -> Option<Idea> {
        let t = &self.fragment.turn;
        let e = &a.events[k];
        let mut projected = Appointment::new(e.name.clone(), e.origin, t);
        projected.live = e.live.clone();
        projected.live.update(&self.patch, None, None);
        let mut row = decorate(v, a, k, projected.project(t, Mode::Revise, true))?;
        row.kind = REVISE;
        row = self.fragment.mark(row);
        let mut exclude = None;
        if let Some(ref who) = self.actor {
            if e.live
                .actor
                .as_ref()
                .is_some_and(|x| contains_term(&normal(&x.value), &normal(who)))
            {
                row = row.signal("participant", 5)
            } else {
                exclude = Some("different_participant")
            }
        }
        if let Some(ref name) = self.name {
            if named_match(name, &e.name) || phase_evidence(v, e, name) {
                row = row.signal("role", 5)
            } else {
                exclude = Some("different_event")
            }
        }
        if let Some(where_) = &self.venue {
            if e.live
                .place
                .as_ref()
                .is_some_and(|p| normal(&p.value) == normal(where_))
            {
                row = row.signal("venue", 4)
            } else {
                exclude = Some("different_place")
            }
        }
        if let Some(ref before) = self.old {
            if version_matches(before, &e.live) {
                row = row.signal("replaced_value", 4)
            } else {
                exclude = Some("different_version")
            }
        }
        if let Some(part) = self.anchor {
            row = row
                .slot("locator_start", part.lo)
                .slot("locator_end", part.hi);
            if refers(e, &part.turn) {
                row = row.signal("detached_locator", 3)
            } else if part.turn.n.starts_with("pour ")
                || self.name.is_none() && self.actor.is_none()
            {
                exclude = Some("different_locator")
            }
        }
        if !a.candidates(t).contains(&k) {
            exclude = Some("different_ordinal")
        }
        if guarded(parts, k, a) {
            exclude = Some("preserved_by_speaker")
        }
        if e.live.clock.cancelled.is_some() {
            exclude = Some("cancelled")
        }
        if let Some(reason) = self.excluded.or(exclude) {
            row = row.slot("incompatible", reason)
        }
        Some(row)
    }
}

fn read(v: &View<'_>, a: &Timeline<'_>, out: &mut Vec<Branch>) {
    let t = &v.now;
    if t.has(&[
        "combien",
        "pourquoi",
        "duree",
        "ecart",
        "trajet",
        "avant de",
        "plus tot",
        "plus tard",
        "d abord",
        "temps",
        "entre",
        "qui est",
        "quelle heure est il",
        "minutes",
        "message",
        "envoyer",
        "redige",
        "ecris",
    ]) {
        return;
    }
    if t.has(&[
        "les deux",
        "mes deux",
        "tous mes",
        "toutes mes",
        "tous les",
        "chacun",
        "recapitulatif",
        "resume",
        "recapitule",
        "programme",
        "mes horaires",
    ]) && t.has(&[
        "horaires",
        "rendez vous",
        "heure",
        "heures",
        "agenda",
        "programme",
        "evenements",
        "prevu",
        "jours",
        "quand",
        "dates",
        "planning",
        "rdv",
    ]) && !old(t)
    {
        let wanted = weekday(t);
        let mut list = vec![];
        let mut group = Idea::new("event_summary", Mode::Read, None, 15);
        for (k, e) in a.events.iter().enumerate() {
            if e.live.clock.cancelled.is_some()
                || !version_matches(
                    &Change {
                        day: wanted.clone(),
                        ..Change::default()
                    },
                    &e.live,
                )
            {
                continue;
            }
            list.push(e.label());
            if let Some(proof) = decorate(v, a, k, e.project(t, Mode::Read, true)) {
                for j in proof.support {
                    group = group.via(j);
                }
            } else {
                return;
            }
        }
        if !list.is_empty() && (!t.has(&["les deux", "mes deux"]) || list.len() == 2) {
            out.push(Branch::single(group.slot("events", join(&list, "et"))));
        }
        return;
    }
    let located =
        |e: &Appointment| refers(e, t) || label(t).is_some_and(|word| phase_evidence(v, e, &word));
    let hit = a.events.iter().any(located);
    let context = hit
        || a.events.len() == 1
            && (t.has(&["quand", "quel jour", "ou deja", "quelle heure"]) || asks_place(t))
        || old(t)
        || t.has(&["et maintenant", "et l autre", "et au final"]);
    if !context
        || !cues::query(t, hit)
            && !t.has(&[
                "rappelles",
                "redis",
                "rappelle",
                "redonnes",
                "rappelle moi",
                "et maintenant",
                "et au final",
                "quand",
                "quelle heure",
                "quel jour",
                "horaire",
                "avec qui",
                "se retrouve",
                "on se voit",
                "heure",
                "horaires",
            ])
            && !(hit && (asks_place(t) || wall(&t.text).is_some()))
    {
        return;
    }
    let mut rows = vec![];
    let allowed = a.candidates(t);
    for (k, e) in a.events.iter().enumerate() {
        let Some(mut i) = decorate(v, a, k, e.project(t, Mode::Read, true)) else {
            return;
        };
        i.kind = READ;
        if hit && !located(e) || !allowed.contains(&k) {
            i = i.slot("incompatible", "different_event");
        }
        if let Some(who) = groups(&t.text).1.or_else(|| relation(t)) {
            if !e
                .live
                .actor
                .as_ref()
                .is_some_and(|x| normal(&x.value) == normal(&who))
            {
                i = i.slot("incompatible", "different_participant");
            }
        }
        if let Some(name) = label(t) {
            if !named_match(&name, &e.name) && !phase_evidence(v, e, &name) {
                i = i.slot("incompatible", "different_event");
            }
        }
        if let Some(place) = groups(&t.text).0 {
            if a.events.iter().any(|x| {
                x.live
                    .place
                    .as_ref()
                    .is_some_and(|s| normal(&s.value) == normal(&place))
            }) && !e
                .live
                .place
                .as_ref()
                .is_some_and(|s| normal(&s.value) == normal(&place))
            {
                i = i.slot("incompatible", "different_place");
            }
        }
        // Values in a confirmation request may help locate an appointment
        // but never overwrite or reselect an explicitly identified role.
        if !hit && !old(t) {
            i = i.signal("time", e.affinity(t).min(3) as i64);
        }
        rows.push(i);
    }
    if rows.iter().any(|r| r.get("incompatible").is_none()) {
        out.push(Branch {
            parent: Idea::new(READ, Mode::Read, None, 16).slot("variable", "event"),
            forms: rows,
        });
    }
}

pub(in crate::cognitive_native::grounding::frontier) fn compose(
    v: &View<'_>,
    parts: &[Piece],
    out: &mut Vec<Branch>,
) {
    let t = &v.now;
    let live = v
        .prior
        .iter()
        .any(|q| q.act.starts_with("grounding_v7_") && q.operation.starts_with("event_"));
    if t.has(&[
        "duree",
        "combien",
        "distance",
        "trajet",
        "invites",
        "budget",
        "plus tot",
        "plus tard",
        "plus de",
        "au moins",
        "moins de",
        "il faut",
        "peux tu",
        "envoyer",
        "entre",
        "je dois",
        "annuler",
        "annule",
        "annulee",
        "envoie",
        "avant de",
        "avant que",
        "lequel choisir",
        "meteo",
        "heure est il",
        "on pourrait",
        "ecris",
        "redige",
        "est ce que je peux",
    ]) && !(t.question && asks_place(t))
    {
        return;
    }
    let mixed = parts.len() > 1;
    let correction = clear_edit(t);
    if !live
        && !mixed
        && !meeting(t)
        && !t.has(&[
            "a lieu",
            "aura lieu",
            "prevue",
            "prevu",
            "se tient",
            "se tiendra",
            "avec",
            "chez",
        ])
    {
        return;
    }
    let agenda = replay(v);
    if agenda.events.len() > 4
        || agenda
            .events
            .iter()
            .any(|e| e.guests.is_some() || e.selected || !e.options.is_empty())
    {
        return;
    }
    if requests(t)
        || t.text.contains('?')
        || t.has(&["redonne", "redis", "recapitule", "resume", "rappelle moi"])
    {
        if live && !agenda.events.is_empty() {
            read(v, &agenda, out)
        }
        return;
    }
    if !safe(t) {
        return;
    }
    if live
        && agenda.pending.is_some()
        && t.has(&["je parle du", "je parlais du"])
        && agenda.explicit_response(t).is_some()
    {
        let rows = bind_resume(v, agenda);
        if let Some(selected) = rows.iter().find(|r| r.get("incompatible").is_none()) {
            out.push(Branch {
                parent: Idea::new(RESUME, selected.mode, None, 17).slot("variable", "event"),
                forms: rows,
            });
        }
        return;
    }
    if !correction {
        if let Some(new) = open(t, None, &agenda) {
            let mut row = Idea::new(OPEN, Mode::Tell, None, 15).slot(
                "events",
                join(
                    &new.iter().map(Appointment::label).collect::<Vec<_>>(),
                    "et",
                ),
            );
            for e in &new {
                if let Some(src) = e.live.clock.day.as_ref().and_then(|d| d.source) {
                    row = row.via(src);
                }
            }
            out.push(Branch::single(row));
        }
        return;
    }
    if agenda.events.is_empty()
        || !(mixed || live)
        || t.has(&["pas"]) && !parts.iter().any(|q| fixed(&q.turn))
    {
        return;
    }
    // A detached day and a clock can be two coordinates of one
    // value. Never combine across an intervening narrative sentence.
    let mut joined: Vec<Piece> = vec![];
    for p in parts {
        if let Some(q) = joined.last_mut() {
            let sep = t.text[q.hi..p.lo].trim();
            let a = slot_value(&q.turn);
            let b = slot_value(&p.turn);
            if sep == ","
                && !fixed(&q.turn)
                && !fixed(&p.turn)
                && a.day.is_some()
                && a.time.is_none()
                && b.time.is_some()
                && b.day.is_none()
                && (q.turn.n.split_whitespace().count() <= 2 && fragment(&q.turn)
                    || p.turn.n.split_whitespace().count() <= 5
                        && fragment(&p.turn)
                        && label(&p.turn).is_none())
            {
                q.turn = Turn::new(&t.text[q.lo..p.hi], "", "");
                q.hi = p.hi;
                continue;
            }
        }
        joined.push(Piece {
            lo: p.lo,
            hi: p.hi,
            turn: p.turn.clone(),
        })
    }
    let parts = joined.as_slice();
    let mut values = vec![];
    for p in parts {
        if let Some(r) = Reading::build(v, parts, p, &agenda) {
            values.push(r)
        }
    }
    if values
        .iter()
        .all(|r| matches!(r.excluded, Some("narrative_time" | "retained_value")))
    {
        return;
    }
    let mut forms = vec![];
    for reading in &values {
        for k in 0..agenda.events.len() {
            let Some(row) = reading.form(v, parts, &agenda, k) else {
                return;
            };
            forms.push(row)
        }
    }
    if !forms.iter().any(|row| row.get("incompatible").is_none()) {
        forms.push(Idea::new("event_unknown", Mode::Abstain, None, 1));
    }
    if forms.len() > 24 {
        out.push(Branch::single(Idea::new(
            "event_multiple",
            Mode::Ask,
            None,
            20,
        )));
        return;
    }
    if values.len() > 1
        && forms
            .iter()
            .filter(|r| r.get("incompatible").is_none())
            .map(|r| r.get("byte_start"))
            .collect::<BTreeSet<_>>()
            .len()
            > 1
    {
        // Several distinct positive patches cannot share one version
        // witness. Keep their bindings in the proof, withhold all writes.
        for f in &mut forms {
            f.slots
                .entry("incompatible")
                .or_insert_with(|| "competing_updates".into());
        }
        forms.push(Idea::new("event_multiple", Mode::Ask, None, 1));
    }
    out.push(Branch {
        parent: Idea::new(REVISE, Mode::Revise, None, 17).slot("variable", "event"),
        forms,
    });
}
