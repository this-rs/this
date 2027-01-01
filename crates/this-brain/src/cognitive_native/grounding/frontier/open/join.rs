//! Build a finite relation table from episode edges, before committing to
//! an interpretation of the current sentence. No recency tie breaker.
use super::*;

fn reading_guard(t: &Turn) -> bool {
    t.has(&[
        "budget",
        "euro",
        "euros",
        "priorite",
        "contrainte",
        "mot de passe",
        "regle",
        "fichier",
        "micro",
        "microphone",
        "camera",
        "je veux",
        "objectif",
        "dans le projet",
        "tu peux voir",
        "tu entends",
        "tu vois",
        "imagine",
        "si",
        "il parait",
        "on dirait",
        "tu crois",
        "a ton avis",
        "tu penses",
        "pourquoi",
        "explique",
        "appelle moi",
        "rendez vous",
        "rdv",
        "publie",
        "envoie",
        "recherche",
        "internet",
        "sur le web",
        "additionne",
        "soustrais",
    ])
}
fn direct(v: &View<'_>, history: &Timeline, table: &mut Table, edges: Vec<Edge>) {
    if edges.is_empty() || edges.len() > 8 {
        return;
    }
    let mut revision = false;
    let mut claim = Idea::new("rel_assert", Mode::Tell, None, 13);
    for (n, item) in edges.iter().enumerate() {
        if edges[..n].iter().any(|e| e.same_slot(item)) {
            return;
        }
    }
    let mut changes = edges;
    for e in &mut changes {
        if let Some(old) = history.live().find(|row| row.edge.same_slot(e)) {
            e.replaces = Some(old.link(v));
            claim = claim.via(old.witness);
            revision |=
                old.edge.withdrawn != e.withdrawn || normal(&old.edge.value) != normal(&e.value)
        }
    }
    if revision {
        claim.mode = Mode::Revise;
        claim.kind = "rel_change";
    }
    // A competing no-op remains possible, but never changes an edge.
    table.add(Idea::new("rel_hold", Mode::Abstain, None, 1), vec![]);
    let count = changes.len();
    let claim = table.attach(
        claim.slot("edges", count),
        Projection {
            edges: changes,
            ..Projection::default()
        },
    );
    table.add(claim, vec![])
}
#[derive(Clone)]
struct Patch {
    value: String,
    relation: Option<Kind>,
    span: [usize; 2],
    previous: Option<String>,
    factor: Option<u32>,
}
impl Patch {
    fn new(value: &str, relation: Option<Kind>, span: [usize; 2]) -> Self {
        Self {
            value: value.into(),
            relation,
            span,
            previous: None,
            factor: None,
        }
    }
}

