//! Resolve bindings over live evidence. Relevance, actor and property are
//! independent constraints. Neither recency nor a high lexical score can
//! turn two compatible readings into a unique answer.
use super::*;

pub(super) fn mentions(m: &Memory, n: &str) -> BTreeSet<String> {
    m.obs
        .iter()
        .filter(|(_, p, _)| {
            p.subject != "toi"
                && labels(m, &p.subject)
                    .iter()
                    .any(|name| contains_term(n, name))
        })
        .map(|(_, p, _)| p.subject.clone())
        .collect()
}
pub(super) struct Target<'a> {
    pub kind: &'a str,
    pub actors: BTreeSet<String>,
    pub requested: Option<&'a str>,
    pub value: Option<&'a str>,
    pub many: bool,
}

fn matches_value(a: &str, b: &str) -> bool {
    let clean = |s: &str| {
        canonical_subject(s)
            .split_whitespace()
            .filter(|t| {
                !matches!(
                    *t,
                    "a" | "de" | "du" | "en" | "au" | "aux" | "des" | "bien" | "beaucoup"
                )
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    clean(a) == clean(b)
}

pub(super) fn resolve<'a>(m: &'a Memory, target: Target<'_>) -> Option<(Vec<&'a Fact>, Value)> {
    // At the coarse scale, only expand records in the union of the actor
    // and property neighbourhoods, never the entire long archive.
    let pool = m
        .obs
        .iter()
        .rev()
        .filter(|(_, p, _)| {
            field(&p.predicate) == target.kind || target.actors.contains(&p.subject)
        })
        .collect::<Vec<_>>();
    if pool.is_empty() || pool.len() > 24 {
        return None;
    }
    let mut theory = Theory::new();
    let mut candidates = vec![];
    let mut tests = vec![];
    let mut rows = vec![];
    for (i, (id, p, t)) in pool.iter().enumerate() {
        let proposed = theory.claim(&format!("reading_{i}")).ok()?;
        let checks = [
            (
                "actor",
                target.actors.is_empty() || target.actors.contains(&p.subject),
            ),
            ("property", field(&p.predicate) == target.kind),
            (
                "relation",
                target.requested.is_none_or(|s| s == p.predicate),
            ),
            (
                "value",
                target.value.is_none_or(|s| matches_value(s, &p.object)),
            ),
        ];
        let mut guards = vec![];
        for (role, allowed) in checks {
            let lit = theory.claim(&format!("{role}_{i}")).ok()?;
            theory.known(if allowed { lit } else { !lit }).ok()?;
            theory.implies(proposed, lit).ok()?;
            guards.push(lit);
        }
        theory
            .rule(resolve::Rule::when(guards).then([proposed]))
            .ok()?;
        tests.push(proposed);
        candidates.push(
            json!({"event":id,"actor":p.subject,"relation":p.predicate,"truth":t,"checks":checks}),
        );
    }
    let report = theory.resolve(
        &Query {
            why: tests,
            ..Default::default()
        },
        resolve::Limits::DEFAULT,
    );
    if !report.matches_theory(&theory) || !report.known_holds() {
        return None;
    }
    let trace = report.json(&theory);
    for (i, item) in pool.iter().enumerate() {
        let name = format!("reading_{i}");
        let witness = trace["why"]
            .as_array()?
            .iter()
            .find(|x| x["literal"] == name)?;
        if witness["proved"] != true || witness["level"] != "certain" {
            return None;
        }
        if witness["verdict"] == "follows" {
            rows.push(*item)
        } else if witness["verdict"] != "ruled_out" {
            return None;
        }
    }
    let mut proof = json!({"field":target.kind,"requirements":target.actors,"readings":candidates,"selection":trace});
    if !target.many && rows.len() > 1 {
        let actors = rows
            .iter()
            .map(|(_, p, _)| p.subject.clone())
            .collect::<BTreeSet<_>>();
        let (_, discrimination) = resolve_actors(&actors, &[], false)?;
        proof["actor_choice"] = discrimination;
    }
    Some((rows, proof))
}

pub(super) fn clarify(text: &str, m: &Memory, facts: &[&Fact], proof: Value) -> Option<Plan> {
    let names = facts
        .iter()
        .map(|(_, p, _)| display_name(m, &p.subject))
        .collect::<BTreeSet<_>>();
    if names.len() < 2 || names.len() > 6 {
        return None;
    }
    let topic = join(&names.into_iter().collect::<Vec<_>>(), "ou");
    if topic.len() > 600 {
        return None;
    }
    answer(
        ASK,
        vec![format!("Tu veux parler de {topic} ?")],
        None,
        vec![Event::OpenQuestion {
            topic,
            source: text.into(),
        }],
        json!({"operation":"bind","bindings":proof}),
    )
}
pub(super) fn resume(text: &str, records: &[Record], m: &Memory) -> Option<Plan> {
    if question_text(text) || text.split_whitespace().count() > 5 {
        return None;
    }
    let n = normal(text);
    let mut cursor = records.last()?.seq;
    for (i, r) in records.iter().enumerate().rev().take(32) {
        if cursor != r.seq {
            return None;
        }
        cursor = cursor.saturating_sub(1);
        let Event::Episode { act, .. } = &r.body else {
            continue;
        };
        if matches!(
            act.as_str(),
            "context_shift"
                | RECALL
                | INFORM
                | RESUMED
                | "grounding_recall"
                | "goal_ask"
                | "goal_change"
        ) {
            break;
        }
        let act = if act == "grounding_v4_bind" {
            ASK
        } else {
            act.as_str()
        };
        if !matches!(act, "grounding_ask" | ASK) {
            continue;
        }
        if act == "grounding_ask" && i + 1 == records.len() {
            return None;
        }
        let q = records.get(i.checked_sub(1)?)?;
        let Event::OpenQuestion { source, topic } = &q.body else {
            return None;
        };
        if q.seq + 1 != r.seq {
            return None;
        }
        if act == ASK && normal(source).starts_with("j en ") {
            return amounts::resume(source, topic, text, &q.digest, records, m);
        }
        let mut names = m
            .obs
            .iter()
            .filter(|(_, p, _)| {
                let label = display_name(m, &p.subject);
                contains_term(&normal(topic), &normal(&label))
                    && (labels(m, &p.subject)
                        .iter()
                        .any(|s| matches_value(&n, s) || n == format!("pour {s}"))
                        || (p.subject == "toi" && n == "moi"))
            })
            .map(|(_, p, _)| p.subject.clone())
            .collect::<BTreeSet<_>>();
        if names.len() != 1 {
            return None;
        }
        let name = names.pop_first()?;
        // Never reinterpret a stale pending assertion across another write
        // to that subject. A question may read its newly corrected value.
        let mut result = if question_text(source) {
            if act == ASK {
                reading::bound(source, records, m, Some(&name))?
            } else {
                recall(source, records, m, Some(&name))?
            }
        } else {
            if records[i + 1..].iter().any(|r| {
                matches!(&r.body,Event::Observation{prop,..} if prop.subject==name)
                    || matches!(r.body, Event::Retract { .. })
            }) {
                return None;
            }
            let (_, prop, _) = m.obs.iter().find(|(_, p, _)| p.subject == name)?;
            if act == ASK {
                frames::bound_declaration(&[source], records, m, true, Some(prop))?
            } else {
                let (given, _, _) = assertion(source, Some(prop))?;
                if given.subject != name {
                    return None;
                }
                propose(
                    source,
                    records,
                    &[source],
                    Memory::replay(records),
                    Some(prop),
                )?
            }
        };
        if !matches!(
            result.act,
            INFORM | RECALL | "grounding_recall" | "grounding_inform"
        ) {
            return None;
        }
        result.act = RESUMED;
        result.proof["answers"] = json!([q.digest]);
        result.proof["resolution"] = json!({"source":source,"actor":name,"selected_at":r.digest});
        result.decision = select_native(vec![(RESERVE, 1), (result.act, 3)]).ok()?.1;
        return Some(result);
    }
    None
}
