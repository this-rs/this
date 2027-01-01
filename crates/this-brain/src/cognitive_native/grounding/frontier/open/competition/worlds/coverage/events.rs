//! Argument completion over the existing clause boundaries.
use super::*;

fn actor(s: &str) -> Option<&str> {
    if matches!(normal(s).as_str(), "moi" | "je" | "moi je") {
        Some("toi")
    } else if cues::is_name(s)
        && !matches!(
            normal(s).as_str(),
            "il" | "elle"
                | "tu"
                | "nous"
                | "on"
                | "vous"
                | "toi"
                | "qui"
                | "pour"
                | "avec"
                | "merci"
                | "finalement"
                | "maintenant"
                | "demain"
                | "ensuite"
                | "avant"
                | "ici"
        )
    {
        Some(s)
    } else {
        None
    }
}

fn direct(v: &View<'_>, h: &Timeline, c: &mut Chart, mut edge: Edge) {
    let old = h
        .live()
        .filter(|r| !r.edge.withdrawn && r.edge.same_slot(&edge))
        .collect::<Vec<_>>();
    match old.as_slice() {
        [r] => edge.replaces = Some(r.link(v)),
        [] => {}
        _ => {
            c.groups.push(vec![]);
            return;
        }
    }
    c.given(edge);
}

// An overt predicate opens a participant slot. A following coordinate can
// inherit the predicate, but never a participant absent from the source.
fn duties(piece: &fragments::Piece, continuing: bool) -> Vec<Edge> {
    let s = &piece.turn.text;
    let mut list = vec![];
    let connector = re(r"(?i)\s+(?:et|puis|tandis que|alors que)\s+");
    let mut start = 0;
    for end in connector
        .find_iter(s)
        .map(|m| (m.start(), m.end()))
        .chain(std::iter::once((s.len(), s.len())))
    {
        let text = s[start..end.0].trim();
        let lo = piece.lo + start;
        start = end.1;
        let text=re(r"(?i)^(?:donc|en fait|finalement|maintenant|en revanche|pour finir|au final|et|puis|correction)\s+").replace(text,"");
        let text = text.trim_end_matches(['.', '!']);
        let text = re(r"(?i)\s+(?:finalement|maintenant|en fait|au final)$").replace(text, "");
        let span = [lo, piece.lo + end.0];
        let single = Turn::new(&text, "", "");
        if let Some(mut e) = cues::derive(&single)
            .into_iter()
            .find(|e| e.relation == Kind::Duty && actor(&e.value).is_some())
        {
            e.span = span;
            list.push(e);
            continue;
        }
        let explicit = re(
            r"(?i)^(?:c['’]est )?(moi je|[\p{L}’-]+)(?: qui)?\s+(?:(?:va|doit|dois|vais) )?(?:apporte[rs]?|am[èe]ne[rs]?|porte[rs]?|prend[s]?|prendre|g[èe]re[rs]?|pr[ée]pare[rs]?|emm[èe]ne[rs]?|organise[rs]?|r[ée]cup[èe]re[rs]?|ram[èe]ne[rs]?|ach[èe]te[rs]?|fournit|fournis|assure[rs]?|s['’]occupe de|m['’]occupe de|se charge de|me charge de)\s+(.+)$",
        );
        let fragment =
            re(r"(?i)^(?:c['’]est )?([\p{L}’-]+)\s+((?:le |la |les |l['’]|un |une |des ).+)$");
        let m = explicit.captures(&text).or_else(|| {
            if continuing || !list.is_empty() {
                fragment.captures(&text)
            } else {
                None
            }
        });
        if let Some(m) = m {
            if let Some(who) = actor(&m[1]) {
                let what = m[2].trim();
                if cues::safe_label(what) && !what.contains(" à ") && !what.contains(" pour ") {
                    list.push(Edge::new(what, Kind::Duty, who, span))
                }
            }
        }
    }
    list
}

