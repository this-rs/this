//! Local choices bind participants to values within a conversation.
//! Permanent tastes and project revisions retain their own admission.
//! Replay only the user's episodes. A clarification is itself evidence.
use super::*;
pub(in super::super) mod participants;
use goal_revision::options;

#[derive(Clone)]
struct Choice {
    actor: String,
    value: String,
    previous: Option<String>,
    evidence: Vec<usize>,
}

impl Choice {
    fn new(actor: String, value: &str) -> Self {
        Self {
            actor,
            value: value.to_owned(),
            previous: None,
            evidence: vec![],
        }
    }
    fn attach(&self, mut i: Idea) -> Idea {
        for &idx in &self.evidence {
            i = i.via(idx);
        }
        i.origin = self.evidence.last().copied();
        i
    }
    fn revised(&self, value: &str) -> Self {
        let mut next = self.clone();
        if key(&next.value) != key(value) {
            next.previous = Some(next.value);
            next.value = value.to_owned();
        }
        next
    }
}

fn key(value: &str) -> String {
    let n = normal(value);
    re(r"^(?:de la |de l |du |des |de |un |une |le |la |les |l )")
        .replace(&n, "")
        .into_owned()
}

fn matches_actor(actor: &str, reference: &str) -> bool {
    if pronoun(reference) {
        actor != "toi"
    } else {
        normal(actor) == normal(reference)
    }
}

fn nominal(s: &str) -> bool {
    s.len() <= 80 && simple_value(s) && valid_subject(s)
        && s.chars().all(|c| c.is_alphabetic() || " -'’".contains(c))
        && !re(concat!(r"\b(?:plus|jamais|rien|aucune?|non|ni|puis|ou|donc|alors|avait|sera|veux|veut|",
            r"prefere|prends?|choisi[st]?|merci|pas|plutot|peu[tvx]|dois|faut|va|vais|serait|",
            r"maintenant|aussi|quoi|pourquoi|demain|hier|matin|soir|en charge|soin|part|midi|ensuite|seulement|",
            r"sais|suis|sont|vous|ca|meme|pareil|autre|premier|premiere|second|seconde|deuxieme)\b"))
            .is_match(&normal(s))
}

fn participant(s: &str) -> Option<String> {
    let n = normal(s);
    match n.as_str() {
        "je" | "moi" | "moi je" | "j" => Some("toi".into()),
        "elle" | "il" | "lui" => Some(n),
        "on" | "tu" | "toi" | "vous" | "nous" | "ils" | "elles" | "et" | "oui" | "non"
        | "merci" | "bon" | "ce" | "ca" | "le" | "la" | "un" | "une" | "les" | "des" | "du"
        | "de" | "finalement" | "pour" | "alors" | "plutot" => None,
        _ if valid_name(s)
            && (n.starts_with("mon ")
                || n.starts_with("ma ")
                || s.split_whitespace().count() == 1 && s.starts_with(char::is_uppercase)) =>
        {
            Some(shift(s))
        }
        _ => None,
    }
}
fn pronoun(actor: &str) -> bool {
    matches!(actor, "elle" | "il" | "lui")
}

