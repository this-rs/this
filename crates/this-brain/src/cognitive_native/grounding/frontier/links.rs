//! Referential cues are weak evidence. They may retrieve the user's own
//! utterance, never license an assertion about the external world.
use super::*;

pub(super) fn terms(n: &str) -> BTreeSet<String> {
    n.split_whitespace()
        .filter(|x| {
            x.len() > 2
                && !matches!(
                    *x,
                    "les"
                        | "des"
                        | "une"
                        | "aux"
                        | "ces"
                        | "que"
                        | "qui"
                        | "quoi"
                        | "quand"
                        | "quel"
                        | "quels"
                        | "quelle"
                        | "quelles"
                        | "comment"
                        | "pourquoi"
                        | "combien"
                        | "par"
                        | "sur"
                        | "sous"
                        | "chez"
                        | "avant"
                        | "apres"
                        | "plus"
                        | "moins"
                        | "rien"
                        | "tout"
                        | "tous"
                        | "pour"
                        | "avec"
                        | "dans"
                        | "sans"
                        | "mes"
                        | "tes"
                        | "son"
                        | "mon"
                        | "ton"
                        | "leur"
                        | "elle"
                        | "elles"
                        | "ils"
                        | "lui"
                        | "moi"
                        | "toi"
                        | "vous"
                        | "nous"
                        | "notre"
                        | "votre"
                        | "ses"
                        | "cette"
                        | "celui"
                        | "celle"
                        | "cela"
                        | "est"
                        | "suis"
                        | "etait"
                        | "ete"
                        | "etre"
                        | "ai"
                        | "vais"
                        | "fais"
                        | "faut"
                        | "avoir"
                        | "avait"
                        | "avais"
                        | "peux"
                        | "veux"
                        | "bien"
                        | "pas"
                        | "encore"
                        | "fait"
                        | "dire"
                        | "dit"
                        | "parle"
                        | "rappelle"
                        | "souviens"
                        | "rappelles"
                        | "redis"
                        | "deja"
                        | "vraiment"
                        | "aussi"
                        | "merci"
                        | "juste"
                        | "mais"
                        | "puis"
                        | "alors"
                        | "plutot"
                        | "finalement"
                        | "donc"
                )
        })
        .map(|w| {
            if w.len() > 4 {
                w.trim_end_matches('s')
            } else {
                w
            }
        })
        .map(str::to_owned)
        .collect()
}
pub(super) fn overlap(a: &Turn, b: &Turn) -> usize {
    a.terms.intersection(&b.terms).count()
}

pub(super) fn episode(t: &Turn) -> bool {
    !t.question
        && !t.has(&[
            "si",
            "imagine",
            "suppose",
            "aurait",
            "peut etre",
            "selon",
            "parait",
            "pourrait",
            "semble",
            "dirait",
            "serait",
            "penses",
            "crois",
            "sais",
            "dis moi",
            "oublie",
            "rappelle moi",
        ])
        && t.text.len() <= 270
        && !t.terms.is_empty()
        && !t.act.starts_with("scope_")
}

// A speaker may give a reason. Sequencing two events, even events that
// often go together, supplies no such edge. Keep both pieces in the
// quotation, since negating a reason can change its entire meaning.
fn causal(t: &Turn) -> Option<(&str, &str)> {
    if !episode(t)
        || t.has(&[
            "pas parce que",
            "pas a cause de",
            "pas que",
            "peut etre",
            "suppose",
            "si",
            "il parait",
            "aurait",
            "on dit",
            "il dit",
            "elle dit",
            "il a dit",
            "elle a dit",
        ])
    {
        return None;
    }
    let s = tidy(&t.text);
    let pivot=re(r"(?i)\s+(?:parce qu[e’']|car |puisqu[e’']|à cause (?:de |du |des |d['’])|en raison (?:de |du |des ))").find(s)?;
    let (a, b) = s.split_at(pivot.start());
    let cause = s[pivot.end()..].trim();
    (!a.trim().is_empty() && !cause.is_empty() && !cause.contains(['?', '!', '.']))
        .then_some((a.trim(), b.trim()))
}
pub(super) fn why(t: &Turn) -> bool {
    t.question
        && t.has(&["pourquoi", "quelle raison", "motif"])
        && t.has(&[
            "j ai",
            "je",
            "j avais",
            "nous",
            "on a",
            "qu on",
            "me rappelle",
            "mon",
            "ma",
            "mes",
            "deja",
        ])
        && !t.has(&[
            "tu", "vous", "sais", "preuve", "prouve", "calcule", "resultat", "combien",
        ])
}

