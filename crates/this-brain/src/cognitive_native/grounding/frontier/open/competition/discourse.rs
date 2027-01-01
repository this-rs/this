//! Pragmatic alternatives to a literal replay. Evidence for the speaker's
//! goal can support advice or a draft, never perception, delivery or a new
//! factual event. Only the winning move gets a surface realization.
use super::*;

fn no_question(v: &View<'_>) -> bool {
    std::iter::once(&v.now)
        .chain(v.prior.iter().take(6))
        .take_while(|t| !t.has(&["pose moi", "demande moi"]))
        .any(|t| {
            t.has(&[
                "sans question",
                "sans questions",
                "pas de question",
                "pas de questions",
                "ne me pose",
                "ne pose pas",
                "sans me poser",
                "ecoute moi",
                "pas de conseils",
            ])
        })
}

// Return the speaker turns that can fill an implicit argument. A correction
// or denial closes the search. A courtesy turn or an explicitly marked
// digression need not close it. Do not recover antecedents from reply text.
fn sources<'a>(v: &'a View<'_>) -> impl Iterator<Item = (usize, &'a Turn)> {
    v.prior
        .iter()
        .take(6)
        .enumerate()
        .take_while(|(_, p)| {
            !p.has(&[
                "je corrige",
                "correction",
                "en fait",
                "au lieu",
                "je voulais dire",
                "a la place",
                "pas",
                "annule",
                "annuler",
                "plus besoin",
                "oublie",
                "laisse tomber",
                "finalement",
                "fini",
                "je plaisante",
                "je rigole",
                "ce n est plus",
                "rien a voir",
            ])
        })
        .filter(|(_, p)| {
            links::episode(p)
                && !blocked(p)
                && !qualified(p)
                && !reference::uncorroborated(p)
                && !p.text.contains(['«', '»', '“', '”', '"', '?'])
                && !p.has(&[
                    "pas",
                    "jamais",
                    "aucun",
                    "ne",
                    "exemple",
                    "il dit",
                    "elle dit",
                    "m a dit",
                    "a dit",
                    "on dit",
                    "j ai lu",
                    "il parait",
                    "imagine",
                    "sans doute",
                    "en passant",
                    "au fait",
                    "parenthese",
                    "a propos",
                    "entre parentheses",
                ])
        })
}

fn hearing(t: &Turn) -> bool {
    t.has(&[
        "bruit",
        "bruits",
        "grincement",
        "sifflement",
        "bourdonnement",
        "claquement",
        "bip",
        "fracas",
        "vacarme",
    ])
}

fn perception(v: &View<'_>, table: &mut Table) {
    let t = &v.now;
    if sensors::perception_kind(&t.n).is_some()
        || t.has(&[
            "parler de",
            "ce que",
            "moi",
            "signifie",
            "entends par",
            "message",
            "texte",
            "phrase",
            "pas",
            "plus",
            "jamais",
        ])
    {
        return;
    }
    let heard = sources(v).find(|(_, p)| hearing(p)).map(|(k, _)| k);
    if t.question
        && t.has(&[
            "tu l entends",
            "tu les entends",
            "vous l entendez",
            "vous les entendez",
            "l entends tu",
            "t entends ca",
        ])
    {
        // A speaker's description is not a sensor observation. Absence of
        // a description must not increase the assistant's authority.
        table.add(
            Idea::new("act_perception", Mode::Abstain, heard, 12)
                .slot("channel", "sound")
                .slot("sensor", "unobserved"),
            vec![],
        );
    } else if let Some(k) = heard {
        if t.question
            && t.has(&[
                "ca pourrait etre",
                "ca peut etre",
                "ca vient d ou",
                "d ou ca vient",
                "a ton avis",
                "tu crois que c est quoi",
            ])
            && t.has(&[
                "comme",
                "ressemble",
                "bruit",
                "bruits",
                "son",
                "coups",
                "claque",
                "siffle",
                "grince",
            ])
        {
            let mut idea = Idea::new("act_distinguish", Mode::Ask, Some(k), 9)
                .slot("channel", "sound")
                .slot("source", "unidentified");
            if t.has(&["coups", "toc", "claque", "tape"]) {
                idea = idea.slot("shape", "impact")
            }
            if t.has(&["regulier", "reguliers", "en rythme", "regulierement"]) {
                idea = idea.slot("rhythm", "regular")
            }
            table.add(idea, vec![]);
        }
    } else if !t.question
        && hearing(t)
        && t.has(&["j entends", "j ai entendu", "il y a", "y a"])
        && t.n.split_whitespace().count() <= 12
    {
        table.add(
            Idea::new("act_sound", Mode::Ask, None, 7).slot("source", "speaker"),
            vec![],
        );
    }
}

