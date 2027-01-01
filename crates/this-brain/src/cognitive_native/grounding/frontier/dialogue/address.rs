//! A given name and a preferred form of address can coexist. An
//! elliptical repair needs a previously supplied value in the same role.
//! It changes how we address the speaker, never their verified profile.
use super::*;

struct Mention {
    value: String,
    role: &'static str,
    repair: bool,
    composed: bool,
}

fn name(s: &str) -> bool {
    valid_name(s)
        && s.split_whitespace()
            .all(|w| w.starts_with(char::is_uppercase))
        && !matches!(
            normal(s).as_str(),
            "oui"
                | "non"
                | "pardon"
                | "bonjour"
                | "merci"
                | "salut"
                | "bonsoir"
                | "demain"
                | "ici"
                | "en fait"
        )
}

// Strip discourse particles, then let the shared relation reader identify
// both actor and predicate. Never promote another person's name.
fn declaration(s: &str) -> Option<Mention> {
    let s = tidy(s);
    let bare =
        re(r"(?i)^(?:hello|hey|enchantée?|ravie? de (?:te|vous) rencontrer|moi aussi)[ ,!]+")
            .replace(s, "");
    let bare = re(r"(?i)[ ,!]+(?:enchantée?|ravie? de (?:te|vous) rencontrer|et toi|et vous|s['’]il (?:te|vous) pla[iî]t|merci)$").replace(&bare, "");
    let bare = re(r"(?i)^(?:appelez[ -]moi|vous pouvez m['’]appeler|appelle[ -]moi|tu peux m['’]appeler) (?:plutôt |juste |désormais |simplement )?").replace(&bare, "appelle-moi ");
    let composed = normal(&bare) != normal(s) && !normal(s).starts_with("tu peux m appeler ");
    let bare = re(r"(?i)[ ,]+(?:et )?(?:non|pas) [\p{L}’'-]+$").replace(&bare, "");
    let (p, true, repaired) = assertion(&bare, None)? else {
        return None;
    };
    if p.subject != "toi" || !name(&p.object) {
        return None;
    }
    let role = match p.predicate.as_str() {
        "nom" => "nom",
        "surnom" => "surnom",
        _ => return None,
    };
    Some(Mention {
        value: p.object,
        role,
        repair: repaired || role == "surnom",
        composed,
    })
}

// A v5 turn has already been interpreted. Never reinterpret a revision
// of an object, an appointment or a third party as a speaker declaration.
fn name_episode(t: &Turn) -> bool {
    if t.act.starts_with("grounding_v5_") {
        matches!(
            t.operation.as_str(),
            "social_introduction" | "social_name_repair"
        )
    } else {
        true
    }
}

fn mentions(t: &Turn) -> Vec<Mention> {
    if t.question && !t.has(&["et toi", "et vous"]) {
        return vec![];
    }
    if !t.has(&[
        "m appelle",
        "mon nom",
        "mon prenom",
        "m appeler",
        "appelle moi",
        "appelez moi",
        "moi c est",
        "tu m appelles",
    ]) || blocked(t)
    {
        return vec![];
    }
    let mut out = vec![];
    for s in &t.clauses {
        let s = tidy(s);
        if matches!(
            normal(s).as_str(),
            "et toi" | "et vous" | "toi" | "vous" | "enchante" | "enchantee" | "hello" | "merci"
        ) {
            continue;
        }
        // A coordinated imperative can specify a second name without
        // repeating the speaker. Only accept two independent typed names.
        let marker = re(
            r"(?i)(?:,\s*|\s+(?:mais|et)\s+)(?:(?:mais|et)\s+)?((?:appelle[z]?[- ]moi|tu peux m['’]appeler|vous pouvez m['’]appeler) .+)$",
        );
        let parts = marker
            .captures(s)
            .and_then(|c| Some((&s[..c.get(0)?.start()], c.get(1)?.as_str())));
        let (first, second) = parts.map_or((s, None), |(a, b)| (a, Some(b)));
        for part in [Some(first), second].into_iter().flatten() {
            let Some(m) = declaration(part) else {
                return vec![];
            };
            if out.iter().any(|a: &Mention| a.role == m.role) {
                return vec![];
            }
            out.push(m);
        }
    }
    out
}

fn repair(t: &Turn) -> Option<Mention> {
    if t.question
        || !t.has(&[
            "pardon",
            "oups",
            "correction",
            "rectification",
            "pas",
            "je rectifie",
            "je corrige",
            "non",
            "mon prenom",
            "mon nom",
            "je voulais dire",
        ])
        || blocked(t)
    {
        return None;
    }
    let c = re(concat!(
        r"(?i)^(?:(?:non|oups|je corrige|je rectifie|je voulais dire|pardon|rectification|correction|pour mon prénom|mon prénom)[, :]+)?",
        r"(?:c['’]est |c['’]était |ça s['’]écrit )?([\p{Lu}][\p{L}'’-]*)",
        r"(?:[, :]+(?:(?:et )?(?:non|pas) ([\p{L}'’-]+)|(?:pardon|désolé[e]?|oups)(?:[, ]+.*)?))?$"
    )).captures(tidy(&t.text))?;
    if !name(&c[1]) || normal(&c[1]) == t.n {
        return None;
    }
    Some(Mention {
        value: c[1].to_owned(),
        role: "nom",
        repair: true,
        composed: true,
    })
}

