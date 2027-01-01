//! Attach an elliptical move to a verified goal revision. Reuse the same
//! constraint grammar, mutation checks and proofs as an explicit revision.
//! Questions and simulations have no world or specification write capability.
use super::*;
const PRICE_PROMPT: &str = "As-tu déjà un prix pour l’une d’elles ?";

enum Intent {
    Revise(Op),
    Suppose(Constraint),
    Amount(String),
    Price(Constraint),
    Options([Constraint; 2]),
    Criteria,
    Alternatives,
    Select(usize),
    Share,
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
    }) = prior_turn(records).map(|p| p.0)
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
    named
        || matches!(
            words,
            ["ou", "en", "est", "on"]
                | ["on", "en", "est", "ou"]
                | ["on", "en", "etait", "ou"]
                | ["ou", "en", "etions", "nous"]
                | ["tu", "te", "souviens", "de", "mon", "projet"]
                | ["rappelle", "moi", "mon", "projet"]
                | ["reprenons", "mon", "projet"]
        )
}

// The same decimal must be admissible with an explicit or a pending unit.
// In particular, "à 12" does not name a currency or establish a purchase.
fn proposed_budget(body: &str) -> Option<Intent> {
    let c=re(concat!(
        r"(?i)^(?:(?:(?:on|je|nous) )?(?:(?:pass(?:e|ait|ais)|descend(?:ait|ais)|mont(?:e|ait|ais)) [àa] |",
        r"(?:augment(?:e|ait|ais)|r[ée]dui(?:t|sait|sais)|baiss(?:e|ait|ais)|fix(?:e|ait|ais)|limit(?:e|ait|ais)|port(?:e|ait|ais)) (?:le|mon) budget [àa] |",
        r"(?:le |mon |un |avec un )?budget\s*:?\s*(?:(?:est |[ée]tait )?(?:de |max(?:imum)? |limit[ée] [àa] |pass(?:e|ait) [àa] |[àa] ))?|avec |[àa] ))",
        r"([0-9]+(?:[.,][0-9]+)?)(?:\s*(euros?|€|dollars?))?$"
    )).captures(body)?;
    let amount = c.get(1)?.as_str();
    goal_graph::decimal(amount)
        .filter(|q| q > &num_rational::BigRational::from_integer(0.into()))?;
    if let Some(unit) = c.get(2) {
        let mut candidate = goal_graph::constraint(&format!("budget {amount} {}", unit.as_str()))?;
        candidate.source = body.into();
        return Some(Intent::Suppose(candidate));
    }
    Some(Intent::Amount(amount.into()))
}