fn swap(v: &View<'_>, h: &Timeline, parts: &[fragments::Piece]) -> Option<Chart> {
    let rows = h
        .live()
        .filter(|r| r.edge.relation == Kind::Duty && !r.edge.withdrawn)
        .collect::<Vec<_>>();
    if rows.len() < 2 {
        return None;
    }
    let cue = re(
        r"(?i)\b([\p{L}’-]+) et ([\p{L}’-]+) (?:on |nous )?(?:ont |avons |a |viennent de |vient de )?(?:[ée]chang|invers|permut|intervert)",
    );
    let piece = parts.iter().find(|p| cue.is_match(&p.turn.text))?;
    let tail = normal(&piece.turn.text);
    if !re(r" (?:echang|invers|permut|intervert)[a-z]*(?: (?:leurs|nos|les) (?:roles|taches|responsabilites|missions))?$").is_match(&tail) {
        return None;
    }
    let m = cue.captures(&piece.turn.text)?;
    let (a, b) = (actor(&m[1])?, actor(&m[2])?);
    if a == b {
        return None;
    }
    let mut c = Chart::default();
    for (from, to) in [(a, b), (b, a)] {
        let matching = rows
            .iter()
            .filter(|r| normal(&r.edge.value) == normal(from))
            .collect::<Vec<_>>();
        let [r] = matching.as_slice() else {
            return None;
        };
        direct(
            v,
            h,
            &mut c,
            Edge::new(&r.edge.subject, Kind::Duty, to, [piece.lo, piece.hi]),
        );
    }
    Some(c)
}

// Unit, direction and owner are independent arguments. A direction binds
// only within the same clause, or across an immediately detached label.
fn duration_label(s: &str) -> Option<&'static str> {
    let t = Turn::new(s, "", "");
    match (t.has(&["aller"]), t.has(&["retour"])) {
        (true, false) => Some("l’aller"),
        (false, true) => Some("le retour"),
        _ => None,
    }
}
fn durations(parts: &[fragments::Piece]) -> Vec<Edge> {
    let mut out = vec![];
    let mut detached = None;
    let unit = re(r"(?i)\b(\d{1,4}|[\p{L}]+)\s*(minutes?|min)\b");
    let divider = re(r"(?i)\s+(?:et|puis|contre)\s+");
    for p in parts {
        let s = &p.turn.text;
        if duration_label(s).is_some()
            && p.turn.n.split_whitespace().count() <= 4
            && !unit.is_match(s)
            && !s.chars().any(|c| c.is_numeric())
        {
            detached = Some((p.lo, duration_label(s).unwrap()));
            continue;
        }
        let mut start = 0;
        for end in divider
            .find_iter(s)
            .map(|m| (m.start(), m.end()))
            .chain(std::iter::once((s.len(), s.len())))
        {
            let text = &s[start..end.0];
            let offset = p.lo + start;
            start = end.1;
            let name = duration_label(text)
                .map(|n| (offset, n))
                .or(detached.take());
            let Some((lo, name)) = name else { continue };
            let mut candidates = unit.captures_iter(text);
            let minutes = if let Some(m) = candidates.next() {
                if candidates.next().is_some() {
                    continue;
                }
                cues::amount(&m[1])
            } else if !out.is_empty() {
                text.split_whitespace().next_back().and_then(cues::amount)
            } else {
                None
            };
            if let Some(n) = minutes {
                out.push(Edge::new(
                    name,
                    Kind::Duration,
                    &n.to_string(),
                    [lo, p.lo + end.0],
                ));
            }
        }
    }
    out
}

