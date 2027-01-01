//! An invitation is not a commitment. Only a speaker assertion about
//! a named guest can change their answer.
use super::*;

#[derive(Clone, Copy, PartialEq)]
enum Reply {
    Pending,
    Yes,
    No,
}
// Do not take a verb prefix as an RSVP. The whole speaker clause
// must concern attendance, without an unrelated destination or date.
fn declaration(t: &Turn, person: &str, event: &str) -> Option<Reply> {
    let actor = normal(person);
    let occasion = normal(event);
    t.clauses
        .iter()
        .flat_map(|clause| clause.split(','))
        .find_map(|clause| {
            let n = normal(clause);
            let text = n.strip_prefix("finalement ").unwrap_or(&n);
            let tail = text.strip_prefix(&actor)?.strip_prefix(' ')?;
            let answer = if let Some((verb, target)) = tail.split_once(" a ") {
                let topic = target
                    .strip_prefix("la ")
                    .or_else(|| target.strip_prefix("l "))
                    .unwrap_or(target);
                if topic != occasion {
                    return None;
                }
                verb
            } else {
                tail
            };
            match answer {
                "vient"
                | "viendra"
                | "sera la"
                | "a dit oui"
                | "confirme"
                | "confirme sa presence"
                | "a confirme"
                | "a confirme sa presence"
                | "participe" => Some(Reply::Yes),
                "ne vient pas" | "vient pas" | "ne vient plus" | "ne peut pas venir"
                | "ne viendra pas" | "a dit non" | "se desiste" | "ne sera pas la" => {
                    Some(Reply::No)
                }
                _ => None,
            }
        })
}
#[derive(Default)]
pub(super) struct Guests {
    people: BTreeMap<String, Slot<Reply>>,
}

impl Guests {
    pub(super) fn requested(t: &Turn, source: Source) -> Option<Self> {
        let c = re(r"(?i)\b(?:attends?|attendons|en attente de) (?:les? |des |la |une )?(?:confirmations?|réponses?) (?:de |d['’])(.+)").captures(tidy(&t.text))?;
        let mut people = BTreeMap::new();
        for group in re(r"(?i),\s*|\s+et\s+").split(&c[1]) {
            let name = group
                .trim()
                .trim_start_matches("de ")
                .trim_start_matches("d’")
                .trim_start_matches("d'");
            if !name.starts_with(char::is_uppercase) || !valid_name(name) {
                return None;
            }
            people.insert(name.to_owned(), Slot::new(Reply::Pending, source));
        }
        (1..=6).contains(&people.len()).then_some(Self { people })
    }
    pub(super) fn step(
        &mut self,
        t: &Turn,
        source: Source,
        name: &str,
        origin: Source,
        rows: &mut Vec<Idea>,
    ) -> bool {
        let follow = t.has(&[
            "relancer",
            "relance",
            "recontacter",
            "qui rappeler",
            "en attente",
            "qui manque",
            "reste a confirmer",
        ]);
        let ask = question(t);
        let draft = t.has(&["ecris", "redige", "formule", "propose"])
            && t.has(&["message", "question", "texto", "sms"])
            && !t.has(&["envoie", "envoyer", "contacte"])
            && t.has(&[
                "lui",
                "relance",
                "confirmer",
                "confirme",
                "presence",
                "confirmation",
            ]);
        let attendance = t.has(&[
            "vient",
            "viendra",
            "seront la",
            "sera la",
            "confirme",
            "confirment",
            "a dit oui",
            "a dit non",
            "participe",
            "desiste",
            "repondu",
            "present",
            "presente",
        ]);
        if !(follow || attendance || draft) {
            return false;
        }
        let mut named = vec![];
        let mut changed = false;
        for (person, status) in &mut self.people {
            if !contains_term(&t.n, &normal(person)) {
                continue;
            }
            named.push(person.clone());
            if !ask
                && !draft
                && attendance
                && !t.has(&[
                    "pense",
                    "crois",
                    "sais",
                    "aimerais",
                    "pourrait",
                    "doit",
                    "demande",
                    "pas encore",
                    "pas confirme",
                    "pas repondu",
                ])
            {
                if let Some(answer) = declaration(t, person, name) {
                    *status = Slot::new(answer, source);
                    changed = true;
                }
            }
        }
        if !ask && !draft && !changed {
            return false;
        }
        if source.is_some() {
            return true;
        }
        let mut row = Idea::new(
            "task_agenda",
            if ask { Mode::Read } else { Mode::Revise },
            origin,
            11,
        )
        .slot("composed_event", true)
        .slot("event", name)
        .signal("composed_event", 3);
        for guest in self.people.values() {
            if let Some(s) = guest.source {
                row = row.via(s)
            }
        }
        let names = |reply| {
            self.people
                .iter()
                .filter(|(_, r)| r.value == reply)
                .map(|(n, _)| n.clone())
                .collect::<Vec<_>>()
        };
        let pending = names(Reply::Pending);
        if draft || follow {
            // The named recipient takes precedence. Only a pronoun
            // can be resolved from the remaining invitations.
            let recipients = if draft && !named.is_empty() {
                &named
            } else {
                &pending
            };
            if draft && (recipients.len() != 1 || named.is_empty() && !t.has(&["lui"])) {
                return false;
            }
            row.mode = if draft { Mode::Propose } else { Mode::Read };
            rows.push(
                row.slot("attendance", if draft { "draft" } else { "follow" })
                    .slot("names", join(recipients, "et")),
            );
        } else if ask
            && named.is_empty()
            && self.people.len() > 1
            && !t.has(&["qui", "tous", "les deux"])
        {
            for person in self.people.keys() {
                rows.push(
                    row.clone()
                        .slot("topic", person)
                        .slot("attendance", "choose"),
                );
            }
        } else {
            if named.is_empty() {
                named = self.people.keys().cloned().collect()
            }
            let mut replies = vec![];
            for person in named {
                let text = match self.people[&person].value {
                    Reply::Pending => {
                        row.mode = Mode::Abstain;
                        format!("Je n’ai pas de confirmation pour {person}.")
                    }
                    Reply::Yes => format!("{person} a confirmé sa présence."),
                    Reply::No => format!("{person} ne vient pas."),
                };
                replies.push(text);
            }
            rows.push(
                row.slot("attendance", "status")
                    .slot("replies", replies.join(" ")),
            );
        }
        true
    }
}
pub(super) fn render(i: &Idea) -> Option<String> {
    Some(match i.get("attendance")? {
        "draft" => format!("{}, est-ce que tu confirmes ta présence ?", i.get("names")?),
        "follow" if i.get("names")?.is_empty() => "Tout le monde a répondu.".to_owned(),
        "follow" => format!("Il reste à relancer {}.", i.get("names")?),
        "status" => i.get("replies")?.to_owned(),
        _ => return None,
    })
}
