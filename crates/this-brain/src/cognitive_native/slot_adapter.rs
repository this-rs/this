//! Experimental legacy-page adapter over exact, verified local journal and
//! Obrain projection. It is not a cross-user identity/authentication boundary.
//! Full native ContextArchive admission remains required for shared scopes.
use super::lexical_slot_lens as lex;
use super::temporal_lens as time;
use super::typed_referents as ids;
use super::*;
const ANNOTATIONS: &str = include_str!("slot_seed.tsv");
const VERSION_ID: u64 = 1;

fn words(s: &str) -> Vec<String> {
    normal(s).split_whitespace().map(str::to_owned).collect()
}
fn sha_bytes(s: &[u8]) -> [u8; 32] {
    Sha256::digest(s).into()
}
fn receipt_bytes(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?
    }
    Some(out)
}
fn model() -> Option<lex::Model> {
    let mut annotations = Vec::new();
    for (i, line) in ANNOTATIONS.lines().enumerate() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let mut f = line.split('\t');
        let role = match f.next()? {
            "question" => lex::Role::Question,
            "object" => lex::Role::Object,
            _ => return None,
        };
        let relation = f.next()?.to_owned();
        let tokens = words(f.next()?);
        if f.next().is_some() {
            return None;
        }
        annotations.push(lex::Annotation {
            evidence: format!("seed:{}:{}:{}", VERSION_ID, i, hash(&line).ok()?),
            role,
            relation,
            tokens,
        });
    }
    lex::Model::fit(
        &annotations,
        lex::Budget {
            annotations: 256,
            tokens_per_item: 128,
            feature_width: 3,
            candidate_props: 64,
        },
    )
    .ok()
}
/// Scope same-predicate corrections to an admitted lexical relation rather
/// than revoking every property expressed by être. This does not infer a
/// negative value or allow a lexical label to override a proof.
pub(super) fn same_slot(a: &Prop, b: &Prop) -> Option<bool> {
    let m = model()?;
    let x = m.object(&words(&a.object)).ok()?;
    let y = m.object(&words(&b.object)).ok()?;
    Some(x.relation == y.relation)
}
fn evidence(scope: &ids::ScopeKey, r: &Record) -> Option<ids::EvidenceRef> {
    Some(ids::EvidenceRef {
        scope: scope.clone(),
        seq: r.seq.into(),
        digest: receipt_bytes(&r.digest)?,
    })
}
fn alias_key(subject: &str) -> ids::AliasKey {
    let n = normal(subject);
    let s = n.split_whitespace().collect::<Vec<_>>();
    let skip = usize::from(
        s.first()
            .is_some_and(|x| ["le", "la", "les", "l", "un", "une"].contains(x)),
    );
    ids::AliasKey(s[skip..].join(" "))
}
struct LocalView {
    view: ids::AdmittedView,
    aliases: BTreeSet<ids::AliasKey>,
    by_entity: BTreeMap<ids::EntityId, String>,
}
/// Only native caller after verify(records) and exact graph equality may use this.
/// First explicit observation is an entity creation witness. The first typed
/// observation Episode binds its exact alias and selects focus. One actual
/// legacy Episode can carry both roles, never two fabricated record IDs.
/// Scope is local to this verified journal, not a user account identifier.
fn local_view(records: &[Record], graph: &Value) -> Option<LocalView> {
    let first = records.first()?;
    let scope = ids::ScopeKey {
        kind: ids::ScopeKind::Cognition,
        id: format!("legacy-{}", first.digest.get(..24)?),
        epoch: 1,
    };
    let head = ids::HeadStamp {
        scope: scope.clone(),
        version: records.len().try_into().ok()?,
        record_root: sha_bytes(&serde_json::to_vec(records).ok()?),
        index_root: sha_bytes(&serde_json::to_vec(graph).ok()?),
    };
    let mut entities = BTreeMap::<String, ids::EntityCreation>::new();
    let mut aliases = BTreeMap::<String, ids::AliasEvent>::new();
    let mut focuses = Vec::new();
    for r in records {
        let ev = evidence(&scope, r)?;
        match &r.body {
            Event::Observation { prop, .. } if prop.subject != "toi" => {
                let key = normal(&prop.subject);
                if key.is_empty() {
                    continue;
                }
                entities.entry(key).or_insert_with(|| ids::EntityCreation {
                    entity: ids::EntityId {
                        scope: scope.entity_scope(),
                        creation: ev.digest,
                    },
                    source: ev.clone(),
                });
            }
            Event::Episode {
                act,
                focus: Some(p),
                ..
            } if matches!(
                act.as_str(),
                "observe"
                    | "query"
                    | "recall"
                    | "explain"
                    | "rule"
                    | "context_followup"
                    | "contrast_revision"
                    | "context_confirmation"
                    | "typed_slot"
                    | "typed_focus"
                    | "typed_slot_history"
                    | "typed_time_refusal"
            ) =>
            {
                let key = normal(&p.subject);
                if let Some(created) = entities.get(&key) {
                    // Alias witness comes from an actual observation Episode,
                    // not from a guessed referent in a clarification response.
                    let immediately_observed=records.get(r.seq.checked_sub(1)? as usize)
                        .is_some_and(|prev|prev.digest==r.previous&&matches!(&prev.body,Event::Observation{prop,..}if prop.id()==p.id()));
                    if act == "observe" && immediately_observed {
                        aliases.entry(key).or_insert_with(|| ids::AliasEvent {
                            alias: alias_key(&p.subject),
                            entity: created.entity.clone(),
                            op: ids::AliasOp::Bind,
                            source: ev.clone(),
                        });
                    }
                    // Do not turn stale legacy clarification focus into an
                    // identity proof. Only direct observation, explicitly
                    // resolved queries, and revalidated new typed episodes.
                    let direct_query = if act == "query" {
                        let Event::Episode { input, .. } = &r.body else {
                            unreachable!()
                        };
                        relation(
                            input,
                            context_followup::active_focus(&records[..r.seq as usize]).as_ref(),
                        )
                        .is_some_and(|(q, _)| q.id() == p.id())
                    } else {
                        false
                    };
                    let typed = matches!(
                        act.as_str(),
                        "typed_slot" | "typed_focus" | "typed_slot_history" | "typed_time_refusal"
                    );
                    if aliases.contains_key(&normal(&p.subject))
                        && (immediately_observed || direct_query || typed)
                    {
                        focuses.push(ids::FocusEvent {
                            op: ids::FocusOp::Select(created.entity.clone()),
                            source: ev,
                        });
                    } else {
                        focuses.push(ids::FocusEvent {
                            op: ids::FocusOp::Clear,
                            source: ev,
                        });
                    }
                }
            }
            Event::Episode { act, .. } if matches!(act.as_str(), "greeting" | "social") => {}
            Event::Episode { .. }
            | Event::ResearchResult { .. }
            | Event::ResearchFailure { .. }
            | Event::ResearchRequest { .. }
            | Event::MethodStudy { .. } => {
                focuses.push(ids::FocusEvent {
                    op: ids::FocusOp::Clear,
                    source: ev,
                });
            }
            _ => {}
        }
    }
    // Complete legacy journal is verified, no external aliases or scopes.
    let all = aliases
        .values()
        .map(|a| a.alias.clone())
        .collect::<BTreeSet<_>>();
    let by_entity = aliases
        .iter()
        .filter_map(|(_, ev)| {
            // Recover canonical spelling from the exact observation that created this entity.
            records
                .iter()
                .find(|r| receipt_bytes(&r.digest) == Some(ev.entity.creation))
                .and_then(|r| match &r.body {
                    Event::Observation { prop, .. } => {
                        Some((ev.entity.clone(), prop.subject.clone()))
                    }
                    _ => None,
                })
        })
        .collect();
    let mapping = all.clone();
    let view = ids::AdmittedView::from_legacy_admitted_parts(ids::AdmittedParts {
        head,
        entities: entities.into_values().collect(),
        aliases: aliases.into_values().collect(),
        focuses,
        complete_aliases: all,
        frontier_complete: true,
        pending_complete: false,
        prompt: None,
    })
    .ok()?;
    Some(LocalView {
        view,
        aliases: mapping,
        by_entity,
    })
}
fn explicit_target(view: &LocalView, w: &[String]) -> Option<ids::Target> {
    let hits = view
        .aliases
        .iter()
        .filter(|a| {
            let k = words(&a.0);
            !k.is_empty() && w.windows(k.len()).any(|x| x == k)
        })
        .collect::<Vec<_>>();
    if hits.len() == 1 {
        Some(ids::Target::Explicit(hits[0].clone()))
    } else {
        None
    }
}
fn explicit_count(view: &LocalView, w: &[String]) -> usize {
    view.aliases
        .iter()
        .filter(|a| {
            let k = words(&a.0);
            !k.is_empty() && w.windows(k.len()).any(|x| x == k)
        })
        .count()
}
fn modal_information(w: &[String]) -> bool {
    let modal = w.iter().any(|x| {
        [
            "voudrais", "veux", "aimerais", "souhaite", "peux", "pourrais", "pouvez", "pourriez",
        ]
        .contains(&x.as_str())
    });
    let epistemic = w
        .iter()
        .any(|x| ["savoir", "connaitre"].contains(&x.as_str()));
    modal && epistemic
}
fn query_shell(w: &[String], m: &lex::Model) -> bool {
    // Bounded interrogative grammar: a typed slot request, not cause, denial,
    // meta-quotation or arbitrary statement. Lexical relation learned separately.
    if w.iter().any(|x| {
        [
            "ne", "pas", "pourquoi", "cite", "citation", "mot", "phrase", "ignore",
        ]
        .contains(&x.as_str())
    }) {
        return false;
    }
    let wh = w
        .iter()
        .any(|x| ["quel", "quelle", "quels", "quelles"].contains(&x.as_str()));
    let poss = w
        .iter()
        .any(|x| ["sa", "son", "ses", "il", "elle"].contains(&x.as_str()));
    let definite = w
        .first()
        .is_some_and(|x| ["le", "la", "et"].contains(&x.as_str()));
    let knows_slot = m.question(true, w).is_ok();
    knows_slot && (wh || poss || definite || modal_information(w))
}
fn implicit_shell(w: &[String], m: &lex::Model) -> bool {
    // No implicit fallback if the question contains an unknown new entity.
    // The grammar can contain slot terms and interrogative/functional words,
    // but no arbitrary noun phrase that might be a new subject.
    let functional = [
        "et",
        "alors",
        "le",
        "la",
        "les",
        "l",
        "sa",
        "son",
        "ses",
        "il",
        "elle",
        "ce",
        "c",
        "de",
        "d",
        "quelle",
        "quel",
        "quels",
        "quelles",
        "est",
        "sont",
        "a",
        "avait",
        "ait",
        "je",
        "voudrais",
        "veux",
        "connaitre",
        "savoir",
        "ta",
        "ton",
        "moi",
        "dis",
        "tu",
        "me",
        "du",
        "avant",
        "prealablement",
        "ma",
        "ta",
        "la",
        "correction",
        "rectification",
        "revision",
        "changement",
        "modification",
        "ajustement",
        "dernier",
        "derniere",
        "recent",
        "recente",
        "maintenant",
        "actuellement",
        "actuel",
        "actuelle",
        "present",
        "etait",
        "etaient",
        "avaient",
        "anciennement",
        "auparavant",
        "precedemment",
        "hier",
        "demain",
        "apres",
        "autrefois",
        "jadis",
        "futur",
        "sera",
        "serait",
        "seront",
        "tard",
        "fois",
    ];
    w.iter()
        .all(|x| functional.contains(&x.as_str()) || m.question(true, &[x.clone()]).is_ok())
}
fn focus_command(w: &[String]) -> bool {
    // Explicit discussion shift, with a known subject. A generic question
    // "parle-moi" remains handled by the existing open graph/source route.
    w.first().is_some_and(|x| {
        ["revenons", "reviens", "reprenons", "reprends", "retournons"].contains(&x.as_str())
    }) || w.windows(2).any(|x| x == ["je", "parle"])
}
fn proof_verdict(r: &Value) -> lex::Verdict {
    if r["proof"]["known_holds"] != true {
        return lex::Verdict::Conflict;
    }
    let v = &r["proof"]["why"][0];
    if v["proved"] != true || v["level"] != "certain" {
        return lex::Verdict::Open;
    }
    match v["verdict"].as_str() {
        Some("follows") => lex::Verdict::Follows,
        Some("ruled_out") => lex::Verdict::RuledOut,
        _ => lex::Verdict::Unverified,
    }
}
pub(super) struct Outcome {
    pub act: &'static str,
    pub focus: Prop,
    pub parts: Vec<String>,
    pub proof: Value,
}
pub(super) fn route(
    text: &str,
    is_question: bool,
    records: &[Record],
    graph: &Value,
    memory: &Memory,
) -> Option<Outcome> {
    route_version(text, is_question, records, graph, memory, true)
}