fn resume(v: &View<'_>, h: &Timeline, anchored: bool) -> Option<Chart> {
    let t = &v.now;
    if t.question || t.n.split_whitespace().count() > if anchored { 12 } else { 5 } {
        return None;
    }
    if let Some((index, worlds)) = frozen(v, h) {
        let m = if anchored {
            re(r"^(?:(?:oui|exact|je confirme|je valide|c est bien|pour|donc) )*(?:(?:le|la|l) )?(aller|retour) (?:(?:c est|fait|prend|a pris|a dure|a|bien|est a) )*(\d{1,4})(?: minutes?| min)?$").captures(&t.n)
        } else {
            re(r"^(?:(?:le|la|l) )?(aller|retour) (?:c est |fait |prend )?(\d{1,4})(?: minutes?| min)?$").captures(&t.n)
        };
        let ordinal=re(r"^(?:la |le )?(premier|premiere|second|deuxieme|seconde|derniere)(?: option| proposition| possibilite| version)?$").captures(&t.n);
        let mut selected = worlds.iter().enumerate().filter(|(i, world)| {
            m.as_ref().is_some_and(|m| {
                world.iter().any(|edit| {
                    edit.relation == Kind::Duration
                        && cues::same(&edit.subject, &m[1])
                        && edit.value == m[2]
                })
            }) || ordinal
                .as_ref()
                .is_some_and(|o| pending::ordinal(&o[1]).is_some_and(|n| n.min(1) == *i))
        });
        if let Some((_, world)) = selected.next() {
            if selected.next().is_none() {
                let mut c = Chart::default();
                for edge in world {
                    let mut e = edge.clone();
                    e.source = Some(v.prior[index].id.clone());
                    c.given(e)
                }
                return Some(c);
            }
        }
    }
    let mut options = vec![];
    for w in h
        .waiting
        .iter()
        .filter(|w| event_cover(&v.prior[w.index].act))
    {
        for r in h
            .live()
            .filter(|r| w.domain.contains(&r.link(v)) && r.edge.relation == w.requested.relation)
        {
            if cues::same(&t.text, &r.edge.subject) {
                let mut e = w.requested.clone();
                e.subject.clone_from(&r.edge.subject);
                e.anchor.clone_from(&r.edge.anchor);
                e.replaces = Some(r.link(v));
                e.source = Some(v.prior[w.index].id.clone());
                options.push(e);
            }
        }
    }
    if options.len() != 1 {
        return None;
    }
    Some(Chart {
        groups: vec![options],
    })
}

