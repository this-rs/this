use super::*;

// Incomplete assertions retain the source independently of their missing
// argument. The replacement and the old value can occur in either order.
pub(super) struct Edit {
    pub(super) kind: Kind,
    pub(super) value: String,
    pub(super) span: [usize; 2],
    pub(super) previous: Option<String>,
    pub(super) source: Option<usize>,
    pub(super) constraint: Option<Vec<reference::Binding>>,
}
impl Edit {
    fn new(kind: Kind, value: &str, span: [usize; 2]) -> Self {
        Self {
            kind,
            value: value.to_owned(),
            span,
            previous: None,
            source: None,
            constraint: None,
        }
    }
    fn accepts(&self, row: &Entry) -> bool {
        row.edge.relation == self.kind
            || (self.kind == Kind::Holder
                && matches!(row.edge.relation, Kind::Place | Kind::Recipient))
    }
}
pub(super) fn resume(v: &View<'_>, h: &Timeline) -> Option<Edit> {
    let s = re(r"^(?:pour |c est |je parlais de |je parle de |concernant )").replace(&v.now.n, "");
    let s = s.strip_suffix(" merci").unwrap_or(&s);
    for pending in h.waiting.iter().rev() {
        if !joint_episode(&v.prior[pending.index].act) {
            continue;
        }
        let domain: Vec<_> = h
            .live()
            .filter(|r| pending.domain.contains(&r.link(v)) && cues::same(&r.edge.subject, s))
            .map(|r| r.link(v))
            .collect();
        if domain.len() != 1 {
            continue;
        }
        let e = &pending.requested;
        let mut edit = Edit::new(e.relation, &e.value, e.span);
        edit.source = Some(pending.index);
        edit.constraint = Some(domain);
        return Some(edit);
    }
    None
}

pub(super) fn edits(v: &View<'_>, h: &Timeline, pieces: &[fragments::Piece]) -> Vec<Edit> {
    let t = &v.now;
    if let Some(q) = resume(v, h) {
        return vec![q];
    }
    let mut list = vec![];
    let active = |k| h.live().any(|r| r.edge.relation == k);
    if t.has(&["pas", "ne", "jamais", "plus"])
        && (cues::holder(t).is_some() || t.has(&["l ai", "l a"]))
    {
        return list;
    }
    if let Some(name)=cues::holder(t).filter(|_|!t.has(&["pas","jamais","plus"])){
        list.push(Edit::new(Kind::Holder,name,[0,t.text.len()]));
    }else if let Some(m)=re(r"(?i)\bl['’](?:ai|a) (?:pass[ée]e?|donn[ée]e?|remis[e]?|pr[êe]t[ée]e?|confi[ée]e?) à ([\p{L}’'-]+)").captures(&t.text){
        if cues::is_name(&m[1]){list.push(Edit::new(Kind::Holder,&m[1],[m.get(0).unwrap().start(),m.get(0).unwrap().end()]))}
    }
    if let Some(pair) =
        re(r"\b((?:1[0-9]|20)\d{2})\s+(?:et pas|au lieu de|plutôt que)\s+((?:1[0-9]|20)\d{2})\b")
            .captures(&t.text)
    {
        let range = pair.get(0).unwrap();
        let mut item = Edit::new(Kind::Year, &pair[1], [range.start(), range.end()]);
        item.previous = Some(pair[2].to_owned());
        list.push(item)
    }
    let repair = cues::repair(t)
        || t.has(&[
            "en fait",
            "finalement",
            "je corrige",
            "trompe",
            "trompee",
            "mal lu",
            "a la place",
            "en realite",
            "maintenant",
            "desormais",
            "plutot",
            "au final",
            "changement",
            "en verifiant",
            "erreur",
            "rectifie",
            "c est bien",
            "j ai choisi",
        ]);
    for x in pieces {
        if x.turn.has(&[
            "pas",
            "plus",
            "jamais",
            "ou",
            "aucun",
            "annule",
            "annulee",
            "ni",
            "ignore",
            "exemple",
            "disait",
            "annulation",
        ]) {
            continue;
        }
        let s = tidy(&x.turn.text);
        let span = [x.lo, x.hi];
        let anchor = x.turn.has(&[
            "depart", "arrivee", "heure", "horaire", "decolle", "part", "change", "prevu",
            "avance", "repousse", "reporte", "decale",
        ]);
        if active(Kind::Clock)
            && (repair
                || anchor
                || h.waiting
                    .iter()
                    .any(|w| w.requested.relation == Kind::Clock))
        {
            if let Some(clock) = collect::time(s) {
                if anchor || x.turn.n.split_whitespace().count() <= 6 {
                    list.push(Edit::new(Kind::Clock, &clock, span))
                }
            }
        }
        if active(Kind::Route)
            && (repair
                || x.turn.has(&[
                    "ce sera",
                    "je prends",
                    "je prendrai",
                    "je vais prendre",
                    "j y vais",
                ]))
        {
            if let Some(m)=re(r"(?i)\b(?:le |en |à )(bus|train|v[ée]lo|voiture|m[ée]tro|tram|pied|avion|taxi|bateau|trottinette|moto|car)\b").captures(s){
                let a=match normal(&m[1]).as_str(){"velo"|"pied"|"moto"|"trottinette"=>"à",_=>"en"};
                list.push(Edit::new(Kind::Route,&format!("{} {}",a,&m[1]),span))
            }
        }
        let planned = active(Kind::PlannedColour);
        let colour = if planned
            && (x.turn.has(&[
                "choisi", "prends", "sera", "retenu", "opte", "pars sur", "prevois",
            ]) || !active(Kind::Colour))
        {
            Kind::PlannedColour
        } else {
            Kind::Colour
        };
        if active(colour)
            && repair
            && !re(r"(?i)\b(?:la|le|ma|mon|les|une?) [\p{L}’-]+ (?:est|sera|sont|seront)\b")
                .is_match(s)
            && (x.turn.has(&[
                "choisi",
                "prends",
                "sera",
                "plutot",
                "finalement",
                "retenu",
                "change",
                "opte",
                "pars sur",
                "corrige",
            ]) || x.turn.n.split_whitespace().count() <= 3)
        {
            if let Some(c) = cues::colour(s) {
                if !h
                    .live()
                    .any(|r| r.edge.relation == colour && normal(&r.edge.value) == normal(c))
                {
                    list.push(Edit::new(colour, c, span))
                }
            }
        }
        if active(Kind::Place)
            && repair
            && (x.turn.has(&[
                "retrouve",
                "rejoint",
                "lieu",
                "a la place",
                "rendez vous",
                "finalement",
                "plutot",
                "c est",
            ]) || x.turn.n.split_whitespace().count() <= 4)
        {
            if let Some(place) = collect::place(s) {
                list.push(Edit::new(Kind::Place, &place, span))
            }
        }
    }
    list
}

