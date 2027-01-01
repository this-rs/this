//! Joint interpretation of fragments, observations and episode slots.
//! Only the winning binding can produce writes.
use super::*;
use tasks::agenda;
mod collect;
mod discourse;
mod read;
mod surface;
mod update;
mod worlds;

fn qualified(t: &Turn) -> bool {
    t.has(&[
        "a confirmer",
        "reste a confirmer",
        "sans certitude",
        "a verifier",
        "pas confirme",
        "pas confirmee",
        "rien de sur",
        "pas certain",
        "pas certaine",
        "pas sur",
        "pas sure",
        "sous reserve",
        "a priori",
        "peut etre bien",
    ])
}
fn contradiction(v: &View<'_>, e: &Edge) -> bool {
    v.memory.obs.iter().any(|(_, p, ok)| {
        !ok && cues::same(&e.subject, &p.subject)
            && normal(&p.object) == normal(&e.value)
            && matches!(
                p.predicate.as_str(),
                "est" | "nom" | "lieu" | "horaire" | "horaire prévu"
            )
    })
}

// Read the outcome and proofs of each existing proposal, never its
// generated wording. A selected delegated plan keeps its original contract.
type ResultPlan = std::result::Result<Plan, (usize, Value)>;
fn alternative(v: &View<'_>, p: &Plan, n: usize) -> Idea {
    let conclusion = &p.proof["interpretation"]["conclusion"];
    let mode = match conclusion["mode"].as_str() {
        Some("ask") => Mode::Ask,
        Some("revise") => Mode::Revise,
        Some("abstain") => Mode::Abstain,
        Some("read") => Mode::Read,
        _ => Mode::Tell,
    };
    let witness = conclusion["antecedent"]
        .as_str()
        .and_then(|id| v.prior.iter().position(|t| t.id == id));
    let mut i = Idea::new("delegate", mode, witness, 2)
        .slot("plan", n)
        .slot("act", p.act);
    if !p.changes.is_empty() {
        i = i.signal("typed_writes", 5)
    }
    if p.focus.is_some() {
        i = i.signal("focused", 2)
    }
    if !conclusion.is_null() {
        i = i.slot("lens", conclusion["operation"].as_str().unwrap_or_default());
        if witness.is_some() {
            i = i.signal("reference", 3)
        }
        let operation = conclusion["operation"].as_str().unwrap_or_default();
        let refs = &p.proof["references"];
        if let Some(domain) = refs["domain"].as_array() {
            for link in domain {
                if let Some(index) = v.prior.iter().position(|t| link["target"] == t.id) {
                    i = i.via(index)
                }
            }
            i = i.slot("domain", domain.len());
        }
        // A live ambiguity over distinct event keys dominates a partial
        // projection that can see only some of those events. This applies
        // equally to a resumption bound to the frozen choice.
        if operation == "event_resume"
            || (operation == "event_ask" && refs["domain"].as_array().is_some_and(|d| d.len() > 1))
        {
            i = i.signal("event_domain", 15)
        }
        if operation.starts_with("event_") && v.now.has(&["avec"]) {
            i = i.signal("participants", 12)
        }
    }
    i
}

