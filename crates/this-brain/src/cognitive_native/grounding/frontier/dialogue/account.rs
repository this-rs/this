//! Track affect and the phase of a narrated event independently. Both
//! axes can support responses. Neither licenses a diagnostic proposition.
use super::*;

fn personal(t: &Turn) -> bool {
    t.has(&[
        "je", "j", "moi", "me", "mon", "ma", "mes", "m a", "m ont", "m en", "m arrive", "nous",
    ])
}

pub(super) fn achievement(t: &Turn) -> bool {
    t.has(&[
        "j ai reussi",
        "j ai gagne",
        "j ai decroche",
        "j ai obtenu",
        "j ai enfin pu",
        "j ai ete pris",
        "j ai ete prise",
        "j ai ete accepte",
        "j ai ete acceptee",
        "j ai ete admis",
        "j ai ete admise",
        "j ai eu mon diplome",
        "j ai eu mon permis",
        "j ai eu mon bac",
        "j ai eu ma promotion",
        "j ai mon permis",
        "j ai mon diplome",
        "j ai fini",
        "j y suis arrive",
        "j y suis arrivee",
        "j ai trouve du travail",
        "on a gagne",
        "on a reussi",
        "c est gagne",
        "j ai retrouve",
        "j ai tout bon",
    ]) && !t.has(&[
        "pas",
        "rien",
        "jamais",
        "peine",
        "tort",
        "mal",
        "perdu",
        "peur",
        "trop tard",
        "probleme",
        "rater",
        "par",
        "serais",
        "reussirais",
    ])
}

fn concluded(t: &Turn) -> bool {
    t.has(&[
        "c est fini",
        "c est termine",
        "c est fait",
        "c est passe",
        "c est regle",
        "ca y est",
        "c est derriere moi",
        "j ai termine",
        "je viens de finir",
        "je sors de",
        "j en sors",
        "c est bon maintenant",
        "je l ai fait",
        "c est resolu",
        "ca s est bien passe",
        "ca s est mal passe",
        "applaudi",
        "applaudissements",
        "ca a marche",
    ]) && !t.has(&[
        "pas",
        "presque",
        "bientot",
        "pas encore",
        "peut etre",
        "quand",
        "avant",
    ])
}

fn pending(t: &Turn) -> bool {
    personal(t)
        && t.has(&[
            "dans une minute",
            "dans un instant",
            "dans quelques",
            "minutes",
            "demain",
            "bientot",
            "dans une heure",
            "dans deux heures",
            "je m apprete",
            "je vais passer",
            "mon premier",
            "ma premiere",
            "mon tout premier",
            "ma toute premiere",
            "je passe",
            "j attends",
            "je dois passer",
            "c est le grand jour",
            "je dois parler",
            "je monte sur",
            "avant de",
            "ce soir",
        ])
        && !t.has(&[
            "hier",
            "j avais",
            "avant hier",
            "j ai perdu",
            "j ai rate",
            "j ai passe",
            "c etait",
            "il y a",
            "budget",
            "achete",
            "acheter",
            "choisir",
            "cherche",
        ])
}

// Keep coexisting states, including mixed feelings. An explicit negation
// cancels the reading. "Plus" alone does not negate an adjective.
fn feelings(t: &Turn) -> Vec<&'static str> {
    if t.clauses.len() < 2
        || t.question
        || t.has(&[
            "si", "selon", "imagine", "on dit", "il dit", "elle dit", "j ai dit", "je dis",
        ])
    {
        return clause_feelings(t);
    }
    let mut readings = vec![];
    for clause in &t.clauses {
        let span = Turn::new(clause, &t.id, &t.act);
        for state in clause_feelings(&span) {
            if !readings.contains(&state) {
                readings.push(state)
            }
        }
    }
    readings
}

