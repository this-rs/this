//! Attach an elliptical move to a verified goal revision. Reuse the same
//! constraint grammar, mutation checks and proofs as an explicit revision.
//! Questions and simulations have no world or specification write capability.
use super::*;

enum Intent {
    Revise(Op),
    Suppose(Constraint),
    Amount(String),
    Price(Constraint),
    Recall,
    Next,
    Why,
}

struct Move {
    name: Option<String>,
    intent: Intent,
    social: Vec<String>,
    spans: Vec<Value>,
    pending: Vec<String>,
}

fn clause<'a>(s: &'a str, pat: &str) -> Option<(&'a str, &'a str)> {
    let c = re(pat).captures(s)?;
    Some((c.get(1)?.as_str(), c.get(2)?.as_str()))
}

fn previous_recall(records: &[Record]) -> bool {
    let Some(Record {
        body: Event::Episode { input, act, .. },
        ..
    }) = records.last()
    else {
        return false;
    };
    act == "goal_continue" && goal_recall(&normal(input).split_whitespace().collect::<Vec<_>>())
}

fn goal_recall(words: &[&str]) -> bool {
    let named = words.iter().any(|t| matches!(*t, "projet" | "objectif"))
        && words.iter().any(|t| matches!(*t, "mon" | "notre"))
        && words.iter().all(|t| {
            matches!(
                *t,
                "mon"
                    | "notre"
                    | "projet"
                    | "objectif"
                    | "quel"
                    | "est"
                    | "etait"
                    | "c"
                    | "quoi"
                    | "deja"
                    | "que"
                    | "qu"
            )
        });
    named || matches!(words, ["ou", "en", "est", "on"] | ["on", "en", "est", "ou"])
}

