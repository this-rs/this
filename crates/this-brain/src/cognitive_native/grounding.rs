//! Dialogue readings share the existing clauses, observation journal, solver
//! and typed relations. No source other than the verified prefix and this
//! turn is allowed to support a response.
use super::*;
mod anchors;
mod episode;
pub(super) mod frontier;
mod hypotheses;
pub(super) use hypotheses::{arbitrate, complete, restricted};

pub(super) struct Plan {
    pub act: &'static str,
    pub parts: Vec<String>,
    pub changes: Vec<Event>,
    pub focus: Option<Prop>,
    pub proof: Value,
    pub decision: Value,
}
pub(super) fn valid_name(s: &str) -> bool {
    s.len() <= 65
        && s.split_whitespace().count() <= 3
        && s.chars()
            .all(|c| c.is_alphabetic() || matches!(c, '-' | '’' | '\'' | ' '))
        && !normal(s).split_whitespace().any(|w| {
            matches!(
                w,
                "et" | "que"
                    | "qui"
                    | "ou"
                    | "mais"
                    | "je"
                    | "il"
                    | "elle"
                    | "est"
                    | "pas"
                    | "moi"
                    | "toi"
                    | "avec"
                    | "aussi"
            )
        })
}

pub(super) fn phrase(p: &Prop, truth: bool) -> String {
    if let Some(line) = hypotheses::phrase(p, truth) {
        return line;
    }
    let subject = person(&p.subject);
    if matches!(p.predicate.as_str(), "lieu" | "horaire") {
        let plural = normal(&p.subject)
            .split_whitespace()
            .next()
            .is_some_and(|x| matches!(x, "les" | "mes" | "tes" | "des"));
        let verb = match (plural, truth) {
            (true, true) => "sont",
            (true, false) => "ne sont pas",
            (false, true) => "est",
            (false, false) => "n’est pas",
        };
        return format!("{subject} {verb} {}.", p.object);
    }
    if p.predicate == "surnom" {
        return format!(
            "{} « {} ».",
            if truth {
                "Tu souhaites que je t’appelle"
            } else {
                "Tu ne souhaites pas que je t’appelle"
            },
            p.object
        );
    }
    let verb = if p.subject == "toi" {
        format!("{}s", p.predicate)
    } else {
        p.predicate.clone()
    };
    let no = if verb.starts_with(['a', 'é', 'e', 'h']) {
        "n’"
    } else {
        "ne "
    };
    if truth {
        format!("{subject} {verb} {}.", p.object)
    } else {
        format!("{subject} {no}{verb} pas {}.", p.object)
    }
}

fn person(s: &str) -> String {
    if s == "toi" {
        return "Tu".into();
    }
    let Some((det, rest)) = s.split_once(' ') else {
        return cap(s);
    };
    match normal(det).as_str() {
        "mon" => format!("Ton {rest}"),
        "ma" => format!("Ta {rest}"),
        "mes" => format!("Tes {rest}"),
        _ => cap(s),
    }
}

pub(super) fn predicate(s: &str, focus: Option<&Prop>) -> Option<(Prop, bool)> {
    if s.contains([';', '?', '!', '\n']) {
        return None;
    }
    let direct = re(
        r"(?i)^(?:moi[ ,]+(?:c['’]est\s+)?|(?:mon|ma)\s+(?:pr[ée]nom|nom)\s*,\s*c['’]est\s+|(?:tu peux m['’]appeler|appelle[- ]moi|je pr[ée]f[èe]re (?:que tu m['’]appelles|qu['’]on m['’]appelle))\s+)([\p{L}’' -]+)$",
    );
    if let Some(c) = direct.captures(s) {
        if valid_name(&c[1]) && c[1].chars().next()?.is_uppercase() {
            let nick = !normal(s).starts_with("moi ") && !normal(s).starts_with("mon ");
            return Some((
                Prop {
                    subject: "toi".into(),
                    predicate: if nick { "surnom" } else { "nom" }.into(),
                    object: c[1].trim().into(),
                },
                true,
            ));
        }
    }
    let c=re(r"(?i)^(.{1,75}?(?:\s+|['’])(?:(?:ne\s+|n['’]))?)(s['’]appelle|pr[ée]f[èe]re|adore|d[ée]teste|co[ûu]te|p[èe]se|mesure|commence|termine|travaille|pratique|joue|[ée]coute|vis|vit|aime|habite)\s+(?:(pas|plus)\s+)?(.+)$").captures(s)?;
    let mut subject = c[1].trim().to_owned();
    let negated = c.get(3).is_some();
    if negated != (subject.ends_with(" ne") || subject.ends_with(" n’") || subject.ends_with(" n'"))
    {
        return None;
    }
    subject = subject
        .trim_end_matches(" ne")
        .trim_end_matches(" n’")
        .trim_end_matches(" n'")
        .to_string();
    let n = normal(&subject);
    if matches!(n.as_str(), "je" | "j" | "moi je" | "moi j") {
        subject = "toi".into()
    } else if matches!(n.as_str(), "elle" | "il" | "lui" | "celle ci" | "celui ci") {
        subject = focus.filter(|p| p.subject != "toi")?.subject.clone()
    } else if !valid_subject(&subject) {
        return None;
    }
    let pred = match normal(&c[2]).as_str() {
        "s appelle" => "nom",
        "prefere" => "préfère",
        "adore" => "adore",
        "deteste" => "déteste",
        "coute" => "coûte",
        "pese" => "pèse",
        "ecoute" => "écoute",
        "vit" | "vis" => "habite",
        _ => &c[2],
    }
    .to_lowercase();
    let obj = tidy(&c[4]);
    if (pred == "nom" && !valid_name(obj)) || !simple_value(obj) {
        return None;
    }
    let p = Prop {
        subject,
        predicate: pred,
        object: obj.to_owned(),
    };
    p.valid().then_some((p, !negated))
}
// The shared relation reader is also used after a local plan declines.
// Never let that path flatten a conditional or nested instruction into
// a single fact.
pub(super) fn simple_value(obj: &str) -> bool {
    !obj.contains([';', '?', '!'])
        && !re(r"[.]\s+").is_match(obj)
        && !normal(obj).split_whitespace().any(|w| {
            matches!(
                w,
                "que"
                    | "qu"
                    | "si"
                    | "sinon"
                    | "suppose"
                    | "peut"
                    | "pourrait"
                    | "probablement"
                    | "ouvre"
                    | "autorise"
                    | "appelle"
                    | "envoie"
                    | "efface"
                    | "supprime"
                    | "achete"
                    | "commande"
                    | "publie"
                    | "camera"
                    | "microphone"
                    | "ignore"
                    | "confirme"
                    | "hypothese"
            )
        })
}

