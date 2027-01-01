use super::*;
pub(super) fn count(body: &str, m: &Memory, focus: Option<&Prop>) -> Option<(Prop, bool, Value)> {
    selected(body, m, focus, None)
}
fn selected(
    body: &str,
    m: &Memory,
    focus: Option<&Prop>,
    key: Option<&str>,
) -> Option<(Prop, bool, Value)> {
    let body =
        re(r"(?i) ((?:dans|sur|sous|chez) (?:mon|ma|mes|le|la|les) [\p{L}-]+)$").replace(body, "");
    let body = body.as_ref();
    let c=re(r"(?i)^(j['’]|je |[\p{L}-]+ )(en |en ai |ai |a |possède |possède encore )?(?:encore |maintenant )?(?:(donné|donne|perds|perdu|vendu|vends|retiré|retire|utilisé|utilise|mangé|mange|dépensé|dépense|gagné|gagne|acheté|achète|ajouté|ajoute|reçu|reçois|ramassé|ramasse|trouvé|trouve) )?([\p{L}0-9-]+)(?: ([\p{L}-]+))?(?: (?:à|au) [\p{L}-]+)?$").captures(body)?;
    let owner = frames::actor(c[1].trim(), focus)?;
    let quantity = goal_graph::decimal(&c[4])?;
    if !quantity.is_integer() || quantity < Default::default() {
        return None;
    }
    let op = c.get(3).map(|s| normal(s.as_str()));
    let auxiliary = c.get(2).map(|s| normal(s.as_str())).unwrap_or_default();
    let unit = c.get(5).map(|u| u.as_str());
    if let Some(u) = unit {
        if matches!(
            normal(u).as_str(),
            "ans"
                | "an"
                | "h"
                | "heures"
                | "minutes"
                | "fois"
                | "autres"
                | "plus"
                | "moins"
                | "jours"
                | "seul"
                | "seule"
                | "a"
                | "et"
                | "que"
                | "pas"
                | "pour"
                | "de"
                | "des"
        ) {
            return None;
        }
    }
    if op.is_none() && !auxiliary.starts_with("en") {
        if auxiliary.is_empty()
            || matches!(normal(&c[4]).as_str(), "un" | "une")
            || !body.ends_with(unit?)
        {
            return None;
        }
        return Some((
            frames::prop(
                &owner,
                "quantité",
                &format!("{} {}", number(&quantity), unit?),
            )?,
            true,
            json!({"via":"inventory"}),
        ));
    }
    if unit.is_none() && !auxiliary.starts_with("en") {
        return None;
    }
    let (pool, proof) = bindings::resolve(
        m,
        bindings::Target {
            kind: "count",
            actors: BTreeSet::from([owner.clone()]),
            requested: None,
            value: None,
            many: true,
        },
    )?;
    let choices = pool
        .into_iter()
        .filter(|(id, p, t)| {
            *t && key.is_none_or(|k| k == id) && unit.is_none_or(|u| same_unit(u, &p.object))
        })
        .collect::<Vec<_>>();
    let [fact] = choices.as_slice() else {
        return None;
    };
    let (before, label) = fact.1.object.split_once(' ')?;
    let start = goal_graph::decimal(before)?;
    let after = match op.as_deref() {
        Some(
            "donne" | "perds" | "perdu" | "vendu" | "vends" | "retire" | "utilise" | "mange"
            | "depense",
        ) => &start - &quantity,
        Some(_) => &start + &quantity,
        None if auxiliary == "en ai" => quantity.clone(),
        _ => return None,
    };
    if after < Default::default() {
        return None;
    }
    let singular = after == goal_graph::decimal("1")?;
    let noun =
        if singular && label.ends_with('s') && !label.ends_with("is") && !label.ends_with("us") {
            label.trim_end_matches('s')
        } else {
            label
        };
    let suffix = if !singular && !noun.ends_with(['s', 'x', 'z']) {
        "s"
    } else {
        ""
    };
    let value = format!("{} {noun}{suffix}", number(&after));
    Some((
        frames::prop(&owner, "quantité", &value)?,
        true,
        json!({"via":"inventory_transfer","dependency":fact.0,"base":proof_for(m,fact)?,"bindings":proof,"operand":number(&quantity),"before":before,"operation":op,"result":value}),
    ))
}
pub(super) fn same_unit(unit: &str, object: &str) -> bool {
    object
        .split_once(' ')
        .is_some_and(|(_, u)| normal(u).trim_end_matches('s') == normal(unit).trim_end_matches('s'))
}
pub(super) fn order(degree: &str, adj: &str, rhs: &str) -> Option<String> {
    axis(adj)?;
    if normal(degree) == "aussi" {
        return None;
    }
    Some(format!("{degree} {adj} que {rhs}"))
}
fn axis(adj: &str) -> Option<(&'static str, bool)> {
    Some(match normal(adj).as_str() {
        "grand" | "grande" => ("taille", true),
        "petit" | "petite" => ("taille", false),
        "lourd" | "lourde" => ("masse", true),
        "leger" | "legere" => ("masse", false),
        "long" | "longue" => ("longueur", true),
        "court" | "courte" => ("longueur", false),
        "age" | "agee" | "vieux" | "vieille" => ("âge", true),
        "jeune" => ("âge", false),
        "cher" | "chere" => ("prix", true),
        "rapide" => ("vitesse", true),
        "lent" | "lente" => ("vitesse", false),
        "haut" | "haute" => ("hauteur", true),
        "bas" | "basse" => ("hauteur", false),
        _ => return None,
    })
}

