//! Resolve the requested output against an overlay. This keeps evidence
//! asserted before a question in the same turn available to the proof.
use super::*;

fn matches_request(t: &Turn, e: &Edge) -> bool {
    cues::mentions(t, &e.subject)
        || (e.relation == Kind::Duty
            && if e.value == "toi" {
                t.has(&["moi", "je", "mes", "ma", "mon"])
            } else {
                cues::mentions(t, &e.value)
            })
}

fn dimension(t: &Turn, edges: &[&Edge], current: &[Edge]) -> Option<Kind> {
    if t.has(&[
        "minutes", "duree", "aller", "retour", "temps", "long", "rapide", "lent",
    ]) {
        Some(Kind::Duration)
    } else if t.has(&[
        "pese", "pesent", "masse", "poids", "kg", "lourd", "lourde", "leger",
    ]) {
        Some(Kind::Measure)
    } else if t.has(&[
        "qui",
        "quoi",
        "charge",
        "responsable",
        "repartition",
        "taches",
        "apporte",
        "prend",
    ]) || edges
        .iter()
        .any(|e| e.relation == Kind::Duty && matches_request(t, e))
    {
        Some(Kind::Duty)
    } else if t.has(&[
        "total",
        "ensemble",
        "en tout",
        "difference",
        "ecart",
        "somme",
    ]) {
        let e = current.first().or_else(|| edges.first().copied())?;
        (matches!(e.relation, Kind::Measure | Kind::Duration)
            && current.iter().all(|other| other.relation == e.relation))
        .then_some(e.relation)
    } else {
        None
    }
}

fn project(t: &Turn, k: Kind, edges: &[&Edge]) -> Option<String> {
    if edges.is_empty() || edges.len() > 8 {
        return None;
    }
    if k == Kind::Duty {
        return Some(
            edges
                .iter()
                .map(|e| format!("{}.", display(e)))
                .collect::<Vec<_>>()
                .join(" "),
        );
    }
    let render = |n| {
        if k == Kind::Measure {
            surface::mass(n)
        } else {
            format!("{n} min")
        }
    };
    let order = t.has(&[
        "plus long",
        "plus rapide",
        "plus court",
        "plus lent",
        "plus lourd",
        "plus lourde",
        "plus leger",
    ]);
    let gap = t.has(&["difference", "ecart", "de plus", "de moins"]);
    let total = t.has(&[
        "total", "somme", "ensemble", "en tout", "au total", "cumule", "pesent",
    ]);
    if !order && !gap && !total {
        return Some(
            edges
                .iter()
                .map(|e| format!("{}.", display(e)))
                .collect::<Vec<_>>()
                .join(" "),
        );
    }
    let mut numbers = edges
        .iter()
        .map(|e| e.value.parse::<u32>().ok().map(|n| (n, e.subject.as_str())))
        .collect::<Option<Vec<_>>>()?;
    numbers.sort();
    if order || gap {
        let [(a, x), (b, y)] = numbers.as_slice() else {
            return None;
        };
        if a == b {
            return Some(format!("Les deux sont à {}.", render(*a)));
        }
        if order {
            let item = if t.has(&["plus rapide", "plus court", "plus leger"]) {
                x
            } else {
                y
            };
            return Some(format!(
                "C’est {}, avec {} d’écart.",
                realize::article(item),
                render(b - a)
            ));
        }
        return Some(format!("L’écart est de {}.", render(b - a)));
    }
    let n = numbers
        .iter()
        .try_fold(0u32, |a, (b, _)| a.checked_add(*b))?;
    Some(format!("Ça fait {} en tout.", render(n)))
}