fn patches(t: &Turn, h: &Timeline) -> Vec<Patch> {
    let mut found = vec![];
    if let Some((a, b)) = cues::replacement(t) {
        let mut p = Patch::new(b, None, [0, t.text.len()]);
        p.previous = Some(a.into());
        return vec![p];
    }
    let explicit = cues::repair(t);
    let Some(parts) = fragments::pieces(&t.text) else {
        return vec![];
    };
    for (index, p) in parts.iter().enumerate() {
        let mut span = [p.lo, p.hi];
        // An argument on the left of the comma can complete a bare
        // value. Never jump across a sentence to borrow a subject.
        if let Some(left) = index.checked_sub(1).map(|k| &parts[k]) {
            let topic = left
                .turn
                .n
                .strip_prefix("pour ")
                .or_else(|| left.turn.n.strip_prefix("concernant "))
                .unwrap_or(&left.turn.n);
            if t.text[left.hi..p.lo].trim() == ","
                && h.live().any(|e| cues::same(topic, &e.edge.subject))
            {
                span[0] = left.lo;
            }
        }
        let x = &p.turn;
        if cues::unasserted(x)
            || x.has(&[
                "pas", "rien", "plus", "meme", "ancien", "ancienne", "garde le", "rentre", "avant",
                "hier", "j etais", "depuis",
            ])
        {
            continue;
        }
        if x.has(&["double", "triple"]) {
            let mut u = Patch::new("", Some(Kind::Count), span);
            u.factor = Some(if x.has(&["triple"]) { 3 } else { 2 });
            found.push(u);
            continue;
        }
        let Some(s) = cues::bare(&x.text) else {
            continue;
        };
        if h.live().any(|entry| cues::same(&entry.edge.subject, s)) {
            continue;
        }
        let kind = if cues::colour(s).is_some_and(|x| cues::same(x, s)) {
            Some(Kind::Colour)
        } else if cues::day(s).is_some_and(|x| cues::same(x, s)) {
            Some(Kind::Day)
        } else if cues::amount(s).is_some() {
            Some(Kind::Count)
        } else if re(r"(?i)^(?:dans|chez|sous|sur|au|derri[èe]re|devant|contre|[àa]) ").is_match(s)
        {
            Some(Kind::Place)
        } else if cues::is_name(s) {
            None
        } else {
            continue;
        };
        if !explicit && !(parts.len() == 1 && (kind.is_some() || !h.waiting.is_empty())) {
            continue;
        }
        let val = match kind {
            Some(Kind::Colour) => cues::colour(s).unwrap(),
            Some(Kind::Day) => cues::day(s).unwrap(),
            _ => s,
        };
        // Do not turn a detached account with its own subject into an edit.
        if x.has(&[
            "il",
            "elle",
            "nous",
            "ma",
            "mon",
            "notre",
            "ton",
            "tes",
            "son",
            "sa",
            "mes",
            "sur mon",
            "dans le train",
            "j ai vu",
            "je viens",
            "j ai rencontre",
        ]) && kind != Some(Kind::Place)
        {
            continue;
        }
        if parts.len() > 1 && !cues::repair(x) && kind == Some(Kind::Place) && !explicit {
            continue;
        }
        found.push(Patch::new(val, kind, span))
    }
    found
}

fn proposed(row: &Entry, patch: &Patch) -> Option<String> {
    if patch.relation.is_some_and(|kind| kind != row.edge.relation) {
        return None;
    }
    let value = &patch.value;
    match row.edge.relation {
        Kind::Count => {
            let n = if let Some(k) = patch.factor {
                cues::amount(&row.edge.value)?.checked_mul(k)?
            } else {
                cues::amount(value)?
            };
            Some(n.to_string())
        }
        Kind::Name | Kind::Duty | Kind::Recipient | Kind::Holder if !cues::is_name(value) => None,
        Kind::Colour => Some(cues::colour(value)?.into()),
        Kind::Day => Some(cues::day(value)?.into()),
        Kind::Route if patch.previous.is_none() => None,
        Kind::Place
            if patch.relation.is_none()
                && patch.previous.is_none()
                && !cues::is_name(&row.edge.value) =>
        {
            None
        }
        Kind::Property
            if patch.previous.is_none()
                && patch.relation.is_none()
                && !cues::is_name(&row.edge.value) =>
        {
            None
        }
        _ => Some(value.clone()),
    }
}

