//! Surface only approved edges. The question and rejected candidates
//! cannot supply a missing argument to the answer.
use super::*;

pub(super) fn article(label: &str) -> String {
    let noun = viewpoint::subject(label);
    for (a, b) in [
        ("Le ", "le "),
        ("La ", "la "),
        ("Les ", "les "),
        ("Des ", "les "),
        ("des ", "les "),
        ("Une ", "la "),
        ("une ", "la "),
        ("un ", "le "),
        ("Un ", "le "),
        ("L’", "l’"),
        ("L'", "l’"),
        ("Ton ", "ton "),
        ("Ta ", "ta "),
        ("Tes ", "tes "),
    ] {
        if let Some(rest) = noun.strip_prefix(a) {
            return format!("{b}{rest}");
        }
    }
    noun
}

// Only inflect when the determiner provides agreement. Keep the
// speaker's spelling on the evidence edge and for ambiguous plurals.
fn agree(subject: &str, value: &str) -> String {
    let n = normal(subject);
    let fem = match n.split_whitespace().next() {
        Some("la" | "ta" | "ma" | "sa") => true,
        Some("le" | "son" | "mon" | "ton") => false,
        _ => return value.to_owned(),
    };
    let tone = value.to_lowercase();
    let singular = tone.trim_end_matches('s');
    let base = match singular {
        "bleu" | "bleue" => "bleu",
        "vert" | "verte" => "vert",
        "noir" | "noire" => "noir",
        "brun" | "brune" => "brun",
        "gri" | "grise" => "gris",
        "doré" | "dorée" => "doré",
        "blanc" | "blanche" => return if fem { "blanche" } else { "blanc" }.into(),
        "violet" | "violette" => return if fem { "violette" } else { "violet" }.into(),
        "rouge" | "jaune" | "rose" | "beige" => return singular.into(),
        _ => return tone,
    };
    if fem { format!("{base}e") } else { base.into() }
}

pub(super) fn edge(e: &Edge) -> String {
    let subject = article(&e.subject);
    let value = viewpoint::possessives(&e.value);
    if e.withdrawn {
        return format!(
            "Tu as écarté « {value} » pour {subject}. Je n’ai pas encore la nouvelle valeur"
        );
    }
    let plural = normal(&subject)
        .split_whitespace()
        .next()
        .is_some_and(|x| matches!(x, "mes" | "tes" | "les" | "des" | "nos"));
    let copula = if plural { "sont" } else { "est" };
    match e.relation {
        Kind::Recipient => format!("{} {copula} pour {value}", cap(&subject)),
        Kind::Name | Kind::Duty | Kind::Property => {
            format!("{}, c’est {value}", cap(&subject))
        }
        Kind::PlannedColour => format!("Pour {subject}, tu prévois du {value}"),
        Kind::EventPlace => format!("Pour {subject}, tu as indiqué « {value} »"),
        Kind::Colour => format!("{} {copula} {}", cap(&subject), agree(&subject, &value)),
        Kind::Count => format!("{value} {subject}"),
        Kind::Holder => format!("C’est {value} qui a {subject}"),
        Kind::Day => format!("{}, c’est {value}", cap(&subject)),
        Kind::Place if matches!(subject.as_str(), "toi" | "vous") => format!("Destination {value}"),
        Kind::Place => format!("{} {copula} {value}", cap(&subject)),
        Kind::Route => format!("En {value}"),
        Kind::Clock => format!("{}, à {value}", cap(&subject)),
        Kind::Year => format!("{} date de {value}", cap(&subject)),
        Kind::Owner => format!("{} appartient à {value}", cap(&subject)),
        Kind::Role => format!("{}, c’est {value}", cap(&subject)),
        Kind::Measure | Kind::Capacity => format!("{} pèse {value}", cap(&subject)),
        Kind::Preference => format!("{} préfère {value}", cap(&subject)),
        Kind::PerUnit => format!(
            "{value} {subject} par {}",
            e.per.as_deref().unwrap_or("unité")
        ),
        Kind::Duration => format!("{} · {value} min", cap(&subject)),
        Kind::Attendance => format!("{} · {value}", cap(&subject)),
    }
}

pub(super) fn answer(i: &Idea, p: &Projection) -> Option<String> {
    let out = match i.kind {
        "rel_ask" => format!(
            "Ça concerne {} ?",
            viewpoint::possessives(i.get("alternatives")?)
        ),
        "rel_aggregate" => format!(
            "Il y en a {} en tout ({}).",
            i.get("total")?,
            i.get("list")?
        ),
        "rel_answer" => {
            let a = i.get("answer")?;
            if i.get("historical") == Some("true") {
                let then = article(a)
                    .replace(" est ", " était ")
                    .replace(" sont ", " étaient ")
                    .replace("c’est ", "c’était ");
                format!("Avant, {then}.")
            } else {
                format!("{a}.")
            }
        }
        "rel_many" if i.get("a").is_some() => {
            format!("Tu veux dire « {} » ou « {} » ?", i.get("a")?, i.get("b")?)
        }
        "rel_many" => {
            "Je distingue plusieurs changements possibles. Lequel faut-il retenir ?".into()
        }
        "rel_hold" | "rel_unknown" => "Je n’ai pas assez d’éléments pour le préciser.".into(),
        "rel_change" | "rel_patch" | "rel_assert" => {
            if p.edges.is_empty() {
                return None;
            }
            if p.edges.iter().all(|e| e.relation == Kind::Count) {
                format!(
                    "Je compte {}.",
                    p.edges.iter().map(edge).collect::<Vec<_>>().join(" et ")
                )
            } else if p.edges.len() == 2
                && p.edges[0].relation == Kind::Place
                && p.edges[1].relation == Kind::Route
            {
                format!("{} en {}.", edge(&p.edges[0]), p.edges[1].value)
            } else {
                format!(
                    "{}.",
                    p.edges.iter().map(edge).collect::<Vec<_>>().join(". ")
                )
            }
        }
        _ => return None,
    };
    Some(out)
}