pub(super) struct Answer<'a> {
    pub reply: String,
    pub support: Vec<&'a Entry>,
    pub operands: Value,
    pub proof: Verdicts,
}
pub(super) fn answer<'a>(
    v: &View<'_>,
    h: &'a Timeline,
    t: &Turn,
    current: &[Edge],
) -> Option<Answer<'a>> {
    if t.has(&[
        "pourquoi",
        "depuis",
        "devrais",
        "dois je acheter",
        "conseil",
        "possible",
        "avant de",
        "limite",
        "maximum",
        "suffit",
        "tient",
        "faut partir",
        "euros",
        "prix",
        "coute",
        "annule",
        "demain",
        "hier",
        "prevoir",
        "eventuellement",
        "voudrais",
        "aurais",
    ]) {
        return None;
    }
    let mut rows = h
        .live()
        .filter(|r| !r.edge.withdrawn && !current.iter().any(|e| r.edge.same_slot(e)))
        .collect::<Vec<_>>();
    let candidates = current
        .iter()
        .chain(rows.iter().map(|r| &r.edge))
        .collect::<Vec<_>>();
    if candidates.iter().any(|e| e.relation == Kind::PerUnit) {
        if let Some(q) = product(t, &rows, current) {
            return Some(q);
        }
    }
    let kind = dimension(t, &candidates, current)?;
    if kind == Kind::Measure && current.is_empty() {
        return None;
    }
    if current.is_empty()
        && !rows
            .iter()
            .any(|r| r.edge.relation == kind && event_cover(&v.prior[r.witness].act))
    {
        return None;
    }
    rows.retain(|r| r.edge.relation == kind);
    if kind == Kind::Duration && rows.iter().any(|r| r.edge.anchor.is_some()) {
        let key = anchors::journey(t, h)?;
        rows.retain(|r| r.edge.anchor == key)
    }
    if current.iter().any(|e| e.relation != kind)
        || h.waiting.iter().any(|w| w.requested.relation == kind)
    {
        return None;
    }
    let named = candidates
        .iter()
        .any(|e| e.relation == kind && matches_request(t, e));
    let all = t.has(&[
        "repartition",
        "tout le monde",
        "qui fait quoi",
        "qui prend quoi",
        "qui apporte quoi",
        "chacun",
        "toutes les taches",
        "resume",
        "recapitule",
        "ensemble",
        "les deux",
        "en tout",
        "au total",
        "total",
        "ecart",
        "difference",
        "plus long",
        "plus court",
        "plus rapide",
        "plus lent",
        "plus lourd",
        "plus lourde",
        "plus leger",
    ]);
    if !named && !all {
        return None;
    }
    if kind == Kind::Duty
        && !t.has(&[
            "qui",
            "quoi",
            "charge",
            "responsable",
            "repartition",
            "taches",
            "apporte",
            "prend",
            "recapitule",
            "resume",
            "et",
            "dois",
        ])
    {
        return None;
    }
    let named_object = kind == Kind::Duty
        && candidates
            .iter()
            .any(|e| e.relation == kind && cues::mentions(t, &e.subject));
    let selected = |e: &Edge| {
        if named_object {
            cues::mentions(t, &e.subject)
        } else {
            !named || matches_request(t, e)
        }
    };
    rows.retain(|r| selected(&r.edge));
    let mut support = rows.clone();
    if cues::prior_question(t) {
        if !current.is_empty() || !named {
            return None;
        }
        rows = rows
            .iter()
            .map(|r| {
                let b = r.edge.replaces.as_ref()?;
                h.rows.iter().find(|old| &old.link(v) == b)
            })
            .collect::<Option<Vec<_>>>()?;
        support.extend(rows.iter().copied());
    }
    let inputs = current
        .iter()
        .filter(|e| selected(e))
        .chain(rows.iter().rev().map(|r| &r.edge))
        .collect::<Vec<_>>();
    if inputs.is_empty()
        || inputs
            .iter()
            .enumerate()
            .any(|(i, e)| inputs[..i].iter().any(|x| x.same_slot(e)))
    {
        return None;
    }
    let reply = project(t, kind, &inputs)?;
    let bindings = inputs.iter().map(|e| &e.subject).collect::<Vec<_>>();
    let paths = [Branch::new(
        bindings
            .iter()
            .map(|x| x.as_str())
            .collect::<Vec<_>>()
            .join(" + "),
        &reply,
    )
    .needs("dimension", inputs.iter().all(|e| e.relation == kind))
    .needs("live_or_historical", inputs.iter().all(|e| !e.withdrawn))];
    let proof = prove(&paths);
    (proof.certain.as_ref() == Some(&reply)).then(|| Answer {
        reply,
        support,
        operands: json!(inputs),
        proof,
    })
}