fn clause_feelings(t: &Turn) -> Vec<&'static str> {
    if t.question
        || t.n.is_empty()
        || t.has(&[
            "si",
            "imagine",
            "peut etre",
            "serais",
            "pourrais",
            "j ai dit",
            "je dis",
            "on dit",
            "il dit",
            "elle dit",
            "selon",
            "tu crois",
            "je serais",
            "je voudrais etre",
            "tu es",
            "vous etes",
            "tu sembles",
            "il se sent",
            "elle se sent",
        ])
    {
        return vec![];
    }
    let mut fields = vec![];
    if t.has(&[
        "ca va mieux",
        "je vais mieux",
        "je me sens mieux",
        "je suis soulage",
        "je suis soulagee",
        "je n ai plus peur",
        "je suis rassure",
        "je suis rassuree",
        "plus de stress",
        "ca s arrange",
        "ca va beaucoup mieux",
        "ca me soulage",
        "tout va mieux",
    ]) && !t.has(&["pas", "jamais"])
    {
        fields.push("relief")
    }
    if t.has(&[
        "ca ne va pas",
        "ca va pas",
        "pas terrible",
        "pas la forme",
        "pas en forme",
        "pas le moral",
        "bof",
        "pas bien",
        "pas trop la forme",
        "pas mon jour",
        "je vais mal",
        "pas tres bien",
        "pas tres fort",
        "ca va mal",
        "moral a zero",
        "pas top",
        "journee difficile",
        "journee de merde",
        "journee pourrie",
    ]) && !t.has(&[
        "lui",
        "eux",
        "elle",
        "ce choix",
        "ce que",
        "avec cette",
        "avec ce",
        "pour moi si",
    ]) {
        fields.push("low")
    }
    if !personal(t) && t.n.split_whitespace().count() > 4 {
        return fields;
    }
    if t.has(&[
        "pas",
        "jamais",
        "sans",
        "n ai plus",
        "ne suis plus",
        "ne me sens plus",
        "plus de",
        "pas du tout",
        "plus du tout",
        "pas vraiment",
        "pas si",
        "pas envie",
    ]) {
        return fields;
    }
    let actor = t.has(&[
        "je suis",
        "je me sens",
        "je reste",
        "je deviens",
        "ca me",
        "j ai",
        "ca m",
        "j en",
        "je stresse",
        "je tremble",
        "je panique",
        "mes mains",
        "moi",
        "je m ennuie",
        "je flippe",
        "je redoute",
        "je suis un peu",
    ]) || t.n.split_whitespace().count() <= 3;
    if !actor
        || t.has(&[
            "il est",
            "elle est",
            "qui est",
            "qui se sent",
            "mon frere est",
            "ma soeur est",
        ])
    {
        return fields;
    }
    if t.has(&[
        "stress",
        "stresse",
        "stressee",
        "trac",
        "peur",
        "nerveux",
        "nerveuse",
        "angoisse",
        "angoissee",
        "inquiet",
        "inquiete",
        "anxieux",
        "anxieuse",
        "panique",
        "flippe",
        "tremble",
        "tremblent",
        "boule au ventre",
        "noeud au ventre",
        "redoute",
        "pression",
        "tendu",
        "tendue",
        "intimide",
        "intimidee",
    ]) {
        fields.push("anxious")
    }
    if t.has(&[
        "fatigue",
        "fatiguee",
        "creve",
        "crevee",
        "epuise",
        "epuisee",
        "lessive",
        "lessivee",
        "claque",
        "claquee",
        "vane",
        "vanee",
        "vanne",
        "vannee",
        "dormi trop peu",
        "mal dormi",
        "sommeil",
        "sur les rotules",
        "a plat",
        "ereinte",
        "ereintee",
        "rince",
        "rincee",
    ]) {
        fields.push("tired")
    }
    if t.has(&[
        "triste",
        "deprime",
        "deprimee",
        "decu",
        "decue",
        "seul",
        "seule",
        "solitude",
        "malheureux",
        "malheureuse",
        "a bout",
        "chagrin",
        "frustre",
        "frustree",
        "en colere",
        "agace",
        "agacee",
        "enerve",
        "enervee",
        "envie de pleurer",
        "j en ai marre",
        "perdu mon",
        "perdu ma",
        "m en veux",
        "honte",
    ]) {
        fields.push("low")
    }
    if t.has(&["m ennuie", "rien a faire", "ennui"]) {
        fields.push("bored")
    }
    if t.has(&[
        "heureux",
        "heureuse",
        "ravi",
        "ravie",
        "content",
        "contente",
        "genial",
        "super bien",
        "trop bien",
        "bonne humeur",
        "aux anges",
        "hate",
        "fier",
        "fiere",
        "formidable",
        "impatient",
        "impatiente",
        "de bonne humeur",
        "en pleine forme",
    ]) {
        fields.push("up")
    }
    fields
}
// Do not take priority over a grounded event, health report or an
// existing social exchange. Only a situated bodily cue can disambiguate
// an apparent project verb before entering the ordinary fallback.
pub(super) fn somatic_signal(t: &Turn) -> bool {
    t.has(&[
        "tremblent",
        "je tremble",
        "noeud au ventre",
        "boule au ventre",
    ]) && pending(t)
        && expressive(t)
        && !historical(t)
}

