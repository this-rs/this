use super::*;

fn topic(t: &Turn, h: &Timeline) -> Option<Kind> {
    if t.has(&[
        "qui chante",
        "au chant",
        "piano",
        "a la basse",
        "quel role",
        "quel instrument",
        "qui joue",
    ]) && h.live().any(|r| r.edge.relation == Kind::Role)
    {
        return Some(Kind::Role);
    }
    if t.has(&[
        "appartient",
        "proprietaire",
        "a qui est",
        "c est a qui",
        "est a qui",
    ]) {
        return Some(Kind::Owner);
    }
    if t.has(&[
        "quelle annee",
        "quelle epoque",
        "de quand",
        "en quelle annee",
    ]) {
        return Some(Kind::Year);
    }
    if t.has(&[
        "heure",
        "horaire",
        "a quelle heure",
        "heure de depart",
        "quelle heure",
        "heures",
        "minutes avant",
        "minutes apres",
    ]) {
        return Some(Kind::Clock);
    }
    if t.has(&["comment", "moyen de transport", "transport"])
        && t.has(&[
            "vais",
            "aller",
            "rends",
            "pars",
            "trajet",
            "transport",
            "deplace",
        ])
    {
        return Some(Kind::Route);
    }
    if t.has(&["ou", "quel endroit", "quelle ville"]) && !t.text.contains(" ou ") {
        return Some(Kind::Place);
    }
    if t.has(&[
        "qui a",
        "qui l a",
        "qui le garde",
        "qui la garde",
        "entre les mains",
        "chez qui",
    ]) {
        return Some(Kind::Holder);
    }
    cues::query_kind(t)
}
fn quoted(v: &View<'_>, row: &Entry) -> bool {
    let t = &v.prior[row.witness];
    t.act.starts_with("grounding_v9_")
}
fn sum(v: &View<'_>, h: &Timeline, table: &mut Table) {
    let t = &v.now;
    let fits = t.has(&[
        "supporte",
        "passe",
        "ca va",
        "ca tient",
        "trop lourd",
        "suffit",
        "peux",
        "limite",
        "depass",
        "assez",
    ]);
    if fits
        && !t.has(&[
            "charge",
            "poids",
            "deux",
            "ensemble",
            "porter",
            "supporte",
            "kilos",
            "kg",
            "lourd",
            "capacite",
            "limite",
            "sur",
            "transporter",
        ])
    {
        return;
    }
    if !fits && !t.has(&["total", "ensemble", "combien", "poids", "pese", "pesent"]) {
        return;
    }
    let weights = h
        .live()
        .filter(|r| r.edge.relation == Kind::Measure)
        .collect::<Vec<_>>();
    let limits = h
        .live()
        .filter(|r| r.edge.relation == Kind::Capacity)
        .collect::<Vec<_>>();
    if weights.is_empty() || weights.len() > 8 || fits && limits.len() != 1 {
        return;
    }
    if weights.len() > 1
        && weights.iter().any(|r| r.witness != weights[0].witness)
        && !t.has(&["ensemble", "tout", "total"])
    {
        return;
    }
    let mut i = Idea::new("measure", Mode::Read, Some(weights[0].witness), 13);
    let mut total = 0u32;
    for r in &weights {
        let Ok(value) = r.edge.value.parse::<u32>() else {
            return;
        };
        let Some(n) = total.checked_add(value) else {
            return;
        };
        total = n;
        i = i.via(r.witness);
    }
    i = i.slot("grams", total).slot(
        "terms",
        weights
            .iter()
            .map(|r| r.edge.value.as_str())
            .collect::<Vec<_>>()
            .join("+"),
    );
    if let [limit] = limits.as_slice() {
        if fits {
            i = i.via(limit.witness).slot("capacity", &limit.edge.value)
        }
    }
    table.add(i, vec![])
}
pub(super) fn propose(v: &View<'_>, h: &Timeline, table: &mut Table) {
    let t = &v.now;
    if h.rows.is_empty()
        || t.has(&[
            "pourquoi",
            "prouve",
            "preuve",
            "certitude",
            "vrai",
            "et si",
            "suppose",
            "d apres",
            "disait",
            "dans le texte",
            "selon",
        ])
    {
        return;
    }
    let eligible = h.live().any(|r| quoted(v, r));
    let old = cues::prior_question(t);
    if eligible {
        sum(v, h, table)
    }
    let mut kind = topic(t, h);
    // Keep an explicit present observation available alongside an intention.
    // In the absence of an observation, recall only the qualified relation.
    let available = |k| h.live().any(|r| r.edge.relation == k && !r.edge.withdrawn);
    match kind {
        Some(Kind::Place)
            if available(Kind::EventPlace)
                && (!available(Kind::Place) || t.has(&["etait", "prise", "pris", "a eu lieu"])) =>
        {
            kind = Some(Kind::EventPlace)
        }
        Some(Kind::Colour)
            if available(Kind::PlannedColour)
                && (!available(Kind::Colour)
                    || t.has(&[
                        "prevu", "prevue", "choisi", "choisie", "pars sur", "projet", "peindre",
                        "sera",
                    ])) =>
        {
            kind = Some(Kind::PlannedColour)
        }
        _ => {}
    }
    // Questions on a new explicit argument must not acquire the last
    // value of a different role merely because it was in focus.
    if kind == Some(Kind::Role)
        && !t.has(&[
            "quel role",
            "quel instrument",
            "qui joue quoi",
            "qui fait quoi",
        ])
        && !h.live().any(|row| {
            row.edge.relation == Kind::Role
                && (cues::mentions(t, &row.edge.value)
                    || t.has(&["chante"]) && normal(&row.edge.value) == "le chant"
                    || cues::mentions(t, &row.edge.subject))
        })
    {
        return;
    }
    let latest = v
        .prior
        .iter()
        .filter(|t| t.act.starts_with("grounding_v9_"))
        .find_map(|p| {
            let target = p.target.as_ref()?;
            h.rows
                .iter()
                .find(|r| &v.prior[r.witness].id == target && r.link(v).key == p.key)
        });
    if kind.is_none() && (old || t.n.starts_with("et ")) {
        if let Some(entry) = latest {
            if h.live().any(|r| {
                r.edge.relation == entry.edge.relation && cues::mentions(t, &r.edge.subject)
            }) {
                kind = Some(entry.edge.relation);
            }
        }
    }
    if kind.is_none() && old {
        kind = latest.map(|entry| entry.edge.relation)
    }
    if old
        && h.rows.iter().any(|r| {
            contradiction(v, &r.edge)
                && (kind == Some(r.edge.relation) || cues::mentions(t, &r.edge.subject))
        })
    {
        table.add(Idea::new("contest", Mode::Abstain, None, 16), vec![]);
        return;
    }
    if !eligible {
        return;
    }
    let summary = t.has(&[
        "resume",
        "recap",
        "recapitule",
        "legende",
        "annoncer",
        "presente",
        "qui fait quoi",
        "qui joue quoi",
        "rappelle moi tout",
        "recapituler",
        "petit mot",
    ]);
    if summary {
        let mut i = Idea::new("summarize", Mode::Read, None, 14);
        let mut scoped = vec![];
        for r in h
            .live()
            .filter(|r| quoted(v, r) && !r.edge.withdrawn && !contradiction(v, &r.edge))
        {
            if t.has(&["qui joue", "qui chante", "qui fait quoi"]) && r.edge.relation != Kind::Role
            {
                continue;
            }
            scoped.push(surface::describe(&r.edge));
            i = i.via(r.witness);
        }
        if (2..=6).contains(&scoped.len()) {
            table.add(i.slot("summary", scoped.join(", ")), vec![]);
            return;
        }
    }
    let Some(kind) = kind else { return };
    let mut rows = h
        .live()
        .filter(|e| e.edge.relation == kind && !e.edge.withdrawn)
        .collect::<Vec<_>>();
    if kind == Kind::Holder
        && h.waiting.iter().any(|p| {
            p.requested.relation == Kind::Holder
                && h.live()
                    .any(|r| p.domain.contains(&r.link(v)) && cues::mentions(t, &r.edge.subject))
        })
    {
        table.add(Idea::new("ask_scope", Mode::Ask, None, 16), vec![]);
        return;
    }
    if rows.is_empty() {
        return;
    }
    if !rows.iter().any(|r| quoted(v, r)) && !matches!(kind, Kind::Owner | Kind::Holder) {
        return;
    }
    if kind == Kind::Clock
        && (collect::unseen_event(t, &rows)
            || t.has(&[
                "il est quelle heure",
                "quelle heure est il",
                "heure actuelle",
                "quelle heure il est",
            ]))
    {
        table.add(Idea::new("unknown_event", Mode::Abstain, None, 16), vec![]);
        return;
    }
    if rows.len() > 12 {
        table.add(Idea::new("ask_scope", Mode::Ask, None, 15), vec![]);
        return;
    }
    let by_name = rows.iter().any(|r| cues::mentions(t, &r.edge.subject));
    let role = kind == Kind::Role && rows.iter().any(|r| cues::mentions(t, &r.edge.value));
    if matches!(
        kind,
        Kind::Place
            | Kind::EventPlace
            | Kind::Name
            | Kind::Colour
            | Kind::PlannedColour
            | Kind::Holder
            | Kind::Owner
    ) && !by_name
        && !old
        && re(r"(?i)\b(?:mon|ma|mes|le|la|les|notre) [\p{L}’'-]+").is_match(&t.text)
        && !t.has(&[
            "la couleur",
            "le nom",
            "le prenom",
            "le lieu",
            "le proprietaire",
            "la destination",
            "la ville",
            "la date",
        ])
    {
        // A single visible entity is not a licence to change the subject.
        return;
    }
    let mut forms = vec![];
    for r in rows.drain(..) {
        let e = &r.edge;
        let mut i = r.bind(v, Idea::new("access_event", Mode::Read, Some(r.witness), 3));
        if contradiction(v, e)
            || (by_name && !cues::mentions(t, &e.subject))
            || (role && !cues::mentions(t, &e.value))
        {
            forms.push(i.slot("incompatible", "different_or_contested"));
            continue;
        }
        if let Some(target) = latest {
            if target.witness == r.witness && target.key == r.key && old {
                i = i.signal("follow", 3)
            }
        }
        let answer = if old && !t.has(&["minutes avant", "minutes apres"]) {
            let initial = t.has(&[
                "tout debut",
                "origine",
                "initial",
                "initialement",
                "au depart",
                "au debut",
                "a la base",
                "premier",
                "premiere",
            ]);
            let Some(past) =
                join::earlier(v, h, r, initial).filter(|past| past.witness != r.witness)
            else {
                forms.push(i.slot("incompatible", "no_predecessor"));
                continue;
            };
            if contradiction(v, &past.edge) {
                forms.push(i.slot("incompatible", "contested"));
                continue;
            }
            i = i
                .via(past.witness)
                .slot("predecessor", &v.prior[past.witness].id)
                .slot("past", "true");
            surface::describe(&past.edge)
        } else if kind == Kind::Clock
            && t.has(&["avant", "apres", "avance", "plus tot", "plus tard"])
        {
            let (Some(a), Some(b)) = (agenda::wall(&e.value), agenda::duration(&t.text)) else {
                continue;
            };
            let add = t.has(&["apres", "plus tard"]);
            let mins = if add {
                a.checked_add(b)
            } else {
                a.checked_sub(b)
            };
            let Some(mins) = mins.filter(|&x| x < 1440) else {
                continue;
            };
            i = i
                .slot("offset_minutes", b)
                .slot("direction", if add { "after" } else { "before" });
            format!(
                "{} minutes {} {}, ça fait {}",
                b,
                if add { "après" } else { "avant" },
                e.value,
                agenda::hm(mins)
            )
        } else {
            surface::describe(e)
        };
        forms.push(i.slot("answer", answer))
    }
    if forms.iter().any(|i| i.get("incompatible").is_none()) {
        table.add(
            Idea::new("read_event", Mode::Read, None, 10)
                .signal("typed_query", 4)
                .slot("variable", "relation"),
            forms,
        );
    } else if old {
        table.add(Idea::new("missing_prior", Mode::Abstain, None, 15), vec![])
    }
}
