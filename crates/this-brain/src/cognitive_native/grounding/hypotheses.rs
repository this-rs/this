//! Joint interpretation of clauses and dependencies. A candidate is not
//! evidence. Resolve it against live records before producing a delta. Only
//! the winning plan crosses the existing conversation / archive boundary.
use super::*;
mod amounts;
mod bindings;
pub(super) mod frames;
mod reading;
pub(in crate::cognitive_native) use frames::phrase;

const INFORM: &str = "grounding_v3_inform";
const RECALL: &str = "grounding_v3_recall";
const RESUMED: &str = "grounding_v3_resumed";
const ASK: &str = "grounding_v3_ask";
const RESERVE: &str = "grounding_v3_reserve";

/// Each scope produces at most one plan. A bound revision outranks an
/// unqualified preference. A social account has no evidentiary authority.
pub(in crate::cognitive_native) fn arbitrate(
    ground: Option<Plan>,
    social: Option<social_exchange::Plan>,
    continuation: Option<act_dispatch::Plan>,
    goal: Option<act_dispatch::Plan>,
) -> Option<conversation_bridge::Plan> {
    use conversation_bridge::Plan as Route;
    let mut plans = Vec::new();
    if let Some(p) = ground {
        let rank = match p.act {
            "grounding_abstain" | RESERVE => 3,
            "grounding_ask" | ASK => 6,
            _ if p.changes.is_empty() => 8,
            _ => 9,
        };
        plans.push((p.act, rank, Route::Ground(p)));
    }
    if let Some(p) = social {
        plans.push((p.act, 5, Route::Social(p)))
    }
    if let Some(p) = goal {
        plans.push((p.act, 7, Route::Dispatch(p)))
    }
    if let Some(p) = continuation {
        let binding = [
            "revision_binding",
            "choice_binding",
            "proposal_binding",
            "allocation",
        ]
        .iter()
        .any(|k| !p.proof["continuation"][*k].is_null());
        plans.push((p.act, if binding { 10 } else { 4 }, Route::Dispatch(p)));
    }
    if plans.len() == 1 {
        return Some(plans.pop()?.2);
    }
    let (selected, proof) = select_native(plans.iter().map(|(a, w, _)| (*a, *w)).collect()).ok()?;
    let mut route = plans.into_iter().find(|(a, _, _)| *a == selected)?.2;
    let world = match &mut route {
        Route::Ground(p) => &mut p.proof,
        Route::Social(p) => &mut p.proof,
        Route::Dispatch(p) => &mut p.proof,
        _ => return None,
    };
    world["scope_choice"] = proof;
    Some(route)
}

fn answer(
    act: &'static str,
    parts: Vec<String>,
    focus: Option<Prop>,
    changes: Vec<Event>,
    proof: Value,
) -> Option<Plan> {
    if parts.is_empty() || parts.len() > 6 || parts.iter().map(String::len).sum::<usize>() > 3000 {
        return None;
    }
    let mut options = vec![(RESERVE, 1)];
    if act != RESERVE {
        options.push((act, 4))
    }
    let (selected, decision) = select_native(options).ok()?;
    if selected != act {
        return None;
    }
    Some(Plan {
        act,
        parts,
        focus,
        changes,
        decision,
        proof: json!({"schema":"this-discourse/3","local_only":true,"authority":false,"interpretation":proof}),
    })
}
fn reserve(reason: &str, text: String) -> Option<Plan> {
    answer(
        RESERVE,
        vec![text],
        None,
        vec![],
        json!({"operation":"abstain","reason":reason}),
    )
}

