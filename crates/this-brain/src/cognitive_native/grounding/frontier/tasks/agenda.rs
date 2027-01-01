//! Wall time, elapsed duration and a candidate departure have different
//! update laws. A queried departure can be compared again, never recalled
//! as an appointment.
use super::*;
mod attendance;
mod continuity;
pub(in crate::cognitive_native::grounding::frontier) use continuity::events;
mod cues;
pub(in crate::cognitive_native::grounding::frontier) fn event_name(t: &Turn) -> Option<String> {
    cues::named(t)
}

pub(super) fn extend(t: &Turn, history: &History<'_>, ideas: &mut Vec<Idea>) {
    continuity::extend(t, history, ideas);
}

pub(in crate::cognitive_native::grounding::frontier) fn wall(s: &str) -> Option<u32> {
    let pattern = re(r"(?i)\b\d{1,2}\s*(?:heures?|h|:)\s*\d{0,2}\b");
    let mut ts = pattern
        .find_iter(s)
        .filter_map(|m| anchors::clock(m.as_str()).map(|c| c.1));
    let n = normal(s);
    let mut mins = if let Some(x) = ts.next() {
        if ts.next().is_some() {
            return None;
        }
        x
    } else if contains_term(&n, "midi") && !contains_term(&n, "apres midi") {
        720
    } else if contains_term(&n, "minuit") {
        0
    } else {
        let (x, _) = quantities_in(s)
            .into_iter()
            .find(|(_, rest)| normal(rest).starts_with("heure"))?;
        anchors::clock(&format!("{}h", number(&x)))?.1
    };
    if mins < 720 && (n.contains("apres midi") || n.contains("du soir")) {
        mins += 720;
    }
    if n.contains("et dem") {
        mins += 30
    } else if n.contains("et quart") {
        mins += 15
    } else if n.contains("moins le quart") {
        mins = mins.checked_sub(15)?
    }
    (mins < 1440).then_some(mins)
}

pub(in crate::cognitive_native::grounding::frontier) fn duration(s: &str) -> Option<u32> {
    let mut qs = quantities_in(s).into_iter().filter_map(|(q, rest)| {
        let unit = normal(rest);
        let scale = match unit.split_whitespace().next()? {
            "minute" | "minutes" | "min" => 1u32,
            "heure" | "heures" | "h" => 60,
            _ => return None,
        };
        number(&q).parse::<u32>().ok()?.checked_mul(scale)
    });
    let x = qs.next()?;
    (x > 0 && x < 1440 && qs.next().is_none()).then_some(x)
}

fn event(t: &Turn) -> bool {
    t.has(&[
        "rendez vous",
        "rdv",
        "reunion",
        "seance",
        "cours",
        "arriver",
        "depart",
        "partir",
        "commencer",
        "commence",
        "etre",
        "sois",
        "servir",
        "train",
        "vol",
        "bus",
        "concert",
        "entretien",
        "atelier",
    ])
}
fn cancellation(t: &Turn) -> bool {
    !question(t)
        && !t.has(&["pas annule", "pas annulee", "pas d annulation"])
        && t.has(&[
            "annule",
            "annulee",
            "annulation",
            "n a plus lieu",
            "n aura pas lieu",
            "est supprime",
            "est supprimee",
            "plus de rendez vous",
        ])
}

fn weekday(t: &Turn) -> Option<String> {
    re(r"\b(?:lundi|mardi|mercredi|jeudi|vendredi|samedi|dimanche|demain|aujourd hui)\b")
        .find(&t.n)
        .map(|m| m.as_str().replace("aujourd hui", "aujourd’hui"))
}

pub(in crate::cognitive_native::grounding::frontier) fn hm(m: u32) -> String {
    format!("{} h {:02}", m / 60, m % 60)
}

#[derive(Clone, Default)]
struct Schedule {
    day: Option<Slot<String>>,
    target: Option<Slot<u32>>,
    elapsed: Option<Slot<u32>>,
    trials: Vec<Slot<u32>>,
    stage: Option<Slot<u32>>,
    cancelled: Option<Slot<()>>,
}

