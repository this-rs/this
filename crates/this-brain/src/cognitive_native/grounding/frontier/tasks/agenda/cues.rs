//! Lexical cues shared by event edits, references and queries.
use super::*;

pub(super) fn edit(t: &Turn) -> bool {
    t.has(&[
        "finalement",
        "plutot",
        "en fait",
        "correction",
        "rectification",
        "corrige",
        "rectifie",
        "non",
        "decale",
        "decalee",
        "reporte",
        "reportee",
        "deplace",
        "deplacee",
        "change",
        "changement",
        "au lieu",
        "passe a",
        "la place",
        "meme heure",
        "meme jour",
        "meme endroit",
        "ce sera",
        "desormais",
    ])
}

pub(super) fn admissible(t: &Turn) -> bool {
    (!t.has(&["a dit"]) || question(t) || t.has(&["a dit oui", "a dit non"]))
        && !t.text.contains(['«', '»', '"', '“', '”'])
        && !t.has(&[
            "si",
            "aurait",
            "semble",
            "selon",
            "imagine",
            "suppose",
            "peut etre",
            "probablement",
            "serait",
            "pourrait",
            "devrait",
            "je crois",
            "je pense",
            "pas sur",
            "je ne sais",
            "on dit",
            "disons que",
            "sans doute",
            "jamais",
            "aucun",
            "entre",
            "environ",
        ])
}

// Keep the participant and the place as separate prepositional groups.
// The clock grammar owns "à midi", "à 15 h", etc.
pub(super) fn groups(s: &str) -> (Option<String>, Option<String>) {
    let markers = re(concat!(
        r"(?i)\b(?:avec|à côté de|au lieu de|à|au|aux|chez|devant|dans|derrière|près de|sous|sur|en salle|",
        r"lundi|mardi|mercredi|jeudi|vendredi|samedi|dimanche|demain|aujourd['’]hui|",
        r"vers|pour|mais|plutôt|pas|finalement|toujours|même|au lieu de|qui|est|sera|a lieu|",
        r"passe|commence|\d{1,2}\s*(?:h|heures?)\d{0,2})\b|[,;.!?]"
    ));
    let mut place = None;
    let mut who = None;
    let mut tokens = markers.find_iter(s).peekable();
    while let Some(m) = tokens.next() {
        let marker = normal(m.as_str());
        if !matches!(
            marker.as_str(),
            "avec"
                | "a cote de"
                | "a"
                | "au"
                | "aux"
                | "chez"
                | "devant"
                | "dans"
                | "derriere"
                | "pres de"
                | "sous"
                | "sur"
                | "en salle"
        ) {
            continue;
        }
        let end = tokens.peek().map_or(s.len(), |x| x.start());
        let value = s[m.end()..end].trim().trim_end_matches(" et").trim();
        if value.is_empty()
            || value.split_whitespace().count() > 7
            || value.starts_with(char::is_numeric) && marker != "en salle"
        {
            continue;
        }
        // A bare "à" also introduces an infinitive, a duration or a
        // farewell. Expect a place noun or a proper name before binding.
        if marker == "a"
            && !value.starts_with(char::is_uppercase)
            && !re(r"^(?:l |la |mon |ma |notre |cette |domicile$)").is_match(&normal(value))
        {
            continue;
        }
        if marker == "avec" {
            if !re(r"^(?:son|sa|ses|ton|ta|tes|un|une|ce|cette|quel|quelle|mon prenom|mon nom)\b").is_match(&normal(value)) && value.split(" et ").all(valid_name) && !matches!(normal(value).as_str(), "lui" | "elle" | "eux" | "elles" | "qui") {
                who = Some(value.to_owned());
            }
        } else if !re(r"^(?:midi|minuit|partir|la place|lieu|depart|final|debut|fait|programme|jour|soir|matin|quelle|tout|l heure|meme|nouveau|moment|telephone)\b").is_match(&normal(value))
            && wall(value).is_none() {
            place = Some(format!("{} {value}",m.as_str()));
        }
    }
    if who.is_none() {
        who = re(r"\b(?i:retrouve|rejoins|vois|rencontre|invite) (\p{Lu}[\p{L}’-]+)\b")
            .captures(s)
            .filter(|m| {
                !contains_term(&normal(&m[1]), "midi")
                    && weekday(&Turn::new(&m[1], "", "")).is_none()
            })
            .map(|m| m[1].to_owned());
    }
    (place, who)
}

