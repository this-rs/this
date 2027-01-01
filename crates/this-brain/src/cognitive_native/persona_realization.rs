//! Isolated typed realization of admitted graph content. No prompt parser,
//! external actions, identity authentication, or alternative knowledge engine.
//! Integrate only after the native readback and proof verifier, not at the UI.
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Role {
    Persona,
    CurrentUser,
    #[expect(
        dead_code,
        reason = "Reserved typed entity and rule realization from the identity witness, not wired to free text"
    )]
    Entity(String),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Predicate {
    Name,
    Be,
    Have,
    Can,
    Like,
    Live,
    Prefer,
    Love,
    Dislike,
    Listen,
    Work,
    Play,
    Practice,
    Nickname,
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Proposition {
    pub role: Role,
    pub predicate: Predicate,
    pub object: String,
    pub truth: bool,
}
impl Proposition {
    fn valid(&self) -> bool {
        valid(&self.object, 220)
            && match &self.role {
                Role::Entity(s) => valid(s, 150),
                _ => true,
            }
    }
}
#[derive(Clone, Debug)]
pub struct Fact {
    pub scope: String,
    pub claim: String,
    pub record: String,
    pub value: Proposition,
    /// Direct user-supplied proposition, not an externally verified identity.
    pub direct: bool,
}
#[derive(Clone, Debug)]
#[expect(
    dead_code,
    reason = "Reserved typed entity and rule realization from the identity witness, not wired to free text"
)]
pub struct Rule {
    pub scope: String,
    pub record: String,
    pub premise: Proposition,
    pub conclusion: Proposition,
}
#[derive(Clone, Debug)]
pub struct Persona {
    pub formal: bool,
    pub scope: String,
    pub manifest: String,
    pub name: String,
    pub name_source: String,
    pub purposes: Vec<String>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Who {
    Persona,
    CurrentUser,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IdentityMode {
    Name,
    Profile,
    Purpose,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[expect(
    dead_code,
    reason = "Reserved typed entity and rule realization from the identity witness, not wired to free text"
)]
pub enum Verdict {
    Follows,
    Unknown,
    Conflict,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Status {
    Answered,
    Partial,
    Unknown,
    Conflict,
}
#[derive(Clone, Debug)]
pub struct Narrative {
    pub status: Status,
    pub text: String,
    pub sources: Vec<String>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refusal {
    Scope,
    Evidence,
    Invalid,
    Budget,
}
fn valid(s: &str, max: usize) -> bool {
    !s.trim().is_empty()
        && s.len() <= max
        && s.trim() == s
        && !s
            .chars()
            .any(|c| c.is_control() || matches!(c, '.' | '?' | '!' | ';' | ':'))
}
fn digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
}
fn claim(s: &str) -> bool {
    let s = s.strip_prefix("p_").or_else(|| s.strip_prefix("n_p_"));
    s.is_some_and(|v| {
        v.len() == 24
            && v.bytes()
                .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
    })
}
fn scope_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && s.bytes()
            .all(|x| x.is_ascii_alphanumeric() || matches!(x, b'-' | b'_'))
}
fn list(xs: &[String]) -> String {
    match xs.len() {
        0 => String::new(),
        1 => xs[0].clone(),
        n => format!("{} et {}", xs[..n - 1].join(", "), xs[n - 1]),
    }
}
fn cap(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(x) => x.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}
/// Reusable person/polarity-based morphology. Object is from an admitted fact,
/// never generated from an utterance, quoted instructions, or a proof diagnostic.
fn clause(p: &Proposition) -> Result<String, Refusal> {
    addressed(p, false)
}

fn addressed(p: &Proposition, formal: bool) -> Result<String, Refusal> {
    if !p.valid() {
        return Err(Refusal::Invalid);
    }
    let s = match &p.role {
        Role::Persona => "je",
        Role::CurrentUser => "tu",
        Role::Entity(s) => s.as_str(),
    };
    use Predicate::*;
    // Participant descriptions are quoted in indirect speech. Keep user
    // names and declared nicknames distinct even under a register change.
    if p.role == Role::CurrentUser {
        let verb = match p.predicate {
            Name => ("t’appelles", "vous appelez"),
            Be => ("es", "êtes"),
            Have => ("as", "avez"),
            Can => ("peux", "pouvez"),
            Like => ("aimes", "aimez"),
            Live => ("habites", "habitez"),
            Prefer => ("préfères", "préférez"),
            Love => ("adores", "adorez"),
            Dislike => ("détestes", "détestez"),
            Listen => ("écoutes", "écoutez"),
            Work => ("travailles", "travaillez"),
            Play => ("joues", "jouez"),
            Practice => ("pratiques", "pratiquez"),
            Nickname => (
                "souhaites que je t’appelle",
                "souhaitez que je vous appelle",
            ),
        };
        let (subject, v) = if formal {
            ("vous", verb.1)
        } else {
            ("tu", verb.0)
        };
        let mut words = v.splitn(2, ' ');
        if p.truth {
            return Ok(format!("{subject} {v} {}", p.object));
        }
        let (head, tail) = if p.predicate == Nickname {
            (words.next().unwrap_or(v), words.next().unwrap_or(""))
        } else {
            (v, "")
        };
        let negation = if head.starts_with(['a', 'e', 'h', 'é', 'ê']) {
            "n’"
        } else {
            "ne "
        };
        let rest = if tail.is_empty() {
            String::new()
        } else {
            format!(" {tail}")
        };
        return Ok(format!("{subject} {negation}{head} pas{rest} {}", p.object));
    }
    let (sub, verb) = match (&p.role, p.predicate, p.truth) {
        (Role::Persona, Name, true) => ("je", "m’appelle"),
        (Role::Persona, Name, false) => ("je", "ne m’appelle pas"),
        (Role::Persona, Be, true) => ("je", "suis"),
        (Role::Persona, Be, false) => ("je", "ne suis pas"),
        (Role::Persona, Have, true) => ("j’", "ai"),
        (Role::Persona, Have, false) => ("je", "n’ai pas"),
        (Role::Persona, Can, true) => ("je", "peux"),
        (Role::Persona, Can, false) => ("je", "ne peux pas"),
        (Role::Persona, Like, true) => ("j’", "aime"),
        (Role::Persona, Like, false) => ("je", "n’aime pas"),
        (Role::Persona, Live, true) => ("j’", "habite"),
        (Role::Persona, Live, false) => ("je", "n’habite pas"),
        (_, Name, true) => (s, "s’appelle"),
        (_, Name, false) => (s, "ne s’appelle pas"),
        (_, Be, true) => (s, "est"),
        (_, Be, false) => (s, "n’est pas"),
        (_, Have, true) => (s, "a"),
        (_, Have, false) => (s, "n’a pas"),
        (_, Can, true) => (s, "peut"),
        (_, Can, false) => (s, "ne peut pas"),
        (_, Like, true) => (s, "aime"),
        (_, Like, false) => (s, "n’aime pas"),
        (_, Live, true) => (s, "habite"),
        (_, Live, false) => (s, "n’habite pas"),
        _ => return Err(Refusal::Scope),
    };
    Ok(format!(
        "{}{} {}",
        sub,
        if sub.ends_with('’') {
            verb.to_string()
        } else {
            format!(" {verb}")
        },
        p.object
    ))
}
fn complement(s: &str) -> String {
    let owned = ["Le ", "La ", "Les ", "Un ", "Une ", "Des ", "L’"]
        .iter()
        .find_map(|prefix| {
            s.strip_prefix(prefix)
                .map(|tail| format!("{}{}", prefix.to_lowercase(), tail))
        });
    let s = owned.as_deref().unwrap_or(s);
    let mut chars = s.chars();
    let first = chars.next().unwrap_or(' ');
    if "aeiouyàâäéèêëîïôöùûüAEIOUYÀÂÄÉÈÊËÎÏÔÖÙÛÜ".contains(first) {
        format!("qu’{s}")
    } else {
        format!("que {s}")
    }
}
fn evidence(scope: &str, f: &Fact) -> Result<(), Refusal> {
    if f.scope != scope {
        return Err(Refusal::Scope);
    }
    if !digest(&f.record) || !claim(&f.claim) || !f.value.valid() {
        return Err(Refusal::Evidence);
    }
    Ok(())
}
/// A read-only local participant lens. The caller must pass admitted facts from
/// the actual graph verifier. Persona name comes from a distinct manifest,
/// not a user-name observation. More than one positive current user name is
/// ambiguous until an explicit revision; neither is silently preferred.
pub fn identity(
    scope: &str,
    persona: &Persona,
    who: Who,
    mode: IdentityMode,
    facts: &[Fact],
) -> Result<Narrative, Refusal> {
    if !scope_ok(scope) || persona.scope != scope {
        return Err(Refusal::Scope);
    }
    if !valid(&persona.name, 150)
        || !valid(&persona.manifest, 80)
        || !(digest(&persona.name_source) || persona.name_source == "manifest_iris")
        || persona.purposes.len() > 8
        || persona.purposes.iter().any(|x| !valid(x, 100))
    {
        return Err(Refusal::Evidence);
    }
    if facts.len() > 32 {
        return Err(Refusal::Budget);
    }
    for f in facts {
        evidence(scope, f)?;
        if f.value.role != Role::CurrentUser {
            return Err(Refusal::Scope);
        }
    }
    if who == Who::Persona {
        let name = Proposition {
            role: Role::Persona,
            predicate: Predicate::Name,
            object: persona.name.clone(),
            truth: true,
        };
        let mut sources = vec![persona.name_source.clone()];
        let text = match mode {
            IdentityMode::Name => format!("{}.", cap(&clause(&name)?)),
            IdentityMode::Profile | IdentityMode::Purpose => {
                if !sources.contains(&"manifest_iris".into()) {
                    sources.push("manifest_iris".into())
                }
                if persona.purposes.is_empty() {
                    format!(
                        "{}. Mon rôle reste à préciser dans ce rhizome.",
                        cap(&clause(&name)?)
                    )
                } else {
                    format!(
                        "{}. Mon rôle déclaré est de {}.",
                        cap(&clause(&name)?),
                        list(&persona.purposes)
                    )
                }
            }
        };
        return Ok(Narrative {
            status: Status::Answered,
            text,
            sources,
        });
    }
    // Declared first-person observations only. Rules and extracted public text
    // are not independent authorization to identify this participant.
    let mut p = BTreeMap::<Proposition, BTreeSet<String>>::new();
    for f in facts.iter().filter(|x| x.direct) {
        p.entry(f.value.clone())
            .or_default()
            .insert(f.record.clone());
    }
    let speaker = if persona.formal {
        "Vous m’avez"
    } else {
        "Tu m’as"
    };
    let mut names = BTreeMap::<String, BTreeSet<String>>::new();
    let mut conflicts = vec![];
    for (q, r) in &p {
        if q.truth && q.predicate == Predicate::Name {
            names.insert(q.object.clone(), r.clone());
        }
        let mut neg = q.clone();
        neg.truth = false;
        if q.truth && p.contains_key(&neg) {
            conflicts.push(q.clone());
        }
    }
    if !conflicts.is_empty() {
        let ids = conflicts
            .iter()
            .flat_map(|q| {
                let mut n = q.clone();
                n.truth = false;
                p[q].iter().chain(&p[&n]).cloned()
            })
            .collect::<BTreeSet<_>>();
        return Ok(Narrative {
            status: Status::Conflict,
            text: "Certaines déclarations se contredisent. Je ne peux pas trancher.".into(),
            sources: ids.into_iter().collect(),
        });
    }
    let mut out = vec![];
    let mut src = BTreeSet::new();
    let ambiguous = names.len() > 1;
    if ambiguous {
        for r in names.values() {
            src.extend(r.iter().cloned());
        }
        let xs = names.keys().cloned().collect::<Vec<_>>();
        out.push(format!(
            "{speaker} indiqué plusieurs noms possibles. Lequel retenir parmi {} ?",
            list(&xs)
        ));
    } else if let Some((name, ids)) = names.first_key_value() {
        src.extend(ids.iter().cloned());
        let q = Proposition {
            role: Role::CurrentUser,
            predicate: Predicate::Name,
            object: name.clone(),
            truth: true,
        };
        out.push(format!(
            "{speaker} indiqué {}.",
            complement(&addressed(&q, persona.formal)?)
        ));
    } else if mode == IdentityMode::Name {
        return Ok(Narrative {
            status: Status::Unknown,
            text: if persona.formal {"Je ne connais pas encore votre nom. Comment souhaitez-vous que je vous appelle ?"}else{"Je ne connais pas encore ton nom dans cette conversation. Si tu veux, dis-moi comment t’appeler."}.into(),
            sources: vec![],
        });
    }
    if mode != IdentityMode::Name {
        let mut facts = Vec::new();
        // Keep only active positive personal descriptions; the original negative
        // old-name statement is not current identity and must not be repeated.
        for (q, ids) in &p {
            if q.truth && q.predicate != Predicate::Name && facts.len() < 6 {
                facts.push(addressed(q, persona.formal)?);
                src.extend(ids.iter().cloned());
            }
        }
        if !facts.is_empty() {
            out.push(format!(
                "{speaker} {}dit {}.",
                if out.is_empty() { "" } else { "aussi " },
                list(&facts.iter().map(|x| complement(x)).collect::<Vec<_>>())
            ));
        }
    }
    if out.is_empty() {
        return Ok(Narrative{status:Status::Unknown,text:if persona.formal {"Je ne sais de vous que ce que vous me dites ici. Je n’ai pas encore de renseignements personnels."} else {"Je ne sais de toi que ce que tu choisis de me dire ici. Nous n’avons pas encore de faits personnels dans cette mémoire."}.into(),sources:vec![]});
    }
    Ok(Narrative {
        status: if ambiguous {
            if mode == IdentityMode::Name {
                Status::Conflict
            } else {
                Status::Partial
            }
        } else {
            Status::Answered
        },
        text: out.join(" "),
        sources: src.into_iter().collect(),
    })
}
/// A positive or negative proposition has already been checked by the native
/// Theory. Reconstruct the declared support path structurally, never verbalize
/// printed proof internals or evidence outside the admitted set.
#[expect(
    dead_code,
    reason = "Reserved typed entity and rule realization from the identity witness, not wired to free text"
)]
pub fn explain(
    scope: &str,
    verdict: Verdict,
    target: &Proposition,
    facts: &[Fact],
    rules: &[Rule],
) -> Result<Narrative, Refusal> {
    if !scope_ok(scope) || !target.valid() {
        return Err(Refusal::Invalid);
    }
    if facts.len() > 64 || rules.len() > 64 {
        return Err(Refusal::Budget);
    }
    for f in facts {
        evidence(scope, f)?;
    }
    for r in rules {
        if r.scope != scope {
            return Err(Refusal::Scope);
        }
        if !digest(&r.record) || !r.premise.valid() || !r.conclusion.valid() {
            return Err(Refusal::Evidence);
        }
    }
    match verdict {
        Verdict::Unknown => {
            return Ok(Narrative {
                status: Status::Unknown,
                text: format!(
                    "Je n’ai pas de preuve suffisante pour établir {}.",
                    complement(&clause(target)?)
                ),
                sources: vec![],
            });
        }
        Verdict::Conflict => {
            return Ok(Narrative {
                status: Status::Conflict,
                text: format!(
                    "Les déclarations pertinentes se contredisent. Je ne peux pas établir avec certitude {}.",
                    complement(&clause(target)?)
                ),
                sources: vec![],
            });
        }
        Verdict::Follows => {}
    }
    // Deterministic breadth-first proof-chain realization. Only direct
    // observations are roots; every next conclusion requires a declared rule.
    let mut path = BTreeMap::<Proposition, (String, Vec<(String, Proposition)>)>::new();
    for f in facts.iter().filter(|f| f.direct) {
        path.entry(f.value.clone())
            .or_insert((f.record.clone(), vec![]));
    }
    let mut rules = rules.to_vec();
    rules.sort_by(|a, b| a.record.cmp(&b.record));
    // Layers prevent order-dependent reasoning or cycle-only self-authorization.
    for _ in 0..=rules.len() {
        if path.contains_key(target) {
            break;
        }
        let mut added = BTreeMap::new();
        for r in &rules {
            if !path.contains_key(&r.conclusion) && !added.contains_key(&r.conclusion) {
                if let Some((root, p)) = path.get(&r.premise) {
                    if p.len() >= 12 {
                        continue;
                    }
                    let mut p = p.clone();
                    p.push((r.record.clone(), r.conclusion.clone()));
                    added.insert(r.conclusion.clone(), (root.clone(), p));
                }
            }
        }
        if added.is_empty() {
            break;
        }
        path.extend(added);
    }
    let (root, steps) = path.get(target).ok_or(Refusal::Evidence)?;
    let base = facts
        .iter()
        .find(|f| f.record == *root && f.direct)
        .ok_or(Refusal::Evidence)?;
    let mut src = vec![root.clone()];
    let mut text = format!("Tu m’as indiqué {}.", complement(&clause(&base.value)?));
    // Discourse grouping preserves proof order and every intermediate
    // proposition, without repeating a fixed proof-log prefix on each line.
    for (i, chunk) in steps.chunks(3).enumerate() {
        let mut clauses = Vec::new();
        for (rule, p) in chunk {
            src.push(rule.clone());
            clauses.push(complement(&clause(p)?));
        }
        let next = if i == 0 {
            if steps.len() == 1 {
                "D’après la règle que tu as donnée, cela implique"
            } else {
                "D’après les règles que tu as données, on en déduit successivement"
            }
        } else if (i + 1) * 3 >= steps.len() {
            "Enfin, on en déduit"
        } else {
            "En poursuivant ces règles, on obtient"
        };
        text.push_str(&format!(" {next} {}.", list(&clauses)));
    }
    Ok(Narrative {
        status: Status::Answered,
        text,
        sources: src,
    })
}
/// A tool declaration is not tool execution. Read-only capability realization
/// uses the exact declared contract kind and never elevates permissions.
#[derive(Clone, Debug)]
pub enum Capability {
    PublicRead {
        scope: String,
        source: String,
        max_sources: u8,
        requests: u32,
    },
    Document {
        scope: String,
        source: String,
    },
    PortraitControl {
        scope: String,
        source: String,
        controls: Vec<String>,
    },
}
pub fn capabilities(
    scope: &str,
    persona: &Persona,
    contracts: &[Capability],
) -> Result<Narrative, Refusal> {
    if contracts.len() > 3 {
        return Err(Refusal::Budget);
    }
    let mut result = identity(scope, persona, Who::Persona, IdentityMode::Purpose, &[])?;
    let mut actions = vec![];
    let mut seen = BTreeSet::new();
    let mut no_search = false;
    for c in contracts {
        let (sc, source, phrase) = match c {
            Capability::PublicRead {
                scope,
                source,
                max_sources,
                requests,
            } => {
                if source != "tool_public_search" || *max_sources == 0 || *max_sources > 3 {
                    return Err(Refusal::Evidence);
                }
                no_search = *requests == 0;
                (
                    scope,
                    source,
                    format!(
                        "consulter jusqu’à {max_sources} sources publiques en lecture seule, si {} la recherche",
                        if persona.formal {
                            "vous autorisez"
                        } else {
                            "tu autorises"
                        }
                    ),
                )
            }
            Capability::Document { scope, source } => {
                if source != "tool_document" {
                    return Err(Refusal::Evidence);
                }
                (
                    scope,
                    source,
                    "structurer une note à partir de sources déjà relues".into(),
                )
            }
            Capability::PortraitControl {
                scope,
                source,
                controls,
            } => {
                if source != "tool_avatar"
                    || controls.is_empty()
                    || controls.len() > 3
                    || controls.iter().any(|x| !valid(x, 30))
                {
                    return Err(Refusal::Evidence);
                }
                (
                    scope,
                    source,
                    format!(
                        "demander au portrait de modifier {}, sur demande explicite",
                        list(controls)
                    ),
                )
            }
        };
        if sc != scope {
            return Err(Refusal::Scope);
        }
        if !seen.insert(source.clone()) {
            return Err(Refusal::Evidence);
        }
        actions.push(phrase);
        result.sources.push(source.clone());
    }
    if !actions.is_empty() {
        result.text.push_str(&format!(" Les actions prévues comprennent : {}. Il s’agit des capacités déclarées, pas d’une preuve d’exécution.",list(&actions)));
    }
    if no_search {
        result
            .text
            .push_str(" Aucune recherche n’a encore été consignée dans cette conversation.");
    }
    Ok(result)
}