impl Schedule {
    fn apply(&mut self, source: Source, t: &Turn) -> bool {
        // A cancellation invalidates both slots and every derived trial.
        // Keep a negative witness so recall cannot fall back to the old date.
        if cancellation(t) {
            if self.target.is_none() && self.day.is_none() {
                return false;
            }
            *self = Self {
                cancelled: Some(Slot::new((), source)),
                ..Self::default()
            };
            return true;
        }
        let day = weekday(t);
        if t.has(&["pas", "jamais", "entre", "ou", "aucun", "annule", "annulee"]) {
            return false;
        }
        let interval = t.has(&[
            "met",
            "prend",
            "dure",
            "duree",
            "trajet",
            "reposer",
            "pendant",
            "minute",
            "minutes",
            "min",
            "de marche",
        ]);
        let time = wall(&t.text);
        if question(t) {
            if let Some(m) = time.filter(|_| self.elapsed.is_some()) {
                // A proposed intermediate deadline and a proposed departure
                // have opposite dependencies on the elapsed duration.
                if t.has(&["pour", "avant", "afin"])
                    && t.has(&[
                        "commencer",
                        "debuter",
                        "finir",
                        "terminer",
                        "a partir",
                        "demarrer",
                    ])
                {
                    self.stage = Some(Slot::new(m, source));
                } else if self.target.is_some() {
                    self.trials.push(Slot::new(m, source));
                } else {
                    return false;
                }
                return true;
            }
            return false;
        }
        if let Some(d) = interval.then(|| duration(&t.text)).flatten() {
            self.elapsed = Some(Slot::new(d, source));
            return true;
        }
        if !event(t) && self.day.is_none() && self.target.is_none() && self.elapsed.is_none() {
            return false;
        }
        if day.is_none() && time.is_none() {
            return false;
        }
        self.cancelled = None;
        if let Some(d) = day {
            self.day = Some(Slot::new(d, source))
        }
        if let Some(m) = time {
            self.target = Some(Slot::new(m, source));
            self.trials.clear();
            self.stage = None;
        }
        true
    }
    fn expand(&self, t: &Turn, touched: bool, ideas: &mut Vec<Idea>) {
        let ask_day = t.has(&["jour", "quand", "date"]);
        let ask_time = t.has(&["heure", "horaire", "quand", "quelle heure"]);
        if let Some(cancel) = &self.cancelled {
            if touched || question(t) && (ask_day || ask_time || event(t)) {
                ideas.push(
                    Idea::new("task_cancelled", Mode::Abstain, cancel.source, 13)
                        .slot("status", "cancelled"),
                );
            }
            return;
        }
        let decide = t.has(&[
            "lequel",
            "laquelle",
            "quel depart",
            "choisir",
            "prendre",
            "le mieux",
        ]);
        if let Some((stage, goal)) = self.stage.as_ref().zip(self.target.as_ref()) {
            if question(t) && t.has(&["combien de temps", "combien de minutes", "duree", "marge"]) {
                if let Some(minutes) = goal.value.checked_sub(stage.value) {
                    let gap = goal.attach(
                        Idea::new("task_gap", Mode::Propose, goal.source, 13),
                        "deadline",
                        hm(goal.value),
                    );
                    ideas.push(
                        stage
                            .attach(gap, "start", hm(stage.value))
                            .slot("minutes", minutes)
                            .signal("ordered", 2),
                    );
                }
            }
        }
        if !(touched || question(t) && (ask_day || ask_time || (decide && !self.trials.is_empty())))
        {
            return;
        }
        let mut read = Idea::new(
            "task_agenda",
            if touched { Mode::Revise } else { Mode::Read },
            self.target.as_ref().and_then(|x| x.source),
            if touched { 9 } else { 11 },
        );
        if let Some(day) = &self.day {
            read = day.attach(read, "day", &day.value)
        }
        if let Some(time) = &self.target {
            read = time.attach(read, "deadline", hm(time.value))
        }
        if !read.slots.is_empty() {
            if !touched
                && ((ask_day && !ask_time && self.day.is_none())
                    || (ask_time && !ask_day && self.target.is_none()))
            {
                read.mode = Mode::Abstain;
                read = read.slot("missing", if ask_day { "le jour" } else { "l’heure" });
            }
            ideas.push(read)
        }
        let Some(elapsed) = &self.elapsed else { return };
        if touched && elapsed.source.is_none() {
            let mut duration = elapsed.attach(
                Idea::new("task_duration", Mode::Tell, elapsed.source, 10),
                "minutes",
                elapsed.value,
            );
            if let Some(goal) = &self.target {
                duration = goal.attach(duration, "deadline", hm(goal.value));
            }
            ideas.push(duration);
        }
        let trial = self.trials.last().filter(|x| x.source.is_none());
        let backward = t.has(&[
            "partir",
            "commencer",
            "debuter",
            "au plus tard",
            "avant",
            "a partir",
            "demarrer",
            "quitter",
            "depart",
            "reposer",
        ]);
        if (!backward && trial.is_none() && !decide) || !question(t) {
            return;
        }
        let desired = self.stage.as_ref().filter(|x| x.source.is_none());
        let Some(target) = desired.or(self.target.as_ref()) else {
            return;
        };
        let Some(latest) = target.value.checked_sub(elapsed.value) else {
            return;
        };
        let mut base = target.attach(
            Idea::new("task_latest", Mode::Propose, target.source, 12),
            "deadline",
            hm(target.value),
        );
        base = elapsed
            .attach(base, "minutes", elapsed.value)
            .slot("latest", hm(latest))
            .signal("interval", 1);
        if desired.is_some() {
            base = base.signal("explicit_deadline", 3)
        }
        ideas.push(base.clone());
        if desired.is_some() {
            return;
        }
        for start in self
            .trials
            .iter()
            .filter(|x| x.source.is_none() || decide)
            .rev()
            .take(4)
        {
            let mut plan = start.attach(base.clone(), "start", hm(start.value));
            plan.kind = "task_trial";
            let end = start.value + elapsed.value;
            if end >= 1440 {
                continue;
            }
            let possible = end <= target.value;
            if decide && !possible {
                continue;
            }
            ideas.push(
                plan.slot("end", hm(end))
                    .slot("delta", target.value.abs_diff(end))
                    .slot("feasible", possible)
                    .signal("explicit_option", 2)
                    .signal("fits", i64::from(possible)),
            );
        }
    }
}

