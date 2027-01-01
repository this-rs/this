//! Directed readings are local to the authenticated speaker window.
//! A loan has two ordered endpoints, either of which may be missing.
//! A duty only names the responsible person. Neither proves ownership.
use super::*;
pub(in crate::cognitive_native::grounding::frontier) mod allocation;

#[derive(Clone, Debug)]
struct Edge {
    object: String,
    role: &'static str,
    actor: String,
    peer: Option<String>,
    parents: Vec<usize>,
    replaces: Option<String>,
}

impl Edge {
    fn new(role: &'static str, actor: String, object: &str, peer: Option<String>) -> Option<Self> {
        let object = object.trim();
        if !valid_subject(object)
            || object.len() > 86
            || peer.as_ref() == Some(&actor)
            || normal(object).split_whitespace().any(|w| {
                matches!(
                    w,
                    "si" | "aurait"
                        | "doit"
                        | "puis"
                        | "jamais"
                        | "sans"
                        | "peut"
                        | "aucun"
                        | "aucune"
                        | "rien"
                        | "personne"
                        | "plutot"
                        | "non"
                        | "plus"
                        | "bien"
                        | "pas"
                        | "sur"
                        | "dans"
                        | "inconnu"
                )
            })
        {
            return None;
        }
        Some(Self {
            object: object.to_owned(),
            role,
            actor,
            peer,
            parents: vec![],
            replaces: None,
        })
    }
    fn loan(&self) -> bool {
        matches!(self.role, "lender" | "borrower")
    }
    fn other(&self) -> &'static str {
        if self.role == "lender" {
            "borrower"
        } else {
            "lender"
        }
    }
    fn insert(&self, mut i: Idea) -> Idea {
        if i.origin.is_none() {
            i.origin = self.parents.first().copied()
        }
        for &idx in &self.parents {
            i = i.via(idx)
        }
        i = i.slot("entity", &self.object).slot(self.role, &self.actor);
        if let Some(peer) = &self.peer {
            i = i.slot(self.other(), peer)
        }
        if let Some(old) = &self.replaces {
            i = i.slot("replaces", old)
        }
        i
    }
}
fn participant(s: &str) -> Option<String> {
    let s = s.trim();
    let n = normal(s);
    if matches!(n.as_str(), "je" | "moi" | "j" | "m") {
        return Some("toi".into());
    }
    if !valid_name(s)
        || matches!(
            n.as_str(),
            "lui"
                | "nous"
                | "on"
                | "tu"
                | "ils"
                | "elles"
                | "vous"
                | "toi"
                | "ce"
                | "merci"
                | "oui"
                | "non"
                | "personne"
                | "pardon"
                | "pareil"
                | "donc"
                | "demain"
                | "ensuite"
                | "hier"
                | "d accord"
                | "finalement"
                | "autre"
                | "quelqu un"
        )
    {
        return None;
    }
    if ["mon ", "ma "].iter().any(|p| n.starts_with(p)) {
        return Some(shift(s));
    }
    (s.chars().next()?.is_uppercase() && s.split_whitespace().count() == 1).then(|| s.to_owned())
}
fn object_label(object: &str) -> &str {
    let det = re(
        r"(?i)^(?:mes |ma |mon |ton |ta |tes |un |une |des |la |le |les |du |de la |l['’]|de l['’]|son |sa |ses |notre |nos )",
    );
    det.find(object).map_or(object, |m| &object[m.end()..])
}
// Strip possession when reversing roles. A lender's identity by
// itself never authorizes a possessive determiner.
fn definite(s: &str) -> String {
    let label = object_label(s);
    let prefix = s[..s.len() - label.len()].trim();
    let article = match normal(prefix).as_str() {
        "du" | "mon" | "son" | "un" => "le ",
        "de la" | "ma" | "sa" | "une" => "la ",
        "mes" | "ses" | "des" => "les ",
        "de l" | "l" => "l’",
        _ => return s.to_owned(),
    };
    if matches!(article, "le " | "la ")
        && label.starts_with(['a', 'e', 'i', 'o', 'u', 'é', 'è', 'ê', 'î', 'œ'])
    {
        format!("l’{label}")
    } else {
        format!("{article}{label}")
    }
}
fn loan(s: &str) -> Option<Edge> {
    let c = re(r"(?i)^(?:j['’]ai |((?:(?:mon|ma) )?[\p{L}-]+) (m['’])?a )(prêté|emprunté) (.+)$")
        .captures(s)?;
    let speaker = participant(c.get(1).map_or("je", |m| m.as_str()))?;
    let role = if normal(&c[3]) == "prete" {
        "lender"
    } else {
        "borrower"
    };
    let (obj, to) = if let Some((obj, p)) = c[4].rsplit_once(" à ") {
        if c.get(2).is_some() {
            return None;
        }
        (obj, Some(participant(p)?))
    } else {
        (&c[4], c.get(2).map(|_| "toi".into()))
    };
    Edge::new(role, speaker, obj, to)
}

