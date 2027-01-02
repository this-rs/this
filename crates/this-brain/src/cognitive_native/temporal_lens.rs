//! Bounded temporal interpretation for the local legacy journal. A typed
//! relation proof is also scoped to a version of that journal. Unknown real
//! dates, ambiguous revision anchors and future/conditional states are never
//! treated as the current state. No timestamp or physical history is inferred.
use super::lexical_slot_lens as lex;
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum TimeRequest {
    Current { explicit: bool },
    BeforeRevision { latest: bool },
    PastUnanchored,
    Unresolved,
}

pub(super) fn classify(w: &[String]) -> TimeRequest {
    let has = |set: &[&str]| w.iter().any(|x| set.contains(&x.as_str()));
    let before = has(&["avant", "prealablement"]);
    let revision = has(&[
        "correction",
        "rectification",
        "revision",
        "changement",
        "modification",
        "ajustement",
    ]);
    let current = has(&[
        "maintenant",
        "actuellement",
        "actuel",
        "actuelle",
        "present",
    ]);
    let other_time = has(&[
        "apres",
        "hier",
        "demain",
        "autrefois",
        "jadis",
        "futur",
        "sera",
        "serait",
        "seront",
    ]) || w
        .windows(2)
        .any(|x| x == ["plus", "tard"] || x == ["aujourd", "hui"]);
    let past = has(&[
        "etait",
        "etaient",
        "avait",
        "avaient",
        "anciennement",
        "auparavant",
        "precedemment",
    ]);
    if other_time || current && (before || past) {
        return TimeRequest::Unresolved;
    }
    if before {
        if revision {
            return TimeRequest::BeforeRevision {
                latest: has(&["dernier", "derniere", "recent", "recente"]),
            };
        }
        return TimeRequest::Unresolved;
    }
    if past {
        return TimeRequest::PastUnanchored;
    }
    TimeRequest::Current { explicit: current }
}

pub(super) struct RevisionAnchor<'a> {
    pub retraction: &'a Record,
    pub observation: &'a Record,
}

/// The verified hash chain and graph must already have been re-read. Only a
/// real explicit Retract of a compatible observation is a historical anchor;
/// a generated sentence, guessed date or same-looking alias is not.
pub(super) fn revisions<'a>(
    records: &'a [Record],
    subject: &str,
    relation: &str,
    model: &lex::Model,
) -> Vec<RevisionAnchor<'a>> {
    let mut matched = Vec::new();
    for (i, event) in records.iter().enumerate() {
        let Event::Retract { target, .. } = &event.body else {
            continue;
        };
        let Some(old) = records[..i].iter().find(|r| &r.digest == target) else {
            continue;
        };
        let Event::Observation {
            prop, truth: true, ..
        } = &old.body
        else {
            continue;
        };
        if normal(&prop.subject) != normal(subject) || prop.predicate != "est" {
            continue;
        }
        let tokens = normal(&prop.object)
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if model.object(&tokens).is_ok_and(|c| c.relation == relation) {
            matched.push(RevisionAnchor {
                retraction: event,
                observation: old,
            });
        }
    }
    matched
}