fn bind(v: &View<'_>, h: &Timeline, patch: &Edit, table: &mut Table) {
    let Some(local) = (if patch.source.is_some() {
        Some(v.now.text.as_str())
    } else {
        v.now.text.get(patch.span[0]..patch.span[1])
    }) else {
        return;
    };
    let part = Turn::new(local, "", "");
    let mut targets: Vec<&Entry> = vec![];
    for r in h.live().filter(|r| !r.edge.withdrawn && patch.accepts(r)) {
        // A holder candidate is an object, not one candidate per attribute.
        if let Some(i) = targets
            .iter()
            .position(|q| cues::same(&q.edge.subject, &r.edge.subject))
        {
            if r.edge.relation == Kind::Holder {
                targets[i] = r
            }
            continue;
        }
        targets.push(r)
    }
    if targets.is_empty() {
        return;
    }
    if targets.len() > 12 {
        table.add(Idea::new("ask_scope", Mode::Ask, None, 15), vec![]);
        return;
    }
    if patch.kind == Kind::Clock && collect::unseen_event(&part, &targets) {
        table.add(Idea::new("unknown_event", Mode::Abstain, None, 16), vec![]);
        return;
    }
    let named = targets
        .iter()
        .any(|r| cues::mentions(&part, &r.edge.subject));
    let mut forms = vec![];
    for row in targets {
        let mut candidate = row
            .bind(
                v,
                Idea::new("edit_event", Mode::Revise, Some(row.witness), 3),
            )
            .slot("span_start", patch.span[0])
            .slot("span_end", patch.span[1])
            .slot("new_value", &patch.value)
            .slot("relation", format!("{:?}", patch.kind));
        let allowed = patch
            .constraint
            .as_ref()
            .is_none_or(|d| d.contains(&row.link(v)));
        let same = patch
            .previous
            .as_ref()
            .is_none_or(|previous| normal(&row.edge.value) == normal(previous));
        let mentioned = cues::mentions(&part, &row.edge.subject);
        if contradiction(v, &row.edge) && (mentioned || !named) {
            table.add(
                Idea::new("contest", Mode::Abstain, Some(row.witness), 16),
                vec![],
            );
            return;
        }
        if !allowed || !same || (named && !mentioned) {
            forms.push(candidate.slot("incompatible", "other_event"));
            continue;
        }
        if mentioned {
            candidate = candidate.signal("explicit_subject", 5)
        }
        if patch.previous.is_some() {
            candidate = candidate.signal("old_value", 5)
        }
        let mut e = Edge::new(&row.edge.subject, patch.kind, &patch.value, patch.span);
        if patch.kind == row.edge.relation {
            e.replaces = Some(row.link(v))
        }
        if let Some(source) = patch.source {
            candidate = candidate.via(source).signal("answer_to", 6);
            e.source = Some(v.prior[source].id.clone())
        }
        let pr = Projection {
            edges: vec![e],
            ..Default::default()
        };
        forms.push(table.attach(candidate, pr));
    }
    if forms.iter().all(|i| i.get("incompatible").is_some()) {
        return;
    }
    let parent = Idea::new("attach_event", Mode::Revise, None, 9)
        .slot("variable", "relation")
        .signal("typed_change", 4)
        .slot("relation", format!("{:?}", patch.kind));
    table.add(parent, forms)
}