// The ordinary clause reader owns unqualified preferences. Only an
// elliptical distribution, or a change to an open choice, needs this lens.
fn assignment(s: &str, contextual: bool, elided: bool) -> Option<Choice> {
    let s = re(r"(?i)^(?:et |mais )?(?:moi,? )?(je |j['’])").replace(s, "$1");
    if let Some((p, true, _)) = contextual
        .then(|| assertion(&s, None))
        .flatten()
        .filter(|(p, _, _)| p.predicate == "préfère" && nominal(&p.object))
    {
        let actor = if p.subject == "toi" {
            p.subject
        } else {
            participant(&p.subject)?
        };
        return Some(Choice::new(actor, &p.object));
    }
    let direct = re(concat!(
        r"(?i)^(?:et )?((?:(?:mon|ma) )?[\p{L}-]+,? |j['’])",
        r"(?:prends?|prendr(?:ai|a)|choisi[st]|opte pour|ai choisi|a choisi|(?:veux|veut)|pr[ée]f[èe]re) (?:plutôt |finalement )?(.+)$"
    ));
    let front = re(
        r"(?i)^(?:et )?pour ((?:(?:mon|ma) )?[\p{L}-]+)[,: ]+(?:ce sera |c['’]est |plutôt )?(.+)$",
    );
    let back = re(r"(?i)^(.+?) pour ((?:(?:mon|ma) )?[\p{L}-]+)$");
    let short = re(
        r"(?i)^(?:et )?((?:(?:mon|ma) )?[\p{L}-]+)[,: ]+((?:du |de la |de l['’]|un |une |le |la |l['’]|les |des ).+)$",
    );
    let (a, value) = if let Some(c) = direct.captures(&s) {
        if re(r"(?i)\b(?:veux|veut|pr[ée]f[èe]re)\b").is_match(&s)
            && (!contextual
                || !re(r"(?i)^(?:du |de la |de l['’]|un |une |le |la |l['’]|les |des )")
                    .is_match(&c[2]))
        {
            return None;
        }
        (
            participant(c[1].trim_end_matches([',', ' ']))?,
            c.get(2)?.as_str(),
        )
    } else if let Some(c) = front.captures(&s) {
        (participant(&c[1])?, c.get(2)?.as_str())
    } else if let Some(c) = back.captures(&s) {
        (participant(&c[2])?, c.get(1)?.as_str())
    } else if elided {
        let c = short.captures(&s)?;
        (participant(&c[1])?, c.get(2)?.as_str())
    } else {
        return None;
    };
    nominal(value).then(|| Choice::new(a, value))
}

fn unmarked(s: &str) -> &str {
    let prefix = re(
        r"(?i)^(?:(?:ah non|non|en fait|pardon|finalement|plutôt|correction|je (?:corrige|rectifie)|tout compte fait|maintenant|au final|en réalité)[ ,:]+)+",
    );
    prefix.find(s).map_or(s, |p| &s[p.end()..])
}

fn assignments(t: &Turn, existing: bool) -> Vec<Choice> {
    let mut group = vec![];
    let split = re(r"(?i)\s+(?:et|mais|alors que|tandis que)\s+|,\s*(?:et )?");
    // A distribution may elide the second verb. Fully expressed tastes
    // are already handled by the ordinary assertion and recall routes.
    if !existing
        && t.clauses.len() > 1
        && t.has(&["prefere"])
        && t.clauses.iter().all(|s| assertion(s, None).is_some())
    {
        return vec![];
    }
    let paired = t.clauses.len() > 1;
    for clause in &t.clauses {
        let s = unmarked(tidy(clause));
        let contextual =
            existing || !group.is_empty() || paired && t.has(&["prefere", "veut", "veux"]);
        // An imperative in another sentence is not an implicit name.
        let elided = !group.is_empty() && re(r"(?i)^(?:et |moi |moi,|ma |mon )").is_match(s);
        if let Some(row) = assignment(s, contextual, elided) {
            group.push(row);
        } else if split.is_match(s) {
            if let Some(parts) = split
                .split(s)
                .enumerate()
                .map(|(index, part)| assignment(part, true, index > 0))
                .collect::<Option<Vec<_>>>()
            {
                group.extend(parts);
            }
        }
    }
    if !existing
        && group.len() == 1
        && !t.has(&[
            "prends", "prend", "choisi", "choisis", "choisit", "opte", "prendra", "prendrai",
        ])
    {
        // A general comment beginning with "pour moi" need not be an order.
        if !t.has(&["pour"])
            || t.has(&["c est"])
            || !re(r"(?i)^(?:du |de la |de l['’]|un |une |le |la |l['’]|les |des )")
                .is_match(&group[0].value)
        {
            return vec![];
        }
    }
    if !existing
        && group.len() > 1
        && !t.has(&[
            "pour", "prends", "prend", "choisi", "choisis", "choisit", "opte", "prendra",
            "prendrai", "prefere", "veut", "veux",
        ])
    {
        return vec![];
    }
    if group.len() > 4 || group.iter().any(|e| pronoun(&e.actor)) && group.len() != 1 {
        return vec![];
    }
    group
}

#[derive(Default)]
struct Choices {
    active: Vec<Choice>,
    // No ambiguous change is inserted into active. Its possible parents
    // survive an aside and can be filtered by an explicit answer.
    pending: Vec<Choice>,
    options: Option<([goal_graph::Constraint; 2], usize)>,
    selected: Option<usize>,
}

