//! Composition over original UTF-8 byte ranges. Splitting never grants
//! a statement stronger admission than its surrounding utterance.
use super::*;

pub(super) struct Piece {
    pub(super) turn: Turn,
    pub(super) lo: usize,
    pub(super) hi: usize,
}

impl Piece {
    pub(super) fn mark(&self, i: Idea) -> Idea {
        i.slot("byte_start", self.lo).slot("byte_end", self.hi)
    }
}

/// Keep the same assertion boundaries as grounding. Commas and brackets
/// may also detach a narrative adjunct, even if it is not an assertion.
pub(super) fn pieces(text: &str) -> Option<Vec<Piece>> {
    let mut parts = vec![];
    let mut offset = 0;
    let separator = re(r"(?i)\s*(?:[,()…]|[–—]|\s+mais\s+)\s*");
    for clause in clauses(text)? {
        let start = offset + text.get(offset..)?.find(clause)?;
        offset = start + clause.len();
        let mut pos = start;
        for raw in separator.split(clause) {
            let span = raw.trim();
            if span.is_empty() {
                continue;
            }
            let lo = pos + text.get(pos..offset)?.find(span)?;
            let hi = lo + span.len();
            pos = hi;
            parts.push(Piece {
                turn: Turn::new(span, "", ""),
                lo,
                hi,
            });
            if parts.len() > 12 {
                return None;
            }
        }
    }
    Some(parts)
}

pub(super) struct Branch {
    pub(super) parent: Idea,
    pub(super) forms: Vec<Idea>,
}
impl Branch {
    pub(super) fn single(parent: Idea) -> Self {
        Self {
            parent,
            forms: vec![],
        }
    }
}

fn choices(v: &View<'_>, parts: &[Piece], out: &mut Vec<Branch>) {
    if parts.len() < 2
        || !v.now.has(&[
            "choisis", "choisit", "prend", "prends", "prendre", "remplace", "change", "modifie",
        ])
        || !v
            .prior
            .iter()
            .any(|t| t.parent.starts_with("participant_") || t.parent.starts_with("mem_choice_"))
    {
        return;
    }
    let mut found = None;
    for (n, p) in parts.iter().enumerate() {
        let t = &p.turn;
        if !t.has(&[
            "choisis", "choisit", "prend", "prends", "prendre", "remplace", "change", "modifie",
        ]) {
            continue;
        }
        // Retain a detached repair marker. A possessive and its object
        // separated by a comma form one argument in the original lens.
        let mut lo = p.lo;
        if let Some(q) = n.checked_sub(1).map(|k| &parts[k]) {
            if matches!(
                q.turn.n.as_str(),
                "en fait" | "finalement" | "correction" | "je corrige" | "au final"
            ) {
                lo = q.lo;
            }
        }
        let hi = if t.has(&["la mienne", "le mien", "la sienne", "le sien"])
            && !t.has(&["par", "contre"])
        {
            parts.get(n + 1).map_or(p.hi, |q| q.hi)
        } else {
            p.hi
        };
        if lo == 0 && hi >= tidy(&v.now.text).len() {
            continue;
        }
        let local = View {
            now: Turn::new(&v.now.text[lo..hi], "", ""),
            prior: v.prior.clone(),
            formal: v.formal,
            memory: v.memory,
        };
        if !local.now.has(&[
            "finalement",
            "plutot",
            "remplace",
            "change",
            "corrige",
            "modifie",
            "en fait",
            "correction",
            "au final",
        ]) || blocked(&local.now)
        {
            continue;
        }
        let mut candidates = vec![];
        memory::preferences::participants::scoped(&local, &mut candidates);
        for i in candidates
            .into_iter()
            .filter(|i| i.kind == "participant_edit")
        {
            let rows = memory::preferences::participants::bind(&local, &i);
            if rows.is_empty() {
                continue;
            }
            if found.is_some() {
                out.push(Branch::single(Idea::new(
                    "event_multiple",
                    Mode::Ask,
                    None,
                    20,
                )));
                return;
            }
            found = Some(Branch {
                parent: i,
                forms: rows
                    .into_iter()
                    .map(|r| r.slot("byte_start", lo).slot("byte_end", hi))
                    .collect(),
            });
        }
    }
    out.extend(found)
}

