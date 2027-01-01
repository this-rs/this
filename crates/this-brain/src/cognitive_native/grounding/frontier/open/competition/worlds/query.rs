use super::*;

// Retrieve arguments, never substitute a recent subject for an explicit
// but absent one. Scope comparison is independent of the value sought.
pub(super) fn targets(t: &Turn) -> Vec<&str> {
    re(r"\b(?:du|des|le|la|les|l|ma|mon|mes|son|sa|ses|notre|nos|ce|cette|ces) ([a-z0-9'-]+)")
        .captures_iter(&t.n)
        .filter_map(|m| {
            let name = m.get(1)?.as_str();
            (!matches!(
                name,
                "annee"
                    | "epoque"
                    | "date"
                    | "heure"
                    | "horaire"
                    | "poids"
                    | "masse"
                    | "total"
                    | "plus"
                    | "difference"
                    | "ecart"
                    | "instrument"
                    | "role"
                    | "couleur"
                    | "jour"
                    | "depart"
                    | "arrivee"
                    | "debut"
                    | "origine"
                    | "fait"
                    | "lieu"
                    | "moment"
                    | "fois"
                    | "place"
                    | "est"
                    | "sont"
                    | "passe"
                    | "choix"
                    | "changement"
            ))
            .then_some(name)
        })
        .collect()
}

pub(super) fn outside_names(t: &Turn, satisfies: impl Fn(&str) -> bool) -> bool {
    let proper = re(r"(?:\s|^)(\p{Lu}[\p{L}’-]+)");
    let found = proper.captures_iter(&t.text).any(|m| {
        let name = m.get(1).unwrap();
        (name.start() > 0 || t.n.starts_with(&format!("{} joue ", normal(name.as_str()))))
            && !matches!(
                normal(name.as_str()).as_str(),
                "le" | "la"
                    | "les"
                    | "mon"
                    | "ma"
                    | "et"
                    | "tu"
                    | "pour"
                    | "en"
                    | "au"
                    | "de"
                    | "je"
                    | "moi"
                    | "quel"
                    | "quelle"
                    | "donc"
                    | "finalement"
                    | "sur"
            )
            && !satisfies(name.as_str())
    });
    found
}

