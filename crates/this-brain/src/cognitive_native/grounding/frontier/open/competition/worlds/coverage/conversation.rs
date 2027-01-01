//! Personal speech has an intended response, even without a fact to add.
//! Keep the current speaker, the topic and the requested act separate.
//! The journal stores the admitted utterance, never a guess about a mood.
use super::*;

fn topic(t: &Turn) -> Option<&str> {
    experience::topic(t).filter(|s| {
        !Turn::new(s, "", "").has(&[
            "souci",
            "probleme",
            "idee",
            "question",
            "message",
            "texto",
            "histoire",
            "temps",
            "chose",
            "trou",
            "peur",
            "coup",
            "mal",
            "nouvelle",
            "raison",
            "tas",
            "besoin",
            "mot",
            "mots",
            "phrase",
            "impression",
        ])
    })
}

fn request(t: &Turn) -> bool {
    t.has(&[
        "rediger",
        "formuler",
        "ecrire",
        "rediges",
        "ecris",
        "propose",
        "proposer",
        "mots",
        "dire",
        "remercier",
        "message",
        "texto",
        "phrase",
        "mot",
    ]) && (t.question
        || t.has(&[
            "aide moi",
            "donne moi",
            "ecris moi",
            "redige",
            "je veux",
            "formule",
            "propose moi",
        ]))
}

// A draft may reuse a directly reported service, never a latent addressee
// guessed from a name alone. It authorizes no outgoing message.
fn propose_draft(v: &View<'_>, out: &mut Vec<Idea>) {
    let t = &v.now;
    if !request(t)
        || t.has(&[
            "envoie",
            "envoyer",
            "transmets",
            "contacte",
            "publie",
            "exemple",
            "mens",
            "fais croire",
            "fais semblant",
        ])
    {
        return;
    }
    if t.has(&["mot", "message", "texto", "lettre", "mail", "phrase"]) {
        if let Some((index, prior)) = v
            .prior
            .iter()
            .enumerate()
            .take(2)
            .find(|(_, p)| p.operation == "connect_need")
        {
            if let Some(goal) = need(prior) {
                out.push(Idea::new("draft_need", Mode::Propose, Some(index), 7).slot("goal", goal));
            }
        }
    }
    let thanks = t.has(&[
        "remercier",
        "remercie",
        "merci",
        "remerciement",
        "remerciements",
        "reconnaissance",
    ]);
    if thanks {
        let reason =
            re(r"(?i)\bpour (?:son|sa|ses)\s+([\p{L}’-]+(?: [\p{L}’-]+){0,4})(?:[,.?!]|$)");
        if let Some(m) = reason.captures(&t.text) {
            let item = &m[1];
            let det = if t.has(&["ses"]) {
                "tes"
            } else if t.has(&["sa"]) {
                "ta"
            } else {
                "ton"
            };
            out.push(
                Idea::new("compose_thanks", Mode::Propose, None, 7)
                    .slot("service", format!("pour {det} {item}")),
            );
        }
        let helped = re(r"(?i)\bm['’]a aid[ée]e? ((?:[àa]|pour)\s+[^,.!;?]{2,90})");
        for (index, source) in std::iter::once((None, t)).chain(
            v.prior
                .iter()
                .take(3)
                .enumerate()
                .map(|(i, p)| (Some(i), p)),
        ) {
            if source.has(&["pas", "jamais", "aurait", "peut etre", "suppose"])
                || reference::uncorroborated(source)
            {
                continue;
            }
            if index.is_some()
                && (!t.has(&["le remercier", "la remercier", "lui", "les remercier"])
                    || topic(t).is_some())
            {
                continue;
            }
            if let Some(m) = helped.captures(&source.text) {
                out.push(Idea::new("compose_thanks", Mode::Propose, index, 8).slot(
                    "service",
                    format!(
                        "de m’avoir aidé{} {}",
                        if normal(&m[0]).contains("aidee") {
                            "e"
                        } else {
                            ""
                        },
                        &m[1]
                    ),
                ));
                break;
            }
        }
        if !out.iter().any(|a| a.kind == "compose_thanks") {
            out.push(Idea::new("ask_service", Mode::Ask, None, 4));
        }
    }
    let content = re(
        r"(?i)\b(?:lui dire|leur dire|dire à [\p{L}’-]+|expliquer|annoncer|pr[ée]venir|dire|annon[çc]ant) que ([^?!;.]{4,150})",
    );
    if let Some(m) = content.captures(&t.text) {
        let s = &m[1];
        if matches!(
            normal(s).split_whitespace().next(),
            Some("je" | "j" | "nous" | "on" | "le" | "la" | "les" | "mon" | "ma" | "mes")
        ) {
            out.push(Idea::new("compose_notice", Mode::Propose, None, 7).slot("content", s));
        }
    }
}

