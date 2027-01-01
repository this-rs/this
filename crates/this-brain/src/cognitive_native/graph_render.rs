//! Typed proposition realization, not a learned general-language generator.
//! Only the trusted native proof adapter may supply admitted content.
use std::collections::BTreeMap;
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Clause {
    pub subject: String,
    pub predicate: String,
    pub object: String,
    pub truth: bool,
    pub derived: bool,
}
fn valid(s: &str, n: usize) -> bool {
    !s.trim().is_empty()
        && s.len() <= n
        && !s
            .chars()
            .any(|c| c.is_control() || matches!(c, '.' | '?' | '!' | ';' | ':'))
}
fn verb(p: &str, self_subject: bool, truth: bool) -> Option<&'static str> {
    Some(match (p, self_subject, truth) {
        ("est", false, true) => "est",
        ("est", false, false) => "n’est pas",
        ("est", true, true) => "es",
        ("est", true, false) => "n’es pas",
        ("a", false, true) => "a",
        ("a", false, false) => "n’a pas",
        ("a", true, true) => "as",
        ("a", true, false) => "n’as pas",
        ("peut", false, true) => "peut",
        ("peut", false, false) => "ne peut pas",
        ("peut", true, true) => "peux",
        ("peut", true, false) => "ne peux pas",
        ("aime", false, true) => "aime",
        ("aime", false, false) => "n’aime pas",
        ("aime", true, true) => "aimes",
        ("aime", true, false) => "n’aimes pas",
        ("habite", false, true) => "habite",
        ("habite", false, false) => "n’habite pas",
        ("habite", true, true) => "habites",
        ("habite", true, false) => "n’habites pas",
        ("nom", true, true) => "t’appelles",
        ("nom", true, false) => "ne t’appelles pas",
        _ => return None,
    })
}
pub fn render(mut facts: Vec<Clause>, conflict: bool) -> Result<String, &'static str> {
    if facts.len() > 12 {
        return Err("budget");
    }
    if conflict {
        return Ok("Les déclarations pertinentes sont incompatibles ; je conserve les sources sans trancher.".into());
    }
    if facts.is_empty() {
        return Ok(
            "Je n’ai pas de proposition démontrée pour ce sujet dans le périmètre relu.".into(),
        );
    }
    for p in &facts {
        if !valid(&p.subject, 150)
            || !valid(&p.object, 220)
            || verb(&p.predicate, p.subject == "toi", p.truth).is_none()
        {
            return Err("typed proposition");
        }
    }
    facts.sort_by(|a, b| {
        (&a.derived, &a.subject, &a.predicate, &a.truth, &a.object).cmp(&(
            &b.derived,
            &b.subject,
            &b.predicate,
            &b.truth,
            &b.object,
        ))
    });
    facts.dedup();
    let mut groups: BTreeMap<(bool, String, String, bool), Vec<String>> = BTreeMap::new();
    for p in facts {
        groups
            .entry((p.derived, p.subject, p.predicate, p.truth))
            .or_default()
            .push(p.object);
    }
    let mut out = Vec::new();
    let mut was_derived = false;
    for ((d, subject, p, t), objects) in groups {
        let is_self = subject == "toi";
        let sub = if is_self { "tu" } else { subject.as_str() };
        let v = verb(&p, is_self, t).unwrap();
        let joined = if objects.len() > 1 && t {
            format!(
                "{} et {}",
                objects[..objects.len() - 1].join(", "),
                objects.last().unwrap()
            )
        } else if objects.len() > 1 {
            objects.join(" ni ")
        } else {
            objects[0].clone()
        };
        let prefix = if d && !was_derived {
            "D’après les règles déclarées, "
        } else {
            ""
        };
        let mut chars = sub.chars();
        let sub = if prefix.is_empty() {
            let mut s = chars.next().unwrap().to_uppercase().collect::<String>();
            s.push_str(chars.as_str());
            s
        } else {
            sub.to_string()
        };
        out.push(format!("{prefix}{sub} {v} {joined}."));
        was_derived |= d;
    }
    Ok(out.join(" "))
}