fn inquiry(t: &Turn) -> Option<&'static str> {
    if t.has(&[
        "son prenom",
        "son nom",
        "leur nom",
        "ton nom",
        "ton prenom",
        "de famille",
        "appelle toi",
        "s appelle",
        "pourquoi",
        "de mon",
        "de ma",
        "de mes",
    ]) {
        return None;
    }
    if t.has(&["bonjour", "bonsoir", "salut", "salue", "saluez", "coucou"])
        && t.has(&[
            "mon prenom",
            "mon nom",
            "mon surnom",
            "m appelant",
            "m appeler",
            "comme je",
            "comme convenu",
        ])
    {
        Some("greet")
    } else if t.has(&[
        "epelle",
        "epeler",
        "epelles",
        "ecris",
        "ecrivez",
        "orthographe",
        "orthographies",
        "s ecrit",
        "l ecrire",
    ]) && t.has(&[
        "mon prenom",
        "mon nom",
        "mon surnom",
        "l ecris",
        "l ecrivez",
        "ca s ecrit",
        "l epelles",
        "l epeler",
        "l ecrire",
    ]) {
        Some("spell")
    } else if (t.question || t.has(&["rappelle moi", "redis moi", "dis moi"]))
        && t.has(&[
            "je m appelle",
            "m appelle je",
            "mon prenom",
            "mon nom",
            "mon surnom",
            "tu m appelles",
            "vous m appelez",
            "tu dois m appeler",
            "tu vas m appeler",
            "m appeler comment",
            "tu devais m appeler",
            "m appelles tu",
            "tu m avais appele",
        ])
    {
        Some("recall")
    } else {
        None
    }
}

pub(super) fn expand(t: &Turn, prior: &[Turn], ideas: &mut Vec<Idea>) {
    if !t.has(&[
        "appelle",
        "appelles",
        "appeler",
        "appelez",
        "prenom",
        "nom",
        "surnom",
        "moi c est",
        "ecris",
        "ecrivez",
        "ecrire",
        "ecrit",
        "epelles",
        "epeler",
        "pardon",
        "oups",
        "correction",
        "rectification",
        "pas",
        "je rectifie",
        "je corrige",
        "non",
        "je voulais dire",
        "comme convenu",
    ]) {
        return;
    }
    let claims = mentions(t);
    if !claims.is_empty()
        && (claims.len() > 1
            || claims.iter().any(|a| a.composed)
            || t.has(&["et toi", "et vous", "enchante", "enchantee", "hello", "hey"]))
    {
        let mut i = social("social_introduction", Mode::Tell);
        for m in claims {
            i = i.slot(m.role, m.value);
        }
        ideas.push(i);
    }
    let request = inquiry(t);
    let revision = repair(t);
    if request.is_none() && revision.is_none() {
        return;
    }
    // Full decoding is deferred to the binding scale. Most questions
    // need only a lexical cue here, not a second replay of all names.
    let mut episode = false;
    let mut addresses = vec![];
    let mut anchor = None;
    for (n, p) in prior.iter().enumerate() {
        if !name_episode(p) || p.question && !p.has(&["et toi", "et vous"]) {
            continue;
        }
        let correction = p.operation == "social_name_repair";
        let nickname = p.has(&["tu m appelles", "m appeler", "appelle moi", "appelez moi"]);
        if correction || nickname || p.has(&["m appelle", "mon prenom", "mon nom", "moi c est"]) {
            episode |= correction || nickname || p.operation == "social_introduction";
            if anchor.is_none() {
                anchor = Some(n)
            }
            if revision.is_some() {
                addresses.extend(
                    mentions(p)
                        .into_iter()
                        .filter(|m| m.role == "nom")
                        .map(|m| normal(&m.value)),
                );
            }
        }
    }
    // A bare "Non, X" can just as well answer a different question.
    // After an aside insist on a name cue or an explicit rejected value.
    if let Some(new) = revision.filter(|_| {
        !addresses.is_empty()
            && (t.has(&["mon nom", "mon prenom"])
                || addresses.iter().any(|a| t.has(&[a.as_str()]))
                || (anchor == Some(0) && !t.has(&["pas"])))
    }) {
        ideas.push(
            social("social_name_repair", Mode::Revise)
                .slot("variable", "personal_name")
                .slot("role", new.role)
                .slot("replacement", new.value),
        );
    } else if let Some(request) = request {
        if !episode
            && request == "recall"
            && !t.has(&["mon surnom", "tu m appelles", "m appeler", "vous m appelez"])
        {
            return;
        }
        if request == "spell"
            && anchor.is_none_or(|n| n > 2)
            && !t.has(&["mon nom", "mon prenom", "mon surnom"])
        {
            return;
        }
        let field = if t.has(&["mon surnom"]) {
            "surnom"
        } else if t.has(&["mon nom", "mon prenom", "je m appelle", "m appelle je"]) {
            "nom"
        } else {
            "address"
        };
        ideas.push(
            social("social_name_recall", Mode::Read)
                .slot("variable", "personal_name")
                .slot("role", field)
                .slot("request", request)
                .signal("address_request", 3),
        );
        ideas.push(
            social("social_unspecified_name", Mode::Ask)
                .slot("role", field)
                .signal("missing_address", 1),
        );
    }
}