fn complete(v: &View<'_>, h: &Timeline, mut edges: Vec<Edge>, table: &mut Table) {
    if edges.is_empty() || edges.len() > 8 {
        return;
    }
    let mut support = BTreeSet::new();
    for index in 0..edges.len() {
        if edges[..index].iter().any(|e| e.same_slot(&edges[index])) {
            table.add(Idea::new("ask_scope", Mode::Ask, None, 15), vec![]);
            return;
        }
        let edge = &mut edges[index];
        // Refer the possessive back to the speaker's own entity. No owner
        // is inferred from proximity to a third party in this sentence.
        if matches!(
            normal(&edge.subject).as_str(),
            "le mien" | "la mienne" | "les miens" | "les miennes"
        ) {
            let owns: Vec<_> = h
                .live()
                .filter(|r| {
                    r.edge.relation == edge.relation
                        && matches!(
                            normal(&r.edge.subject).split_whitespace().next(),
                            Some("mon" | "ma" | "mes")
                        )
                })
                .collect();
            let [owner] = owns.as_slice() else {
                table.add(Idea::new("ask_scope", Mode::Ask, None, 15), vec![]);
                return;
            };
            edge.subject.clone_from(&owner.edge.subject)
        }
        let old = h
            .live()
            .filter(|r| r.edge.same_slot(edge))
            .collect::<Vec<_>>();
        if old.len() > 1 {
            table.add(Idea::new("ask_scope", Mode::Ask, None, 15), vec![]);
            return;
        }
        if let Some(row) = old.first() {
            if contradiction(v, &row.edge) {
                table.add(
                    Idea::new("contest", Mode::Abstain, Some(row.witness), 16),
                    vec![],
                );
                return;
            }
            edge.replaces = Some(row.link(v));
            support.insert(row.witness);
        }
    }
    let mode = if support.is_empty() {
        Mode::Tell
    } else {
        Mode::Revise
    };
    let mut joint = Idea::new("join_facets", mode, support.first().copied(), 7)
        .slot("arity", edges.len())
        .signal("asserted", 4);
    for &w in &support {
        joint = joint.via(w)
    }
    if !support.is_empty() {
        joint = joint.signal("known_event", 4)
    }
    if edges.len() > 1 {
        joint = joint.signal("joint", 3)
    }
    let i = table.attach(
        joint,
        Projection {
            edges,
            ..Default::default()
        },
    );
    table.add(i, vec![])
}