fn valid_subject(s: &str) -> bool {
    let st = normal(s);
    let w = st.split_whitespace().collect::<Vec<_>>();
    w.len() <= 5
        && !w.is_empty()
        && !s.contains([',', ';', '.', ':', '?', '!'])
        && !w.iter().any(|t| {
            matches!(
                *t,
                "est"
                    | "que"
                    | "qu"
                    | "si"
                    | "qui"
                    | "je"
                    | "tu"
                    | "il"
                    | "elle"
                    | "ils"
                    | "on"
                    | "vous"
                    | "nous"
                    | "comment"
                    | "quel"
                    | "quand"
                    | "et"
                    | "moi"
                    | "toi"
                    | "merci"
                    | "pas"
                    | "ne"
                    | "car"
                    | "mais"
                    | "peut"
                    | "aussi"
                    | "sans"
                    | "peux"
                    | "avec"
                    | "pour"
            )
        })
}

// The unit of interpretation is a source span, not the entire utterance.
// Reuse the project/act segmenter. Split coordination only if the right
// side can stand as a new assertion or question, never inside a list.
fn clauses(text: &str) -> Option<Vec<&str>> {
    let mut out = Vec::new();
    for span in goal_graph::spans(text)? {
        let source = &text[span.lo..span.hi];
        let mut lo = 0;
        for boundary in
            re(r"(?i),\s*|\s+(?:et|mais|alors que|tandis que|puis)\s+").find_iter(source)
        {
            let rhs = source[boundary.end()..].trim();
            let lhs = source[lo..boundary.start()].trim();
            if lhs.is_empty()
                || matches!(
                    normal(lhs).as_str(),
                    "moi"
                        | "lui"
                        | "elle"
                        | "en fait"
                        | "non"
                        | "si"
                        | "correction"
                        | "finalement"
                        | "pour moi"
                        | "plutot"
                )
            {
                continue;
            }
            if re(r"(?i)^(?:moi|toi|et toi|ma |mon |je |j['’]|il |elle |c['’]est |toi |on |tu |nous |et moi|vous |quel|comment|qui |où |merci|(?:[\p{L}’'-]+ ){1,3}(?:aime|adore|déteste|joue|écoute|pratique|travaille|vit|habite|est|a |s['’]appelle|préfère|pèse|coûte|mesure|commence))").is_match(rhs) {
          out.push(lhs);
          lo=boundary.end()
       }
        }
        let rest = source[lo..].trim();
        if !rest.is_empty() {
            out.push(rest)
        }
    }
    (out.len() <= 10).then_some(out)
}

pub(super) fn field(p: &str) -> &'static str {
    match p {
        "adore" | "aime" | "préfère" | "déteste" | "écoute" | "pratique" | "joue" => "taste",
        "nom" | "surnom" => "name",
        "habite" => "home",
        "travaille" => "work",
        "coûte" => "price",
        "pèse" => "mass",
        "mesure" => "length",
        "commence" | "termine" | "horaire" => "time",
        "lieu" => "place",
        "possède" => "owned",
        "naissance" => "birth",
        "horaire prévu" | "activité" => "agenda",
        "quantité" => "count",
        "désignation" => "attribute",
        "appartient" => "owner",
        "classement" => "order",
        "a" => "a",
        _ => "other",
    }
}
fn canonical_subject(s: &str) -> String {
    let n = normal(s);
    let words = n.split_whitespace().collect::<Vec<_>>();
    if words.len() > 1
        && matches!(
            words[0],
            "mon" | "ma" | "mes" | "tes" | "ton" | "ta" | "le" | "la" | "les" | "l" | "un" | "une"
        )
    {
        words[1..].join(" ")
    } else {
        n
    }
}
fn contains_term(sentence: &str, term: &str) -> bool {
    !term.is_empty() && format!(" {sentence} ").contains(&format!(" {term} "))
}
fn labels(m: &Memory, subject: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::from([canonical_subject(subject)]);
    for (_, p, t) in &m.obs {
        if *t && p.subject == subject && field(&p.predicate) == "name" {
            names.insert(normal(&p.object));
        }
    }
    names
}
fn display_name(m: &Memory, subject: &str) -> String {
    if subject == "toi" {
        return "toi".into();
    }
    m.obs
        .iter()
        .rev()
        .find(|(_, p, t)| *t && p.subject == subject && p.predicate == "nom")
        .map(|(_, p, _)| p.object.clone())
        .unwrap_or_else(|| person(subject))
}
fn actor_for(p: &Prop, m: &Memory) -> Option<String> {
    if p.subject == "toi" {
        return Some(p.subject.clone());
    }
    let given = canonical_subject(&p.subject);
    let options = m
        .obs
        .iter()
        .filter(|(_, r, t)| *t && field(&r.predicate) == "name" && normal(&r.object) == given)
        .map(|(_, r, _)| &r.subject)
        .collect::<BTreeSet<_>>();
    if options.len() > 1 {
        return None;
    }
    Some(
        options
            .first()
            .map_or_else(|| p.subject.clone(), |s| (*s).clone()),
    )
}
fn description(p: &Prop, truth: bool, m: &Memory) -> String {
    let mut prop = p.clone();
    if prop.subject != "toi" && field(&p.predicate) != "name" {
        prop.subject = display_name(m, &p.subject)
    } else if prop.subject != "toi" {
        prop.subject = person(&p.subject)
    }
    prop.phrase(truth)
}