pub(super) fn expressive(t: &Turn) -> bool {
    links::episode(t) && (!feelings(t).is_empty() || achievement(t) || concluded(t) && personal(t))
}

pub(super) fn expand(v: &View<'_>, ideas: &mut Vec<Idea>) {
    let t = &v.now;
    if !links::episode(t) || stopping(t) {
        return;
    }
    let states = feelings(t);
    // After an outcome, effort markers elaborate that outcome. Never
    // reopen the old challenge as if the speaker still had to face it.
    if v.prior.first().is_some_and(achievement)
        && t.has(&[
            "essai",
            "essais",
            "tentative",
            "tentatives",
            "apres plusieurs",
            "j ai failli abandonner",
            "j y croyais plus",
            "j avais perdu espoir",
            "j ai persiste",
            "j ai insiste",
            "efforts",
            "persevere",
        ])
        && !t.has(&[
            "demain",
            "je vais",
            "je dois",
            "pas encore",
            "pas reussi",
            "annule",
            "rate",
            "echoue",
        ])
    {
        ideas.push(
            Idea::new("social_account", Mode::Tell, Some(0), 10)
                .slot("stance", "effort")
                .slot("phase", "after")
                .signal("outcome_elaboration", 1),
        );
    }
    let won = achievement(t);
    let done = concluded(t) || won;
    let failed = t.has(&[
        "j ai rate",
        "j ai manque",
        "j ai echoue",
        "j ai loupe",
        "je me suis plante",
        "je me suis plantee",
        "j ai pas reussi",
        "je n ai pas reussi",
        "ca s est mal passe",
        "ca n a pas marche",
        "ca a rate",
        "echec",
        "recale",
        "recalee",
    ]);
    let next = !done && !failed && pending(t);
    let starts = t.has(&[
        "c est",
        "en fait",
        "parce que",
        "a cause de",
        "c etait",
        "c est que",
        "j ai",
        "je viens",
        "ce qui",
        "ma journee",
        "ca a",
        "le probleme",
        "comme",
        "on m a",
    ]);
    let resume = t.has(&[
        "de retour",
        "me revoila",
        "je suis revenu",
        "je suis revenue",
        "je suis de retour",
    ]);
    // Elaborations and outcomes may complete a previously open account.
    // Don't cross a closed account to explain a subsequent one.
    let mut cause = None;
    let mut event = None;
    for (n, p) in v.prior.iter().take(5).enumerate() {
        if depart(p) || stopping(p) || concluded(p) || achievement(p) {
            break;
        }
        if !links::episode(p) {
            continue;
        }
        if event.is_none() && pending(p) {
            event = Some(n)
        }
        if cause.is_none() && !feelings(p).is_empty() {
            cause = Some(n)
        }
    }
    if (won || done || next || failed || !states.is_empty()) && personal(t) {
        ideas.push(Idea::new("social_account", Mode::Tell, None, 5).slot("stance", "acknowledge"))
    }
    if !states.is_empty() {
        for state in &states {
            let association = event.filter(|&k| k <= 1 || links::overlap(t, &v.prior[k]) > 0);
            let mut idea = Idea::new("social_feeling", Mode::Tell, association, 10)
                .slot("stance", state)
                .signal("first_person", i64::from(personal(t)));
            if let Some(k) = cause.filter(|&k| feelings(&v.prior[k]).contains(state)) {
                idea = idea.via(k).slot("persistent", true)
            }
            if next || association.is_some() {
                idea = idea.slot("phase", "before").signal("anticipated", 1)
            }
            if states.contains(&"up") && states.contains(&"anxious") && *state == "anxious" {
                idea = idea.slot("mixed", true).signal("ambivalence", 2)
            }
            ideas.push(idea);
        }
    }
    if done || failed {
        let prior = event.or(cause);
        let outcome = if failed {
            "setback"
        } else if won || t.has(&["applaudi", "applaudissements", "ca a marche", "bien passe"]) {
            "success"
        } else {
            "completed"
        };
        let mut idea = Idea::new(
            "social_outcome",
            Mode::Tell,
            prior,
            if outcome == "completed" { 9 } else { 12 },
        )
        .slot("phase", "after")
        .slot("outcome", outcome)
        .signal("pending_event", i64::from(event.is_some()) * 2);
        if let Some(k) = cause {
            idea = idea.via(k).signal("prior_affect", 1)
        }
        ideas.push(idea);
    } else if next || resume && event.is_some() {
        ideas.push(
            Idea::new("social_account", Mode::Ask, event, 7)
                .slot("stance", if resume { "outcome" } else { "anticipate" }),
        );
    }
    if let Some(k) = cause.filter(|_| starts && !done && !failed && states.is_empty()) {
        let action = if next {
            "anticipate"
        } else if t.has(&[
            "perdu", "mort", "morte", "deces", "parti", "partie", "quitte",
        ]) {
            "sympathy"
        } else {
            "elaborate"
        };
        ideas.push(
            Idea::new("social_account", Mode::Tell, Some(k), 9)
                .slot("stance", action)
                .slot("previous", feelings(&v.prior[k]).join("+"))
                .signal("adjacent", i64::from(k == 0)),
        );
    }
}