fn interpret(text: &str, records: &[Record]) -> Option<Move> {
    if text.len() > 300 || text.contains([';', '\n', '«', '»', '“', '”', '"']) {
        return None;
    }
    let mut body = tidy(text);
    let mut spans = Vec::new();
    let mut social = Vec::new();
    // Require complete coverage of the social adjunct before removing it.
    // The full statement remains the episode, never two artificial turns.
    if let Some((a, b)) = clause(body, r"(?i)^(.+?)\s*[,!]\s*(.+)$") {
        let n = normal(a);
        let receipt = if matches!(
            n.as_str(),
            "merci" | "merci beaucoup" | "merci bien" | "je te remercie"
        ) {
            social.push("Avec plaisir !".into());
            Some(json!({"kind":"gratitude"}))
        } else if let Some(p) =
            social_exchange::plan(a, records).filter(|p| p.act == "social_exchange")
        {
            social.extend(p.parts.into_iter().filter(|s| !s.ends_with('?')));
            Some(p.proof)
        } else {
            None
        };
        if let Some(r) = receipt {
            spans.push(json!({"source":a,"byte_start":0,"byte_end":a.len(),"proof":r}));
            body = b;
        }
    }
    let start = tidy(text).len() - body.len();
    spans.push(json!({"source":body,"byte_start":start,"byte_end":start+body.len()}));
    let before = body;
    if let Some(c) = re(r"(?i)^et\s+(.+)$").captures(body) {
        body = c.get(1)?.as_str()
    }
    let mut name = None;
    if let Some((target, rest)) = clause(body, r"(?i)^pour\s+([^,]+),\s*(.+)$") {
        name = Some(target.to_owned());
        body = rest;
    }
    let mut pending = Vec::new();
    let mut hypothetical = text.trim_end().ends_with('?');
    if let Some(c) = re(r"(?i)^si\s+(.+)$").captures(body) {
        hypothetical = true;
        body = c.get(1)?.as_str()
    }
    // A project may invite a price explicitly. A bare amount elsewhere
    // stays unbound; it is never taken as an instruction to raise a cap.
    let mut soft = false;
    if let Some(c) = re(r"(?i)^(.+?)\s*,?\s+si\s+(?:possible|c['’]est possible)$").captures(body)
    {
        soft = true;
        body = c.get(1)?.as_str();
    }
    // A residual action, coordination or attribution is not a noun phrase.
    let n = normal(body);
    let words = n.split_whitespace().collect::<Vec<_>>();
    let price = records
        .last()
        .filter(|r| {
            matches!(&r.body,Event::Episode{act,input,output,..}
        if act=="goal_continue" && project_dialogue::goal_question(input) && output.ends_with('?'))
        })
        .and_then(|r| goal_graph::constraint(&format!("budget {body}")).map(|c| (c, r)));
    let intent = if let Some((c, previous)) = price {
        pending.push(previous.digest.clone());
        Intent::Price(c)
    } else if hypothetical && words.first() == Some(&"budget") {
        // With no unit only the amount is known. Currency is resolved at
        // the next scale from the selected version, never defaulted to EUR.
        if let Some(c) = goal_graph::constraint(body) {
            Intent::Suppose(c)
        } else {
            let c = re(r"(?i)^budget\s+(?:(?:max(?:imum)?|de)\s+)?([0-9]+(?:[.,][0-9]+)?)$")
                .captures(body)?;
            let amount = c.get(1)?.as_str();
            goal_graph::decimal(amount)
                .filter(|q| q > &num_rational::BigRational::from_integer(0.into()))?;
            Intent::Amount(amount.into())
        }
    } else if hypothetical && goal_recall(&words) {
        if project_dialogue::plan(text, records).is_some() {
            return None;
        }
        Intent::Recall
    } else if project_dialogue::goal_question(body) {
        if project_dialogue::plan(text, records).is_some() || name.is_some() {
            return None;
        }
        Intent::Next
    } else if hypothetical && matches!(n.as_str(), "pourquoi" | "pour quelle raison") {
        if !matches!(&records.last()?.body,Event::Episode{act,..} if matches!(act.as_str(),"goal_change"|"goal_continue"|"goal_simulate"|"goal_revision"))
        {
            return None;
        }
        Intent::Why
    } else {
        if words.iter().any(|w| {
            matches!(
                *w,
                "et" | "ou"
                    | "puis"
                    | "sauf"
                    | "dit"
                    | "selon"
                    | "si"
                    | "alors"
                    | "achete"
                    | "ouvre"
                    | "envoie"
                    | "efface"
                    | "commande"
                    | "cherche"
                    | "appelle"
                    | "camera"
                    | "supprime"
                    | "autorise"
            )
        }) {
            return None;
        }
        if body.contains([',', ':', '!', '?', '.']) && !n.starts_with("budget ") {
            return None;
        }
        if !soft && !hypothetical && before == tidy(text) && direct(text).is_some() {
            return None;
        }
        if words.first() == Some(&"avec")
            && words
                .get(1)
                .is_some_and(|s| s.chars().all(|c| c.is_ascii_digit()))
        {
            return None;
        }
        let (target, mut op) = direct(body)?;
        if target.is_some() {
            return None;
        }
        let (Op::Add(c) | Op::Replace(c)) = &mut op else {
            return None;
        };
        if !["include", "exclude", "budget", "priority", "requirement"].contains(&c.kind) {
            return None;
        }
        if soft {
            c.kind = match c.kind {
                "include" => "prefer_include",
                "exclude" => "prefer_exclude",
                _ => return None,
            };
            c.source = before[before.find(body)?..].to_string();
        }
        if hypothetical {
            Intent::Suppose(c.clone())
        } else {
            Intent::Revise(op)
        }
    };
    Some(Move {
        name,
        intent,
        social,
        spans,
        pending,
    })
}

fn denomination(code: &str) -> Option<&'static str> {
    match code {
        "EUR" => Some("euros"),
        "USD" => Some("dollars"),
        _ => None,
    }
}

fn complete(text: &str, records: &[Record], roots: &[Value], depth: usize) -> Option<Move> {
    if let Some(m) = interpret(text, records) {
        return Some(m);
    }
    if depth >= 2 {
        return None;
    }
    let (last, before) = records.split_last()?;
    let Event::Episode { act, input, .. } = &last.body else {
        return None;
    };
    if act != "goal_ask" {
        return None;
    }
    let (_, source) = discourse::greeting_prefix(input);
    let mut m = complete(source, before, roots, depth + 1)?;
    let selection = binding::solve(
        roots,
        m.name.as_deref(),
        matches!(m.intent, Intent::Amount(_)),
    )?;
    match selection.missing? {
        "referent" => {
            let answer = tidy(text);
            if text.ends_with('?') || goal_reasoning::pick(Some(answer), roots).is_none() {
                return None;
            }
            m.name = Some(answer.into());
        }
        "currency" => {
            let unit = match normal(text).as_str() {
                "euro" | "euros" | "en euros" => "euros",
                "dollar" | "dollars" | "en dollars" => "dollars",
                _ => return None,
            };
            let Intent::Amount(amount) = m.intent else {
                return None;
            };
            m.intent = Intent::Suppose(goal_graph::constraint(&format!("budget {amount} {unit}"))?);
        }
        _ => return None,
    }
    m.social.clear();
    m.pending.push(last.digest.clone());
    m.spans
        .push(json!({"source":text,"byte_start":0,"byte_end":text.len(),"answers":last.digest}));
    Some(m)
}

