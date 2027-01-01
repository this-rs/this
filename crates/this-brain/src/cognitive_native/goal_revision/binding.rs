//! Resolve a reference before consulting the value of a constraint. In
//! particular, having a known budget must never win a project by default.
use super::*;
use crate::descent::{self, Below, Question, Scales};

#[derive(Clone, Copy)]
enum Part {
    Approach,
    Referent,
    Denomination(usize),
}
struct Search<'a> {
    roots: &'a [Value],
    eligible: Vec<usize>,
    need_unit: bool,
    route: Option<u32>,
    selected: Option<usize>,
    currency: Option<String>,
    rejected: Vec<&'static str>,
    proof: Value,
}

// 'follows' is stronger than one satisfying model. Ask the same question of
// each interpretation, so equally supported roots produce a clarification.
pub(super) fn forced(roots: &[Value], eligible: &[usize]) -> Option<(Vec<u32>, Value)> {
    if eligible.is_empty() {
        return Some((vec![], Value::Null));
    }
    let mut t = Theory::new();
    let mut literals = Vec::new();
    for &i in eligible {
        let d = roots.get(i)?["digest"].as_str()?;
        literals.push(t.claim(&format!("referent_{}", d.get(..24)?)).ok()?);
    }
    t.rule(resolve::Rule::exactly(1, literals.clone())).ok()?;
    let result = t.resolve(
        &Query {
            why: literals,
            ..Default::default()
        },
        resolve::Limits::DEFAULT,
    );
    if !result.matches_theory(&t) || !result.known_holds() {
        return None;
    }
    let proof = result.json(&t);
    let answers = proof["why"].as_array()?;
    if answers.len() != eligible.len() {
        return None;
    }
    let mut entailed = Vec::new();
    for &i in eligible {
        let d = roots[i]["digest"].as_str()?;
        let key = format!("referent_{}", d.get(..24)?);
        if answers
            .iter()
            .any(|a| a["literal"] == key && a["verdict"] == "follows")
        {
            entailed.push(i as u32);
        }
    }
    Some((entailed, proof))
}

impl Scales for Search<'_> {
    type Part = Part;
    fn question(&mut self, part: &Part) -> Question {
        match part {
            // Prefer a complete grounded interpretation, then a targeted
            // question, finally abstention if the target is out of scope.
            Part::Approach => Question {
                worth: vec![3, 2, 1],
                apart: vec![[0, 1], [0, 2], [1, 2]],
                one_of: vec![vec![0, 1, 2]],
                needs: if self.eligible.is_empty() {
                    vec![(1, vec![])]
                } else {
                    vec![]
                },
            },
            Part::Referent => {
                let (ranks, proof) = forced(self.roots, &self.eligible).unwrap_or_default();
                self.proof = proof;
                let mut worth = vec![0; self.roots.len()];
                if ranks.len() == 1 {
                    worth[ranks[0] as usize] = 1;
                }
                let allowed = if ranks.len() == 1 { ranks } else { vec![] };
                let needs = (0..worth.len() as u32)
                    .filter(|i| !allowed.contains(i))
                    .map(|i| (i, vec![]))
                    .collect();
                Question {
                    worth,
                    one_of: vec![allowed],
                    needs,
                    ..Default::default()
                }
            }
            Part::Denomination(i) => {
                let units = self.roots[*i]["constraints"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|c| c["specification"]["numeric"]["currency"].as_str())
                    .collect::<BTreeSet<_>>();
                let choices = if units.len() == 1 {
                    self.currency = units.first().map(|u| u.to_string());
                    vec![0]
                } else {
                    vec![]
                };
                Question {
                    worth: vec![1],
                    one_of: vec![choices],
                    ..Default::default()
                }
            }
        }
    }
    fn settle(&mut self, part: &Part, taken: &[u32]) -> Vec<Below<Part>> {
        let Some(&rank) = taken.first() else {
            return vec![];
        };
        let next = match part {
            Part::Approach => {
                self.route = Some(rank);
                (rank == 0).then_some(Part::Referent)
            }
            Part::Referent => {
                self.selected = Some(rank as usize);
                self.need_unit.then_some(Part::Denomination(rank as usize))
            }
            Part::Denomination(_) => None,
        };
        next.into_iter()
            .map(|part| Below {
                part,
                left: 1,
                because: vec![rank],
            })
            .collect()
    }
    fn unsettle(&mut self, part: &Part, _: &[u32]) {
        match part {
            Part::Approach => {
                self.route = None;
                if self.rejected.is_empty() {
                    self.rejected.push("referent")
                }
            }
            Part::Referent => {
                self.selected = None;
                self.rejected.push("currency")
            }
            Part::Denomination(_) => self.currency = None,
        }
    }
}

pub(super) struct Binding {
    pub index: Option<usize>,
    pub missing: Option<&'static str>,
    pub unit: Option<String>,
    pub receipt: Value,
}
pub(super) fn solve(roots: &[Value], name: Option<&str>, need_unit: bool) -> Option<Binding> {
    if roots.is_empty() || roots.len() > 16 {
        return None;
    }
    let mut eligible = (0..roots.len()).collect::<Vec<_>>();
    if let Some(name) = name {
        let k = goal_reasoning::strip_articles(name);
        let chosen = goal_reasoning::pick(Some(name), roots);
        eligible.retain(|&i| {
            chosen.is_some_and(|x| std::ptr::eq(x, &roots[i]))
                || roots[i]["topic"]
                    .as_str()
                    .is_some_and(|t| goal_reasoning::strip_articles(t) == k)
        });
    }
    let mut search = Search {
        roots,
        eligible,
        need_unit,
        route: None,
        selected: None,
        currency: None,
        rejected: vec![],
        proof: Value::Null,
    };
    let out = descent::descend(
        &mut search,
        vec![Below {
            part: Part::Approach,
            left: 1,
            because: vec![],
        }],
        descent::Limits {
            steps: 400_000,
            parts: 64,
            ..Default::default()
        },
    )
    .ok()?;
    if out
        .scales
        .iter()
        .any(|s| s.parts != s.proved || s.cut != 0 || s.let_be != 0)
    {
        return None;
    }
    let missing = match search.route? {
        0 => None,
        1 => Some(*search.rejected.first()?),
        _ => Some("unknown_target"),
    };
    let receipt = json!({"schema":"dialogue-binding/1","reference":name,
        "alternatives":roots.iter().enumerate().map(|(i,r)|json!({"root":r["digest"],"version":r["version"],"eligible":search.eligible.contains(&i)})).collect::<Vec<_>>(),
        "forced":search.proof,"missing":missing,"inherited_currency":search.currency,
        "rejected":search.rejected,"returned":out.returned,"steps":out.steps,
        "scales":out.scales.iter().map(|s|json!({"parts":s.parts,"proved":s.proved,"worth":s.worth,"cut":s.cut})).collect::<Vec<_>>()});
    Some(Binding {
        index: search.selected,
        missing,
        unit: search.currency,
        receipt,
    })
}