enum Update {
    Group(Vec<Choice>),
    Revision(Vec<Choice>),
    Alternatives([goal_graph::Constraint; 2]),
    Select(usize, Choice),
}

impl Choices {
    fn update(&self, t: &Turn) -> Option<Update> {
        // An answer may be a short name omitted by the salience tokenizer.
        let short_answer = !self.pending.is_empty()
            && !t.question
            && t.terms.is_empty()
            && t.n.split_whitespace().count() <= 3;
        if !(links::episode(t) || short_answer)
            || blocked(t)
            || t.has(&[
                "pas",
                "ne",
                "jamais",
                "pense",
                "sans doute",
                "exemple",
                "probable",
                "peut",
                "pourrais",
                "voudrais",
                "budget",
                "projet",
                "objectif",
                "surement",
                "pretend",
                "a dit",
                "dit que",
                "je crois",
                "pourrait",
                "aimerais",
                "soin de",
                "en charge",
                "sources",
                "compare",
                "comparez",
                "consulte",
                "informations",
            ])
        {
            return None;
        }
        let s = tidy(&t.text);
        let body = unmarked(s);
        if t.has(&[
            "j hesite entre",
            "je dois choisir entre",
            "je peux choisir entre",
            "j ai deux options",
            "j ai deux choix",
            "j ai deux possibilites",
        ]) {
            let pair = options::candidates(body)?;
            if pair.iter().all(|p| nominal(&p.source))
                && key(&pair[0].source) != key(&pair[1].source)
            {
                return Some(Update::Alternatives(pair));
            }
            return None;
        }
        if let Some((pair, src)) = &self.options {
            let choice=re(r"(?i)^(?:bon|allez|d['’]accord|ça y est|je me suis décidé[e]?|j['’]ai décidé|c['’]est décidé)[ ,:]+").replace(body,"");
            let idx = if matches!(
                normal(&choice).as_str(),
                "l autre" | "je prends l autre" | "je choisis l autre" | "plutot l autre"
            ) {
                self.selected.map(|k| 1 - k)
            } else {
                options::selected(&choice, pair)
                    .or_else(|| options::selected(&format!("plutôt {choice}"), pair))
                    .map(|(k, _)| k)
            };
            if let Some(k) = idx {
                let mut row = Choice::new("toi".into(), &pair[k].source);
                if let Some(last) = self.active.iter().find(|r| {
                    self.selected.is_some() && r.actor == "toi" && r.evidence.contains(src)
                }) {
                    row = last.revised(&row.value);
                } else {
                    row.evidence.push(*src);
                }
                return Some(Update::Select(k, row));
            }
        }
        if !self.pending.is_empty() {
            let arg = re(
                r"(?i)^(?:(?:pour|je (?:te )?parl(?:e|ais) de|je voulais dire|c['’]est|celui de|celle de) )?(.+)$",
            )
            .captures(body)?;
            let who = normal(&shift(&arg[1]));
            let matching = self
                .pending
                .iter()
                .filter(|p| {
                    normal(&p.actor) == who
                        || p.previous.as_ref().is_some_and(|x| key(x) == key(&arg[1]))
                })
                .cloned()
                .collect::<Vec<_>>();
            if !matching.is_empty() {
                return Some(Update::Revision(matching));
            }
        }
        // An explicitly replaced value is an additional constraint. It
        // does not identify a person if several made the same choice.
        let replacement = re(r"(?i)^remplace (.+?) par (.+?)(?: pour ([\p{L}-]+))?$")
            .captures(body)
            .or_else(|| re(r"(?i)^à la place (.+?),\s*(.+)$").captures(body));
        if let Some(c) = replacement {
            if !nominal(&c[1]) || !nominal(&c[2]) {
                return None;
            }
            let old = key(&c[1]);
            let edits = self
                .active
                .iter()
                .filter(|r| {
                    key(&r.value) == old
                        && c.get(3)
                            .is_none_or(|a| matches_actor(&r.actor, &shift(a.as_str())))
                })
                .map(|r| r.revised(&c[2]))
                .collect::<Vec<_>>();
            return (!edits.is_empty()).then_some(Update::Revision(edits));
        }
        let mut group = assignments(t, !self.active.is_empty());
        if group.len() > 1 {
            if group.iter().enumerate().any(|(k, e)| {
                group[..k]
                    .iter()
                    .any(|p| normal(&p.actor) == normal(&e.actor))
            }) {
                return None;
            }
            for row in &mut group {
                if let Some(old) = self
                    .active
                    .iter()
                    .find(|p| normal(&p.actor) == normal(&row.actor))
                {
                    *row = old.revised(&row.value);
                }
            }
            return Some(Update::Group(group));
        }
        let (actor, value) = if let Some(row) = group.pop() {
            if !pronoun(&row.actor)
                && !self
                    .active
                    .iter()
                    .any(|p| normal(&p.actor) == normal(&row.actor))
            {
                return Some(Update::Group(vec![row]));
            }
            (Some(row.actor), row.value)
        } else if body != s
            && nominal(body)
            && re(r"(?i)^(?:du |de la |de l['’]|un |une |le |la |l['’]|les |des )").is_match(body)
        {
            (None, body.to_owned())
        } else {
            return None;
        };
        let edits = self
            .active
            .iter()
            .filter(|p| actor.as_ref().is_none_or(|a| matches_actor(&p.actor, a)))
            .map(|p| p.revised(&value))
            .collect::<Vec<_>>();
        (!edits.is_empty()).then_some(Update::Revision(edits))
    }