pub(super) fn named(t: &Turn) -> Option<String> {
    let name = re(concat!(
        r"(?i)\b(?:rendez[- ]vous|rdv|r[ée]union|s[ée]ance|cours|d[ée]part|train|vol|bus|concert|entretien|atelier|",
        r"visite|déjeuner|dîner|sortie|répétition|match|spectacle|séminaire|fête|appel|balade|cinéma|",
        r"réservation|conférence|révision|livraison|consultation|examen|repas|pique-nique|pause)\b",
        r"(?: (?:de |du |des |d['’])[\p{L}’-]+)?"
    )).find(&t.text)?;
    let value = name.as_str();
    if normal(value) == "train" && t.has(&["en train de", "en train d"]) {
        return None;
    }
    if normal(value) == "depart" && t.has(&["au depart"]) {
        return None;
    }
    let value = if weekday(&Turn::new(value, "", "")).is_some() {
        value.split_whitespace().next()?
    } else {
        value
    };
    Some(value.to_owned())
}

pub(super) fn meeting(t: &Turn) -> bool {
    t.has(&[
        "se retrouve",
        "nous retrouvons",
        "on se voit",
        "je retrouve",
        "je rejoins",
        "je vois",
        "je rencontre",
        "on mange",
        "on dejeune",
        "je dejeune",
        "je dine",
        "nous dinons",
        "se rejoint",
        "je pars",
        "j arrive",
        "on se rejoint",
    ])
}

pub(super) fn old(t: &Turn) -> bool {
    t.has(&[
        "au depart",
        "a l origine",
        "initialement",
        "au debut",
        "avant le changement",
        "avant la correction",
        "precedent",
        "precedente",
        "ancienne",
        "ancien",
    ]) || matches!(t.n.as_str(), "et avant" | "avant" | "et juste avant")
}

pub(super) fn previous_day(d: &str, next: bool) -> Option<String> {
    let week = [
        "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche",
    ];
    let i = week.iter().position(|&x| x == d)?;
    Some(week[(i + if next { 1 } else { 6 }) % 7].to_owned())
}

pub(super) fn asks_place(t: &Turn) -> bool {
    t.has(&[
        "endroit",
        "quel lieu",
        "adresse",
        "ou ca",
        "c etait ou",
        "c est ou",
        "ou et quand",
    ]) || re(r"(?i)\boù\b").is_match(&t.text)
}

pub(super) fn fragment(t: &Turn) -> bool {
    re(concat!(
        r"^(?:(?:et |alors |sinon |bon |donc |du coup |bref |ce sera |c est |ce serait |",
        r"pour finir |en fait |finalement |non |plutot |pardon |correction |je corrige |",
        r"ce sera |le |ce |toujours |on garde |meme (?:jour|heure|endroit) )*",
        r"(?:lundi|mardi|mercredi|jeudi|vendredi|samedi|dimanche|demain|aujourd hui|a|au|",
        r"aux|avec|devant|dans|chez|derriere|pres de|sur|sous|en salle|midi|minuit|\d{1,2}h?\d{0,2})\b)"
    )).is_match(&t.n)
}

pub(super) fn query(t: &Turn, linked: bool) -> bool {
    if !question(t)
        || t.has(&[
            "pourquoi",
            "comment",
            "age",
            "duree",
            "combien",
            "partir",
            "au plus tard",
            "meteo",
            "pleuvoir",
            "heure est il",
            "quelle heure il est",
        ])
    {
        return false;
    }
    let short = t.n.split_whitespace().count() <= 6;
    let calendar = t.has(&[
        "quand",
        "heure",
        "horaire",
        "quel jour",
        "quelle date",
        "programme",
        "prevu",
        "prevue",
        "rendez vous",
        "rdv",
        "avec qui",
        "qui vient",
        "qui participe",
    ]);
    let scope = linked
        || meeting(t)
        || short
            && (calendar
                || old(t)
                || weekday(t).is_some()
                || t.has(&[
                    "finalement",
                    "au final",
                    "et maintenant",
                    "autre",
                    "c est",
                    "c etait",
                ])
                || matches!(
                    t.n.as_str(),
                    "ou" | "et ou" | "ou ca" | "ou exactement" | "ou deja" | "et ou deja"
                ));
    scope
        && (calendar
            || asks_place(t)
            || old(t)
            || linked && short
            || t.has(&[
                "au final",
                "et maintenant",
                "autre",
                "annule",
                "annulee",
                "quel evenement",
            ]))
}
pub(super) fn ordinal(t: &Turn) -> Option<usize> {
    if t.has(&["le premier", "la premiere", "le 1er"]) {
        Some(0)
    } else if t.has(&["le deuxieme", "la deuxieme", "la seconde", "le second"]) {
        Some(1)
    } else {
        None
    }
}
