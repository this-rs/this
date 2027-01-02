//! Compare explicitly signed propositions in two currently admitted source
//! excerpts. Source identity, retrieval version and byte spans remain exact.
//! No assertion about world truth or source authority follows. The comparator
//! is the prior typed source_lens, used only in its nonfunctional Member mode:
//! different values are not contradictions absent explicit incompatible truth.
use super::source_lens::{self, Atom, Claim, Relation, ResultKind, Version};
use super::*;

#[derive(Clone, Debug, Serialize)]
struct Receipt {
    record_digest: String,
    source_version: String,
    source_id: String,
    page_id: u64,
    title: String,
    url: String,
    received_at: String,
    byte_start: usize,
    byte_end: usize,
    quote: String,
    subject_key: String,
    proposition_key: String,
    positive: bool,
    anchor: String,
}

pub(super) fn request(text: &str) -> bool {
    let n = normal(text);
    let w: Vec<_> = n.split_whitespace().collect();
    if w.len() > 32
        || w.is_empty()
        || context_core::topic_shift(&n)
        || w.iter().any(|x| {
            [
                "mon",
                "ma",
                "mes",
                "prive",
                "prives",
                "privees",
                "notre",
                "nos",
                "ne",
                "pas",
                "jamais",
                "ouvre",
                "envoie",
                "achete",
                "commande",
                "execute",
                "executer",
                "lance",
                "cherche",
                "recherche",
                "construis",
                "cree",
                "modifie",
                "supprime",
                "connecte",
            ]
            .contains(x)
        })
    {
        return false;
    }
    let sources = w
        .iter()
        .any(|x| ["sources", "documents", "extraits", "articles"].contains(x));
    let operator = w.iter().any(|x| {
        [
            "compare",
            "comparer",
            "comparaison",
            "concordent",
            "concordance",
            "contredisent",
            "contradiction",
            "contradictoires",
            "opposition",
            "opposent",
            "commun",
            "communs",
            "difference",
            "differences",
            "divergence",
            "divergences",
            "convergence",
            "convergences",
            "accord",
            "desaccord",
        ]
        .contains(x)
    });
    let directed = text.trim_end().ends_with('?')
        || w.first().is_some_and(|x| {
            [
                "compare",
                "comparer",
                "comparez",
                "explique",
                "expliquer",
                "peux",
                "pourrais",
                "tu",
            ]
            .contains(x)
        })
        || w.starts_with(&["et", "compare"]);
    sources && operator && directed
}
fn active(records: &[Record]) -> Option<(&Record, &str, &[research::Source], &str)> {
    for r in records.iter().rev() {
        match &r.body {
            Event::ResearchResult {
                query,
                sources,
                received_at,
                ..
            } => return (!sources.is_empty()).then_some((r, query, sources, received_at)),
            Event::Episode { act, .. }
                if matches!(
                    act.as_str(),
                    "source_comparison"
                        | "context_source_followup"
                        | "greeting"
                        | "social"
                        | "social_exchange"
                        | "mood"
                ) => {}
            Event::Episode { .. }
            | Event::ResearchRequest { .. }
            | Event::ResearchFailure { .. }
            | Event::MethodStudy { .. } => return None,
            _ => {}
        }
    }
    None
}
fn explicit_claim(s: &str) -> Option<(Prop, bool)> {
    if s.chars().count() > 220
        || s.contains([';', ':', '?', '!', '«', '»', '"'])
        || speech_admission::classify(s, false).is_some()
    {
        return None;
    }
    let n = normal(s);
    let w: Vec<_> = n.split_whitespace().collect();
    // Reject scope-changing/conditional/quoted/reporting clauses. A remaining
    // proposition is still an annotation of the exact source, not a fact.
    if w.first()
        .is_none_or(|x| !["le", "la", "les", "l", "un", "une"].contains(x))
        || w.iter().any(|x| {
            [
                "si",
                "alors",
                "selon",
                "peutetre",
                "supposons",
                "imagine",
                "quand",
                "avant",
                "apres",
                "hier",
                "demain",
                "autrefois",
                "actuellement",
                "depuis",
                "puisque",
            ]
            .contains(x)
        })
    {
        return None;
    }
    let (p, positive) = relation(s, None)?;
    if !["est", "a", "peut"].contains(&p.predicate.as_str())
        || p.subject == "toi"
        || normal(&p.subject).split_whitespace().count() > 10
        || normal(&p.subject).split_whitespace().any(|x| {
            [
                "dit", "affirme", "rapporte", "que", "qui", "avait", "sera", "avait", "semble",
            ]
            .contains(&x)
        })
    {
        return None;
    }
    // Exact same proposition only; no functional/exclusivity inference from
    // a colour, material or membership word. Compound complements remain
    // opaque rather than being split into invented atomic claims.
    Some((p, positive))
}
fn receipts(anchor: &Record, source: &research::Source, received_at: &str) -> Option<Vec<Receipt>> {
    let source_version = hash(&(anchor.digest.as_str(), source)).ok()?;
    let source_id = format!("page_{}", source.page_id);
    let mut out = Vec::new();
    let mut start = 0;
    for (end, delim) in source
        .excerpt
        .char_indices()
        .filter(|(_, c)| matches!(c, '.' | '?' | '!'))
        .chain(std::iter::once((source.excerpt.len(), '.')))
    {
        if end < start {
            continue;
        }
        let raw = source.excerpt.get(start..end)?;
        let quote = raw.trim();
        let lo = start + raw.len() - raw.trim_start().len();
        let hi = lo + quote.len();
        start = end + delim.len_utf8();
        if delim != '.' || quote.is_empty() {
            continue;
        }
        let Some((p, positive)) = explicit_claim(quote) else {
            continue;
        };
        let subject_key = hash(&(anchor.digest.as_str(), normal(&p.subject))).ok()?;
        let proposition_key =
            hash(&(normal(&p.subject), p.predicate.as_str(), normal(&p.object))).ok()?;
        let span = hash(&(
            source_version.as_str(),
            lo,
            hi,
            quote,
            subject_key.as_str(),
            proposition_key.as_str(),
            positive,
        ))
        .ok()?;
        out.push(Receipt {
            record_digest: anchor.digest.clone(),
            source_version: source_version.clone(),
            source_id: source_id.clone(),
            page_id: source.page_id,
            title: source.title.clone(),
            url: source.url.clone(),
            received_at: received_at.into(),
            byte_start: lo,
            byte_end: hi,
            quote: quote.into(),
            subject_key,
            proposition_key,
            positive,
            anchor: span,
        });
        if out.len() > 8 {
            return None;
        }
    }
    Some(out)
}
#[derive(Clone)]
pub(super) struct Plan {
    pub parts: Vec<String>,
    pub proof: Value,
}
fn refuse(status: &str, text: &str, anchor: Option<&Record>) -> Plan {
    Plan {
        parts: vec![text.into()],
        proof: json!({"schema":"source-comparison/1","source_comparison":{"status":status,"authority":false,"world_truth":"open","record_digest":anchor.map(|r|&r.digest),"receipts":[],"scope":"currently admitted retrieved excerpts; no new search"}}),
    }
}
fn pair_proof(a: &str, b: &str, kind: &str) -> Result<Value> {
    let mut t = Theory::new();
    let x = t.claim(&format!("attributed_left_{}", &a[..24]))?;
    let y = t.claim(&format!("attributed_right_{}", &b[..24]))?;
    let q = t.claim(&format!("recorded_{kind}"))?;
    let world = t.claim("unattributed_world_truth")?;
    t.known(x)?;
    t.known(y)?;
    t.rule(resolve::Rule::when([x, y]).then([q]))?;
    let r = t.resolve(
        &Query {
            why: vec![q, world],
            ..Query::default()
        },
        resolve::Limits::DEFAULT,
    );
    let p = r.json(&t);
    if !r.known_holds()
        || !r.matches_theory(&t)
        || p["why"][0]["verdict"] != "follows"
        || p["why"][1]["verdict"] != "open"
    {
        return Err("preuve d’attribution incompatible".into());
    }
    Ok(json!({"left":a,"right":b,"kind":kind,"proof":p}))
}
pub(super) fn plan(text: &str, records: &[Record]) -> Option<Plan> {
    if !request(text) {
        return None;
    }
    let Some((anchor, topic, sources, received_at)) = active(records) else {
        return Some(refuse(
            "no_active_source",
            "Je n’ai pas deux extraits actifs à comparer dans ce contexte. Je peux comparer des références déjà reçues sans lancer de nouvelle recherche.",
            None,
        ));
    };
    let n = normal(text);
    if n.split_whitespace().any(|x| {
        [
            "hier",
            "demain",
            "avant",
            "autrefois",
            "precedemment",
            "ancienne",
            "anciennes",
            "historique",
            "publication",
            "date",
        ]
        .contains(&x)
    }) {
        return Some(refuse(
            "unsupported_time",
            "Je peux comparer les versions effectivement reçues, mais pas établir ce que les sources disaient à une autre date sans version attestée.",
            Some(anchor),
        ));
    }
    if sources.len() != 2 {
        return Some(refuse(
            "ambiguous_sources",
            "Je ne dispose pas d’une paire univoque de deux sources actives. Précise lesquelles tu veux comparer.",
            Some(anchor),
        ));
    }
    let Some(left) = receipts(anchor, &sources[0], received_at) else {
        return Some(refuse(
            "budget",
            "La première source dépasse le budget d’annotation exacte ; je ne tranche pas.",
            Some(anchor),
        ));
    };
    let Some(right) = receipts(anchor, &sources[1], received_at) else {
        return Some(refuse(
            "budget",
            "La seconde source dépasse le budget d’annotation exacte ; je ne tranche pas.",
            Some(anchor),
        ));
    };
    let version = |src: &research::Source, rs: &[Receipt]| -> Option<Version> {
        Some(Version {
            scope: anchor.digest.clone(),
            source: format!("page_{}", src.page_id),
            seq: anchor.seq,
            digest: hash(&(anchor.digest.as_str(), src)).ok()?,
            claims: rs
                .iter()
                .map(|r| Claim {
                    atom: Atom {
                        subject: r.subject_key.clone(),
                        relation: Relation::Member,
                        value: r.proposition_key.clone(),
                        positive: r.positive,
                    },
                    anchor: r.anchor.clone(),
                })
                .collect(),
        })
    };
    let vv = [version(&sources[0], &left)?, version(&sources[1], &right)?];
    let subjects = left
        .iter()
        .chain(&right)
        .map(|r| r.subject_key.as_str())
        .collect::<BTreeSet<_>>();
    let mut common = Vec::new();
    let mut opposition = Vec::new();
    let mut ambiguous = false;
    let mut findings = Vec::new();
    for subject in subjects {
        let f = source_lens::compare(
            &vv,
            &anchor.digest,
            &vv[0].source,
            &vv[1].source,
            anchor.seq,
            subject,
            Relation::Member,
        );
        if matches!(f.kind, ResultKind::Unverified | ResultKind::OutOfScope) {
            return Some(refuse(
                "unverified",
                "Les sources ou leurs versions ne sont pas univoques ; je ne tranche pas.",
                Some(anchor),
            ));
        }
        ambiguous |= f.kind == ResultKind::Ambiguous;
        common.extend(f.common_pairs.clone());
        opposition.extend(f.opposition_pairs.clone());
        findings.push(json!({"subject_key":subject,"kind":format!("{:?}",f.kind),"left_refs":f.left_refs,"right_refs":f.right_refs,"common_pairs":f.common_pairs,"opposition_pairs":f.opposition_pairs}));
    }
    let status = if ambiguous {
        "ambiguous"
    } else if !common.is_empty() && !opposition.is_empty() {
        "mixed"
    } else if !opposition.is_empty() {
        "opposition"
    } else if !common.is_empty() {
        "common"
    } else if left.is_empty() && right.is_empty() {
        "unknown"
    } else if right.is_empty() {
        "left_only"
    } else if left.is_empty() {
        "right_only"
    } else {
        "independent"
    };
    let intro = match status {
        "common" => {
            "Les deux extraits attribués concordent sur au moins une affirmation explicite, sans que cela prouve sa vérité."
        }
        "opposition" => {
            "Les deux extraits attribués affirment et nient la même proposition. Je conserve cette opposition sans choisir la vérité."
        }
        "mixed" => {
            "Les extraits comportent à la fois un point commun et une opposition explicite. Je ne les confonds pas."
        }
        "ambiguous" => {
            "Au moins une source comporte une affirmation et sa négation. Sa propre version est ambiguë ; je ne tranche pas."
        }
        "left_only" | "right_only" => {
            "Une seule source comporte une affirmation explicitement comparable. L’omission de l’autre n’est pas une réfutation."
        }
        "independent" => {
            "Les extraits attribués décrivent des affirmations différentes. Je n’ai pas établi de contradiction : des valeurs différentes peuvent coexister."
        }
        _ => {
            "Je ne trouve pas d’affirmation explicite comparable dans ces extraits ; je ne fabrique pas un accord ni une contradiction."
        }
    };
    let all = left.iter().chain(&right).collect::<Vec<_>>();
    let mut chosen = BTreeSet::<String>::new();
    let mut proofs = Vec::new();
    for (kind, pairs) in [("common", &common), ("opposition", &opposition)] {
        if let Some((a, b)) = pairs.first() {
            chosen.insert(a.clone());
            chosen.insert(b.clone());
            proofs.push(pair_proof(a, b, kind).ok()?);
        }
    }
    if chosen.is_empty() {
        if ambiguous {
            for rs in [&left, &right] {
                for a in rs {
                    if let Some(b) = rs.iter().find(|b| {
                        a.proposition_key == b.proposition_key && a.positive != b.positive
                    }) {
                        chosen.insert(a.anchor.clone());
                        chosen.insert(b.anchor.clone());
                    }
                }
            }
        }
        for rs in [&left, &right] {
            if let Some(r) = rs.first() {
                chosen.insert(r.anchor.clone());
            }
        }
    }
    let mut parts = vec![intro.into()];
    for r in all.iter().filter(|r| chosen.contains(&r.anchor)).take(4) {
        parts.push(format!(
            "{} indique : « {} ».",
            r.title.chars().take(65).collect::<String>(),
            r.quote
        ));
    }
    Some(Plan {
        parts,
        proof: json!({"schema":"source-comparison/1","source_comparison":{"status":status,"authority":false,"world_truth":"open","record_digest":anchor.digest,"topic":topic,"retrieved_at":received_at,"retrieval_seq":anchor.seq,"versions":[vv[0].digest,vv[1].digest],"receipts":all,"findings":findings,"common_pairs":common,"opposition_pairs":opposition,"attribution_proofs":proofs,"scope":"exact retrieved source excerpts; opaque nonfunctional signed atoms; not publication date or world truth"}}),
    })
}
#[allow(dead_code)]
pub(super) fn verify_episode(
    input: &str,
    output: &str,
    focus: &Option<Prop>,
    before: &[Record],
) -> Result<()> {
    if focus.is_some() {
        return Err("comparaison de sources devenue fait".into());
    }
    let (greeting, text) = discourse::greeting_prefix(input);
    let p = plan(text, before).ok_or("comparaison sans acte admis")?;
    let mut parts = p.parts;
    if let Some(g) = greeting {
        parts.insert(0, g);
    }
    let expected = compose("source_comparison", parts)?;
    if expected["text"].as_str() != Some(output) {
        return Err("comparaison attribuée divergente".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn next(s: &mut Value, text: &str, allow: bool) -> Value {
        let a=turn(&json!({"op":"turn","text":text,"records":s["records"],"actual_graph":s["graph"],"require_graph":true,"allow_public_research":allow})).unwrap();
        *s = a.clone();
        a
    }
    fn pair(a: &str, b: &str) -> Value {
        let mut s = turn(&json!({"op":"inspect","records":[]})).unwrap();
        let req = next(&mut s, "Recherche des informations sur Boral.", true);
        assert_eq!(req["act"], "research_request");
        turn(&json!({"op":"tool_result","request_id":req["tool_request"]["id"],"records":s["records"],"actual_graph":s["graph"],"require_graph":true,"received_at":"fixture","sources":[{"title":"A","url":"https://fr.wikipedia.org/wiki/Boral_A","page_id":891,"excerpt":a},{"title":"B","url":"https://fr.wikipedia.org/wiki/Boral_B","page_id":892,"excerpt":b}]})).unwrap()
    }
    #[test]
    fn attributed_pair_never_admits_world_truth_or_permission() {
        let mut s = pair(
            "Le vase de Boral est lourd.",
            "Le vase de Boral n’est pas lourd.",
        );
        let a = next(&mut s, "Les deux sources se contredisent-elles ?", true);
        assert_eq!(a["act"], "source_comparison", "{a}");
        let p = &a["world"]["source_comparison"];
        assert_eq!(p["status"], "opposition");
        assert_eq!(p["world_truth"], "open");
        assert_eq!(p["authority"], false);
        assert!(a["tool_request"].is_null());
        assert_eq!(
            p["attribution_proofs"][0]["proof"]["why"][0]["verdict"],
            "follows"
        );
        assert_eq!(
            p["attribution_proofs"][0]["proof"]["why"][1]["verdict"],
            "open"
        );
        assert_eq!(
            p["receipts"][1]["quote"],
            "Le vase de Boral n’est pas lourd"
        );
        let b = next(&mut s, "Compare les deux documents.", false);
        assert_eq!(b["world"]["source_comparison"]["status"], "opposition");
        assert_eq!(
            b["world"]["source_comparison"]["record_digest"],
            p["record_digest"]
        );
        next(&mut s, "Changeons de sujet.", false);
        let c = next(&mut s, "Compare les deux documents.", true);
        assert_eq!(
            c["world"]["source_comparison"]["status"],
            "no_active_source"
        );
        assert!(c["tool_request"].is_null());
    }
    #[test]
    fn different_values_are_not_exclusive_and_reports_are_inert() {
        let mut s = pair(
            "La plaque de Boral est rouge.",
            "La plaque de Boral est bleue.",
        );
        let a = next(&mut s, "Compare les sources.", false);
        assert_eq!(a["world"]["source_comparison"]["status"], "independent");
        let mut s = pair(
            "La plaque de Boral est rouge.",
            "Un rapport dit que la plaque de Boral est rouge.",
        );
        let b = next(&mut s, "Compare les sources.", false);
        assert_eq!(b["world"]["source_comparison"]["status"], "left_only");
        assert_eq!(
            b["world"]["source_comparison"]["receipts"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        let c = next(&mut s, "Compare les sources hier.", true);
        assert_eq!(
            c["world"]["source_comparison"]["status"],
            "unsupported_time"
        );
        assert!(c["tool_request"].is_null());
    }
}