    fn replay(prior: &[Turn]) -> Self {
        Self::replay_with(prior, |_, _| None)
    }

    // Keep the historical recognizer and update laws for v5. A newer
    // projection can interleave its own proven edits in journal order.
    fn replay_with(prior: &[Turn], extra: impl Fn(&Self, &Turn) -> Option<Update>) -> Self {
        let mut state = Self::default();
        for (idx, t) in prior.iter().enumerate().rev() {
            let item = if t.parent.starts_with("mem_choice_")
                && matches!(
                    t.act.as_str(),
                    "grounding_v5_listen" | "grounding_v5_revise" | "grounding_v5_ask"
                ) {
                state.update(t)
            } else {
                extra(&state, t)
            };
            let Some(edit) = item else { continue };
            let asking = matches!(
                t.act.as_str(),
                "grounding_v5_ask" | "grounding_v6_ask" | "grounding_v7_ask"
            );
            let rows = match edit {
                Update::Alternatives(pair) => {
                    state.options = Some((pair, idx));
                    state.selected = None;
                    continue;
                }
                Update::Revision(mut edits) if edits.len() > 1 => {
                    if asking {
                        for choice in &mut edits {
                            choice.evidence.push(idx)
                        }
                        state.pending = edits;
                    }
                    continue;
                }
                _ if asking => continue,
                Update::Select(k, row) => {
                    state.selected = Some(k);
                    vec![row]
                }
                Update::Revision(rows) | Update::Group(rows) => {
                    if rows.iter().any(|r| r.actor == "toi") {
                        state.options = None;
                        state.selected = None;
                    }
                    rows
                }
            };
            // An unrelated declaration cannot add a candidate to an
            // earlier question, or consume its pending correction.
            if rows.iter().any(|r| {
                state
                    .pending
                    .iter()
                    .any(|p| normal(&p.actor) == normal(&r.actor))
            }) {
                state.pending.clear();
            }
            for mut row in rows {
                state
                    .active
                    .retain(|p| normal(&p.actor) != normal(&row.actor));
                row.evidence.push(idx);
                state.active.push(row);
            }
        }
        state
    }
}

enum Request {
    For(String),
    Who(String),
    All,
    Options,
    Other,
}

