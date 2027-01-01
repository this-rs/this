//! Separate reference resolution from lexical realization. Only a current
//! binding with a witness, or a specific archived retraction, may be read.
use super::*;

pub(super) fn read(
    text: &str,
    records: &[Record],
    m: &Memory,
    base: Option<&Plan>,
) -> Option<Plan> {
    let n = normal(text);
    let w = n.split_whitespace().collect::<Vec<_>>();
    if has(
        &w,
        &[
            "source",
            "sources",
            "confirme",
            "preuve",
            "prouve",
            "origine",
            "certain",
            "certaines",
            "vrai",
            "verifie",
            "recherche",
            "pourquoi",
            "dit",
            "entendu",
            "propos",
            "citation",
            "rapport",
            "raconte",
            "sûr",
            "surpris",
        ],
    ) {
        return None;
    }
    if re(r"(?i)\b(?:tu t appelles|vous vous appelez|ton (?:prenom|nom)|votre (?:prenom|nom)|je (?:t appelle|peux t appeler|dois t appeler)|appelles tu|t appeler comment)\b").is_match(&n)
        && !has(&w,&["mon","ma","mes","donne","change","souhaite","choisi"]){
        if base.is_none() && (identity_dialogue::legacy(&n)||identity_dialogue::plan(text,true).is_some()){return None}
        let name=discourse::name(m);
        return answer(RECALL,vec![format!("Tu peux m’appeler {name}.")],None,vec![],json!({"operation":"persona","identity":discourse::identity(m,records)}))
    }
    if let Some(p) = amounts::compare(&n, m) {
        return Some(p);
    }
    if has(&w, &["ou", "endroit"])
        && has(&w, &["il", "elle", "ils", "elles"])
        && !has(&w, &["habite", "nee", "ne", "vit", "travaille", "dort"])
    {
        if let Some(thing) = frames::focus_thing(records, m) {
            if !m.obs.iter().any(|(_, p, _)| {
                field(&p.predicate) == "place"
                    && canonical_subject(&p.subject) == canonical_subject(&thing)
            }) {
                return reserve(
                    "location_unobserved",
                    format!(
                        "Je ne sais pas où se trouve {}. Quel est le dernier endroit où tu te souviens de l’avoir vu ?",
                        frames::shift(&thing)
                    ),
                );
            }
        }
    }
    let roles = re(
        r"\b(?:mon|ma|le|la|ta|ton) (frere|soeur|sœur|voisine?|mere|pere|amie?|cousine?|fille|fils|tante|oncle|collegue|chien|chat|compagnon|compagne|partenaire|colocataire)\b",
    );
    if let Some(role) = roles.captures(&n) {
        let key = &role[1];
        if !fields(&n).is_empty()
            && !m
                .obs
                .iter()
                .any(|(_, p, _)| canonical_subject(&p.subject) == key)
        {
            return reserve(
                "unbound_role",
                "Je n’ai pas cette information sur cette personne.".into(),
            );
        }
    }
    let specific = has(
        &w,
        &[
            "nee",
            "naissance",
            "natal",
            "natale",
            "surnom",
            "pseudo",
            "preferes",
            "surnomme",
            "surnommes",
            "appelee",
            "appeler",
            "appelles",
        ],
    ) || has(&w, &["prenom", "nom"])
        && m.obs.iter().any(|(_, p, _)| p.predicate == "surnom")
        || m.obs.iter().any(|(_, p, _)| match field(&p.predicate) {
            "count" => has(&w, &["combien", "reste", "restent", "quantite"]),
            "agenda" => {
                frames::day(text).is_some()
                    || has(
                        &w,
                        &["quand", "agenda", "programme", "prevu", "prevue", "horaire"],
                    )
            }
            "attribute" | "owner" => {
                contains_term(&n, &canonical_subject(&p.subject))
                    || has(&w, &["appartient", "possede"])
            }
            _ => false,
        });
    if !specific && fields(&n).contains("name") && has(&w, &["je", "j", "ma", "mon", "moi"]) {
        return None;
    }
    if base.is_some_and(|p| p.act == "grounding_recall" || p.act == "grounding_inform") && !specific
    {
        return None;
    }
    bound(text, records, m, None)
}

fn prior(records: &[Record], m: &Memory, f: &Fact) -> Option<Plan> {
    for record in records.iter().rev() {
        let Event::Retract { target, .. } = &record.body else {
            continue;
        };
        let candidate = records.iter().find(|r| &r.digest == target)?;
        let Event::Observation {
            prop, truth: true, ..
        } = &candidate.body
        else {
            continue;
        };
        if prop.subject != f.1.subject || prop.predicate != f.1.predicate {
            continue;
        }
        if field(&prop.predicate) == "count"
            && !amounts::same_unit(f.1.object.split_once(' ')?.1, &prop.object)
        {
            continue;
        }
        let msg = frames::statement(prop, true, m);
        return answer(
            RECALL,
            vec![format!(
                "Avant la correction, tu m’avais indiqué ceci. {msg}"
            )],
            Some(f.1.clone()),
            vec![],
            json!({"operation":"history","history":{"event":target,"retracted":record.digest},"now":proof_for(m,f)?}),
        );
    }
    None
}