pub(super) fn propose(v: &View<'_>, h: &Timeline, table: &mut Table) {
    let t = &v.now;
    let Some(parts) = fragments::pieces(&t.text) else {
        return;
    };
    let mut edges = collect::facets(t, &parts);
    let known = h.live().any(|r| joint_episode(&v.prior[r.witness].act));
    let mut direct = cues::derive(t);
    let possessive = t.has(&["le mien", "la mienne", "les miens", "les miennes"]);
    let graph_change = direct.iter().any(|e| {
        e.relation == Kind::Colour
            && h.live().any(|r| e.same_slot(&r.edge))
            && t.has(&["est", "sont"])
            && !t.has(&["non"])
    });
    if possessive
        || graph_change
        || known
            && direct.iter().any(|e| {
                h.live()
                    .any(|r| r.edge.same_slot(e) && joint_episode(&v.prior[r.witness].act))
            })
    {
        edges.append(&mut direct)
    }
    // A fully attached value must never also be projected as a free
    // edit of an unrelated entity from the same time or colour phrase.
    let attached = edges
        .iter()
        .map(|e| (e.relation, e.span))
        .collect::<Vec<_>>();
    if !edges.is_empty() {
        complete(v, h, edges, table);
    }
    if h.rows.is_empty() {
        return;
    }
    let mut patches = edits(v, h, &parts);
    patches.retain(|e| {
        e.source.is_some()
            || !attached
                .iter()
                .any(|(kind, span)| *kind == e.kind && *span == e.span)
    });
    // Split and joint utterances share a single admission boundary.
    // Replacements mentioned only in a reported or hypothetical clause
    // are not evidence for a new subject.
    if patches.len() == 1 {
        let p = &patches[0];
        if p.source.is_some()
            || p.kind == Kind::Holder
            || p.kind == Kind::Route
            || p.kind == Kind::Year
            || known
            || parts.len() > 1 && p.kind == Kind::Colour
        {
            bind(v, h, p, table)
        }
    } else if patches.len() > 1 && known && table.parents.is_empty() {
        // Several edits may be applied together only if all targets are
        // determined and disjoint. Never apply the first one on its own.
        let mut joint = vec![];
        for p in &patches {
            let part = Turn::new(&v.now.text[p.span[0]..p.span[1]], "", "");
            let candidates: Vec<_> = h
                .live()
                .filter(|r| p.accepts(r) && !r.edge.withdrawn)
                .collect();
            let named: Vec<_> = candidates
                .iter()
                .filter(|r| cues::mentions(&part, &r.edge.subject))
                .collect();
            let target = match (named.as_slice(), candidates.as_slice()) {
                ([r], _) => **r,
                ([], [r]) => *r,
                _ => {
                    table.add(Idea::new("ask_scope", Mode::Ask, None, 14), vec![]);
                    return;
                }
            };
            joint.push(Edge::new(&target.edge.subject, p.kind, &p.value, p.span));
        }
        complete(v, h, joint, table);
    }
}

// Graph facts whose value is replaced are retracted atomically with the
// new observation. This makes rule closure, explicit recall and narrative
// summaries consume the same active premise. Local projections without an
// exact typed counterpart never create a second graph proposition.
pub(super) fn commit(
    v: &View<'_>,
    h: &Timeline,
    pr: &mut Projection,
    changes: &mut Vec<Event>,
    effects: bool,
) -> Option<()> {
    for edge in &pr.edges {
        let text = if let Some(source) = &edge.source {
            &v.prior.iter().find(|t| t.id == *source)?.text
        } else {
            &v.now.text
        };
        let source = text.get(edge.span[0]..edge.span[1])?;
        let Some(binding) = &edge.replaces else {
            continue;
        };
        let row = h
            .live()
            .find(|r| &r.link(v) == binding && r.edge.same_slot(edge))?;
        let Some(active) = &row.observation else {
            continue;
        };
        pr.dependencies.push(active.clone());
        if let Some((id, p, _)) = v
            .memory
            .obs
            .iter()
            .find(|(id, _, positive)| *positive && id == active)
        {
            let Some((kind, old)) = collect::adapter(p, effects) else {
                continue;
            };
            if kind != edge.relation || normal(&old) == normal(&edge.value) {
                continue;
            }

            let object = match kind {
                Kind::Clock => {
                    let m =
                        re(r"(?i)\b\d{1,2}\s*(?:h(?:eures?)?|:)\s*\d{0,2}\b").find(&p.object)?;
                    format!(
                        "{}{}{}",
                        &p.object[..m.start()],
                        edge.value,
                        &p.object[m.end()..]
                    )
                }
                Kind::Measure if effects => surface::mass(edge.value.parse().ok()?),
                Kind::Route => p.object.replacen(&old, &edge.value, 1),
                Kind::Colour | Kind::Name | Kind::Place => edge.value.clone(),
                _ => continue,
            };
            let prop = Prop {
                object,
                ..p.clone()
            };
            if !prop.valid() {
                return None;
            }

            changes.push(Event::Retract {
                target: id.clone(),
                source: source.into(),
            });
            changes.push(Event::Observation {
                prop,
                truth: true,
                source: source.into(),
            });
        }
    }
    Some(())
}
