//! Reconstruct bounded, competing event readings from speaker clauses. A
//! fragment can change a slot without changing the identity of the event.
//! An unresolved edit has no effect until its subject is bound.
use super::*;

use super::cues::*;
pub(in crate::cognitive_native::grounding::frontier) mod events;
#[derive(Clone, Default)]
struct Change {
    day: Option<String>,
    time: Option<u32>,
    place: Option<String>,
    actor: Option<String>,
    cancel: bool,
}
impl Change {
    fn new(t: &Turn) -> Self {
        let (place, actor) = groups(&t.text);
        Self {
            day: weekday(t),
            time: wall(&t.text),
            place,
            actor,
            cancel: cancellation(t),
        }
    }
    fn matches(&self, s: &State) -> bool {
        self.day
            .as_ref()
            .is_some_and(|d| s.clock.day.as_ref().is_some_and(|x| &x.value == d))
            || self
                .time
                .is_some_and(|h| s.clock.target.as_ref().is_some_and(|x| x.value == h))
            || self
                .place
                .as_ref()
                .is_some_and(|p| s.place.as_ref().is_some_and(|x| &x.value == p))
            || self
                .actor
                .as_ref()
                .is_some_and(|a| s.actor.as_ref().is_some_and(|x| &x.value == a))
    }
    fn empty(&self) -> bool {
        !self.cancel
            && self.day.is_none()
            && self.time.is_none()
            && self.place.is_none()
            && self.actor.is_none()
    }
}

#[derive(Clone, Default)]
struct State {
    clock: Schedule,
    place: Option<Slot<String>>,
    actor: Option<Slot<String>>,
    binding: Source,
}
impl State {
    fn update(&mut self, patch: &Change, source: Source, binding: Source) {
        if binding.is_some() {
            self.binding = binding;
        }
        if patch.cancel {
            *self = Self {
                clock: Schedule {
                    cancelled: Some(Slot::new((), source)),
                    ..Schedule::default()
                },
                binding,
                ..Self::default()
            };
            return;
        }
        self.clock.cancelled = None;
        if let Some(day) = &patch.day {
            self.clock.day = Some(Slot::new(day.clone(), source))
        }
        if let Some(time) = patch.time {
            self.clock.target = Some(Slot::new(time, source))
        }
        if let Some(place) = &patch.place {
            self.place = Some(Slot::new(place.clone(), source))
        }
        if let Some(actor) = &patch.actor {
            self.actor = Some(Slot::new(actor.clone(), source))
        }
    }

