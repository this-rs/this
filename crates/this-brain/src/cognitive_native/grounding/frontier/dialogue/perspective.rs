//! A description supplied by the speaker can answer a later question.
//! It can never upgrade a lack of perception into a sensor reading.
use super::*;

fn experience(t: &Turn) -> bool {
    t.question
        && t.has(&[
            "tu as deja",
            "t as deja",
            "as tu deja",
            "vous avez deja",
            "avez vous deja",
            "tu es deja alle",
            "t es deja alle",
            "tu as vecu",
            "ca vous est deja arrive",
            "tu as connu",
            "tu as ressenti",
            "tu en as deja",
            "tu l as deja",
        ])
        && !t.has(&[
            "dit",
            "demande",
            "repondu",
            "entendu",
            "vu",
            "ecrit",
            "envoye",
            "lu",
            "recu",
            "retenu",
            "trouve",
            "oublie",
            "appris",
            "termine",
            "donne",
            "corrige",
            "choisi",
            "redige",
            "compte",
            "decide",
            "propose",
            "garde",
            "quelque chose",
            "parle",
            "prevu",
            "note",
            "fait le calcul",
            "fait la liste",
            "fait ton choix",
        ])
}

fn color(t: &Turn) -> bool {
    t.question
        && t.has(&[
            "quelle couleur",
            "la couleur",
            "sa couleur",
            "quelle teinte",
            "de quelle couleur",
        ])
        && !t.has(&[
            "preferee",
            "favorite",
            "prefere",
            "aimes",
            "choisir",
            "choisis",
            "devrais",
            "j ai dit",
            "je t ai dit",
            "code",
            "signifie",
        ])
}

fn sight(t: &Turn) -> bool {
    matches!(
        sensors::perception_kind(&t.n),
        Some(sensors::PerceptionKind::Vision)
    ) || channel(t) == Some("sight")
}

fn pigment(t: &Turn) -> bool {
    !t.question
        && links::episode(t)
        && t.n.split_whitespace().count() <= 6
        && !t.has(&[
            "pas", "jamais", "non", "aucun", "ou", "et", "mais", "voudrais", "vais", "veux",
            "prefere", "aime", "chez",
        ])
        && t.has(&[
            "noir",
            "noire",
            "blanc",
            "blanche",
            "gris",
            "grise",
            "bleu",
            "bleue",
            "vert",
            "verte",
            "rouge",
            "rose",
            "jaune",
            "violet",
            "violette",
            "orange",
            "marron",
            "beige",
            "turquoise",
            "bordeaux",
            "kaki",
            "pourpre",
            "indigo",
            "cyan",
            "ocre",
            "brun",
            "brune",
        ])
        && (t.n.split_whitespace().count() <= 2
            || t.has(&[
                "il est", "elle est", "c est", "en fait", "plutot", "clair", "fonce", "foncee",
                "marine",
            ]))
}

fn personal_history(t: &Turn) -> bool {
    t.question
        && t.has(&[
            "souviens",
            "souvenez",
            "rappelles",
            "rappelez",
            "sais",
            "savez",
            "rappelle moi",
        ])
        && t.has(&[
            "mes vacances",
            "ma derniere",
            "mon dernier",
            "ma premiere",
            "mon premier",
            "la derniere fois",
            "notre derniere",
            "mon voyage",
            "quand j etais",
            "mon enfance",
            "mon anniversaire",
            "ma date",
            "mon age",
            "mon metier",
            "ma destination",
            "ou j ai",
            "ou je suis alle",
            "ou je suis partie",
            "ou je suis parti",
        ])
}

fn trip(t: &Turn) -> bool {
    t.has(&[
        "voyage",
        "vacances",
        "destination",
        "sejour",
        "sortie",
        "excursion",
        "balade",
        "promenade",
        "week end",
        "weekend",
        "parti",
        "partie",
        "je suis alle",
        "je suis allee",
    ])
}

fn contribution(t: &Turn, role: &str) -> bool {
    if t.question
        || !links::episode(t)
        || blocked(t)
        || t.n.split_whitespace().count() > 9
        || t.has(&[
            "pas",
            "jamais",
            "mais",
            "ou",
            "je pense",
            "j imagine",
            "je voudrais",
            "bientot",
            "demain",
            "je vais",
            "je dois",
            "je ne sais",
            "vais",
            "veux",
        ])
    {
        return false;
    }
    match role {
        "where" => {
            !t.has(&[
                "en meme temps",
                "a plus",
                "a bientot",
                "a la prochaine",
                "en ce moment",
                "en tout cas",
                "en train",
            ]) && re(concat!(
                r"^(?:non |finalement |correction )?",
                r"(?:c etait |je suis (?:parti|partie|alle|allee) |j etais )?",
                r"(?:a|en|au|aux|chez) .+$"
            ))
            .is_match(t.n.strip_prefix("en fait ").unwrap_or(&t.n))
        }
        "whom" => {
            re(concat!(
                r"^(?:en fait |non |finalement |correction )?",
                r"(?:c etait |j etais )?avec (?:mon|ma|mes|des|les|un|une) .+$"
            ))
            .is_match(&t.n)
                || re(r"(?i:^avec )\p{Lu}[\p{L}-]+$").is_match(tidy(&t.text))
        }
        _ => false,
    }
}