// Only used when reconstructing an already verified local change.
pub(super) fn change(
    text: &str,
    records: &[Record],
    roots: &[Value],
) -> Option<(Option<String>, Op)> {
    let m = complete(text, records, roots, 0)?;
    let Intent::Revise(op) = m.intent else {
        return None;
    };
    Some((m.name, op))
}

fn decimal_display(q: &num_rational::BigRational) -> String {
    // Both operands are finite decimals, already bounded by the common
    // grammar. Format the exact rational without a binary floating roundtrip.
    let mut rem = q.numer() % q.denom();
    let mut result = q.to_integer().to_string();
    for i in 0..14 {
        if rem == num_bigint::BigInt::from(0) {
            break;
        }
        if i == 0 {
            result.push(',')
        }
        rem *= 10;
        result.push_str(&(&rem / q.denom()).to_string());
        rem %= q.denom();
    }
    result
}

fn simulation(c: &Constraint, root: &Value) -> Option<(String, Value)> {
    let topic = root["topic"].as_str()?;
    let cs = root["constraints"].as_array()?;
    let mut result = json!({"candidate":c,"status":"alternative","dependencies":[]});
    let mut answer = format!(
        "Pour {topic}, on pourrait envisager cette variante avec le critère « {} ».",
        c.value
    );
    if let Some(value) = &c.numeric {
        let candidate = goal_reasoning::rational(value)?;
        let prior = cs
            .iter()
            .filter(|x| x["specification"]["kind"] == "budget")
            .collect::<Vec<_>>();
        let amount = &c.value[c.value.find(|c: char| c.is_ascii_digit())?..];
        answer = format!(
            "Avec un budget de {amount} pour {topic}, il faudrait chiffrer les options avant de les départager."
        );
        if let [base] = prior.as_slice() {
            let q = &base["specification"]["numeric"];
            result["dependencies"] = json!([base["digest"]]);
            if q["currency"] == value["currency"] {
                let current = goal_reasoning::rational(q)?;
                let (relation, display) = match candidate.cmp(&current) {
                    std::cmp::Ordering::Less => ("below", "plus bas que"),
                    std::cmp::Ordering::Equal => ("equal", "identique à"),
                    std::cmp::Ordering::Greater => ("above", "plus haut que"),
                };
                let delta = candidate - current;
                let old = base["source"].as_str()?;
                answer = format!(
                    "Pour {topic}, le montant envisagé serait {display} celui de départ (« {old} »)."
                );
                if relation != "equal" {
                    let direction = if relation == "below" {
                        "de moins"
                    } else {
                        "de plus"
                    };
                    let unit = denomination(value["currency"].as_str()?)?;
                    let difference = if delta < num_rational::BigRational::from_integer(0.into()) {
                        -delta
                    } else {
                        delta
                    };
                    answer = format!(
                        "Pour {topic}, passer à {amount} ferait {} {unit} {direction} par rapport à « {old} ».",
                        decimal_display(&difference)
                    );
                    result["absolute_difference"] = json!({"numerator":difference.numer().to_string(),"denominator":difference.denom().to_string()});
                }
                result["status"] = json!(relation);
            } else {
                answer = format!(
                    "Pour {topic}, je ne peux pas comparer {amount} au budget actuel sans taux de change."
                );
                result["status"] = json!("incomparable_currency");
            }
        }
    } else {
        let conflict = mutate(std::slice::from_ref(root), None, &Op::Add(c.clone()))?;
        if conflict.status == "conflicting_requirement" {
            answer = format!(
                "Pour {topic}, « {} » demanderait de revoir une contrainte existante.",
                c.value
            );
            result["status"] = json!("conflict");
        }
    }
    Some((answer, result))
}