    fn details(&self) -> String {
        [
            self.clock.day.as_ref().map(|d| d.value.clone()),
            self.clock
                .target
                .as_ref()
                .map(|h| format!("à {}", hm(h.value))),
            self.place.as_ref().map(|p| p.value.clone()),
            self.actor.as_ref().map(|a| format!("avec {}", a.value)),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
    }
}

struct Appointment {
    name: String,
    origin: Source,
    live: State,
    past: Vec<State>,
    options: Vec<State>,
    selected: bool,
    guests: Option<attendance::Guests>,
    revision: usize,
}
impl Appointment {
    fn new(name: String, origin: Source, t: &Turn) -> Self {
        Self {
            name,
            origin,
            live: State::default(),
            past: vec![],
            options: vec![],
            selected: false,
            guests: attendance::Guests::requested(t, origin),
            revision: 0,
        }
    }
    fn revise(&mut self, patch: &Change, source: Source, binding: Source) {
        self.revision += 1;
        self.past.push(self.live.clone());
        self.live.update(patch, source, binding);
        self.options.clear();
    }
    // A revision orthogonal to an unresolved choice applies to every
    // branch. No option wins just because it happened to be mentioned last.
    fn apply_options(&mut self, patch: &Change, source: Source, ordinal: Option<usize>) {
        self.revision += 1;
        let selected = match ordinal {
            Some(n) => self.options.get(n),
            None => {
                let mut hits = self.options.iter().filter(|s| patch.matches(s));
                let first = hits.next();
                if hits.next().is_none() { first } else { None }
            }
        };
        if let Some(selected) = selected {
            self.selected = true;
            self.live = selected.clone();
            self.live.update(patch, source, source);
            self.options.clear();
        } else if patch.cancel {
            self.revise(patch, source, None)
        } else {
            for option in &mut self.options {
                option.update(patch, source, None);
            }
            if self
                .options
                .iter()
                .all(|s| s.details() == self.options[0].details())
            {
                self.selected = true;
                self.live = self.options.remove(0);
                self.options.clear();
            }
        }
    }
    fn label(&self) -> String {
        let details = self.live.details();
        format!("{} {}", self.name, details).trim().to_owned()
    }
    fn identifies(&self, answer: &str) -> bool {
        let response = answer
            .strip_prefix("le ")
            .or_else(|| answer.strip_prefix("la "))
            .unwrap_or(answer);
        if response == normal(&self.name) || response == normal(&self.label()) {
            return true;
        }
        let response = response.strip_prefix("rendez vous ").unwrap_or(response);
        let role = response.strip_prefix("avec ").unwrap_or(response);
        self.live
            .actor
            .as_ref()
            .is_some_and(|x| normal(&x.value) == role)
            || self
                .live
                .place
                .as_ref()
                .is_some_and(|x| normal(&x.value) == response)
            || self
                .live
                .clock
                .day
                .as_ref()
                .is_some_and(|x| normal(&x.value) == response)
            || anchors::clock(response).is_some_and(|(_, h)| {
                self.live
                    .clock
                    .target
                    .as_ref()
                    .is_some_and(|x| x.value == h)
            })
    }
    fn affinity(&self, t: &Turn) -> usize {
        let mut rank = links::terms(&normal(&self.name))
            .intersection(&t.terms)
            .count();
        let identity = if self.live.clock.cancelled.is_some() {
            self.past.last().unwrap_or(&self.live)
        } else {
            &self.live
        };
        for field in [&identity.actor, &identity.place].into_iter().flatten() {
            if contains_term(&t.n, &normal(&field.value)) {
                rank += 3;
            } else {
                rank += links::terms(&normal(&field.value))
                    .intersection(&t.terms)
                    .count();
            }
        }
        if identity
            .clock
            .day
            .as_ref()
            .is_some_and(|x| contains_term(&t.n, &normal(&x.value)))
        {
            rank += 1
        }
        if identity
            .clock
            .target
            .as_ref()
            .is_some_and(|x| Some(x.value) == wall(&t.text))
        {
            rank += 1
        }
        rank
    }
    fn project(&self, request: &Turn, mode: Mode, multiple: bool) -> Idea {
        let mut row = Idea::new("task_agenda", mode, self.origin, 11)
            .slot("composed_event", true)
            .signal("composed_event", 3)
            .slot("event", &self.name);
        if multiple || mode == Mode::Tell {
            row = row.slot("topic", self.label())
        }
        let historical = old(request) && mode == Mode::Read;
        let s = if historical {
            let previous = if request.has(&["au depart", "a l origine", "initialement", "au debut"])
            {
                self.past.first()
            } else {
                self.past.last()
            };
            row = row.slot("historical", true);
            previous.unwrap_or(&self.live)
        } else {
            &self.live
        };
        if let Some(binding) = s.binding {
            row = row.via(binding)
        }
        if let Some(c) = &s.clock.cancelled {
            row.mode = Mode::Abstain;
            return c.attach(row, "status", "cancelled");
        }
        if !historical && !self.options.is_empty() {
            row.mode = Mode::Ask;
            for option in &self.options {
                for src in [
                    option.clock.day.as_ref().and_then(|x| x.source),
                    option.clock.target.as_ref().and_then(|x| x.source),
                    option.actor.as_ref().and_then(|x| x.source),
                    option.place.as_ref().and_then(|x| x.source),
                ]
                .into_iter()
                .flatten()
                {
                    row = row.via(src);
                }
            }
            return row.slot(
                "options",
                join(
                    &self.options.iter().map(State::details).collect::<Vec<_>>(),
                    "ou",
                ),
            );
        }
        if let Some(d) = &s.clock.day {
            row = d.attach(row, "day", &d.value);
        }
        if let Some(h) = &s.clock.target {
            row = h.attach(row, "deadline", hm(h.value));
        }
        if let Some(p) = &s.place {
            row = p.attach(row, "place", &p.value);
        }
        if let Some(a) = &s.actor {
            row = a.attach(row, "participant", &a.value);
        }
        if mode == Mode::Read {
            let missing = [
                (
                    s.clock.day.is_none() && request.has(&["jour", "date"]),
                    "le jour",
                ),
                (
                    s.clock.target.is_none() && request.has(&["heure", "horaire"]),
                    "l’heure",
                ),
                (
                    s.clock.target.is_none() && s.clock.day.is_none() && request.has(&["quand"]),
                    "le moment",
                ),
                (s.place.is_none() && asks_place(request), "le lieu"),
                (
                    s.actor.is_none() && request.has(&["avec qui", "qui vient", "qui participe"]),
                    "les participants",
                ),
            ]
            .into_iter()
            .filter(|(missing, _)| *missing)
            .map(|(_, x)| x.to_owned())
            .collect::<Vec<_>>();
            if !missing.is_empty() {
                row.mode = Mode::Abstain;
                row = row.slot("missing", join(&missing, "ni"));
            }
        }
        row
    }
}

struct Pending<'a> {
    source: Source,
    request: &'a Turn,
    patch: Option<Change>,
    candidates: Vec<usize>,
    // Indexed by appointment, captured before the ambiguous edit.
    versions: Vec<usize>,
    // A user can correct the binding itself. Only undo our own latest
    // edit. A subsequent edit of this event invalidates that undo.
    resolved: Option<(usize, usize)>,
}
#[derive(Default)]
struct Timeline<'a> {
    events: Vec<Appointment>,
    pending: Option<Pending<'a>>,
    focus: Option<usize>,
}