fn attach(
    v: &View<'_>,
    h: &Timeline,
    t: &Turn,
    proposal: &Patch,
    table: &mut Table,
    waiting: Option<&Waiting>,
) {
    let domain: Vec<_> = h
        .live()
        .filter(|row| waiting.is_none_or(|q| q.domain.contains(&row.link(v))))
        .collect();
    if domain.is_empty() || domain.len() > 12 {
        return;
    }
    let local = if waiting.is_some() {
        t
    } else {
        &Turn::new(
            t.text
                .get(proposal.span[0]..proposal.span[1])
                .unwrap_or_default(),
            "",
            "",
        )
    };
    let named = domain
        .iter()
        .any(|e| cues::mentions(local, &e.edge.subject));
    let sentence_start = if waiting.is_some() {
        0
    } else {
        t.text[..proposal.span[0]]
            .rfind(['.', '!', '?', ';'])
            .map_or(0, |x| x + 1)
    };
    let sentence = if waiting.is_some() {
        t
    } else {
        &Turn::new(&t.text[sentence_start..proposal.span[1]], "", "")
    };
    let old_named = domain.iter().any(|e| {
        cues::mentions(sentence, &e.edge.value) && !cues::same(&proposal.value, &e.edge.value)
    });
    if !named
        && (waiting.is_some() || sentence.has(&["pour", "concernant", "quant a", "du cote de"]))
    {
        return;
    }
    let mut forms = vec![];
    for row in domain {
        let topic = cues::mentions(local, &row.edge.subject);
        let mut rhs = row
            .bind(
                v,
                Idea::new("rel_patch", Mode::Revise, Some(row.witness), 3),
            )
            .slot("span_start", proposal.span[0])
            .slot("span_end", proposal.span[1]);
        if let Some(q) = waiting {
            rhs = rhs.via(q.index)
        }
        let value = proposed(row, proposal);
        let matches_previous = proposal
            .previous
            .as_ref()
            .is_none_or(|old| cues::same(old, &row.edge.value));
        if value.is_none()
            || named && !topic
            || !matches_previous
            || proposal.factor.is_some() && !topic
        {
            forms.push(rhs.slot(
                "incompatible",
                if value.is_none() {
                    "value_type"
                } else {
                    "different_slot"
                },
            ));
            continue;
        }
        let value = value.unwrap();
        let mut patch = Edge::new(&row.edge.subject, row.edge.relation, &value, proposal.span);
        patch.replaces = Some(row.link(v));
        patch.source = waiting.map(|q| v.prior[q.index].id.clone());
        rhs = rhs
            .slot("new_value", &value)
            .signal("explicit_subject", if topic { 9 } else { 0 })
            .signal(
                "old_value",
                if old_named && cues::mentions(sentence, &row.edge.value) {
                    6
                } else {
                    0
                },
            );
        forms.push(table.attach(
            rhs,
            Projection {
                edges: vec![patch],
                ..Projection::default()
            },
        ));
    }
    if forms.iter().all(|i| i.get("incompatible").is_some()) {
        return;
    }
    let mut root = Idea::new("rel_update", Mode::Revise, waiting.map(|q| q.index), 17)
        .slot("variable", "relation")
        .slot("argument", &proposal.value);
    if waiting.is_some() {
        root = root.signal("answers_pending", 6)
    }
    table.add(root, forms);
    table.add(Idea::new("rel_hold", Mode::Abstain, None, 2), vec![])
}