pub(super) fn expand(t: &Turn, prior: &[Turn], ideas: &mut Vec<Idea>) {
    if t.question {
        // The existing social exchange owns reciprocals referring to
        // a feeling. Its next turn still needs the original episode.
        let reciprocal = prior.first().is_some_and(|p| p.act.starts_with("social_"))
            && t.has(&["ca", "peur", "ressenti"]);
        let missing = if !reciprocal && experience(t) {
            Some("experience")
        } else if t.has(&["chez moi", "ici", "dehors", "a ma fenetre"])
            && t.has(&[
                "meteo",
                "il pleut",
                "pleuvoir",
                "il neige",
                "neiger",
                "quel temps",
                "temperature",
                "il fait chaud",
                "il fait froid",
                "quel temps fait",
            ])
            && !t.has(&["j ai dit", "je viens de dire", "je t ai dit"])
        {
            Some("weather")
        } else if t.has(&[
            "il m en veut",
            "elle m en veut",
            "il pense quoi",
            "elle pense quoi",
            "elle est fachee",
            "il est fache",
            "il est vexe",
            "elle est vexee",
            "il pense a moi",
            "elle pense a moi",
            "ce qu il pense",
            "ce qu elle pense",
        ]) {
            Some("mind")
        } else if t.has(&[
            "il va repondre",
            "elle va repondre",
            "il me repondra",
            "elle me repondra",
            "il va me repondre",
            "elle va me repondre",
            "va t il me repondre",
            "va t elle me repondre",
        ]) {
            Some("prediction")
        } else {
            None
        };
        if let Some(limit) = missing {
            ideas.push(social("social_limit", Mode::Abstain).slot("limit", limit));
        }
    }
    let source = t.question
        && (color(t)
            || t.has(&[
                "tu le sais",
                "tu le tiens",
                "tu sais ca",
                "cette info",
                "vous le savez",
            ]))
        && t.has(&["comment", "d ou", "pourquoi", "grace a quoi"])
        && t.has(&[
            "tu sais",
            "tu le sais",
            "tu la sais",
            "tu connais",
            "tu le connais",
            "tu la connais",
            "tu le tiens",
            "vous savez",
            "vous connaissez",
            "tu l as su",
            "tu peux le savoir",
            "tu sais ca",
            "vient cette info",
        ]);
    if (source || color(t) || pigment(t)) && prior.iter().any(sight) {
        let intent = if source {
            "source"
        } else if t.question {
            "attribute"
        } else {
            "describe"
        };
        ideas.push(
            social(
                "social_visual_report",
                if t.question { Mode::Read } else { Mode::Tell },
            )
            .slot("variable", "personal_description")
            .slot("intent", intent)
            .signal("visual_context", 2),
        );
        if t.question {
            let opening = if source {
                "social_limit"
            } else {
                "social_color_query"
            };
            ideas.push(social(opening, Mode::Abstain).slot("limit", "sight"))
        }
    }
    if !t.has(&[
        "avec",
        "ou",
        "souviens",
        "souvenez",
        "rappelles",
        "rappelez",
        "sais",
        "savez",
        "destination",
        "c etait",
        "je suis alle",
        "je suis allee",
        "j etais",
        "parti",
        "partie",
    ]) && !t.n.starts_with("a ")
        && !t.n.starts_with("en ")
        && !t.n.starts_with("au ")
    {
        return;
    }
    let travel = prior
        .iter()
        .take(8)
        .any(|p| p.operation == "social_trip_query")
        && (trip(t)
            || !t.question
            || t.n.split_whitespace().count() <= 4 && t.has(&["avec qui", "ou"]));
    if travel
        && (contribution(t, "where") || contribution(t, "whom"))
        && prior.first().is_some_and(|p| {
            matches!(
                p.operation.as_str(),
                "social_trip_query" | "social_trip_missing"
            ) || p.operation == "social_trip_detail"
                && t.has(&[
                    "en fait",
                    "correction",
                    "finalement",
                    "c etait",
                    "je suis alle",
                    "je suis allee",
                ])
        })
    {
        ideas.push(
            social("social_trip_detail", Mode::Tell)
                .slot("variable", "personal_description")
                .slot("intent", "detail"),
        )
    }
    if personal_history(t)
        || travel
            && t.question
            && t.has(&["avec qui", "ou", "quelle destination"])
            && (trip(t) || t.n.split_whitespace().count() <= 4)
    {
        let what = match (t.has(&["avec qui"]), t.has(&["ou", "destination"])) {
            (true, true) => "both",
            (true, _) => "whom",
            _ => "where",
        };
        if travel {
            ideas.push(
                social("social_trip_recall", Mode::Read)
                    .slot("variable", "personal_description")
                    .slot("intent", what)
                    .signal("trip_role", 2),
            );
        }
        let prior_detail = prior
            .iter()
            .any(|p| links::episode(p) && links::overlap(t, p) > 0);
        if !prior_detail || travel {
            let opening = if personal_history(t) && trip(t) {
                "social_trip_query"
            } else if travel {
                "social_trip_missing"
            } else {
                "social_limit"
            };
            ideas.push(
                social(opening, Mode::Abstain)
                    .slot("limit", if travel { "trip" } else { "history" })
                    .slot("intent", what),
            );
        }
    }
}

