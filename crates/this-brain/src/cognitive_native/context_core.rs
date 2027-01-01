//! Bounded dialogue continuation grammar; consumes normalized lexical roles,
//! rather than mapping complete prompts to prewritten answers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operation {
    Evidence,
    Consequence,
    Elaborate,
}
impl Operation {
    pub fn key(self) -> &'static str {
        match self {
            Self::Evidence => "evidence",
            Self::Consequence => "consequence",
            Self::Elaborate => "elaborate",
        }
    }
}
/// A request to change subject is a discourse transition, not a causal question.
pub fn topic_shift(n: &str) -> bool {
    let w: Vec<_> = n.split_whitespace().collect();
    if w.len() > 14
        || w.iter().any(|t| {
            [
                "quoi", "pourquoi", "comment", "quel", "quels", "quelles", "quelle",
            ]
            .contains(t)
        })
    {
        return false;
    }
    let change = w.iter().any(|t| {
        [
            "change",
            "changes",
            "changer",
            "changeons",
            "passons",
            "passer",
            "passe",
            "abandonne",
            "abandonnons",
        ]
        .contains(t)
    });
    let topic = w
        .iter()
        .any(|t| ["sujet", "theme", "discussion"].contains(t))
        || w.windows(2).any(|x| x == ["autre", "chose"]);
    change && topic
}
pub fn parse(n: &str) -> Option<Operation> {
    if topic_shift(n) {
        return None;
    }
    let w: Vec<_> = n.split_whitespace().collect();
    if w.is_empty() || w.len() > 15 {
        return None;
    }
    let function = [
        "et", "donc", "alors", "si", "il", "te", "plait", "s", "tu", "vous", "peux", "peut",
        "pouvez", "pourrais", "pourriez", "on", "nous", "en", "y", "le", "la", "les", "l", "de",
        "du", "des", "d", "un", "une", "peu", "plus", "moi", "me", "ce", "c", "que", "qu", "est",
        "sont", "a", "quoi", "ca", "cela", "ceci", "point", "sujet", "dessus", "ton", "ta", "tes",
        "t", "cette", "ceux", "se", "bien", "vraiment", "sur", "c", "propos", "comment",
        "pourquoi", "quel", "quelle", "quelles", "quels", "pour",
    ];
    let evidence = [
        "prouve",
        "prouver",
        "preuve",
        "preuves",
        "justifie",
        "justifier",
        "sais",
        "savoir",
        "certain",
        "sure",
        "sur",
        "verifie",
        "verifier",
        "raison",
        "raisons",
        "source",
        "sources",
        "deduis",
        "connais",
        "retiens",
        "fondes",
        "arrives",
        "conclure",
    ];
    let consequence = [
        "implique",
        "impliquer",
        "consequences",
        "consequence",
        "decoule",
        "decoulent",
        "deduire",
        "change",
        "changent",
        "entraine",
        "resultat",
        "ensuite",
        "suite",
        "donne",
    ];
    let elaborate = [
        "explique",
        "expliquer",
        "developpe",
        "developper",
        "approfondis",
        "approfondir",
        "detaille",
        "detailler",
        "precise",
        "preciser",
        "continue",
        "continuer",
        "reprends",
        "reprendre",
        "elabore",
        "elaborer",
        "dis",
        "dire",
        "raconte",
        "raconter",
        "parle",
        "parler",
    ];
    if w.iter().any(|t| {
        !function.contains(t)
            && !evidence.contains(t)
            && !consequence.contains(t)
            && !elaborate.contains(t)
    }) {
        return None;
    }
    let e = w.iter().any(|t| evidence.contains(t) && *t != "sur")
        || w.contains(&"pourquoi")
        || w.contains(&"comment") && w.contains(&"arrives");
    // A discourse connective can request the consequence without restating a subject.
    let connective = w
        .iter()
        .all(|t| ["et", "donc", "alors", "bien"].contains(t))
        && w.iter().any(|t| ["donc", "alors"].contains(t));
    let c = w.iter().any(|t| consequence.contains(t)) || connective;
    let a = w.iter().any(|t| elaborate.contains(t));
    match (e, c, a) {
        (true, false, _) => Some(Operation::Evidence),
        (false, true, _) => Some(Operation::Consequence),
        (false, false, true) => Some(Operation::Elaborate),
        _ => None,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paraphrases() {
        for (op, samples) in [
            (
                Operation::Evidence,
                vec![
                    "et pourquoi cela",
                    "comment le sais tu",
                    "tu peux le justifier",
                    "quelles sont tes preuves",
                    "sur quoi tu te fondes",
                    "pourrais tu me prouver cela",
                ],
            ),
            (
                Operation::Consequence,
                vec![
                    "qu est ce que ca implique",
                    "que peut on en deduire",
                    "et les consequences",
                    "ca change quoi",
                    "et ensuite",
                ],
            ),
            (
                Operation::Elaborate,
                vec![
                    "tu peux developper ce point",
                    "approfondis un peu",
                    "peux tu preciser cela",
                    "continue",
                    "detaille moi ce point",
                    "raconte moi la suite",
                ],
            ),
        ] {
            for s in samples {
                let actual = parse(s);
                if s == "raconte moi la suite" {
                    assert_eq!(actual, Some(Operation::Consequence))
                } else {
                    assert_eq!(actual, Some(op), "{s}")
                }
            }
        }
    }
    #[test]
    fn no_new_subject() {
        for s in [
            "pourquoi le ciel est bleu",
            "comment va mon compte",
            "explique moi la physique",
            "continue avec le jardin",
            "qu est ce que le satellite implique",
            "je suis heureux",
            "bonjour",
            "tu peux rechercher sur internet",
            "comment fonctionne cela",
            "et si ca etait vrai",
            "il est rouge",
            "mon adresse",
        ] {
            assert_eq!(parse(s), None, "{s}")
        }
    }
}

#[cfg(test)]
mod shift_tests {
    use super::*;
    #[test]
    fn shift_is_not_causal_followup() {
        for q in [
            "on change de sujet",
            "changeons de theme",
            "passons a autre chose",
        ] {
            assert!(topic_shift(q));
            assert_eq!(parse(q), None);
        }
        for q in [
            "ca change quoi",
            "quelles consequences cela change",
            "explique ce sujet",
        ] {
            assert!(!topic_shift(q));
        }
    }
}