fn request(t: &Turn) -> Option<Request> {
    if !t.question && !t.has(&["redis moi", "rappelle moi", "rappelle nous"]) {
        return None;
    }
    let start = re(
        r"^(?:(?:au fait|bon|alors|donc|et|du coup|au final|au depart|avant|maintenant|finalement|redis moi|rappelle moi|rappelle nous|tu te souviens|tu te rappelles|qu est ce que|qu est ce qu|ce que|ce qu) )+",
    );
    let end = re(
        r"(?: (?:maintenant|au final|finalement|deja|au depart|avant|alors|du coup|s il te plait))+$",
    );
    let n = start.replace(&t.n, "");
    let n = end.replace(&n, "");
    // A reciprocal question targets the assistant, not the speaker.
    if matches!(
        n.as_ref(),
        "toi" | "vous" | "pour toi" | "pour vous" | "tu" | "et toi" | "et vous"
    ) {
        return None;
    }
    if matches!(
        n.as_ref(),
        "qui prend quoi"
            | "qui veut quoi"
            | "qui a choisi quoi"
            | "qui a pris quoi"
            | "qui prefere quoi"
            | "les choix"
            | "nos choix"
            | "quoi pour qui"
            | "quoi pour chacun"
            | "je sers quoi a qui"
            | "je sers quoi"
    ) {
        return Some(Request::All);
    }
    if re(r"^(?:(?:c etait|c est) quoi )?l autre(?: option| possibilite| choix)?$").is_match(&n) {
        return Some(Request::Other);
    }
    if re(r"\b(?:options|alternatives|possibilites|entre quoi|j hesitais|j hesite|deux choix)\b")
        .is_match(&n)
    {
        return Some(Request::Options);
    }
    let inverse = re(
        r"^(?:qui (?:prend|a pris|a choisi|veut|prefere|boit|mange) |pour qui |a qui je sers )(.+)$",
    );
    if let Some(c) = inverse.captures(&n) {
        return Some(Request::Who(key(&c[1])));
    }
    if let Some(c) = re(r"^(.+?) (?:c est )?pour qui$").captures(&n) {
        return Some(Request::Who(key(&c[1])));
    }
    if t.has(&["l une de nous", "l un de nous", "quelqu un", "quelqu une"])
        && t.has(&["pour", "prend", "veut", "sers", "sortir", "sors"])
    {
        return Some(Request::All);
    }
    if matches!(
        n.as_ref(),
        "je lui sers quoi"
            | "je lui donne quoi"
            | "je lui apporte quoi"
            | "je lui prends quoi"
            | "je lui prepare quoi"
            | "lui"
            | "elle"
            | "il"
    ) {
        return Some(Request::For("lui".into()));
    }
    if matches!(
        n.as_ref(),
        "mon choix"
            | "quel est mon choix"
            | "quel etait mon choix"
            | "j ai choisi"
            | "j ai pris"
            | "j avais choisi"
            | "j avais pris"
            | "moi"
            | "je prends"
            | "je prefere"
            | "mon choix c est quoi"
            | "c est quoi mon choix"
            | "j ai retenu quoi"
    ) {
        return Some(Request::For("toi".into()));
    }
    let target = re(concat!(
        r"^(?:(?:quoi|quel choix|quelle boisson|je (?:sers|donne|prepare|prends|apporte) quoi|c est quoi) )?(?:pour|a|le choix de) (.+)$|",
        r"^(?:que |quoi )?(.+?) (?:prends?|prendrai?|prenai[ts]|veu[xt]|prefere|choisi[st]|ai choisi|a choisi|a pris|ai pris|avais choisi|avait choisi|avais pris|avait pris|boit)(?: quoi)?$"
    ));
    if let Some(c) = target.captures(&n) {
        let actor = c.get(1).or_else(|| c.get(2))?.as_str();
        return Some(Request::For(match actor {
            "je" | "moi" | "j" => "toi".into(),
            "elle" | "il" | "lui" => "lui".into(),
            "tu" | "toi" | "vous" | "nous" | "on" => return None,
            _ => shift(actor),
        }));
    }
    if t.n.starts_with("et ") && n.split_whitespace().count() <= 3 {
        return Some(Request::For(shift(&n)));
    }
    None
}

fn summary(rows: &[Choice], mode: Mode) -> Idea {
    let mut i = Idea::new("mem_choice_group", mode, None, 16);
    let mut names = vec![];
    for row in rows {
        i = row.attach(i);
        names.push(format!("{} pour {}", shift(&row.value), row.actor));
    }
    i.slot("distribution", join(&names, "et"))
}
fn alternatives(pair: &[goal_graph::Constraint; 2], idx: Option<usize>) -> Idea {
    Idea::new(
        "mem_choice_options",
        if idx.is_some() { Mode::Read } else { Mode::Ask },
        idx,
        16,
    )
    .slot("first", &pair[0].source)
    .slot("second", &pair[1].source)
}

