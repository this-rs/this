use super::*;

// Reuse the fragment lens and canonicalize only grammatical articles.
// The same binding code below applies to each typed dimension.
fn instrumental(e: &mut Edge) {
    if e.relation != Kind::Role {
        return;
    }
    for (from, to) in [
        ("de la ", "la "),
        ("du ", "le "),
        ("des ", "les "),
        ("de l’", "l’"),
        ("de l'", "l'"),
    ] {
        if let Some(noun) = e.value.strip_prefix(from) {
            e.value = format!("{to}{noun}");
            break;
        }
    }
}
fn commit(edges: Vec<Edge>, parents: &[&Entry], proof: Verdicts) -> Outcome {
    if proof.certain.is_none() || edges.is_empty() || edges.len() > prove::MAX {
        return Outcome::hold(proof);
    }
    let mode = if parents.is_empty() {
        Mode::Tell
    } else {
        Mode::Revise
    };
    let answer = edges
        .iter()
        .map(surface::describe)
        .collect::<Vec<_>>()
        .join(". ");
    let mut o = Outcome::new(mode, "apply_effect", format!("{answer}."), proof).using(parents);
    o.projection.edges = edges;
    o
}
fn explicit(v: &View<'_>, h: &Timeline, mut edges: Vec<Edge>) -> Outcome {
    let mut dependencies = vec![];
    let mut path = Branch::new("compose", "");
    for i in 0..edges.len() {
        if edges[..i].iter().any(|e| e.same_slot(&edges[i])) {
            return Outcome::hold(Verdicts::unresolved());
        }
        let e = &mut edges[i];
        instrumental(e);
        let same = h
            .live()
            .filter(|r| e.same_slot(&r.edge))
            .collect::<Vec<_>>();
        path = path.needs("single_predecessor", same.len() <= 1).needs(
            "source_span",
            v.now.text.get(e.span[0]..e.span[1]).is_some(),
        );
        if let [r] = same.as_slice() {
            path = path.needs(
                "uncontested",
                !contradiction(v, &r.edge) && !r.edge.withdrawn,
            );
            e.replaces = Some(r.link(v));
            dependencies.push(*r)
        }
    }
    path.effect = serde_json::to_string(&edges).unwrap_or_default();
    commit(edges, &dependencies, prove(&[path]))
}

fn noncurrent(t: &Turn) -> bool {
    t.has(&[
        "demain",
        "bientot",
        "apres demain",
        "prochain",
        "prochaine",
        "hier",
        "avant",
        "prevu",
        "prevoit",
        "voudrait",
        "pourrait",
        "va",
        "allons",
        "plus tard",
        "devrait",
        "devons",
        "aimerait",
        "veut",
        "propose",
        "samedi",
        "dimanche",
        "lundi",
        "mardi",
        "mercredi",
        "jeudi",
        "vendredi",
        "dans",
        "ce soir",
    ])
}

// Past context can introduce an exchange without dating a separate,
// explicitly current distribution. Check both directions against the
// existing slots. Neither a single changed assignment nor an unrelated
// present-tense clause licenses an inferred counterpart.
fn restated_exchange(v: &View<'_>, h: &Timeline) -> Option<Outcome> {
    let parts = fragments::pieces(&v.now.text)?;
    let edges = collect::scoped_facets(&v.now, &parts, true);
    let [a, b] = edges.as_slice() else {
        return None;
    };
    if a.relation != Kind::Role || b.relation != Kind::Role || a.same_slot(b) {
        return None;
    }
    let current = goal_graph::spans(&v.now.text)?
        .into_iter()
        .find(|s| s.lo <= a.span[0] && s.hi >= b.span[1])?;
    let statement = Turn::new(&current.source, "", "");
    if !statement.has(&["maintenant", "desormais", "actuellement"])
        || noncurrent(&statement)
        || ![(a, b), (b, a)].iter().all(|(x, y)| {
            h.live()
                .any(|r| r.edge.same_slot(x) && cues::same(&r.edge.value, &y.value))
        })
    {
        return None;
    }
    Some(explicit(v, h, edges))
}