fn select(candidates: &[usize], events: &[Appointment], t: &Turn) -> Vec<usize> {
    let ratings = candidates
        .iter()
        .map(|&k| (k, events[k].affinity(t)))
        .collect::<Vec<_>>();
    let best = ratings.iter().map(|(_, s)| *s).max().unwrap_or_default();
    ratings
        .into_iter()
        .filter(|(_, r)| *r == best)
        .map(|(k, _)| k)
        .collect()
}

impl<'a> Timeline<'a> {
    fn explicit_response(&self, t: &Turn) -> Option<usize> {
        let pending = self.pending.as_ref()?;
        let repair = t.has(&[
            "non",
            "pardon",
            "je voulais dire",
            "je parlais",
            "plutot",
            "corrige",
            "erreur",
        ]);
        // A lexical overlap can retrieve an event but cannot authorize
        // a mutation. Require the entire reply to identify one candidate.
        if question(t)
            || t.text.contains('?')
            || t.has(&["pas", "jamais", "ni", "aucun", "aucune", "sauf", "ou"])
            || t.has(&["non"])
                && !t.has(&[
                    "je voulais dire",
                    "je corrige",
                    "plutot",
                    "je parle de",
                    "je parlais de",
                ])
            || pending.resolved.is_some() && !repair
            || t.n.split_whitespace().count() > 10
        {
            return None;
        }
        let answer = re(concat!(
            r"^(?:(?:non|pardon|plutot|je voulais dire|je corrige|je parle de|",
            r"je parlais de|c est|celui|celle|de|du|pour) )+"
        ))
        .replace(&t.n, "");
        let answer = answer.trim_end_matches(" s il te plait");
        let answer = if pending.request.act == "grounding_v7_ask" {
            answer
                .strip_prefix("je parlais du ")
                .or_else(|| answer.strip_prefix("je parle du "))
                .unwrap_or(answer)
        } else {
            answer
        };
        let matched = match answer {
            "le premier" | "la premiere" | "le 1er" => {
                pending.candidates.first().copied().into_iter().collect()
            }
            "le deuxieme" | "la deuxieme" | "le second" | "la seconde" => {
                pending.candidates.get(1).copied().into_iter().collect()
            }
            "l autre" if pending.resolved.is_some() => pending
                .candidates
                .iter()
                .copied()
                .filter(|k| Some(*k) != pending.resolved.map(|x| x.0))
                .collect(),
            _ => pending
                .candidates
                .iter()
                .copied()
                .filter(|&k| self.events[k].identifies(answer))
                .collect::<Vec<_>>(),
        };
        match matched.as_slice() {
            [k] => Some(*k),
            _ => None,
        }
    }