// Only an overt responsibility verb (or a change from an explicitly
// named delegate) introduces an assignment. A statement of intent does
// not assert that a person has already carried out the task.
fn assignment(s: &str, elliptic: bool) -> Option<Edge> {
    let (s, old) = if let Some((s, p)) = s.rsplit_once(" à la place de ") {
        (s, Some(participant(p)?))
    } else {
        (s, None)
    };
    let c =
        re(r"(?i)^(?:c['’]est )?((?:(?:mon|ma) )?[\p{L}-]+)(?: qui)?(?:,)? (.+)$").captures(s)?;
    let actor = participant(&c[1])?;
    let tail = &c[2];
    let verb = re(
        r"(?i)^(?:[sm]['’](?:occupe|charge) |(?:suis|est) (?:responsable |chargé[e]? )|(?:(?:va|vais|doit|dois) )?(?:(?:[sm]['’](?:occuper|charger)|prendre soin) |(?:prend[s]?|prendre) en charge |(?:garder|surveiller|distraire|occuper|accompagner) ))",
    );
    let end = if let Some(m) = verb.find(tail) {
        m.end()
    } else if old.is_some() {
        re(r"(?i)^(?:fais|fait|prépare|gère|prends?|assure|organise|apporte|amène) ")
            .find(tail)?
            .end()
    } else if elliptic && re(r"(?i)^(?:du |de |des |d['’])").is_match(tail) {
        0
    } else {
        return None;
    };
    let obj = tail[end..].split(" pendant ").next()?.trim();
    let mut edge = Edge::new("delegate", actor, &definite(obj), None)?;
    edge.replaces = old;
    Some(edge)
}

fn statements(t: &Turn) -> Vec<Edge> {
    if !t.has(&[
        "prete",
        "emprunte",
        "occupe",
        "charge",
        "chargee",
        "responsable",
        "soin",
        "garder",
        "surveiller",
        "distraire",
        "occuper",
        "accompagner",
        "charger",
        "a la place de",
    ]) || !links::episode(t)
        || t.has(&[
            "ne",
            "pas",
            "rien",
            "jamais",
            "plus",
            "aurais",
            "peut",
            "pense",
            "dis",
            "sans",
            "probablement",
            "exemple",
            "imaginons",
            "peut etre",
        ])
        || speech_admission::admit(&t.text, false).is_some()
    {
        return vec![];
    }
    let mut out = vec![];
    for span in &t.clauses {
        let s = tidy(span);
        let prefix =
            re(r"(?i)^(?:non|en fait|finalement|plutôt|maintenant|correction|en réalité)[ ,:]+");
        let s = prefix.replace(s, "");
        let prev = out.last().is_some_and(|e: &Edge| e.role == "delegate");
        if let Some(e) = loan(&s).or_else(|| assignment(&s, prev)) {
            out.push(e)
        }
    }
    out
}
fn reversing(t: &Turn) -> bool {
    !t.question
        && t.has(&[
            "l inverse",
            "a l inverse",
            "le contraire",
            "l autre sens",
            "inverse les roles",
            "les roles sont inverses",
            "j ai inverse",
        ])
        && !t.has(&["pas", "si", "peut", "imagine", "crois", "pense", "suppose"])
        && t.n.split_whitespace().count() <= 9
}
fn question(t: &Turn) -> Option<&'static str> {
    if !t.question
        || !t.has(&["qui", "quelqu un", "quelle personne", "quelqu une"])
        || t.has(&[
            "pourquoi",
            "si",
            "penses",
            "crois",
            "deja rendu",
            "quand",
            "pourrait",
            "pouvait",
        ])
    {
        return None;
    }
    let slot = if t.has(&[
        "rendre",
        "rend",
        "rendra",
        "restitue",
        "restituer",
        "restituera",
    ]) {
        if t.has(&["a qui"]) {
            "lender"
        } else {
            "return"
        }
    } else if t.has(&["prete", "preter", "pret", "preteur", "preteuse"]) {
        if t.has(&["a qui"]) {
            "borrower"
        } else {
            "lender"
        }
    } else if t.has(&["emprunte", "emprunter", "emprunteur", "emprunteuse"]) {
        if t.has(&["a qui"]) {
            "lender"
        } else {
            "borrower"
        }
    } else if t.has(&["a qui", "de qui", "appartient", "proprietaire"]) {
        "owner"
    } else if t.has(&[
        "occupe",
        "occuper",
        "charge",
        "charger",
        "garde",
        "garder",
        "surveille",
        "surveiller",
        "distraire",
        "responsable",
        "gere",
        "gerer",
        "prepare",
        "fait",
        "apporte",
        "prend en charge",
        "soin",
        "accompagne",
        "accompagner",
    ]) {
        "delegate"
    } else {
        return None;
    };
    Some(slot)
}
fn relevant(e: &Edge, q: &str) -> bool {
    (q == "delegate") != e.loan()
}
fn matches_object(e: &Edge, t: &Turn) -> bool {
    contains_term(&t.n, &normal(object_label(&e.object)))
}