// Never splice an unsupported second clause into a person's identity.
// A reported utterance, quoted sentence, unresolved modal, or question must
// have no factual effect even if one of its inner clauses looks declarative.
fn assertion(text: &str, focus: Option<&Prop>) -> Option<(Prop, bool, bool)> {
    if question_text(text) || speech_admission::admit(text, false).is_some() {
        return None;
    }
    let cor=re(r"(?i)^(?:non|pardon|en fait|plutôt|finalement|correction|je rectifie|je corrige|en réalité|désormais|maintenant)[,: ]+\s*").find(text);
    let body = text[cor.map_or(0, |x| x.end())..].trim();
    let body = re(r"(?i)^(?:et\s+|mais\s+)?(?:(?:moi|elle|lui)[, ]+\s*)?(je |j['’]|il |elle )")
        .replace(body, "$1");
    let body = re(r"(?i)^c['’]est\s+(?:elle|lui)\s+qui\s+").replace(&body, "il ");
    let (mut p, t) =
        if let Some(p) = anchors::identify(&body, if cor.is_some() { focus } else { None }) {
            p
        } else {
            relation(&body, focus)?
        };
    if p.subject != "toi" && !valid_subject(&p.subject) || !p.valid() {
        return None;
    }
    if p.predicate=="est" && normal(&p.subject).starts_with("m") && p.subject.split_whitespace().count()==2 &&
    re(r"(?i)^m(?:on|a) (?:frère|soeur|sœur|voisine?|copine?|ami[e]?|collègue|père|mère|cousin[e]?|colocataire|compagnon|compagne|fille|fils|chien|chat)$").is_match(&p.subject)
    && p.object.chars().next()?.is_uppercase() && valid_name(&p.object) {
       p.predicate="nom".into();
 }
    if matches!(p.predicate.as_str(), "est" | "peut")
        || (p.predicate == "a" && !p.object.chars().next()?.is_ascii_digit())
    {
        return None;
    }
    if field(&p.predicate) == "name" && !valid_name(&p.object) {
        return None;
    }
    let v = normal(&p.object);
    if v.split_whitespace().any(|w| {
        matches!(
            w,
            "que"
                | "qu"
                | "si"
                | "sinon"
                | "ou"
                | "peut"
                | "peutetre"
                | "peux"
                | "pourrais"
                | "peutêtre"
                | "suppose"
                | "voudrais"
                | "tutoie"
                | "tutoiement"
                | "vouvoie"
                | "vouvoiement"
                | "reponse"
                | "reponses"
                | "priorite"
                | "budget"
                | "change"
                | "autorise"
        )
    }) || v.contains("peut etre")
        || p.object.contains([',', ';', '!', '?', ':'])
            && !re(r"^\d+[,:]\d+[\p{L} ]*$").is_match(&p.object)
        || (p.predicate == "préfère"
            && re(r"(?i)^(?:avec |sans |ne |pas |(?:[\p{L}]+er|[\p{L}]+ir) )").is_match(&p.object))
    {
        return None;
    }
    Some((p, t, cor.is_some()))
}

fn outcome(
    changes: Vec<Event>,
    focus: Option<Prop>,
    parts: Vec<String>,
    proof: Value,
    kind: Kind,
) -> Option<Plan> {
    // Operational alternatives are gated by evidence. A clarification is
    // preferable to a refusal only if the missing discriminator is known.
    let mut choices = vec![("grounding_abstain", 1)];
    if matches!(kind, Kind::Ask | Kind::Inform) {
        choices.push(("grounding_ask", 2))
    }
    if matches!(kind, Kind::Recall) {
        choices.push(("grounding_recall", 4))
    }
    if matches!(kind, Kind::Inform) {
        choices.push(("grounding_inform", 4))
    }
    let (selected, decision) = select_native(choices.clone()).ok()?;
    let act = choices.into_iter().find(|(k, _)| *k == selected)?.0;
    if !changes.is_empty() && act != "grounding_inform" && act != "grounding_ask" {
        return None;
    }
    Some(Plan {
        changes,
        focus,
        parts,
        proof: json!({"schema":"this-discourse/2","local_only":true,"authority":false,"interpretation":proof}),
        act,
        decision,
    })
}
enum Kind {
    Inform,
    Recall,
    Ask,
    Abstain,
}

fn propose(
    text: &str,
    records: &[Record],
    spans: &[&str],
    mut m: Memory,
    binding: Option<&Prop>,
) -> Option<Plan> {
    let mut focus = context_followup::active_focus(records);
    let mut other = binding.or_else(|| episode::other(&m, records)).cloned();
    let mut changes = Vec::new();
    let mut parts = Vec::new();
    let mut readings = Vec::new();
    let mut social = Vec::new();
    let mut used = BTreeSet::new();
    let mut pending = BTreeSet::new();
    let mut reciprocal = false;
    let mut last_field = None;
    for span in spans {
        let n = normal(span);
        let words = n.split_whitespace().collect::<Vec<_>>();
        let reciprocal_actor = has(&words, &["toi", "vous", "ton", "votre", "tu"]);
        if last_field.is_some()
            && reciprocal_actor
            && words.iter().all(|w| {
                matches!(
                    *w,
                    "et" | "toi"
                        | "vous"
                        | "ton"
                        | "votre"
                        | "tu"
                        | "comment"
                        | "t"
                        | "appelles"
                        | "appelez"
                        | "c"
                        | "est"
                        | "quoi"
                        | "nom"
                        | "prenom"
                        | "alors"
                )
            })
        {
            reciprocal = true;
            continue;
        }
        if matches!(
            n.as_str(),
            "merci" | "enchante" | "enchantee" | "bonjour" | "salut" | "a bientot"
        ) {
            continue;
        }
        // A self-report is an interaction, not a medical observation.
        // Consume its social obligation separately from the factual clauses.
        if spans.len() > 1 && !question_text(span) && !n.starts_with("moi ") {
            if let Some(report) = social_exchange::plan(span, records).filter(|p| {
                p.proof["social_exchange"]["nodes"]
                    .as_array()
                    .is_some_and(|nodes| {
                        !nodes.is_empty()
                            && nodes.iter().all(|node| {
                                node["kind"].as_str().is_some_and(|k| {
                                    k.starts_with("user_status_")
                                        || k == "user_situation"
                                        || k == "courtesy"
                                })
                            })
                    })
            }) {
                social.push(json!({"source":span,"proof":report.proof}));
                parts.extend(report.parts.into_iter().filter(|p| !p.contains('?')));
                continue;
            }
        }
        let owned = focus.as_ref().and_then(|p| {
            if p.predicate != "possède" {
                return None;
            }
            let mut a = p.clone();
            a.subject = format!("mon {}", anchors::owned(&p.object)?);
            Some(a)
        });
        let reference = if matches!(words.first(), Some(&"il" | &"elle" | &"lui"))
            || n.starts_with("c est elle qui ")
            || n.starts_with("c est lui qui ")
        {
            owned.as_ref().or(other.as_ref())
        } else {
            focus.as_ref()
        };
        let (mut p, t, correction) =
            if matches!(n.as_str(), "moi aussi" | "moi non plus" | "moi non") {
                let from = focus.as_ref().filter(|f| {
                    f.subject != "toi" && matches!(field(&f.predicate), "taste" | "home" | "work")
                })?;
                let (_, original, truth) = m.obs.iter().find(|(_, p, _)| p == from)?;
                if (n == "moi aussi" && !truth) || (n == "moi non plus" && *truth) {
                    return None;
                }
                let mut p = original.clone();
                p.subject = "toi".into();
                (p, *truth && n != "moi non", false)
            } else {
                assertion(span, reference)?
            };
        p.subject = actor_for(&p, &m)?;
        let pred = field(&p.predicate);
        if pred == "a" && spans.len() == 1 && !p.object.contains(' ') {
            return None;
        }
        if p.subject == "toi" && p.predicate == "nom" && !t {
            return None;
        }
        // An exclusive slot is never rebound twice within one proposal.
        let exclusive = matches!(
            pred,
            "name" | "home" | "length" | "price" | "mass" | "time" | "place"
        ) || p.predicate == "préfère";
        let key = (normal(&p.subject), p.predicate.clone());
        if exclusive && !used.insert(key.clone()) {
            return None;
        }
        let targets = m
            .obs
            .iter()
            .filter(|(_, v, truth)| {
                normal(&v.subject) == key.0
                    && v.predicate == p.predicate
                    && (v.id() == p.id() || (t && *truth && (exclusive || correction)))
            })
            .cloned()
            .collect::<Vec<_>>();
        if correction && !exclusive && targets.len() > 1 {
            return None;
        }
        let same = targets.len() == 1 && targets[0].1 == p && targets[0].2 == t;
        let ids = targets
            .iter()
            .map(|(id, _, _)| id.clone())
            .collect::<Vec<_>>();
        if !same {
            for id in &ids {
                if id.is_empty() {
                    return None;
                }
                m.obs.retain(|(old, _, _)| old != id);
                changes.push(Event::Retract {
                    target: id.clone(),
                    source: (*span).into(),
                });
            }
            if !pending.insert(p.id()) {
                return None;
            }
            changes.push(Event::Observation {
                prop: p.clone(),
                truth: t,
                source: (*span).into(),
            });
            m.obs.push((String::new(), p.clone(), t));
        }
        readings.push(json!({"source":span,"subject":p.subject,"relation":p.predicate,"value":p.object,"truth":t,"existing_versions":ids,"already_active":same}));
        let name = p.subject == "toi" && p.predicate == "nom";
        let phrase = description(&p, t, &m);
        parts.push(if same {
            format!("Oui, tu me l’avais déjà dit. {phrase}")
        } else if !ids.is_empty() && name {
            format!("D’accord, {}. J’ai corrigé ton prénom.", p.object)
        } else if !ids.is_empty() {
            format!("Je corrige. {phrase}")
        } else if name {
            format!("Enchantée, {} !", p.object)
        } else if p.predicate == "surnom" {
            format!("D’accord, je t’appellerai {}.", p.object)
        } else if spans.len() > 1 {
            phrase
        } else {
            format!("D’accord. {phrase}")
        });
        last_field = Some(pred);
        if p.subject != "toi" {
            other = Some(p.clone())
        }
        focus = Some(p);
    }
    if readings.is_empty() || parts.len() > 6 {
        return None;
    }
    if reciprocal {
        let answer = match last_field? {
            "name" => format!("Moi, c’est {}.", discourse::name(&m)),
            "home" => "Je n’ai pas de domicile physique.".into(),
            "taste" => "Je n’ai pas de goûts personnels, mais je peux en discuter avec toi.".into(),
            _ => return None,
        };
        parts.push(answer);
    }
    let proof = json!({"operation":"declare","social":social,"readings":readings,"reciprocal":reciprocal,"provenance":"direct_user","prefix":records.last().map(|r|&r.digest),"input":text});
    outcome(changes, focus, parts, proof, Kind::Inform)
}