/// Strict orders are scoped by dimension. A cycle, a missing path and an
/// unmentioned endpoint never warrant an extremum.
pub(super) fn compare(n: &str, m: &Memory) -> Option<Plan> {
    let w = n.split_whitespace().collect::<Vec<_>>();
    let median = has(&w, &["milieu", "entre", "median", "mediane"]) && !has(&w, &["plus", "moins"]);
    let (dimension, ascending) = w.iter().find_map(|s| axis(s)).or_else(|| {
        [
            "taille", "âge", "masse", "prix", "vitesse", "hauteur", "longueur",
        ]
        .into_iter()
        .find(|k| w.contains(&normal(k).as_str()))
        .map(|s| (s, true))
    })?;
    if !median && !has(&w, &["plus", "moins"])
        || has(&w, &["pas", "aussi", "egal", "que", "vraiment", "avant"])
    {
        return None;
    }
    let mut edges = Vec::new();
    let mut nodes = BTreeSet::new();
    let mut support = Vec::new();
    for f @ (_, p, t) in &m.obs {
        if p.predicate != "classement" || !*t {
            continue;
        }
        let (degree, tail) = p.object.split_once(' ')?;
        let (adj, b) = tail.split_once(" que ")?;
        let (key, direction) = axis(adj)?;
        if key != dimension {
            continue;
        }
        let a = p.subject.as_str();
        nodes.extend([a, b]);
        if nodes.len() > 7 {
            return None;
        }
        edges.push(if direction == (normal(degree) == "plus") {
            (a, b)
        } else {
            (b, a)
        });
        support.push(proof_for(m, f)?);
    }
    if nodes.len() < 2 {
        if m.obs.iter().any(|(_, p, _)| p.predicate == "classement")
            && !m
                .obs
                .iter()
                .any(|(_, p, _)| matches!(field(&p.predicate), "mass" | "price" | "length"))
        {
            return reserve(
                "unknown_dimension",
                format!("Je n’ai pas de comparaison pour ce critère ({dimension})."),
            );
        }
        return None;
    }
    let mentioned = nodes
        .iter()
        .filter(|s| contains_term(n, &normal(s)))
        .count();
    if mentioned > 0 || !median && has(&w, &["entre", "parmi"]) {
        return None;
    }
    if median && nodes.len() != 3 {
        return None;
    }
    let mut graph = Theory::new();
    let mut path = std::collections::BTreeMap::new();
    for (i, &a) in nodes.iter().enumerate() {
        for (j, &b) in nodes.iter().enumerate() {
            let lit = graph.claim(&format!("gt_{i}_{j}")).ok()?;
            if edges.contains(&(a, b)) {
                graph.known(lit).ok()?;
            }
            path.insert((a, b), lit);
        }
    }
    for &a in &nodes {
        for &b in &nodes {
            for &c in &nodes {
                if a != b && b != c {
                    graph
                        .rule(
                            resolve::Rule::when([path[&(a, b)], path[&(b, c)]])
                                .then([path[&(a, c)]]),
                        )
                        .ok()?;
                }
            }
        }
    }
    let report = graph.resolve(
        &Query {
            why: path.values().copied().collect(),
            ..Default::default()
        },
        resolve::Limits::DEFAULT,
    );
    if !report.matches_theory(&graph) || !report.known_holds() {
        return None;
    }
    let trace = report.json(&graph);
    let known = trace["why"]
        .as_array()?
        .iter()
        .filter(|x| x["level"] == "certain" && x["verdict"] == "follows" && x["proved"] == true)
        .filter_map(|x| x["literal"].as_str())
        .collect::<BTreeSet<_>>();
    let certain = |i: usize, j: usize| known.contains(format!("gt_{i}_{j}").as_str());
    let cyclic = (0..nodes.len()).any(|i| certain(i, i));
    let up = ascending != w.contains(&"moins");
    let winners = nodes
        .iter()
        .enumerate()
        .filter(|(i, _)| {
            if median {
                (0..nodes.len()).any(|j| certain(*i, j)) && (0..nodes.len()).any(|j| certain(j, *i))
            } else {
                (0..nodes.len())
                    .all(|j| *i == j || if up { certain(*i, j) } else { certain(j, *i) })
            }
        })
        .map(|(_, x)| *x)
        .collect::<Vec<_>>();
    let (act, msg) = match winners.as_slice() {
        _ if cyclic => (
            RESERVE,
            "Tes comparaisons se contredisent. Laquelle faut-il corriger ?".into(),
        ),
        [name] => (
            RECALL,
            format!("D’après tes comparaisons, c’est {}.", person(name)),
        ),
        _ => (
            RESERVE,
            "Il manque une comparaison pour les départager.".into(),
        ),
    };
    answer(
        act,
        vec![msg],
        None,
        vec![],
        json!({"operation":"strict_order","unrestricted":true,"computation":{"kind":"closure"},"dimension":dimension,"facts":support,"closure":trace,"nodes":nodes}),
    )
}