/// An interrogative complement of a belief verb is not a report by the
/// speaker. In particular it never establishes a new witness.
pub(in crate::cognitive_native) fn restricted(
    text: &str,
    records: &[Record],
    scope: speech_admission::Scope,
) -> Option<Plan> {
    if scope!=speech_admission::Scope::Reported || !question_text(text) ||
       !re(r"(?i)^(?:et |mais )?(?:tu (?:penses|crois|sais|dirais)|(?:penses|crois|sais)-tu|est-ce que tu (?:penses|crois|sais)) (?:que |qu['’])").is_match(text){return None}
    let n = normal(text);
    if has(
        &n.split_whitespace().collect::<Vec<_>>(),
        &[
            "ouvre",
            "envoie",
            "lance",
            "commande",
            "camera",
            "micro",
            "permission",
        ],
    ) {
        return None;
    }
    let mut p = episode::provenance(text, records).or_else(|| {
        reserve(
            "unobserved_complement",
            "Je n’ai pas assez d’informations pour le savoir. Qu’est-ce qui te le fait penser ?"
                .into(),
        )
    })?;
    p.act = RESERVE;
    p.decision = select_native(vec![(RESERVE, 1)]).ok()?.1;
    p.proof["scope"] = json!("interrogative_no_assertion");
    Some(p)
}

fn last_focus(records: &[Record], m: &Memory) -> Option<Prop> {
    for r in records.iter().rev().take(24) {
        if let Event::Episode { act, focus, .. } = &r.body {
            if matches!(
                act.as_str(),
                "context_shift" | "goal_change" | "composite_goal" | "multi_goal_dispatch"
            ) {
                break;
            }
            if let Some(p) = focus {
                if m.obs.iter().any(|(_, v, _)| v == p) {
                    return Some(p.clone());
                }
            }
        }
    }
    None
}

fn denied(w: &[&str]) -> bool {
    has(
        w,
        &[
            "internet",
            "obrain",
            "camera",
            "microphone",
            "acces",
            "identifiant",
            "identifiants",
            "autorisation",
            "permission",
            "email",
            "telephone",
            "secret",
            "password",
            "efface",
            "supprime",
            "recherche",
            "publie",
            "envoie",
            "commande",
            "lance",
            "appareil",
            "regle",
            "si",
            "supposons",
            "imaginons",
            "aurait",
            "aurais",
            "serait",
            "serais",
            "pourrait",
            "probablement",
            "hypothese",
            "semble",
            "parait",
            "peutetre",
            "tutoie",
            "vouvoie",
            "tutoyer",
            "vouvoyer",
            "budget",
            "contraintes",
            "objectif",
        ],
    )
}

pub(in crate::cognitive_native) fn complete(text: &str, records: &[Record]) -> Option<Plan> {
    let base = super::plan(text, records);
    let n = normal(text);
    let w = n.split_whitespace().collect::<Vec<_>>();
    if w.len() > 72
        || w.is_empty()
        || denied(&w)
        || n.contains("peut etre")
        || n.contains("il parait")
        || social_exchange::register_request(text)
    {
        return base;
    }
    let m = Memory::replay(records);
    let mut next = interpretation(text, records, &m, &w, base.as_ref());
    if let Some(p) = &mut next {
        if social_exchange::formal(records) {
            p.parts = p
                .parts
                .drain(..)
                .map(|part| {
                    episode::polite(part)
                        .replace("Tu m’as ", "Vous m’avez ")
                        .replace("Tu peux ", "Vous pouvez ")
                        .replace("Tu veux ", "Vous voulez ")
                        .replace("Tu ne m’as ", "Vous ne m’avez ")
                        .replace(
                            "Tu souhaites que je t’appelle",
                            "Vous souhaitez que je vous appelle",
                        )
                        .replace("tu m’avais ", "vous m’aviez ")
                        .replace("Tu vas ", "Vous allez ")
                })
                .collect()
        }
        p.proof["prefix"] = json!(records.last().map(|r| &r.digest));
        if let Some(old) = base.as_ref() {
            p.proof["prior_candidate"] =
                json!({"act":old.act,"operation":old.proof["interpretation"]["operation"]});
        }
    }
    next.or(base)
}