fn reading(t: &Turn, prior: &[Turn]) -> Option<Idea> {
    if prior
        .iter()
        .any(|p| p.act.contains("goal_") || p.act.starts_with("project_"))
    {
        return None;
    }
    if !prior.iter().any(|p| p.act.starts_with("grounding_v5_"))
        && !t.has(&[
            "prends",
            "prend",
            "prendrai",
            "prendra",
            "prefere",
            "choisi",
            "choisis",
            "choisit",
            "choisir",
            "opte",
            "hesite",
            "options",
            "choix",
            "possibilites",
            "veux",
            "veut",
            "pour",
        ])
    {
        return None;
    }
    if !t.question
        && t.has(&["je veux", "je voudrais", "mon projet", "mon objectif"])
        && project_dialogue::start_preview(&t.text).is_some()
    {
        return None;
    }
    let state = Choices::replay(prior);
    if let Some(update) = state.update(t) {
        return Some(match update {
            Update::Alternatives(pair) => alternatives(&pair, None),
            Update::Group(group) => summary(&group, Mode::Tell),
            Update::Revision(_) | Update::Select(..) => {
                Idea::new("mem_choice_edit", Mode::Revise, None, 17)
                    .slot("variable", "choice_actor")
            }
        });
    }
    let asked = request(t);
    if let Some((pair, idx)) = &state.options {
        if let (Some(k), Some(Request::Other)) = (state.selected, &asked) {
            let row = state
                .active
                .iter()
                .find(|r| r.actor == "toi" && r.evidence.contains(idx))?;
            return Some(
                row.attach(Idea::new("mem_choice_other", Mode::Read, None, 16))
                    .slot("value", &pair[1 - k].source),
            );
        }
        if matches!(asked, Some(Request::Options | Request::Other))
            || state.selected.is_none() && matches!(asked,Some(Request::For(ref a)) if a=="toi")
        {
            return Some(alternatives(pair, Some(*idx)));
        }
    }
    if state.active.is_empty() {
        return None;
    }
    let resumed = prior
        .iter()
        .enumerate()
        .take_while(|(_, p)| {
            !(p.act == "grounding_v5_recall"
                && (request(p).is_some()
                    || state
                        .active
                        .iter()
                        .any(|r| normal(&r.actor) == normal(&shift(tidy(&p.text))))))
        })
        .find(|(_, p)| {
            p.act == "grounding_v5_ask" && p.question && matches!(request(p), Some(Request::For(_)))
        });
    let mut question = if let Some(q) = asked {
        q
    } else if !t.question
        && resumed.is_some()
        && state.active.iter().any(|p| {
            normal(&p.actor) == normal(&shift(tidy(&t.text)))
                && resumed.is_some_and(|(k, _)| p.evidence.last().is_some_and(|j| *j > k))
        })
    {
        Request::For(shift(tidy(&t.text)))
    } else {
        return None;
    };
    let past = t.has(&["avant", "au depart", "au debut", "auparavant"]);
    if matches!(question,Request::For(ref actor) if actor=="avant" || actor=="au depart") {
        question = Request::All;
    }
    let mut i =
        Idea::new("mem_choice_recall", Mode::Read, None, 16).slot("variable", "choice_value");
    if past {
        i = i.slot("past", true);
    }
    if let Some((idx, _)) = resumed.filter(|_| !t.question) {
        i = i.via(idx)
    }
    match question {
        Request::Options | Request::Other => None,
        Request::All if !past => Some(summary(&state.active, Mode::Read)),
        Request::All => Some(i),
        Request::Who(value) => {
            let peers = state
                .active
                .iter()
                .filter(|p| key(&p.value) == value)
                .cloned()
                .collect::<Vec<_>>();
            if !past && peers.len() > 1 {
                Some(summary(&peers, Mode::Read))
            } else {
                Some(i.slot("wanted", &value))
            }
        }
        Request::For(actor) => {
            let named = state
                .active
                .iter()
                .any(|p| normal(&p.actor) == normal(&actor));
            if !named
                && !pronoun(&actor)
                && !t.has(&[
                    "prend", "prends", "choisi", "prefere", "veut", "a pris", "sers",
                ])
            {
                return None;
            }
            Some(i.slot("person", actor))
        }
    }
}

pub(in super::super) fn extend(v: &View<'_>, ideas: &mut Vec<Idea>) {
    if let Some(i) = reading(&v.now, &v.prior) {
        if i.get("variable").is_some() {
            ideas.push(Idea::new("mem_choice_missing", Mode::Abstain, None, 12))
        }
        ideas.push(i)
    }
}