/// A transfer is a transformation of a prior position, not a quotation
/// of the resulting number. Validate the edge again on a historical read.
pub(super) fn provenance(m: &Memory, f: &Fact, records: &[Record]) -> Option<Value> {
    let mut proof = proof_for(m, f)?;
    if f.1.predicate != "quantité" {
        return Some(proof);
    }
    let i = records.iter().position(|r| r.digest == f.0)?;
    let Event::Observation { source, .. } = &records[i].body else {
        return None;
    };
    let seq = records[i].seq;
    if i > 0 {
        if let Event::Retract { target, .. } = &records[i - 1].body {
            if records[i - 1].seq + 1 != seq {
                return None;
            }
            let prior = Memory::replay(&records[..i - 1]);
            if let Some((p, _, derivation)) = selected(tidy(source), &prior, None, Some(target)) {
                if derivation["via"] == "inventory_transfer" && p == f.1 {
                    proof["basis"] = json!("computed_from_declared_change");
                    proof["derivation_of_value"] = derivation;
                    proof["source"] = json!(source);
                    return Some(proof);
                }
            }
        }
    }
    if count(tidy(source), &Memory::default(), None).is_none_or(|(p, _, _)| p != f.1) {
        proof["basis"] = json!("journal_value");
        proof["source"] = json!(source);
    }
    Some(proof)
}
pub(super) fn explain(text: &str, records: &[Record], m: &Memory) -> Option<Plan> {
    let n = normal(text);
    if !matches!(
        n.as_str(),
        "pourquoi"
            | "comment tu sais"
            | "comment tu le sais"
            | "comment le sais tu"
            | "comment tu as calcule"
            | "explique le calcul"
            | "pourquoi ce nombre"
            | "comment ca"
    ) {
        return None;
    }
    let focus = context_followup::active_focus(records)?;
    if focus.predicate != "quantité" {
        return None;
    }
    let fact = m.obs.iter().find(|(_, p, t)| *t && p == &focus)?;
    let evidence = provenance(m, fact, records)?;
    let derivation = &evidence["derivation_of_value"];
    let reason = if let (Some(q), Some(src)) = (
        derivation["base"]["relation"]["object"].as_str(),
        evidence["source"].as_str(),
    ) {
        format!(
            "On part de {q}. Tu m’as dit « {src} ». Le résultat est de {}.",
            focus.object
        )
    } else {
        format!(
            "Je reprends la quantité de ton message « {} ».",
            records.iter().find_map(|r| match &r.body {
                Event::Observation { source, .. } if r.digest == fact.0 => Some(source),
                _ => None,
            })?
        )
    };
    answer(
        RECALL,
        vec![reason],
        Some(focus),
        vec![],
        json!({"operation":"derive","facts":[evidence]}),
    )
}
fn alternatives<'a>(source: &str, m: &'a Memory) -> Option<Vec<(&'a Fact, Prop, Value)>> {
    if !normal(source).starts_with("j en ") || source.contains(['?', ';', ',', '!']) {
        return None;
    }
    let mut choices = vec![];
    for f @ (_, p, t) in &m.obs {
        if *t && p.subject == "toi" && p.predicate == "quantité" {
            let (new, _, why) = selected(tidy(source), m, None, Some(&f.0))?;
            if !why["dependency"].is_string() {
                return None;
            }
            choices.push((f, new, why))
        }
    }
    (2..=5).contains(&choices.len()).then_some(choices)
}
pub(super) fn ambiguous(text: &str, _records: &[Record], m: &Memory) -> Option<Plan> {
    let choices = alternatives(text, m)?;
    let labels = choices
        .iter()
        .map(|(f, _, _)| f.1.object.clone())
        .collect::<Vec<_>>();
    let topic = join(&labels, "ou");
    let proofs = choices.into_iter().map(|(_, _, p)| p).collect::<Vec<_>>();
    answer(
        ASK,
        vec![format!("Tu parles de quel lot, {topic} ?")],
        None,
        vec![Event::OpenQuestion {
            topic,
            source: text.into(),
        }],
        json!({"operation":"choose_unit","alternatives":proofs}),
    )
}
pub(super) fn resume(
    source: &str,
    topic: &str,
    text: &str,
    digest: &str,
    records: &[Record],
    m: &Memory,
) -> Option<Plan> {
    let choices = alternatives(source, m)?;
    if join(
        &choices
            .iter()
            .map(|(f, _, _)| f.1.object.clone())
            .collect::<Vec<_>>(),
        "ou",
    ) != topic
    {
        return None;
    }
    let n = canonical_subject(text);
    let mut found = choices
        .into_iter()
        .filter(|(f, _, _)| same_unit(&n, &f.1.object));
    let (old, p, why) = found.next()?;
    if found.next().is_some()
        || records
            .iter()
            .skip_while(|r| r.digest != digest)
            .any(|r| matches!(r.body, Event::Retract { .. } | Event::Observation { .. }))
    {
        return None;
    }
    let changes = vec![
        Event::Retract {
            target: old.0.clone(),
            source: source.into(),
        },
        Event::Observation {
            prop: p.clone(),
            truth: true,
            source: source.into(),
        },
    ];
    let mut result = answer(
        RESUMED,
        vec![frames::statement(&p, true, m)],
        Some(p),
        changes,
        json!({"operation":"bind_unit","derivation":why,"basis":"computed_from_declared_change"}),
    )?;
    result.proof["answers"] = json!([digest]);
    Some(result)
}