// A measured value may have an explicit bearer in another fragment.
// Don't pick the last mention when two old slots are still compatible.
fn measures(v: &View<'_>, h: &Timeline, parts: &[fragments::Piece]) -> Option<Chart> {
    let t = &v.now;
    if !t.has(&["kg", "g", "kilos", "kilo", "grammes"])
        || t.has(&[
            "moins",
            "plus",
            "environ",
            "presque",
            "limite",
            "jusqu",
            "supporte",
            "maximum",
            "chaque",
            "chacun",
            "par",
            "depasse",
            "porter",
            "suffit",
            "difference",
            "livre",
            "roman",
            "histoire",
            "recit",
        ])
        || re(r"\d[.,]\d").is_match(&t.text)
    {
        return None;
    }
    let old = h
        .live()
        .filter(|r| r.edge.relation == Kind::Measure && !r.edge.withdrawn)
        .collect::<Vec<_>>();
    if old.is_empty() && !t.text.contains('?') {
        return None;
    }
    let mut c = Chart::default();
    let mut extended = false;
    let unit = re(r"(?i)\b\d{1,5}\s*(?:kg|kilos?|grammes?|g)\b");
    for (ix, p) in parts.iter().enumerate() {
        let text = &p.turn.text;
        let mut values = unit.find_iter(text);
        let Some(m) = values.next() else { continue };
        if values.next().is_some() || !text[m.end()..].trim().is_empty() {
            return None;
        }
        let value = collect::weight(m.as_str())?;
        let facets = collect::scoped_facets(&p.turn, std::slice::from_ref(p), true);
        if let Some(e) = facets.into_iter().find(|e| e.relation == Kind::Measure) {
            direct(v, h, &mut c, e);
            continue;
        }
        if old.is_empty()
            || !(cues::repair(t)
                || t.has(&[
                    "plutot",
                    "balance",
                    "repese",
                    "verification",
                    "verifie",
                    "reverifie",
                    "erreur",
                    "pesee",
                ]))
        {
            return None;
        }
        let context = ix.checked_sub(1).map(|j| &parts[j]);
        let own = old.iter().any(|r| selected(&p.turn, r));
        let target = if own {
            p
        } else {
            context
                .filter(|q| old.iter().any(|r| selected(&q.turn, r)))
                .unwrap_or(p)
        };
        let before = normal(&text[..m.start()]);
        let bare = matches!(
            before.as_str(),
            "" | "plutot"
                | "je corrige"
                | "je rectifie"
                | "finalement"
                | "correction"
                | "en fait"
                | "c est"
                | "non"
        );
        let explicit = old.iter().any(|r| selected(&target.turn, r));
        if (!bare && !explicit)
            || (!own
                && !bare
                && !re(r"^(?:il|elle|ca) (?:fait|pese|est a)(?: plutot| en fait| finalement)?$")
                    .is_match(&before))
        {
            return None;
        }
        if !bare
            && !p
                .turn
                .has(&["fait", "pese", "plutot", "est a", "balance", "pesee"])
        {
            return None;
        }
        if !explicit && (parts.len() == 1 || context.is_some_and(|p| !cues::repair(&p.turn))) {
            return None;
        }
        let edges = old
            .iter()
            .filter(|r| !explicit || selected(&target.turn, r))
            .map(|r| {
                let mut e = Edge::new(&r.edge.subject, Kind::Measure, &value, [target.lo, p.hi]);
                e.replaces = Some(r.link(v));
                e.anchor.clone_from(&r.edge.anchor);
                e
            })
            .collect::<Vec<_>>();
        c.groups.push(edges);
        extended = true;
    }
    if c.groups.is_empty() || !(extended || t.text.contains('?')) {
        return None;
    }
    Some(c)
}
pub(super) fn expand(
    v: &View<'_>,
    h: &Timeline,
    parts: &[fragments::Piece],
    anchored: bool,
) -> Option<Chart> {
    let t = &v.now;
    if parts.is_empty()
        || reference::uncorroborated(t)
        || re(r"(?:\d[.,]\d|(?:^|\s)[+−-]\d)").is_match(&t.text)
        || t.has(&[
            "pas",
            "rien",
            "ni",
            "aucun",
            "jamais",
            "ou",
            "oublie",
            "a dit",
            "annule",
            "annulee",
            "crois",
            "croit",
            "disait",
            "pense",
            "imagine",
            "pourrait",
            "voulais",
            "voudrais",
            "possible",
            "theoriquement",
            "eventuellement",
            "probablement",
            "probable",
            "faudrait",
            "aimerais",
            "merci de",
            "pretend",
            "disons",
            "estime",
            "affirme",
            "raconte",
            "suggere",
            "incertain",
            "peut etre",
            "annonce",
            "selon",
            "a lu",
            "ai lu",
            "dans le livre",
            "film",
            "fiction",
        ])
        || parts
            .iter()
            .any(|p| cues::unasserted(&p.turn) && !p.turn.n.starts_with("je n ai que "))
    {
        return None;
    }
    if t.text.contains('?') && !t.text[parts.last()?.hi..].contains(['.', '!', ';', '\n']) {
        return None;
    }
    if let Some(c) = rates(v, h, parts, anchored) {
        return Some(c);
    }
    if let Some(c) = resume(v, h, anchored) {
        return Some(c);
    }
    if let Some(c) = patch(v, h, parts) {
        return Some(c);
    }
    if let Some(c) = measures(v, h, parts) {
        return Some(c);
    }
    if t.has(&["aller", "retour"])
        && t.has(&["minutes", "minute", "min"])
        && !parts.iter().any(|p| {
            p.turn.has(&[
                "moins", "plus", "environ", "attente", "avant", "avance", "retard", "prevoir",
                "devrais", "limite", "maximum", "presque", "entre", "par",
            ])
        })
    {
        let e = durations(parts);
        if e.len() >= 2 || (!e.is_empty() && h.live().any(|r| r.edge.relation == Kind::Duration)) {
            let mut c = Chart::default();
            for mut x in e {
                if anchored && !anchors::qualifies(t, h, &mut x) {
                    c.groups.push(vec![])
                } else {
                    direct(v, h, &mut c, x)
                }
            }
            if anchored {
                if let Some(other) = assignments(v, h, parts) {
                    c.groups.extend(other.groups)
                }
            }
            return Some(c);
        }
    }
    assignments(v, h, parts)
}