pub(super) fn read(v: &View<'_>, h: &Timeline) -> Option<Plan> {
    if let Some(p) = provisional(v, h) {
        return Some(p);
    }
    // A named but absent object is a failed lookup, not an elliptical
    // request for the most recent quantity or another person's duty.
    let t = &v.now;
    let active = |k| {
        h.live()
            .any(|r| r.edge.relation == k && event_cover(&v.prior[r.witness].act))
    };
    let unknown_product = active(Kind::PerUnit)
        && re(r"\bcombien (?:de|d) ([a-z]+)")
            .captures(&t.n)
            .is_some_and(|m| {
                !matches!(
                    &m[1],
                    "temps" | "minutes" | "jours" | "fois" | "personnes" | "kilometres"
                ) && !h.live().any(|r| cues::same(&r.edge.subject, &m[1]))
            });
    let unknown_duty = active(Kind::Duty)
        && t.has(&["qui", "quoi", "apporte", "prend"])
        && super::super::query::targets(t).iter().any(|x| {
            !matches!(
                *x,
                "apporte"
                    | "prend"
                    | "apportait"
                    | "apporter"
                    | "charge"
                    | "repartition"
                    | "responsable"
                    | "taches"
            ) && !h.live().any(|r| {
                r.edge.relation == Kind::Duty
                    && normal(&r.edge.subject).split_whitespace().any(|w| w == *x)
            })
        });
    if unknown_product || unknown_duty {
        let mut o = Outcome::hold(Verdicts::unresolved());
        o.reply = if unknown_product {
            "Je n’ai pas les quantités pour ce calcul."
        } else {
            "Tu ne m’as pas indiqué qui s’en charge."
        }
        .into();
        return finish(v, h, o, json!({"excluded":"unknown_argument"}));
    }
    let Answer {
        reply,
        support,
        operands,
        proof,
    } = answer(v, h, &v.now, &[])?;

    let o = Outcome::new(Mode::Read, "read_events", reply, proof).using(&support);
    finish(v, h, o, json!({"operands":operands}))
}

fn product<'a>(t: &Turn, rows: &[&'a Entry], current: &[Edge]) -> Option<Answer<'a>> {
    if !t.has(&[
        "combien", "nombre", "total", "tout", "ensemble", "font", "fait",
    ]) || t.has(&[
        "reste", "restent", "manque", "acheter", "besoin", "retire", "enleve", "perdu", "donne",
        "avant", "encore a", "ajoute", "prix", "coute", "moins", "plus",
    ]) {
        return None;
    }
    let edges = current
        .iter()
        .chain(rows.iter().map(|r| &r.edge))
        .collect::<Vec<_>>();
    let mut pairs = vec![];
    for per in edges.iter().filter(|e| e.relation == Kind::PerUnit) {
        for count in edges.iter().filter(|e| e.relation == Kind::Count) {
            if per.anchor != count.anchor
                || per.per.as_deref() != Some(normal(&count.subject).trim_end_matches('s'))
            {
                continue;
            }
            let named = cues::mentions(t, &per.subject);
            let unit = cues::mentions(t, &count.subject);
            let per_request = t.has(&["par", "chaque", "chacun", "chacune"]);
            if !named
                && !unit
                && !(t.has(&["en tout", "total", "ensemble"])
                    && t.terms.iter().all(|w| {
                        matches!(
                            w.as_str(),
                            "total"
                                | "tout"
                                | "fait"
                                | "ensemble"
                                | "alors"
                                | "donc"
                                | "donne"
                                | "combien"
                                | "font"
                                | "coup"
                        )
                    }))
            {
                continue;
            }
            if !named && unit && !per_request {
                continue;
            }
            if per_request && !unit && !t.has(&["chacun", "chacune"]) {
                continue;
            }
            let a = count.value.parse::<u32>().ok()?;
            let b = per.value.parse::<u32>().ok()?;
            let answer = if per_request {
                format!("{}.", display(per))
            } else {
                format!(
                    "{a} × {b}, ça fait {} {} en tout.",
                    a.checked_mul(b)?,
                    per.subject
                )
            };
            pairs.push((*per, *count, answer))
        }
    }
    let [(per, count, reply)] = pairs.as_slice() else {
        return None;
    };
    let proof = prove(&[
        Branch::new(format!("{} × {}", count.subject, per.subject), reply)
            .needs("distributive", per.per.is_some())
            .needs("active", !per.withdrawn && !count.withdrawn),
    ]);
    let support = rows
        .iter()
        .copied()
        .filter(|r| r.edge == **per || r.edge == **count)
        .collect::<Vec<_>>();

    (proof.certain.as_ref() == Some(reply)).then(|| Answer {
        reply: reply.clone(),
        support,
        operands: json!([per, count]),
        proof,
    })
}