/// Compatibility-only revalidation of a V423 typed-slot episode. It is
/// never used as a live route or as authority for a new historical answer.
pub(super) fn replay_legacy(
    text: &str,
    is_question: bool,
    records: &[Record],
    graph: &Value,
    memory: &Memory,
) -> Option<Outcome> {
    route_version(text, is_question, records, graph, memory, false)
}

fn route_version(
    text: &str,
    is_question: bool,
    records: &[Record],
    graph: &Value,
    memory: &Memory,
    temporal: bool,
) -> Option<Outcome> {
    let model = model()?;
    let w = words(text);
    let view = local_view(records, graph)?;
    if explicit_count(&view, &w) > 1 {
        return None;
    }
    let explicit = explicit_target(&view, &w);
    if !is_question && focus_command(&w) {
        let t = explicit?;
        let ids::Resolution::Unique(target) = view.view.resolve(&t).ok()? else {
            return None;
        };
        let subject = view.by_entity.get(&target.entity)?;
        for (_, p, t) in memory.obs.iter().rev() {
            if !*t || normal(&p.subject) != normal(subject) {
                continue;
            }
            let (parts, proof) = query(p, true, memory).ok()?;
            if proof_verdict(&proof) != lex::Verdict::Follows {
                continue;
            }
            return Some(Outcome {
                act: "typed_focus",
                focus: p.clone(),
                parts,
                proof: json!({"native":proof,"entity":target.entity.opaque_key(),
                "referent_evidence":target.source.seq,"scope":"verified complete local legacy journal"}),
            });
        }
        return None;
    }
    if !(is_question || modal_information(&w))
        || w.iter()
            .any(|x| ["internet", "recherche", "cherche"].contains(&x.as_str()))
    {
        return None;
    }
    if w.iter().any(|x| {
        [
            "ne", "pas", "pourquoi", "cite", "citation", "mot", "phrase", "ignore",
        ]
        .contains(&x.as_str())
    }) {
        return None;
    }
    let current = explicit.is_none();
    let mut classification = None;
    let mut allowed_options = None;
    if query_shell(&w, &model) {
        classification = model.question(true, &w).ok();
    } else if let Some((p, true)) = relation(text, None)
        .or_else(|| relation(text, context_followup::active_focus(records).as_ref()))
    {
        // A value-alternative question can select the currently verified value.
        // Never turn it into a proof that all absent alternatives are false.
        let mut elements = p.object.split(" ou ");
        let a = elements.next()?;
        let b = elements.next()?;
        if elements.next().is_some() {
            return None;
        }
        let ca = model.object(&words(a)).ok()?;
        let cb = model.object(&words(b)).ok()?;
        if ca.relation != cb.relation {
            return None;
        }
        let mut e = ca.evidence;
        e.extend(cb.evidence);
        classification = Some(lex::Classification {
            relation: ca.relation,
            evidence: e,
        });
        allowed_options = Some(BTreeSet::from([normal(a), normal(b)]));
    }
    let class = classification?;
    let target = if let Some(t) = explicit {
        t
    } else {
        if current
            && !(implicit_shell(&w, &model)
                || allowed_options.is_some()
                    && w.first()
                        .is_some_and(|x| ["il", "elle"].contains(&x.as_str())))
        {
            return None;
        }
        ids::Target::CurrentFocus
    };
    let ids::Resolution::Unique(target) = view.view.resolve(&target).ok()? else {
        return None;
    };
    let subject = view.by_entity.get(&target.entity)?;
    let plan = view
        .view
        .plan(
            &target,
            ids::RelationId {
                id: class.relation.clone(),
                schema_version: VERSION_ID,
                schema_digest: sha_bytes(ANNOTATIONS.as_bytes()),
            },
        )
        .ok()?;
    let opaque = plan.entity.opaque_key();
    // Resolve time before selecting values. A current proof cannot answer a
    // historical/conditional query. This is separate from lexical relation.
    let request_time = if temporal {
        time::classify(&w)
    } else {
        time::TimeRequest::Current { explicit: true }
    };
    let anchors = time::revisions(records, subject, &class.relation, &model);
    let refusal = |reason: &str| -> Option<Outcome> {
        let p = memory
            .obs
            .iter()
            .rev()
            .find(|(_, p, _)| normal(&p.subject) == normal(subject))
            .map(|(_, p, _)| p.clone())
            .or_else(|| {
                records.iter().rev().find_map(|r| match &r.body {
                    Event::Observation { prop, .. } if normal(&prop.subject) == normal(subject) => {
                        Some(prop.clone())
                    }
                    _ => None,
                })
            })?;
        Some(Outcome {
            act: "typed_time_refusal",
            focus: p,
            parts: vec![
                format!(
                    "Je retrouve {}, mais je n’ai pas un état temporel vérifié qui corresponde à cette demande.",
                    subject
                ),
                reason.into(),
            ],
            proof: json!({"typed_time":{"status":"unresolved","reason":reason,"entity":opaque,"relation":class.relation,"scope":"local verified journal; current values not used as historical proof"}}),
        })
    };
    let last_typed_history = records.iter().rev().find_map(|r| match &r.body {
        Event::Episode { act, .. } => Some(act.as_str()),
        _ => None,
    }) == Some("typed_slot_history");
    let mut historical = None;
    match request_time {
        time::TimeRequest::Current { explicit: false } if last_typed_history && current => {
            return refusal(
                "Précise si tu souhaites rester dans l’état avant la révision ou revenir à l’état actuel.",
            );
        }
        time::TimeRequest::Current { .. } => {}
        time::TimeRequest::BeforeRevision { latest } => {
            if anchors.is_empty() {
                return refusal(
                    "Aucune rétractation correspondante n’est conservée dans ce journal.",
                );
            }
            if anchors.len() > 1 && !latest {
                return refusal(
                    "Plusieurs corrections correspondent à cette relation. Laquelle veux-tu reprendre ?",
                );
            }
            let anchor = anchors.last()?;
            historical = Some((
                Memory::replay(&records[..anchor.retraction.seq as usize]),
                anchor,
            ));
        }
        time::TimeRequest::PastUnanchored if anchors.is_empty() => {}
        time::TimeRequest::PastUnanchored => {
            return refusal(
                "Une révision existe pour cette relation. Précise si tu veux l’état avant ou après cette correction.",
            );
        }
        time::TimeRequest::Unresolved => {
            return refusal(
                "Je ne peux pas établir cet état daté, futur ou relatif à un événement non identifié.",
            );
        }
    }
    let proof_memory = historical.as_ref().map(|(m, _)| m).unwrap_or(memory);
    let mut map = BTreeMap::<String, Prop>::new();
    for (_, p, _) in &proof_memory.obs {
        if normal(&p.subject) == normal(subject)
            && p.predicate == "est"
            && allowed_options
                .as_ref()
                .is_none_or(|a| a.contains(&normal(&p.object)))
        {
            map.insert(p.id(), p.clone());
        }
    }
    // Inferred candidates from declared rules are also possible; require proof
    // instead of treating conclusion text as observation.
    for (_, _, _, p, _) in &proof_memory.rules {
        if normal(&p.subject) == normal(subject)
            && p.predicate == "est"
            && allowed_options
                .as_ref()
                .is_none_or(|a| a.contains(&normal(&p.object)))
        {
            map.insert(p.id(), p.clone());
        }
    }
    let props = map
        .values()
        .map(|p| lex::Candidate {
            entity: opaque.clone(),
            proposition: p.id(),
            object_tokens: words(&p.object),
        })
        .collect::<Vec<_>>();
    let mut proved = BTreeMap::new();
    let resolved = model.resolve_unique(&class, &opaque, &props, |c| {
        match query(&map[&c.proposition], true, proof_memory) {
            Ok((parts, proof)) => {
                let v = proof_verdict(&proof);
                proved.insert(c.proposition.clone(), (parts, proof));
                v
            }
            Err(_) => lex::Verdict::Unverified,
        }
    });
    let (result, evidence) = match resolved {
        Ok(v) => v,
        Err(_) if historical.is_some() => {
            return refusal(
                "L’état antérieur est ambigu ou non prouvé ; je ne le remplace pas par l’état actuel.",
            );
        }
        Err(_) => return None,
    };
    let p = map[&result.proposition].clone();
    let (mut parts, mut proof) = proved.remove(&result.proposition)?;
    proof["typed_slot"] = json!({"relation":plan.relation.id,"schema_version":VERSION_ID,"schema_digest":hash(&ANNOTATIONS).ok()?,
        "annotations":evidence,"entity":opaque,"referent_seq":plan.referent_evidence.seq,"referent_digest":plan.referent_evidence.digest,
        "explicit_focus":plan.require_focus_commit,"local_scope":plan.expected_head.scope.id,"alternatives_are_not_negative_proofs":allowed_options.is_some(),
        "scope":"verified local legacy journal and synthetic lexical seed; no cross-user authentication"});
    let act = if let Some((_, anchor)) = historical.as_ref() {
        let old = anchor.observation;
        let rev = anchor.retraction;
        proof["typed_slot"]["temporal"] = json!({"mode":"before_verified_revision","retraction_seq":rev.seq,"retraction_digest":rev.digest,"previous_digest":rev.previous,"observation_seq":old.seq,"observation_digest":old.digest,
            "prefix_records":rev.seq,"prefix_digest":hash(&&records[..rev.seq as usize]).ok()?,"scope":"declared historical observation, not current or real-world timestamp"});
        parts.insert(
            0,
            "Avant la correction enregistrée, voici l’observation historique.".into(),
        );
        "typed_slot_history"
    } else {
        if request_time == time::TimeRequest::PastUnanchored {
            proof["typed_slot"]["temporal"] = json!({"mode":"retained_observation_no_revision","scope":"no corresponding revision; no physical date certified"});
            parts.insert(
                0,
                "D’après l’observation conservée, sans date plus précise.".into(),
            );
        }
        "typed_slot"
    };
    Some(Outcome {
        act,
        parts,
        proof,
        focus: p,
    })
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    fn next(state: &mut Value, text: &str) -> Value {
        let result=turn(&json!({"op":"turn","text":text,"records":state["records"],"require_graph":true,"actual_graph":state["graph"]})).unwrap();
        *state = result.clone();
        result
    }
    fn empty() -> Value {
        turn(&json!({"op":"inspect","records":[]})).unwrap()
    }
    #[test]
    fn actual_native_turn_selects_only_proved_typed_slot_and_preserves_focus() {
        let mut s = empty();
        next(&mut s, "Le cristal de Malor est bleu.");
        next(&mut s, "Le cristal de Malor est lourd.");
        let a = next(&mut s, "Quelle est la teinte du cristal de Malor ?");
        assert_eq!(a["act"], "typed_slot");
        assert!(a["text"].as_str().unwrap().contains("bleu"));
        assert_eq!(a["world"]["proof"]["why"][0]["verdict"], "follows");
        assert_eq!(a["world"]["typed_slot"]["relation"], "colour");
        let a = next(&mut s, "Et sa masse ?");
        assert_eq!(a["act"], "typed_slot");
        assert!(a["text"].as_str().unwrap().contains("lourd"));
        assert_eq!(a["world"]["typed_slot"]["relation"], "mass");
        next(&mut s, "La bille de Narun est rouge.");
        let a = next(&mut s, "Revenons au cristal de Malor.");
        assert_eq!(a["act"], "typed_focus");
        let a = next(&mut s, "Et sa couleur ?");
        assert_eq!(a["act"], "typed_slot");
        assert!(a["text"].as_str().unwrap().contains("bleu"));
        let a = next(&mut s, "Non, le cristal de Malor est jaune.");
        assert_eq!(a["act"], "observe");
        let a = next(&mut s, "Il est bleu ou jaune ?");
        assert_eq!(a["act"], "typed_slot");
        assert!(a["text"].as_str().unwrap().contains("jaune"));
        let a = next(&mut s, "Et sa masse ?");
        assert_eq!(a["act"], "typed_slot");
        assert!(a["text"].as_str().unwrap().contains("lourd"));
    }
    #[test]
    fn modal_information_request_resolves_without_question_mark_and_refuses_negation() {
        let mut s = empty();
        next(&mut s, "Le flacon de Revon est en verre.");
        let a = next(&mut s, "J’aimerais savoir la matière du flacon de Revon.");
        assert_eq!(a["act"], "typed_slot");
        assert!(a["text"].as_str().unwrap().contains("en verre"));
        let a = next(
            &mut s,
            "Je ne veux pas connaître la matière du flacon de Revon ?",
        );
        assert_ne!(a["act"], "typed_slot");
    }
    #[test]
    fn actual_history_is_proved_on_prefix_not_current_value() {
        let mut s = empty();
        next(&mut s, "Le cadran de Nivor est vert.");
        next(&mut s, "Non, le cadran de Nivor est orange.");
        let a = next(
            &mut s,
            "Quelle était la teinte du cadran de Nivor avant la rectification ?",
        );
        assert_eq!(a["act"], "typed_slot_history", "{a}");
        let answer = a["text"].as_str().unwrap();
        assert!(answer.contains("vert") && !answer.contains("orange"));
        assert_eq!(a["world"]["proof"]["why"][0]["verdict"], "follows");
        let anchor = &a["world"]["typed_slot"]["temporal"];
        assert_eq!(anchor["mode"], "before_verified_revision");
        let i = anchor["retraction_seq"].as_u64().unwrap() as usize;
        assert_eq!(a["records"][i]["digest"], anchor["retraction_digest"]);
        assert_eq!(
            a["records"][i]["body"]["target"],
            anchor["observation_digest"]
        );
        let a = next(&mut s, "Et maintenant sa couleur ?");
        assert_eq!(a["act"], "typed_slot", "{a}");
        assert!(a["text"].as_str().unwrap().contains("orange"));
        let a = next(&mut s, "Quelle couleur avait-il ?");
        assert_eq!(a["act"], "typed_time_refusal", "{a}");
    }

    #[test]
    fn historical_ambiguity_future_and_negation_fail_closed() {
        let mut s = empty();
        next(&mut s, "Le médaillon de Zivar est rouge.");
        next(&mut s, "Non, le médaillon de Zivar est bleu.");
        next(&mut s, "Non, le médaillon de Zivar est vert.");
        let a = next(&mut s, "Quelle était sa teinte avant la correction ?");
        assert_eq!(a["act"], "typed_time_refusal", "{a}");
        let a = next(
            &mut s,
            "Quelle était sa teinte avant la dernière correction ?",
        );
        assert_eq!(a["act"], "typed_slot_history", "{a}");
        assert!(a["text"].as_str().unwrap().contains("bleu"));
        for text in [
            "Quelle sera sa couleur demain ?",
            "Quelle était sa couleur hier ?",
        ] {
            let a = next(&mut s, text);
            assert_eq!(a["act"], "typed_time_refusal", "{a}");
        }
        let a = next(&mut s, "Ne me dis pas sa couleur avant la correction ?");
        assert!(!matches!(
            a["act"].as_str(),
            Some("typed_slot" | "typed_slot_history")
        ));
    }

    #[test]
    fn no_unverified_graph_or_ambiguous_value_activates_lens() {
        let mut s = empty();
        next(&mut s, "Le globe de Hilar est vert.");
        let a = turn(&json!({"op":"turn","text":"Quelle est sa teinte ?","records":s["records"]}))
            .unwrap();
        assert_ne!(a["act"], "typed_slot");
        let mut g = s["graph"].clone();
        g["nodes"] = json!([]);
        assert!(turn(&json!({"op":"turn","text":"Quelle est sa teinte ?","records":s["records"],"require_graph":true,"actual_graph":g})).is_err());
        next(&mut s, "Le globe de Hilar est rouge.");
        let a = next(&mut s, "Quelle est sa teinte ?");
        assert_ne!(a["act"], "typed_slot");
        let mut s = empty();
        next(&mut s, "Le coffre de Nimor est rouge.");
        next(&mut s, "Le coffre de Nimor est instable.");
        let a = next(&mut s, "Non, le coffre de Nimor est bleu.");
        assert_eq!(a["act"], "clarify");
        assert!(
            s["records"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r["body"]["kind"] != "retract")
        );
    }
}
