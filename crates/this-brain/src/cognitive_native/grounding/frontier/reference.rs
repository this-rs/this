//! Resolve an operation and its arguments separately. A scored candidate
//! is not a fact. Persist only links into the verified speaker journal.
use super::*;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Binding {
    pub(super) target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) predecessor: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct References {
    version: u8,
    /// UTF-8 bytes after optional greeting removal. Never a rewritten phrase.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) fragment: Option<[usize; 2]>,
    pub(super) selected: Option<Binding>,
    pub(super) domain: Vec<Binding>,
    // Keep admissible hypotheses for inspection. An ordinal in a follow-up
    // ranges only over the alternatives that were actually presented.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) presented: Vec<Binding>,
}

fn binding(description: &Value) -> Result<Option<Binding>> {
    let roles = &description["roles"];
    let Some(target) = roles["target"].as_str() else {
        return Ok(None);
    };
    let evidence = description["evidence"]
        .as_array()
        .ok_or("référence sans témoin")?;
    let predecessor = roles["predecessor"].as_str();
    if !std::iter::once(target)
        .chain(predecessor)
        .all(|s| evidence.iter().any(|e| e == s))
    {
        return Err("référence sans preuve dans le préfixe".into());
    }
    let key = roles["key"].as_str();
    if key.is_some_and(|s| {
        s.is_empty()
            || s.len() > 64
            || !s
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    }) {
        return Err("sous-référence invalide".into());
    }
    Ok(Some(Binding {
        target: target.into(),
        key: key.map(str::to_owned),
        predecessor: predecessor.map(str::to_owned),
    }))
}
pub(super) fn references(trace: &Value) -> Result<References> {
    let mut domain = vec![];
    if let Some(forms) = trace["refinement"]["forms"].as_array() {
        for form in forms {
            if form["roles"]["incompatible"].is_null() {
                if let Some(b) = binding(form)? {
                    if !domain.contains(&b) {
                        domain.push(b);
                    }
                }
            }
        }
    }
    let selected = binding(&trace["conclusion"])?;
    if selected
        .as_ref()
        .is_some_and(|b| !domain.is_empty() && !domain.contains(b))
    {
        return Err("liaison hors du domaine proposé".into());
    }
    let mut presented = vec![];
    if let Some(indices) = trace["refinement"]["presented"].as_array() {
        for n in indices {
            let idx = n.as_u64().ok_or("indice de question invalide")? as usize;
            if let Some(b) = binding(&trace["refinement"]["forms"][idx])? {
                if !domain.contains(&b) {
                    return Err("alternative hors du domaine".into());
                }
                if !presented.contains(&b) {
                    presented.push(b);
                }
            }
        }
    }
    Ok(References {
        presented,
        version: 1,
        fragment: None,
        domain,
        selected,
    })
}

/// A failed or truncated refinement has no authority to replace anything.
/// Earlier schemas are replayed through their original producers in
/// verify_episode. Neither the old selector nor the journal is rewritten.
pub(in crate::cognitive_native) fn resolve(text: &str, records: &[Record]) -> Option<Plan> {
    let now = Turn::new(text, "", "");
    let uncertain = uncorroborated(&now)
        && !now.question
        && !text.contains('?')
        && speech_admission::admit(text, false).is_none();
    if blocked(&now) && !uncertain || now.text.contains(['«', '»', '“', '”', '"']) {
        return None;
    }
    let memory = Memory::replay(records);
    let v = View {
        now,
        formal: social_exchange::formal(records),
        prior: episodes(records, 24, 96),
        memory: &memory,
    };
    let mut ideas = vec![];
    if uncertain {
        ideas.push(Idea::new("mention_uncertain", Mode::Abstain, None, 16));
    } else {
        tasks::events::extend(&v, &mut ideas);
        memory::preferences::participants::extend(&v, &mut ideas);
        entities::extend(&v, &mut ideas);
        extend(&v, &mut ideas);
    }
    if ideas.is_empty() {
        return None;
    }
    let n = ideas.len();
    links::expand(&v, &mut ideas);
    let (choice, trace) = choose::solve(&v, ideas)?;
    if trace["selection"]["selected"].as_u64()? as usize >= n {
        return None;
    }
    finish(&v, choice, trace, false)
}

