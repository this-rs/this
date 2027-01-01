//! Narrow explicit actor/operation admission for the read-only identity
//! realizer. No guessed identity, no user-name mutation, and no quote/report.
use super::{
    identity_realizer::{self, IdentityMode as Mode, IdentityTarget as Target},
    *,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Plan {
    target: Target,
    mode: Mode,
}

pub(super) fn legacy(n: &str) -> bool {
    // These already have a native route and historical replay semantics. New
    // realization must not displace or rewrite those previously admitted turns.
    [
        "qui es tu",
        "comment tu t appelles",
        "quel est ton nom",
        "presente toi",
        "parle moi de toi",
        "tu es qui",
        "qui tu es",
        "t es qui",
        "que peux tu faire",
        "que sais tu faire",
        "qu est ce que tu sais faire",
        "quelles sont tes competences",
        "quelles sont tes capacites",
        "comment tu fonctionnes",
        "qu as tu appris",
        "qu est ce que tu as appris",
        "que sais tu deja",
        "ou en es tu",
        "comment evolues tu",
        "es tu conscient",
        "es tu vivant",
        "tu es vivant",
        "tu ressens quoi",
        "que sais tu de moi",
        "que penses tu de moi",
        "tu me connais",
        "qu est ce que tu sais de moi",
        "comment je m appelle",
        "quel est mon nom",
        "quel est mon prenom",
        "ou est ce que j habite",
        "ou je vis",
        "de quoi parlions nous",
        "de quoi on parlait",
        "tu te souviens",
        "reprenons",
        "continue",
        "on en etait ou",
    ]
    .contains(&n)
}

pub(super) fn plan(text: &str, isq: bool) -> Option<Plan> {
    let n = normal(text);
    if legacy(&n) {
        return None;
    }
    let w = n.split_whitespace().collect::<Vec<_>>();
    if w.len() > 14
        || w.is_empty()
        || w.iter()
            .any(|a| ["selon", "citation", "affirme", "pretend", "suppose"].contains(a))
    {
        return None;
    }
    let request = isq || w.starts_with(&["rappelle", "moi"]) || w.starts_with(&["presente", "toi"]);
    if !request {
        return None;
    }
    let persona =
        w.contains(&"tu") || w.contains(&"toi") || w.contains(&"ton") || w.contains(&"tes");
    let user_possessive = w
        .windows(2)
        .any(|p| p == ["mon", "nom"] || p == ["mon", "prenom"]);
    let name = w
        .iter()
        .any(|a| ["nom", "prenom", "appelles", "appelle"].contains(a));
    let user_self = w
        .windows(2)
        .any(|p| p == ["suis", "je"] || p == ["je", "suis"] || p == ["m", "appelle"]);
    if name && (user_possessive || user_self) {
        return Some(Plan {
            target: Target::CurrentUser,
            mode: Mode::Name,
        });
    }
    if w.contains(&"qui") && user_self && !persona {
        return Some(Plan {
            target: Target::CurrentUser,
            mode: Mode::Profile,
        });
    }
    if !persona {
        return None;
    }
    // An explicit question about a recorded first-person fact is not a request
    // to change identity. Other arbitrary possessives don't imply user identity.
    if name && w.iter().any(|a| ["ton", "appelles", "toi"].contains(a)) {
        return Some(Plan {
            target: Target::SelfPersona,
            mode: Mode::Name,
        });
    }
    if w.iter().any(|a| {
        [
            "memoire",
            "messages",
            "souviens",
            "souvenir",
            "historique",
            "journal",
        ]
        .contains(a)
    }) || (w.contains(&"dit") && w.contains(&"avant") && w.contains(&"je"))
    {
        return Some(Plan {
            target: Target::SelfPersona,
            mode: Mode::Memory,
        });
    }
    if w.iter().any(|a| {
        [
            "consciente",
            "conscient",
            "conscience",
            "ressens",
            "ressentir",
            "erreurs",
            "erreur",
            "subjective",
            "vivante",
        ]
        .contains(a)
    }) || w.windows(3).any(|p| p == ["ne", "sais", "pas"])
    {
        return Some(Plan {
            target: Target::SelfPersona,
            mode: Mode::Honesty,
        });
    }
    if w.contains(&"qui") && (w.contains(&"es") || w.contains(&"etre"))
        || (w.contains(&"viens") && w.starts_with(&["d", "ou"]))
    {
        return Some(Plan {
            target: Target::SelfPersona,
            mode: Mode::Profile,
        });
    }
    if w.iter().any(|a| {
        [
            "capacites",
            "competences",
            "apprends",
            "apprendre",
            "raisonnes",
            "fonctionnes",
            "comprends",
        ]
        .contains(a)
    }) || (w.contains(&"peux") && w.contains(&"faire") && w.len() <= 6)
    {
        return Some(Plan {
            target: Target::SelfPersona,
            mode: Mode::Capabilities,
        });
    }
    if w.iter()
        .any(|a| ["objectif", "role", "mission"].contains(a))
        && w.contains(&"ton")
    {
        return Some(Plan {
            target: Target::SelfPersona,
            mode: Mode::Project,
        });
    }
    None
}

/// The inverse text lattice admits at most 360 bytes per lexical form.
/// Preserve the completed evidence-backed realization, splitting only on
/// whitespace before submitting its ordered pieces. Bound the total number
/// of pieces and state any output limit explicitly instead of failing a turn.
fn bounded_parts(parts: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for p in parts {
        if p.len() <= 330 {
            out.push(p);
            continue;
        }
        let mut current = String::new();
        for word in p.split_whitespace() {
            if word.len() > 330 {
                return vec!["Le texte identitaire dépasse le format de réponse admissible ; je ne peux pas le restituer intégralement.".into()];
            }
            if !current.is_empty() && current.len() + 1 + word.len() > 330 {
                out.push(std::mem::take(&mut current));
            }
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(word);
        }
        if !current.is_empty() {
            out.push(current);
        }
    }
    if out.len() > 6 {
        out.truncate(5);
        out.push("La restitution est limitée aux premiers éléments de ce bilan ; le reste demeure dans le journal.".into());
    }
    out
}

fn realize_parts(
    p: Plan,
    m: &Memory,
    records: &[Record],
    graph: &Value,
) -> Result<(&'static str, Vec<String>, Value)> {
    let identity = identity_realizer::realize(p.target, p.mode, m, records, graph)?;
    let act = if p.target == Target::SelfPersona {
        "self_model_typed"
    } else {
        "personal_memory_typed"
    };
    let mut parts = identity.parts;
    if p.mode == Mode::Capabilities {
        parts.push(format!("Je peux aussi éprouver des hypothèses à partir des informations déclarées dans mon rhizome. Aujourd’hui j’y compte {} observations et {} règles actives ; cela ne prouve pas une compréhension générale.",m.obs.len(),m.rules.len()));
    } else if p.mode == Mode::Honesty {
        parts.push("Je peux me tromper ou manquer d’information : dans ce cas je dois chercher une preuve ou signaler précisément l’incertitude.".into());
    }
    Ok((
        act,
        bounded_parts(parts),
        json!({"actor":format!("{:?}",p.target),"mode":format!("{:?}",p.mode),"identity":identity.evidence,"authority":false,"schema":"typed-local-identity/1"}),
    ))
}
pub(super) fn answer(
    p: Plan,
    raw: &str,
    greeting: Option<String>,
    mut records: Vec<Record>,
    m: &Memory,
    graph: &Value,
) -> Result<Value> {
    let (act, mut parts, proof) = realize_parts(p, m, &records, graph)?;
    if let Some(g) = greeting {
        parts.insert(0, g);
    }
    let (chosen, decision) = select_native(vec![(act, 1)])?;
    if chosen != act {
        return Err("acteur identitaire divergent".into());
    }
    let mut response = compose(act, parts)?;
    let output = response["text"].as_str().ok_or("texte absent")?.to_owned();
    append(
        &mut records,
        Event::Episode {
            rendering: None,
            reading: None,
            input: raw.into(),
            act: act.into(),
            output,
            focus: None,
        },
    )?;
    verify(&records)?;
    let updated = Memory::replay(&records);
    response["world"] = proof;
    response["document"] = Value::Null;
    response["science"] = Value::Null;
    response["decision"] = decision;
    response["language"] =
        intent_model::classify(raw).unwrap_or(json!({"scope":"encodeur appris indisponible"}));
    response["act"] = json!(act);
    response["records"] = json!(records);
    response["graph"] = Rhizome::from_memory(&updated, None).plan(&records);
    response["version"] = json!(VERSION);
    response["self"] = discourse::identity(&updated, &records);
    Ok(response)
}
pub(super) fn verify_episode(
    input: &str,
    output: &str,
    act: &str,
    focus: &Option<Prop>,
    before: &[Record],
) -> Result<()> {
    if focus.is_some() {
        return Err("identité a créé un fait".into());
    }
    let (greeting, text) = discourse::greeting_prefix(input);
    let isq = text.ends_with('?')
        || ["est ce", "qui ", "quel", "ou ", "comment ", "pourquoi "]
            .iter()
            .any(|w| normal(text).starts_with(w));
    let p = plan(text, isq).ok_or("acteur identitaire non admis")?;
    let m = Memory::replay(before);
    let g = Rhizome::from_memory(&m, None).plan(before);
    let (want, mut parts, _) = realize_parts(p, &m, before, &g)?;
    if want != act {
        return Err("acte identitaire divergent".into());
    }
    if let Some(g) = greeting {
        parts.insert(0, g);
    }
    let r = compose(act, parts)?;
    if r["text"].as_str() != Some(output) {
        return Err("texte identitaire divergent".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn next(s: &mut Value, text: &str) -> Value {
        let r=turn(&json!({"op":"turn","text":text,"records":s["records"],"require_graph":true,"actual_graph":s["graph"],"allow_public_research":true})).unwrap();
        *s = r.clone();
        r
    }
    #[test]
    fn actual_identity_actor_remains_separate_and_read_only() {
        let mut s = turn(&json!({"op":"inspect","records":[]})).unwrap();
        let unknown = next(&mut s, "Tu connais mon prénom ?");
        assert_eq!(unknown["act"], "personal_memory_typed");
        assert_eq!(unknown["world"]["actor"], "CurrentUser");
        assert_eq!(unknown["world"]["identity"]["status"], "Unknown");
        assert!(!unknown["text"].as_str().unwrap().contains("Iris"));
        next(&mut s, "Je m’appelle Ovaren.");
        let a = next(&mut s, "Tu connais mon prénom ?");
        assert_eq!(a["act"], "personal_memory_typed");
        assert!(a["text"].as_str().unwrap().contains("Ovaren"));
        let b = next(&mut s, "Qui es-tu exactement ?");
        assert_eq!(b["world"]["actor"], "SelfPersona");
        assert!(b["text"].as_str().unwrap().contains("Iris"));
        assert!(!b["text"].as_str().unwrap().contains("Ovaren"));
        let cap = next(&mut s, "Comment tu apprends ?");
        assert_eq!(cap["act"], "self_model_typed");
        assert_eq!(cap["world"]["mode"], "Capabilities");
        assert!(cap["text"].as_str().unwrap().contains("sources publiques"));
        let memory = next(&mut s, "Tu as gardé mes messages ?");
        assert_eq!(memory["world"]["mode"], "Memory");
        assert!(memory["text"].as_str().unwrap().contains("journal vérifié"));
        let quoted = next(
            &mut s,
            "La phrase « Qui es-tu exactement ? » est un exemple.",
        );
        assert_eq!(quoted["act"], "scope_mention");
        assert!(quoted["tool_request"].is_null());
        assert_eq!(
            s["records"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|x| x["body"]["kind"] == "observation")
                .count(),
            1
        );
    }
}