pub(super) fn assertions(v: &View<'_>, t: &Turn, h: &Timeline, table: &mut Table) {
    if !reading_guard(t) && !t.question && !blocked(t) && !reference::uncorroborated(t) {
        if let Some(c) =
            re(r"(?i)^([^,.;!?]{1,60}) (?:n['’](?:est|a)|ne sont) (?:plus|pas) ([^.,;!?]{1,52})$")
                .captures(tidy(&t.text))
        {
            let mut rows = h.live().filter(|x| {
                !x.edge.withdrawn
                    && (v.prior[x.witness].act.starts_with("grounding_v8_") || t.has(&["plus"]))
                    && cues::same(&x.edge.subject, &c[1])
                    && cues::same(&x.edge.value, &c[2])
            });
            if let (Some(row), None) = (rows.next(), rows.next()) {
                let mut revoked = row.edge.clone();
                revoked.withdrawn = true;
                revoked.source = None;
                revoked.span = [0, t.text.len()];
                direct(v, h, table, vec![revoked]);
                return;
            }
        }
    }
    if reading_guard(t)
        || cues::unasserted(t)
        || t.has(&[
            "en theorie",
            "donne moi",
            "ne change rien",
            "pourrais",
            "peux tu",
            "fais moi",
            "aide moi",
            "rappelle moi",
            "tu peux",
        ])
    {
        return;
    }
    if resume_bundle(v, t, h, table).is_some() {
        return;
    }
    let mut edges = cues::derive(t);
    if edges.is_empty() {
        edges = cues::pairs(t)
    }
    if edges.len() == 1
        && edges[0].relation == Kind::Colour
        && t.n.starts_with("non ")
        && t.has(&["est"])
        && !h.live().any(|e| {
            e.edge.same_slot(&edges[0]) && v.prior[e.witness].act.starts_with("grounding_v8_")
        })
    {
        return;
    }
    if edges.len() == 1 && !h.live().any(|r| r.edge.same_slot(&edges[0])) && v.now.text == t.text {
        let single = &edges[0];
        // Preserve the more precise observation, identity, inventory and
        // location lenses when they already cover this proposition.
        if (single.relation == Kind::Colour && t.has(&["est", "sont"]) && !cues::repair(t))
            || (single.relation == Kind::Name && t.has(&["appelle", "appellent"]))
            || (single.relation == Kind::Place
                && (memory::move_prop(t).is_some() || assertion(tidy(&t.text), None).is_some()))
            || (single.relation == Kind::Recipient
                && !t.has(&["destine", "destinee", "colis", "paquet", "cadeau", "lettre"]))
        {
            return;
        }
    }
    if !edges.is_empty() {
        direct(v, h, table, edges);
        return;
    }
    if h.rows.is_empty() {
        return;
    }
    if let Some(name) = cues::holder(t) {
        let subjects = h
            .live()
            .filter(|x| {
                matches!(
                    x.edge.relation,
                    Kind::Place | Kind::Recipient | Kind::Holder
                )
            })
            .map(|x| x.edge.subject.as_str())
            .collect::<BTreeSet<_>>();
        // Indefinite and definite descriptions can denote one item.
        // Overlapping content alone does not establish co-reference.
        if subjects
            .first()
            .is_some_and(|first| subjects.iter().all(|other| cues::same(first, other)))
        {
            direct(
                v,
                h,
                table,
                vec![Edge::new(
                    subjects.first().unwrap(),
                    Kind::Holder,
                    name,
                    [0, t.text.len()],
                )],
            );
            return;
        }
    }
    // An answer to a clarification selects an option. A sentence that
    // merely mentions one of its nouns is independent evidence.
    let selector = re(r"^(?:pour |c est |(?:je parle|je parlais|il s agit) (?:de |du |des |d ))")
        .replace(&t.n, "");
    let selector = selector.strip_suffix(" merci").unwrap_or(&selector);
    for q in h.waiting.iter().rev() {
        if cues::repair(t)
            || !h.live().any(|row| {
                q.domain.contains(&row.link(v)) && cues::same(selector, &row.edge.subject)
            })
        {
            continue;
        }
        let p = Patch::new(
            &q.requested.value,
            Some(q.requested.relation),
            q.requested.span,
        );
        attach(v, h, t, &p, table, Some(q));
        if !table.parents.is_empty() {
            return;
        }
    }
    let proposals = patches(t, h);
    match proposals.as_slice() {
        [p] => {
            if p.previous.is_none() && !cues::repair(t) && p.factor.is_none() {
                // A bare observation is a hypothesis, never an unsolicited write.
                return;
            }
            attach(v, h, t, p, table, None)
        }
        [_, _, ..] => {
            if !bundle(v, h, t, &proposals, table) {
                table.add(Idea::new("rel_many", Mode::Ask, None, 10), vec![])
            }
        }
        [] => {}
    }
}

// Both orders have a full dependency set. One intervening change
// invalidates the question, even when it leaves the other slot intact.
fn resume_bundle(v: &View<'_>, t: &Turn, h: &Timeline, table: &mut Table) -> Option<()> {
    let (index, options) = h.choice.as_ref()?;
    if *index >= 8
        || options.len() != 2
        || v.prior[..*index].iter().any(|e| e.act.ends_with("_ask"))
    {
        return None;
    }
    let c=re(r"^(?:(?:je choisis|je prends|je voulais dire|c est|plutot) )?(?:(?:la|le) )?(premier|premiere|second|deuxieme|seconde|derniere)(?: option| proposition| possibilite)?(?: merci)?$").captures(&t.n)?;
    let wanted = pending::ordinal(&c[1])?.min(1);
    let mut forms = vec![];
    for (number, option) in options.iter().enumerate() {
        let mut edges = option.clone();
        let mut idea = Idea::new("rel_change", Mode::Revise, Some(*index), 8)
            .via(*index)
            .slot("position", number + 1);
        for edge in &mut edges {
            let target = edge.replaces.as_ref()?;
            let proof = h.live().find(|r| r.link(v) == *target)?;
            if !proof.edge.same_slot(edge) {
                return None;
            }
            idea = idea.via(proof.witness);
            edge.source = Some(v.prior[*index].id.clone());
        }
        if number != wanted {
            idea = idea.slot("incompatible", "position");
        }
        forms.push(table.attach(
            idea,
            Projection {
                edges,
                ..Projection::default()
            },
        ))
    }
    table.add(
        Idea::new("rel_resume", Mode::Revise, Some(*index), 21).slot("variable", "assignment"),
        forms,
    );
    table.add(Idea::new("rel_hold", Mode::Abstain, None, 1), vec![]);
    Some(())
}

