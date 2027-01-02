//! References to reported or hypothetical content are *mentions*, even
//! when the underlying sentence is grammatical. Read the original input,
//! never promote an earlier generated reply to an observation.
use super::*;

pub(super) fn provenance(text: &str, records: &[Record]) -> Option<Plan> {
    let n = normal(text);
    let w = n.split_whitespace().collect::<Vec<_>>();
    let question = question_text(text) || has(&w, &["confirme", "rappelle", "redis", "resume"]);
    if !question || w.len() > 26 {
        return None;
    }
    let mut origin = None;
    let mut repeats = 0;
    for r in records.iter().rev().take(10) {
        match &r.body {
            Event::Episode { act, input, .. }
                if matches!(
                    act.as_str(),
                    "scope_reported" | "scope_mention" | "scope_hypothetical"
                ) =>
            {
                origin = Some((r, input, act));
                break;
            }
            Event::Episode { act, .. } if act == "grounding_abstain" => {
                repeats += 1;
            }
            Event::Episode { act, .. }
                if matches!(
                    act.as_str(),
                    "social" | "greeting" | "clarify" | "clarify_local"
                ) => {}
            _ => return None,
        }
    }
    let (r, input, act) = origin?;
    let reference = normal(input);
    let shared = w.iter().any(|token| {
        token.len() >= 4
            && !matches!(
                *token,
                "avec" | "elle" | "cette" | "suis" | "pour" | "dans" | "quel" | "nous" | "donc"
            )
            && contains_term(&reference, token)
    });
    let epistemic = has(
        &w,
        &[
            "vrai",
            "vraiment",
            "sur",
            "sure",
            "preuve",
            "prouve",
            "confirme",
            "confirmee",
            "verifie",
            "certitude",
            "certain",
            "sait",
            "sais",
            "crois",
            "fiable",
            "affirmation",
            "fait",
            "faits",
            "source",
            "information",
            "hypothese",
            "citation",
        ],
    );
    let recall = has(
        &w,
        &[
            "rapporte",
            "dit",
            "cite",
            "mentionne",
            "raconte",
            "pretend",
            "disait",
            "redit",
            "rappelle",
        ],
    );
    if !(shared || epistemic || recall)
        || (has(
            &w,
            &["toi", "es", "nom", "appelle", "prenom", "faire", "camera"],
        ) && !shared
            && !epistemic)
    {
        return None;
    }
    // Shared nouns alone do not turn an ordinary fact check into a request
    // for attribution. Delegate complete propositions to the inference path.
    if !epistemic && !recall && relation(text, None).is_some() {
        return None;
    }
    let kind = match act.as_str() {
        "scope_mention" => "une citation",
        "scope_reported" => "un témoignage indirect",
        _ => "une hypothèse",
    };
    let answer = if recall && !epistemic {
        format!("Tu as dit « {} ». Je le garde comme {kind}.", tidy(input))
    } else if repeats > 0 {
        format!(
            "Ce que je peux confirmer, c’est que tu m’as rapporté « {} ». Pour aller plus loin, il faudrait une source indépendante.",
            tidy(input)
        )
    } else {
        format!("Je ne peux pas le confirmer. Pour l’instant, je n’ai qu’{kind}.")
    };
    outcome(
        vec![],
        None,
        vec![answer],
        json!({"operation":"attribute","record":r.digest,"source_act":act,"status":"unconfirmed","evidence_of":"utterance_only"}),
        Kind::Abstain,
    )
}

// Third-person forms never rebind the interlocutor. The most recent
// verified named non-speaker can be recovered across an intervening
// first-person aside. Two candidates in the same frame are ambiguous.
pub(super) fn group<'a>(m: &'a Memory, records: &[Record]) -> Vec<&'a Prop> {
    let mut group = Vec::new();
    let mut expected = records.last().map(|r| r.seq);
    for r in records.iter().rev().take(24) {
        if expected != Some(r.seq) {
            break;
        }
        expected = r.seq.checked_sub(1);
        match &r.body {
            Event::Episode { act, .. } if act == "context_shift" => break,
            Event::Episode { .. } if !group.is_empty() => break,
            Event::Observation { prop, .. } if prop.subject != "toi" => {
                if let Some((_, p, _)) = m.obs.iter().find(|f| f.0 == r.digest) {
                    group.push(p)
                }
            }
            _ => {}
        }
    }
    group
}
pub(super) fn other<'a>(m: &'a Memory, records: &[Record]) -> Option<&'a Prop> {
    let candidates = group(m, records);
    let first = *candidates.first()?;
    candidates
        .iter()
        .all(|p| p.subject == first.subject)
        .then_some(first)
}

pub(super) fn polite(s: String) -> String {
    let pairs = [
        ("Tu t’appelles ", "Vous vous appelez "),
        ("Tu habites ", "Vous habitez "),
        ("Tu préfères ", "Vous préférez "),
        ("Tu aimes ", "Vous aimez "),
        ("Tu adores ", "Vous adorez "),
        ("Tu écoutes ", "Vous écoutez "),
        ("Tu travailles ", "Vous travaillez "),
        ("Tu pratiques ", "Vous pratiquez "),
        ("Tu joues ", "Vous jouez "),
        ("Tu détestes ", "Vous détestez "),
        ("Tu as ", "Vous avez "),
        ("Ton ", "Votre "),
        ("Ta ", "Votre "),
        ("Tes ", "Vos "),
        ("Tu parles ", "Vous parlez "),
        ("tu m’as ", "vous m’avez "),
        ("tu me l’avais ", "vous me l’aviez "),
        ("ta correction", "votre correction"),
        ("ton prénom", "votre prénom"),
        ("avec toi", "avec vous"),
        ("je t’appellerai", "je vous appellerai"),
    ];
    pairs.iter().fold(s, |s, (a, b)| s.replace(a, b))
}
