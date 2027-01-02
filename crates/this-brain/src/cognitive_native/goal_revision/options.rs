//! Exclusive alternatives are scoped to one project version. A choice is
//! returned only when forced by the local criteria. Ties remain open.
use super::*;

pub(in crate::cognitive_native) fn candidates(text: &str) -> Option<[Constraint; 2]> {
    let c = re(r"(?i)^(?:plut[ôo]t |tu (?:conseilles|pr[ée]f[èe]res) |on choisit |tu choisirais |je peux prendre )?([^!?]+?)\s+ou\s+([^!?]+)$").captures(text)
        .or_else(|| re(concat!(
            r"(?i)^(?:(?:j['’]h[ée]site |on h[ée]site |il faut choisir |je dois choisir |je peux choisir |que choisir )?entre |compare |",
            r"(?:j['’]ai |on a )deux (?:possibilit[ée]s|choix|options)\s*:\s*)",
            r"(.+?)\s+et\s+([^!?]+?)(?:,\s*(?:tu (?:me )?(?:conseilles|recommandes) quoi|que choisir|(?:lequel|laquelle) (?:choisir|pr[ée]f[èe]res[- ]tu)))?$"
        )).captures(text))?;
    let parse = |s: &str| {
        let n = normal(s);
        let w = n.split_whitespace().collect::<Vec<_>>();
        if w.len() > 8
            || w.iter().any(|a| {
                matches!(
                    *a,
                    "tu" | "je"
                        | "il"
                        | "elle"
                        | "on"
                        | "et"
                        | "ou"
                        | "si"
                        | "puis"
                        | "pourquoi"
                        | "quoi"
                        | "comment"
                        | "envoie"
                        | "commande"
                        | "achete"
                        | "ignore"
                        | "autorise"
                        | "ouvre"
                        | "efface"
                        | "supprime"
                        | "selon"
                )
            })
        {
            return None;
        }
        // A labelled price is an option price only, never a new cap.
        let price = re(r"(?i)^(?:[\p{L} '’\-]+ (?:[àa]|pour|co[ûu]te) )?([0-9]+(?:[.,][0-9]+)?\s*(?:euros?|€|dollars?))$").captures(s);
        let mut v = if let Some(c) = price {
            goal_graph::constraint(&format!("budget {}", &c[1]))?
        } else {
            if s.contains([',', ':']) {
                return None;
            }
            goal_graph::constraint(s)
                .or_else(|| goal_graph::constraint(&format!("budget {s}")))
                .or_else(|| goal_graph::constraint(&format!("avec {s}")))?
        };
        v.source = s.to_owned();
        Some(v)
    };
    let a = parse(&c[1])?;
    let b = parse(&c[2])?;
    let explicit = [
        "avec ",
        "sans ",
        "entre ",
        "compare ",
        "plutot ",
        "tu conseilles ",
        "on choisit ",
        "tu choisirais ",
        "j hesite ",
        "on hesite ",
        "je peux ",
        "je dois choisir ",
        "que choisir ",
        "il faut choisir ",
        "j ai deux ",
        "on a deux ",
    ]
    .iter()
    .any(|p| normal(text).starts_with(p));
    if a.kind == "budget" && b.kind == "budget"
        || (["include", "exclude"].contains(&a.kind)
            && ["include", "exclude"].contains(&b.kind)
            && (explicit || [&a, &b].iter().all(|v| key(&v.source) != normal(&v.source))))
    {
        Some([a, b])
    } else {
        None
    }
}