fn swap(v: &View<'_>, h: &Timeline, coverage: bool) -> Option<Outcome> {
    let t = &v.now;
    if !t.has(&[
        "echange",
        "echangeons",
        "permutons",
        "permute",
        "intervertit",
    ]) {
        return None;
    }
    let labelled = t.has(&["instruments", "roles", "places"]);
    // A bare reciprocal verb must be closed within one sentence. It
    // cannot borrow actors from an aside or govern an unrelated object.
    let reciprocal = if !labelled && coverage {
        let spans = goal_graph::spans(&t.text)?;
        let mut matches = spans.iter().filter(|s| {
            let n = normal(&s.source);
            n.ends_with(" on permute") || n.ends_with(" nous permutons")
        });
        let span = matches.next()?;
        if matches.next().is_some() {
            return Some(Outcome::hold(Verdicts::unresolved()));
        }
        Some((Turn::new(&span.source, "", ""), [span.lo, span.hi]))
    } else {
        None
    };
    if !labelled && reciprocal.is_none() {
        return None;
    }
    if noncurrent(t) {
        if coverage && labelled && t.has(&["hier", "avant"]) {
            if let Some(now) = restated_exchange(v, h) {
                return Some(now);
            }
        }
        return Some(Outcome::hold(Verdicts::unresolved()));
    }
    let (scope, span) = reciprocal
        .as_ref()
        .map_or((t, [0, t.text.len()]), |(s, span)| (s, *span));
    let rows = h
        .live()
        .filter(|r| r.edge.relation == Kind::Role && !r.edge.withdrawn)
        .collect::<Vec<_>>();
    if rows.len() < 2 {
        return None;
    }
    let mut paths = Vec::new();
    let mut pairs = Vec::new();
    for (i, &a) in rows.iter().enumerate() {
        for &b in &rows[..i] {
            let key = format!("{} / {}", a.edge.subject, b.edge.subject);
            let effect = format!("{}:{}+{}:{}", a.witness, a.key, b.witness, b.key);
            let mut path = Branch::new(key, effect)
                .needs("first_actor", selected(scope, a))
                .needs("second_actor", selected(scope, b))
                .needs("distinct", !a.edge.same_slot(&b.edge))
                .needs(
                    "live",
                    !contradiction(v, &a.edge) && !contradiction(v, &b.edge),
                );
            if reciprocal.is_some() {
                // A pronoun alone cannot select one of several musicians.
                // Require a current role to anchor the omitted object.
                path = path
                    .needs(
                        "role_anchor",
                        cues::mentions(scope, &a.edge.value)
                            || cues::mentions(scope, &b.edge.value),
                    )
                    .needs(
                        "reciprocal",
                        scope.has(&["et moi", "moi et"])
                            && (a.edge.subject == "toi" || b.edge.subject == "toi"),
                    )
                    .needs(
                        "known_actors",
                        !query::outside_names(scope, |x| {
                            cues::same(x, &a.edge.subject) || cues::same(x, &b.edge.subject)
                        }),
                    );
            }
            paths.push(path);
            pairs.push((a, b));
        }
    }
    let proof = prove(&paths);
    let [idx] = proof.possible.as_slice() else {
        return Some(Outcome::hold(proof));
    };
    let (a, b) = pairs[*idx];
    let mut changes = vec![];
    for (x, y) in [(a, b), (b, a)] {
        let mut edge = Edge::new(&x.edge.subject, Kind::Role, &y.edge.value, span);
        edge.replaces = Some(x.link(v));
        instrumental(&mut edge);
        changes.push(edge)
    }
    Some(commit(changes, &[a, b], proof))
}