pub(super) fn expand(now: &Turn, history: &History<'_>, ideas: &mut Vec<Idea>) {
    // Distinct appointments keep separate partial calendars. A later
    // question may refer back past intervening events. Day and hour
    // fragments only modify the current calendar unless the anchor is named.
    let mut plans: Vec<(&Turn, Source, Schedule)> = vec![];
    let mut touched = false;
    for &(source, t) in history {
        let begins = event(t)
            && !cancellation(t)
            && !question(t)
            && !t.has(&[
                "finalement",
                "plutot",
                "decale",
                "reporte",
                "correction",
                "annule",
                "pas",
            ])
            && (wall(&t.text).is_some()
                || t.has(&[
                    "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche",
                    "demain",
                ]));
        if begins || plans.is_empty() {
            plans.push((t, source, Schedule::default()));
        }
        if cancellation(t) && plans.len() > 1 {
            // A named cancellation may address a less recent event.
            let mut candidates = plans
                .iter()
                .enumerate()
                .filter(|(_, (_, _, p))| p.day.is_some() || p.target.is_some())
                .map(|(k, (root, _, _))| (links::overlap(t, root), k))
                .collect::<Vec<_>>();
            candidates.sort_unstable();
            if let Some((score, k)) = candidates.pop() {
                if candidates.last().is_some_and(|(other, _)| *other == score) {
                    // Neither calendar has been identified. No schedule
                    // based on that cancellation is safe to project.
                    if source.is_none() {
                        for (_, idx) in candidates
                            .into_iter()
                            .chain([(score, k)])
                            .filter(|(s, _)| *s == score)
                        {
                            let (root, src, _) = &plans[idx];
                            ideas.push(
                                Idea::new("task_cancelled", Mode::Ask, *src, 14)
                                    .slot("topic", tidy(&root.text)),
                            );
                        }
                    }
                    return;
                }
                plans[k..].rotate_left(1)
            }
        }
        let Some((_, _, plan)) = plans.last_mut() else {
            continue;
        };
        touched = plan.apply(source, t);
    }
    let multiple = plans.len() > 1;
    for (k, (root, source, plan)) in plans.into_iter().rev().take(4).enumerate() {
        if k > 0 && (touched || !question(now)) {
            break;
        }
        let before = ideas.len();
        plan.expand(now, touched, ideas);
        if !multiple {
            continue;
        }
        let common = links::overlap(now, root);
        for i in &mut ideas[before..] {
            i.slots.insert("topic", tidy(&root.text).to_owned());
            if let Some(s) = source {
                if !i.support.contains(&s) {
                    i.support.push(s)
                }
            }
            if common > 0 {
                i.signals.push(("matching_event", common.min(3) as i64))
            }
        }
    }
}

