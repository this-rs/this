//! Contrasts and ellipses yield candidate arguments for the existing
//! relation reader. These spans are never inserted as observations.
use super::*;

pub(super) fn group(t: &Turn) -> Option<(String, Vec<String>)> {
    if !t.has(&["et"])
        || !direct(t)
        || t.has(&[
            "ou", "entre", "veux", "hesite", "besoin", "acheter", "cherche", "faut", "trouve",
            "aimerais", "voudrais", "vais", "propose", "dois", "souhaite", "pourrais",
        ])
    {
        return None;
    }
    // A stated cardinal or a shared noun head and repeated determiners
    // establish both the domain and its order. A bare list is not enough.
    let text = tidy(&t.text);
    let counted =
        re(r"(?i)\b([\p{L}\d]+)\s+([\p{L}-]+)\s*[:,]\s*((?:une? )[^:.!?]+)$").captures(text);
    let (class, count, tail) = if let Some(c) = counted {
        (
            c.get(2)?.as_str(),
            Some(goal_graph::decimal(&c[1])?),
            c.get(3)?.as_str(),
        )
    } else {
        let c =
            re(r"(?i)^(?:j['’]ai|je vois|il y a|on a|voici|voilà) (une? ([\p{L}-]+) [^:.!?]+)$")
                .captures(text)?;
        (c.get(2)?.as_str(), None, c.get(1)?.as_str())
    };
    let mut names = vec![];
    let mut seen = BTreeSet::new();
    for phrase in re(r"(?i)\s+et\s+|\s*,\s*").split(tail) {
        let (article, description) = phrase.split_once(' ')?;
        let description = if count.is_none() {
            let (head, modifier) = description.split_once(' ')?;
            if normal(head) != normal(class) {
                return None;
            }
            modifier
        } else {
            description
        };
        let determiner = match normal(article).as_str() {
            "un" => "le",
            "une" => "la",
            _ => return None,
        };
        if !valid_subject(description)
            || !simple_value(description)
            || description.split_whitespace().count() > 3
            || !seen.insert(normal(description))
        {
            return None;
        }
        names.push(
            if normal(description).starts_with(['a', 'e', 'i', 'o', 'u']) {
                format!("l’{description}")
            } else {
                format!("{determiner} {description}")
            },
        );
    }
    let actual = goal_graph::decimal(&names.len().to_string())?;
    ((2..=4).contains(&names.len()) && count.is_none_or(|n| n == actual))
        .then(|| (class.to_owned(), names))
}

fn direct(t: &Turn) -> bool {
    links::episode(t)
        && !t.text.contains('?')
        && !t.has(&[
            "pas",
            "jamais",
            "ne",
            "sans",
            "probablement",
            "aurais",
            "devrait",
            "dit",
            "disait",
            "annonce",
            "cite",
            "lu",
            "entendu",
            "imaginons",
            "ni",
        ])
}

pub(super) enum Edit {
    Assign(Vec<Prop>),
    Substitute { rejected: String, instead: String },
}

fn simple(s: &str) -> bool {
    s.len() <= 84
        && s.split_whitespace().count() <= 7
        && simple_value(s)
        && !s.contains([',', ';', ':'])
        && !re(r"\b(?:et|ou|aussi|qui|je|tu|elle|il|on|nous|vous|mais|avant|demain)\b")
            .is_match(&normal(s))
}

fn assignment(span: &str, previous: Option<&Prop>) -> Option<Prop> {
    // In a coordination the verb alone can be missing. Supply the
    // previous predicate, never its subject or value.
    let (mut p, true) = relation(span, None).or_else(|| {
        let verb = &previous?.predicate;
        let c = re(r"(?i)^((?:le|la|l['’])\s*[\p{L}-]+)\s+((?:une?|des|du|de la) .+)$")
            .captures(span)?;
        relation(&format!("{} {verb} {}", &c[1], &c[2]), None)
    })?
    else {
        return None;
    };
    p.object = re(r"(?i)^(?:finalement|en fait|désormais|plutôt|maintenant) ")
        .replace(&p.object, "")
        .into_owned();
    if !valid_subject(&p.subject) || !simple(&p.object) {
        return None;
    }
    match p.predicate.as_str() {
        "a" if re(r"(?i)^(?:une?|des|du|de la)\s+").is_match(&p.object) => Some(p),
        "est"
            if !re(
                r"(?i)^(?:à|au|aux|en|sur|sous|dans|chez|devant|derrière|près|contre|pour)\b",
            )
            .is_match(&p.object) =>
        {
            Some(p)
        }
        "coûte" | "pèse" | "mesure" => Some(p),
        _ => None,
    }
}

pub(super) fn edit(t: &Turn) -> Option<Edit> {
    if !direct(t)
        || t.has(&[
            "ou", "crois", "voudrais", "vais", "faut", "devrais", "pense", "besoin", "seront",
        ])
    {
        return None;
    }
    let replacement = re(concat!(
        r"(?i)(?:^|,\s*)(?:c['’]est |plut[oô]t )?((?:une?|des|du|de la) [^,;]+?)\s+",
        r"(?:[àa] la place|au lieu) (?:du |de |des |d['’])(.+)$",
    ))
    .captures(tidy(&t.text));
    if let Some(c) = replacement {
        return (simple(&c[1]) && simple(&c[2])).then(|| Edit::Substitute {
            rejected: canonical_subject(&c[2]),
            instead: c[1].to_owned(),
        });
    }
    let mut props = vec![];
    for clause in &t.clauses {
        let cue = re(
            r"(?i)^(?:(?:non|finalement|en fait|pardon|oups|correction|je corrige|je rectifie|plutôt)[, :]+)+",
        );
        let trimmed = cue.replace(tidy(clause), "");
        for span in re(r"(?i)\s*,\s*|\s+et\s+").split(&trimmed) {
            let p = assignment(span, props.last())?;
            props.push(p);
        }
    }
    (1..=3)
        .contains(&props.len())
        .then_some(Edit::Assign(props))
}