fn assignments(v: &View<'_>, h: &Timeline, parts: &[fragments::Piece]) -> Option<Chart> {
    let t = &v.now;
    let previous = h
        .live()
        .any(|r| r.edge.relation == Kind::Duty && event_cover(&v.prior[r.witness].act));
    if t.has(&[
        "basse",
        "piano",
        "guitare",
        "clavier",
        "batterie",
        "violon",
        "chant",
        "trompette",
        "instrument",
        "instruments",
    ]) {
        return None;
    }
    // A single distributed predicate already has one owner in the
    // participant lens (choice or carried object). Reinterpreting it here
    // would leave two incompatible chains of predecessors after a transfer.
    let mixed = t.has(&[
        "gere",
        "responsable",
        "charge",
        "ramene",
        "emmene",
        "occupe",
        "assure",
        "fournit",
        "amene",
        "coordonne",
    ]) || t.has(&["apporte", "apporter"])
        && t.has(&["prend", "prends", "prepare", "organise"]);
    if !previous && (!mixed || parts.len() < 2 && !t.has(&["et", "puis"])) {
        return None;
    }
    if previous {
        if let Some(c) = swap(v, h, parts) {
            return Some(c);
        }
    }
    if !t.has(&[
        "prend",
        "prends",
        "apporte",
        "apportes",
        "apporter",
        "ramene",
        "emmene",
        "achete",
        "achetes",
        "gere",
        "gerer",
        "prepare",
        "organise",
        "recupere",
        "cherche",
        "charge",
        "occupe",
        "assure",
        "responsable",
        "porte",
        "fournit",
        "amene",
        "coordonne",
    ]) {
        return None;
    }
    let mut c = Chart::default();
    for piece in parts {
        for e in duties(piece, !c.groups.is_empty()) {
            direct(v, h, &mut c, e)
        }
    }
    (c.groups.len() >= 2 || (previous && !c.groups.is_empty())).then_some(c)
}

// A quantity inside a distributive phrase is a factor, never an
// independent total. Keep the two units separately addressable.
fn rates(v: &View<'_>, h: &Timeline, parts: &[fragments::Piece], anchored: bool) -> Option<Chart> {
    let t = &v.now;
    let per = t.has(&["par", "chaque", "chacun", "chacune", "chacuns", "chacunes"]);
    let active = h.live().any(|r| r.edge.relation == Kind::PerUnit);
    if !per && !active {
        return None;
    }
    if t.has(&[
        "perdu",
        "perds",
        "enleve",
        "retire",
        "donne",
        "reste",
        "restent",
        "manque",
        "ajoute",
        "rajoute",
        "en plus",
        "en moins",
        "moins de",
        "plus de",
        "sauf",
        "environ",
        "presque",
        "pres",
        "sans",
        "supplementaires",
        "quelques",
        "entre",
        "jusqu",
    ]) || re(r"\d[.,]\d").is_match(&t.text)
    {
        return None;
    }
    let mut nums = parts
        .iter()
        .flat_map(|p| cues::counts(&p.turn.text, p.lo, None))
        .collect::<Vec<_>>();
    let mut c = Chart::default();
    let unit = re(r"(?i)\b(?:par|chaque) ([\p{L}’-]+)\b");
    let explicit = unit.captures(&t.text).map(|m| m[1].to_owned());
    let singular = |s: &str| normal(s).trim_end_matches('s').to_string();
    match nums.as_mut_slice() {
        [n, m] if per => {
            if n.same_slot(m) {
                return None;
            }
            let (count, rate) = if explicit
                .as_deref()
                .is_some_and(|s| singular(s) == singular(&m.subject))
            {
                (m, n)
            } else {
                (n, m)
            };
            let base = singular(&count.subject);
            if explicit.as_deref().is_some_and(|s| singular(s) != base) {
                return None;
            }
            if !t.has(&[
                "j ai",
                "il y a",
                "on a",
                "je prepare",
                "je fais",
                "je prends",
                "je compte",
                "je mets",
                "j organise",
                "contient",
                "contiennent",
                "on prepare",
                "je remplis",
                "j achete",
                "nous avons",
                "sont",
                "avec",
            ]) && !cues::repair(t)
            {
                return None;
            }
            rate.relation = Kind::PerUnit;
            rate.per = Some(base);
            if anchored {
                // The product distinguishes equal container labels. Correcting
                // a shared container without a product must remain ambiguous.
                let key = Some(singular(&rate.subject));
                count.anchor.clone_from(&key);
                rate.anchor = key;
            }
            direct(v, h, &mut c, count.clone());
            direct(v, h, &mut c, rate.clone());
        }
        [n] if active
            && (cues::repair(t)
                || t.has(&[
                    "erreur",
                    "rectifie",
                    "nouveau",
                    "juste",
                    "seulement",
                    "n ai que",
                ])) =>
        {
            let mut rows = h.live().filter(|r| {
                matches!(r.edge.relation, Kind::PerUnit | Kind::Count)
                    && singular(&r.edge.subject) == singular(&n.subject)
            });
            let row = rows.next()?;
            let multiple = rows.next().is_some();
            if anchored && multiple {
                c.groups.push(vec![]);
                return Some(c);
            }
            if multiple
                || (row.edge.relation == Kind::PerUnit) != per
                || explicit
                    .as_deref()
                    .is_some_and(|e| Some(singular(e)) != row.edge.per)
            {
                return None;
            }
            let mut e = Edge::new(&row.edge.subject, row.edge.relation, &n.value, n.span);
            e.per.clone_from(&row.edge.per);
            e.anchor.clone_from(&row.edge.anchor);
            direct(v, h, &mut c, e)
        }
        _ => return None,
    }
    Some(c)
}

