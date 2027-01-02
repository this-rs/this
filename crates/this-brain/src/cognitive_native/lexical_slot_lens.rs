//! Candidate lexical relation lens. The caller supplies authoritative normalized
//! tokens, annotated training data and a verified entity scope. No utterance or
//! reply templates are built in. Class membership is a hypothesis, never proof.
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Role {
    Question,
    Object,
}

#[derive(Clone, Debug)]
pub struct Annotation {
    pub evidence: String,
    pub role: Role,
    pub tokens: Vec<String>,
    pub relation: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Budget {
    pub annotations: usize,
    pub tokens_per_item: usize,
    pub candidate_props: usize,
    pub feature_width: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refusal {
    Resource,
    InvalidAnnotation,
    UnknownRelation,
    AmbiguousRelation,
    NonQuestion,
    ScopeMismatch,
    NoCandidate,
    DuplicateOrConflictingCandidate,
    UnverifiedCandidate,
    AmbiguousValue,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Classification {
    pub relation: String,
    pub evidence: BTreeSet<String>,
}

#[derive(Clone, Debug)]
pub struct Model {
    features: BTreeMap<(Role, Vec<String>), BTreeMap<String, BTreeSet<String>>>,
    budget: Budget,
}

impl Model {
    /// Caller validates provenance before handing in annotations. Training examples
    /// are unique immutable evidence IDs; conflicting lexical roles survive and
    /// cause a refusal, rather than a silent arbitrary preference.
    pub fn fit(examples: &[Annotation], budget: Budget) -> Result<Self, Refusal> {
        if budget.feature_width == 0
            || budget.tokens_per_item == 0
            || budget.candidate_props == 0
            || examples.len() > budget.annotations
        {
            return Err(Refusal::Resource);
        }
        let mut features: BTreeMap<_, BTreeMap<_, BTreeSet<_>>> = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for a in examples {
            if a.evidence.is_empty()
                || a.relation.is_empty()
                || a.tokens.is_empty()
                || a.tokens.iter().any(|t| t.is_empty())
                || !seen.insert(a.evidence.clone())
            {
                return Err(Refusal::InvalidAnnotation);
            }
            if a.tokens.len() > budget.feature_width || a.tokens.len() > budget.tokens_per_item {
                return Err(Refusal::Resource);
            }
            features
                .entry((a.role, a.tokens.clone()))
                .or_default()
                .entry(a.relation.clone())
                .or_default()
                .insert(a.evidence.clone());
        }
        Ok(Self { features, budget })
    }

    /// The caller's language/act lens must verify question modality, including
    /// negation/quotation scope. A relation word in a statement is not permission
    /// to answer or act. This model does not infer a subject or modify memory.
    pub fn question(
        &self,
        verified_question: bool,
        tokens: &[String],
    ) -> Result<Classification, Refusal> {
        if !verified_question {
            return Err(Refusal::NonQuestion);
        }
        self.classify(Role::Question, tokens)
    }
    pub fn object(&self, tokens: &[String]) -> Result<Classification, Refusal> {
        self.classify(Role::Object, tokens)
    }

    fn classify(&self, role: Role, tokens: &[String]) -> Result<Classification, Refusal> {
        if tokens.len() > self.budget.tokens_per_item {
            return Err(Refusal::Resource);
        }
        let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for i in 0..tokens.len() {
            for j in i + 1
                ..=tokens
                    .len()
                    .min(i.saturating_add(self.budget.feature_width))
            {
                if let Some(matches) = self.features.get(&(role, tokens[i..j].to_vec())) {
                    for (id, refs) in matches {
                        found
                            .entry(id.clone())
                            .or_default()
                            .extend(refs.iter().cloned());
                    }
                }
            }
        }
        match found.len() {
            0 => Err(Refusal::UnknownRelation),
            1 => {
                let (relation, evidence) = found.into_iter().next().expect("single relation");
                Ok(Classification { relation, evidence })
            }
            _ => Err(Refusal::AmbiguousRelation),
        }
    }

    /// Candidate input is the authoritative set of current propositions within
    /// the authenticated entity scope. Every lexical match is proved by the
    /// supplied native verifier. Open/inconsistent/unverified alternatives are
    /// not silently dropped to manufacture a unique value.
    pub fn resolve_unique<'a>(
        &self,
        query: &Classification,
        entity: &str,
        props: &'a [Candidate],
        mut verify: impl FnMut(&Candidate) -> Verdict,
    ) -> Result<(&'a Candidate, BTreeSet<String>), Refusal> {
        if props.len() > self.budget.candidate_props {
            return Err(Refusal::Resource);
        }
        let mut ids = BTreeSet::new();
        let mut answers = Vec::new();
        for p in props {
            if p.entity != entity {
                return Err(Refusal::ScopeMismatch);
            }
            if !ids.insert(&p.proposition) {
                return Err(Refusal::DuplicateOrConflictingCandidate);
            }
            match self.object(&p.object_tokens) {
                Ok(cl) if cl.relation == query.relation => match verify(p) {
                    Verdict::Follows => {
                        let mut evidence = query.evidence.clone();
                        evidence.extend(cl.evidence);
                        answers.push((p, evidence));
                    }
                    Verdict::RuledOut => {}
                    Verdict::Open | Verdict::Conflict | Verdict::Unverified => {
                        return Err(Refusal::UnverifiedCandidate);
                    }
                },
                Ok(_) | Err(Refusal::UnknownRelation) => {}
                Err(e) => return Err(e),
            }
        }
        match answers.len() {
            0 => Err(Refusal::NoCandidate),
            1 => Ok(answers.pop().expect("single answer")),
            _ => Err(Refusal::AmbiguousValue),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Candidate {
    pub entity: String,
    pub proposition: String,
    pub object_tokens: Vec<String>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Verdict {
    Follows,
    RuledOut,
    Open,
    Conflict,
    Unverified,
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tokens(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_string).collect()
    }
    fn budget() -> Budget {
        Budget {
            annotations: 32,
            tokens_per_item: 32,
            candidate_props: 16,
            feature_width: 3,
        }
    }
    fn ann(id: &str, role: Role, words: &str, relation: &str) -> Annotation {
        Annotation {
            evidence: id.into(),
            role,
            tokens: tokens(words),
            relation: relation.into(),
        }
    }
    fn model() -> Model {
        Model::fit(
            &[
                ann("e1", Role::Question, "teinte", "colour"),
                ann("e2", Role::Question, "poids", "mass"),
                ann("e3", Role::Object, "vert", "colour"),
                ann("e4", Role::Object, "bleu", "colour"),
                ann("e5", Role::Object, "lourd", "mass"),
            ],
            budget(),
        )
        .unwrap()
    }
    fn prop(entity: &str, id: &str, text: &str) -> Candidate {
        Candidate {
            entity: entity.into(),
            proposition: id.into(),
            object_tokens: tokens(text),
        }
    }
    #[test]
    fn lexical_relation_generalizes_to_new_shell_without_response_template() {
        let q = model()
            .question(true, &tokens("quelle est la teinte de x"))
            .unwrap();
        assert_eq!(q.relation, "colour");
        assert_eq!(q.evidence, BTreeSet::from(["e1".to_string()]));
        assert_eq!(
            model().question(false, &tokens("la teinte change")),
            Err(Refusal::NonQuestion)
        );
        assert_eq!(
            model().question(true, &tokens("teinte et poids")),
            Err(Refusal::AmbiguousRelation)
        );
        assert_eq!(
            model().question(true, &tokens("texture")),
            Err(Refusal::UnknownRelation)
        );
    }
    #[test]
    fn unique_answer_requires_authoritative_verdict() {
        let m = model();
        let q = m.question(true, &tokens("quelle teinte")).unwrap();
        let p = [
            prop("x", "p1", "vert"),
            prop("x", "p2", "bleu"),
            prop("x", "p3", "lourd"),
        ];
        assert_eq!(
            m.resolve_unique(&q, "x", &p, |c| if c.proposition == "p1" {
                Verdict::Follows
            } else {
                Verdict::RuledOut
            })
            .unwrap()
            .0
            .proposition,
            "p1"
        );
        assert_eq!(
            m.resolve_unique(&q, "x", &p, |_| Verdict::Follows),
            Err(Refusal::AmbiguousValue)
        );
        for v in [Verdict::Open, Verdict::Conflict, Verdict::Unverified] {
            assert_eq!(
                m.resolve_unique(&q, "x", &p, |_| v),
                Err(Refusal::UnverifiedCandidate)
            );
        }
        assert_eq!(
            m.resolve_unique(&q, "x", &p, |_| Verdict::RuledOut),
            Err(Refusal::NoCandidate)
        );
        assert_eq!(
            m.resolve_unique(&q, "other", &p, |_| Verdict::Follows),
            Err(Refusal::ScopeMismatch)
        );
    }
    #[test]
    fn correction_conflicting_lexical_labels_refuses_without_erasing_receipts() {
        let a = [
            ann("old", Role::Question, "grain", "texture"),
            ann("new", Role::Question, "grain", "mass"),
        ];
        let m = Model::fit(&a, budget()).unwrap();
        assert_eq!(
            m.question(true, &tokens("grain")),
            Err(Refusal::AmbiguousRelation)
        );
        assert_eq!(
            Model::fit(&[a[0].clone(), a[0].clone()], budget()).unwrap_err(),
            Refusal::InvalidAnnotation
        );
        assert!(matches!(
            Model::fit(
                &a,
                Budget {
                    annotations: 1,
                    ..budget()
                }
            ),
            Err(Refusal::Resource)
        ));
    }
}