/// A pronoun alone can leave several rows live. An explicit noun narrows
/// this set; never fall back to another object when the noun is unknown.
fn implicit(t: &Turn) -> bool {
    t.terms.iter().all(|s| {
        matches!(
            s.as_str(),
            "rend"
                | "rendra"
                | "rendre"
                | "restitue"
                | "restituer"
                | "restituera"
                | "devra"
                | "doit"
                | "faut"
                | "dois"
                | "prete"
                | "preter"
                | "pret"
                | "preteur"
                | "preteuse"
                | "emprunte"
                | "emprunter"
                | "emprunteur"
                | "emprunteuse"
                | "appartient"
                | "proprietaire"
                | "coup"
                | "actuellement"
                | "maintenant"
                | "charge"
                | "charger"
                | "responsable"
                | "occupe"
                | "occuper"
                | "garde"
                | "garder"
                | "soin"
                | "gere"
                | "gerer"
                | "doivent"
                | "surveille"
                | "surveiller"
                | "final"
                | "quoi"
                | "sai"
        )
    })
}
fn missing(t: &Turn) -> Option<String> {
    if t.question || t.n.split_whitespace().count() > 4 {
        return None;
    }
    let s = tidy(&t.text);
    participant(
        s.strip_prefix("À ")
            .or_else(|| s.strip_prefix("à "))
            .unwrap_or(s),
    )
}
fn revision(t: &Turn, edges: &[Edge], previous: usize) -> Option<(usize, Edge)> {
    if t.question || !links::episode(t) {
        return None;
    }
    let swap = reversing(t);
    let mut candidates = edges
        .iter()
        .enumerate()
        .filter(|(_, e)| e.loan() && e.peer.is_some() == swap);
    let (k, e) = candidates.next()?;
    if candidates.next().is_some() {
        return None;
    }
    let mut e = e.clone();
    if swap {
        if e.parents.last() != Some(&previous) && !matches_object(&e, t) {
            return None;
        }
        e.role = e.other()
    } else {
        let name = missing(t)?;
        if name == e.actor || (e.parents.last() != Some(&previous) && !t.n.starts_with("a ")) {
            return None;
        }
        e.peer = Some(name)
    }
    Some((k, e))
}

fn history(prior: &[Turn]) -> Vec<Edge> {
    let mut edges = Vec::<Edge>::new();
    for (idx, t) in prior.iter().enumerate().rev() {
        if !matches!(
            t.act.as_str(),
            "grounding_v4_listen" | "grounding_v4_revise" | "grounding_v4_ask"
        ) {
            continue;
        }
        let mut new = statements(t);
        if new.is_empty() && t.act == "grounding_v4_revise" {
            if let Some((k, mut e)) = revision(t, &edges, idx + 1) {
                e.parents.push(idx);
                edges[k] = e
            }
        }
        for e in &mut new {
            if let Some(old) = &e.replaces {
                edges.retain(|p| {
                    let replaced = p.role == e.role
                        && normal(&p.actor) == normal(old)
                        && normal(object_label(&e.object)) == normal(object_label(&p.object));
                    if replaced {
                        e.parents.extend(&p.parents)
                    }
                    !replaced
                });
            }
            e.parents.push(idx)
        }
        edges.extend(new);
    }
    edges
}

