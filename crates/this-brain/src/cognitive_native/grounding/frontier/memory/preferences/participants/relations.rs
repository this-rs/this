//! An apposition such as “mon cousin Jo” introduces an explicit name
//! and role. A later name correction can edit only such a relation, and
//! no profession or other property is transferred to a different person.
use super::*;

const IDENTIFY: &str = "participant_relation";
const READ: &str = "participant_relation_read";
const CHANGE: &str = "participant_relation_change";

fn actor(t: &Turn) -> Option<(String, String)> {
    // Limit this projection to explicit relations to the speaker. Never
    // infer a relation from agreement, proximity, or a quoted description.
    let role = re(
        r"(?i)\b(?:mon|ma) (?:frère|sœur|soeur|voisine?|copine?|ami[e]?|collègue|père|mère|cousin[e]?|colocataire|compagnon|compagne|fille|fils|oncle|tante)\b",
    );
    let mut m = role.find_iter(&t.text);
    let r = m.next()?;
    if m.next().is_some() {
        return None;
    }
    let label = shift(r.as_str());
    Some((normal(&label).replace("œ", "oe"), label))
}

fn introduction(t: &Turn) -> Option<(Choice, bool)> {
    if !links::episode(t)
        || blocked(t)
        || t.has(&[
            "pas",
            "ne",
            "jamais",
            "peut",
            "pourrait",
            "pense",
            "on dit",
            "pretend",
            "disait",
            "annule",
            "par exemple",
            "ment",
            "histoire",
            "pseudonyme",
            "surnom",
        ])
    {
        return None;
    }
    let raw = tidy(&t.text);
    let body = unmarked(raw);
    let (role, label) = actor(t)?;
    // Require an explicit, capitalized name in the apposition. A simple
    // subject and verb stay with the ordinary assertion recognizer.
    let who = re(r"(?i)^(?:mon|ma) \p{L}+(?:,?\s+)").find(body)?;
    if shift(who.as_str().trim_end_matches([',', ' '])) != label {
        return None;
    }
    let rest = &body[who.end()..];
    let marker = re(r"(?i)^(?:c['’]est |s['’]appelle )");
    let correction = raw != body || marker.is_match(rest);
    let given = marker.replace(rest, "");
    let c = re(r"^(\p{Lu}[\p{L}-]+)(?:$|[ ,])").captures(&given)?;
    let name = &c[1];
    if !valid_name(name) || !name.chars().any(char::is_lowercase) || pronoun(&participant(name)?) {
        return None;
    }
    Some((Choice::new(role, name), correction))
}

fn records(prior: &[Turn]) -> Vec<Choice> {
    let mut state = Vec::<Choice>::new();
    for (idx, t) in prior.iter().enumerate().rev() {
        if !matches!(t.parent.as_str(), IDENTIFY | CHANGE)
            || !matches!(
                t.act.as_str(),
                "grounding_v6_listen" | "grounding_v6_revise"
            )
        {
            continue;
        }
        let Some((mut row, edit)) = introduction(t) else {
            continue;
        };
        if edit {
            if let Some(old) = state
                .iter_mut()
                .find(|old| old.actor == row.actor && links_to(prior, old, t))
            {
                *old = old.revised(&row.value);
                old.evidence.push(idx);
            }
        } else if let Some(old) = state
            .iter_mut()
            .find(|old| old.actor == row.actor && old.value == row.value)
        {
            old.evidence.push(idx)
        } else {
            row.evidence.push(idx);
            state.push(row)
        }
    }
    state
}

pub(super) fn expand(v: &View<'_>) -> Option<Idea> {
    let t = &v.now;
    if !t.has(&["mon", "ma"]) {
        return None;
    }
    let (r, label) = actor(t)?;
    let role = Idea::new(READ, Mode::Read, None, 17)
        .slot("role", &label)
        .slot("relation", &r);
    if let Some((row, false)) = introduction(t) {
        let mut i = role.slot("actor", &row.value);
        i.kind = IDENTIFY;
        i.mode = Mode::Tell;
        return Some(i);
    }
    if !v.prior.iter().any(|t| t.parent == IDENTIFY) {
        return None;
    }
    let mut i = role.slot("variable", "participant");
    if let Some((row, true)) = introduction(t) {
        i.kind = CHANGE;
        i.mode = Mode::Revise;
        i = i.slot("replacement", &row.value)
    } else if t.has(&["s appelle", "nom", "prenom", "appelle t", "qui est"])
        && (t.question || t.has(&["redis", "rappelle", "redonne"]))
        && !t.has(&["pas", "pourquoi", "nom de famille", "age", "vrai"])
    {
        if t.has(&[
            "travaille",
            "metier",
            "profession",
            "fait",
            "occupe",
            "boulot",
        ]) {
            i = i.slot("detail", true)
        }
        if t.has(&["avant", "auparavant", "au debut", "au depart"]) {
            i = i.slot("past", true)
        }
    } else {
        return None;
    }
    records(&v.prior)
        .iter()
        .any(|row| row.actor == r)
        .then_some(i)
}

pub(super) fn bind(v: &View<'_>, i: &Idea) -> Vec<Idea> {
    records(&v.prior)
        .iter()
        .filter_map(|row| {
            let mut f = form(row, i, &v.prior)?.slot("actor", &row.value);
            if i.get("relation") != Some(&row.actor) {
                f = f.slot("incompatible", "different_relation");
            } else if i.get("past").is_some() {
                if let Some(previous) = &row.previous {
                    f = f.slot("actor", previous)
                } else {
                    f = f.slot("incompatible", "missing_history")
                }
            } else if i.get("detail").is_some() {
                let src = &v.prior[*row.evidence.last()?];
                if src.parent == IDENTIFY {
                    f = f.slot("source", tidy(&src.text))
                }
            }
            Some(f)
        })
        .collect()
}

pub(super) fn render(i: &Idea) -> Option<String> {
    let role = cap(i.get("role")?);
    let who = i.get("replacement").or_else(|| i.get("actor"))?;
    if i.get("detail").is_some() {
        if let Some(source) = i.get("source") {
            return Some(format!("Tu m’avais dit « {source} »."));
        }
        return Some(format!(
            "{role} s’appelle {who}. Je n’ai pas plus de précisions."
        ));
    }
    if i.get("past").is_some() {
        return Some(format!(
            "Le prénom indiqué avant la correction était {who}."
        ));
    }
    Some(format!("{role} s’appelle {who}."))
}