// Resolve partial turns against *all* live slots of the relevant type.
// No additional tag can turn a reported quotation into an eligible edit.
fn patch(v: &View<'_>, h: &Timeline, parts: &[fragments::Piece]) -> Option<Chart> {
    if !cues::repair(&v.now) || h.waiting.iter().any(|w| event_cover(&v.prior[w.index].act)) {
        return None;
    }
    let mut chart = Chart::default();
    let time = re(
        r"^(?:(?:je corrige|je rectifie|correction|finalement|en fait|plutot|c est|c etait|non|donc) )*(\d{1,4}) (?:minutes?|min)(?: au lieu de (\d{1,4})(?: minutes?| min)?)?$",
    );
    let owner = re(
        r"(?i)^(?:(?:finalement|en fait|plut[oô]t|donc|je corrige|je rectifie)\s+)*(?:c['’]est )?([\p{L}’-]+) (?:qui )?(?:s['’]en charge|s['’]en occupe|le prend|la prend|les prend)$",
    );
    for (i, p) in parts.iter().enumerate() {
        let (kind, value, old) = if let Some(m) = time.captures(&p.turn.n) {
            (
                Kind::Duration,
                m[1].to_owned(),
                m.get(2).map(|p| p.as_str().to_string()),
            )
        } else if let Some(m) = owner.captures(p.turn.text.trim_end_matches(['.', '!'])) {
            (Kind::Duty, actor(&m[1])?.to_owned(), None)
        } else {
            continue;
        };
        let all = h
            .live()
            .filter(|r| {
                !r.edge.withdrawn && r.edge.relation == kind && event_cover(&v.prior[r.witness].act)
            })
            .collect::<Vec<_>>();
        if all.is_empty() {
            return None;
        }
        let context = i.checked_sub(1).map(|j| &parts[j]);
        let label = context.filter(|last| {
            last.turn.n.split_whitespace().count() <= 6
                && all.iter().any(|r| selected(&last.turn, r))
        });
        if context.is_some_and(|last| {
            label.is_none()
                && last.turn.has(&["pour", "concernant", "quant a"])
                && !cues::repair(&last.turn)
        }) {
            return None;
        }
        let options = all
            .iter()
            .filter(|r| {
                old.as_ref().is_none_or(|n| &r.edge.value == n)
                    && label.is_none_or(|last| selected(&last.turn, r))
            })
            .map(|r| {
                let mut e = Edge::new(
                    &r.edge.subject,
                    kind,
                    &value,
                    [label.map_or(p.lo, |q| q.lo), p.hi],
                );
                e.replaces = Some(r.link(v));
                e.anchor.clone_from(&r.edge.anchor);
                e
            })
            .collect::<Vec<_>>();
        chart.groups.push(options);
    }
    if chart.groups.is_empty() {
        return None;
    }
    // Direct assignments remain obligations when a second fragment is
    // elliptical. They can rule out a previously compatible attachment.
    let supported = chart
        .groups
        .iter()
        .flatten()
        .map(|e| e.relation)
        .collect::<Vec<_>>();
    let mut extra = vec![];
    if supported.contains(&Kind::Duration) {
        extra.extend(durations(parts))
    }
    if supported.contains(&Kind::Duty) {
        extra.extend(parts.iter().flat_map(|p| duties(p, false)));
    }
    for e in extra {
        if !chart
            .groups
            .iter()
            .flatten()
            .any(|a| a.span[0] < e.span[1] && e.span[0] < a.span[1])
        {
            direct(v, h, &mut chart, e);
        }
    }
    Some(chart)
}