fn interpretation(
    text: &str,
    records: &[Record],
    m: &Memory,
    w: &[&str],
    base: Option<&Plan>,
) -> Option<Plan> {
    // A follow-up binds the exact pending item, even if a side issue has
    // intervened. Re-resolve on today's prefix so obsolete values cannot win.
    if let Some(p) = bindings::resume(text, records, m) {
        return Some(p);
    }
    if base.is_some_and(|p| p.proof.get("answers").is_some() || p.act == "grounding_ask") {
        return None;
    }
    if let Some(p) = frames::ambiguous(text, records, m) {
        return Some(p);
    }
    if let Some(p) = amounts::explain(text, records, m) {
        return Some(p);
    }
    if let Some(p) = amounts::ambiguous(text, records, m) {
        return Some(p);
    }
    let spans = clauses(text)?;
    if spans.len() > 1
        && question_text(text)
        && spans[..spans.len() - 1].iter().all(|s| {
            let n = normal(s);
            n.split_whitespace().count() < 8
                && !has(
                    &n.split_whitespace().collect::<Vec<_>>(),
                    &[
                        "suis",
                        "appelle",
                        "habite",
                        "veux",
                        "ai",
                        "est",
                        "aime",
                        "adore",
                        "vais",
                        "fais",
                        "achete",
                        "donne",
                        "reste",
                        "travaille",
                        "a",
                    ],
                )
        })
    {
        if let Some(q) = reading::read(text, records, m, base) {
            return Some(q);
        }
        if let Some(q) = reading::read(spans.last()?, records, m, base) {
            return Some(q);
        }
    }
    let (end, earlier) = spans.split_last()?;
    let request = question_text(end)
        || has(
            w,
            &[
                "dis",
                "rappelle",
                "redis",
                "rappelles",
                "recapitule",
                "resume",
                "souviens",
                "combien",
                "lequel",
                "laquelle",
                "quand",
                "pourquoi",
                "rappeler",
                "redire",
            ],
        );
    if request && earlier.is_empty() {
        return reading::read(text, records, m, base);
    }
    if request && !earlier.is_empty() {
        // Only a fully interpreted question can release the provisional
        // changes of a compound utterance.
        let mut declaration = frames::declare(earlier, records, m, true)
            .or_else(|| propose(text, records, earlier, Memory::replay(records), None))?;
        let mut prefix = records.to_vec();
        for change in &declaration.changes {
            let prev = prefix.last().map(|r| r.digest.clone()).unwrap_or_default();
            prefix.push(record(next_seq(&prefix)?, prev, change.clone()).ok()?);
        }
        let fresh = Memory::replay(&prefix);
        let old = super::plan(end, &prefix);
        let q = reading::read(end, &prefix, &fresh, old.as_ref()).or(old)?;
        if !q.changes.is_empty()
            || !matches!(
                q.act,
                RECALL | RESERVE | "grounding_recall" | "grounding_abstain"
            )
        {
            return None;
        }
        if base.is_some_and(|p| p.proof.get("followup").is_some()) && q.act == "grounding_recall" {
            return None;
        }
        if has(
            &normal(end).split_whitespace().collect::<Vec<_>>(),
            &["toi", "ton", "tu"],
        ) && q.proof["interpretation"]["operation"] == "persona"
        {
            declaration.parts.extend(q.parts)
        } else {
            declaration.parts = q.parts
        }
        let mut result = answer(
            INFORM,
            declaration.parts,
            q.focus.or(declaration.focus),
            declaration.changes,
            json!({"operation":"declare_then_read","declaration":declaration.proof,"read_version":prefix.last()?.digest}),
        )?;
        result.proof["followup"] = q.proof;
        return Some(result);
    }
    if spans.iter().any(|s| question_text(s)) {
        return None;
    }
    if spans.len() > 1 && !text.contains(['!', '?', ';', '.']) {
        if let Some(p) = frames::declare(&[text], records, m, false) {
            return Some(p);
        }
    }
    frames::declare(&spans, records, m, base.is_none())
}