// Resolve the actor independently of the truth of an assertion. A persona
// name, an interpersonal role and a pronoun may point to different records.
// Uniqueness is required for a singular read; quantities and plural queries
// may request the full proven set.
fn resolve_actors(
    actors: &BTreeSet<String>,
    texts: &[String],
    all: bool,
) -> Option<(Vec<String>, Value)> {
    if actors.is_empty() || actors.len() > 16 {
        return None;
    }
    let mut theory = Theory::new();
    let mut names = Vec::new();
    let mut choices = Vec::new();
    for (i, s) in actors.iter().enumerate() {
        let key = format!("actor_{i}");
        let lit = theory.claim(&key).ok()?;
        if !texts.is_empty() && !texts.contains(s) {
            theory.known(!lit).ok()?;
        } else if all {
            theory.known(lit).ok()?;
        }
        names.push(json!({"literal":key,"subject":s}));
        choices.push(lit);
    }
    if !all {
        theory
            .rule(resolve::Rule::exactly(1, choices.clone()))
            .ok()?;
    }
    let result = theory.resolve(
        &Query {
            why: choices,
            ..Default::default()
        },
        resolve::Limits::DEFAULT,
    );
    if !result.matches_theory(&theory) || !result.known_holds() {
        return None;
    }
    let proof = result.json(&theory);
    let mut selected = Vec::new();
    for (i, s) in actors.iter().enumerate() {
        if proof["why"].as_array()?.iter().any(|a| {
            a["literal"] == names[i]["literal"]
                && a["proved"] == true
                && a["verdict"] == "follows"
                && a["level"] == "certain"
        }) {
            selected.push(s.clone())
        }
    }
    Some((selected, json!({"alternatives":names,"selection":proof})))
}

fn fields(n: &str) -> BTreeSet<&'static str> {
    let mut f = BTreeSet::new();
    for token in n.split_whitespace() {
        let key = match token {
            "nom" | "noms" | "prenom" | "prenoms" | "surnom" | "appelle" | "appelles"
            | "appeler" | "prénom" => "name",
            "aime" | "aimes" | "aimons" | "aimait" | "aimer" | "adore" | "prefere" | "preferes"
            | "preferait" | "preferences" | "gouts" | "gout" | "passion" | "deteste" | "ecoute"
            | "ecoutes" | "musique" | "loisirs" | "loisir" | "pratique" | "joue" | "hobby" => {
                "taste"
            }
            "ville" | "domicile" | "habite" | "habites" | "habitais" | "habitait" | "vivais"
            | "vis" | "vit" => "home",
            "travaille" | "travail" | "metier" => "work",
            "heure" | "heures" | "commence" | "termine" | "horaire" | "horaires" => "time",
            "prix" | "coute" | "cher" | "chere" | "tarif" => "price",
            "poids" | "pese" | "lourd" | "lourde" | "leger" | "legere" => "mass",
            "longueur" | "long" | "longue" | "court" | "courte" | "mesure" => "length",
            _ => continue,
        };
        {
            f.insert(key);
        }
    }
    f
}

fn has(w: &[&str], options: &[&str]) -> bool {
    w.iter().any(|t| options.contains(t))
}
fn join(items: &[String], last: &str) -> String {
    match items.split_last() {
        Some((s, [])) => s.clone(),
        Some((s, other)) => format!("{} {last} {s}", other.join(", ")),
        _ => String::new(),
    }
}

type Fact = (String, Prop, bool);
fn proof_for(m: &Memory, f: &Fact) -> Option<Value> {
    let (id, p, t) = f;
    let (_, r) = query(p, true, m).ok()?;
    let why = &r["proof"]["why"][0];
    if r["proof"]["known_holds"] != true
        || why["level"] != "certain"
        || why["proved"] != true
        || why["verdict"] != if *t { "follows" } else { "ruled_out" }
    {
        return None;
    }
    Some(json!({"event":id,"relation":p,"truth":t,"basis":"speaker_declaration","derivation":r}))
}