// A named argument or an extra qualifier is a constraint even when no
// journal entry was found for it. In particular "X de Y" is not just X.
pub(super) fn outside(t: &Turn, rows: &[&Entry]) -> bool {
    let satisfies = |x: &str| {
        rows.iter().any(|r| {
            cues::same(&r.edge.subject, x)
                || selected(t, r)
                    && normal(&r.edge.subject)
                        .split_whitespace()
                        .any(|w| w == normal(x))
        })
    };
    if targets(t).iter().any(|x| !satisfies(x)) {
        return true;
    }
    if outside_names(t, satisfies) {
        return true;
    }
    for c in re(r"\b(?:le|du|la|les|mon|ma|mes|son|sa|notre|l) ([a-z0-9]+) ([a-z0-9]+)")
        .captures_iter(&t.n)
    {
        let s = &c[1];
        if satisfies(s)
            && !matches!(
                &c[2],
                "est"
                    | "a"
                    | "etait"
                    | "avait"
                    | "part"
                    | "pese"
                    | "pesait"
                    | "pesent"
                    | "pesaient"
                    | "fait"
                    | "ou"
                    | "et"
                    | "ensemble"
                    | "reunis"
                    | "en"
                    | "au"
                    | "maintenant"
                    | "actuellement"
                    | "deja"
                    | "plutot"
                    | "date"
                    | "datait"
                    | "finalement"
                    | "auparavant"
                    | "avant"
                    | "apres"
                    | "initialement"
                    | "c"
                    | "je"
                    | "decolle"
                    | "sera"
                    | "aussi"
                    | "pour"
                    | "doit"
                    | "devait"
                    | "combien"
                    | "quel"
                    | "quelle"
            )
            && !satisfies(&c[2])
        {
            return true;
        }
    }
    false
}
fn query_kind(t: &Turn, h: &Timeline) -> Option<Kind> {
    if t.has(&[
        "plus lourd",
        "plus lourde",
        "plus leger",
        "plus legere",
        "pese",
        "pesent",
        "pesait",
        "pesaient",
        "poids",
        "masse",
        "kilogrammes",
        "kilos",
        "kg",
    ]) && !t.has(&[
        "peux", "limite", "supporte", "suffit", "tient", "porter", "depasse",
    ]) {
        return Some(Kind::Measure);
    }
    if t.has(&[
        "quel instrument",
        "de quel instrument",
        "joue de quoi",
        "joue quoi",
        "quel role",
    ]) {
        return Some(Kind::Role);
    }
    match read::topic(t, h)? {
        Kind::Year => Some(Kind::Year),
        Kind::Colour
            if t.has(&[
                "sera", "seront", "prevu", "prevue", "choisi", "choisie", "projet", "peindre",
                "pars sur",
            ]) =>
        {
            Some(Kind::PlannedColour)
        }
        Kind::Colour
            if h.rows
                .iter()
                .any(|r| r.edge.relation == Kind::PlannedColour) =>
        {
            Some(Kind::Colour)
        }
        Kind::Clock if t.has(&["heure", "horaire"]) => Some(Kind::Clock),
        _ => None,
    }
}
fn effect(e: &Edge) -> Option<String> {
    match e.relation {
        Kind::Measure => Some(surface::mass(e.value.parse().ok()?)),
        _ => Some(e.value.clone()),
    }
}
fn describe(e: &Edge) -> String {
    if e.relation == Kind::PlannedColour {
        return format!(
            "{} devrait être {}",
            cap(&realize::article(&e.subject)),
            e.value
        );
    }
    surface::describe(e)
}
fn cancelled(v: &View<'_>, r: &Entry) -> Option<usize> {
    if r.edge.relation != Kind::Clock {
        return None;
    }
    v.prior
        .iter()
        .take(r.witness)
        .enumerate()
        .find_map(|(i, t)| {
            (!t.question
                && !blocked(t)
                && !qualified(t)
                && !t.has(&["pas", "ne", "jamais", "peut etre", "si"])
                && t.has(&["est annule", "est annulee", "a ete annule", "a ete annulee"])
                && fragments::pieces(&t.text).is_some_and(|parts| {
                    parts.iter().any(|p| {
                        let Some((head, _)) = p
                            .turn
                            .n
                            .split_once(" est annule")
                            .or_else(|| p.turn.n.split_once(" a ete annule"))
                        else {
                            return false;
                        };
                        cues::same(head, &r.edge.subject)
                    })
                }))
            .then_some(i)
        })
}
fn original<'a>(v: &View<'_>, h: &'a Timeline, r: &'a Entry) -> Option<&'a Entry> {
    let initial = v.now.has(&[
        "tout debut",
        "origine",
        "initial",
        "initialement",
        "au depart",
        "au debut",
        "a la base",
    ]);
    join::earlier(v, h, r, initial).filter(|p| {
        p.witness != r.witness
            && p.edge.same_slot(&r.edge)
            && !p.edge.withdrawn
            && !contradiction(v, &p.edge)
    })
}
pub(super) fn read(v: &View<'_>, h: &Timeline, coverage: bool) -> Option<Outcome> {
    let t = &v.now;
    if t.has(&[
        "prouve",
        "pourquoi",
        "selon",
        "suppose",
        "d apres",
        "disait",
        "faudrait",
        "combien de temps",
        "dans combien",
        "avant de",
        "moins lourd",
        "minutes",
        "avance",
        "retard",
        "duree",
        "quelle heure est il",
        "heure actuelle",
    ]) {
        return None;
    }
    // A generic quantity question is not evidence that the unit is mass.
    if t.has(&["combien", "total"])
        && t.has(&[
            "prix", "coute", "coutent", "euros", "litres", "metres", "longueur", "distance", "km",
        ])
        && h.live().any(|r| r.edge.relation == Kind::Measure)
    {
        // A separate dimension with its own observations belongs to the
        // typed computation path, including its dependency receipt.
        if entities::predicate_for(t).is_some_and(|predicate| {
            v.memory
                .obs
                .iter()
                .any(|(_, p, live)| *live && p.predicate == predicate)
        }) {
            return None;
        }
        return Some(Outcome::hold(Verdicts::unresolved()));
    }
    let k = query_kind(t, h)?;
    // Asking for the distribution is a joint read. The summary lens
    // enumerates the actors, whereas a single-role query chooses one.
    if coverage && k == Kind::Role && t.has(&["qui joue quoi", "qui fait quoi"]) {
        return None;
    }
    if matches!(k, Kind::Colour | Kind::PlannedColour)
        && !h.rows.iter().any(|r| {
            r.edge.relation == Kind::PlannedColour
                && (v.prior[r.witness].act.starts_with("grounding_v10_")
                    || coverage && v.prior[r.witness].act.starts_with("grounding_v11_"))
        })
    {
        return None;
    }
    if k == Kind::Measure
        && t.has(&["poids"])
        && t.has(&["devrais", "dois", "conseil", "sante", "perdre"])
    {
        return None;
    }
    let rows: Vec<_> = h
        .live()
        .filter(|r| r.edge.relation == k && !r.edge.withdrawn)
        .collect();
    if rows.is_empty() {
        return None;
    }
    if !rows.iter().any(|r| joint_episode(&v.prior[r.witness].act))
        && !h
            .rows
            .iter()
            .any(|r| r.edge.relation == Kind::PlannedColour)
    {
        return None;
    }
    let names = targets(t);
    let explicit = rows.iter().any(|r| selected(t, r));
    let old = cues::prior_question(t);
    let gap = k == Kind::Measure && t.has(&["difference", "ecart"]);
    let order =
        k == Kind::Measure && t.has(&["plus lourd", "plus lourde", "plus leger", "plus legere"]);
    let sum = k == Kind::Measure
        && t.has(&["total", "ensemble", "pesent", "en tout", "cumule", "reunis"]);
    let aggregate = sum || gap || order;
    let operation = if gap {
        "difference_effect"
    } else if order {
        "order_effect"
    } else if sum {
        "sum_effect"
    } else {
        "read_effect"
    };
    if rows.len() > prove::MAX {
        return Some(Outcome::hold(Verdicts::unresolved()));
    }
    if k == Kind::Clock
        && !rows.iter().any(|r| cancelled(v, r).is_some())
        && !h.waiting.iter().any(|p| p.requested.relation == k)
    {
        return None;
    }
    let unknown = outside(t, &rows);
    let actor = k == Kind::Role
        && (t.has(&["je", "moi", "j"]) || re(r"\s\p{Lu}[\p{L}’-]+").is_match(&t.text));
    let named = explicit || !names.is_empty() || actor;
    let active = |r: &&Entry| !unknown && (!named || selected(t, r)) && !contradiction(v, &r.edge);
    let pending = h
        .waiting
        .iter()
        .filter(|p| p.requested.relation == k)
        .collect::<Vec<_>>();
    if pending.len() > 1 {
        return Some(Outcome::hold(Verdicts::unresolved()));
    }
    let mut support = vec![];
    let mut branches = vec![];
    let mut chosen = vec![];
    let mut causes = BTreeSet::new();
    if k == Kind::Measure && rows.iter().any(|r| r.edge.value.parse::<u32>().is_err()) {
        return Some(Outcome::hold(Verdicts::unresolved()));
    }
    let mut changes = vec![None];
    if let Some(p) = pending.first() {
        causes.insert(p.index);
        changes = rows
            .iter()
            .copied()
            .filter(|r| p.domain.contains(&r.link(v)))
            .map(Some)
            .collect();
        if changes.len() != p.domain.len() {
            return Some(Outcome::hold(Verdicts::unresolved()));
        }
    }
    for change in changes {
        let mut total = 0u32;
        let mut terms = vec![];
        let mut quantities = vec![];
        for r in &rows {
            let value = if let Some(source) = change.filter(|changed| changed.link(v) == r.link(v))
            {
                let p = pending[0];
                support.push(source);
                if old { &r.edge } else { &p.requested }
            } else if old && cancelled(v, r).is_none() {
                if let Some(prev) = original(v, h, r) {
                    support.push(prev);
                    &prev.edge
                } else if active(r) {
                    return Some(Outcome::hold(Verdicts::unresolved()).using(&[r]));
                } else {
                    &r.edge
                }
            } else {
                &r.edge
            };
            if active(r) {
                support.push(*r)
            }
            if aggregate {
                if active(r) {
                    let q = value.value.parse::<u32>().ok()?;
                    quantities.push((q, &r.edge.subject));
                    total = total.checked_add(q)?;
                    terms.push(format!("{}={}", r.edge.subject, value.value));
                }
                continue;
            }
            let cancel = cancelled(v, r);
            causes.extend(cancel);
            let result = if cancel.is_some() && !old {
                "cancelled".to_owned()
            } else {
                effect(value)?
            };
            branches.push(
                Branch::new(
                    format!("{}@{}#{}", r.edge.subject, r.witness, r.key),
                    result,
                )
                .needs("subject", active(r))
                .needs("live", r.live && !r.edge.withdrawn),
            );
            chosen.push((*r, value));
        }
        if aggregate {
            let answer = if gap || order {
                let [(a, x), (b, y)] = quantities.as_slice() else {
                    return Some(Outcome::hold(Verdicts::unresolved()));
                };
                if gap {
                    surface::mass(a.abs_diff(*b))
                } else if a == b {
                    "equal".to_string()
                } else if (a > b) != t.has(&["plus leger", "plus legere"]) {
                    realize::article(x)
                } else {
                    realize::article(y)
                }
            } else {
                surface::mass(total)
            };
            branches.push(
                Branch::new(terms.join("+"), answer)
                    .needs("nonempty", !terms.is_empty())
                    .needs("coverage", !unknown),
            );
        }
    }
    let proof = prove(&branches);
    let focus = if !aggregate && proof.certain.is_some() && proof.possible.len() == 1 {
        Some(chosen[proof.possible[0]].0.link(v))
    } else {
        None
    };
    let mut out = if let Some(answer) = proof.certain.clone() {
        let reply = if gap {
            format!("La différence est de {answer}.")
        } else if order {
            if answer == "equal" {
                "Ils ont le même poids.".to_owned()
            } else {
                format!("C’est {answer}.")
            }
        } else if sum {
            format!("Ça fait {answer} en tout.")
        } else if answer == "cancelled" {
            "Ce départ a été annulé.".to_string()
        } else if old {
            format!("Avant, c’était {answer}.")
        } else if proof.possible.len() > 1 {
            format!("Dans tous les cas, c’est {answer}.")
        } else {
            let (r, e) = chosen[*proof.possible.first()?];
            let mut row = e.clone();
            row.subject.clone_from(&r.edge.subject);
            format!("{}.", describe(&row))
        };
        Outcome::new(Mode::Read, operation, reply, proof).using(&support)
    } else if proof.possible.len() > 1 {
        let ask: Vec<_> = if let Some(p) = pending.first() {
            rows.iter()
                .copied()
                .filter(|r| p.domain.contains(&r.link(v)))
                .collect()
        } else {
            proof.possible.iter().map(|&i| chosen[i].0).collect()
        };
        Outcome::ask(v, &ask, proof)
    } else {
        let mut hold = Outcome::hold(proof);
        hold.reply = match k {
            Kind::Measure => "Je n’ai pas de poids confirmé pour cet objet.",
            Kind::Year => "Je n’ai pas d’année confirmée pour cet élément.",
            Kind::Role => "Je ne sais pas quel rôle tient cette personne.",
            _ => "Je n’ai pas cette information pour ce que tu demandes.",
        }
        .into();
        hold
    };
    out.focus = focus;
    out.support.extend(causes);
    Some(out)
}
