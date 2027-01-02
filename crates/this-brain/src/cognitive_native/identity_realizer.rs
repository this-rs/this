//! Read-only realization seam for admitted local identity plans.
//! Not a parser, not a public operation, not an external tool authority.
use super::{persona_realization as p, *};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum IdentityTarget {
    SelfPersona,
    CurrentUser,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum IdentityMode {
    Name,
    Profile,
    Capabilities,
    Honesty,
    Project,
    Memory,
}
pub(super) struct IdentityReply {
    pub parts: Vec<String>,
    pub evidence: Value,
}
fn node<'a>(g: &'a Value, key: &str) -> Result<&'a Value> {
    let n = g["nodes"]
        .as_array()
        .ok_or("projection sans nœuds")?
        .iter()
        .find(|x| x["cle"] == key && x["valide"] == "oui")
        .ok_or("nœud de provenance absent ou rétracté")?;
    Ok(n)
}
fn edge(g: &Value, from: &str, to: &str, kind: &str) -> Result<()> {
    if !g["edges"]
        .as_array()
        .ok_or("projection sans arêtes")?
        .iter()
        .any(|e| e["from"] == from && e["to"] == to && e["kind"] == kind)
    {
        return Err("relation de provenance absente".into());
    }
    Ok(())
}
fn prop_code(x: &str) -> Result<p::Predicate> {
    Ok(match x {
        "nom" => p::Predicate::Name,
        "est" => p::Predicate::Be,
        "a" => p::Predicate::Have,
        "peut" => p::Predicate::Can,
        "aime" => p::Predicate::Like,
        "habite" => p::Predicate::Live,
        "préfère" => p::Predicate::Prefer,
        "adore" => p::Predicate::Love,
        "déteste" => p::Predicate::Dislike,
        "pratique" => p::Predicate::Practice,
        "écoute" => p::Predicate::Listen,
        "travaille" => p::Predicate::Work,
        "joue" => p::Predicate::Play,
        "surnom" => p::Predicate::Nickname,
        _ => return Err("prédicat identitaire non reconnu".into()),
    })
}
fn strings(x: &Value) -> Result<Vec<String>> {
    x.as_array()
        .ok_or("liste absente")?
        .iter()
        .map(|x| {
            x.as_str()
                .map(str::to_owned)
                .ok_or("fragment non textuel".into())
        })
        .collect()
}
fn contract<'a>(g: &'a Value, key: &str) -> Result<&'a Value> {
    edge(g, "self_elun", key, "CONCERNE")?;
    node(g, key)
}
/// Must be called after outer-scope admission and a typed plan identifying
/// the actor. A missing actor/ambiguous plan means do not call this function.
/// The storage scope is the verified bounded journal, NOT authenticated IAM.
pub(super) fn realize(
    target: IdentityTarget,
    mode: IdentityMode,
    m: &Memory,
    records: &[Record],
    graph: &Value,
) -> Result<IdentityReply> {
    let expected = Rhizome::from_memory(m, None).plan(records);
    if graph["nodes"] != expected["nodes"] || graph["edges"] != expected["edges"] {
        return Err("projection Obrain identitaire divergente".into());
    }
    let manifest = node(graph, "manifest_iris")?;
    let self_node = node(graph, "self_elun")?;
    edge(graph, "self_elun", "manifest_iris", "CONCERNE")?;
    if manifest["manifest"]["id"] != "iris/1" || self_node["texte"] != discourse::name(m) {
        return Err("identité déclarée divergente".into());
    }
    let scope = "local_verified_journal";
    let name_source = records
        .iter()
        .rev()
        .find(|r| matches!(&r.body,Event::Directive{directive} if directive.kind=="name"));
    let name_source = if let Some(r) = name_source {
        let key = format!("r_{}", &r.digest[..24]);
        node(graph, &key)?;
        edge(graph, "self_elun", &key, "CONCERNE")?;
        r.digest.clone()
    } else {
        "manifest_iris".into()
    };
    let persona = p::Persona {
        formal: social_exchange::formal(records),
        scope: scope.into(),
        manifest: "iris/1".into(),
        name: self_node["texte"].as_str().ok_or("nom absent")?.into(),
        name_source,
        purposes: strings(&manifest["manifest"]["purpose"])?,
    };
    let who = match target {
        IdentityTarget::SelfPersona => p::Who::Persona,
        IdentityTarget::CurrentUser => p::Who::CurrentUser,
    };
    if who == p::Who::CurrentUser
        && matches!(
            mode,
            IdentityMode::Capabilities
                | IdentityMode::Honesty
                | IdentityMode::Project
                | IdentityMode::Memory
        )
    {
        return Err("cible et mode incompatibles".into());
    }
    let mut facts = Vec::new();
    let mut proofs = Vec::new();
    let mut conflicts = Vec::new();
    let mut partial = false;
    if who == p::Who::CurrentUser {
        let mut selected: Vec<_> = m
            .obs
            .iter()
            .filter(|(_, prop, _)| {
                prop.subject == "toi" && (mode != IdentityMode::Name || prop.predicate == "nom")
            })
            .collect();
        // Keep all possible current names, never silently resolve competing names.
        selected.sort_by_key(|(_, prop, _)| prop.predicate != "nom");
        let name_count = selected
            .iter()
            .filter(|(_, x, _)| x.predicate == "nom")
            .count();
        if name_count > 32 {
            return Err("trop de noms actifs à désambiguïser".into());
        }
        partial = selected.len() > 32;
        selected.truncate(32);
        for (digest, prop, truth) in selected {
            let Ok(predicate) = prop_code(&prop.predicate) else {
                partial = true;
                continue;
            };
            let rkey = format!("r_{}", &digest[..24]);
            let ev = format!("e_{}", &digest[..24]);
            let lit = if *truth {
                prop.id()
            } else {
                format!("n_{}", prop.id())
            };
            let rec = node(graph, &rkey)?;
            if rec["digest"] != digest.as_str() {
                return Err("digest de l’observation divergent".into());
            }
            node(graph, &ev)?;
            node(graph, &lit)?;
            edge(graph, &rkey, &ev, "CONCERNE")?;
            edge(graph, &ev, &lit, "DEPEND_DE")?;
            let (_, proof) = query(prop, *truth, m)?;
            let why = &proof["proof"]["why"][0];
            let query_literal = if *truth {
                prop.id()
            } else {
                format!("!{}", prop.id())
            };
            if proof["proof"]["known_holds"] != true
                || why["literal"] != query_literal
                || why["proved"] != true
                || why["verdict"] != "follows"
                || why["level"] != "certain"
            {
                conflicts.push(json!({"claim":lit,"record":digest,"proof":proof}));
                continue;
            }
            facts.push(p::Fact {
                scope: scope.into(),
                claim: lit,
                record: digest.clone(),
                value: p::Proposition {
                    role: p::Role::CurrentUser,
                    predicate,
                    object: prop.object.clone(),
                    truth: *truth,
                },
                direct: true,
            });
            proofs.push(json!({"claim":prop.id(),"record":digest,"truth":truth,"proof":proof}));
        }
    }
    let mut out = if !conflicts.is_empty() {
        let contradictory = conflicts.iter().any(|c| {
            c["proof"]["proof"]["status"] == "contradiction"
                && c["proof"]["proof"]["known_holds"] == false
        });
        p::Narrative {
            status: if contradictory {
                p::Status::Conflict
            } else {
                p::Status::Unknown
            },
            text: if contradictory {
                "Certaines observations personnelles se contredisent dans ce rhizome. Je conserve leurs sources sans choisir une version à ta place.".into()
            } else {
                "Je ne peux pas établir avec certitude certaines observations personnelles de ce rhizome. Je conserve leurs sources sans les présenter comme des faits certains.".into()
            },
            sources: conflicts
                .iter()
                .filter_map(|c| c["record"].as_str().map(str::to_owned))
                .collect(),
        }
    } else if mode == IdentityMode::Capabilities {
        let w = contract(graph, "tool_public_search")?;
        let d = contract(graph, "tool_document")?;
        let a = contract(graph, "tool_avatar")?;
        if w["contract"]["input"] != "sujet seul"
            || w["contract"]["permission"] != "question publique autorisée"
            || d["contract"]["external_effect"] != false
            || a["contract"]["permission"] != "commande explicite"
        {
            return Err("contrat d’outil divergent".into());
        }
        let max_sources = u8::try_from(
            w["contract"]["max_sources"]
                .as_u64()
                .ok_or("quota absent")?,
        )
        .map_err(|_| "quota invalide")?;
        let requests = u32::try_from(w["usage"]["requests"].as_u64().ok_or("usage absent")?)
            .map_err(|_| "usage invalide")?;
        p::capabilities(
            scope,
            &persona,
            &[
                p::Capability::PublicRead {
                    scope: scope.into(),
                    source: "tool_public_search".into(),
                    max_sources,
                    requests,
                },
                p::Capability::Document {
                    scope: scope.into(),
                    source: "tool_document".into(),
                },
                p::Capability::PortraitControl {
                    scope: scope.into(),
                    source: "tool_avatar".into(),
                    controls: strings(&a["contract"]["controls"])?,
                },
            ],
        )
        .map_err(|e| format!("réalisation refusée : {e:?}"))?
    } else {
        p::identity(
            scope,
            &persona,
            who,
            match mode {
                IdentityMode::Name => p::IdentityMode::Name,
                IdentityMode::Profile => p::IdentityMode::Profile,
                _ => p::IdentityMode::Purpose,
            },
            &facts,
        )
        .map_err(|e| format!("réalisation refusée : {e:?}"))?
    };
    if mode == IdentityMode::Honesty {
        out.text.push_str(" Cette identité est fonctionnelle et déclarée ; je ne peux pas établir que je ressens ou que je suis consciente.");
    }
    if mode == IdentityMode::Project {
        if let Some(r) = records
            .iter()
            .rev()
            .find(|r| matches!(&r.body,Event::Directive{directive} if directive.kind=="goal"))
        {
            let key = format!("r_{}", &r.digest[..24]);
            node(graph, &key)?;
            edge(graph, "self_elun", &key, "CONCERNE")?;
            if let Event::Directive { directive } = &r.body {
                out.text
                    .push_str(&format!(" L’objectif indiqué est « {} ».", directive.value));
                out.sources.push(r.digest.clone());
            }
        } else {
            out.text.push_str(
                " Aucun objectif de projet distinct n’a encore été consigné dans ce journal.",
            );
        }
    }
    if mode == IdentityMode::Memory {
        let counts = &self_node["self"];
        for k in ["observations", "rules", "sources", "skills", "episodes"] {
            if counts[k].as_u64().is_none() {
                return Err("compteur de mémoire absent".into());
            }
        }
        out.text.push_str(&format!(" Le journal vérifié contient {} observations actives, {} règles, {} sources, {} compétences et {} épisodes.",counts["observations"],counts["rules"],counts["sources"],counts["skills"],counts["episodes"]));
        out.sources.push("self_elun".into());
    }
    if partial {
        out.text
            .push_str(" Certaines observations ne figurent pas dans ce bilan.");
    }
    Ok(IdentityReply {
        parts: vec![out.text],
        evidence: json!({"status":format!("{:?}",out.status),"sources":out.sources,"proofs":proofs,"conflicts":conflicts,"partial":partial,"scope":"journal local vérifié, pas IAM ni identité réelle authentifiée","revision":records.len(),"digest":records.last().map(|r|r.digest.as_str()).unwrap_or(""),"authority":false}),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn journal(lines: &[&str]) -> Vec<Record> {
        let mut r = vec![];
        for line in lines {
            let reply =
                turn(&json!({"op":"turn","text":line,"records":r,"allow_public_research":false}))
                    .unwrap();
            r = serde_json::from_value(reply["records"].clone()).unwrap();
        }
        verify(&r).unwrap();
        r
    }
    fn checked(lines: &[&str], target: IdentityTarget, mode: IdentityMode) -> IdentityReply {
        let r = journal(lines);
        let m = super::Memory::replay(&r);
        let g = Rhizome::from_memory(&m, None).plan(&r);
        let before = hash(&r).unwrap();
        let reply = realize(target, mode, &m, &r, &g).unwrap();
        assert_eq!(before, hash(&r).unwrap());
        assert_eq!(reply.evidence["authority"], false);
        reply
    }
    use IdentityMode::*;
    use IdentityTarget::*;
    #[test]
    fn cold_name_and_profile() {
        assert_eq!(
            checked(&[], CurrentUser, Name).evidence["status"],
            "Unknown"
        );
        let p = checked(&[], SelfPersona, Profile);
        assert!(p.parts.join(" ").contains("Iris"));
        assert!(p.parts.join(" ").contains("dialoguer"));
    }
    #[test]
    fn two_local_actors() {
        let l = [
            "Je m’appelle Dernol.",
            "Appelle-toi Veran.",
            "Nolia est architecte.",
            "J’habite à Alden.",
        ];
        let n = checked(&l, CurrentUser, Profile);
        assert!(n.parts.join(" ").contains("Dernol"));
        assert!(!n.parts.join(" ").contains("Nolia"));
        assert!(!n.parts.join(" ").contains("Veran"));
        assert!(n.parts.join(" ").contains("Alden"));
        assert_eq!(
            checked(&l, SelfPersona, Name).parts.join(" "),
            "Je m’appelle Veran."
        );
    }
    #[test]
    fn explicit_correction() {
        let l = [
            "Je m’appelle Dernol.",
            "Non, je m’appelle Velan, et non Dernol.",
        ];
        let n = checked(&l, CurrentUser, Name);
        assert!(n.parts.join(" ").contains("Velan"));
        assert!(!n.parts.join(" ").contains("Dernol"));
        assert_eq!(n.evidence["status"], "Answered");
    }
    #[test]
    fn contracts_not_executions() {
        let r = checked(&[], SelfPersona, Capabilities);
        let text = r.parts.join(" ");
        for v in ["3 sources", "demande explicite", "Aucune recherche"] {
            assert!(text.contains(v));
        }
        assert_eq!(r.evidence["authority"], false);
    }
    #[test]
    fn project_and_memory() {
        let l = [
            "Ton objectif est de vérifier les observations.",
            "Je m’appelle Velan.",
        ];
        let p = checked(&l, SelfPersona, Project);
        assert!(p.parts.join(" ").contains("vérifier les observations"));
        let m = checked(&l, SelfPersona, Memory);
        assert!(m.parts.join(" ").contains("1 observations actives"));
        assert!(m.parts.join(" ").contains("2 épisodes"));
    }
    #[test]
    fn other_scope_or_tampered_graph_refused() {
        let r = journal(&["Je m’appelle Velan."]);
        let m = super::Memory::replay(&r);
        let mut g = Rhizome::from_memory(&m, None).plan(&r);
        g["nodes"]
            .as_array_mut()
            .unwrap()
            .retain(|n| n["cle"] != "manifest_iris");
        assert!(realize(CurrentUser, Profile, &m, &r, &g).is_err());
        let a = journal(&["Je m’appelle Dernol."]);
        let other = Rhizome::from_memory(&super::Memory::replay(&a), None).plan(&a);
        assert!(realize(CurrentUser, Profile, &m, &r, &other).is_err());
    }
    #[test]
    fn wrong_actor_mode_refused() {
        let r = journal(&[]);
        let m = super::Memory::replay(&r);
        let g = Rhizome::from_memory(&m, None).plan(&r);
        assert!(realize(CurrentUser, Capabilities, &m, &r, &g).is_err());
    }
}
