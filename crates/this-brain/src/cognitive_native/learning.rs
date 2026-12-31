//! Induce bounded arithmetic semantic programs from aligned, labelled examples.
//! No answer key is used at inference. The solver rejects all programs that fail
//! the exact observations, then proves a unique surviving structural hypothesis.
use super::*;
use num_rational::BigRational as Q;
use num_traits::Zero;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Example {
    pub sentence: String,
    pub answer: String,
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize)]
enum Tree {
    Slot(usize),
    Add(Box<Tree>, Box<Tree>),
    Sub(Box<Tree>, Box<Tree>),
    Mul(Box<Tree>, Box<Tree>),
    Div(Box<Tree>, Box<Tree>),
}
impl Tree {
    fn eval(&self, a: &[Q]) -> Option<Q> {
        match self {
            Tree::Slot(i) => a.get(*i).cloned(),
            Tree::Add(x, y) => Some(x.eval(a)? + y.eval(a)?),
            Tree::Sub(x, y) => Some(x.eval(a)? - y.eval(a)?),
            Tree::Mul(x, y) => Some(x.eval(a)? * y.eval(a)?),
            Tree::Div(x, y) => {
                let b = y.eval(a)?;
                if b.is_zero() {
                    None
                } else {
                    Some(x.eval(a)? / b)
                }
            }
        }
    }
    fn pretty(&self) -> String {
        match self {
            Tree::Slot(i) => format!("n{}", i + 1),
            Tree::Add(a, b) => format!("({}+{})", a.pretty(), b.pretty()),
            Tree::Sub(a, b) => format!("({}-{})", a.pretty(), b.pretty()),
            Tree::Mul(a, b) => format!("({}×{})", a.pretty(), b.pretty()),
            Tree::Div(a, b) => format!("({}/{})", a.pretty(), b.pretty()),
        }
    }
}
fn trees(mask: u32, memo: &mut BTreeMap<u32, BTreeSet<Tree>>) -> BTreeSet<Tree> {
    if let Some(t) = memo.get(&mask) {
        return t.clone();
    }
    let mut out = BTreeSet::new();
    if mask.count_ones() == 1 {
        out.insert(Tree::Slot(mask.trailing_zeros() as usize));
    } else {
        let mut a = (mask - 1) & mask;
        while a != 0 {
            let b = mask ^ a;
            if b != 0 {
                for x in trees(a, memo) {
                    for y in trees(b, memo) {
                        let (p, q) = if x <= y {
                            (x.clone(), y.clone())
                        } else {
                            (y.clone(), x.clone())
                        };
                        out.insert(Tree::Add(Box::new(p.clone()), Box::new(q.clone())));
                        out.insert(Tree::Mul(Box::new(p), Box::new(q)));
                        out.insert(Tree::Sub(Box::new(x.clone()), Box::new(y.clone())));
                        out.insert(Tree::Div(Box::new(x.clone()), Box::new(y.clone())));
                    }
                }
            }
            a = (a - 1) & mask;
        }
    }
    memo.insert(mask, out.clone());
    out
}
fn frame(sentence: &str) -> Result<(String, Vec<Q>)> {
    if sentence.len() > 700 {
        return Err("exemple trop long".into());
    }
    let mut skeleton = Vec::new();
    let mut values = Vec::new();
    for m in re(r"[+-]?\d+(?:[.,]\d+)?|\p{L}+").find_iter(sentence) {
        let t = m.as_str();
        if let Ok(x) = science::parse_q(t) {
            values.push(x);
            skeleton.push("#".into());
        } else {
            skeleton.push(normal(t));
        }
    }
    if values.len() < 2 || values.len() > 3 || skeleton.len() < 7 {
        return Err("il faut une phrase et 2 ou 3 nombres".into());
    }
    Ok((skeleton.join(" "), values))
}
fn answer_q(s: &str) -> Result<Q> {
    if let Some((a, b)) = s.trim().split_once('/') {
        let d = science::parse_q(b)?;
        if d.is_zero() {
            return Err("dénominateur nul".into());
        }
        Ok(science::parse_q(a)? / d)
    } else {
        science::parse_q(s.trim())
    }
}
pub fn validate(e: &Example) -> Result<()> {
    frame(&e.sentence)?;
    answer_q(&e.answer)?;
    Ok(())
}
pub fn parse_teach(s: &str) -> Option<Result<Example>> {
    let c = re(r"(?is)^apprends\s*:\s*(.+?)\s*=>\s*([+-]?\d+(?:[.,]\d+)?(?:/\d+)?)\s*[.!]?$")
        .captures(s.trim())?;
    let e = Example {
        sentence: c[1].trim().into(),
        answer: c[2].trim().into(),
    };
    Some(validate(&e).map(|_| e))
}
#[derive(Clone, Debug)]
pub struct Induction {
    pub pattern: String,
    pub examples: usize,
    pub survivors: Vec<String>,
    pub proof: Value,
    tree: Option<Tree>,
}
fn induce(pattern: &str, examples: &[Example]) -> Result<Induction> {
    let mut data = Vec::new();
    for e in examples {
        let (k, v) = frame(&e.sentence)?;
        if k == pattern {
            data.push((v, answer_q(&e.answer)?))
        }
    }
    let distinct = data
        .iter()
        .map(|(v, _)| v.iter().map(science::fmt).collect::<Vec<_>>())
        .collect::<BTreeSet<_>>()
        .len();
    let arity = data.first().map(|x| x.0.len()).unwrap_or(0);
    if distinct < 2 {
        return Ok(Induction {
            pattern: pattern.into(),
            examples: distinct,
            survivors: vec![],
            proof: json!({"state":"insufficient_examples"}),
            tree: None,
        });
    }
    let programs = trees((1u32 << arity) - 1, &mut BTreeMap::new())
        .into_iter()
        .collect::<Vec<_>>();
    let mut t = Theory::new();
    let choices = (0..programs.len())
        .map(|i| t.claim(&format!("program_{i}")))
        .collect::<Result<Vec<_>>>()?;
    t.rule(resolve::Rule::exactly(1, choices.iter().copied()))?;
    let mut survivors = Vec::new();
    for (i, p) in programs.iter().enumerate() {
        if data.iter().all(|(v, y)| p.eval(v).as_ref() == Some(y)) {
            survivors.push(i)
        } else {
            t.known(!choices[i])?;
        }
    }
    // No training datum is promoted to an unproved operational capability.
    let answer = if survivors.len() == 1 {
        t.resolve(
            &Query {
                why: vec![choices[survivors[0]]],
                consequences: false,
                ..Query::default()
            },
            resolve::Limits::DEFAULT,
        )
        .json(&t)
    } else {
        t.resolve(
            &Query {
                why: vec![],
                consequences: false,
                ..Query::default()
            },
            resolve::Limits::DEFAULT,
        )
        .json(&t)
    };
    let unique = survivors.len() == 1
        && answer["why"][0]["proved"] == true
        && answer["why"][0]["verdict"] == "follows"
        && answer["why"][0]["level"] == "certain";
    Ok(Induction {
        pattern: pattern.into(),
        examples: distinct,
        survivors: survivors.iter().map(|&i| programs[i].pretty()).collect(),
        proof: json!({"programs_tested":programs.len(),"proof":answer,"unique":unique,"examples":distinct}),
        tree: if unique {
            Some(programs[survivors[0]].clone())
        } else {
            None
        },
    })
}
pub fn teaching(e: &Example, examples: &[Example]) -> Result<(Vec<String>, Value)> {
    let (pattern, _) = frame(&e.sentence)?;
    let mut all = examples.to_vec();
    all.push(e.clone());
    let result = induce(&pattern, &all)?;
    let parts = if let Some(t) = &result.tree {
        vec![
            "J’ai acquis une règle de calcul pour cette construction linguistique.".into(),
            format!("Programme identifié par le résolveur : {}.", t.pretty()),
            "Cette règle est vérifiée sur les exemples, et reste limitée à leur structure commune."
                .into(),
        ]
    } else if result.examples < 2 {
        vec![
            "J’ai conservé ton exemple.".into(),
            "Il me faut au moins un autre exemple de même structure avec des nombres différents."
                .into(),
        ]
    } else if result.survivors.is_empty() {
        vec![
            "Les exemples ne sont compatibles avec aucun programme de cette famille.".into(),
            "Je conserve le désaccord sans fabriquer de règle.".into(),
        ]
    } else {
        vec![
            format!(
                "{} programmes restent compatibles avec les exemples.",
                result.survivors.len()
            ),
            "Il me faut un exemple qui les départage.".into(),
        ]
    };
    Ok((
        parts,
        json!({"pattern":result.pattern,"examples":result.examples,"survivors":result.survivors,"induction":result.proof}),
    ))
}
pub fn solve_learned(text: &str, examples: &[Example]) -> Result<Option<(Vec<String>, Value)>> {
    let Ok((pattern, values)) = frame(text) else {
        return Ok(None);
    };
    if !examples
        .iter()
        .any(|e| frame(&e.sentence).is_ok_and(|(k, _)| k == pattern))
    {
        return Ok(None);
    }
    let r = induce(&pattern, examples)?;
    if let Some(t) = r.tree {
        let x = t
            .eval(&values)
            .ok_or("donnée hors domaine du programme appris")?;
        let parts=vec![format!("{}.",science::fmt(&x)),format!("Programme appris : {}.",t.pretty()),"Calcul exact sur les nouveaux nombres ; interprétation limitée à la construction apprise.".into()];
        return Ok(Some((
            parts,
            json!({"pattern":pattern,"program":t.pretty(),"numerator":x.numer().to_string(),"denominator":x.denom().to_string(),"inputs":values.iter().map(science::fmt).collect::<Vec<_>>(),"induction":r.proof}),
        )));
    }
    Ok(Some((vec!["Je reconnais cette construction, mais ses exemples ne déterminent pas encore une règle unique.".into()],json!({"pattern":pattern,"induction":r.proof,"survivors":r.survivors}))))
}
pub fn pattern_of(example: &Example) -> Option<String> {
    frame(&example.sentence).ok().map(|x| x.0)
}
pub fn skill_nodes(examples: &[Example]) -> Vec<Value> {
    let mut patterns = BTreeSet::new();
    for e in examples {
        if let Ok((k, _)) = frame(&e.sentence) {
            patterns.insert(k);
        }
    }
    patterns.into_iter().filter_map(|p|{let r=induce(&p,examples).ok()?;let t=r.tree?;Some(json!({"cle":format!("skill_{}",&hash(&p).ok()?[..24]),"label":"Concept","confiance":"observe","texte":format!("Compétence de représentation : {}",t.pretty()),"valide":"oui","pattern":p,"program":t.pretty(),"receipt":r.proof}))}).collect()
}