pub(super) fn render(i: &Idea) -> Option<String> {
    if i.get("composed_event") == Some("true") {
        return continuity::render(i);
    }
    Some(match i.kind {
        "task_cancelled" => {
            "Tu as signalé une annulation. Je n’ai pas de nouvel horaire confirmé.".to_owned()
        }
        "task_agenda" => {
            let day = i.get("day").unwrap_or("");
            let time = i
                .get("deadline")
                .map(|x| format!("à {x}"))
                .unwrap_or_default();
            let known = format!("{day} {time}");
            if let Some(m) = i.get("missing") {
                format!("Tu as indiqué {}, mais pas {m}.", known.trim())
            } else {
                format!("C’est prévu {}.", known.trim())
            }
        }
        "task_gap" => format!(
            "De {} à {}, il te resterait {} minutes.",
            i.get("start")?,
            i.get("deadline")?,
            i.get("minutes")?
        ),
        "task_duration" => format!("Je compte {} minutes pour cette étape.", i.get("minutes")?),
        "task_latest" => format!(
            "Pour finir à {}, commence au plus tard à {} ({} minutes).",
            i.get("deadline")?,
            i.get("latest")?,
            i.get("minutes")?
        ),
        "task_trial" => {
            let verdict = match (i.get("feasible")?, i.get("delta")?) {
                ("true", "0") => "tout juste à l’heure".to_string(),
                ("true", d) => format!("avec {d} min de marge"),
                (_, d) => format!("soit {d} min trop tard"),
            };
            format!(
                "En partant à {}, tu arriverais à {}, {verdict}.",
                i.get("start")?,
                i.get("end")?
            )
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancellation_invalidates_both_slots_but_a_question_cannot_cancel() {
        let mut plan = Schedule::default();
        plan.apply(
            Some(2),
            &Turn::new("Mon rendez-vous est mardi à 14 h.", "", ""),
        );
        plan.apply(Some(1), &Turn::new("Le rendez-vous est annulé ?", "", ""));
        assert!(plan.target.is_some());
        assert!(plan.apply(Some(0), &Turn::new("Le rendez-vous est annulé.", "", "")));
        assert!(plan.target.is_none() && plan.day.is_none());
        let mut ideas = vec![];
        plan.expand(&Turn::new("Quel jour déjà ?", "", ""), false, &mut ideas);
        assert_eq!(ideas[0].kind, "task_cancelled");
        assert_eq!(ideas[0].support, vec![0]);
    }

    #[test]
    fn speculative_time_is_never_an_appointment() {
        let mut plan = Schedule::default();
        plan.apply(Some(1), &Turn::new("Mon rendez-vous est jeudi.", "", ""));
        plan.apply(Some(0), &Turn::new("C'est à 14 h ?", "", ""));
        assert!(plan.target.is_none());
    }
}