// Join value hypotheses before committing any of them. A patch
// consumes one slot. Two changes cannot consume the same version. Bound
// every product and abandon the whole edit on ambiguity or truncation.
fn bundle(v: &View<'_>, h: &Timeline, t: &Turn, patches: &[Patch], table: &mut Table) -> bool {
    if patches.len() > 4 || !cues::repair(t) {
        return false;
    }
    let mut bundles = vec![(Vec::<Edge>::new(), Vec::<usize>::new())];
    for patch in patches {
        let mut candidates = Table::default();
        attach(v, h, t, patch, &mut candidates, None);
        let Some(forms) = candidates.variants.first() else {
            return false;
        };
        let mut next = vec![];
        for form in forms {
            let Some(k) = form.get("projection").and_then(|n| n.parse::<usize>().ok()) else {
                continue;
            };
            let edge = &candidates.projections[k].edges[0];
            for (prev, witnesses) in &bundles {
                if prev.iter().any(|e| e.replaces == edge.replaces) {
                    continue;
                }
                if next.len() >= 12 {
                    return false;
                }
                let mut edges = prev.clone();
                edges.push(edge.clone());
                let mut support = witnesses.clone();
                support.extend_from_slice(&form.support);
                next.push((edges, support));
            }
        }
        bundles = next;
    }
    if bundles.is_empty() {
        return false;
    }
    let mut forms = vec![];
    for (edges, support) in bundles {
        let mut idea = Idea::new("rel_change", Mode::Revise, None, 6);
        for witness in support {
            idea = idea.via(witness)
        }
        let description = edges
            .iter()
            .map(|e| format!("{} pour {}", e.value, realize::article(&e.subject)))
            .collect::<Vec<_>>()
            .join(", ");
        let links = edges
            .iter()
            .map(|e| e.replaces.as_ref())
            .collect::<Vec<_>>();
        let idea = idea
            .slot("assignment", &description)
            .slot("variable", "assignment")
            .slot("links", json!(links));
        forms.push(table.attach(
            idea,
            Projection {
                edges,
                ..Projection::default()
            },
        ));
    }
    table.add(
        Idea::new("rel_join", Mode::Revise, None, 17).slot("variable", "assignment"),
        forms,
    );
    table.add(Idea::new("rel_hold", Mode::Abstain, None, 2), vec![]);
    true
}