pub(super) fn bind(v: &View<'_>, i: &Idea) -> Vec<Idea> {
    let role = i.get("role").unwrap_or_default();
    let before = v.now.has(&[
        "avant",
        "au debut",
        "au depart",
        "avant la correction",
        "auparavant",
    ]);
    let mut forms = vec![];
    let mut closed = BTreeMap::new();
    for (n, t) in v.prior.iter().enumerate() {
        if !name_episode(t) {
            continue;
        }
        let claims = if t.operation == "social_name_repair" {
            repair(t).into_iter().collect()
        } else {
            mentions(t)
        };
        for m in claims {
            if role != "address" && role != m.role {
                continue;
            }
            let mut form = supported(i, n)
                .slot("entity", &m.value)
                .slot("answer", &m.value)
                .slot("field", m.role);
            if role == "address" && m.role == "surnom" {
                form = form.signal("address_preference", 2)
            }
            if i.mode == Mode::Revise && v.now.has(&[&normal(&m.value)]) {
                form = form.signal("previous_spelling", 2);
            }
            // Keep the superseded candidate in the graph: chronology
            // constrains eligibility, independent of salience and spelling.
            if let Some(&j) = closed.get(&m.role) {
                form = form.via(j);
                if !before {
                    form = form.slot("incompatible", "superseded_address")
                }
            } else if before {
                form = form.slot("incompatible", "current_address")
            }
            forms.push(form);
            if m.repair {
                closed.insert(m.role, n);
            }
        }
    }
    if forms.is_empty() && !before && i.mode != Mode::Revise {
        for f in &v.memory.obs {
            let (id, p, positive) = f;
            if *positive
                && p.subject == "toi"
                && field(&p.predicate) == "name"
                && (p.predicate == role || role == "address")
                && name(&p.object)
                && proof_for(v.memory, f).is_some()
            {
                forms.push(
                    i.clone()
                        .slot("event", id)
                        .slot("entity", &p.object)
                        .slot("answer", &p.object)
                        .slot("field", &p.predicate)
                        .signal("address_preference", 2 * i64::from(p.predicate == "surnom")),
                );
            }
        }
    }
    forms
}

pub(super) fn render(v: &View<'_>, i: &Idea) -> Option<String> {
    let t = &v.now;
    let formal = v.formal || t.has(&["vous", "appelez", "votre"]);
    Some(match i.kind {
        "social_introduction" => {
            let mut s = match (i.get("nom"), i.get("surnom")) {
                (Some(n), Some(f)) if formal => format!("Enchantée, {n} ! Je vous appellerai {f}."),
                (Some(n), Some(f)) => format!("Enchantée, {n} ! Je t’appellerai {f}."),
                (Some(n), _) => format!("Enchantée, {n} !"),
                (_, Some(f)) if formal => format!("D’accord, je vous appellerai {f}."),
                (_, Some(f)) => format!("D’accord, je t’appellerai {f}."),
                _ => return None,
            };
            if t.has(&["et toi", "et vous"]) {
                s.push_str(&format!(" Moi, c’est {}.", discourse::name(v.memory)))
            }
            s
        }
        "social_name_repair" => format!("Merci pour la correction, {} !", i.get("replacement")?),
        "social_name_recall" => {
            let n = i.get("answer")?;
            match i.get("request")? {
                "spell" => format!(
                    "{n} s’écrit {}.",
                    n.chars()
                        .map(|c| c.to_uppercase().collect::<String>())
                        .collect::<Vec<_>>()
                        .join(" · ")
                ),
                "greet" => format!(
                    "{} {n} !",
                    if t.has(&["bonsoir"]) {
                        "Bonsoir"
                    } else if t.has(&["salut"]) {
                        "Salut"
                    } else {
                        "Bonjour"
                    }
                ),
                _ if i.get("field") == Some("surnom") && formal => {
                    format!("Vous m’avez demandé de vous appeler {n}.")
                }
                _ if i.get("field") == Some("surnom") => {
                    format!("Tu m’as demandé de t’appeler {n}.")
                }
                _ if formal => format!("Vous m’avez donné le prénom {n}."),
                _ => format!("Tu m’as donné le prénom {n}."),
            }
        }
        "social_unspecified_name" if formal => "Quel nom souhaitez-vous que j’utilise ?".into(),
        "social_unspecified_name" => "Quel nom veux-tu que j’utilise ?".into(),
        _ => return None,
    })
}