fn strain(t: &Turn) -> bool {
    t.has(&[
        "trac",
        "stress",
        "stresse",
        "stressee",
        "angoisse",
        "angoissee",
        "nerveux",
        "nerveuse",
        "ventre noue",
        "gorge nouee",
        "boule au ventre",
        "peur",
        "panique",
        "tendu",
        "tendue",
    ]) && t.has(&["je", "j", "mon", "ma", "me", "moi"])
        && !t.has(&[
            "il", "elle", "lui", "sa", "son", "ses", "pas", "jamais", "plus", "ne",
        ])
}

fn public_speech(t: &Turn) -> bool {
    (t.has(&[
        "expose",
        "presentation",
        "discours",
        "en public",
        "a l oral",
        "sur scene",
        "jury",
        "auditoire",
    ]) || t.has(&["devant"])
        && t.has(&[
            "prendre la parole",
            "parler",
            "chanter",
            "passer",
            "presenter",
        ]))
        && t.has(&[
            "je dois",
            "je passe",
            "je vais",
            "je dois faire",
            "il faut que je",
            "faut que je",
            "mon",
            "ma",
        ])
        && !t.has(&["pas", "deja fait", "hier", "il y a"])
}

fn working(v: &View<'_>, table: &mut Table) {
    let t = &v.now;
    let goal = sources(v).find(|(_, p)| public_speech(p)).map(|(k, _)| k);
    let concern = sources(v).find(|(_, p)| strain(p)).map(|(k, _)| k);
    if !t.question {
        if strain(t) && t.has(&["ventre noue", "gorge nouee", "boule au ventre"]) {
            table.add(
                Idea::new("act_listen", Mode::Ask, goal, 9).slot("source", "speaker"),
                vec![],
            );
        } else if let Some(k) = concern.filter(|_| public_speech(t)) {
            table.add(
                Idea::new("act_prepare", Mode::Ask, Some(k), 10)
                    .slot("goal", "public_speech")
                    .signal("links_concern", 2),
                vec![],
            )
        }
        return;
    }
    let repeat = t.has(&[
        "autre idee",
        "une autre",
        "autre chose",
        "deuxieme idee",
        "et sinon",
    ]) && v.prior.first().is_some_and(|p| {
        matches!(
            p.operation.as_str(),
            "act_pause" | "act_practice" | "act_share" | "act_keepsake"
        )
    });
    let practical = t.has(&[
        "comment",
        "quoi",
        "un truc",
        "une idee",
        "une astuce",
        "un conseil",
        "conseilles",
        "tu ferais",
        "une technique",
        "une piste",
        "une solution",
        "m aider",
    ]) || repeat;
    if !practical
        || t.has(&[
            "pourquoi",
            "conseil medical",
            "medicament",
            "ordonnance",
            "maladie",
            "suicide",
            "me tuer",
            "pas de conseils",
            "sans conseil",
            "sans conseils",
            "sans repondre",
            "pas envie",
            "deja fait",
            "au lieu",
            "contraire",
            "souviens",
            "rappelle moi",
            "annuler",
            "sans en parler",
        ])
    {
        return;
    }
    let fast = t.has(&[
        "vite",
        "rapide",
        "rapidement",
        "minute",
        "minutes",
        "maintenant",
        "tout de suite",
    ]);
    let pause = t.has(&[
        "me calmer",
        "me detendre",
        "me poser",
        "destresser",
        "me concentrer",
        "souffler",
        "calmer le stress",
    ]);
    let action = t.has(&[
        "commencer",
        "debuter",
        "me lancer",
        "demarrer",
        "dire",
        "me preparer",
    ]);
    if pause || (concern.is_some() && (action || repeat) && goal.is_some()) {
        let mut i = Idea::new("act_pause", Mode::Propose, concern, 6)
            .slot("purpose", "settle")
            .signal("explicit_purpose", i64::from(pause) * 4)
            .signal("brief", i64::from(fast) * 2);
        if let Some(k) = goal {
            i = i.via(k).slot("goal", "public_speech");
        }
        offer(v, table, i, repeat);
    }
    if let Some(k) = goal.filter(|_| action || pause || repeat) {
        let i = Idea::new("act_practice", Mode::Propose, Some(k), 7)
            .slot("purpose", "start")
            .signal("explicit_purpose", i64::from(action) * 4);
        offer(v, table, i, repeat);
    }
    let celebration = t.has(&[
        "fete",
        "feter",
        "celebrer",
        "celebre",
        "marquer le coup",
        "marquer ca",
        "savourer",
    ]);
    let continuing = repeat
        && v.prior
            .first()
            .is_some_and(|p| matches!(p.operation.as_str(), "act_share" | "act_keepsake"));
    if !(celebration || continuing) {
        return;
    }
    if let Some((k, _)) = sources(v).find(|(_, p)| {
        matches!(
            p.operation.as_str(),
            "exp_success" | "social_celebrate" | "exp_joy"
        )
    }) {
        let private = std::iter::once(t).chain(v.prior.iter().take(k)).any(|p| {
            p.has(&[
                "seul",
                "seule",
                "discretement",
                "sans le dire",
                "sans personne",
                "en solo",
                "sans en parler",
                "sans partager",
                "sans prevenir",
                "sans appeler",
            ])
        });
        let together = t.has(&["ensemble", "amis", "famille", "avec", "deux"]);
        for (kind, weight, method) in [("act_share", 7, "share"), ("act_keepsake", 6, "record")] {
            let mut i = Idea::new(kind, Mode::Propose, Some(k), weight)
                .slot("purpose", "celebrate")
                .slot("method", method)
                .slot("cost", "none")
                .signal("shared", i64::from(together && method == "share") * 2);
            if private && method == "share" {
                i = i.slot("incompatible", "privacy")
            }
            offer(v, table, i, repeat);
        }
    }
}