fn aggregate(h: &Timeline, t: &Turn, table: &mut Table) {
    let sum = t.has(&["combien", "total", "en tout", "ensemble"]);
    if !sum
        && !t.has(&[
            "liste",
            "recapitulatif",
            "resume",
            "detail",
            "recap",
            "recapitule",
            "commandons",
            "commande",
        ])
    {
        return;
    }
    if sum && !t.has(&["tout", "total", "ensemble", "au final"]) {
        return;
    }
    // A total ranges over all counts only when the question supplies
    // no narrower domain. Every named item must be accounted for.
    let mut entries: Vec<_> = h
        .live()
        .filter(|e| e.edge.relation == Kind::Count && !e.edge.withdrawn)
        .collect();
    if entries.is_empty() {
        return;
    }
    let restricted = entries.iter().any(|e| cues::mentions(t, &e.edge.subject));
    if restricted {
        entries.retain(|e| cues::mentions(t, &e.edge.subject));
    }
    let scope = re(r"\b(?:combien|nombre|total|tout|ensemble|final|liste|recapitulatif|resume|detail|recap|recapitule|commandons|commande|commandes|achete|fait|font|y|ai|j|nous|me|donne|articles|objets|unites)\b")
        .replace_all(&t.n, " ");
    let rest = scope
        .split_whitespace()
        .filter(|w| {
            !entries.iter().any(|e| {
                normal(&e.edge.subject)
                    .split_whitespace()
                    .any(|n| n == *w || n.trim_end_matches('s') == w.trim_end_matches('s'))
            })
        })
        .collect::<Vec<_>>()
        .join(" ");
    if !cues::generic(&Turn::new(&rest, "", "")) {
        if restricted && sum {
            // A partial match is no basis for an exact total.
            table.add(Idea::new("rel_unknown", Mode::Abstain, None, 21), vec![]);
        }
        return;
    }
    if !(2..=8).contains(&entries.len()) {
        return;
    }
    let mut root = Idea::new("rel_aggregate", Mode::Read, None, 21);
    let mut result = Vec::new();
    let mut total = 0u32;
    entries.reverse();
    for x in entries {
        let Some(n) = cues::amount(&x.edge.value) else {
            return;
        };
        let Some(next) = total.checked_add(n) else {
            return;
        };
        total = next;
        root = root.via(x.witness);
        result.push(format!("{} {}", n, x.edge.subject));
    }
    table.add(
        root.slot("total", total).slot("list", result.join(", ")),
        vec![],
    );
}

// Confirmations have their own witnesses, but do not constitute a
// change. Walk the actual chain, stopping at a missing witness.
pub(super) fn earlier<'a>(
    v: &View<'_>,
    h: &'a Timeline,
    head: &'a Entry,
    initial: bool,
) -> Option<&'a Entry> {
    let mut at = head;
    while let Some(link) = &at.edge.replaces {
        let previous = h
            .rows
            .iter()
            .find(|r| r.witness > at.witness && r.link(v) == *link)?;
        if !initial
            && (previous.edge.withdrawn != head.edge.withdrawn
                || normal(&previous.edge.value) != normal(&head.edge.value))
        {
            return Some(previous);
        }
        at = previous;
    }
    initial.then_some(at)
}

