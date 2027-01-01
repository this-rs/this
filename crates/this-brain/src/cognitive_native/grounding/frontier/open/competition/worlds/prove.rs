//! Skeptical inference over complete bindings. Effects are observable
//! answers or entire edits. Different bindings can entail the same answer.
use super::*;
use this_inert_generator::resolve::{Level, Limits, Query, Rule, Status, Theory, Verdict};
pub(super) const MAX: usize = 8;
pub(super) struct Branch {
    pub key: String,
    pub effect: String,
    pub conditions: Vec<(&'static str, bool)>,
}
impl Branch {
    pub fn new(key: impl ToString, effect: impl ToString) -> Self {
        Self {
            key: key.to_string(),
            effect: effect.to_string(),
            conditions: vec![],
        }
    }
    pub fn needs(mut self, fact: &'static str, value: bool) -> Self {
        self.conditions.push((fact, value));
        self
    }
}
pub(super) struct Verdicts {
    pub certain: Option<String>,
    pub possible: Vec<usize>,
    pub trace: Value,
}
impl Verdicts {
    pub fn unresolved() -> Self {
        Self {
            certain: None,
            possible: vec![],
            trace: json!({"state":"incomplete"}),
        }
    }
}
pub(super) fn prove(paths: &[Branch]) -> Verdicts {
    if paths.is_empty() || paths.len() > MAX {
        return Verdicts::unresolved();
    }
    check(paths, Limits::QUICK).unwrap_or_else(|_| Verdicts::unresolved())
}
fn check(paths: &[Branch], budget: Limits) -> std::result::Result<Verdicts, String> {
    let mut t = Theory::new();
    let mut bindings = vec![];
    let mut claims = BTreeMap::new();
    let mut graph = vec![];
    for (i, p) in paths.iter().enumerate() {
        let b = t.claim(&format!("binding_{i}"))?;
        bindings.push(b);
        for (j, &(_, holds)) in p.conditions.iter().enumerate() {
            let l = t.claim(&format!("condition_{i}_{j}"))?;
            t.known(if holds { l } else { !l })?;
            t.implies(b, l)?;
        }
        let n = claims.len();
        if !claims.contains_key(&p.effect) {
            claims.insert(p.effect.clone(), t.claim(&format!("effect_{n}"))?);
        }
        t.implies(b, claims[&p.effect])?;
        graph.push(json!({"binding":p.key,"effect":p.effect,"requires":p.conditions}));
    }
    t.rule(Rule::exactly(1, bindings.iter().copied()))?;
    t.rule(Rule::exactly(1, claims.values().copied()))?;
    let query = Query {
        why: bindings.iter().chain(claims.values()).copied().collect(),
        consequences: false,
        repairs: 1,
    };
    let answer = t.resolve(&query, budget);
    let status = answer.status();
    let mut trace = json!({"status":format!("{status:?}"),"branches":graph,"conflicts":answer.conflicts(),"budget":"quick"});
    let fail = || Verdicts {
        trace: trace.clone(),
        ..Verdicts::unresolved()
    };
    if status != Status::Consistent
        || !answer.known_holds()
        || answer.reasons().len() != query.why.len()
    {
        return Ok(fail());
    }
    let mut possible = vec![];
    let mut certain = None;
    let mut evidence = vec![];
    for (idx, r) in answer.reasons().iter().enumerate() {
        if r.lit != query.why[idx]
            || r.verdict == Verdict::Unsettled
            || (r.verdict != Verdict::Open
                && (r.level != Some(Level::Certain) || r.proof.is_none()))
        {
            return Ok(fail());
        }
        if idx < paths.len() {
            if r.verdict != Verdict::RuledOut {
                possible.push(idx)
            }
        } else if r.verdict == Verdict::Follows {
            certain = claims.keys().nth(idx - paths.len()).cloned();
        }
        evidence.push(json!({"literal":t.name(r.lit),"verdict":format!("{:?}",r.verdict),"checker":r.proof.map(|p|format!("{p:?}")),"grounds":r.from.len()}));
    }
    trace["checks"] = json!(evidence);
    trace["certain"] = json!(certain);
    trace["possible"] = json!(possible);
    Ok(Verdicts {
        certain,
        possible,
        trace,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn universal_read_does_not_identify_a_reference() {
        for n in 2..=6 {
            for mask in 0..1 << n {
                let b: Vec<_> = (0..n).map(|i| Branch::new(i, (mask >> i) & 1)).collect();
                let result = prove(&b);
                assert_eq!(result.possible.len(), n);
                assert_eq!(result.certain.is_some(), mask == 0 || mask == (1 << n) - 1);
            }
        }
    }
    #[test]
    fn missing_precondition_or_truncated_domain_cannot_authorize_an_edit() {
        let a = || Branch::new("one", "change").needs("same_version", false);
        assert!(prove(&[a()]).certain.is_none());
        let alternatives: Vec<_> = (0..=MAX).map(|i| Branch::new(i, "shared")).collect();
        assert!(prove(&alternatives).certain.is_none());
        assert_eq!(
            prove(&[a(), Branch::new("two", "skip")]).certain.as_deref(),
            Some("skip")
        );
    }
}