fn offer(v: &View<'_>, table: &mut Table, mut i: Idea, repeat: bool) {
    if repeat {
        for (k, prior) in v.prior.iter().enumerate().take_while(|(_, p)| {
            matches!(
                p.operation.as_str(),
                "act_pause" | "act_practice" | "act_share" | "act_keepsake"
            )
        }) {
            i = i.via(k);
            if prior.operation == i.kind {
                i = i.slot("incompatible", "already_proposed")
            }
        }
    }
    table.add(i, vec![])
}

// A draft has a speaker, an intended recipient and a purpose. Fill an
// ellipsis from one compatible prior witness only. A detail is not a
// contact address and a draft does not confer authority to send it.
fn communication(v: &View<'_>, h: &Timeline, table: &mut Table) {
    let t = &v.now;
    if t.has(&[
        "pas",
        "jamais",
        "deja",
        "message precedent",
        "dernier message",
        "je t ai dit",
        "envoye",
        "envoyee",
        "transmis",
        "expedie",
        "envoie",
        "contacte",
        "appelle",
        "envoi",
    ]) {
        return;
    }
    if t.question
        && t.has(&[
            "tu as",
            "tu aurais",
            "t aurais",
            "vous avez",
            "as tu",
            "t as",
        ])
        && t.has(&[
            "son numero",
            "le numero de",
            "son mail",
            "son adresse mail",
            "telephone de",
            "son adresse e mail",
        ])
        && !t.has(&[
            "de page",
            "de telephone que",
            "je t ai donne",
            "rappelle",
            "je t ai donne son",
        ])
    {
        // No claim about what the speaker may have shared in another session.
        table.add(
            Idea::new("act_contact", Mode::Abstain, None, 9).slot("missing", "address_book"),
            vec![],
        );
        return;
    }
    let medium = t.has(&[
        "phrase",
        "texto",
        "mot",
        "message",
        "carte",
        "lettre",
        "mail",
        "sms",
        "courriel",
        "brouillon",
    ]);
    let composing = t.has(&[
        "ecris",
        "ecrire",
        "redige",
        "rediger",
        "formule",
        "formuler",
        "fais moi",
        "propose",
        "composer",
        "compose",
        "dire",
        "aide",
        "aides",
        "aider",
        "remercier",
    ]);
    if !composing || !(t.question || medium || t.has(&["redige", "compose", "ecris"])) {
        return;
    }
    if t.has(&["remercier", "dire merci"])
        && t.has(&[
            "le remercier",
            "la remercier",
            "lui dire merci",
            "les remercier",
        ])
    {
        // Preserve the participle and complement of a first-person benefit.
        // Never thank somebody on the strength of quoted or denied conduct.
        let relation = re(
            r"(?i)\bm['’]a ((?:donn[ée]|rendu|apport[ée]|montr[ée]|appris|offert|transmis|permis|redonn[ée]) [\p{L}'’ -]{2,68})[.!]*$",
        );
        let mut matches=sources(v).filter_map(|(k,p)|{
            let phrase=relation.captures(&p.text)?.get(1)?.as_str().trim();
            let n=normal(phrase);
            (!re(r"\b(?:il|elle|son|sa|ses|ils|elles|dit|que|et|mais|pourtant|jamais|plus|qu|pas|mal|peur|honte|tort)\b").is_match(&n)).then_some((k,phrase))
        });
        if let (Some((k, because)), None) = (matches.next(), matches.next()) {
            table.add(
                Idea::new("act_draft", Mode::Propose, Some(k), 11)
                    .slot("purpose", "thanks")
                    .slot("reason", because)
                    .slot("authority", "draft"),
                vec![],
            );
        }
    }
    if medium
        && t.has(&[
            "rapporte",
            "rende",
            "rendent",
            "ramene",
            "rendre",
            "rapporter",
            "ramener",
        ])
        && t.has(&["me", "m", "moi"])
    {
        let rows = h
            .live()
            .filter(|r| {
                r.edge.relation == Kind::Holder
                    && !r.edge.withdrawn
                    && !matches!(normal(&r.edge.value).as_str(), "toi" | "vous")
            })
            .collect::<Vec<_>>();
        let mut addressed = rows.iter().filter(|r| {
            cues::mentions(t, &r.edge.subject)
                || (rows.len() == 1
                    && t.has(&["me le", "me la", "me les", "me l"])
                    && !re(r"\b(?:à|pour|que) [\p{Lu}][\p{L}’-]+").is_match(&t.text))
        });
        if let (Some(r), None) = (addressed.next(), addressed.next()) {
            let object = if matches!(
                normal(&r.edge.subject).split_whitespace().next(),
                Some("mon" | "ma" | "mes" | "notre" | "nos")
            ) {
                r.edge.subject.clone()
            } else {
                realize::article(&r.edge.subject)
            };
            let mut idea = Idea::new("act_draft", Mode::Propose, Some(r.witness), 11)
                .slot("purpose", "return")
                .slot("object", object)
                .slot("authority", "draft");
            if let Some(day) = cues::day(&t.text)
                .or(t.has(&["demain"]).then_some("demain"))
                .or(t.has(&["ce soir"]).then_some("ce soir"))
            {
                idea = idea.slot("day", day);
            }
            table.add(idea, vec![]);
        }
    }
}

