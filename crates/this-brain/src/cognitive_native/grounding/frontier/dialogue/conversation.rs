//! A question about a topic (or an invitation to ask about it) has a
//! different object from a question about the interruption itself.
use super::*;

pub(super) fn followup(t: &Turn) -> bool {
    !t.has(&[
        "pas",
        "plus",
        "aucune",
        "sans",
        "jamais",
        "tutoie",
        "vouvoie",
        "courte",
        "bref",
        "surtout pas",
    ]) && (ask_back(t)
        || t.has(&[
            "me poser une question",
            "posez moi une question",
            "pose moi une autre question",
        ]))
        && t.has(&[
            "la dessus",
            "a ce sujet",
            "sur ca",
            "sur ce",
            "en rapport",
            "sur mon",
            "sur ma",
            "sur les",
            "sur le",
            "sur la",
            "sur cette",
            "sur mes",
            "sur tout ca",
        ])
}

fn history(t: &Turn) -> bool {
    t.has(&[
        "de quoi on parlait",
        "on parlait de quoi",
        "je te parlais de quoi",
        "je vous parlais de quoi",
        "de quoi je te parlais",
        "de quoi je vous parlais",
        "de quoi je parlais",
        "de quoi parlait on",
        "on en etait ou",
        "ou en etions nous",
        "quel etait le sujet",
        "on disait quoi",
        "je disais quoi",
        "qu est ce que je disais",
        "de quoi parlions nous",
        "de quoi te parlais je",
        "quel etait notre sujet",
        "reprenons le sujet",
        "revenons a ce que",
        "de quoi est ce qu on parlait",
    ])
}

fn aside(t: &Turn) -> bool {
    t.has(&[
        "au fait",
        "entre parentheses",
        "petite parenthese",
        "hors sujet",
        "au passage",
        "petit aparte",
        "rien a voir",
        "question a part",
        "ah mince",
        "oups",
        "attends une seconde",
        "une seconde",
        "je reviens",
        "petite pause",
    ])
}

fn interest(t: &Turn) -> bool {
    t.has(&[
        "ca t interesse",
        "ca vous interesse",
        "ca te tente d en parler",
        "tu veux que je te raconte",
        "tu veux en savoir plus",
        "tu veux savoir la suite",
        "je peux te raconter",
        "je peux vous raconter",
    ]) && !t.has(&["pas", "plus envie", "ou pas", "acheter", "vendre"])
}

fn story(t: &Turn) -> Option<&str> {
    // A task correction or an invitation to ask a question is not a
    // fresh first-person account, even if it contains a pronoun.
    if t.act.starts_with("grounding_v5_")
        && !matches!(
            t.operation.as_str(),
            "social_interest" | "social_celebrate" | "social_mixed" | "social_trip_detail"
        )
    {
        return None;
    }
    if !t.has(&["je", "j", "ma", "mon", "mes", "nous", "on", "moi"])
        || blocked(t)
        || invite(t)
        || historical(t)
        || ask_back(t)
        || tease(t)
        || presence(t)
        || t.has(&[
            "je m appelle",
            "appelle moi",
            "mon prenom",
            "pose moi",
            "demande moi",
            "merci",
            "je dois filer",
            "parenthese",
            "rien a voir",
            "a part",
            "je ne sais pas",
        ])
    {
        return None;
    }
    let linked = interest(t);
    if t.question && !linked {
        return None;
    }
    t.clauses.iter().find_map(|s| {
        let span = tidy(s);
        let source = if linked {
            let at = re(r"(?i)(?:^|[ ,.!]+)(?:ça|cela|tu veux|je peux)\b").find(span);
            &span[..at.map_or(span.len(), |a| a.start())]
        } else {
            span
        };
        let source = source.trim_matches([',', ' ']);
        let short = Turn::new(source, "", &t.act);
        (links::episode(&short)
            && short.n.split_whitespace().count() >= 3
            && short.has(&["je", "j", "ma", "mon", "mes", "nous", "on", "moi"])
            && !short.has(&[
                "je voudrais",
                "tu peux",
                "tu sais",
                "j aimerais que",
                "je veux que",
                "parle moi",
                "je dois te dire",
                "je te parle de quoi",
            ]))
        .then_some(source)
    })
}