fn resume(t: &Turn, prior: &[Turn]) -> Option<(usize, &'static str)> {
    if t.question || t.n.split_whitespace().count() > 6 {
        return None;
    }
    let (k, p) = prior
        .iter()
        .enumerate()
        .take_while(|(_, p)| {
            !matches!(
                p.act.as_str(),
                "grounding_v4_recall" | "grounding_v4_revise"
            )
        })
        .find(|(_, p)| p.act == "grounding_v4_ask")?;
    Some((k, question(p)?))
}
pub(super) fn guard(t: &Turn, records: &[Record]) -> bool {
    if !statements(t).is_empty() {
        return true;
    }
    let available=records.iter().rev().take(32).any(|p|{
        matches!(&p.body,Event::Episode{act,..} if matches!(act.as_str(),"grounding_v4_listen" | "grounding_v4_ask" | "grounding_v4_revise"))
    });
    if !available
        || (!reversing(t)
            && question(t).is_none()
            && (t.question || t.n.split_whitespace().count() > 6))
    {
        return false;
    }
    let prior = window(records);
    let edges = history(&prior);
    if let Some(slot) = question(t) {
        edges
            .iter()
            .any(|e| relevant(e, slot) && (matches_object(e, t) || implicit(t)))
    } else {
        revision(t, &edges, 0).is_some()
            || resume(t, &prior)
                .is_some_and(|(_, q)| edges.iter().any(|e| relevant(e, q) && matches_object(e, t)))
    }
}
pub(super) fn expand(v: &View<'_>, ideas: &mut Vec<Idea>) {
    let t = &v.now;
    let new = statements(t);
    if let Some(e) = new.first() {
        let mode = if e.loan() && e.peer.is_none() {
            Mode::Ask
        } else if e.replaces.is_some() {
            Mode::Revise
        } else {
            Mode::Tell
        };
        let mut i = e.insert(Idea::new("mem_role_introduce", mode, None, 14));
        if new.len() > 1 && new.iter().all(|e| e.role == "delegate") {
            let list = new
                .iter()
                .map(|e| format!("{} pour {}", e.actor, e.object))
                .collect::<Vec<_>>();
            i = i.slot("distribution", join(&list, "et"));
        }
        ideas.push(i);
        return;
    }
    let edges = history(&v.prior);
    if edges.is_empty() {
        return;
    }
    if let Some((_, e)) = revision(t, &edges, 0) {
        ideas.push(e.insert(Idea::new("mem_role_revise", Mode::Revise, None, 16)));
        return;
    }
    let (origin, slot) = if let Some(role) = question(t) {
        (None, role)
    } else if let Some((idx, role)) = resume(t, &v.prior) {
        if !edges.iter().any(|e| matches_object(e, t)) {
            return;
        }
        (Some(idx), role)
    } else {
        return;
    };
    if edges.iter().any(|e| relevant(e, slot)) {
        let mode = if slot == "owner" {
            Mode::Abstain
        } else {
            Mode::Read
        };
        ideas.push(Idea::new("mem_role_query", mode, origin, 15).slot("variable", slot));
        ideas.push(Idea::new("mem_role_gap", Mode::Abstain, origin, 11).slot("unresolved", slot));
    }
}

pub(super) fn bind(v: &View<'_>, i: &Idea) -> Vec<Idea> {
    let Some(q) = i.get("variable") else {
        return vec![];
    };
    let slot = match q {
        "return" => "borrower",
        "owner" => "lender",
        _ => q,
    };
    let mut forms = vec![];
    for e in history(&v.prior) {
        if !relevant(&e, q) {
            continue;
        }
        let named = matches_object(&e, &v.now);
        if !named && !implicit(&v.now) {
            continue;
        }
        let Some(actor) = (if e.role == slot {
            Some(&e.actor)
        } else {
            e.peer.as_ref()
        }) else {
            continue;
        };
        let mut row = e
            .insert(i.clone())
            .slot(
                if q == "owner" {
                    "known_lender"
                } else {
                    "answer"
                },
                actor,
            )
            .signal("explicit_reference", i64::from(named) * 3);
        if i.origin.is_none() {
            row.origin = e.parents.last().copied()
        }
        forms.push(row)
    }
    forms
}