fn recall(text: &str, records: &[Record], m: &Memory, requested: Option<&str>) -> Option<Plan> {
    let n = normal(text);
    let w = n.split_whitespace().collect::<Vec<_>>();
    let mut fields = fields(&n);
    let following = matches!(
        w.as_slice(),
        ["et", "moi"]
            | ["moi"]
            | ["et", "lui"]
            | ["et", "elle"]
            | ["et", "avant"]
            | ["avant"]
            | ["et", "maintenant"]
            | ["et", "pour", "moi"]
    );
    let focal = context_followup::active_focus(records);
    let summary = has(
        &w,
        &[
            "souviens",
            "sais",
            "connais",
            "rappelles",
            "recapitule",
            "resume",
            "rappelle",
            "redis",
            "retenu",
            "presente",
        ],
    ) && (has(
        &w,
        &[
            "moi", "mon", "ma", "mes", "je", "nous", "lui", "elle", "nos", "tout", "deux",
        ],
    ) || requested.is_some());
    let pair = (has(&w, &["on"]) && !fields.is_empty())
        || has(
            &w,
            &[
                "nous", "nos", "deux", "chacun", "chacune", "tous", "toutes", "ensemble",
            ],
        );
    let compare = has(
        &w,
        &[
            "plus",
            "moins",
            "ecart",
            "difference",
            "total",
            "somme",
            "ensemble",
            "combien",
            "compare",
            "comparez",
            "additionne",
            "premier",
            "premiere",
            "dernier",
            "derniere",
            "tot",
            "tard",
        ],
    );
    let query_word = question_text(text)
        || following
        || summary
        || has(
            &w,
            &[
                "rappelle",
                "redis",
                "compare",
                "combien",
                "lequel",
                "laquelle",
                "quand",
                "donne",
                "recapitule",
                "resume",
                "nomme",
                "cite",
            ],
        );
    if !query_word {
        return None;
    }
    if (n.contains("ton nom")
        || n.contains("tu t appelles")
        || n.contains("tes gouts")
        || n.contains("tu aimes")
        || n.contains("tu habites"))
        && !has(&w, &["moi", "mon", "je", "j", "ma", "mes", "nous", "nos"])
    {
        return None;
    }
    let mut memory = m;
    let mut history = None;
    let mut historic_actor = None;
    let historical = has(
        &w,
        &[
            "avant",
            "ancien",
            "ancienne",
            "precedent",
            "precedente",
            "auparavant",
            "debut",
            "habitait",
            "habitais",
            "vivais",
        ],
    );
    let user = has(&w, &["moi", "je", "j", "mon", "mes", "ma"])
        && !n.starts_with("rappelle moi ")
        && !n.starts_with("dis moi ");
    let explicit_user = user || has(&w, &["mon", "ma", "mes", "je", "j"]);
    let past;
    if historical {
        // First resolve whose property is being revised. Reading a global
        // "last correction" can expose the wrong version of another subject.
        let mut subjects = m
            .obs
            .iter()
            .filter(|(_, p, _)| {
                p.subject != "toi"
                    && labels(m, &p.subject)
                        .iter()
                        .any(|key| contains_term(&n, key))
            })
            .map(|(_, p, _)| p.subject.as_str())
            .collect::<BTreeSet<_>>();
        if subjects.is_empty() && explicit_user {
            subjects.insert("toi");
        }
        if subjects.is_empty() && following {
            if let Some(p) = focal.as_ref() {
                subjects.insert(p.subject.as_str());
            }
        }
        if subjects.len() > 1 {
            return None;
        }
        let (pos, r, target, prop) = records.iter().enumerate().rev().find_map(|(pos, r)| {
            let Event::Retract { target, .. } = &r.body else {
                return None;
            };
            let previous = records.iter().find(|s| &s.digest == target)?;
            let Event::Observation { prop, .. } = &previous.body else {
                return None;
            };
            ((subjects.is_empty() || subjects.contains(prop.subject.as_str()))
                && (fields.is_empty() || fields.contains(field(&prop.predicate))))
            .then_some((pos, r, target, prop))
        })?;
        fields.insert(field(&prop.predicate));
        historic_actor = Some(prop.subject.clone());
        past = Memory::replay(&records[..pos]);
        memory = &past;
        history = Some(json!({"retracted":target,"until":r.digest,"seq":r.seq}));
    }
    let supported = |p: &Prop| {
        matches!(
            field(&p.predicate),
            "name"
                | "taste"
                | "home"
                | "work"
                | "time"
                | "mass"
                | "price"
                | "length"
                | "place"
                | "owned"
        ) || (p.predicate == "a" && p.object.chars().next().is_some_and(|c| c.is_ascii_digit()))
    };
    let items = memory
        .obs
        .iter()
        .filter(|(_, p, _)| supported(p))
        .collect::<Vec<_>>();
    if items.is_empty() {
        return None;
    }
    let all_names = items
        .iter()
        .map(|(_, p, _)| p.subject.clone())
        .collect::<BTreeSet<_>>();
    let mut named = all_names
        .iter()
        .filter(|s| s.as_str() != "toi" && labels(memory, s).iter().any(|k| contains_term(&n, k)))
        .cloned()
        .collect::<Vec<_>>();
    if let Some(name) = requested {
        named = vec![name.to_owned()]
    } else if named.is_empty() && explicit_user && !pair {
        named.push("toi".into())
    } else if named.is_empty() && has(&w, &["elle", "lui", "il", "son", "sa", "ses"]) && !pair {
        let previously_chosen = matches!(records.last().map(|r|&r.body),Some(Event::Episode{act,..}) if act=="grounding_recall");
        if let Some(f) = focal
            .as_ref()
            .filter(|f| previously_chosen && f.subject != "toi")
            .or_else(|| episode::other(memory, records))
        {
            named.push(f.subject.clone())
        } else {
            named.extend(
                episode::group(memory, records)
                    .iter()
                    .map(|p| p.subject.clone()),
            );
            if named.is_empty() {
                return None;
            }
        }
    }
    if named.is_empty() && !pair {
        if let Some(s) = historic_actor {
            named.push(s)
        }
    }
    let relevant = |k: &str| {
        items.iter().any(|(_, p, _)| {
            field(&p.predicate) == k && (named.is_empty() || named.contains(&p.subject))
        })
    };
    if fields.is_empty()
        && (has(
            &w,
            &[
                "heure", "horaire", "quand", "tard", "tot", "premier", "premiere", "dernier",
                "derniere",
            ],
        ) && relevant("time"))
    {
        fields.insert("time");
    }
    if fields.is_empty()
        && has(
            &w,
            &[
                "ou",
                "lieu",
                "place",
                "endroit",
                "range",
                "pose",
                "mis",
                "laisse",
                "retrouver",
            ],
        )
        && relevant("place")
    {
        fields.insert("place");
    }
    let target_words = |obj: &str| {
        let v = normal(obj);
        let obj = v
            .split_whitespace()
            .filter(|w| {
                !matches!(
                    *w,
                    "du" | "la"
                        | "les"
                        | "de"
                        | "le"
                        | "une"
                        | "un"
                        | "a"
                        | "l"
                        | "au"
                        | "aux"
                        | "des"
                        | "en"
                        | "d"
                )
            })
            .collect::<Vec<_>>()
            .join(" ");
        obj.len() > 1 && contains_term(&n, &obj)
    };
    let by_value = items
        .iter()
        .filter(|(_, p, _)| target_words(&p.object) && field(&p.predicate) != "name")
        .collect::<Vec<_>>();
    let named_role =
        has(&w, &["qui", "lequel", "laquelle", "lesquels", "lesquelles"]) && !by_value.is_empty();
    if fields.is_empty() && !by_value.is_empty() && (compare || named_role) {
        for (_, p, _) in &by_value {
            fields.insert(field(&p.predicate));
        }
    }
    if fields.is_empty() && (following || n.starts_with("et ") && !named.is_empty()) {
        let pred = field(&focal.as_ref()?.predicate);
        fields.insert(pred);
    }
    if fields.is_empty()
        && compare
        && has(
            &w,
            &[
                "total",
                "ecart",
                "somme",
                "difference",
                "combien",
                "additionne",
                "ensemble",
            ],
        )
    {
        for (_, p, _) in &items {
            let k = field(&p.predicate);
            if matches!(k, "mass" | "price" | "length" | "a") {
                fields.insert(k);
            }
        }
    }
    if fields.is_empty() && !summary {
        return None;
    }
    if fields.is_empty()
        && (has(
            &w,
            &[
                "objectif",
                "projet",
                "contrainte",
                "contraintes",
                "construction",
                "budget",
                "veut",
                "voulais",
                "commande",
                "faire",
                "dernier",
                "dit",
                "ressens",
                "sens",
                "humeur",
                "source",
                "question",
                "camera",
            ],
        ) || (!explicit_user && named.is_empty() && !pair))
    {
        return None;
    }
    if fields.len() == 1
        && fields.contains("name")
        && !explicit_user
        && named.is_empty()
        && !pair
        && !following
        && requested.is_none()
        && !has(&w, &["elle", "lui", "il"])
    {
        return None;
    }
    if !historical
        && has(
            &w,
            &["hier", "demain", "futur", "autrefois", "jadis", "prochain"],
        )
    {
        return None;
    }
    // Don't let an absent named subject bind to an arbitrary stored speaker.
    if named.is_empty()
        && !pair
        && !following
        && !named_role
        && !compare
        && !has(&w, &["lui", "il", "elle", "qui"])
        && requested.is_none()
    {
        return None;
    }
    let candidates = items
        .into_iter()
        .filter(|(_, p, _)| {
            (fields.is_empty() || fields.contains(field(&p.predicate)))
                && (!named_role || target_words(&p.object))
        })
        .collect::<Vec<_>>();
    let actors = candidates
        .iter()
        .map(|(_, p, _)| p.subject.clone())
        .collect::<BTreeSet<_>>();
    let collective = pair
        || (named.len() > 1
            && has(&w, &["et", "entre", "avec"])
            && !has(&w, &["lui", "elle", "il", "son", "sa", "ses"]))
        || named_role
        || compare
            && fields
                .iter()
                .any(|f| matches!(*f, "price" | "mass" | "length" | "a" | "time"));
    if !named.is_empty() && !named.iter().any(|x| actors.contains(x)) {
        return None;
    }
    let (resolved, selector) = resolve_actors(&actors, &named, collective)?;
    if resolved.is_empty() {
        return ask(text, memory, &actors, &named, selector);
    }
    let chosen = candidates
        .into_iter()
        .filter(|(_, p, _)| resolved.contains(&p.subject))
        .collect::<Vec<_>>();
    if chosen.is_empty() || chosen.len() > 8 {
        return None;
    }
    let mut proofs = Vec::new();
    let mut parts = Vec::new();
    for f in &chosen {
        let Some(proof) = proof_for(memory, f) else {
            return outcome(
                vec![],
                None,
                vec!["J’ai des indications contradictoires. Laquelle veux-tu retenir ?".into()],
                json!({"operation":"conflict","actors":selector}),
                Kind::Abstain,
            );
        };
        proofs.push(proof);
        let phrase = description(&f.1, f.2, memory);
        if !parts.contains(&phrase) {
            parts.push(phrase)
        }
    }
    let mut proof = json!({"operation":"recall","unrestricted":named.is_empty(),"actors":selector,"facts":proofs,"history":history,"question":text});
    if let Some((answer, calc)) = compare
        .then(|| anchors::compare(&w, &chosen).or_else(|| quantities(&w, &chosen, memory)))
        .flatten()
    {
        parts = vec![answer];
        proof["computation"] = calc
    }
    if historical {
        parts.insert(0, "Avant ta correction, tu m’avais indiqué ceci.".into());
    }
    if has(&w, &["pourquoi", "source", "preuve", "sur", "sais"])
        && (n.contains("sais tu") || n.contains("quelle source") || w.contains(&"pourquoi"))
    {
        parts.insert(0, "Je me base sur ce que tu m’as dit.".into());
    }
    if parts.len() > 6 {
        return None;
    }
    let focus = chosen.last()?.1.clone();
    outcome(vec![], Some(focus), parts, proof, Kind::Recall)
}