pub(in super::super) fn plan(text: &str, records: &[Record]) -> Option<act_dispatch::Plan> {
    if records.is_empty()
        || speech_admission::admit(text, question_text(text))
            .is_some_and(|s| s != speech_admission::Scope::Gratitude)
    {
        return None;
    }
    let s = snapshot(records)?;
    let m = complete(text, records, &s.roots, 0)?;
    let binding = binding::solve(
        &s.roots,
        m.name.as_deref(),
        matches!(m.intent, Intent::Amount(_)),
    )?;
    let mut parts = m.social;
    let mut directives = Vec::new();
    let mut receipt = json!({"schema":"goal-continuation/1","prefix":records.last()?.digest,"anchor":s.anchor,
        "actor":"local_interlocutor","spans":m.spans,"answers":m.pending,"binding":binding.receipt,
        "authority":false,"effect":"read_only","execution":"none"});
    let mut act = "goal_continue";
    if let Some(reason) = binding.missing {
        let topics = s
            .roots
            .iter()
            .filter_map(|r| r["topic"].as_str())
            .collect::<Vec<_>>()
            .join(" ou ");
        let prompt = match reason {
            "currency" => {
                let Intent::Amount(a) = m.intent else {
                    return None;
                };
                format!("Pour ce budget de {a}, quelle devise utilises-tu ?")
            }
            "referent" => format!("Pour quel projet veux-tu faire ça, {topics} ?"),
            _ => format!("Je n’ai pas retrouvé cet objectif. Je peux reprendre {topics}."),
        };
        if reason != "unknown_target" {
            act = "goal_ask"
        }
        parts.push(prompt);
        receipt["status"] = json!(reason);
    } else {
        let root = s.roots.get(binding.index?)?;
        let topic = root["topic"].as_str()?;
        let cs = root["constraints"].as_array()?;
        receipt["root"] = root["digest"].clone();
        receipt["base_version"] = root["version"].clone();
        receipt["proof"] = proof(root, records, text)?;
        let intent = if let Intent::Amount(amount) = m.intent {
            let unit = denomination(binding.unit.as_deref()?)?;
            Intent::Suppose(goal_graph::constraint(&format!("budget {amount} {unit}"))?)
        } else {
            m.intent
        };
        let criteria = cs
            .iter()
            .filter_map(|c| c["source"].as_str())
            .collect::<Vec<_>>()
            .join(", ");
        match intent {
            Intent::Revise(op) => {
                let change = mutate(&s.roots, m.name.as_deref(), &op)?;
                if Some(change.root) != binding.index {
                    return None;
                }
                receipt["status"] = json!(change.status);
                if let Some(c) = change.added {
                    let d = spec_directive(&c);
                    discourse::validate(&d).ok()?;
                    let qualifier = if c.kind.starts_with("prefer_") {
                        "une préférence"
                    } else {
                        "une contrainte"
                    };
                    parts.push(format!(
                        "Pour {topic}, je retiens « {} » comme {qualifier}.",
                        c.source
                    ));
                    receipt["specification"] = json!(c);
                    receipt["removed"] = json!(change.removed);
                    receipt["effect"] = json!("local_specification_only");
                    directives.push(d);
                    act = "goal_change";
                } else if change.status == "already_present" {
                    parts.push(format!("C’est déjà prévu pour {topic}."));
                } else {
                    parts.push(format!("Pour {topic}, j’ai déjà retenu « {criteria} ». Quel critère veux-tu remplacer ?"));
                }
            }
            Intent::Price(c) => {
                let amount = c.value.strip_prefix("budget ")?;
                let numeric = c.numeric?;
                let outcome = goal_reasoning::compare(topic, cs, amount, &numeric, &mut parts)?;
                receipt["comparison"] = outcome;
                receipt["status"] = json!("price_check");
            }
            Intent::Suppose(c) => {
                let (answer, result) = simulation(&c, root)?;
                parts.push(answer);
                parts.push("Cette hypothèse laisse tes critères inchangés.".into());
                receipt["simulation"] = result;
                act = "goal_simulate";
            }
            Intent::Recall if previous_recall(records) => {
                parts.push(format!(
                    "Pour {topic}, je te propose de choisir une première option à essayer."
                ));
                if !criteria.is_empty() {
                    parts.push(format!(
                        "On pourra la vérifier avec tes critères (« {criteria} »)."
                    ))
                }
                receipt["status"] = json!("checkpoint");
            }
            Intent::Recall => {
                let source = records.iter().find(|r| r.digest == root["digest"])?;
                let Event::Directive { directive } = &source.body else {
                    return None;
                };
                let p = project_dialogue::start_preview(&directive.source)?;
                parts.push(format!("Tu voulais {} {topic}.", p.action));
                if !criteria.is_empty() {
                    parts.push(format!("On avait retenu « {criteria} »."))
                }
                receipt["status"] = json!("recall");
            }
            Intent::Next => {
                let previous=records.iter().rev().take_while(|r|r.digest!=root["version"])
                    .filter(|r|matches!(&r.body,Event::Episode{act,input,..} if act=="goal_continue"&&project_dialogue::goal_question(input))).count();
                if previous > 0 {
                    parts.push(format!(
                        "Pour {topic}, quelle option veux-tu qu’on vérifie en premier ?"
                    ));
                } else if criteria.is_empty() {
                    parts.push(format!("Pour {topic}, quel serait le premier résultat concret qui te conviendrait ?"));
                } else {
                    parts.push(format!("Pour {topic}, comparons deux options à partir de tes critères (« {criteria} »)."));
                    if cs.iter().any(|c| c["specification"]["kind"] == "budget") {
                        parts.push("As-tu déjà un prix pour l’une d’elles ?".into());
                    }
                }
                receipt["status"] = json!("next_step");
            }
            Intent::Why => {
                let prior = records.last()?;
                let Event::Episode {
                    input,
                    act: prior_act,
                    ..
                } = &prior.body
                else {
                    return None;
                };
                if prior_act == "goal_simulate" {
                    let (_, prior_text) = discourse::greeting_prefix(input);
                    let former = complete(prior_text, &records[..records.len() - 1], &s.roots, 0)?;
                    let c = match former.intent {
                        Intent::Suppose(c) => c,
                        Intent::Amount(a) => {
                            let selection = binding::solve(&s.roots, former.name.as_deref(), true)?;
                            let unit = denomination(selection.unit.as_deref()?)?;
                            goal_graph::constraint(&format!("budget {a} {unit}"))?
                        }
                        _ => return None,
                    };
                    let (answer, r) = simulation(&c, root)?;
                    parts.push(answer);
                    parts.push("Je compare une hypothèse aux critères retenus. Le coût réel reste à vérifier.".into());
                    receipt["simulation"] = r;
                } else if criteria.is_empty() {
                    parts.push(format!(
                        "Pour {topic}, il reste à décider ce qui permettrait de juger le résultat."
                    ));
                } else {
                    parts.push(format!("Parce que tu as retenu « {criteria} » pour {topic}. C’est ce qui permet de départager les options."));
                }
                receipt["explains"] = json!(prior.digest);
            }
            Intent::Amount(_) => return None,
        }
    }
    Some(act_dispatch::goal_transition(
        act,
        parts,
        json!({"continuation":receipt}),
        directives,
    ))
}

pub(in super::super) fn verify_episode(
    input: &str,
    output: &str,
    act: &str,
    focus: &Option<Prop>,
    before: &[Record],
) -> Result<()> {
    let (greeting, text) = discourse::greeting_prefix(input);
    let at = before
        .len()
        .checked_sub(usize::from(act == "goal_change"))
        .ok_or("révision orpheline")?;
    if before[..at]
        .last()
        .is_some_and(|r| matches!(r.body, Event::Directive { .. }))
    {
        return Err("directive sans épisode avant la continuation".into());
    }
    let p = plan(text, &before[..at]).ok_or("continuation non justifiée")?;
    if focus.is_some()
        || p.act != act
        || p.directives.len() != before.len() - at
        || p.directives
            .iter()
            .zip(&before[at..])
            .any(|(d, r)| !matches!(&r.body, Event::Directive{directive} if d==directive))
    {
        return Err("effet de continuation divergent".into());
    }
    let parts = greeting.into_iter().chain(p.parts).collect();
    if compose(act, parts)?["text"] != output {
        return Err("continuation divergente".into());
    }
    Ok(())
}