pub(in super::super) fn bind(v: &View<'_>, i: &Idea) -> Vec<Idea> {
    let state = Choices::replay(&v.prior);
    let mut forms = vec![];
    let rows = if i.mode == Mode::Revise {
        match state.update(&v.now) {
            Some(Update::Revision(edits)) => {
                // Refutation belongs to the solver. Even the excluded
                // bindings retain their own evidence in this receipt.
                for row in &state.pending {
                    if edits
                        .iter()
                        .any(|e| e.evidence == row.evidence && e.actor == row.actor)
                    {
                        continue;
                    }
                    if edits
                        .iter()
                        .any(|e| e.evidence.last() == row.evidence.last())
                    {
                        forms.push(
                            row.attach(i.clone())
                                .slot("actor", &row.actor)
                                .slot("value", &row.value)
                                .slot("incompatible", "different_participant"),
                        );
                    }
                }
                edits
            }
            Some(Update::Select(k, p)) => {
                if let Some((pair, _)) = &state.options {
                    forms.push(
                        p.attach(i.clone())
                            .slot("actor", &p.actor)
                            .slot("value", &pair[1 - k].source)
                            .slot("incompatible", "different_option"),
                    );
                }
                vec![p]
            }
            _ => return vec![],
        }
    } else {
        state.active
    };
    for row in rows {
        let value = if i.get("past").is_some() {
            let Some(p) = &row.previous else { continue };
            p
        } else {
            &row.value
        };
        let mut form = row
            .attach(i.clone())
            .slot("actor", &row.actor)
            .slot("value", value);
        if i.get("person")
            .is_some_and(|a| !matches_actor(&row.actor, a))
        {
            form = form.slot("incompatible", "different_participant")
        } else if i.get("wanted").is_some_and(|s| key(value) != s) {
            form = form.slot("incompatible", "different_value")
        }
        if i.mode == Mode::Revise {
            if let Some(old) = row.previous {
                form = form.slot("previous", old)
            }
        } else if !i.get("person").is_some_and(pronoun) {
            form = form.slot(
                "answer",
                if i.get("wanted").is_some() {
                    &row.actor
                } else {
                    value
                },
            )
        }
        forms.push(form)
    }
    forms
}

pub(in super::super) fn render(v: &View<'_>, i: &Idea) -> Option<String> {
    match i.kind {
        "mem_choice_missing" => Some("Je n’ai pas de choix confirmé pour cette demande.".into()),
        "mem_choice_group" => {
            let names = cap(i.get("distribution")?);
            let names = if v.formal {
                names.replace("pour toi", "pour vous")
            } else {
                names
            };
            Some(format!("{names}."))
        }
        "mem_choice_other" => Some(format!("L’autre possibilité, c’était {}.", i.get("value")?)),
        "mem_choice_options" => {
            let pair = format!("{} et {}", i.get("first")?, i.get("second")?);
            Some(match (i.mode, v.formal) {
                (Mode::Ask, true) => format!(
                    "Vous hésitez entre {pair}. Qu’est-ce qui pourrait vous aider à trancher ?"
                ),
                (Mode::Ask, false) => {
                    format!("Tu hésites entre {pair}. Qu’est-ce qui pourrait t’aider à trancher ?")
                }
                (_, true) => format!("Vous hésitiez entre {pair}."),
                (_, false) => format!("Tu hésitais entre {pair}."),
            })
        }
        "mem_choice_edit" | "mem_choice_recall" => {
            let who = i.get("actor")?;
            let who = if v.formal && who == "toi" {
                "vous"
            } else {
                who
            };
            let value = shift(i.get("value")?);
            let value = if re(r"^(?:Le |La |Les |Du |De |Des |Un |Une |L['’])").is_match(&value) {
                value[..1].to_lowercase() + &value[1..]
            } else {
                value
            };
            Some(if i.get("past").is_some() {
                format!("Avant, c’était {value} pour {who}.")
            } else {
                let verb = if value.starts_with("les ") || value.starts_with("des ") {
                    "ce sont"
                } else {
                    "c’est"
                };
                format!("Pour {who}, {verb} {value}.")
            })
        }
        _ => None,
    }
}