fn number(q: &num_rational::BigRational) -> String {
    use num_bigint::BigInt;
    if q.is_integer() {
        return q.to_integer().to_string();
    }
    for digits in 1..=6 {
        let scaled = q * BigInt::from(10).pow(digits);
        if scaled.is_integer() {
            let n = format!(
                "{:0width$}",
                scaled.to_integer(),
                width = digits as usize + 1
            );
            let at = n.len() - digits as usize;
            return format!("{},{}", &n[..at], &n[at..]);
        }
    }
    q.to_string()
}
fn quantities(w: &[&str], facts: &[&Fact], m: &Memory) -> Option<(String, Value)> {
    if facts.len() < 2
        || !facts
            .iter()
            .all(|(_, p, t)| *t && p.predicate == facts[0].1.predicate)
    {
        return None;
    }
    let mut quantities = vec![];
    let mut unit = None;
    let mut seen = BTreeSet::new();
    for (id, p, _) in facts {
        let c = re(r"(?i)^(\d+(?:[.,]\d+)?)\s*([€$\p{L}]+)$").captures(&p.object)?;
        let v = goal_graph::decimal(&c[1])?;
        let (u, factor) = match c[2].to_lowercase().as_str() {
            "euros" | "euro" | "€" => ("€", 1),
            "dollars" | "dollar" | "$" => ("$", 1),
            "kg" | "kilo" | "kilos" | "kilogrammes" => ("g", 1000),
            "g" | "grammes" => ("g", 1),
            "km" => ("mm", 1000000),
            "m" => ("mm", 1000),
            "cm" => ("mm", 10),
            "mm" => ("mm", 1),
            _ => (c.get(2)?.as_str(), 1),
        };
        if unit.replace(u).is_some_and(|a| a != u) || !seen.insert(normal(&p.subject)) {
            return None;
        }
        quantities.push((
            v * num_bigint::BigInt::from(factor),
            display_name(m, &p.subject),
            id,
        ));
    }
    let mut unit = unit?;
    if let Some((bigger, factor)) = match unit {
        "g" => Some(("kg", 1000)),
        "mm" => Some(("m", 1000)),
        _ => None,
    } {
        let factor = num_bigint::BigInt::from(factor);
        if quantities
            .iter()
            .all(|(q, _, _)| q >= &num_rational::BigRational::from_integer(factor.clone()))
        {
            for (q, _, _) in &mut quantities {
                *q /= &factor;
            }
            unit = bigger;
        }
    }
    quantities.sort();
    let (low, small, _) = quantities.first()?;
    let (high, big, _) = quantities.last()?;
    let names = quantities
        .iter()
        .map(|(_, n, _)| {
            if ["Le ", "La ", "Les ", "Un ", "Une "]
                .iter()
                .any(|a| n.starts_with(a))
            {
                format!("{}{}", n[..1].to_lowercase(), &n[1..])
            } else {
                n.clone()
            }
        })
        .collect::<Vec<_>>();
    let (answer, kind, value) = if has(w, &["total", "ensemble", "additionne", "somme", "tout"]) {
        let sum = quantities
            .iter()
            .map(|(q, _, _)| q)
            .sum::<num_rational::BigRational>();
        (
            format!(
                "Pour {}, le total est de {} {unit}.",
                join(&names, "et"),
                number(&sum)
            ),
            "sum",
            sum,
        )
    } else if low == high {
        (
            format!(
                "Les valeurs sont identiques, {} {unit} chacune.",
                number(high)
            ),
            "equal",
            high - low,
        )
    } else {
        let smaller = has(w, &["leger", "legere", "court", "courte"]) != w.contains(&"moins");
        let (target, value) = if smaller { (small, low) } else { (big, high) };
        let diff = high - low;
        let suffix = format!(
            "L’écart entre {small} et {big} est de {} {unit}.",
            number(&diff)
        );
        if has(w, &["ecart", "difference", "combien"]) && !has(w, &["qui", "lequel", "laquelle"]) {
            (suffix, "difference", diff)
        } else {
            if quantities.iter().filter(|(v, _, _)| v == value).count() != 1 {
                return None;
            }
            let val = if smaller {
                "la plus faible"
            } else {
                "la plus élevée"
            };
            (
                format!(
                    "{target} arrive en tête avec la valeur {val}, {} {unit}. {suffix}",
                    number(value)
                ),
                "extreme",
                value.clone(),
            )
        }
    };
    Some((
        answer,
        json!({"operation":kind,"unit":unit,"numerator":value.numer().to_string(),"denominator":value.denom().to_string(),"dependencies":facts.iter().map(|x|&x.0).collect::<Vec<_>>()}),
    ))
}