pub(super) fn propose(
    v: &View<'_>,
    h: &Timeline,
    table: &mut Table,
    plans: &[Plan],
    base: Option<&conversation_bridge::Plan>,
) {
    let t = &v.now;
    if matches!(
        base,
        Some(
            conversation_bridge::Plan::Social(_)
                | conversation_bridge::Plan::Goal(_)
                | conversation_bridge::Plan::Dispatch(_)
        )
    ) || plans
        .iter()
        .any(|p| !p.changes.is_empty() || p.act.ends_with("_revise"))
        || t.has(&[
            "correction",
            "rectifie",
            "je corrige",
            "tu te souviens",
            "te rappelles",
            "ce que j ai dit",
            "portrait",
            "traduire",
            "traduis",
            "cite",
            "j ai dit",
            "imagine",
            "suppose",
            "d apres",
            "a dit",
            "on dit",
            "il dit",
            "elle dit",
            "ne fais rien",
        ])
    {
        return;
    }
    if t.question
        && t.has(&[
            "du temps",
            "un peu de temps",
            "un instant",
            "une seconde",
            "une minute",
        ])
        && t.has(&["pour moi", "pour discuter", "pour parler", "pour m ecouter"])
        && t.n.split_whitespace().count() <= 10
        && !t.has(&["plus", "pas", "je", "il", "elle", "calculer", "combien"])
    {
        table.add(
            Idea::new("act_floor", Mode::Tell, None, 9).slot("speaker", "available"),
            vec![],
        );
        return;
    }
    perception(v, table);
    communication(v, h, table);
    if !no_question(v) && !t.has(&["sans conseils", "sans conseil"]) {
        working(v, table)
    }
}