fn resolve_patch(v: &View<'_>, h: &Timeline, p: update::Edit, coverage: bool) -> Option<Outcome> {
    let t = &v.now;
    let rows = h
        .live()
        .filter(|r| r.edge.relation == p.kind)
        .collect::<Vec<_>>();
    if rows.is_empty() {
        return None;
    }
    let explicit = rows.iter().any(|r| selected(t, r));
    let named = explicit || !query::targets(t).is_empty();
    let pieces = fragments::pieces(&t.text)?;
    let at = pieces.iter().find(|x| x.lo < p.span[1] && p.span[0] < x.hi);
    let local = at
        .map(|x| &x.turn)
        .filter(|part| !query::targets(part).is_empty() || rows.iter().any(|r| selected(part, r)));
    // A contrast naming its own previous value can be attached to a
    // narrated topic immediately before the comma. Keep all constraints
    // in the actual edit, including unknown arguments. Do not treat
    // every noun in the surrounding narrative as a second target.
    let context = at.and_then(|x| {
        if !coverage
            || p.previous.is_none()
            || p.source.is_some()
            || local.is_some()
            || query::outside(&x.turn, &rows)
        {
            return None;
        }
        let left = pieces.iter().rev().find(|q| q.hi <= x.lo)?;
        let subject = &left.turn;
        let mut mentions = rows.iter().filter(|r| selected(subject, r));
        let row = mentions.next()?;
        let topic = query::targets(subject).first().copied()?;
        let (_, tail) = subject.n.split_once(topic)?;
        (t.text[left.hi..x.lo].trim() == ","
            && subject.has(&["je", "j", "nous", "on"])
            && !subject.has(&["pour", "concernant"])
            && mentions.next().is_none()
            && cues::same(&row.edge.subject, topic)
            && !tail.split_whitespace().any(|w| w == "et")
            && !query::outside_names(subject, |x| cues::same(&row.edge.subject, x)))
        .then_some(subject)
    });
    let anchor = local.or(context).unwrap_or(t);
    let absent = context.is_none() && query::outside(anchor, &rows);
    let paths = rows
        .iter()
        .map(|r| {
            Branch::new(&r.edge.subject, format!("{}:{}", r.witness, r.key))
                .needs(
                    "current_version",
                    !r.edge.withdrawn && !contradiction(v, &r.edge),
                )
                .needs(
                    "previous_value",
                    p.previous
                        .as_ref()
                        .is_none_or(|old| normal(old) == normal(&r.edge.value)),
                )
                .needs("subject", !absent && (!named || selected(anchor, r)))
                .needs(
                    "frozen_target",
                    p.constraint.as_ref().is_none_or(|d| d.contains(&r.link(v))),
                )
        })
        .collect::<Vec<_>>();
    let proof = prove(&paths);
    let choices = proof.possible.iter().map(|&i| rows[i]).collect::<Vec<_>>();
    let mut edge = Edge::new("", p.kind, &p.value, p.span);
    if choices.is_empty() {
        return Some(Outcome::hold(proof));
    }
    if let [r] = choices.as_slice() {
        edge.subject.clone_from(&r.edge.subject);
        edge.replaces = Some(r.link(v));
        edge.source = p.source.map(|i| v.prior[i].id.clone());
        let mut out = commit(vec![edge], &choices, proof);
        out.support.extend(p.source);
        return Some(out);
    }
    let mut o = Outcome::ask(v, &choices, proof);
    o.projection.pending = Some(edge);
    Some(o)
}

