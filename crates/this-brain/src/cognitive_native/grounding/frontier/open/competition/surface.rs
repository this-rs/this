//! Only render the verified binding and its arguments.
use super::*;
pub(super) fn mass(n: u32) -> String {
    if n.is_multiple_of(1000) {
        format!("{} kg", n / 1000)
    } else {
        format!("{n} g")
    }
}
pub(super) fn describe(e: &Edge) -> String {
    let label = realize::article(&e.subject);
    let value = viewpoint::possessives(&e.value);
    match e.relation {
        Kind::Role => {
            if normal(&value) == "le chant" {
                if label == "toi" {
                    "Tu chantes".into()
                } else {
                    format!("{} chante", cap(&label))
                }
            } else {
                let (actor, verb) = if label == "toi" {
                    ("Tu".to_owned(), "joues")
                } else {
                    (cap(&label), "joue")
                };
                let object = if let Some(noun) = value.strip_prefix("le ") {
                    format!("du {noun}")
                } else if let Some(noun) = value.strip_prefix("les ") {
                    format!("des {noun}")
                } else if value.starts_with("la ")
                    || value.starts_with("l’")
                    || value.starts_with("l'")
                {
                    format!("de {value}")
                } else {
                    return format!("{actor} au poste « {value} »");
                };
                format!("{actor} {verb} {object}")
            }
        }
        Kind::Holder if value == "toi" => format!("C’est toi qui as {label}"),
        Kind::Route => format!("Tu y vas {value}"),
        Kind::Name => format!("{} s’appelle {value}", cap(&label)),
        Kind::Clock => format!("{} est à {value}", cap(&label)),
        Kind::Capacity | Kind::Measure => {
            let value = mass(e.value.parse().unwrap_or_default());
            format!(
                "{} {} {value}",
                cap(&label),
                if e.relation == Kind::Measure {
                    "pèse"
                } else {
                    "supporte"
                }
            )
        }
        Kind::Place if normal(&label) == "le rendez vous" => format!("Vous vous retrouvez {value}"),
        _ => realize::edge(e),
    }
}
pub(super) fn answer(v: &View<'_>, i: &Idea, p: &Projection) -> Option<String> {
    let s = match i.kind {
        "join_facets" | "edit_event" => {
            let lines = p.edges.iter().map(describe).collect::<Vec<_>>();
            if lines.is_empty() {
                return None;
            }
            format!("{}.", lines.join(". "))
        }
        "access_event" => {
            let a = i.get("answer")?;
            if i.get("past").is_some() {
                let a = realize::article(a)
                    .replace(" est ", " était ")
                    .replace(" s’appelle ", " s’appelait ");
                format!("Avant, {a}.")
            } else {
                format!("{a}.")
            }
        }
        "rel_ask" => return realize::answer(i, p),
        "reserve_source" => "Je garde ça en attente de confirmation.".into(),
        "contest" => {
            "Les deux indications se contredisent. Je ne peux pas établir laquelle était la bonne."
                .into()
        }
        "ask_scope" => "À quel élément faut-il rattacher ce changement ?".into(),
        "unknown_event" => "Je n’ai pas d’horaire confirmé pour cette demande.".into(),
        "missing_prior" => "Je n’ai pas de valeur antérieure vérifiée pour ça.".into(),
        "summarize" => format!("{}.", i.get("summary")?),
        "measure" => {
            let n = i.get("grams")?.parse::<u32>().ok()?;
            if let Some(c) = i.get("capacity") {
                let limit = c.parse::<u32>().ok()?;
                if n > limit {
                    format!(
                        "Non, {} dépassent la limite de {} de {}.",
                        mass(n),
                        mass(limit),
                        mass(n - limit)
                    )
                } else {
                    format!(
                        "Oui, {} sur {} au maximum. Il reste {} de marge.",
                        mass(n),
                        mass(limit),
                        mass(limit - n)
                    )
                }
            } else {
                format!("Ça fait {} en tout.", mass(n))
            }
        }
        op if op.starts_with("act_") => return discourse::answer(v, i),
        _ => return None,
    };
    Some(s)
}