pub(super) fn bound(
    text: &str,
    records: &[Record],
    m: &Memory,
    requested: Option<&str>,
) -> Option<Plan> {
    let n = normal(text);
    let w = n.split_whitespace().collect::<Vec<_>>();
    let day = if has(&w, &["lendemain", "veille"]) {
        const WEEK: [&str; 7] = [
            "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche",
        ];
        let anchor = frames::day(&last_focus(records, m)?.object)?;
        let i = WEEK.iter().position(|d| *d == anchor)?;
        Some(WEEK[(i + if w.contains(&"veille") { 6 } else { 1 }) % 7])
    } else {
        frames::day(text)
    };
    let focus = last_focus(records, m);
    let mut actors = bindings::mentions(m, &n);
    let explicit = !actors.is_empty();
    let user = has(
        &w,
        &["je", "j", "ma", "mon", "mes", "moi", "mien", "mienne"],
    ) || has(&w, &["reste", "restent", "combien"]) && has(&w, &["m", "me"]);
    let pronoun = has(&w, &["elle", "lui", "il", "elles", "ils"]);
    let past = contains_term(&n, "au depart")
        || has(
            &w,
            &[
                "avant",
                "auparavant",
                "debut",
                "origine",
                "initial",
                "initialement",
                "precedent",
                "precedente",
                "ancienne",
                "ancien",
                "etait",
                "etaient",
                "avais",
                "habitait",
                "habitais",
            ],
        );
    let category = fields(&n);
    let has_kind = |kind: &str| m.obs.iter().any(|(_, p, _)| field(&p.predicate) == kind);
    let attr = m
        .obs
        .iter()
        .filter(|(_, p, _)| {
            field(&p.predicate) == "attribute"
                && canonical_subject(&p.subject)
                    .split_whitespace()
                    .next()
                    .is_some_and(|word| contains_term(&n, word))
        })
        .map(|(_, p, _)| p.subject.clone())
        .collect::<BTreeSet<_>>();
    let kind = if has(&w, &["naissance", "natal", "natale", "nee"])
        || contains_term(&n, "suis ne")
        || contains_term(&n, "suis je ne")
        || contains_term(&n, "est il ne")
        || contains_term(&n, "est ne")
    {
        "birth"
    } else if has(
        &w,
        &[
            "surnom",
            "pseudo",
            "surnommes",
            "surnomme",
            "prenom",
            "appeler",
            "nom",
            "appelle",
            "appelles",
        ],
    ) {
        "name"
    } else if has(&w, &["combien", "reste", "restent", "stock", "quantite"])
        && has_kind("count")
        && !has(
            &w,
            &[
                "coute",
                "pese",
                "mesure",
                "prix",
                "euros",
                "kilos",
                "kg",
                "ans",
                "personne",
                "participant",
                "personnes",
                "gens",
            ],
        )
    {
        "count"
    } else if !attr.is_empty()
        && has(
            &w,
            &[
                "quel", "quelle", "quoi", "preferee", "prefere", "favori", "favorite", "favoris",
                "couleur",
            ],
        )
    {
        actors = attr;
        "attribute"
    } else if has(&w, &["possede", "appartient", "proprietaire"])
        || contains_term(&n, "a qui") && has_kind("owner")
    {
        "owner"
    } else if has_kind("agenda")
        && (day.is_some()
            || has(
                &w,
                &[
                    "agenda",
                    "prevu",
                    "prevue",
                    "programme",
                    "quand",
                    "rendez",
                    "passe",
                    "arrive",
                    "pars",
                    "part",
                    "vais",
                    "fais",
                    "faisais",
                    "visite",
                    "rencontre",
                    "dejeune",
                    "dine",
                ],
            ))
    {
        "agenda"
    } else if category.len() == 1 {
        *category.first()?
    } else if has(
        &w,
        &[
            "ou",
            "range",
            "rangee",
            "mis",
            "mise",
            "laisse",
            "pose",
            "retrouver",
            "endroit",
            "emplacement",
        ],
    ) && has_kind("place")
    {
        "place"
    } else if w.len() <= 7 && (past || explicit || pronoun || n.starts_with("et ") && user) {
        field(&focus.as_ref()?.predicate)
    } else {
        return None;
    };
    if matches!(kind, "other" | "a" | "order" | "owned") {
        return None;
    }
    if !explicit
        && requested.is_none()
        && !user
        && matches!(
            kind,
            "count" | "agenda" | "birth" | "name" | "home" | "work" | "taste"
        )
        && text
            .split_whitespace()
            .skip(1)
            .any(|s| s.starts_with(char::is_uppercase) && frames::day(s).is_none())
    {
        return reserve(
            "unknown_actor",
            "Je n’ai pas cette information pour cette personne.".into(),
        );
    }
    if let Some(subject) = requested {
        actors = BTreeSet::from([subject.to_string()])
    } else if !explicit && actors.is_empty() {
        if user && !matches!(kind, "place" | "owner" | "attribute") {
            actors.insert("toi".into());
        } else if pronoun && kind != "count" {
            actors = m
                .obs
                .iter()
                .filter(|(_, p, _)| p.subject != "toi" && field(&p.predicate) == kind)
                .map(|(_, p, _)| p.subject.clone())
                .collect();
            if actors.is_empty() {
                return None;
            }
        } else if past || n.starts_with("et ") && w.len() < 4 {
            actors.insert(focus.as_ref()?.subject.clone());
        } else if !matches!(kind, "agenda" | "count")
            && !has(
                &w,
                &["qui", "chacun", "tous", "lesquels", "quels", "quelles"],
            )
        {
            return None;
        }
    }
    let relation = if kind == "name" {
        if has(&w, &["surnom", "pseudo", "surnomme", "surnommes"])
            || has(&w, &["appeler", "appelles"])
                && m.obs
                    .iter()
                    .any(|(_, p, t)| *t && p.subject == "toi" && p.predicate == "surnom")
        {
            Some("surnom")
        } else {
            Some("nom")
        }
    } else {
        None
    };
    let value = if kind == "home" || kind == "birth" {
        re(r"(?i)\b(?:habite|vit|né|née|vis) ((?:à|au|en|aux) [\p{L}-]+)$")
            .captures(tidy(text))
            .and_then(|c| c.get(1))
            .map(|x| x.as_str())
    } else {
        None
    };
    let many = has(
        &w,
        &[
            "tous",
            "chacun",
            "ensemble",
            "toutes",
            "deux",
            "leurs",
            "nous",
            "nos",
            "quels",
            "quelles",
            "programme",
            "agenda",
            "qui",
        ],
    ) || actors.len() > 1 && explicit;
    let (mut facts, proof) = bindings::resolve(
        m,
        bindings::Target {
            kind,
            actors,
            requested: relation,
            value,
            many,
        },
    )?;
    if kind == "agenda" {
        if let Some(d) = day {
            facts.retain(|(_, p, _)| frames::day(&p.object) == Some(d))
        }
    }
    if kind == "count" {
        let units = facts
            .iter()
            .copied()
            .filter(|(_, p, _)| w.iter().any(|s| amounts::same_unit(s, &p.object)))
            .collect::<Vec<_>>();
        if !units.is_empty() {
            facts = units
        } else if re(r"\b(?:combien de|combien d) \w+").is_match(&n) {
            return reserve(
                "unknown_unit",
                "De quelle quantité pars-tu pour cet objet ?".into(),
            );
        }
    }
    if facts.is_empty() {
        let msg = match (kind, relation) {
            ("birth", _) => "Je ne connais pas ce lieu de naissance.",
            ("name", Some("surnom")) => "Je ne connais pas encore ce surnom.",
            ("name", _) => "Je n’ai pas de prénom confirmé pour cette personne.",
            ("agenda", _) => "Tu ne m’as indiqué aucun événement pour ce créneau.",
            _ => return None,
        };
        return reserve("no_live_binding", msg.into());
    }
    if past {
        let [f] = facts.as_slice() else { return None };
        return prior(records, m, f);
    }
    if facts.len() > 1 && !many {
        if let Some(p) = bindings::clarify(text, m, &facts, proof.clone()) {
            return Some(p);
        }
        if kind == "count" {
            return reserve("ambiguous_unit", "Tu parles de quelle quantité ?".into());
        }
        if !matches!(kind, "agenda" | "taste") {
            return None;
        }
    }
    let evidence = facts
        .iter()
        .map(|f| amounts::provenance(m, f, records))
        .collect::<Option<Vec<_>>>()?;
    let parts = facts
        .iter()
        .rev()
        .map(|(_, p, t)| frames::statement(p, *t, m))
        .collect();
    answer(
        RECALL,
        parts,
        Some(facts.first()?.1.clone()),
        vec![],
        json!({"operation":"bind","unrestricted":!explicit&&requested.is_none(),"computation":{"kind":"binding"},"actors":proof,"facts":evidence,"day":day}),
    )
}