pub(super) fn interpret(v: &View<'_>, h: &Timeline, coverage: bool) -> Option<Outcome> {
    let t = &v.now;
    if t.has(&[
        "ne",
        "jamais",
        "sans",
        "ou",
        "aucun",
        "plus",
        "ni",
        "ignore",
        "pourrait",
        "devrait",
        "prevu",
        "vais peut etre",
        "n est pas",
    ]) {
        return None;
    }
    if let Some(p) = update::resume(v, h) {
        if h.waiting
            .iter()
            .filter(|q| q.requested.relation == p.kind)
            .count()
            > 1
        {
            return Some(Outcome::hold(Verdicts::unresolved()));
        }
        if matches!(p.kind, Kind::Year | Kind::Measure) {
            return resolve_patch(v, h, p, coverage);
        }
        return None;
    }
    if !t.has(&["pas"]) {
        if let Some(o) = swap(v, h, coverage) {
            return Some(o);
        }
        if t.has(&["sera", "seront"])
            && cues::colour(&t.text).is_some()
            && !t.has(&["ce sera", "ca sera"])
        {
            let mut edges = cues::derive(t);
            edges.retain(|e| matches!(e.relation, Kind::Colour | Kind::PlannedColour));
            for e in &mut edges {
                e.relation = Kind::PlannedColour
            }
            return Some(explicit(v, h, edges));
        }
    }
    let parts = fragments::pieces(&t.text)?;
    let mut edges = collect::scoped_facets(t, &parts, true);
    // A unit and a decimal alone establish no dialogue relation. A
    // scientific problem can contain both. Only withhold a partial mass
    // parse when this lens actually has a predicate or a pending edit.
    if re(r"\d[.,]\d").is_match(&t.text) && t.has(&["kg", "g", "kilos", "grammes"]) {
        let local = edges.iter().any(|e| e.relation == Kind::Measure)
            || t.has(&["pese", "pesent"])
            || (cues::repair(t) && h.live().any(|r| r.edge.relation == Kind::Measure));
        return local.then(|| Outcome::hold(Verdicts::unresolved()));
    }
    if edges.iter().any(|e| e.relation == Kind::Measure) {
        // A unit must close its assertion. Neither a comparative delta nor
        // a quoted scenario is an absolute measurement. Permit ellipsis
        // only within a coordinated list anchored by a full predicate.
        for p in &parts {
            let text = tidy(&p.turn.text);
            if !re(r"(?i)\b\d+\s*(kg|kilos?|g|grammes?)\b").is_match(text) {
                continue;
            }
            // The coordinated pair lens already checked both amounts
            // and their units. Its shared witness can include sentence
            // punctuation, which the fragment boundary excludes.
            if coverage
                && !t.has(&["pas"])
                && edges
                    .iter()
                    .filter(|e| {
                        e.relation == Kind::Measure && e.span[0] == p.lo && e.span[1] >= p.hi
                    })
                    .count()
                    == 2
            {
                continue;
            }
            let Some(m) = re(r"(?i)\b(\d+\s*(?:kg|kilos?|g|grammes?))$").captures(text) else {
                return Some(Outcome::hold(Verdicts::unresolved()));
            };
            if edges.iter().any(|e| e.span == [p.lo, p.hi]) {
                continue;
            }
            let prefix = text[..m.get(1)?.start()].trim();
            if re(r"(?i)^(le|la|mon|ma|un|une) [\p{L}’-]+$").is_match(prefix) {
                edges.push(Edge::new(
                    prefix,
                    Kind::Measure,
                    &collect::weight(&m[1])?,
                    [p.lo, p.hi],
                ));
            } else {
                return Some(Outcome::hold(Verdicts::unresolved()));
            }
        }
    }
    if h.live().any(|r| r.edge.relation == Kind::PlannedColour)
        && !t.has(&["sera", "seront", "pas"])
    {
        for p in &parts {
            let s = tidy(&p.turn.text);
            if let Some(m)=re(r"(?i)^((?:le|la|ma|mon|notre) [\p{L}’-]+) est (?:maintenant|d[ée]sormais) (\p{L}+)$").captures(s) {
                if let Some(c)=cues::colour(&m[2]){
                    return Some(explicit(v,h,vec![Edge::new(&m[1],Kind::Colour,c,[p.lo,p.hi])]))
                }
            }
        }
    }
    if !edges.is_empty()
        && edges
            .iter()
            .all(|e| matches!(e.relation, Kind::Role | Kind::Measure | Kind::Capacity))
        && edges
            .iter()
            .any(|e| matches!(e.relation, Kind::Measure | Kind::Role))
        && !t.has(&[
            "pas", "sera", "seront", "aurai", "avant", "hier", "etait", "charge", "chargee",
            "occupe", "a pris", "a repris",
        ])
    {
        return Some(explicit(v, h, edges));
    }
    if h.live().any(|r| r.edge.relation == Kind::Year) {
        let edits = update::edits(v, h, &parts);
        if edits.len() == 1 && edits[0].kind == Kind::Year {
            return resolve_patch(v, h, edits.into_iter().next()?, coverage);
        }
    }
    if h.live().any(|r| r.edge.relation == Kind::Measure)
        && (cues::repair(t) || t.has(&["finalement", "plutot", "en fait", "je rectifie"]))
        && !t.has(&["pas"])
    {
        let mut found = vec![];
        for part in parts {
            let s =
                re(r"^(?:(?:en fait|finalement|plutot|je corrige|je rectifie|c est|correction) )*")
                    .replace(&part.turn.n, "");
            if let Some(n) = collect::weight(&s) {
                found.push(update::Edit {
                    kind: Kind::Measure,
                    value: n,
                    span: [part.lo, part.hi],
                    previous: None,
                    source: None,
                    constraint: None,
                })
            }
        }
        if found.len() == 1 {
            return resolve_patch(v, h, found.pop()?, coverage);
        }
    }
    None
}