pub(super) fn expand(v: &View<'_>, ideas: &mut Vec<Idea>) {
    let t = &v.now;
    let reference = t.has(&[
        "lui", "elle", "ce", "ca", "celle", "celui", "deja", "aussi", "pareil", "suite", "autre",
        "les deux", "le meme",
    ]) || t.n.starts_with("et ");
    let recall = t.has(&[
        "redis",
        "rappelle",
        "souviens",
        "retenu",
        "disais",
        "dit",
        "parlais",
        "parle de",
        "dis moi",
        "a nouveau",
        "reprenons",
        "reviens",
        "revenir",
    ]);
    let edit = t.has(&[
        "rectifie",
        "plutot",
        "corrige",
        "finalement",
        "changer",
        "change",
        "remplace",
        "oups",
        "maintenant",
        "non",
        "en fait",
        "sauf",
        "modifie",
        "erreur",
        "contraire",
        "inverse",
    ]);
    let shared = v
        .prior
        .iter()
        .filter(|p| episode(p))
        .any(|p| overlap(t, p) > 0);
    if why(t) && v.prior.iter().any(|p| episode(p) && overlap(p, t) > 0) {
        ideas.push(Idea::new("recover_cause", Mode::Read, None, 14).slot("variable", "source"));
        ideas.push(Idea::new("missing_cause", Mode::Abstain, None, 12));
    }
    if t.question || recall || edit || reference || shared {
        let w = if recall {
            8
        } else if shared {
            6
        } else if reference {
            4
        } else {
            2
        };
        ideas.push(
            Idea::new("recover_span", Mode::Read, None, w)
                .slot("variable", "source")
                .signal("shared_content", i64::from(shared) * 2),
        );
    }
    if edit {
        ideas.push(
            Idea::new("edit_span", Mode::Revise, None, 6)
                .slot("variable", "source")
                .signal("shared_content", i64::from(shared)),
        );
    }
    if reference
        && (recall
            || t.has(&[
                "lui", "elle", "ce", "ca", "celle", "celui", "les deux", "le meme",
            ]))
        && !t.has(&[
            "fonctionne",
            "fonctionnent",
            "expliquer",
            "expliquerais",
            "qu est ce que",
            "pourquoi",
        ])
    {
        ideas.push(Idea::new("missing_role", Mode::Ask, None, 3));
    }
    if !t.question && !t.terms.is_empty() {
        ideas.push(Idea::new("introduce", Mode::Tell, None, 3).slot("utterance", &t.text));
    }
}

/// Expand a coarse reading with the compatible witnesses only after
/// selection. A citation requires lexical support or an explicit anaphor.
pub(super) fn bind(v: &View<'_>, idea: &Idea) -> Vec<Idea> {
    match idea.get("variable") {
        Some("event") => return tasks::events::bind(v, idea),
        Some("participant") => return memory::preferences::participants::bind(v, idea),
        Some("entity") => return entities::bind(v, idea),
        Some("mention") => return reference::bind(v, idea),
        Some("personal_name" | "personal_topic" | "personal_description") => {
            return dialogue::bind(v, idea);
        }
        Some(x) if x.starts_with("choice_") => return memory::preferences::bind(v, idea),
        Some("referent" | "actor_reference") => return pending::bind(v, idea),
        _ => {}
    }
    if idea.get("variable") == Some("activity") {
        return activities::bind(v, idea);
    }
    if idea.get("variable") != Some("source") {
        return memory::bind(v, idea);
    }
    let mut rows = vec![];
    let now = &v.now;
    let recall = now.has(&[
        "rappelle", "retenu", "redis", "souviens", "disais", "parlais", "dit", "revenir",
    ]);
    let edit = idea.mode == Mode::Revise;
    for (idx, p) in v.prior.iter().enumerate() {
        if !episode(p) || p.act == "grounding_v4_recall" {
            continue;
        }
        if idea.kind == "recover_cause" {
            if let Some((effect, cause)) = causal(p) {
                let matching = terms(&normal(effect)).intersection(&now.terms).count();
                if matching > 0 {
                    let mut r = idea
                        .clone()
                        .via(idx)
                        .slot("topic", effect)
                        .slot("cause", cause)
                        .slot("source", &p.text)
                        .signal("coherence", matching as i64);
                    r.origin = Some(idx);
                    rows.push(r)
                }
            }
            continue;
        }
        let common = overlap(p, now);
        if common == 0 && (!recall && !edit || !rows.is_empty()) {
            continue;
        }
        if common == 0 && now.terms.len() > 2 && !edit {
            continue;
        }
        if p.has(&["merci", "bonjour", "salut", "bonsoir", "coucou"]) && p.terms.len() < 3 {
            continue;
        }
        let mut r = idea
            .clone()
            .via(idx)
            .slot("source", &p.text)
            .signal("coherence", 2 * common.min(5) as i64);
        r.origin = Some(idx);
        if common == 0 || edit && idx == 0 {
            r = r.signal("proximity", 1)
        }
        if !rows
            .iter()
            .any(|e: &Idea| e.get("source") == r.get("source"))
        {
            rows.push(r)
        }
    }
    rows
}