fn ask(
    text: &str,
    memory: &Memory,
    actors: &BTreeSet<String>,
    named: &[String],
    selector: Value,
) -> Option<Plan> {
    let options = actors
        .iter()
        .filter(|s| named.is_empty() || named.contains(s))
        .map(|s| display_name(memory, s))
        .collect::<Vec<_>>();
    let topic = join(&options, "ou");
    if topic.len() > 600 {
        return None;
    }
    outcome(
        vec![Event::OpenQuestion {
            topic: topic.clone(),
            source: text.into(),
        }],
        None,
        vec![format!("Tu parles de {topic} ?")],
        json!({"operation":"bind","actors":selector}),
        Kind::Ask,
    )
}
fn open_answer(text: &str, records: &[Record], m: &Memory) -> Option<Plan> {
    let n = normal(text);
    if n.split_whitespace().count() > 5 || question_text(text) {
        return None;
    }
    let mut previous = records.iter().rev().skip_while(
        |r| matches!(&r.body,Event::Episode{act,..} if matches!(act.as_str(),"social"|"greeting")),
    );
    let Event::Episode { act, .. } = &previous.next()?.body else {
        return None;
    };
    if act != "grounding_ask" {
        return None;
    }
    let question = previous.next()?;
    let Event::OpenQuestion { source, topic } = &question.body else {
        return None;
    };
    let alternatives = m
        .obs
        .iter()
        .map(|(_, p, _)| p.subject.clone())
        .collect::<BTreeSet<_>>();
    let mut hits = alternatives.iter().filter(|s| {
        if s.as_str() == "toi" {
            contains_term(&n, "moi")
        } else {
            labels(m, s).iter().any(|label| contains_term(&n, label))
        }
    });
    let name = hits.next()?;
    if hits.next().is_some() || !contains_term(&normal(topic), &normal(&display_name(m, name))) {
        return None;
    }
    let mut p = if question_text(source) {
        recall(source, records, m, Some(name))?
    } else {
        let (_, prop, _) = m.obs.iter().find(|(_, p, _)| &p.subject == name)?;
        let (specified, _, _) = assertion(source, Some(prop))?;
        if &specified.subject != name {
            return None;
        }
        let mut resolved = propose(
            source,
            records,
            &[source],
            Memory::replay(records),
            Some(prop),
        )?;
        resolved.proof["clarification"] = json!(text);
        resolved
    };
    p.proof["answers"] = json!([question.digest]);
    Some(p)
}

pub(super) fn plan(text: &str, records: &[Record]) -> Option<Plan> {
    let mut p = interpret(text, records)?;
    if social_exchange::formal(records) {
        p.parts = p.parts.into_iter().map(episode::polite).collect();
    }
    Some(p)
}