    fn resume(&mut self, source: Source, t: &Turn, rows: &mut Vec<Idea>) -> bool {
        let Some(ref k) = self.explicit_response(t) else {
            return false;
        };
        let Some(pending) = &mut self.pending else {
            return false;
        };
        if pending.patch.is_some() && self.events[*k].revision != pending.versions[*k] {
            // The named event was edited after this question opened.
            // Report the current version without applying the stale patch.
            if source.is_none() {
                rows.push(self.events[*k].project(t, Mode::Read, true))
            }
            return true;
        }
        if let Some((previous, revision)) = pending.resolved {
            if *k == previous {
                return false;
            }
            if pending.patch.is_some() {
                let old = &mut self.events[previous];
                if old.revision != revision {
                    return false;
                }
                let Some(restored) = old.past.pop() else {
                    return false;
                };
                old.live = restored;
                old.revision += 1;
                pending.versions[previous] = old.revision;
            }
        }
        let event = &mut self.events[*k];
        let mode = if let Some(patch) = &pending.patch {
            event.revise(patch, pending.source, source);
            Mode::Revise
        } else {
            Mode::Read
        };
        pending.resolved = Some((*k, event.revision));
        self.focus = Some(*k);
        if source.is_none() {
            let mut row = event
                .project(pending.request, mode, true)
                .signal("clarification", 2);
            if let Some(origin) = pending.source {
                row = row.via(origin)
            }
            rows.push(row);
        }
        true
    }
    fn candidates(&self, t: &Turn) -> Vec<usize> {
        let mut ids = (0..self.events.len()).collect::<Vec<_>>();
        if t.has(&["l autre"]) && self.events.len() == 2 {
            ids.retain(|k| Some(*k) != self.focus)
        } else if let Some(k) = ordinal(t).filter(|k| *k < self.events.len()) {
            return vec![k];
        } else if let Some(k) = self.focus.filter(|_| {
            old(t)
                || t.has(&[
                    "et maintenant",
                    "et au final",
                    "et ou",
                    "et quand",
                    "et avec qui",
                ])
        }) {
            if !ids.iter().any(|&i| self.events[i].affinity(t) > 0) {
                return vec![k];
            }
        }
        ids
    }
    fn read(&mut self, source: Source, t: &'a Turn, rows: &mut Vec<Idea>) {
        let all = self.candidates(t);
        let linked = all.iter().any(|&k| self.events[k].affinity(t) > 0);
        if all.is_empty() || !cues::query(t, linked) {
            return;
        }
        let (_, participant) = groups(&t.text);
        let unknown = participant.as_ref().is_some_and(|who| {
            !self.events.iter().any(|e| {
                (if e.live.clock.cancelled.is_some() {
                    e.past.last().unwrap_or(&e.live)
                } else {
                    &e.live
                })
                .actor
                .as_ref()
                .is_some_and(|a| contains_term(&normal(&a.value), &normal(who)))
            })
        }) || !linked && (named(t).is_some() || weekday(t).is_some());
        if unknown {
            if source.is_none() {
                rows.push(
                    Idea::new("task_agenda", Mode::Abstain, self.events[0].origin, 11)
                        .slot("composed_event", true)
                        .signal("composed_event", 3)
                        .slot("status", "unknown"),
                );
            }
            return;
        }
        let matched = select(&all, &self.events, t);
        if let [k] = matched.as_slice() {
            self.focus = Some(*k)
        } else {
            self.pending = Some(Pending {
                source,
                request: t,
                patch: None,
                candidates: matched,
                versions: vec![],
                resolved: None,
            });
        }
        if source.is_none() {
            for k in all {
                let event = &self.events[k];
                rows.push(
                    event
                        .project(t, Mode::Read, self.events.len() > 1)
                        .signal("matching_event", event.affinity(t).min(5) as i64),
                );
            }
        }
    }
    fn observe(&mut self, source: Source, t: &'a Turn, clause: &Turn, rows: &mut Vec<Idea>) {
        if question(clause) || !admissible(clause) {
            return;
        }
        let mut change = Change::new(clause);
        let mut name = named(clause);
        let mut related = None;
        if clause.has(&["la veille", "le lendemain"]) {
            let Some(last) = self.events.last() else {
                return;
            };
            let Some(d) = &last.live.clock.day else {
                return;
            };
            change.day = previous_day(&d.value, clause.has(&["le lendemain"]));
            related = d.source;
        }
        let relative = re(
            r"(?i)^(?:lundi|mardi|mercredi|jeudi|vendredi|samedi|dimanche|la veille|le lendemain)[ ,:]+(?:c['’]est |on a |il y a )?([\p{L}’'-]+(?: [\p{L}’'-]+){0,3})$",
        );
        if name.is_none()
            && change.day.is_some()
            && change.time.is_none()
            && change.place.is_none()
            && change.actor.is_none()
        {
            if let Some(c) = relative.captures(tidy(&clause.text)) {
                if !clause.has(&[
                    "je",
                    "tu",
                    "nous",
                    "il",
                    "elle",
                    "ce",
                    "pas",
                    "ou",
                    "matin",
                    "soir",
                    "plutot",
                    "finalement",
                    "rien",
                ]) {
                    name = Some(c[1].to_owned());
                }
            }
        }
        if clause.has(&["pas"]) {
            let Some((a, b)) = re(r"(?i)\bpas\b")
                .find(&clause.text)
                .map(|m| clause.text.split_at(m.start()))
            else {
                return;
            };
            let value = re(r"(?i)\s+mais\s+|,\s*")
                .find(b)
                .map_or(a, |m| &b[m.end()..]);
            change = Change::new(&Turn::new(value, "", ""));
            if change.empty() {
                return;
            }
        }
        // Either branch is a possibility, neither is an observation.
        let mut options = vec![];
        if let Some(m) = re(r"(?i)\s+ou\s+").find(&clause.text) {
            let left = Change::new(&Turn::new(&clause.text[..m.start()], "", ""));
            let right = Change::new(&Turn::new(&clause.text[m.end()..], "", ""));
            if left.empty() || right.empty() {
                return;
            }
            options = vec![left, right];
        }
        let anchored = name.is_some() || meeting(clause);
        let temporal = change.day.is_some() || change.time.is_some() || !options.is_empty();
        let start = anchored
            && !edit(t)
            && !change.cancel
            && (!change.empty() || !options.is_empty())
            && (temporal
                || clause.has(&[
                    "rdv",
                    "rendez vous",
                    "a lieu",
                    "on se retrouve",
                    "on se voit",
                    "on se rejoint",
                    "nous nous retrouvons",
                ]));
        if start {
            if self.events.len() >= 4 {
                return;
            }
            let name = name.take().unwrap_or_else(|| "rendez-vous".into());
            self.events.push(Appointment::new(name, source, t));
        } else if self.events.is_empty()
            || !(change.cancel
                || fragment(clause)
                    && !clause.has(&["au fait", "je", "j ai", "tu", "ils", "nous", "elle", "il"])
                || ordinal(clause).is_some()
                    && self.events.len() == 1
                    && !self.events[0].options.is_empty()
                || edit(t)
                    && (anchored
                        || clause.has(&[
                            "elle",
                            "il",
                            "ce sera",
                            "on se retrouve",
                            "ca passe",
                            "changement de plan",
                            "changement de lieu",
                            "on se voit",
                            "meme heure",
                            "meme jour",
                            "au lieu",
                            "decale",
                            "reporte",
                        ])))
        {
            return;
        }
        let mut candidates = if start {
            vec![self.events.len() - 1]
        } else {
            self.candidates(clause)
        };
        if !start {
            // A participant attached to a named event is a constraint.
            // A shared event noun never overrides an incompatible name.
            if name.is_some() || change.cancel {
                if let Some(person) = &change.actor {
                    candidates.retain(|&k| {
                        self.events[k]
                            .live
                            .actor
                            .as_ref()
                            .is_some_and(|x| contains_term(&normal(&x.value), &normal(person)))
                    });
                }
            }
            if candidates.is_empty() {
                if source.is_none() {
                    rows.push(
                        Idea::new("task_agenda", Mode::Abstain, self.events[0].origin, 11)
                            .slot("composed_event", true)
                            .signal("composed_event", 3)
                            .slot("status", "unknown"),
                    );
                }
                return;
            }
            if name.is_some()
                && !candidates
                    .iter()
                    .any(|&k| self.events[k].affinity(clause) > 0)
            {
                return;
            }
            candidates = select(&candidates, &self.events, clause);
        }
        let [k] = candidates.as_slice() else {
            if !change.empty() && options.is_empty() {
                if source.is_none() {
                    for &k in &candidates {
                        rows.push(self.events[k].project(t, Mode::Ask, true));
                    }
                }
                self.pending = Some(Pending {
                    source,
                    request: t,
                    patch: Some(change),
                    candidates,
                    versions: self.events.iter().map(|e| e.revision).collect(),
                    resolved: None,
                });
            }
            return;
        };
        let multiple = self.events.len() > 1;
        let event = &mut self.events[*k];
        if !options.is_empty() {
            event.revision += 1;
            event.options = options
                .into_iter()
                .map(|o| {
                    let mut s = event.live.clone();
                    s.update(&o, source, None);
                    s
                })
                .collect();
        } else if !event.options.is_empty() {
            event.apply_options(&change, source, ordinal(clause));
        } else if change.empty() {
            return;
        } else if start {
            event.live.update(&change, source, related)
        } else {
            event.revise(&change, source, None)
        }
        self.focus = Some(*k);
        if source.is_none() {
            rows.push(event.project(t, if start { Mode::Tell } else { Mode::Revise }, multiple));
        }
    }