pub(super) fn answer(v: &View<'_>, i: &Idea) -> Option<String> {
    let say = |plain: &'static str, formal: &'static str| if v.formal { formal } else { plain };
    let text=match i.kind{
        "act_floor"=>say("Bien sûr, je t’écoute.","Bien sûr, je vous écoute.").to_owned(),
        "act_contact"=>"Je n’ai pas accès au carnet d’adresses ici.".into(),
        "act_perception"=> {
            let beginning=if i.origin.is_some(){"Je n’entends pas ce bruit d’ici."}else{"Je n’ai pas accès au son ambiant ici."};
            if no_question(v){return Some(beginning.to_owned())}
            let question=if i.origin.is_some(){"Est-ce que ça se répète ?"}else{say("Qu’est-ce que tu entends ?","Qu’est-ce que vous entendez ?")};
            format!("{beginning} {question}")
        }
        "act_distinguish"=>{
            let test=if i.get("shape")==Some("impact"){"Un objet qui bouge avec le vent pourrait faire ce genre de bruit."}
                else{"Je ne peux pas en identifier la source à distance."};
            if no_question(v){return Some(test.to_owned())}
            let check=if i.get("rhythm").is_some(){"Est-ce que ça s’arrête par moments ?"}else{"Le rythme est régulier ou il varie ?"};
            format!("{test} {check}")
        }
        "act_sound"=>if no_question(v){say("Je t’écoute.","Je vous écoute.")}else{"Ça ressemble à quoi, ce bruit ?"}.into(),
        "act_listen"=>say("Ça a l’air éprouvant. Tu veux m’en parler ?","Ça a l’air éprouvant. Vous voulez m’en parler ?").into(),
        "act_prepare"=>say("Ça peut mettre la pression. Tu veux qu’on répète la première phrase ensemble ?","Ça peut mettre la pression. Vous voulez qu’on répète la première phrase ensemble ?").into(),
        "act_pause"=>{
            let start=say("Pose les pieds au sol et souffle doucement, sans forcer.","Posez les pieds au sol et soufflez doucement, sans forcer.");
            let next=if i.get("goal").is_some(){
                say("Puis concentre-toi juste sur ta première phrase.","Puis concentrez-vous juste sur votre première phrase.")
            }else{say("Relâche les épaules.","Relâchez les épaules.")};
            format!("{start} {next}")
        }
        "act_practice"=>say("Essaie de dire à voix basse la première phrase, puis fais une pause avant la suite.","Essayez de dire à voix basse la première phrase, puis faites une pause avant la suite.").into(),
        "act_share"=>say("Tu pourrais partager la bonne nouvelle avec un proche et choisir ensemble une chanson pour marquer le coup, sans rien dépenser.","Vous pourriez partager la bonne nouvelle avec un proche et choisir ensemble une chanson pour marquer le coup, sans rien dépenser.").into(),
        "act_keepsake"=>say("Tu pourrais t’écrire une petite lettre à rouvrir dans un an, avec la date et ce que tu ressens aujourd’hui.","Vous pourriez vous écrire une petite lettre à rouvrir dans un an, avec la date et ce que vous ressentez aujourd’hui.").into(),
        "act_draft"=>{
            let t=&v.now;
            let body=match i.get("purpose")?{
                "thanks"=>format!("Merci de m’avoir {}.",i.get("reason")?),
                "return"=>{
                    let day=i.get("day").map_or(String::new(),|d|format!(" {d}"));
                    let ask=if t.has(&["poli","formel","vouvoie","vouvoyant"]){"Pourriez-vous"}else{"Tu pourrais"};
                    format!("{ask} me rapporter {}{day} ? Merci !",i.get("object")?)
                }
                _=>return None,
            };
            return Some(format!("« {body} »"))
        }
        _=>return None,
    };
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn select(text: &str, history: &[(&str, &str)]) -> Option<(Idea, String)> {
        let memory = Memory::default();
        let prior = history
            .iter()
            .enumerate()
            .map(|(k, (s, operation))| {
                let mut t = Turn::new(s, &format!("event-{k}"), "grounding_v9_listen");
                t.operation = (*operation).to_owned();
                t
            })
            .collect();
        let v = View {
            now: Turn::new(text, "", ""),
            formal: false,
            prior,
            memory: &memory,
        };
        let mut table = Table::default();
        propose(&v, &Timeline::default(), &mut table, &[], None);
        assert!(table.projections.is_empty());
        let (choice, _) = choose::solve_with(&v, table.parents, table.variants)?;
        let reply = answer(&v, &choice)?;
        Some((choice, reply))
    }

    #[test]
    fn assistance_distinguishes_the_goal_from_the_request() {
        let prior = [("Je dois faire un exposé.", ""), ("J’ai le trac.", "")];
        let (i, _) = select("Une astuce pour me calmer ?", &prior).unwrap();
        assert_eq!(i.kind, "act_pause");
        assert!(i.support.contains(&0) && i.support.contains(&1));
        let (j, _) = select("Comment commencer ?", &prior).unwrap();
        assert_eq!(j.kind, "act_practice");
        assert!(select("Comment commencer ?", &[("On annule.", ""), prior[0]]).is_none());
    }

    #[test]
    fn an_alternative_inherits_privacy_but_not_the_selected_move() {
        let good = ("J’ai obtenu mon diplôme !", "exp_success");
        let (first, _) = select("Comment fêter ça en solo ?", &[good]).unwrap();
        assert_eq!(first.kind, "act_keepsake");
        let prior = [("Comment fêter ça ?", "act_share"), good];
        let (next, _) = select("Une autre idée ?", &prior).unwrap();
        assert_eq!(next.kind, "act_keepsake");
        assert!(next.support.contains(&0) && next.support.contains(&1));
    }

    #[test]
    fn attributed_benefits_cannot_supply_a_draft() {
        let request = "Une phrase pour la remercier ?";
        let (i, s) = select(request, &[("Elle m’a appris à lire.", "")]).unwrap();
        assert_eq!(i.mode, Mode::Propose);
        assert!(s.contains("appris à lire"));
        assert!(select(request, &[("On dit qu’elle m’a appris à lire.", "")]).is_none());
        assert!(
            select(
                request,
                &[
                    ("Elle m’a appris à lire.", ""),
                    ("Elle m’a donné confiance.", "")
                ]
            )
            .is_none()
        );
    }
}