// A query made during a clarification must respect the uncommitted domain.
// Project it once per surviving assignment. The question is unnecessary if
// all assignments induce the same observable answer.
fn provisional(v: &View<'_>, h: &Timeline) -> Option<Plan> {
    let t = &v.now;
    if cues::prior_question(t) {
        return None;
    }
    let mut rows = h.live().filter(|r| !r.edge.withdrawn).collect::<Vec<_>>();
    rows.reverse();
    let scope = rows.iter().map(|r| &r.edge).collect::<Vec<_>>();
    let kind = dimension(t, &scope, &[])?;
    if !matches!(kind, Kind::Duration | Kind::Duty) {
        return None;
    }
    rows.retain(|r| r.edge.relation == kind);
    if kind == Kind::Duration && rows.iter().any(|r| r.edge.anchor.is_some()) {
        let key = anchors::journey(t, h)?;
        rows.retain(|r| r.edge.anchor == key)
    }
    let edges = rows.iter().map(|r| &r.edge).collect::<Vec<_>>();
    let (index, worlds) = if let Some((index, worlds)) =
        frozen(v, h).filter(|(_, ws)| ws.iter().flatten().all(|e| e.relation == kind))
    {
        (index, worlds.to_vec())
    } else {
        let pending = h
            .waiting
            .iter()
            .rev()
            .find(|w| event_cover(&v.prior[w.index].act) && w.requested.relation == kind)?;
        let worlds = pending
            .domain
            .iter()
            .map(|b| {
                let mut e = rows.iter().find(|r| r.link(v) == *b)?.edge.clone();
                e.value.clone_from(&pending.requested.value);
                e.replaces = Some(b.clone());
                Some(vec![e])
            })
            .collect::<Option<Vec<_>>>()?;
        (pending.index, worlds)
    };
    let domain = source_rows(v, h, &worlds.iter().flatten().cloned().collect::<Vec<_>>());
    let named = edges.iter().any(|e| matches_request(t, e));
    if !named
        && !t.has(&[
            "qui fait quoi",
            "repartition",
            "ensemble",
            "total",
            "en tout",
            "difference",
            "ecart",
            "plus long",
            "plus rapide",
            "plus court",
            "plus lent",
        ])
    {
        return None;
    }
    let mut paths = vec![];
    for (i, world) in worlds.iter().enumerate() {
        let options = rows
            .iter()
            .map(|r| {
                world
                    .iter()
                    .find(|e| e.replaces.as_ref() == Some(&r.link(v)))
                    .unwrap_or(&r.edge)
            })
            .filter(|e| !named || matches_request(t, e))
            .collect::<Vec<_>>();
        let answer = project(t, kind, &options)?;
        paths.push(Branch::new(i, answer).needs(
            "pending_version",
            world.iter().all(|e| {
                domain
                    .iter()
                    .any(|r| e.replaces.as_ref() == Some(&r.link(v)))
            }),
        ));
    }
    let proof = prove(&paths);
    let mut o = if let Some(reply) = proof.certain.clone() {
        Outcome::new(Mode::Read, "common_answer", reply, proof).using(&rows)
    } else {
        let mut ask = Outcome::ask(v, &domain, proof);
        if worlds[0].len() > 1 {
            ask.reply = if let Some(e) = edges
                .iter()
                .find(|e| cues::mentions(t, &e.subject))
                .filter(|_| kind == Kind::Duration)
            {
                let values = worlds
                    .iter()
                    .filter_map(|world| {
                        world
                            .iter()
                            .find(|x| x.same_slot(e))
                            .map(|x| format!("{} min", x.value))
                    })
                    .collect::<Vec<_>>();
                format!(
                    "Pour {}, tu confirmes {} ?",
                    realize::article(&e.subject),
                    values.join(" ou ")
                )
            } else {
                alternatives(&worlds)
            };
        } else {
            ask.reply = format!(
                "La correction concerne {} ?",
                domain
                    .iter()
                    .map(|r| realize::article(&r.edge.subject))
                    .collect::<Vec<_>>()
                    .join(" ou ")
            );
        }
        ask
    };
    o.support.insert(index);
    finish(
        v,
        h,
        o,
        json!({"pending":&v.prior[index].id,"alternatives":worlds}),
    )
}