    fn step(&mut self, source: Source, t: &'a Turn, rows: &mut Vec<Idea>) {
        if !admissible(t) {
            return;
        }
        let mut invitations = self
            .events
            .iter_mut()
            .filter(|e| e.guests.is_some() && e.live.clock.cancelled.is_none());
        if let (Some(event), None) = (invitations.next(), invitations.next()) {
            if event
                .guests
                .as_mut()
                .is_some_and(|g| g.step(t, source, &event.name, event.origin, rows))
            {
                return;
            }
        }
        if t.has(&[
            "ecris", "formule", "redige", "texto", "message", "prenom", "envoyer", "envoie",
            "demande", "exemple", "citation",
        ]) {
            return;
        }
        if self.resume(source, t, rows) {
            return;
        }
        if question(t) {
            self.read(source, t, rows);
            return;
        }
        if t.clauses.len() > 1 {
            for s in &t.clauses {
                self.observe(source, t, &Turn::new(s, "", ""), rows);
            }
        } else {
            self.observe(source, t, t, rows)
        }
    }
}

pub(super) fn extend(t: &Turn, history: &History<'_>, ideas: &mut Vec<Idea>) {
    if t.has(&[
        "minute",
        "minutes",
        "trajet",
        "duree",
        "combien",
        "lequel choisir",
        "partir",
        "commencer",
        "marge",
    ]) {
        return;
    }
    // Retain the typed clock observations and exact comparisons owned by
    // grounding. A recap of an agenda is an episode only and would erase
    // the operands needed by a subsequent ordering or interval query.
    if t.has(&["commence", "termine"])
        && t.clauses.iter().all(|span| {
            assertion(span, None).is_some_and(|(p, _, _)| field(&p.predicate) == "time")
        })
    {
        return;
    }
    if !history
        .iter()
        .any(|(_, turn)| meeting(turn) || named(turn).is_some() || weekday(turn).is_some())
    {
        return;
    }
    let mut agenda = Timeline::default();
    let mut rows = vec![];
    for &(source, turn) in history {
        if source.is_none() || turn.parent.is_empty() || turn.parent.starts_with("task_agenda") {
            agenda.step(source, turn, &mut rows)
        }
    }
    if rows.is_empty() {
        return;
    }
    let complex = agenda.events.len() > 1
        || agenda.events.iter().any(|e| {
            e.guests.is_some()
                || e.selected
                || !e.past.is_empty()
                || !e.options.is_empty()
                || e.live.actor.is_some()
                || e.live.place.is_some()
        });
    if !complex && !old(t) && !asks_place(t) && !t.has(&["avec qui", "qui vient", "qui participe"])
    {
        return;
    }
    if rows.len() > 1 && rows.iter().all(|i| i.mode == Mode::Tell) {
        let labels = rows
            .iter()
            .filter_map(|i| i.get("topic").map(str::to_string))
            .collect::<Vec<_>>();
        let mut summary = rows.remove(0);
        summary.slots.clear();
        ideas.push(
            summary
                .slot("composed_event", true)
                .slot("events", join(&labels, "et")),
        );
    } else {
        ideas.extend(rows)
    }
}