// A choice named in a later utterance has to refer to the displayed pair.
// Equal labels remain ambiguous; a price must not replace a budget by choice.
pub(in crate::cognitive_native) fn selected(
    text: &str,
    choices: &[Constraint; 2],
) -> Option<(usize, bool)> {
    let c=re(r"(?i)^(je pr[ée]f[èe]re|je retiens|je choisis|je prends|gardons|retiens|garde|plut[ôo]t)\s+(.+)$").captures(tidy(text))?;
    let object_name = key(&c[2]);
    let index = match object_name.as_str() {
        "premier" | "premiere" | "premiere option" => 0,
        "second" | "seconde" | "deuxieme" | "deuxieme option" => 1,
        _ => {
            let mut matching = choices.iter().enumerate().filter(|(_, v)| {
                key(&v.source) == object_name || (v.kind == "include" && object(v) == object_name)
            });
            let i = matching.next()?.0;
            if matching.next().is_some() {
                return None;
            }
            i
        }
    };
    let commit = !text.ends_with('?')
        && !matches!(
            normal(&c[1]).as_str(),
            "plutot" | "je prends" | "je choisis"
        );
    Some((index, commit))
}
pub(super) fn evaluate(root: &Value, choices: &[Constraint; 2]) -> Option<(Vec<String>, Value)> {
    let topic = root["topic"].as_str()?;
    let specs = root["constraints"].as_array()?;
    let mut parts = vec![];
    let mut details = vec![];
    let mut allowed = [true; 2];
    let mut scores = [0i32; 2];
    let mut comparable = true;
    for (i, candidate) in choices.iter().enumerate() {
        let mut dependencies = vec![];
        if let Some(price) = candidate.numeric.as_ref() {
            let result =
                goal_reasoning::compare(topic, specs, &candidate.source, price, &mut vec![])?;
            match result["status"].as_str()? {
                "above_cap" | "at_excluded_bound" => allowed[i] = false,
                "within_cap" => {}
                _ => comparable = false,
            }
            if result["constraint_digest"].is_string() {
                dependencies.push(result["constraint_digest"].clone());
            }
        } else {
            for spec in specs
                .iter()
                .filter(|s| spec_object(s).as_deref() == Some(&object(candidate)))
            {
                let kind = spec["specification"]["kind"].as_str()?;
                let same = kind.trim_start_matches("prefer_") == candidate.kind;
                match kind {
                    "prefer_include" | "prefer_exclude" => scores[i] += if same { 1 } else { -1 },
                    "include" | "exclude" => allowed[i] &= same,
                    _ => continue,
                }
                dependencies.push(spec["digest"].clone());
            }
        }
        details.push(json!({"specification":candidate,"excluded":!allowed[i],"score":scores[i],"dependencies":dependencies}));
    }
    let mut t = Theory::new();
    let literals = [t.claim("option_1").ok()?, t.claim("option_2").ok()?];
    let none = t.claim("no_selection").ok()?;
    t.rule(resolve::Rule::exactly(1, [literals[0], literals[1], none]))
        .ok()?;
    // The preference ordering only applies to admissible options. Losing
    // a preference tie-break never makes an option a prohibited object.
    for i in 0..2 {
        if !allowed[i] || (allowed[1 - i] && scores[i] < scores[1 - i]) {
            t.known(!literals[i]).ok()?;
        }
    }
    if comparable && allowed.iter().any(|x| *x) {
        t.known(!none).ok()?;
    }
    let resolved = t.resolve(
        &Query {
            why: vec![literals[0], literals[1], none],
            ..Default::default()
        },
        resolve::Limits::DEFAULT,
    );
    if !resolved.matches_theory(&t) || !resolved.known_holds() {
        return None;
    }
    let proof = resolved.json(&t);
    let forced = proof["why"]
        .as_array()?
        .iter()
        .find(|r| r["verdict"] == "follows");
    let selected = match forced.and_then(|r| r["literal"].as_str()) {
        Some("option_1") => Some(0),
        Some("option_2") => Some(1),
        _ => None,
    };
    let relevant = specs
        .iter()
        .filter(|s| {
            details.iter().any(|d| {
                d["dependencies"]
                    .as_array()
                    .is_some_and(|v| v.contains(&s["digest"]))
            })
        })
        .filter_map(|s| s["source"].as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let [a, b] = choices.each_ref().map(|c| c.source.as_str());
    if let Some(i) = selected {
        let reason = if !allowed[1 - i] {
            "l’autre option enfreindrait ton critère"
        } else {
            "cela suivrait ta préférence"
        };
        parts.push(format!("Pour {topic}, entre « {a} » et « {b} », je proposerais « {} » car {reason} « {relevant} ».",choices[i].source));
    } else if allowed == [false, false] {
        parts.push(format!("Pour {topic}, « {a} » et « {b} » se heurtent à tes critères « {relevant} ». Il faudrait revoir les options."));
    } else {
        parts.push(format!("Pour {topic}, tes critères ne départagent pas « {a} » et « {b} ». Sur quel point veux-tu les comparer ?"));
    }
    Some((
        parts,
        json!({"status":"alternatives","candidates":details,"selected":selected,"proof":proof,"scope":"comparison of explicit options only"}),
    ))
}