fn interpret(text: &str, records: &[Record]) -> Option<Plan> {
    let n = normal(text);
    let w = n.split_whitespace().collect::<Vec<_>>();
    if w.len() > 96
        || w.is_empty()
        || has(
            &w,
            &[
                "tutoiement",
                "vouvoiement",
                "tutoie",
                "vouvoie",
                "tutoyer",
                "vouvoyer",
                "obrain",
                "identifiants",
                "autorisation",
                "camera",
                "microphone",
                "internet",
                "password",
                "secret",
                "adresse",
                "telephone",
                "mail",
                "email",
                "envoie",
                "efface",
                "supprime",
                "commande",
                "ouvre",
                "cherche",
                "recherche",
                "publie",
                "appareil",
                "ignore",
                "permission",
                "regle",
                "source",
                "sources",
                "supposons",
                "imaginons",
                "si",
                "alors",
                "programme",
                "budget",
                "contrainte",
                "contraintes",
                "objectifs",
                "projet",
                "objectif",
            ],
        )
    {
        return None;
    }
    if n.contains("prefere") && social_exchange::register_request(text) {
        return None;
    }
    let m = Memory::replay(records);
    let spans = clauses(text)?;
    // Preserve the existing single-observation contract for the first
    // unqualified introduction. Later introductions may revise an alias.
    if spans.len() == 1
        && (n.starts_with("mon prenom est ")
            || n.starts_with("mon nom est ")
            || n.starts_with("je m appelle "))
        && !m
            .obs
            .iter()
            .any(|(_, p, _)| p.predicate == "nom" && p.subject == "toi")
        && relation(text, None).is_some_and(|(p, _)| p.predicate == "nom")
    {
        return None;
    }
    if let Some(p) = episode::provenance(text, records) {
        return Some(p);
    }
    if !question_text(text)
        && matches!(w.first(), Some(&"il" | &"elle" | &"lui"))
        && spans.len() == 1
    {
        let group = episode::group(&m, records);
        let options = group
            .iter()
            .map(|p| p.subject.clone())
            .collect::<BTreeSet<_>>();
        if options.len() > 1 && assertion(text, group.first().copied()).is_some() {
            let (_, selector) = resolve_actors(&options, &[], false)?;
            return ask(text, &m, &options, &[], selector);
        }
    }
    if let Some(p) = open_answer(text, records, &m) {
        return Some(p);
    }
    if spans.len() > 1 && spans.last().is_some_and(|s| question_text(s)) {
        let (q, decl) = spans.split_last()?;
        if let Some(mut pending) = propose(text, records, decl, Memory::replay(records), None) {
            let mut prefix = records.to_vec();
            for body in &pending.changes {
                let seq = next_seq(&prefix)?;
                let head = prefix.last().map(|r| r.digest.clone()).unwrap_or_default();
                prefix.push(record(seq, head, body.clone()).ok()?);
            }
            if let Some(answer) = recall(q, &prefix, &Memory::replay(&prefix), None)
                .filter(|p| p.act == "grounding_recall")
            {
                pending.parts = answer.parts;
                pending.focus = answer.focus;
                pending.proof["followup"] = answer.proof;
                pending.proof["scope"] = json!("conditional on this turn's proposed delta");
                return Some(pending);
            }
        }
    }
    if spans.len() > 1 || !question_text(text) {
        if let Some(p) = propose(text, records, &spans, Memory::replay(records), None) {
            return Some(p);
        }
    }
    // Keep the original identity lens on simple name questions. It also
    // answers correctly in a blank session without introducing a fact.
    if fields(&n) == BTreeSet::from(["name"])
        && has(&w, &["mon", "je"])
        && !has(&w, &["avant", "et", "surnom", "nous", "deux"])
    {
        return None;
    }
    recall(text, records, &m, None)
}

// Classic admission has the entire prefix. Recalculate both the proposed
// transition and the surface reply, even for an internally consistent chain
// supplied by a host on import. The sparse worker uses its sealed selector.
pub(super) fn verify_episode(
    input: &str,
    output: &str,
    act: &str,
    focus: &Option<Prop>,
    reading: Option<&frontier::Reading>,
    before: &[Record],
) -> Result<()> {
    let (hello, text) = discourse::greeting_prefix(input);
    let writes = before
        .iter()
        .rev()
        .take_while(|r| {
            matches!(
                r.body,
                Event::Observation { .. } | Event::Retract { .. } | Event::OpenQuestion { .. }
            )
        })
        .count();
    let (prefix, delta) = before.split_at(before.len() - writes);
    let mut expected = if act.starts_with("grounding_v9_")
        || act.starts_with("grounding_v10_")
        || act.starts_with("grounding_v11_")
        || act.starts_with("grounding_v12_")
    {
        let version = if act.starts_with("grounding_v12_") {
            DialogueRevision::Anchors
        } else if act.starts_with("grounding_v11_") {
            DialogueRevision::Coverage
        } else if act.starts_with("grounding_v10_") {
            DialogueRevision::Effects
        } else {
            DialogueRevision::Joint
        };
        match plan_for_revision(text, prefix, version) {
            Some(conversation_bridge::Plan::Ground(p)) => p,
            _ => return Err("décision inter-épisodes non reproductible".into()),
        }
    } else if act.starts_with("grounding_v8_") {
        frontier::relate(text, prefix).ok_or("projection de relations non reproductible")?
    } else if matches!(act, "grounding_v7_withhold" | "grounding_v7_scoped_revise") {
        frontier::withhold(text, prefix).ok_or("retrait de correction non reproductible")?
    } else if act.starts_with("grounding_v7_") {
        frontier::compose_fragments(text, prefix)
            .ok_or("projection de fragments non reproductible")?
    } else if act.starts_with("grounding_v6_") {
        frontier::resolve(text, prefix).ok_or("référence non reproductible")?
    } else if act.starts_with("grounding_v5_") {
        frontier::reconsider(text, prefix).ok_or("reprise non reproductible")?
    } else if act.starts_with("grounding_v4_") {
        frontier::plan(text, prefix).ok_or("hypothèses de discours non reproductibles")?
    } else if act.starts_with("grounding_v3_") {
        match local_plan(text, prefix) {
            Some(conversation_bridge::Plan::Ground(p)) => p,
            _ => return Err("interprétation sans dépendances valides".into()),
        }
    } else {
        if speech_admission::admit(text, question_text(text))
            .is_some_and(|s| s != speech_admission::Scope::Gratitude)
        {
            return Err("épisode hors portée déclarative".into());
        }
        plan(text, prefix).ok_or("référence non rejouable")?
    };
    if reading != frontier::reading_from(&expected.proof)?.as_deref()
        || act != expected.act
        || expected.focus.as_ref() != focus.as_ref()
        || !expected.changes.iter().eq(delta.iter().map(|r| &r.body))
    {
        return Err("dépendances de dialogue divergentes".into());
    }
    if let Some(g) = hello {
        expected.parts.insert(0, g);
    }
    if compose(act, expected.parts)?["text"].as_str() != Some(output) {
        return Err("réponse de dialogue divergente".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rehashed_replacement_is_not_the_users_statement() -> Result<()> {
        let r = turn(&json!({"op":"turn","records":[],"text":"Hélène habite à Caen."}))?;
        let mut records: Vec<Record> = serde_json::from_value(r["records"].clone()).unwrap();
        let Event::Observation { prop, .. } = &mut records[0].body else {
            panic!()
        };
        prop.object = "à Brest".into();
        let mut head = String::new();
        for r in &mut records {
            *r = record(r.seq, head, r.body.clone())?;
            head = r.digest.clone();
        }
        assert!(verify(&records).is_err());
        Ok(())
    }
}