fn hypothetical_spec(body: &str) -> Option<Constraint> {
    let c=re(r"(?i)^(?:on|je|nous)\s+(ajout(?:ait|ais|e)|inclu(?:ait|ais|t)|utilis(?:ait|ais|e)|prend|prenait|gard(?:ait|ais|e)|[ée]vit(?:ait|ais|e)|exclu(?:ait|ais|t))\s+(.+)$").captures(body)?;
    let verb = normal(&c[1]);
    let mode = if verb.starts_with("evit") || verb.starts_with("exclu") {
        "sans"
    } else {
        "avec"
    };
    let mut spec = goal_graph::constraint(&format!("{mode} {}", &c[2]))?;
    spec.source = body.to_owned();
    Some(spec)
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
        if let Some(c) = re(r"(?i)^et\s+(.+)$").captures(body) {
            body = c.get(1)?.as_str();
        }
    }
    let relative = name.as_deref().is_some_and(|s| {
        matches!(
            normal(s).as_str(),
            "l autre"
                | "l autre projet"
                | "l autre objectif"
                | "ce projet"
                | "celui ci"
                | "celle ci"
                | "lui"
                | "elle"
                | "celui la"
                | "celle la"
        )
    });
    let mut pending = Vec::new();
    let mut hypothetical = question_text(text);
    let mut soft = false;
    if let Some(c) = re(r"(?i)^si tu peux,?\s+(.+)$").captures(body) {
        soft = true;
        body = c.get(1)?.as_str()
    } else if let Some(c) = re(r"(?i)^si\s+(.+)$").captures(body) {
        hypothetical = true;
        body = c.get(1)?.as_str()
    }
    // A project may invite a price explicitly. A bare amount elsewhere
    // stays unbound; it is never taken as an instruction to raise a cap.
    if let Some(c) =
        re(r"(?i)^(.+?)\s*,?\s+si\s+(?:possible|c['’]est possible|tu peux)$").captures(body)
    {
        soft = true;
        body = c.get(1)?.as_str();
    }
    // A residual action, coordination or attribution is not a noun phrase.
    let n = normal(body);
    let words = n.split_whitespace().collect::<Vec<_>>();
    let price = prior_turn(records).map(|p|p.0)
        .filter(|r| {
            matches!(&r.body,Event::Episode{act,input,output,..}
        if act=="goal_continue" && project_dialogue::goal_question(input) && output.ends_with(PRICE_PROMPT))
        })
        .and_then(|r| goal_graph::constraint(&format!("budget {body}")).map(|c| (c, r)));
    let intent = if let Some((c, previous)) = price {
        pending.push(previous.digest.clone());
        Intent::Price(c)
    } else if let Some(choices) = hypothetical.then(|| options::candidates(body)).flatten() {
        Intent::Options(choices)
    } else if let Some(op) = hypothetical.then(|| proposed_budget(body)).flatten() {
        op
    } else if let Some(spec) = hypothetical.then(|| hypothetical_spec(body)).flatten() {
        // Preserve the certified unconstrained project proposal operator.
        if project_dialogue::plan(text, records).is_some() {
            return None;
        }
        Intent::Suppose(spec)
    } else if re(r"^(?:(?:ca|cela) (?:fait|ferait|donne) |on a |il reste )?(?:combien|quel budget|quelle somme|quelle part) (?:par (?:personne|participant)|chacun|pour chacun)$").is_match(&n) {
        Intent::Share
    } else if goal_recall(&words) || re(concat!(
        r"^(?:(?:est ce que )?(?:peux tu|pourrais tu|tu peux|tu pourrais) )?",
        r"(?:(?:me )?(?:resumer?|recapitule[rz]?|rappelle[rz]?)(?: moi)?|fais(?: moi)? (?:un|le) (?:point|resume|recapitulatif))",
        r"(?: (?:sur |de )?(?:(?:le|mon|notre|ce) (?:projet|objectif|plan)|tout|tout ca|ca|ce qu on a (?:dit|retenu|decide)))?$"
    )).is_match(&n) {
        if goal_recall(&words) && project_dialogue::plan(text, records).is_some() {
            return None;
        }
        Intent::Recall
    } else if relative && hypothetical && matches!(n.as_str(),"quelles contraintes"|"quelles sont les contraintes"|"les contraintes")
        || (hypothetical || words.starts_with(&["rappelle", "moi"]))
        && re(concat!(
            r"^(?:(?:rappelle moi|quel(?:le)?s?|qu est ce que|c est quoi|et) )?",
            r"(?:(?:est|sont|mon|notre|ma|nos|mes|le|la|les|on|a|tu|as|retenu|garde|fixe|deja) )*",
            r"(?:budget|plafond|criteres?|preferences?|limite|duree|quantite)(?: (?:actuel|actuelles|deja|retenu|fixe|on|a|qu|as|tu|quoi))*$"
        )).is_match(&n) {
        Intent::Criteria
    } else if re(concat!(
        r"^(?:(?:quelles?|autres?|propose|proposes|donne|moi|tu|nous|on|peux|pourrais|deux|des|une|les|mes|sont|a|as|y|t|il|avons|et|en|d|proposer) )*",
        r"(?:options?|alternatives?|pistes?|idees?|solutions?|variantes?)(?: (?:possibles?|avons|nous|as|tu|proposes|on|a))*$"
    )).is_match(&n) {
        Intent::Alternatives
    } else if project_dialogue::goal_question(body) {
        if project_dialogue::plan(text, records).is_some() || name.is_some() {
            return None;
        }
        Intent::Next
    } else if matches!(
        n.as_str(),
        "pourquoi"
            | "pour quelle raison"
            | "pourquoi ca"
            | "pourquoi ce choix"
            | "explique moi"
            | "comment ca"
            | "tu peux expliquer"
    ) {
        if !matches!(&prior_turn(records)?.0.body,Event::Episode{act,..} if matches!(act.as_str(),"goal_change"|"goal_continue"|"goal_simulate"|"goal_revision"|"goal_spec_query"))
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
        if !relative && !soft && !hypothetical && before == tidy(text) && direct(text).is_some() {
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
        if ![
            "include",
            "exclude",
            "budget",
            "priority",
            "requirement",
            "quantity",
            "duration",
            "prefer_include",
            "prefer_exclude",
        ]
        .contains(&c.kind)
        {
            return None;
        }
        if soft {
            c.kind = match c.kind {
                "include" => "prefer_include",
                "exclude" => "prefer_exclude",
                _ => return None,
            };
            c.source = if normal(before).starts_with("si tu peux") {
                before.into()
            } else {
                before[before.find(body)?..].to_string()
            };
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

// Recover a focus from the utterance that created it. This is intentionally
// bounded and cannot cross a mutation by searching for an older simulation.
fn prior_index(records: &[Record], roots: &[Value], depth: usize) -> Option<usize> {
    let (prior, before) = prior_turn(records)?;
    let Event::Episode { act, input, .. } = &prior.body else {
        return None;
    };
    let (_, source) = discourse::greeting_prefix(input);
    if matches!(act.as_str(), "goal_revision" | "goal_change") {
        return roots.iter().position(|r| r["version"] == prior.digest);
    }
    if act == "goal_spec_query" {
        let query = goal_reasoning::plan(source, before)?;
        let q = &query.proof["goal_spec_query"];
        return roots
            .iter()
            .position(|r| r["digest"] == q["scope"] && r["version"] == q["scope_version"]);
    }
    if !matches!(act.as_str(), "goal_simulate" | "goal_continue") || depth >= 6 {
        return None;
    }
    let former = complete(source, before, roots, depth + 1)?;
    binding::solve(
        roots,
        former.name.as_deref(),
        matches!(former.intent, Intent::Amount(_)),
    )?
    .index
}

fn complete(text: &str, records: &[Record], roots: &[Value], depth: usize) -> Option<Move> {
    if let Some(mut m) = interpret(text, records) {
        let pronoun = m.name.as_deref().map(normal);
        let other = matches!(
            pronoun.as_deref(),
            Some("l autre" | "l autre projet" | "l autre objectif")
        );
        let same = matches!(
            pronoun.as_deref(),
            Some("ce projet" | "celui ci" | "celle ci" | "lui" | "elle" | "celui la" | "celle la")
        );
        if other
            || same
            || (m.name.is_none()
                && matches!(m.intent, Intent::Why | Intent::Price(_))
                && roots.len() > 1)
        {
            let index =
                prior_index(records, roots, depth).or_else(|| (roots.len() == 1).then_some(0));
            let target = if other {
                index.filter(|_| roots.len() == 2).map(|i| 1 - i)
            } else {
                index
            };
            m.name = target.and_then(|i| roots[i]["topic"].as_str().map(str::to_owned));
            if other && m.name.is_none() {
                return None;
            }
        }
        return Some(m);
    }
    if depth >= 8 {
        return None;
    }
    let (last, before) = prior_turn(records)?;
    let Event::Episode { act, input, .. } = &last.body else {
        return None;
    };
    if matches!(act.as_str(), "goal_continue" | "goal_simulate") {
        let selection = re(
            r"^(?:(?:je (?:prends|choisis|prefere)|plutot|et) )?(?:la |le )?(premier|premiere|second|seconde|deuxieme)(?: option| piste)?$",
        );
        let n = normal(text);
        let i = usize::from(!selection.captures(&n)?[1].starts_with("prem"));
        let (_, source) = discourse::greeting_prefix(input);
        let mut m = complete(source, before, roots, depth + 1)?;
        m.intent = match m.intent {
            Intent::Alternatives => Intent::Select(i),
            Intent::Options(candidates) => Intent::Suppose(candidates[i].clone()),
            _ => return None,
        };
        m.social.clear();
        m.pending.push(last.digest.clone());
        m.spans.push(json!({"source":text,"byte_start":0,"byte_end":text.len(),"answers":last.digest,"option":i}));
        return Some(m);
    }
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
            let answer = re(r"(?i)^(?:pour )?(.+)$")
                .captures(tidy(text))?
                .get(1)?
                .as_str();
            if text.ends_with('?') || goal_reasoning::pick(Some(answer), roots).is_none() {
                return None;
            }
            m.name = Some(answer.into());
        }
        "currency" => {
            let unit = match normal(text).as_str() {
                "euro" | "euros" | "en euros" | "des euros" => "euros",
                "dollar" | "dollars" | "en dollars" | "des dollars" => "dollars",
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
    let mut result = json!({"candidate":c,"status":"alternative","dependencies":[],"root":root["digest"],"version":root["version"]});
    let mut answer = format!(
        "Pour {topic}, on pourrait envisager cette variante avec le critère « {} ».",
        c.value
    );
    if let Some(value) = &c.numeric {
        let candidate = goal_reasoning::rational(value)?;
        let prior = cs
            .iter()
            .filter(|x| x["specification"]["kind"] == c.kind)
            .collect::<Vec<_>>();
        let amount = &c.value[c
            .value
            .find(|c: char| c.is_ascii_digit())
            .unwrap_or_else(|| c.value.find(' ').map_or(0, |i| i + 1))..];
        answer = if c.kind == "budget" {
            format!(
                "Avec un budget de {amount} pour {topic}, il faudrait chiffrer les options avant de les départager."
            )
        } else {
            format!(
                "Pour {topic}, il faudrait revoir le plan en prenant comme hypothèse « {} ».",
                c.source
            )
        };
        if let [base] = prior.as_slice() {
            let q = &base["specification"]["numeric"];
            result["dependencies"] = json!([base["digest"]]);
            if q["currency"] == value["currency"] && q["unit"] == value["unit"] {
                let current = goal_reasoning::rational(q)?;
                let (relation, display) = match candidate.cmp(&current) {
                    std::cmp::Ordering::Less => ("below", "plus bas que"),
                    std::cmp::Ordering::Equal => ("equal", "identique à"),
                    std::cmp::Ordering::Greater => ("above", "plus haut que"),
                };
                let delta = candidate - current;
                let old = base["source"].as_str()?;
                // Preserve the exact monetary wording in existing journals.
                // Other dimensions were introduced later and use a neutral noun.
                let noun = if c.kind == "budget" {
                    "montant"
                } else {
                    "niveau"
                };
                answer = format!(
                    "Pour {topic}, le {noun} envisagé serait {display} celui de départ (« {old} »)."
                );
                if relation != "equal" {
                    let direction = if relation == "below" {
                        "de moins"
                    } else {
                        "de plus"
                    };
                    let unit = if let Some(code) = value["currency"].as_str() {
                        denomination(code)?.to_owned()
                    } else {
                        let u = value["unit"].as_str()?;
                        if u == "mois" {
                            u.into()
                        } else {
                            format!("{u}s")
                        }
                    };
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
            } else if c.kind == "budget" {
                answer = format!(
                    "Pour {topic}, je ne peux pas comparer {amount} au budget actuel sans taux de change."
                );
                result["status"] = json!("incomparable_currency");
            } else {
                answer = format!(
                    "Pour {topic}, je ne peux pas comparer directement « {} » et « {} » dans ces unités.",
                    c.source,
                    base["source"].as_str()?
                );
                result["status"] = json!("incomparable_unit");
            }
        }
    } else {
        if let Some(base) = cs.iter().find(|s| {
            spec_object(s).as_deref() == Some(&object(c))
                && matches!(
                    s["specification"]["kind"].as_str(),
                    Some("include" | "exclude" | "prefer_include" | "prefer_exclude")
                )
        }) {
            let kind = base["specification"]["kind"].as_str()?;
            let soft = kind.starts_with("prefer_");
            let compatible =
                kind.trim_start_matches("prefer_") == c.kind.trim_start_matches("prefer_");
            let effect = if compatible {
                "respecterait"
            } else {
                "irait à l’encontre de"
            };
            let criterion = if soft {
                "ta préférence"
            } else {
                "ta contrainte"
            };
            answer = format!(
                "Pour {topic}, la variante « {} » {effect} {criterion} « {} ».",
                c.value,
                base["source"].as_str()?
            );
            if soft && !compatible {
                answer.push_str(" Elle reste envisageable puisque ce critère est facultatif.");
            }
            result["status"] = json!(if compatible {
                "compatible"
            } else if soft {
                "preference_tradeoff"
            } else {
                "conflict"
            });
            result["dependencies"] = json!([base["digest"]]);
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
            Intent::Options(choices) => {
                let (answer, mut result) = options::evaluate(root, &choices)?;
                result["root"] = root["digest"].clone();
                result["version"] = root["version"].clone();
                parts.extend(answer);
                receipt["simulation"] = result;
                act = "goal_simulate";
            }
            Intent::Criteria => {
                if criteria.is_empty() {
                    parts.push(format!(
                        "Pour {topic}, tu n’as encore précisé aucun critère."
                    ));
                } else {
                    parts.push(format!("Pour {topic}, tu as indiqué « {criteria} »."));
                }
                receipt["status"] = json!("criteria");
                receipt["constraints"] = json!(cs);
            }
            Intent::Share => {
                let totals = cs
                    .iter()
                    .filter(|c| c["specification"]["kind"] == "budget")
                    .collect::<Vec<_>>();
                let counts = cs
                    .iter()
                    .filter(|c| {
                        let q = &c["specification"]["numeric"];
                        c["specification"]["kind"] == "quantity"
                            && q["mode"] == "stated"
                            && matches!(q["unit"].as_str(), Some("personne" | "participant"))
                    })
                    .collect::<Vec<_>>();
                if let ([budget], [headcount]) = (totals.as_slice(), counts.as_slice()) {
                    let b = &budget["specification"]["numeric"];
                    let total = goal_reasoning::rational(b)?;
                    let people = goal_reasoning::rational(&headcount["specification"]["numeric"])?;
                    let share = &total / &people;
                    let hundred = num_bigint::BigInt::from(100);
                    let cents = if b["mode"] == "strict_cap" {
                        (&share * &hundred).ceil().to_integer() - 1
                    } else {
                        (&share * &hundred).to_integer()
                    };
                    let each = num_rational::BigRational::new(cents, hundred);
                    let rest = &total - &each * &people;
                    let unit = denomination(b["currency"].as_str()?)?;
                    parts.push(format!("Pour {topic}, avec une limite de {} {unit} et {} personnes, on pourrait prévoir {} {unit} par personne à parts égales.",decimal_display(&total),people.to_integer(),decimal_display(&each)));
                    if rest > num_rational::BigRational::from_integer(0.into()) {
                        parts.push(format!(
                            "L’écart avec le montant de départ serait de {} {unit}.",
                            decimal_display(&rest)
                        ));
                    }
                    receipt["status"] = json!("equal_share");
                    receipt["allocation"] = json!({"hypothetical":true,"dependencies":[budget["digest"],headcount["digest"]],"currency":b["currency"],"exact_share":{"numerator":share.numer().to_string(),"denominator":share.denom().to_string()},"per_person":decimal_display(&each),"remainder":decimal_display(&rest)});
                } else {
                    parts.push(format!("Pour {topic}, il me faut un montant total et un nombre précis de personnes. Peux-tu préciser ce qui manque ?"));
                    receipt["status"] = json!("missing_allocation_inputs");
                }
            }
            Intent::Alternatives | Intent::Select(_) => {
                let source = records.iter().find(|r| r.digest == root["digest"])?;
                let Event::Directive { directive } = &source.body else {
                    return None;
                };
                let alternatives = project_dialogue::alternatives(&directive.source)?;
                if let Intent::Select(i) = intent {
                    parts.push(format!("Pour {topic}, on pourrait donc {}. Quel résultat te permettrait de valider cette piste ?",alternatives[i]));
                    receipt["status"] = json!("selected_option");
                    receipt["selected"] = json!(i);
                } else {
                    parts.push(format!(
                        "Pour {topic}, on pourrait {}. L’autre piste serait de {}.",
                        alternatives[0], alternatives[1]
                    ));
                    if !criteria.is_empty() {
                        parts.push(format!(
                            "Je comparerais les deux pistes en vérifiant « {criteria} »."
                        ));
                    }
                    receipt["status"] = json!("proposed_options");
                }
                receipt["options"] = json!(alternatives);
            }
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
                        parts.push(PRICE_PROMPT.into());
                    }
                }
                receipt["status"] = json!("next_step");
            }
            Intent::Why => {
                let (prior, before) = prior_turn(records)?;
                let Event::Episode {
                    input,
                    act: prior_act,
                    ..
                } = &prior.body
                else {
                    return None;
                };
                if prior_index(records, &s.roots, 0) != binding.index {
                    parts.push(format!("Ma réponse précédente ne se rattache pas sans ambiguïté à {topic}. Quel point de ce projet veux-tu éclaircir ?"));
                    receipt["status"] = json!("scope_mismatch");
                } else if prior_act == "goal_simulate" {
                    let (_, prior_text) = discourse::greeting_prefix(input);
                    let former = complete(prior_text, before, &s.roots, 0)?;
                    if let Intent::Options(choices) = former.intent {
                        let (mut answer, mut result) = options::evaluate(root, &choices)?;
                        result["root"] = root["digest"].clone();
                        result["version"] = root["version"].clone();
                        parts.append(&mut answer);
                        parts.push("J’écarte d’abord ce qui enfreint une obligation, puis j’utilise les préférences pour départager les autres possibilités.".into());
                        receipt["simulation"] = result;
                    } else {
                        let c = match former.intent {
                            Intent::Suppose(c) => c,
                            Intent::Amount(a) => {
                                let selection =
                                    binding::solve(&s.roots, former.name.as_deref(), true)?;
                                let unit = denomination(selection.unit.as_deref()?)?;
                                goal_graph::constraint(&format!("budget {a} {unit}"))?
                            }
                            _ => return None,
                        };
                        let (answer, r) = simulation(&c, root)?;
                        parts.push(answer);
                        parts.push(if c.kind == "budget" {
                            "Je compare une hypothèse aux critères retenus. Le coût réel reste à vérifier.".into()
                        } else {
                            "J’ai comparé cette hypothèse aux critères retenus, qui restent inchangés.".into()
                        });
                        receipt["simulation"] = r;
                    }
                } else if prior_act == "goal_spec_query" {
                    let p = goal_reasoning::plan(discourse::greeting_prefix(input).1, before)?;
                    parts.extend(p.parts);
                    receipt["query"] = p.proof["goal_spec_query"].clone();
                } else if criteria.is_empty() {
                    parts.push(format!(
                        "Pour {topic}, il reste à décider ce qui permettrait de juger le résultat."
                    ));
                } else {
                    parts.push(format!("Parce que tu as retenu « {criteria} » pour {topic}. C’est ce qui permet de départager les options."));
                }
                if receipt["status"] != "scope_mismatch" {
                    receipt["explains"] = json!(prior.digest);
                }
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

// Old nominal simulations used one generic conflict sentence and the same
// closing sentence as a price comparison. Rebuild only those two parts from
// the verified binding, never from the text stored in the episode.
fn archived_nominal_parts(
    p: &act_dispatch::Plan,
    text: &str,
    records: &[Record],
) -> Option<Vec<String>> {
    let receipt = &p.proof["continuation"];
    let simulation = &receipt["simulation"];
    let candidate = &simulation["candidate"];
    let suffix = match p.act {
        "goal_simulate" => "Cette hypothèse laisse tes critères inchangés.",
        "goal_continue"
            if matches!(normal(text).as_str(), "pourquoi" | "pour quelle raison")
                && records.last().is_some_and(|r| {
                    r.digest == receipt["explains"]
                        && matches!(&r.body,Event::Episode {act,..} if act=="goal_simulate")
                }) =>
        {
            "Je compare une hypothèse aux critères retenus. Le coût réel reste à vérifier."
        }
        _ => return None,
    };
    if !matches!(
        candidate["kind"].as_str(),
        Some(
            "include"
                | "exclude"
                | "prefer_include"
                | "prefer_exclude"
                | "priority"
                | "requirement"
        )
    ) || !re(r"(?i)^(?:avec|sans|en priorit[ée]|il faut|(?:il|elle) doit)\s+")
        .is_match(candidate["source"].as_str()?)
    {
        return None;
    }
    let s = snapshot(records)?;
    let root = s
        .roots
        .iter()
        .find(|r| r["digest"] == simulation["root"] && r["version"] == simulation["version"])?;
    let topic = root["topic"].as_str()?;
    let value = candidate["value"].as_str()?;
    let n = normal(value);
    let object = key(n.split_once(' ')?.1);
    let is_material = |v: &Value| {
        matches!(
            v["kind"].as_str(),
            Some("include" | "exclude" | "prefer_include" | "prefer_exclude")
        )
    };
    let conflict = root["constraints"].as_array()?.iter().any(|spec| {
        let prior = &spec["specification"];
        spec_object(spec).as_deref() == Some(&object)
            && (if prior["kind"] == candidate["kind"] {
                spec["source"] != candidate["source"]
            } else {
                is_material(prior) && is_material(candidate)
            })
    });
    let mut parts = p.parts[..p.parts.len().checked_sub(2)?].to_vec();
    parts.push(if conflict {
        format!("Pour {topic}, « {value} » demanderait de revoir une contrainte existante.")
    } else {
        format!("Pour {topic}, on pourrait envisager cette variante avec le critère « {value} ».")
    });
    parts.push(suffix.into());
    Some(parts)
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
    let parts = greeting.iter().chain(&p.parts).cloned().collect();
    if compose(act, parts)?["text"] != output {
        let archived =
            archived_nominal_parts(&p, text, &before[..at]).ok_or("continuation divergente")?;
        if compose(act, greeting.into_iter().chain(archived).collect())?["text"] != output {
            return Err("continuation divergente".into());
        }
    }
    Ok(())
}
