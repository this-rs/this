//! Scope is an argument of the relation, not evidence of recency.
use super::*;

pub(super) fn outside_episode(t: &Turn) -> bool {
    !t.question && t.has(&["minutes","min","kg","kilos","cartons","apporte","gerer","par","chaque"])
        && re(r"\b(?:dans|selon|pour|extrait de) (?:le|la|un|une|mon|ma|son|sa|ce|cette|notre) (?:roman|livre|film|fiction|fable|conte|exemple|scenario|histoire|reve|recit)\b").is_match(&t.n)
}

// Resolve the identity once for all legs. An unqualified edit cannot
// merge two already distinguished trips. A new named trip can coexist.
pub(super) fn journey(t: &Turn, h: &Timeline) -> Option<Option<String>> {
    let mut keys = re(r"(?i:\b(?:à|pour|vers|de|depuis|trajet|sur) )(\p{Lu}[\p{L}’-]{1,39})\b")
        .captures_iter(&t.text)
        .map(|m| normal(&m[1]))
        .collect::<BTreeSet<_>>();
    if !keys.is_empty() {
        return (keys.len() == 1).then(|| keys.pop_first());
    }
    let mut previous = h
        .live()
        .filter(|r| !r.edge.withdrawn && r.edge.relation == Kind::Duration)
        .map(|r| r.edge.anchor.clone())
        .collect::<BTreeSet<_>>();
    (previous.len() < 2).then(|| previous.pop_first().flatten())
}

// An explicit old value is a compare-and-set condition, including for
// direct predicates. Keep an empty domain on mismatch to block a write.
pub(super) fn qualifies(t: &Turn, h: &Timeline, edge: &mut Edge) -> bool {
    let Some(anchor) = journey(t, h) else {
        return false;
    };
    edge.anchor = anchor;
    let Some(clause) = t.text.get(edge.span[0]..edge.span[1]) else {
        return false;
    };
    let n = normal(clause);
    if let Some((_, tail)) = n.split_once("au lieu de ") {
        let Some(old) = tail.split_whitespace().next().and_then(cues::amount) else {
            return false;
        };
        return h.live().any(|r| {
            !r.edge.withdrawn && r.edge.same_slot(edge) && r.edge.value == old.to_string()
        });
    }
    true
}

pub(super) fn scope_conflict(t: &Turn, h: &Timeline) -> bool {
    if !t.has(&[
        "aller", "retour", "temps", "minutes", "trajet", "duree", "en tout", "total", "ecart",
    ]) {
        return false;
    }
    let mut legs = h
        .live()
        .filter(|r| !r.edge.withdrawn && r.edge.relation == Kind::Duration)
        .peekable();
    if legs.peek().is_none() {
        return false;
    }
    let Some(key) = journey(t, h) else {
        return true;
    };
    !legs.any(|r| r.edge.anchor == key)
}