/// Minimax discrimination over distinguishable values. For each missing
/// role minimise the largest residual class, then the sum of squares and
/// display cost. Never ask about a role constant across all readings.
pub(super) fn discriminate(best: &[&Idea]) -> Option<Idea> {
    if best.len() < 2 {
        return None;
    }
    let mut options = vec![];
    for field in [
        "actor", "entity", "unit", "topic", "place", "object", "source", "target", "when",
    ] {
        // The missing answer is never a discriminating question. A
        // location request can only be resumed with a referent.
        if field != "entity"
            && best
                .iter()
                .all(|i| matches!(i.kind, "mem_place" | "mem_move" | "mem_identify"))
        {
            continue;
        }
        let mut classes = BTreeMap::<String, usize>::new();
        for r in best {
            if let Some(value) = r.get(field) {
                *classes.entry(value.to_string()).or_default() += 1
            }
        }
        if !(2..=4).contains(&classes.len()) || classes.values().sum::<usize>() != best.len() {
            continue;
        }
        let largest = classes.values().copied().max()?;
        let square = classes.values().map(|n| n * n).sum::<usize>();
        let ordered = best
            .iter()
            .all(|i| i.get("composed_event").is_some() || i.kind.starts_with("mem_choice_"));
        let names = if ordered {
            let mut shown = BTreeSet::new();
            best.iter()
                .filter_map(|i| i.get(field))
                .filter(|s| shown.insert(*s))
                .map(String::from)
                .collect::<Vec<_>>()
        } else {
            classes.into_keys().collect()
        };
        let labels = names
            .into_iter()
            .map(|s| {
                if field == "source" {
                    format!("« {} »", tidy(&s))
                } else {
                    hypotheses::frames::shift(tidy(&s))
                }
            })
            .collect::<Vec<_>>();
        let names = join(&labels, "ou");
        if names.len() > 370 {
            continue;
        }
        options.push(((largest, square, names.len()), field, names))
    }
    let (_, field, alternatives) = options.into_iter().min()?;
    let mut merged = Idea::new("resolve_role", Mode::Ask, None, 1)
        .slot("role", field)
        .slot("alternatives", alternatives);
    for f in best {
        for k in &f.support {
            merged = merged.via(*k)
        }
    }
    Some(merged)
}
pub(super) fn render(v: &View<'_>, i: &Idea) -> Option<String> {
    match i.kind{
        "resolve_role"=>Some(format!("Tu parles de {} ?",i.get("alternatives")?)),
        "recover_cause"=>Some(format!("Tu avais donné cette raison dans ton message « {} ».",tidy(i.get("source")?))),
        "missing_cause"=>Some("Je retrouve le sujet, mais je ne peux pas en déduire la raison. Qu’est-ce qui a motivé ton choix ?".into()),
        "recover_span"=>Some(format!("Tu m’avais dit « {} ».",tidy(i.get("source")?))),
        "edit_span"=>Some(format!("Qu’est-ce qu’il faut modifier dans « {} » ?",tidy(i.get("source")?))),
        "missing_role" if !v.prior.is_empty()=>{
            let hint=v.prior.iter().find(|p|episode(p)&&p.text.len()<135)?;
            Some(format!("Est-ce que tu fais référence à « {} » ?",tidy(&hint.text)))
        },
        _=>None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn causal_answers_require_an_explicit_link() {
        let m = Memory::default();
        for (utterance, expected) in [
            (
                "Je décale le voyage parce que le col est fermé.",
                "recover_cause",
            ),
            ("Je décale le voyage. Le col est fermé.", "missing_cause"),
            (
                "Je décale le voyage, pas parce que le col est fermé.",
                "missing_cause",
            ),
        ] {
            let v = View {
                formal: false,
                now: Turn::new("Pourquoi je décale le voyage ?", "", ""),
                prior: vec![Turn::new(utterance, "1", "grounding_v4_listen")],
                memory: &m,
            };
            let mut rows = vec![];
            expand(&v, &mut rows);
            let (r, p) = choose::solve(&v, rows).unwrap();
            assert_eq!(r.kind, expected);
            if expected == "missing_cause" {
                assert_eq!(p["selection"]["returned"], 1)
            }
        }
    }
}
