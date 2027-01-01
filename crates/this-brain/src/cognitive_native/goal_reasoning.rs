//! Read-only reasoning over admitted local goal specifications. Interval and
//! exact rational comparisons are not claims about costs or physical behavior.
//! Every read binds the actual root, constraint records and journal prefix.
use super::*;
use num_bigint::BigInt;
use num_rational::BigRational;

pub(super) fn rational(n: &Value) -> Option<BigRational> {
    let a = n["numerator"].as_str()?.parse::<BigInt>().ok()?;
    let b = n["denominator"].as_str()?.parse::<BigInt>().ok()?;
    (b > BigInt::from(0)).then(|| BigRational::new(a, b))
}
pub(super) fn strip_articles(s: &str) -> String {
    let n = normal(s);
    let mut w = n.split_whitespace().collect::<Vec<_>>();
    while w
        .first()
        .is_some_and(|x| ["un", "une", "le", "la", "les", "l", "du", "de", "des"].contains(x))
    {
        w.remove(0);
    }
    w.join(" ")
}
pub(super) fn pick<'a>(name: Option<&str>, roots: &'a [Value]) -> Option<&'a Value> {
    if let Some(name) = name {
        let k = strip_articles(name);
        let ordinal = match k.as_str() {
            "premier" | "premiere" | "premier objectif" | "premier projet" => Some(0),
            "second" | "seconde" | "deuxieme" | "second objectif" | "deuxieme objectif"
            | "second projet" | "deuxieme projet" => Some(1),
            "troisieme" | "troisieme objectif" | "troisieme projet" => Some(2),
            "dernier" | "dernier projet" | "dernier objectif" => roots.len().checked_sub(1),
            "projet" | "objectif" | "mon projet" | "ce projet" | "lui" | "elle" | "celui ci"
            | "celle ci"
                if roots.len() == 1 =>
            {
                Some(0)
            }
            _ => None,
        };
        if let Some(i) = ordinal {
            return roots.get(i);
        }
        let mut matched = roots
            .iter()
            .filter(|r| r["topic"].as_str().is_some_and(|t| strip_articles(t) == k));
        let first = matched.next()?;
        return matched.next().is_none().then_some(first);
    }
    (roots.len() == 1).then(|| &roots[0])
}
#[derive(Debug)]
enum Op {
    Compare { amount: String, numeric: Value },
    Implications,
    Start,
}
fn request(
    text: &str,
    previous_compare: bool,
    previous_start: bool,
) -> Option<(Option<String>, Op)> {
    if !text.trim().ends_with('?') || text.len() > 220 {
        return None;
    }
    let original = tidy(text);
    if previous_start {
        if let Some(c) = re(r"(?i)^et\s+pour\s+([^,]+)$").captures(original) {
            return Some((Some(c[1].to_owned()), Op::Start));
        }
    }
    let (target, rest) =
        if let Some(c) = re(r"(?i)^(?:et\s+)?pour\s+([^,]+),\s*(.+)$").captures(original) {
            (Some(c[1].to_owned()), c[2].to_owned())
        } else {
            (None, original.to_owned())
        };
    let n = normal(&rest);
    let w = n.split_whitespace().collect::<Vec<_>>();
    // Entire clause must match a numeric comparison, not a purchase command.
    let number = r"([0-9]+(?:[.,][0-9]+)?\s*(?:euros?|€|dollars?))";
    let pat = format!(
        r"(?i)^(?:(?:est[- ]ce|est[- ]il|c['’]est)\s+(?:compatible\s+avec|dans\s+le\s+budget)\s+{number}|{number}\s+(?:respecte(?:nt)?|dépasse(?:nt)?)\s+(?:le\s+budget|le\s+plafond)|{number}\s+ne\s+dépasse(?:nt)?\s+pas\s+(?:le\s+budget|le\s+plafond))$"
    );
    let found = re(&pat)
        .captures(&rest)
        .and_then(|c| (1..=3).find_map(|i| c.get(i).map(|m| m.as_str().to_owned())))
        .or_else(|| {
            re(&format!(r"(?i)^(?:[àa]|pour|avec)?\s*{number}\s*,?\s*(?:(?:est[- ]ce que )?(?:[çc]a|cela) (?:passe|rentre|tient)(?: dans (?:le|mon) budget)?|c['’]est (?:possible|compatible|trop cher|dans (?:le|mon) budget))$"))
                .captures(&rest).map(|c|c[1].to_owned())
        }).or_else(|| {
            if !previous_compare {
                return None;
            }
            let p = format!(r"(?i)^et\s+(?:(?:avec|pour|[àa])\s+)?{number}$");
            re(&p).captures(&rest).map(|c| c[1].to_owned())
        });
    if let Some(amount) = found {
        let numeric = goal_graph::constraint(&format!("budget maximum {amount}"))?.numeric?;
        return Some((target, Op::Compare { amount, numeric }));
    }
    if w.len() <= 12
        && w.iter().any(|a| {
            [
                "implique",
                "impliquent",
                "implications",
                "consequence",
                "consequences",
            ]
            .contains(a)
        })
        && w.iter().all(|a| {
            [
                "qu",
                "est",
                "ce",
                "que",
                "cette",
                "ces",
                "contrainte",
                "contraintes",
                "cela",
                "ca",
                "implique",
                "impliquent",
                "t",
                "il",
                "elle",
                "elles",
                "quelles",
                "quelle",
                "les",
                "sont",
                "seraient",
                "implications",
                "consequence",
                "consequences",
                "de",
                "la",
                "le",
                "du",
                "des",
            ]
            .contains(a)
        })
    {
        return Some((target, Op::Implications));
    }
    if target.is_some() && project_dialogue::goal_question(&rest) {
        return Some((target, Op::Start));
    }
    None
}
fn prior_operation(records: &[Record]) -> Option<(Option<String>, Op)> {
    let (r, _) = goal_revision::prior_turn(records)?;
    let Event::Episode { act, input, .. } = &r.body else {
        return None;
    };
    if act != "goal_spec_query" {
        return None;
    }
    request(discourse::greeting_prefix(input).1, true, true)
}
pub(super) fn compare(
    topic: &str,
    constraints: &[Value],
    amount: &str,
    numeric: &Value,
    parts: &mut Vec<String>,
) -> Option<Value> {
    let caps = constraints
        .iter()
        .filter(|x| x["specification"]["kind"] == "budget")
        .filter_map(|x| {
            x["specification"]["numeric"]
                .as_object()
                .map(|_| &x["specification"]["numeric"])
        })
        .collect::<Vec<_>>();
    let value = rational(numeric)?;
    Some(
        if caps.len() != 1
            || !matches!(caps[0]["mode"].as_str(), Some("cap" | "strict_cap"))
            || caps[0]["currency"] != numeric["currency"]
        {
            parts.push(format!("Pour {topic}, je ne dispose pas d’un plafond unique dans cette devise. Je ne peux pas établir que {amount} respecte le budget."));
            json!({"status":"unknown_comparison","candidate":numeric})
        } else {
            let bound = rational(caps[0])?;
            let strict = caps[0]["mode"] == "strict_cap";
            let fits = if strict {
                value < bound
            } else {
                value <= bound
            };
            let exact = constraints
                .iter()
                .find(|c| c["specification"]["numeric"] == *caps[0])?;
            parts.push(format!(
                "Pour {topic}, un montant de {amount} {} le plafond que tu as fixé : {}.",
                if fits {
                    "respecte"
                } else if strict && value == bound {
                    "atteint et ne respecte donc pas"
                } else {
                    "dépasse"
                },
                goal_revision::description(exact)?
            ));
            parts.push("C’est un contrôle hypothétique du plafond, pas une estimation du coût réel ni une décision d'achat.".into());
            json!({"status":if fits{"within_cap"}else if strict && value==bound{"at_excluded_bound"}else{"above_cap"},"candidate":numeric,"cap":caps[0],"constraint_digest":exact["digest"],"arithmetic":if strict {"exact rational <; same currency"}else{"exact rational <=; same currency; no estimated or real expenditure"}})
        },
    )
}
pub(super) fn plan(text: &str, records: &[Record]) -> Option<act_dispatch::Plan> {
    let prior = prior_operation(records);
    let (name, op) = request(
        text,
        matches!(prior, Some((_, Op::Compare { .. }))),
        matches!(prior, Some((_, Op::Start))),
    )?;
    let (roots, anchor) = goal_revision::versioned_roots(records)?;
    let name =
        if name.is_none() && normal(text).starts_with("et ") && matches!(op, Op::Compare { .. }) {
            prior.and_then(|(prior_name, _)| prior_name)
        } else {
            name
        };
    let chosen = pick(name.as_deref(), &roots);
    let prefix = records.last()?.digest.clone();
    let mut parts = Vec::new();
    let mut result = json!({"status":"ambiguous_scope"});
    let mut read = Value::Null;
    if let Some(root) = chosen {
        read = goal_revision::proof(root, records, text)?;
        let topic = root["topic"].as_str()?;
        let constraints = root["constraints"].as_array()?;
        result = match op {
            Op::Compare { amount, numeric } => {
                compare(topic, constraints, &amount, &numeric, &mut parts)?
            }
            Op::Implications => {
                parts.push(format!("Pour {topic}, les contraintes servent à vérifier les options proposées, pas à affirmer des propriétés du monde."));
                for c in constraints {
                    let source = c["source"].as_str()?;
                    let k = c["specification"]["kind"].as_str()?;
                    let label = match k {
                        "include" => "Une option doit satisfaire cette inclusion",
                        "exclude" => "Une option qui enfreint cette exclusion est écartée",
                        "requirement" => "Une option doit satisfaire cette exigence",
                        "priority" => "Cette priorité guide le choix, sans prouver la faisabilité",
                        "prefer_include" | "prefer_exclude" => {
                            "Cette préférence aide à départager les options compatibles"
                        }
                        "budget" => "Le montant peut être comparé à un plafond explicite",
                        "duration" => "Le calendrier doit tenir compte de cette durée",
                        "quantity" => "Il faut dimensionner chaque option pour cette quantité",
                        _ => "Critère à préciser",
                    };
                    parts.push(format!("{label} : {source}."));
                    if parts.len() > 5 {
                        return None;
                    }
                }
                if constraints.is_empty() {
                    parts.push("Aucune contrainte n'a été explicitement définie ici.".into());
                }
                parts.push("Pour prévoir les effets physiques ou le coût, il me faut des mesures ou des hypothèses supplémentaires.".into());
                json!({"status":"specification_implications_only","constraints":constraints,"world_causality":"unknown"})
            }
            Op::Start => {
                let source = records.iter().find(|r| r.digest == root["digest"])?;
                let Event::Directive { directive } = &source.body else {
                    return None;
                };
                let p = project_dialogue::start_preview(&directive.source)?;
                if p.topic != topic {
                    return None;
                }
                parts.extend(p.parts);
                json!({"status":"proposal_only","goal":root["digest"]})
            }
        };
    } else {
        parts.push(format!(
            "De quel objectif parles-tu : {} ? Je ne choisis pas à ta place.",
            roots
                .iter()
                .filter_map(|r| r["topic"].as_str())
                .collect::<Vec<_>>()
                .join(" ou ")
        ));
    }
    let root = chosen.map(|r| r["digest"].clone());
    Some(act_dispatch::goal_read(
        parts,
        json!({"schema":"goal-spec-query/1","goal_spec_query":{"source":text,"byte_start":0,"byte_end":text.len(),"actor":"interlocutor","scope":root,"scope_version":chosen.and_then(|r|r["version"].as_str()),"anchor":anchor,"prefix":prefix,"read_proof":read,"result":result,"authority":false,"effect":"read_only","execution":"none"}}),
    ))
}
pub(super) fn verify_episode(
    input: &str,
    output: &str,
    focus: &Option<Prop>,
    rendering: Option<Rendering>,
    before: &[Record],
) -> Result<()> {
    if focus.is_some() {
        return Err("goal specification became fact".into());
    }
    let (greeting, text) = discourse::greeting_prefix(input);
    let p = plan(text, before).ok_or("goal specification read cannot replay")?;
    let mut parts = p.parts;
    viewpoint::replay(rendering, &mut parts, &p.proof, before)?;
    if let Some(g) = greeting {
        parts.insert(0, g);
    }
    if compose(p.act, parts)?["text"].as_str() != Some(output) {
        return Err("goal specification read diverged".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn next(s: &mut Value, text: &str) -> Value {
        let r=turn(&json!({"op":"turn","text":text,"records":s["records"],"require_graph":true,"actual_graph":s["graph"],"allow_public_research":false})).unwrap();
        *s = r.clone();
        r
    }
    fn empty() -> Value {
        turn(&json!({"op":"inspect","records":[]})).unwrap()
    }
    #[test]
    fn hypothetical_budget_reads_exact_scope_and_preserves_no_spend() {
        let mut s = empty();
        next(
            &mut s,
            "Je veux fabriquer un tabouret, budget maximum 13,50 euros.",
        );
        let before = s["records"].as_array().unwrap().len();
        for (q, status) in [
            ("Est-ce compatible avec 13,51 euros ?", "above_cap"),
            ("Et avec 13,50 euros ?", "within_cap"),
            ("Et avec 12 euros ?", "within_cap"),
        ] {
            let a = next(&mut s, q);
            assert_eq!(a["act"], "goal_spec_query", "{a}");
            assert_eq!(a["world"]["goal_spec_query"]["result"]["status"], status);
            assert!(a["tool_request"].is_null());
            assert_eq!(a["world"]["goal_spec_query"]["authority"], false);
        }
        assert_eq!(s["records"].as_array().unwrap().len(), before + 3);
        assert!(
            s["records"].as_array().unwrap()[before..]
                .iter()
                .all(|r| r["body"]["kind"] == "episode")
        );
    }
    #[test]
    fn multi_scope_never_guesses_and_explicit_ordinal_reads() {
        let mut s = empty();
        next(
            &mut s,
            "Je veux créer un modèle, budget maximum 12 euros. Je veux apprendre les étoiles, avec des images.",
        );
        let a = next(&mut s, "Est-ce compatible avec 11 euros ?");
        assert_eq!(
            a["world"]["goal_spec_query"]["result"]["status"],
            "ambiguous_scope"
        );
        let a = next(
            &mut s,
            "Pour le premier objectif, est-ce compatible avec 11 euros ?",
        );
        assert_eq!(
            a["world"]["goal_spec_query"]["result"]["status"],
            "within_cap"
        );
        let a = next(
            &mut s,
            "Pour le second objectif, quelles sont les conséquences de cette contrainte ?",
        );
        assert_eq!(
            a["world"]["goal_spec_query"]["result"]["status"],
            "specification_implications_only"
        );
        assert_eq!(
            a["world"]["goal_spec_query"]["result"]["world_causality"],
            "unknown"
        );
    }
    #[test]
    fn unrelated_topic_does_not_restore_stale_scope() {
        let mut s = empty();
        next(
            &mut s,
            "Je veux construire une arche, budget maximum 25 euros.",
        );
        next(&mut s, "Parle-moi du ciel nocturne.");
        assert_ne!(
            next(&mut s, "Est-ce compatible avec 20 euros ?")["act"],
            "goal_spec_query"
        );
    }
}
