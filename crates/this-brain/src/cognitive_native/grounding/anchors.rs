//! Deictic anchors for tangible objects and dated commitments. A record
//! describes what the user said. It never schedules a real appointment.
use super::*;

pub(super) fn owned(body: &str) -> Option<&str> {
    let c = re(r"(?i)^(?:un|une|mon|ma)\s+([\p{L}-]+)$").captures(tidy(body))?;
    c.get(1).map(|m| m.as_str())
}

pub(super) fn identify(s: &str, focus: Option<&Prop>) -> Option<(Prop, bool)> {
    if s.contains([';', ',', '.', '?', '!']) || question_text(s) {
        return None;
    }
    let n = normal(s);
    let w = n.split_whitespace().collect::<Vec<_>>();
    if has(
        &w,
        &[
            "pas",
            "jamais",
            "peut",
            "pourrait",
            "avais",
            "avait",
            "ou",
            "si",
            "plus",
            "aurais",
            "peux",
            "sans",
            "il",
            "faudrait",
            "que",
            "qu",
            "ignore",
            "devrait",
            "dois",
            "devez",
            "probablement",
            "pense",
            "que",
            "essaie",
            "veux",
            "cherche",
            "trouve",
            "dis",
            "quand",
            "pourquoi",
            "comment",
            "et",
            "mais",
        ],
    ) {
        return None;
    }
    let ownership = re(
        r"(?i)^j['’]ai\s+(?:(adopté|acheté|recueilli|reçu)\s+)?((?:un|une)\s+[\p{L}-]+)(?:\s+qui s['’]appelle\s+([\p{L}’' -]+))?$",
    );
    let place = re(
        r"(?i)^(?:j['’]ai (?:rangé|placé|posé|laissé|mis|déposé|caché)|je (?:range|pose|mets|laisse))\s+((?:le |la |l['’]|les |mes |mon |ma |un |une )[\p{L}’' -]+?)\s+((?:dans|à|au|sous|sur|derrière|devant|chez|près de|à côté de|entre|contre)\s+.+)$",
    );
    let state = re(
        r"(?i)^((?:le |la |l['’]|les |mes |mon |ma )[\p{L}’' -]+?)\s+(?:se trouve(?:nt)?|est|sont)\s+((?:dans|sous|sur|derrière|devant|chez|près de|à côté de|entre|contre)\s+.+)$",
    );
    let date = re(
        r"(?i)^((?:le |la |l['’]|les |mes |mon |ma )[\p{L}’' -]+?)\s+(?:est|a lieu|commence|débute|est prévu[e]?|est fixé[e]?)\s+((?:(?:lundi|mardi|mercredi|jeudi|vendredi|samedi|dimanche|demain|aujourd['’]hui)\s+)?(?:à\s*)?\d{1,2}\s*(?:h|:|heures?)\s*\d{0,2})$",
    );
    let (sub, rel, value) = if let Some(c) = ownership.captures(s) {
        if let Some(name) = c.get(3) {
            if !valid_name(name.as_str()) {
                return None;
            }
            (c[2].to_owned(), "nom", name.as_str().to_owned())
        } else {
            ("toi".to_owned(), "possède", c[2].to_owned())
        }
    } else if let Some(c) = place.captures(s).or_else(|| state.captures(s)) {
        (c[1].to_owned(), "lieu", c[2].to_owned())
    } else if let Some(c) = date.captures(s) {
        clock(&c[2])?;
        (c[1].to_owned(), "horaire", c[2].to_owned())
    } else {
        let p = focus.filter(|p| matches!(p.predicate.as_str(), "lieu" | "horaire"))?;
        if (p.predicate == "lieu"
            && re(r"(?i)^(?:dans|sous|sur|derrière|devant|chez|près de|à côté de)\s+").is_match(s))
            || (p.predicate == "horaire" && clock(s).is_some())
        {
            (p.subject.clone(), p.predicate.as_str(), s.to_owned())
        } else {
            return None;
        }
    };
    let p = Prop {
        subject: sub,
        predicate: rel.into(),
        object: value,
    };
    p.valid().then_some((p, true))
}

pub(super) fn clock(s: &str) -> Option<(String, u32)> {
    let c=re(r"(?i)^(?:(lundi|mardi|mercredi|jeudi|vendredi|samedi|dimanche|demain|aujourd['’]hui)\s+)?(?:à\s*)?(\d{1,2})\s*(?:heures?|h|:)\s*(\d{0,2})$").captures(s.trim())?;
    let hour = c[2].parse::<u32>().ok()?;
    let minute = if c[3].is_empty() {
        0
    } else {
        c[3].parse::<u32>().ok()?
    };
    if hour >= 24 || minute >= 60 {
        return None;
    }
    Some((
        c.get(1).map_or_else(String::new, |v| normal(v.as_str())),
        hour * 60 + minute,
    ))
}
pub(super) fn compare(w: &[&str], facts: &[&Fact]) -> Option<(String, Value)> {
    if facts.len() < 2
        || !facts
            .iter()
            .all(|(_, p, t)| *t && field(&p.predicate) == "time")
    {
        return None;
    }
    let mut day = None;
    let mut times = Vec::new();
    for (id, p, _) in facts {
        let (d, min) = clock(&p.object)?;
        if day.replace(d.clone()).is_some_and(|other| other != d) {
            return None;
        }
        times.push((min, &p.subject, &p.object, id))
    }
    times.sort();
    let low = times.first()?;
    let high = times.last()?;
    let diff = high.0 - low.0;
    let first = !has(w, &["dernier", "derniere", "tard", "apres"]);
    let rank = if first { low } else { high };
    if times.iter().filter(|t| t.0 == rank.0).count() > 1 {
        return None;
    }
    let order = if first { "en premier" } else { "en dernier" };
    let msg = format!(
        "{} vient {order}, {}. L’écart entre les deux extrêmes est de {diff} minutes.",
        person(rank.1),
        rank.2
    );
    Some((
        msg,
        json!({"operation":"time_order","shared_day":day,"ordered":times,"difference_minutes":diff}),
    ))
}