fn possible(t: &Turn) -> bool {
    if memory::roles::allocation::cue(t) {
        return true;
    }
    t.has(&[
        "finalement",
        "plutot",
        "en fait",
        "ce sera",
        "decale",
        "decalee",
        "reporte",
        "reportee",
        "change",
        "rectifie",
        "remplace",
        "corrige",
        "erreur",
        "nouvel horaire",
        "au lieu",
        "a la place",
        "en realite",
        "report",
        "repousse",
        "repoussee",
        "a ete",
        "passe",
        "avance",
        "avancee",
        "je me suis trompe",
        "modifie",
        "correction",
    ]) || t.text.contains(char::is_numeric)
        || t.has(&[
            "demain",
            "mardi",
            "lundi",
            "mercredi",
            "jeudi",
            "vendredi",
            "samedi",
            "dimanche",
            "midi",
            "rdv",
            "rendez vous",
            "a lieu",
            "aura lieu",
            "se tiendra",
            "le meme jour",
            "controle",
            "prevue",
            "prevu",
            "se retrouve",
        ])
}

pub(in crate::cognitive_native) fn compose_fragments(
    text: &str,
    records: &[Record],
) -> Option<Plan> {
    let now = Turn::new(text, "", "");
    let continuation = records
        .iter()
        .rev()
        .take(96)
        .any(|r| matches!(&r.body,Event::Episode {act,..} if act.starts_with("grounding_v7_")));
    if !(possible(&now)
        || continuation
            && (now.question
                || now.has(&[
                    "redonne",
                    "redonne moi",
                    "redis",
                    "rappelle",
                    "recapitule",
                    "resume",
                    "je parlais",
                    "je parle",
                    "je voulais dire",
                ])))
        || blocked(&now)
        || reference::uncorroborated(&now)
        || text.contains(['«', '»', '“', '”', '"'])
        || now.has(&[
            "j imagine",
            "pourrait",
            "devrait",
            "je pensais",
            "possible",
            "probable",
            "hypothese",
            "dit que",
            "a dit",
            "on dirait",
            "il parait",
            "sans doute",
            "aurais",
            "j aimerais",
            "voudrais",
            "toi de",
            "budget",
            "projet",
            "objectif",
        ])
    {
        return None;
    }
    let parts = pieces(text)?;
    let memory = Memory::replay(records);
    let v = View {
        now,
        formal: social_exchange::formal(records),
        prior: episodes(records, 24, 96),
        memory: &memory,
    };
    if v.prior
        .iter()
        .any(|t| t.act.starts_with("project_") || t.act.contains("goal_"))
    {
        return None;
    }
    let mut branches = vec![];
    // A negative stance, report or self-retraction scopes the whole
    // repair. Falling back to a less restrictive reader here could
    // authorize exactly the edit we meant to suppress.
    let withdrawal = tasks::events::withdrawn(&v.now)
        && parts.iter().enumerate().any(|(n, p)| {
            tasks::events::withdrawn(&p.turn)
                && !(n > 0 && parts[n - 1].turn.n.starts_with("pour "))
                && (p.turn.has(&["je", "on", "nous", "tu", "vous"])
                    || !re(r"^(?:[a-z]+ ){1,2}ne (?:change|modifie) rien$").is_match(&p.turn.n))
        });
    let uncertain = v.now.has(&[
        "doute",
        "doutes",
        "hesite",
        "hesitation",
        "pas certain",
        "incertain",
        "supposition",
        "faux",
        "pas vrai",
        "envisage",
        "semble",
        "a confirmer",
        "il se peut",
        "pourrait",
        "sous reserve",
        "imagine",
        "pas decide",
        "pas confirme",
        "conditionnel",
        "envisageable",
    ]);
    let meta = v.now.has(&[
        "message",
        "texte",
        "phrase",
        "brouillon",
        "exemple",
        "hypothese",
        "dit",
        "rapporte",
        "racontait",
        "annoncait",
        "disait",
        "annonce",
        "selon",
        "rumeur",
        "proposition",
    ]);
    if !v.prior.is_empty()
        && !v.now.question
        && !text.contains('?')
        && (withdrawal
            || (uncertain || meta)
                && v.now.has(&[
                    "finalement",
                    "decale",
                    "decalee",
                    "reporte",
                    "reportee",
                    "changement",
                    "corrige",
                    "correction",
                    "plutot",
                    "deplace",
                    "deplacee",
                    "ce sera",
                    "en fait",
                    "remplace",
                    "passe",
                    "repousse",
                    "repoussee",
                    "avance",
                    "avancee",
                    "a la place de",
                ]))
    {
        branches.push(Branch::single(Idea::new(
            "event_hold",
            Mode::Abstain,
            None,
            20,
        )));
    } else {
        tasks::events::compose(&v, &parts, &mut branches);
        memory::roles::allocation::compose(&v, &parts, &mut branches);
        if !text.contains('?') && !v.now.question {
            choices(&v, &parts, &mut branches);
        }
    }
    if branches.is_empty() {
        return None;
    }
    if branches
        .iter()
        .filter(|b| b.parent.mode == Mode::Revise)
        .count()
        > 1
    {
        branches.push(Branch::single(Idea::new(
            "event_multiple",
            Mode::Ask,
            None,
            30,
        )));
    }
    // A competing narrative may be a valid interpretation in isolation.
    // It may not write an argument into the chosen revision.
    let mut competing = vec![];
    reference::extend(&v, &mut competing);
    let mut ideas = vec![];
    let mut prepared = vec![];
    for b in branches {
        ideas.push(b.parent);
        prepared.push(b.forms);
    }
    for i in competing
        .into_iter()
        .filter(|i| i.mode == Mode::Tell && i.get("variable").is_none())
    {
        ideas.push(i);
        prepared.push(vec![]);
    }
    // Fail closed on missing witnesses. Do not retry an unsolved write
    // using the unsplit utterance.
    if ideas.iter().any(|i| i.mode == Mode::Revise) {
        ideas.push(Idea::new("event_unknown", Mode::Abstain, None, 12));
        prepared.push(vec![]);
    }
    let editing = ideas.iter().any(|i| i.mode == Mode::Revise);
    let (mut choice, mut trace) = choose::solve_with(&v, ideas, prepared).or_else(|| {
        // The global descent may exhaust its budget. A new search with
        // the sole action "defer" is not a proof of absence.
        if !editing {
            return None;
        }
        let (i, mut proof) =
            choose::solve(&v, vec![Idea::new("event_hold", Mode::Abstain, None, 1)])?;
        proof["incomplete_refinement"] = json!(true);
        Some((i, proof))
    })?;
    if choice.mode == Mode::Ask && trace["refinement"]["presented"].is_array() {
        // A clarification can suspend one value for multiple targets.
        // Never install an arbitrary value when competing patches tie.
        let idx = trace["refinement"]["presented"].as_array()?;
        let mut ranges = BTreeSet::new();
        for n in idx {
            let roles = &trace["refinement"]["forms"][n.as_u64()? as usize]["roles"];
            if let (Some(a), Some(b)) = (roles["byte_start"].as_str(), roles["byte_end"].as_str()) {
                ranges.insert((a.to_string(), b.to_string()));
            }
        }
        if ranges.len() > 1 {
            choice = Idea::new("event_multiple", Mode::Ask, None, 1);
        } else if let Some((a, b)) = ranges.pop_first() {
            choice = choice.slot("byte_start", a).slot("byte_end", b);
        }
        trace["conclusion"] = choose::describe(&choice, &v);
    }
    trace["fragments"] = json!(parts.iter().map(|p| [p.lo, p.hi]).collect::<Vec<_>>());
    reference::finish(&v, choice, trace, true)
}