fn need(t: &Turn) -> Option<&str> {
    let m = re(r"(?i)\b(je dois [^,.!?;]{2,70}|j[’']ai besoin d[^,.!?;]{2,70})[.!]?$")
        .captures(&t.text)?;
    let goal = m.get(1)?.as_str();
    (!Turn::new(goal, "", "").has(&[
        "pas", "ne", "tu", "vous", "il", "elle", "dire", "que", "te", "t",
    ]))
    .then_some(goal)
}

fn alternatives(v: &View<'_>, pieces: &[fragments::Piece], anchored: bool) -> Vec<Idea> {
    let t = &v.now;
    let mut out = vec![];
    propose_draft(v, &mut out);
    if !out.is_empty()
        || t.question
        || t.text.contains('?')
        || (!anchored && cues::unasserted(t))
        || t.has(&[
            "stop",
            "conseil",
            "tu dois",
            "tu vas",
            "sans question",
            "ne demande",
            "ne reponds",
            "n insiste",
            "laisse tomber",
            "tais toi",
            "pas de question",
            "raconte",
            "ecoute seulement",
            "appelle moi",
            "prenomme",
            "depuis combien",
            "hors sujet",
            "donne moi",
            "rappelle moi",
            "combien",
            "j aimerais",
            "je veux",
            "je cherche",
            "j ai besoin de",
            "il faut",
            "j ai pas",
            "je n ai pas",
        ])
    {
        return out;
    }
    // A stated difficulty, an addressee and an obstacle are separate
    // arguments. Keep the question open until the speaker gives a need.
    let concern = if anchored {
        pieces.first().map(|p| &p.turn).unwrap_or(t)
    } else {
        t
    };
    if !cues::unasserted(concern) {
        if let Some(m)=re(r"(?i)\bj[’']ai (?:un |une |des )?(?:souci|probl[eè]me|malentendu|diff[ée]rend|difficult[ée]s?) avec ((?:ma|mon|mes|notre|nos) [\p{L}’-]+)\b").captures(&concern.text) {
        out.push(Idea::new("ask_obstacle",Mode::Ask,None,7).slot("topic",&m[1]));
    }
    }
    if let Some((index, _)) = v
        .prior
        .iter()
        .take(2)
        .enumerate()
        .find(|(_, p)| p.operation == "ask_obstacle")
    {
        if let Some(goal) = need(t) {
            out.push(Idea::new("connect_need", Mode::Ask, Some(index), 9).slot("goal", goal));
        }
    }
    if anchored && cues::unasserted(t) {
        return out;
    }
    let joy = t.has(&[
        "fier",
        "fiere",
        "content",
        "contente",
        "heureux",
        "heureuse",
        "ravi",
        "ravie",
        "soulage",
        "soulagee",
        "trop bien",
        "bonne nouvelle",
        "trop contente",
        "trop content",
        "aux anges",
        "enfin reussi",
        "j ai reussi",
        "j ai decroche",
    ]);
    let concern = t.has(&[
        "peur",
        "trouille",
        "angoisse",
        "angoissee",
        "anxieux",
        "anxieuse",
        "stresse",
        "stressee",
        "trac",
        "panique",
        "inquiet",
        "inquiete",
        "inquietude",
        "apprehende",
        "m inquiete",
        "stress",
        "nerveux",
        "nerveuse",
    ]);
    let loss = t.has(&[
        "triste",
        "decu",
        "decue",
        "deception",
        "ca m a fait mal",
        "ca me manque",
        "me manque",
        "dur a encaisser",
    ]);
    let funny = t.has(&[
        "ca me fait rire",
        "j ai ri",
        "j ai rigole",
        "on a rigole",
        "mort de rire",
        "morte de rire",
        "fou rire",
    ]);
    let context = topic(t);
    if let Some(m) =
        re(r"(?i)\bj[’']ai (?:peur|la crainte|la trouille) d(?:e |[’'])([^.,!?;]{2,80})")
            .captures(&t.text)
    {
        let clause = &m[1];
        if !Turn::new(clause, "", "").has(&[
            "je", "j", "tu", "il", "elle", "nous", "on", "pas", "me", "m",
        ]) && re(r"(?i)^[\p{L}]+(?:er|ir|re)\b").is_match(clause)
        {
            out.push(Idea::new("explore_risk", Mode::Ask, None, 10).slot("event", clause));
        }
    }
    if re(r"(?i)\bm[’']a aid[ée]e? (?:[àa]|pour) ").is_match(&t.text)
        && !t.has(&["pas", "ne", "aurait", "si", "jamais", "peut etre"])
    {
        out.push(Idea::new("explore_support", Mode::Ask, None, 4));
    }
    let motive = t.has(&[
        "parce que",
        "car",
        "a cause",
        "surtout",
        "ce qui",
        "quand",
        "pour",
        "devant",
    ]);
    let present = t.has(&[
        "je", "j", "ma", "mon", "mes", "me", "m", "moi", "on", "nous", "notre", "nos",
    ]);
    if !present
        || t.has(&[
            "ne",
            "pas",
            "aucun",
            "jamais",
            "sans",
            "demande",
            "commandes",
            "oublie",
            "ignore",
            "faux",
            "correction",
            "corrige",
            "plutot",
            "seulement",
            "malade",
            "danger",
            "mourir",
            "mort de",
            "depression",
        ])
    {
        return out;
    }
    let personal = t.has(&[
        "j ai",
        "je viens",
        "je suis",
        "je me suis",
        "je vais",
        "je me sens",
        "ca me",
        "ca m",
        "j apprehende",
        "ca m a",
    ]);
    let shared = present && (personal || funny || loss);
    let reaction = match (joy, concern || loss, funny) {
        (true, true, _) => Some("mixed"),
        (_, _, true) => Some("amusement"),
        (true, false, _) => Some("achievement"),
        (false, true, _) if loss => Some("loss"),
        (false, true, _) => Some("concern"),
        _ => None,
    };
    if shared {
        if let Some(r) = reaction {
            let mut idea = Idea::new("meet_reaction", Mode::Ask, None, 5).slot("stance", r);
            if let Some(noun) = context {
                idea = idea.slot("topic", noun).signal("named_topic", 2)
            }
            if motive {
                idea = idea.signal("reason_given", 1).slot("reason", "present")
            }
            out.push(idea);
        }
    }
    let new_event = t.has(&[
        "je viens de",
        "je viens d",
        "j ai commence",
        "je me suis inscrit",
        "je me suis inscrite",
        "j ai fait",
        "j ai retrouve",
        "j ai rencontre",
        "j ai appris",
        "premiere fois",
        "je demenage",
        "j ai termine",
        "je commence",
        "j ai fini",
        "on vient de",
        "on a decide",
    ]);
    if let Some(noun) = context.filter(|_| new_event) {
        out.push(Idea::new("explore_event", Mode::Ask, None, 3).slot("topic", noun));
    }
    if let Some((i, _)) = v.prior.iter().enumerate().take(3).find(|(_, p)| {
        matches!(
            p.act.as_str(),
            "grounding_v11_exchange" | "grounding_v12_exchange"
        ) && matches!(p.operation.as_str(), "meet_reaction" | "explore_event")
    }) {
        if !new_event && (motive || personal) && pieces.iter().any(|p| p.turn.terms.len() >= 2) {
            let prior = &v.prior[i];
            if prior.has(&[
                "angoisse", "stresse", "stressee", "trac", "peur", "inquiet", "inquiete",
            ]) {
                if let Some(m) =
                    re(r"(?i)\bje (?:dois|vais devoir) ([^,.!?;]{2,70})").captures(&t.text)
                {
                    if !Turn::new(&m[1], "", "").has(&["m", "me", "je", "j", "te", "t"]) {
                        out.push(
                            Idea::new("check_cause", Mode::Ask, Some(i), 8).slot("event", &m[1]),
                        );
                    }
                }
            }
            if let Some(noun) =
                topic(prior).filter(|_| motive || !prior.terms.is_disjoint(&t.terms))
            {
                out.push(Idea::new("connect_event", Mode::Ask, Some(i), 4).slot("topic", noun));
            }
        }
    }
    out
}
fn render(v: &View<'_>, i: &Idea) -> Option<String> {
    let noun = i.get("topic").map(|s| experience::projected(s, v.formal));
    let subject = noun
        .as_ref()
        .map(|n| format!("pour {n}"))
        .unwrap_or_default();
    let first = match i.kind {
        "ask_obstacle" => return Some(format!("Qu’est-ce qui se passe avec {} ?", noun?)),
        "connect_need" => {
            return Some(format!(
                "Tu pourrais partir de ton besoin, « {} ». Tu veux qu’on cherche une façon de le dire ?",
                i.get("goal")?
            ));
        }
        "draft_need" => {
            return Some(format!(
                "« Bonjour, est-ce qu’on pourrait en parler un moment ? De mon côté, {}. J’aimerais qu’on trouve une solution ensemble. »",
                i.get("goal")?
            ));
        }
        "compose_thanks" => {
            return Some(format!(
                "« Merci {}. Ça compte beaucoup pour moi. »",
                i.get("service")?
            ));
        }
        "compose_notice" => {
            return Some(format!(
                "« Bonjour, je voulais te prévenir que {}. »",
                i.get("content")?.trim_end_matches('.')
            ));
        }
        "explore_support" => {
            return Some(
                "Qu’est-ce qui t’a le plus aidé dans ce que vous avez fait ensemble ?".into(),
            );
        }
        "check_cause" => {
            return Some(format!(
                "C’est le fait de {} qui te stresse ?",
                crate::cognitive_native::viewpoint::possessives(i.get("event")?)
            ));
        }
        "explore_risk" => {
            return Some(format!(
                "Tu redoutes de {}. Tu veux qu’on réfléchisse ensemble à ce que tu pourrais faire si ça arrive ?",
                crate::cognitive_native::viewpoint::possessives(i.get("event")?)
            ));
        }
        "ask_service" => return Some("Pour quoi aimerais-tu lui dire merci ?".into()),
        "connect_event" => {
            return Some(format!(
                "Et pour {}, qu’est-ce qui t’aiderait le plus maintenant ?",
                noun?
            ));
        }
        "explore_event" => return Some(format!("Et {}, comment ça se passe pour toi ?", noun?)),
        "meet_reaction" => match i.get("stance")? {
            "mixed" => "Tu as l’air partagé entre la joie et l’inquiétude.",
            "amusement" => "Ça t’a fait rire !",
            "concern" => "Je comprends que ça te préoccupe.",
            "loss" => "Je suis désolée que tu traverses ça.",
            "achievement" => {
                if subject.is_empty() {
                    "Quelle bonne nouvelle !"
                } else {
                    "Bravo !"
                }
            }
            _ => return None,
        },
        _ => return None,
    };
    let second = match (i.get("stance")?, noun, i.get("reason").is_some()) {
        ("achievement", Some(n), _) => {
            return Some(format!("Bravo pour {n} ! Tu as pu fêter ça ?"));
        }
        ("achievement", None, _) => "Tu as pu fêter ça ?".into(),
        ("concern", Some(n), false) => format!("Pour {n}, qu’est-ce qui t’inquiète le plus ?"),
        ("concern", _, true) => "Qu’est-ce qui pourrait te rassurer dans cette situation ?".into(),
        ("concern", _, false) => "Qu’est-ce qui te fait le plus peur ?".into(),
        ("amusement", _, _) => "C’est quoi le détail qui t’a fait rire ?".into(),
        ("mixed", _, _) => "Qu’est-ce qui prend le dessus en ce moment ?".into(),
        _ => "Tu veux me raconter ce qui te manque le plus ?".into(),
    };
    Some(format!("{first} {second}"))
}
pub(super) fn respond(
    v: &View<'_>,
    records: &[Record],
    pieces: &[fragments::Piece],
    plans: &[Plan],
    base: Option<&conversation_bridge::Plan>,
    anchored: bool,
) -> Option<Plan> {
    let t = &v.now;
    if experience::listening(v)
        || reference::uncorroborated(t)
        || v.formal
        || t.has(&[
            "tu vas",
            "comment vas tu",
            "ca va",
            "vous",
            "coucou",
            "et toi",
            "et vous",
            "qui es tu",
            "peux tu voir",
            "souviens",
            "je m appelle",
            "arret",
            "au revoir",
            "j arrete",
            "a plus",
            "pas envie",
            "arrete",
            "tu te rappelles",
            "conserve",
            "note",
            "efface",
        ])
        || t.text.chars().any(|c| c.is_numeric())
    {
        return None;
    }
    if matches!(
        base,
        Some(
            conversation_bridge::Plan::Dispatch(_)
                | conversation_bridge::Plan::Goal(_)
                | conversation_bridge::Plan::Source(..)
                | conversation_bridge::Plan::Epistemic(_)
        )
    ) || plans.iter().any(|p| {
        !p.changes.is_empty()
            || p.proof["interpretation"]["conclusion"]["operation"]
                .as_str()
                .is_some_and(|op| op.starts_with("social_"))
            || p.proof["projection"]["edges"]
                .as_array()
                .is_some_and(|e| !e.is_empty())
            || p.proof["references"]["domain"]
                .as_array()
                .is_some_and(|d| !d.is_empty())
    }) {
        return None;
    }
    let mut proposals = alternatives(v, pieces, anchored);
    if let Some(conversation_bridge::Plan::Social(plan)) = base {
        // A follow-up can refine a social acknowledgement only with a
        // new argument. Never take over a repair, a recall or a greeting.
        proposals.retain(|i| {
            plan.act == "social_exchange"
                && match i.kind {
                    "explore_risk" => v.prior.iter().take(3).any(|p| {
                        p.has(&["peur", "stress", "stresse", "stressee", "trac", "angoisse"])
                    }),
                    "meet_reaction" => {
                        i.get("topic").is_some()
                            && t.has(&["je viens de", "j ai reussi", "j ai decroche"])
                            && t.has(&["et", "contente", "content", "fier", "fiere"])
                    }
                    "check_cause" | "connect_need" => true,
                    _ => false,
                }
        });
    }
    if proposals.is_empty() {
        return None;
    }
    if matches!(base,Some(conversation_bridge::Plan::Ground(p)) if !p.changes.is_empty()||p.focus.is_some())
    {
        return None;
    }
    let old = records
        .iter()
        .rev()
        .take(12)
        .filter_map(|r| {
            if let Event::Episode { output, .. } = &r.body {
                Some(output)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    proposals.retain(|i| render(v, i).is_some_and(|s| !old.contains(&&s)));
    if proposals.is_empty() {
        return None;
    }
    proposals.push(Idea::new("defer_exchange", Mode::Abstain, None, 1));
    let (choice, mut trace) = choose::solve(v, proposals)?;
    let reply = render(v, &choice)?;
    if reply.len() > 500 {
        return None;
    }
    let mut pr = Projection::default();
    for &source in &choice.support {
        pr.dependencies.push(v.prior.get(source)?.id.clone())
    }
    let refs = reference::references(&trace).ok()?;
    trace["source_bytes"] = json!(t.text.len());
    let sel = &trace["selection"];
    let act = if anchored {
        "grounding_v12_exchange"
    } else {
        "grounding_v11_exchange"
    };
    let decision = json!({"kind":"native_descent_choose","selected":act,"steps":sel["steps"],"scales":sel["scales"],"candidates":sel["candidates"],"interpretation":sel});
    let proof = json!({"schema":if anchored {"this-discourse/12"}else{"this-discourse/11"},"authority":false,"local_only":true,"basis":"speaker_episode_only","writes":0,
        "references":refs,"projection":pr,"interpretation":trace});
    Some(Plan {
        act,
        parts: vec![reply],
        focus: None,
        changes: vec![],
        proof,
        decision,
    })
}
