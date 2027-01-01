//! User-specified project interests and subsequent planning turns. Plans are
//! proposals grounded in an exact user utterance, not claims of performed work.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Build,
    Learn,
    Explore,
    Organize,
}
#[derive(Clone, Debug)]
pub(super) struct Project {
    kind: Kind,
    action: String,
    topic: String,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Follow {
    Start,
    Next,
    Support,
    Memory,
    Suppose,
}
#[derive(Clone, Debug)]
pub(super) enum Plan {
    Start(Project),
    Follow {
        project: Project,
        op: Follow,
        step: usize,
        anchor: String,
        addition: Option<String>,
    },
}

// A question may request help with a goal. A bare assertion turned into a
// question ("je veux ... ?") is not a declaration of interest.
pub(super) fn assistance(text: &str) -> bool {
    re(r"(?i)^(?:(?:est[- ]ce que )?(?:tu (?:peux|pourrais|veux)|(?:peux|pourrais|veux)[- ]tu) m['’](?:aider|accompagner)|(?:aide|accompagne)[- ]moi|comment (?:faire|m['’]y prendre)) (?:[àa]|pour) ").is_match(text)
}
fn parse_project(text: &str) -> Option<Project> {
    if discourse::parse_directive(text).is_some() {
        return None;
    }
    let t = tidy(text);
    let body = if assistance(t) {
        re(r"(?i)^.+?\s+(?:[àa]|pour)\s+(.+)$")
            .captures(t)?
            .get(1)?
            .as_str()
    } else {
        if text.trim_end().ends_with('?') {
            return None;
        }
        re(concat!(
            r"(?i)^(?:(?:je (?:veux|voudrais|souhaite|souhaiterais|compte|dois|vais|cherche à|cherche a)|",
            r"j['’](?:aimerais|envisage de|ai (?:envie de|pour projet de|besoin d['’]aide pour))|",
            r"(?:mon|notre) (?:but|objectif|projet) (?:est|serait) de|on (?:veut|voudrait|pourrait)|nous (?:pourrions|voulons|aimerions))\s+|",
            r"(?:j['’](?:ai envie|envisage)|mon (?:objectif|projet) est) d['’])(.+)$"
        )).captures(t)?.get(1)?.as_str()
    };
    let c = re(concat!(
        r"(?i)^(apprendre|[ée]tudier|d[ée]couvrir|ma[iî]triser|r[ée]viser|",
        r"imaginer|inventer|construire|concevoir|cr[ée]er|fabriquer|d[ée]velopper|faire|",
        r"r[ée]aliser|monter|am[ée]nager|installer|r[ée]parer|am[ée]liorer|programmer|[ée]crire|",
        r"organiser|planifier|pr[ée]parer|parler de|discuter de|explorer|comparer|choisir)\s+(.+)$"
    ))
    .captures(body)?;
    let action = c[1].trim().to_owned();
    let topic = c[2].trim().to_owned();
    if topic.is_empty()
        || topic.chars().count() > 120
        || topic.len() > 300
        || topic.contains(['?', ';', '!', '\n'])
        || goal_reasoning::strip_articles(&topic).is_empty()
        || normal(&topic).split_whitespace().any(|w| {
            [
                "tu",
                "toi",
                "ton",
                "ta",
                "tes",
                "ouvre",
                "autorise",
                "achete",
                "envoie",
                "appelle",
                "efface",
                "je",
                "puis",
                "ensuite",
                "si",
                "selon",
                "hypothese",
                "secret",
                "compte",
                "adresse",
                "telephone",
                "identifiants",
                "mails",
                "camera",
                "microphone",
            ]
            .contains(&w)
        })
    {
        return None;
    }
    let kind = match normal(&action).as_str() {
        "apprendre" | "etudier" | "decouvrir" | "maitriser" | "reviser" => Kind::Learn,
        "parler de" | "discuter de" | "explorer" | "comparer" | "choisir" => Kind::Explore,
        "organiser" | "planifier" | "preparer" => Kind::Organize,
        _ => Kind::Build,
    };
    Some(Project {
        kind,
        action,
        topic,
    })
}
fn active_project(records: &[Record]) -> Option<(Project, usize, String)> {
    let mut step = 0;
    for (i, r) in records.iter().enumerate().rev() {
        match &r.body {
            Event::Episode { act, .. }
                if matches!(act.as_str(), "project_followup" | "project_memory") =>
            {
                if act == "project_followup" {
                    step += 1;
                }
                continue;
            }
            Event::Episode { act, input, .. } if act == "project_plan" => {
                let prev = records.get(i.checked_sub(1)?)?;
                let Event::Directive { directive } = &prev.body else {
                    return None;
                };
                let (_, txt) = discourse::greeting_prefix(input);
                let p = parse_project(txt)?;
                if directive.kind != "interest"
                    || directive.source != txt
                    || directive.value != p.topic
                {
                    return None;
                }
                return Some((p, step, prev.digest.clone()));
            }
            Event::Episode { act, .. } if matches!(act.as_str(), "greeting" | "social") => continue,
            Event::Episode { .. }
            | Event::ResearchRequest { .. }
            | Event::ResearchResult { .. }
            | Event::ResearchFailure { .. } => return None,
            _ => {}
        }
    }
    None
}
pub(super) fn plan(text: &str, records: &[Record]) -> Option<Plan> {
    if let Some(p) = parse_project(text) {
        return Some(Plan::Start(p));
    }
    let (project, step, anchor) = active_project(records)?;
    let (op, addition) = follow_intent(text)?;
    Some(Plan::Follow {
        project,
        op,
        step,
        anchor,
        addition,
    })
}
// A composite turn can consume the same verified project operators without
// manufacturing separate user turns or committing a plan twice.
fn follow_intent(text: &str) -> Option<(Follow, Option<String>)> {
    let n = normal(text);
    let w = n.split_whitespace().collect::<Vec<_>>();
    if w.contains(&"ton") && w.contains(&"objectif") {
        return None;
    }
    if w.len() > 16 || context_core::topic_shift(&n) {
        return None;
    }
    let (op, addition) =
        if let Some(c) = re(r"(?i)^(?:et si|si)\s+on\s+ajoutait\s+(.+)$").captures(tidy(text)) {
            (Follow::Suppose, Some(c[1].trim().to_owned()))
        } else if w
            .iter()
            .any(|a| ["souviens", "objectif", "sujet"].contains(a))
            && w.iter()
                .any(|a| ["quel", "quoi", "tu", "mon", "notre", "etait"].contains(a))
        {
            (Follow::Memory, None)
        } else if w.iter().any(|a| {
            [
                "commence",
                "commencer",
                "commencerais",
                "commencerait",
                "demarrer",
                "debute",
                "lancer",
                "debuter",
                "debut",
            ]
            .contains(a)
        }) {
            (Follow::Start, None)
        } else if w.iter().any(|a| {
            [
                "ensuite",
                "suite",
                "etapes",
                "etape",
                "continue",
                "continuer",
                "propose",
                "proposes",
                "proposer",
                "poursuivre",
                "poursuis",
                "reprendre",
                "reprenons",
                "reprend",
                "avance",
                "avancer",
                "suivante",
                "apres",
            ]
            .contains(a)
        }) {
            (Follow::Next, None)
        } else if w
            .iter()
            .any(|a| ["aide", "aider", "accompagner", "accompagnes", "concevoir"].contains(a))
            && w.iter()
                .any(|a| ["moi", "me", "m", "la", "le", "tu"].contains(a))
        {
            (Follow::Support, None)
        } else {
            return None;
        };
    Some((op, addition))
}
#[derive(Clone, Debug)]
pub(super) struct Preview {
    pub topic: String,
    pub action: String,
    pub parts: Vec<String>,
}
pub(super) fn start_preview(text: &str) -> Option<Preview> {
    let p = parse_project(text)?;
    let (_, parts, _) = render(&Plan::Start(p.clone()));
    Some(Preview {
        topic: p.topic,
        action: p.action,
        parts,
    })
}
pub(super) fn alternatives(source: &str) -> Option<[&'static str; 2]> {
    Some(match parse_project(source)?.kind {
        Kind::Learn => [
            "partir d’un exercice et repérer ce qui bloque",
            "choisir une notion, l’illustrer puis la reformuler sans regarder l’exemple",
        ],
        Kind::Build => [
            "tester la fonction principale sur un prototype minimal",
            "dessiner d’abord l’ensemble et chiffrer ses composants avant de réaliser une pièce",
        ],
        Kind::Explore => [
            "partir d’un cas concret et en dégager les questions",
            "confronter deux explications et chercher ce qui les départage",
        ],
        Kind::Organize => [
            "partir de la date visée et remonter aux préparatifs",
            "recenser les ressources disponibles pour établir un calendrier réaliste",
        ],
    })
}
pub(super) fn goal_question(text: &str) -> bool {
    let n = normal(text);
    // Composite clause admission must cover its complete operator grammar;
    // an unrelated request containing "ensuite" is not a planning question.
    let w: Vec<_> = n.split_whitespace().collect();
    !w.is_empty()
        && w.iter().all(|a| {
            [
                "par",
                "ou",
                "on",
                "nous",
                "commence",
                "commencer",
                "commencerais",
                "commencerait",
                "debuter",
                "debut",
                "quoi",
                "que",
                "qu",
                "est",
                "ce",
                "quel",
                "quelle",
                "quels",
                "quelles",
                "tu",
                "toi",
                "je",
                "me",
                "moi",
                "m",
                "aide",
                "aider",
                "accompagner",
                "accompagnes",
                "concevoir",
                "le",
                "la",
                "les",
                "et",
                "ensuite",
                "suite",
                "etapes",
                "etape",
                "continue",
                "continuer",
                "propose",
                "proposes",
                "proposer",
                "peux",
                "pourrais",
                "comment",
                "des",
                "premiere",
                "premier",
                "demarrer",
                "debute",
                "lancer",
                "poursuivre",
                "poursuis",
                "reprendre",
                "reprenons",
                "reprend",
                "avance",
                "avancer",
                "apres",
                "suivante",
                "prochaine",
                "maintenant",
                "alors",
                "projet",
                "plan",
                "concretement",
                "ce",
                "mon",
                "notre",
                "une",
                "un",
                "pour",
                "y",
                "ca",
                "cela",
                "en",
                "fait",
                "faire",
                "faut",
                "il",
                "peut",
                "dois",
                "devrais",
                "doit",
            ]
            .contains(a)
        })
        && follow_intent(text)
            .is_some_and(|(op, _)| matches!(op, Follow::Start | Follow::Next | Follow::Support))
}
pub(super) fn render(p: &Plan) -> (&'static str, Vec<String>, Value) {
    match p {
        Plan::Start(project) => {
            let (goal, method) = match project.kind {
                Kind::Learn => (
                    "un premier concept et un exemple à vérifier",
                    "Puis on pourra essayer un exercice, confronter le résultat à une source et garder les acquis.",
                ),
                Kind::Explore => (
                    "une question concrète à laquelle nous voulons répondre",
                    "On distinguera ce qui est connu, ce qui doit être recherché et ce qui reste hypothétique.",
                ),
                Kind::Build => (
                    "la fonction voulue et les contraintes de notre projet",
                    "Puis on peut découper le résultat en composants, faire un modèle simple et vérifier ce qui fonctionne avant de l’affiner.",
                ),
                Kind::Organize => (
                    "la date visée, les personnes concernées et les moyens disponibles",
                    "Remontons ensuite de la date visée aux préparatifs indispensables pour repérer ce qui doit être réservé en premier.",
                ),
            };
            (
                "project_plan",
                vec![
                    format!(
                        "Pour {} {}, commençons par définir {goal}.",
                        project.action, project.topic
                    ),
                    method.into(),
                ],
                json!({"project":project.topic,"action":project.action,"kind":format!("{:?}",project.kind),"status":"proposed_plan","authority":false,"scope":"explicit user interest, no execution or invented facts"}),
            )
        }
        Plan::Follow {
            project,
            op,
            step,
            anchor,
            addition,
        } => {
            let (act,parts)=match op{
            Follow::Memory=>("project_memory",vec![format!("Tu voulais {} {}. C’est le projet que tu as déclaré dans notre échange.",project.action,project.topic)]),
            Follow::Suppose=>("project_followup",vec![format!("On peut envisager {} dans {}.",addition.as_deref().unwrap_or("cet ajout"),project.topic),"Il faut vérifier comment cet élément se rattache à l’ensemble, avant de le considérer comme construit.".into()]),
            Follow::Start=>("project_followup",vec![format!("Pour {}, fixons d’abord le résultat que tu veux obtenir.",project.topic),match project.kind {Kind::Learn=>"Choisissons la première notion, puis un exemple simple qui permettra de vérifier ta compréhension.",Kind::Build=>"Précisons une fonction concrète, les dimensions ou contraintes, et le composant minimal à réaliser.",Kind::Explore=>"Définissons une question précise, puis les preuves nécessaires.",Kind::Organize=>"Quel préparatif conditionne le reste du calendrier ?"}.into()]),
            Follow::Support=>("project_followup",vec![format!("Je peux t’accompagner sur {}.",project.topic),"Je peux structurer le problème, chercher des sources autorisées, et vérifier les résultats dont nous disposons. Je ne prétends pas avoir déjà construit ce qui n’a pas été exécuté.".into()]),
            Follow::Next=>("project_followup",vec![format!("Pour {}, l’étape suivante est {}.",project.topic,if *step==0{"de choisir une première partie à éprouver"}else{"de comparer le résultat aux contraintes définies et de corriger les écarts"}),"Nous garderons les résultats, les contraintes et les raisons de chaque révision.".into()]),
        };
            (
                act,
                parts,
                json!({"project":project.topic,"action":project.action,"operation":format!("{op:?}"),"stage":step,"anchor":anchor,"addition":addition,"status":"proposal_only","authority":false,"scope":"actual local project interest; no action executed"}),
            )
        }
    }
}
pub(super) fn answer(
    p: Plan,
    raw: &str,
    text: &str,
    greeting: Option<String>,
    mut records: Vec<Record>,
) -> Result<Value> {
    let (act, mut parts, mut proof) = render(&p);
    if let Plan::Start(project) = &p {
        let d = discourse::Directive {
            kind: "interest".into(),
            value: project.topic.clone(),
            source: text.into(),
        };
        discourse::validate(&d)?;
        append(&mut records, Event::Directive { directive: d })?;
        proof["anchor"] = json!(records.last().ok_or("projet absent")?.digest);
    }
    if let Some(g) = greeting {
        parts.insert(0, g);
    }
    let (chosen, decision) = select_native(vec![(act, 1)])?;
    if chosen != act {
        return Err("acte projet divergent".into());
    }
    let mut response = compose(act, parts)?;
    let output = response["text"].as_str().ok_or("texte absent")?.to_owned();
    append(
        &mut records,
        Event::Episode {
            input: raw.into(),
            act: act.into(),
            output,
            focus: None,
        },
    )?;
    verify(&records)?;
    let updated = Memory::replay(&records);
    response["world"] = proof;
    response["document"] = Value::Null;
    response["science"] = Value::Null;
    response["decision"] = decision;
    response["language"] =
        intent_model::classify(raw).unwrap_or(json!({"scope":"encodeur appris indisponible"}));
    response["act"] = json!(act);
    response["records"] = json!(records);
    response["graph"] = Rhizome::from_memory(&updated, None).plan(&records);
    response["version"] = json!(VERSION);
    response["self"] = discourse::identity(&updated, &records);
    Ok(response)
}
pub(super) fn verify_episode(
    input: &str,
    output: &str,
    act: &str,
    focus: &Option<Prop>,
    before: &[Record],
) -> Result<()> {
    if focus.is_some() {
        return Err("projet proposé devenu fait".into());
    }
    let (greeting, text) = discourse::greeting_prefix(input);
    let p = plan(text, before).ok_or("projet non rejouable")?;
    if let Plan::Start(project) = &p {
        let Some(Event::Directive { directive }) = before.last().map(|r| &r.body) else {
            return Err("intérêt projet absent".into());
        };
        if directive.kind != "interest"
            || directive.source != text
            || directive.value != project.topic
        {
            return Err("ancre projet divergente".into());
        }
    }
    let (want, mut parts, _) = render(&p);
    if want != act {
        return Err("acte projet divergent".into());
    }
    if let Some(g) = greeting {
        parts.insert(0, g);
    }
    let out = compose(act, parts)?;
    if out["text"].as_str() != Some(output) {
        return Err("texte projet divergent".into());
    }
    Ok(())
}

// Legacy project root, reconstructed from its exact admitted directive.
pub(super) fn admitted_roots(records: &[Record]) -> Option<Vec<Value>> {
    let (p, _, digest) = active_project(records)?;
    Some(vec![
        json!({"digest":digest,"topic":p.topic,"action":p.action,"constraints":[]}),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    fn next(s: &mut Value, text: &str) -> Value {
        let r=turn(&json!({"op":"turn","text":text,"records":s["records"],"require_graph":true,"actual_graph":s["graph"],"allow_public_research":true})).unwrap();
        *s = r.clone();
        r
    }
    #[test]
    fn project_interest_and_followup_are_replayed_without_claiming_execution() {
        let mut s = turn(&json!({"op":"inspect","records":[]})).unwrap();
        let a = next(&mut s, "J’aimerais concevoir une passerelle.");
        assert_eq!(a["act"], "project_plan", "{a}");
        assert_eq!(a["world"]["project"], "une passerelle");
        assert!(a["tool_request"].is_null() && a["avatar_request"].is_null());
        let b = next(&mut s, "On commence par quoi ?");
        assert_eq!(b["act"], "project_followup");
        assert_eq!(b["world"]["anchor"], a["world"]["anchor"]);
        assert!(b["text"].as_str().unwrap().contains("passerelle"));
        let c = next(&mut s, "Et ensuite ?");
        assert_eq!(c["world"]["stage"], 1);
        let d = next(&mut s, "Quel était mon objectif ?");
        assert_eq!(d["act"], "project_memory");
        assert!(d["text"].as_str().unwrap().contains("passerelle"));
        let e = next(&mut s, "Et si on ajoutait un banc ?");
        assert_eq!(e["world"]["addition"], "un banc");
        assert_eq!(e["world"]["status"], "proposal_only");
        assert!(s["records"].as_array().unwrap().iter().all(|x| !matches!(
            x["body"]["kind"].as_str(),
            Some("observation" | "rule" | "avatar_request" | "research_request")
        )));
        let shift = next(&mut s, "On change de sujet.");
        assert_eq!(shift["act"], "context_shift");
        let later = next(&mut s, "On commence par quoi ?");
        assert_ne!(later["act"], "project_followup");
    }
}