pub(super) fn finish(v: &View<'_>, choice: Idea, trace: Value, composed: bool) -> Option<Plan> {
    let mut refs = references(&trace).ok()?;
    if composed {
        refs.version = 2;
        if let Some(lo) = choice.get("byte_start") {
            refs.fragment = Some([lo.parse().ok()?, choice.get("byte_end")?.parse().ok()?]);
        }
    }
    let mut answer = reply(v, &choice, trace)?;
    answer.act = match choice.mode {
        Mode::Read => "grounding_v6_recall",
        Mode::Ask => "grounding_v6_ask",
        Mode::Tell => "grounding_v6_listen",
        Mode::Revise => "grounding_v6_revise",
        Mode::Propose => "grounding_v6_propose",
        Mode::Abstain => "grounding_v6_reserve",
    };
    if composed {
        answer.act = match choice.mode {
            Mode::Read => "grounding_v7_recall",
            Mode::Ask => "grounding_v7_ask",
            Mode::Tell => "grounding_v7_listen",
            Mode::Revise => "grounding_v7_revise",
            Mode::Propose => "grounding_v7_propose",
            Mode::Abstain => "grounding_v7_reserve",
        };
    }
    answer.decision["selected"] = json!(answer.act);
    answer.proof["schema"] = if composed {
        json!("this-discourse/7")
    } else {
        json!("this-discourse/6")
    };
    answer.proof["references"] = json!(refs);
    Some(answer)
}

pub(super) fn uncorroborated(t: &Turn) -> bool {
    t.has(&[
        "parait il",
        "d apres",
        "apparemment",
        "a ce qu il parait",
        "il parait",
        "il semblerait",
        "semblerait que",
        "paraitrait",
        "on dirait que",
        "rumeur",
        "on m a raconte",
        "croit que",
        "devrait etre",
        "devraient etre",
        "a priori",
        "je suppose",
        "j imagine",
        "supposons",
        "il se peut",
        "je crois",
        "je pense",
        "j ai entendu",
        "m a dit",
        "m a raconte",
        "a raconte",
        "a affirme",
        "pretend",
        "disons que",
        "imagine que",
        "probable",
        "peut etre",
        "a dit que",
    ])
}