pub(super) fn render(v: &View<'_>, i: &Idea) -> Option<String> {
    let quiet = no_prompt(&v.now)
        || v.prior
            .iter()
            .take(2)
            .any(|p| no_prompt(p) || p.has(&["ecoute moi", "pas de conseil", "pas de conseils"]));
    let (main, prompt) = match i.kind {
        "social_outcome" => match i.get("outcome")? {
            "success" if i.origin.is_some() => (
                "Bravo ! Quel chemin depuis tout à l’heure !",
                "Comment tu te sens maintenant ?",
            ),
            "success" => ("Bravo, félicitations !", "Tu as envie de me raconter ?"),
            "setback" => ("Oh, je suis désolée.", "Tu veux en parler ?"),
            _ => ("Et voilà, c’est fait.", "Comment ça s’est passé ?"),
        },
        "social_account" => match i.get("stance")? {
            "effort" => ("Ça a dû demander de la persévérance. Bravo !", ""),
            "sympathy" => ("Je suis désolée. Je t’écoute.", ""),
            "outcome" => ("Te revoilà !", "Comment ça s’est passé ?"),
            "anticipate" if i.get("previous").is_some_and(|p| p.contains("anxious")) => (
                "Je comprends mieux ton trac.",
                "Qu’est-ce qui t’inquiète le plus ?",
            ),
            "anticipate" => ("", "Comment tu te sens à l’approche de ce moment ?"),
            "elaborate" => ("Je comprends mieux. Je t’écoute.", ""),
            _ => ("Je t’écoute.", ""),
        },
        "social_feeling" => match i.get("stance")? {
            "anxious" if i.get("mixed").is_some() => (
                "L’envie et le trac peuvent aller ensemble.",
                "Qu’est-ce qui te ferait du bien maintenant ?",
            ),
            "anxious" if i.get("phase") == Some("before") => (
                "Ça peut être intimidant à l’approche de ce moment. Courage !",
                "",
            ),
            "anxious" => ("Ça a l’air de te peser.", "Qu’est-ce qui t’inquiète ?"),
            "tired" => ("Ça a l’air épuisant.", "Tu as un moment pour souffler ?"),
            "low" if i.get("persistent").is_some() => ("Je suis là. Prends ton temps.", ""),
            "low" => (
                "Je suis désolée que ça n’aille pas fort.",
                "Tu veux m’en parler ?",
            ),
            "up" => (
                "Ça fait plaisir à lire !",
                "Qu’est-ce qui te réjouit le plus ?",
            ),
            "bored" => (
                "On peut se changer les idées ensemble.",
                "Ça te dit un jeu de devinettes ?",
            ),
            "relief" => ("Tant mieux si ça va mieux !", ""),
            _ => return None,
        },
        _ => return None,
    };
    Some(if quiet || prompt.is_empty() {
        if main.is_empty() {
            "Je t’écoute.".to_owned()
        } else {
            main.to_owned()
        }
    } else {
        format!("{main} {prompt}").trim().to_owned()
    })
}

pub(super) fn contrasts(t: &Turn, p: &Turn) -> bool {
    let a = feelings(t);
    let b = feelings(p);
    (a.contains(&"up") && b.contains(&"anxious")) || (a.contains(&"anxious") && b.contains(&"up"))
}

pub(super) fn uplifted(t: &Turn) -> bool {
    feelings(t).contains(&"up")
}