pub(super) fn question(v: &View<'_>, h: &Timeline, table: &mut Table) {
    let t = &v.now;
    if h.rows.is_empty() || reading_guard(t) || cues::unasserted_query(t) {
        return;
    }
    // Observations serve as dependencies of a discourse revision.
    // As long as they stand alone the graph retains authority over slot
    // history, direct contradictions and inferences from rules.
    if !h
        .rows
        .iter()
        .any(|e| v.prior[e.witness].act.starts_with("grounding_v8_"))
        || graph_text::subject_operation(&t.n, v.memory).is_some()
        || re(r"\b(?:plus|aussi|moins) \p{L}+ que\b").is_match(&t.n)
    {
        return;
    }
    if relation(&t.text, None).is_some_and(|(p, _)| {
        p.predicate == "est" && cues::colour(&p.object) == Some(p.object.as_str())
    }) && !h.live().any(|r| {
        v.prior[r.witness].act.starts_with("grounding_v8_") && cues::mentions(t, &r.edge.subject)
    }) {
        return;
    }
    let past = cues::prior_question(t);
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
    let kind = cues::query_kind(t);
    let who = t.has(&["qui", "quelqu un", "laquelle", "lequel"]);
    let changed = t.has(&[
        "change",
        "changer",
        "changements",
        "correction",
        "modifie",
        "modification",
        "remplace",
        "corrige",
    ]);
    let others = t.has(&[
        "l autre",
        "le deuxieme",
        "la deuxieme",
        "le second",
        "la seconde",
    ]);
    if !past && !changed && kind.is_none_or(|k| k == Kind::Count) {
        aggregate(h, t, table);
    }
    let follow =
        t.n.starts_with("et ") || others || t.has(&["maintenant", "avant", "et moi", "et lui"]);
    let last = v
        .prior
        .iter()
        .find(|x| x.operation == "rel_answer" && x.target.is_some() && x.key.is_some())
        .and_then(|a| {
            h.rows.iter().find(|r| {
                Some(&v.prior[r.witness].id) == a.target.as_ref() && a.key == r.link(v).key
            })
        });
    let specific = h
        .rows
        .iter()
        .any(|e| cues::mentions(t, &e.edge.subject) || cues::mentions(t, &e.edge.value));
    if !(specific || kind.is_some() || changed || who || follow) {
        return;
    }
    if !specific && !cues::generic(t) {
        // A follow-up marker cannot erase an unfamiliar subject.
        let rest = re(r"\b(?:que|j|ai|du|autre|deuxieme|second|seconde|etait|etaient|sont|lui|change|changer|changements|correction|modifie|modification|remplace|corrige|auparavant|initialement|debut|depart|tout|initial|premier|premiere)\b")
            .replace_all(&t.n, " ");
        if !(follow || changed || past) || !cues::generic(&Turn::new(&rest, "", "")) {
            return;
        }
    }
    if !specific && follow && last.is_none() && kind.is_none() && !changed {
        return;
    }
    let mut forms = vec![];
    for row in h.rows.iter().rev() {
        let e = &row.edge;
        let subject = cues::mentions(t, &e.subject);
        let value = cues::mentions(t, &e.value);
        let last_match = last.is_some_and(|a| a.edge.same_slot(e));
        let category = kind.is_none_or(|k| {
            k == e.relation
                || (k == Kind::Holder
                    && e.relation == Kind::Place
                    && normal(&e.value).starts_with("chez ")
                    && !h.live().any(|a| {
                        a.edge.relation == Kind::Holder && cues::same(&e.subject, &a.edge.subject)
                    }))
        });
        let newer = h.live().find(|x| x.edge.same_slot(e));
        let admissible = if past {
            newer
                .and_then(|head| earlier(v, h, head, initial))
                .is_some_and(|previous| std::ptr::eq(row, previous))
        } else {
            row.live && v.prior[row.witness].act.starts_with("grounding_v8_")
        };
        let mut rhs = row
            .bind(v, Idea::new("rel_answer", Mode::Read, Some(row.witness), 3))
            .slot("answer", realize::edge(e))
            .slot("historical", past);
        if !admissible
            || !category
            || specific && !subject && !value
            || others && last_match
            || !specific
                && kind.is_none()
                && follow
                && past
                && !others
                && last.is_some()
                && !last_match
            || changed && newer.and_then(|head| earlier(v, h, head, false)).is_none()
            || who
                && kind.is_none()
                && !matches!(
                    e.relation,
                    Kind::Name | Kind::Duty | Kind::Holder | Kind::Recipient | Kind::Property
                )
        {
            rhs = rhs.slot(
                "incompatible",
                if !admissible {
                    "different_version"
                } else {
                    "different_argument"
                },
            );
        } else {
            if let Some(other) = newer.filter(|_| past) {
                rhs = rhs.via(other.witness)
            }
            rhs = rhs
                .signal("subject", if subject { 8 } else { 0 })
                .signal("value", if value { 5 } else { 0 })
                .signal("named_field", if kind == Some(e.relation) { 7 } else { 0 })
                .signal(
                    "focus",
                    if last_match && follow && !others {
                        3
                    } else {
                        0
                    },
                )
                .signal("revision", if changed { 7 } else { 0 });
        }
        forms.push(rhs);
    }
    if forms.is_empty() || forms.len() > 20 {
        return;
    }
    if forms.iter().all(|i| i.get("incompatible").is_some()) {
        if (past || changed) && (specific || last.is_some()) {
            table.add(Idea::new("rel_unknown", Mode::Abstain, None, 1), vec![]);
        }
        return;
    }
    table.add(
        Idea::new("rel_lookup", Mode::Read, None, 15).slot("variable", "relation"),
        forms,
    );
    table.add(Idea::new("rel_unknown", Mode::Abstain, None, 1), vec![])
}