// Narrative subjects may temporarily be more relevant than the last
// fact in memory. An episode of attention, even with an explicit noun,
// never licenses writing a new observation about that noun.
fn mention(t: &Turn) -> Option<&str> {
    if t.question
        || t.text.contains(['«', '»', '“', '”', '"', '?'])
        || t.has(&[
            "si",
            "selon",
            "parait",
            "sans doute",
            "aurait",
            "peut etre",
            "probablement",
            "dit",
            "pense",
            "crois",
            "sais pas",
            "ignore",
            "non",
            "pas",
            "ne",
            "jamais",
            "ou",
            "avec",
            "entre",
            "et",
            "mais",
            "que",
            "exemple",
            "imagine",
            "suppose",
        ])
    {
        return None;
    }
    let captures=re(concat!(
        r"(?i)^(?:(?:tiens|oh|ah|au fait|sinon|justement|eh bien|attends?|ben)[, !]+)*",
        r"((?:le |la |mon |ma |notre |ce |cette |un |une |l['’])[\p{L}’-]+(?: [\p{L}’-]+){0,2}?) ",
        r"(?:vient de |vient d['’]|s['’]est |se met |recommence |a fini |est en train d|commence [àa] |vient d[e’']|",
        r"rentre\b|entre\b|arrive\b|revient\b|passe\b|dort\b|aboie\b|miaule\b|court\b|pleure\b|rit\b|sort\b|tombe\b|vient d'arriver)"
    )).captures(tidy(&t.text))?;
    let noun = captures.get(1)?.as_str();
    if normal(noun).split_whitespace().any(|w| {
        matches!(
            w,
            "bus"
                | "train"
                | "vol"
                | "cours"
                | "temps"
                | "rendez"
                | "concert"
                | "reunion"
                | "depart"
                | "retour"
                | "premier"
                | "deuxieme"
                | "dernier"
                | "jour"
                | "soir"
                | "matin"
                | "fois"
                | "autre"
                | "demain"
                | "moment"
        )
    }) {
        return None;
    }
    Some(noun)
}
fn mention_answer<'a>(v: &'a View<'_>) -> Option<(usize, &'a Turn)> {
    let (k, q) = v
        .prior
        .iter()
        .take(4)
        .enumerate()
        .find(|(_, t)| t.operation.starts_with("mention_"))?;
    if q.operation != "mention_ask"
        || v.now.question
        || v.now.text.contains('?')
        || v.now.n.split_whitespace().count() > 5
    {
        return None;
    }
    let cue = |n: &str| {
        n.split_whitespace()
            .filter(|w| {
                !matches!(
                    *w,
                    "le" | "la"
                        | "mon"
                        | "ma"
                        | "l"
                        | "un"
                        | "une"
                        | "ce"
                        | "cette"
                        | "de"
                        | "du"
                        | "c"
                        | "est"
                )
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    let answer = cue(&v.now.n);
    let ord = pending::ordinal(&answer);
    let pos = q
        .domain
        .iter()
        .position(|b| {
            v.prior
                .iter()
                .any(|t| t.id == b.target && mention(t).is_some_and(|s| cue(&normal(s)) == answer))
        })
        .or(ord)?;
    let idx = if pos == usize::MAX {
        q.domain.len().checked_sub(1)?
    } else {
        pos
    };
    let b = q.domain.get(idx)?;
    Some((k, v.prior.iter().find(|t| t.id == b.target)?))
}
pub(super) fn extend(v: &View<'_>, ideas: &mut Vec<Idea>) {
    let t = &v.now;
    if let Some(noun) = mention(t).filter(|_| {
        !v.prior.is_empty() && !t.has(&["bientot", "au revoir", "bonne soiree", "plus tard"])
    }) {
        ideas.push(Idea::new("mention_open", Mode::Tell, None, 10).slot("entity", noun));
    } else if let Some((q, choice)) = mention_answer(v) {
        ideas.push(
            Idea::new("mention_link", Mode::Tell, None, 15)
                .via(q)
                .slot("variable", "mention")
                .slot("choice", &choice.id),
        );
    } else if !t.question
        && !t.text.contains('?')
        && t.n.split_whitespace().count() <= 15
        && re(r"^(il|elle) (?:est|a|vient|va|fait|reste|veut|se|s|n) ").is_match(&t.n)
        && !t.has(&[
            "il y a",
            "il fait",
            "il est temps",
            "il reste a",
            "il est possible",
            "il est tard",
            "il est tot",
        ])
        && v.prior
            .iter()
            .take(3)
            .any(|p| p.operation.starts_with("mention_") && p.operation != "mention_uncertain")
    {
        let (_, verb) = tidy(&t.text)
            .split_once(char::is_whitespace)
            .unwrap_or_default();
        if !verb.is_empty() {
            ideas.push(
                Idea::new("mention_link", Mode::Tell, None, 12)
                    .slot("variable", "mention")
                    .slot("predicate", verb),
            );
        }
    }
}
pub(super) fn bind(v: &View<'_>, idea: &Idea) -> Vec<Idea> {
    let mut seen = BTreeSet::new();
    let mut out = vec![];
    let focus = v
        .prior
        .iter()
        .take(3)
        .enumerate()
        .find(|(_, t)| t.operation.starts_with("mention_"))
        .filter(|(_, t)| t.operation == "mention_link");
    for (k, t) in v.prior.iter().take(6).enumerate() {
        if t.operation != "mention_open" {
            continue;
        }
        let Some(noun) = mention(t) else { continue };
        let label = normal(noun);
        if !seen.insert(label.clone()) {
            continue;
        }
        let pronoun = v.now.n.split_whitespace().next();
        let other = match label.split_whitespace().next() {
            Some("le" | "mon" | "ce" | "un") => pronoun == Some("elle"),
            Some("la" | "ma" | "cette" | "une") => pronoun == Some("il"),
            _ => false,
        };
        let mut row = idea
            .clone()
            .via(k)
            .slot("target", &t.id)
            .slot("entity", noun);
        row.origin = Some(k);
        if let Some(choice) = idea.get("choice") {
            if t.id != choice {
                row = row.slot("incompatible", "explicit_selection")
            }
        } else if other {
            row = row.slot("incompatible", "grammatical_agreement");
        } else if let Some((j, p)) = focus.filter(|(_, p)| p.target.as_ref() == Some(&t.id)) {
            row = row
                .via(j)
                .signal("confirmed_focus", 3)
                .slot("predecessor", &p.id);
        }
        out.push(row);
    }
    out.reverse();
    out
}
pub(super) fn clarify(best: &[&Idea]) -> Option<Idea> {
    let labels = best
        .iter()
        .map(|i| i.get("entity").map(hypotheses::frames::shift))
        .collect::<Option<Vec<_>>>()?;
    let mut q =
        Idea::new("mention_ask", Mode::Ask, None, 1).slot("alternatives", join(&labels, "ou"));
    for row in best {
        for &k in &row.support {
            q = q.via(k)
        }
    }
    Some(q)
}
pub(super) fn render(i: &Idea) -> Option<String> {
    let who = |s: &str| hypotheses::frames::shift(s);
    Some(match i.kind {
        "mention_uncertain" => "Je garde ça comme une possibilité à confirmer.".into(),
        "mention_open" => format!("Qu’est-ce qui se passe avec {} ?", who(i.get("entity")?)),
        "mention_link" => {
            let topic = who(i.get("entity")?);
            if let Some(verb) = i.get("predicate").filter(|s| {
                !normal(s).split_whitespace().any(|w| {
                    matches!(
                        w,
                        "me" | "m"
                            | "je"
                            | "j"
                            | "nous"
                            | "tu"
                            | "te"
                            | "toi"
                            | "vous"
                            | "ta"
                            | "ton"
                    )
                })
            }) {
                format!("Ah, {topic} {}.", who(verb))
            } else {
                format!("D’accord, tu parles de {topic}.")
            }
        }
        "mention_ask" => format!("Tu parles de {} ?", i.get("alternatives")?),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rehash_does_not_authorize_another_event() -> Result<()> {
        let mut s = json!({"records":[]});
        for text in [
            "Départ mardi.",
            "Retour jeudi.",
            "Finalement, je pars lundi.",
        ] {
            s = turn(&json!({"op":"turn","records":s["records"],"text":text}))?;
        }
        let mut records: Vec<Record> = serde_json::from_value(s["records"].clone()).unwrap();
        let other = records[1].digest.clone();
        let last = records.last_mut().unwrap();
        let Event::Episode {
            reading: Some(meta),
            ..
        } = &mut last.body
        else {
            panic!()
        };
        let refs = meta.references.as_mut().unwrap();
        let b = refs.selected.as_mut().unwrap();
        assert_ne!(b.target, other);
        b.target.clone_from(&other);
        b.predecessor = Some(other);
        refs.domain = vec![b.clone()];
        *last = record(last.seq, last.previous.clone(), last.body.clone())?;
        assert!(verify(&records).is_err());
        Ok(())
    }
}

#[cfg(test)]
mod fragment_integrity {
    use super::*;
    #[test]
    fn rehashed_fragment_cannot_move_the_patch_to_an_aside() -> Result<()> {
        let mut r = json!({"records":[]});
        for text in [
            "Départ lundi à 8 h et retour samedi à 17 h.",
            "Je suis arrivée à 19 h. Le départ est reporté à 10 h.",
        ] {
            r = turn(&json!({"op":"turn","records":r["records"],"text":text}))?;
        }
        assert_eq!(r["act"], "grounding_v7_revise");
        let records: Vec<Record> = serde_json::from_value(r["records"].clone()).unwrap();
        for range in [[0, "Je suis arrivée à 19 h".len()], [0, usize::MAX], [9, 1]] {
            let mut changed = records.clone();
            let last = changed.last_mut().unwrap();
            let Event::Episode {
                reading: Some(meta),
                ..
            } = &mut last.body
            else {
                panic!()
            };
            meta.references.as_mut().unwrap().fragment = Some(range);
            *last = record(last.seq, last.previous.clone(), last.body.clone())?;
            assert!(verify(&changed).is_err());
        }
        Ok(())
    }
}