pub(in crate::cognitive_native) fn compete(
    text: &str,
    records: &[Record],
    plans: &[Plan],
    base: Option<&conversation_bridge::Plan>,
    revision: DialogueRevision,
) -> Option<ResultPlan> {
    let now = Turn::new(text, "", "");
    if now.n.is_empty() || now.text.len() > 1024 || context_core::topic_shift(&now.n) {
        return None;
    }
    let writing = !now.question && !text.contains('?');
    let reserved = writing && qualified(&now);
    if !reserved
        && (blocked(&now) || text.contains(['«', '»', '“', '”', '"']) || fragments::veto(&now))
    {
        return None;
    }
    let mem = Memory::replay(records);
    let v = View {
        formal: social_exchange::formal(records),
        prior: episodes(records, 24, 96),
        now,
        memory: &mem,
    };
    let mut h = Timeline::replay(&v, records);
    if revision != DialogueRevision::Joint && !reserved {
        let mut current = h.clone();
        collect::bridge(&v, records, &mut current, true);
        let anchors = revision == DialogueRevision::Anchors;
        let coverage = anchors || revision == DialogueRevision::Coverage;
        if let Some(mut p) = coverage
            .then(|| worlds::cover(&v, &current, records, plans, base, anchors))
            .flatten()
        {
            if anchors && p.act == "grounding_v11_cover" {
                p.act = "grounding_v12_cover";
                p.proof["schema"] = json!("this-discourse/12");
                p.decision["selected"] = json!(p.act);
            }
            return Some(Ok(p));
        }
        if let Some(mut p) = worlds::resolve_turn(&v, &current, records, coverage) {
            if coverage {
                p.act = match p.act {
                    "grounding_v10_recall" => "grounding_v11_recall",
                    "grounding_v10_ask" => "grounding_v11_ask",
                    "grounding_v10_listen" => "grounding_v11_listen",
                    "grounding_v10_revise" => "grounding_v11_revise",
                    "grounding_v10_reserve" => "grounding_v11_reserve",
                    _ => return None,
                };
                p.proof["schema"] = json!("this-discourse/11");
                p.decision["selected"] = json!(p.act);
            }
            return Some(Ok(p));
        }
    }
    collect::bridge(&v, records, &mut h, false);
    let mut table = Table::default();
    let t = &v.now;
    if reserved {
        table.add(Idea::new("reserve_source", Mode::Abstain, None, 16), vec![]);
    } else if writing {
        if !(cues::unasserted(t)
            || t.has(&[
                "apparemment",
                "il semble",
                "peut etre",
                "a raconte",
                "m a dit",
                "pas encore",
                "ne change rien",
                "on m a dit",
                "je suppose",
                "il se peut",
                "a entendu",
                "j ai cru",
                "ce serait",
            ]))
        {
            update::propose(&v, &h, &mut table);
        }
    } else {
        read::propose(&v, &h, &mut table);
    }
    if table.parents.is_empty() {
        discourse::propose(&v, &h, &mut table, plans, base)
    }
    if table.parents.is_empty() {
        // Agreement between a grounder and the generic fallback does not
        // create a new assertion. Distinct episodic interpretations can
        // still compete, with an explicit participant/domain outranking
        // a generic topical match.
        if plans.len() < 2 {
            return None;
        }
        for (n, p) in plans.iter().enumerate() {
            let mut idea = alternative(&v, p, n);
            let refinement = &p.proof["interpretation"]["refinement"];
            if refinement["selected"].is_number() {
                idea = idea.signal("bound", 4)
            }
            if p.proof["references"]["fragment"].is_array() {
                idea = idea.signal("scoped", 6)
            }
            if p.proof["projection"]["edges"]
                .as_array()
                .is_some_and(|e| !e.is_empty())
            {
                idea = idea.signal("anchored", 4)
            }
            if p.proof["references"]["presented"]
                .as_array()
                .is_some_and(|d| d.len() > 1)
            {
                idea = idea.signal("open_domain", 6)
            }
            table.add(idea, vec![]);
        }
        return finish(&v, &h, table);
    }
    for (n, p) in plans.iter().enumerate() {
        table.add(alternative(&v, p, n), vec![]);
    }
    if let Some(conversation_bridge::Plan::Ground(p)) = base {
        table.add(alternative(&v, p, plans.len()), vec![]);
    }
    table.add(Idea::new("wait", Mode::Abstain, None, 1), vec![]);
    finish(&v, &h, table)
}

fn finish(v: &View<'_>, h: &Timeline, table: Table) -> Option<ResultPlan> {
    let Table {
        parents,
        variants,
        projections,
    } = table;
    let (choice, mut trace) = choose::solve_with(v, parents, variants)?;
    if choice.kind == "delegate" {
        return Some(Err((choice.get("plan")?.parse().ok()?, trace)));
    }
    if choice.kind == "wait" {
        return None;
    }
    let mut pr = match choice.get("projection") {
        Some(k) => projections.get(k.parse::<usize>().ok()?)?.clone(),
        None => Projection::default(),
    };
    if choice.mode == Mode::Ask {
        pr.pending = pr.edges.pop().map(|mut e| {
            e.subject.clear();
            e.replaces = None;
            e
        });
        pr.edges.clear();
    }
    if choice.kind == "reserve_source" {
        pr.admitted_end = Some(0)
    }
    let mut changes = vec![];
    if matches!(choice.mode, Mode::Tell | Mode::Revise) {
        update::commit(v, h, &mut pr, &mut changes, false)?;
    }
    for idx in &choice.support {
        pr.dependencies.push(v.prior.get(*idx)?.id.clone())
    }
    pr.dependencies.sort();
    pr.dependencies.dedup();
    let mut text = surface::answer(v, &choice, &pr)?;
    if v.formal && !text.contains('«') {
        text = episode::polite(text)
    }
    if text.is_empty() || text.len() > 1000 {
        return None;
    }
    let act = match choice.mode {
        Mode::Tell => "grounding_v9_listen",
        Mode::Revise => "grounding_v9_revise",
        Mode::Read => "grounding_v9_recall",
        Mode::Ask => "grounding_v9_ask",
        Mode::Propose => "grounding_v9_propose",
        Mode::Abstain => "grounding_v9_reserve",
    };
    let refs = reference::references(&trace).ok()?;
    let sel = &trace["selection"];
    let decision = json!({"kind":"native_descent_choose","selected":act,"steps":sel["steps"],"scales":sel["scales"],"candidates":sel["candidates"],"interpretation":sel});
    trace["source_bytes"] = json!(v.now.text.len());
    let proof = json!({"schema":"this-discourse/9","authority":false,"local_only":true,
        "basis":"speaker_and_observation","writes":changes.len(),
        "window":v.prior.iter().map(|t|json!({"event":t.id,"act":t.act})).collect::<Vec<_>>(),
        "references":refs,"projection":pr,"interpretation":trace});
    Some(Ok(Plan {
        act,
        parts: vec![text],
        focus: None,
        changes,
        proof,
        decision,
    }))
}