fn describe_loan(i: &Idea) -> Option<String> {
    let obj = definite(i.get("entity")?);
    let (from, to) = (i.get("lender")?, i.get("borrower")?);
    Some(match (from, to) {
        ("toi", _) => format!("Tu as prêté {obj} à {to}."),
        (_, "toi") => format!("{} t’a prêté {obj}.", cap(from)),
        _ => format!("{} a prêté {obj} à {to}.", cap(from)),
    })
}
pub(super) fn render(_v: &View<'_>, i: &Idea) -> Option<String> {
    if i.kind.starts_with("mem_allocation_") {
        return allocation::render(i);
    }
    if i.kind == "mem_role_gap" {
        return Some("Tu ne m’as pas indiqué qui pour ce cas précis.".into());
    }
    if let Some(list) = i.get("distribution") {
        return Some(format!("Donc {list}."));
    }
    let obj = definite(i.get("entity")?);
    if let Some(actor) = i.get("delegate") {
        let old = i
            .get("replaces")
            .filter(|_| i.mode == Mode::Revise)
            .map_or_else(String::new, |s| format!(" à la place de {s}"));
        return Some(format!("Pour {obj}, c’est {actor}{old}."));
    }
    if i.mode == Mode::Ask {
        return Some(if i.get("lender").is_some() {
            format!("Qui a emprunté {obj} ?")
        } else {
            format!("Qui a prêté {obj} ?")
        });
    }
    Some(match i.get("variable") {
        Some("owner") => format!("{} Je ne sais pas à qui ça appartient.", describe_loan(i)?),
        Some("return") => {
            let to = i
                .get("lender")
                .map_or_else(String::new, |s| format!(" à {s}"));
            let by = i.get("borrower")?;
            if i.get("lender") == Some("toi") {
                format!("C’est à {by} de te rendre {obj}.")
            } else {
                format!("C’est à {by} de rendre {obj}{to}.")
            }
        }
        Some("borrower" | "lender") => {
            let actor = i.get("answer")?;
            let verb = if i.get("variable") == Some("lender") {
                "prêté"
            } else {
                "emprunté"
            };
            let aux = if actor == "toi" { "as" } else { "a" };
            format!("C’est {actor} qui {aux} {verb} {obj}.")
        }
        _ => describe_loan(i)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ask(turns: &[(&str, &str)], now: &str) -> Idea {
        let prior = turns
            .iter()
            .rev()
            .enumerate()
            .map(|(i, (text, act))| Turn::new(text, &i.to_string(), &format!("grounding_v4_{act}")))
            .collect();
        let m = Memory::replay(&[]);
        let view = View {
            now: Turn::new(now, "", ""),
            prior,
            memory: &m,
            formal: false,
        };
        let mut ideas = vec![];
        expand(&view, &mut ideas);
        choose::solve(&view, ideas).expect("directed reading").0
    }

    #[test]
    fn direction_revision_does_not_confer_title() {
        let turns = [
            ("Lina a prêté le hamac à Elsa.", "listen"),
            ("Pardon, c’est l’inverse.", "revise"),
        ];
        let duty = ask(&turns, "Qui doit le rendre ?");
        assert_eq!(duty.get("answer"), Some("Lina"));
        assert_eq!(duty.support.len(), 2);
        let owner = ask(&turns, "À qui appartient le hamac ?");
        assert_eq!(owner.mode, Mode::Abstain);
        assert_eq!(owner.get("lender"), Some("Elsa"));
    }

    #[test]
    fn omitted_participant_requires_an_answer() {
        let loan = ("J’ai emprunté le projecteur.", "ask");
        let p = ask(&[], loan.0);
        assert_eq!(p.mode, Mode::Ask);
        let p = ask(
            &[loan, ("À Hélène.", "revise")],
            "Qui a prêté le projecteur ?",
        );
        assert_eq!(p.get("lender"), Some("Hélène"));
        assert_eq!(p.support.len(), 2);
        for text in [
            "Il paraît que Lina a prêté le vélo à Elsa.",
            "Si Lina a prêté le vélo à Elsa.",
            "« Lina a prêté le vélo à Elsa. »",
            "Lina n’a pas prêté le vélo à Elsa.",
        ] {
            assert!(statements(&Turn::new(text, "", "")).is_empty());
        }
    }

    #[test]
    fn distinguish_duties_and_replace_only_the_named_actor() {
        let mut prior = vec![("Nino s’occupe du linge, moi des plantes.", "listen")];
        assert_eq!(ask(&prior, "Qui s’en charge ?").mode, Mode::Ask);
        prior.push(("Qui s’en charge ?", "ask"));
        assert_eq!(ask(&prior, "Des plantes.").get("answer"), Some("toi"));
        prior.push(("Salomé s’occupe du linge à la place de Nino.", "revise"));
        let duty = ask(&prior, "Qui s’occupe du linge ?");
        assert_eq!(duty.get("answer"), Some("Salomé"));
        assert_eq!(duty.support.len(), 2);
        assert_eq!(
            ask(&prior, "Qui s’occupe des plantes ?").get("answer"),
            Some("toi")
        );
    }
}