pub(super) fn expand(t: &Turn, prior: &[Turn], ideas: &mut Vec<Idea>) {
    let prompt = followup(t);
    // The usual conversation-resume route can have an explicit topic
    // directive. Do not mask it with an empty personal account.
    let resume = history(t)
        && (!identity_dialogue::legacy(&t.n)
            || prior
                .iter()
                .take_while(|p| p.act != "directive")
                .any(|p| interest(p) || aside(p)));
    if resume || prompt {
        ideas.push(
            social("social_topic", if prompt { Mode::Ask } else { Mode::Read })
                .slot("variable", "personal_topic")
                .slot("intent", if prompt { "prompt" } else { "recall" })
                .signal("topic_reference", 2),
        );
        ideas.push(social("social_topic_unknown", Mode::Ask));
    }
    if interest(t) {
        ideas.push(social("social_interest", Mode::Ask));
    }
    if t.question
        && t.has(&[
            "on papote",
            "on discute",
            "on cause",
            "on bavarde",
            "on se parle",
            "un peu de compagnie",
        ])
        && t.n.split_whitespace().count() <= 7
        && !t.has(&["pas", "jamais", "plus", "de quoi", "qui", "avec"])
    {
        ideas.push(social("social_chat", Mode::Ask));
    }
    let conflicting = t.question
        && t.has(&[
            "contradictoire",
            "contradiction",
            "contradictoires",
            "les deux a la fois",
            "les deux en meme temps",
            "normal",
            "bizarre",
        ]);
    if conflicting
        || (!t.question && t.has(&["en meme temps", "aussi", "pourtant", "a la fois", "mais"]))
    {
        let mut reports = prior
            .iter()
            .take(6)
            .enumerate()
            .take_while(|(_, p)| !depart(p) && !stopping(p))
            .filter(|(_, p)| account::expressive(p));
        if let Some((n, first)) = reports.next() {
            let pair = if conflicting {
                reports.next().map(|(k, other)| (k, first, other))
            } else {
                Some((n, t, first))
            };
            if let Some((k, a, b)) = pair.filter(|(_, a, b)| account::contrasts(a, b)) {
                let (positive, negative) = if account::uplifted(a) { (a, b) } else { (b, a) };
                ideas.push(
                    supported(&social("social_mixed", Mode::Tell), n)
                        .via(k)
                        .slot(
                            "positive",
                            if positive.has(&["hate"]) {
                                "avoir hâte"
                            } else if positive.has(&["fier", "fiere"]) {
                                "ressentir de la fierté"
                            } else {
                                "se réjouir"
                            },
                        )
                        .slot(
                            "negative",
                            if negative.has(&["trac"]) {
                                "avoir le trac"
                            } else if negative.has(&["peur"]) {
                                "avoir peur"
                            } else {
                                "ressentir de l’inquiétude"
                            },
                        )
                        .signal("compatible_feelings", 2),
                );
            }
        }
    }
    if links::episode(t)
        && t.has(&[
            "j ai enfin",
            "j ai ose",
            "j ai saute le pas",
            "j ai reussi a",
            "j ai fini par",
            "j ai franchi le pas",
            "je suis fier de moi",
            "je suis fiere de moi",
            "je voulais feter",
            "je voulais surtout feter",
        ])
        && !t.has(&[
            "pas reussi",
            "perdu",
            "rate",
            "mal",
            "arrete de",
            "probleme",
            "rien",
            "peur de",
            "essaye",
            "honte",
            "regrette",
            "compris",
            "appris",
            "pu voir",
        ])
        && (t.text.contains('!')
            || prior.first().is_some_and(tease)
            || t.has(&["fier", "fiere", "feter", "ose"]))
    {
        ideas.push(social("social_celebrate", Mode::Tell));
    }
}