// Content words identify the object, independent of article and
// interrogative word order. Retain modifiers and short noun heads.
// An empty key denotes a deictic, never a wildcard over all objects.
fn color_target(t: &Turn) -> String {
    t.n.split_whitespace()
        .filter(|w| {
            !matches!(
                *w,
                "de" | "du"
                    | "quelle"
                    | "couleur"
                    | "teinte"
                    | "qu"
                    | "que"
                    | "est"
                    | "ce"
                    | "le"
                    | "la"
                    | "l"
                    | "les"
                    | "il"
                    | "elle"
                    | "et"
                    | "mon"
                    | "ma"
                    | "mes"
                    | "comment"
                    | "tu"
                    | "connais"
                    | "sais"
                    | "vous"
                    | "savez"
                    | "connaissez"
                    | "maintenant"
                    | "alors"
                    | "donc"
                    | "deja"
                    | "encore"
                    | "ca"
                    | "c"
                    | "quoi"
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn visual_forms(v: &View<'_>, i: &Idea) -> Vec<Idea> {
    let prior = &v.prior;
    let describe = i.get("intent") == Some("describe");
    let requested = if describe || v.now.has(&["sa couleur"]) || !color(&v.now) {
        String::new()
    } else {
        color_target(&v.now)
    };
    let mut forms = vec![];
    let mut end = 0;
    for (n, p) in prior
        .iter()
        .enumerate()
        .filter(|(_, p)| p.operation == "social_color_query")
    {
        // Only descriptions accepted for this question can be used.
        // Another question closes the interval, even if unanswered.
        let interval = end..n;
        end = n + 1;
        if !requested.is_empty() && requested != color_target(p) {
            continue;
        }
        let Some(k) = prior
            .iter()
            .enumerate()
            .skip(n + 1)
            .find_map(|(k, p)| sight(p).then_some(k))
        else {
            break;
        };
        let base = supported(i, n).via(k).slot("target", tidy(&p.text));
        let mut reports = interval
            .filter(|&j| prior[j].operation == "social_visual_report" && pigment(&prior[j]));
        if describe {
            if n == 0 {
                forms.push(base.slot("answer", tidy(&v.now.text)));
            } else if reports.next() == Some(0) && v.now.has(&["en fait", "plutot", "correction"]) {
                forms.push(
                    base.via(0)
                        .slot("answer", tidy(&v.now.text))
                        .signal("correction", 2),
                );
            }
        } else {
            for (rank, j) in reports.enumerate() {
                let value = tidy(&prior[j].text);
                let mut form = base
                    .clone()
                    .via(j)
                    .slot("answer", value)
                    .slot("source", value);
                if rank != 0 {
                    form = form.slot("incompatible", "superseded_description")
                }
                forms.push(form)
            }
        }
        break;
    }
    forms
}

fn trip_order(t: &Turn) -> Option<&'static str> {
    if t.has(&["avant dernier", "avant derniere", "precedent", "precedente"]) {
        Some("previous")
    } else if t.has(&["premier", "premiere"]) {
        Some("first")
    } else if t.has(&["dernier", "derniere"]) {
        Some("last")
    } else if t.has(&["deuxieme", "second", "seconde"]) {
        Some("second")
    } else {
        None
    }
}

pub(super) fn bind(v: &View<'_>, i: &Idea) -> Vec<Idea> {
    if i.kind == "social_visual_report" {
        return visual_forms(v, i);
    }
    let mut forms = vec![];
    let prior = &v.prior;
    let mut end = 0;
    let requested = trip_order(&v.now);
    for (n, p) in prior
        .iter()
        .enumerate()
        .take(8)
        .filter(|(_, p)| p.operation == "social_trip_query")
    {
        let start = end;
        end = n + 1;
        if requested.is_some() && requested != trip_order(p) {
            continue;
        }
        let mut candidate = supported(i, n);
        if let Some(order) = trip_order(p) {
            candidate = candidate.slot("ordinal", order)
        }
        let mut complete = true;
        for role in ["where", "whom"] {
            if i.get("intent") != Some(role) && i.get("intent") != Some("both") {
                continue;
            }
            if let Some(k) = (start..n).find(|&k| {
                prior[k].operation == "social_trip_detail" && contribution(&prior[k], role)
            }) {
                candidate = candidate.via(k).slot(role, tidy(&prior[k].text));
            } else {
                complete = false
            }
        }
        if complete {
            forms.push(candidate)
        }
        // A missing value for a trip cannot be supplied by an earlier
        // trip just because both accounts mention the same role.
        break;
    }
    forms
}

pub(super) fn render(v: &View<'_>, i: &Idea) -> Option<String> {
    let formal = v.formal
        || v.now.has(&["vous", "votre"])
        || i.origin.is_some_and(|n| v.prior[n].has(&["vous"]));
    let s = match i.kind {
        "social_limit" | "social_trip_query" | "social_trip_missing" | "social_color_query" => {
            match i.get("limit")? {
                "experience" => {
                    "Je n’ai pas de vécu personnel. Je peux en discuter, sans l’avoir fait moi-même."
                }
                "mind" => {
                    "Je ne peux pas savoir ce que cette personne pense. Il faudrait lui poser la question."
                }
                "prediction" => {
                    "Je ne peux pas savoir quand cette personne répondra, ni même si elle le fera."
                }
                "weather" => {
                    "Je n’ai pas de météo locale en direct. Je ne peux pas le vérifier d’ici."
                }
                "sight" => {
                    "Je ne peux pas distinguer cette couleur d’ici. De quelle couleur est-ce ?"
                }
                "trip" if i.get("intent") == Some("whom") => {
                    "Je ne sais pas qui était du voyage. Qui était là ?"
                }
                "trip" | "history" if formal => {
                    "Je ne retrouve pas cette information dans notre échange. Vous me la rappelez ?"
                }
                "trip" | "history" => {
                    "Je ne retrouve pas cette information dans notre échange. Tu me la rappelles ?"
                }
                _ => return None,
            }
        }
        "social_visual_report" => {
            let value = i.get("answer")?;
            let speech = if formal {
                "vous me l’avez indiqué"
            } else {
                "tu me l’as indiqué"
            };
            return Some(match i.get("intent")? {
                "describe" => format!(
                    "D’accord, « {value} ». Je me fie à {} description.",
                    if formal { "votre" } else { "ta" }
                ),
                "source" => format!(
                    "Je le sais parce que {speech} en écrivant « {value} ». Je ne l’ai pas vu moi-même."
                ),
                _ => format!(
                    "D’après {} description, « {value} ».",
                    if formal { "votre" } else { "ta" }
                ),
            });
        }
        "social_trip_detail" => {
            let text = tidy(&v.now.text);
            if v.now.has(&["je", "j"]) {
                return Some(format!(
                    "Merci pour la précision. {} « {text} ».",
                    if formal { "Vous dites" } else { "Tu dis" }
                ));
            }
            let shifted = hypotheses::frames::shift(text);
            let shifted = if formal {
                re(r"\b(?:ton|ta|tes)\b")
                    .replace_all(
                        &shifted,
                        |c: &regex::Captures<'_>| if &c[0] == "tes" { "vos" } else { "votre" },
                    )
                    .into_owned()
            } else {
                shifted
            };
            let mut chars = shifted.chars();
            return Some(format!(
                "D’accord, {}{}.",
                chars.next()?.to_lowercase(),
                chars.as_str()
            ));
        }
        "social_trip_recall" => {
            let spans = ["where", "whom"]
                .iter()
                .filter_map(|s| i.get(s))
                .map(|s| format!("« {s} »"))
                .collect::<Vec<_>>();
            return Some(format!(
                "{} {}.",
                if formal {
                    "Vous m’avez dit"
                } else {
                    "Tu m’as dit"
                },
                spans.join(" et ")
            ));
        }
        _ => return None,
    };
    Some(s.to_owned())
}