pub(super) fn render(i: &Idea) -> Option<String> {
    if i.get("attendance").is_some() {
        return attendance::render(i);
    }
    if let Some(events) = i.get("events") {
        return Some(format!("{}.", cap(&hypotheses::frames::shift(events))));
    }
    match i.get("status") {
        Some("cancelled") => {
            return Some(
                "Tu as indiqué une annulation. Aucun nouvel horaire n’est confirmé.".into(),
            );
        }
        Some("unknown") => {
            return Some("Je n’ai pas de rendez-vous confirmé pour cette demande.".into());
        }
        _ => {}
    }
    if let Some(options) = i.get("options") {
        return Some(format!(
            "Le choix reste ouvert. Tu préfères {} ?",
            hypotheses::frames::shift(options)
        ));
    }
    if i.mode == Mode::Ask {
        return Some(format!(
            "Tu parles de {} ?",
            hypotheses::frames::shift(i.get("topic")?)
        ));
    }
    let mut details = vec![i.get("event")?.to_owned()];
    if let Some(day) = i.get("day") {
        details.push(day.into())
    }
    if let Some(h) = i.get("deadline") {
        details.push(format!("à {h}"))
    }
    if let Some(place) = i.get("place") {
        details.push(place.into())
    }
    if let Some(actor) = i.get("participant") {
        details.push(format!("avec {actor}"))
    }
    let summary = hypotheses::frames::shift(&details.join(" "));
    let first = if i.get("historical").is_some() {
        format!("Auparavant, {summary}")
    } else {
        cap(&summary)
    };
    if let Some(missing) = i.get("missing") {
        Some(format!("{first}. Tu n’as pas précisé {missing}."))
    } else {
        Some(format!("{first}."))
    }
}