pub(super) fn bind(v: &View<'_>, i: &Idea) -> Vec<Idea> {
    let now = &v.now;
    let mut start = 0;
    let mut anchor = None;
    // 'Before X' selects a boundary. Sharing more words with X must
    // never make X the answer. Do not silently drop an unknown boundary.
    if let Some((_, tail)) = now.n.split_once("avant ") {
        let keys = links::terms(tail);
        anchor = v.prior.iter().position(|p| {
            (!keys.is_empty() && keys.is_subset(&p.terms))
                || (aside(p)
                    && matches!(
                        tail,
                        "la parenthese"
                            | "cette parenthese"
                            | "cet aparte"
                            | "ca"
                            | "l interruption"
                    ))
        });
        if let Some(n) = anchor {
            start = n + 1
        } else if !matches!(tail, "ca" | "cela") {
            return vec![];
        }
    }
    let mut forms = vec![];
    for (n, p) in v.prior.iter().enumerate().skip(start) {
        if depart(p) || stopping(p) {
            break;
        }
        let Some(source) = story(p) else { continue };
        if aside(p) {
            continue;
        }
        let mut form = supported(i, n)
            .slot("source", source)
            .slot("answer", source)
            .signal("invitation", i64::from(interest(p)));
        if let Some(k) = anchor {
            form = form.via(k).slot("boundary", &v.prior[k].id)
        }
        if i.get("intent") == Some("prompt") {
            form = form.signal("subject_match", 2 * links::overlap(now, p).min(4) as i64)
        }
        // Only comparable contributions affect the distance. A question
        // or a courtesy between them is not a newer personal account.
        form = form.signal("turn_order", 24_i64.saturating_sub(forms.len() as i64));
        forms.push(form);
    }
    forms
}

pub(super) fn render(v: &View<'_>, i: &Idea) -> Option<String> {
    let t = &v.now;
    let formal = v.formal || t.has(&["vous", "votre", "racontez"]);
    let quiet = no_prompt(t)
        || v.prior
            .iter()
            .take(3)
            .any(|p| no_prompt(p) || p.has(&["ne me pose plus de questions"]));
    let s = match i.kind {
        "social_topic" => {
            let source = i.get("source")?;
            if i.get("intent") == Some("prompt") {
                return Some(format!(
                    "Quand {} « {source} », quel détail {} le plus envie de raconter ?",
                    if formal { "vous dites" } else { "tu dis" },
                    if formal { "avez-vous" } else { "as-tu" }
                ));
            }
            return Some(format!(
                "{} « {source} ».",
                if formal {
                    "Vous me disiez"
                } else {
                    "Tu me disais"
                }
            ));
        }
        "social_topic_unknown" if formal => {
            "Je n’arrive pas à retrouver le sujet. Pouvez-vous me rappeler un détail ?"
        }
        "social_topic_unknown" => {
            "Je n’arrive pas à retrouver le sujet. Tu peux me rappeler un détail ?"
        }
        "social_interest" if formal => "Oui, je vous écoute. Racontez-moi !",
        "social_interest" => "Oui, je t’écoute. Raconte-moi !",
        "social_chat" if quiet && formal => "Avec plaisir, je vous laisse commencer.",
        "social_chat" if quiet => "Avec plaisir, je te laisse commencer.",
        "social_chat" if formal => "Avec plaisir ! De quoi aimeriez-vous parler ?",
        "social_chat" => "Avec plaisir ! Qu’est-ce que tu as en tête ?",
        "social_celebrate" if quiet => "Bravo ! Ça se fête !",
        "social_celebrate" if formal => "Bravo ! Quel moment vous a fait le plus plaisir ?",
        "social_celebrate" => "Bravo ! Quel moment t’a fait le plus plaisir ?",
        "social_mixed" => {
            return Some(format!(
                "{}On peut {} et {} en même temps.",
                if t.question {
                    "Ce n’est pas contradictoire. "
                } else {
                    ""
                },
                i.get("positive")?,
                i.get("negative")?
            ));
        }
        _ => return None,
    };
    Some(s.to_owned())
}
