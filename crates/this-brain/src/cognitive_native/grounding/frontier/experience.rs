//! Personal narratives. A speaker may be offering the floor, describing an
//! event, evaluating it, or asking for a response to an earlier account.
//! A mention retained for a follow-up is never a proposition about the world.
use super::*;

fn boundary(t: &Turn) -> bool {
    blocked(t)
        || t.text.contains(['«', '»', '“', '”', '"', '\n'])
        || t.has(&[
            "j imagine",
            "elle dit",
            "il dit",
            "on m a dit",
            "en theorie",
            "a dit",
            "j aurais",
            "j aimerais que",
            "je voudrais que",
            "je veux que",
            "je pense que",
            "je corrige",
            "non",
            "je voulais dire",
            "je parlais de",
            "je faisais reference",
            "je pensais a",
            "je me suis trompe",
            "je me suis trompee",
            "correction",
            "rectification",
            "rectifie",
            "a la place",
            "finalement",
            "au lieu",
            "plutot que",
            "ne change",
            "annule",
            "rendez vous",
            "rdv",
            "reunion",
            "budget",
            "euros",
            "priorite",
            "objectif",
            "projet",
            "changement",
            "en fait",
            "ce sera",
            "rappelle moi",
            "dis moi",
            "aide moi",
            "envoie",
            "ecris moi",
            "appelle moi",
        ])
}

fn quiet(t: &Turn) -> bool {
    t.has(&[
        "sans question",
        "sans questions",
        "pas de questions",
        "pas de question",
        "ne me pose",
        "ne pose pas",
        "ne me demande",
        "sans me poser",
        "ecoute moi",
        "pas de conseils",
        "juste besoin de parler",
        "pas envie d en parler",
    ])
}

pub(super) fn listening(v: &View<'_>) -> bool {
    quiet(&v.now)
        || v.prior
            .iter()
            .take(6)
            .take_while(|t| !t.has(&["pose moi", "demande moi", "tu peux poser"]))
            .any(quiet)
}

// Keep the original noun phrase as the witness. Pronouns are projected
// only at realization time. Do not copy a relative clause into a question.
pub(super) fn topic(t: &Turn) -> Option<&str> {
    let noun = re(concat!(
        r"(?i)\b(?:ma|mon|mes|un|une|nos|notre)\s+",
        r"(?:(?:meilleure?s?|petite?s?|grande?s?|nouve(?:l|au|lle|aux)|premi[èe]re?s?|premiers?|vieux|vieille|ancien(?:ne)?)\s+)?",
        r"([\p{L}-]{3,})(?:\s+(?:de|du|des)\s+[\p{L}-]{3,})?\b"
    ));
    let witness = noun.captures_iter(&t.text).find_map(|c| {
        if matches!(
            normal(&c[1]).as_str(),
            "peu"
                | "moment"
                | "fois"
                | "autre"
                | "jour"
                | "soir"
                | "coup"
                | "truc"
                | "genre"
                | "tel"
                | "telle"
                | "qui"
                | "que"
                | "seul"
                | "seule"
                | "mot"
                | "certain"
                | "premier"
                | "premiere"
                | "semaine"
                | "minute"
                | "temps"
                | "bonne"
                | "mauvaise"
                | "envie"
                | "nouvelle"
        ) {
            return None;
        }
        let m = c.get(0)?;
        let text = m.as_str();
        if text.len() > 65 || text.contains(" de la ") {
            return None;
        }
        Some(text)
    });
    witness
}

pub(super) fn projected(raw: &str, formal: bool) -> String {
    let Some((head, tail)) = raw.split_once(' ') else {
        return raw.into();
    };
    let det = match (normal(head).as_str(), formal) {
        ("mon" | "ma", true) => "votre",
        ("mes", true) => "vos",
        ("mon", _) => "ton",
        ("ma", _) => "ta",
        ("mes", _) => "tes",
        ("un", _) => "un",
        ("une", _) => "une",
        ("notre", _) => "votre",
        ("nos", _) => "vos",
        _ => return raw.into(),
    };
    format!("{det} {tail}")
}

fn addressed(v: &View<'_>, out: &mut Vec<Idea>) {
    let t = &v.now;
    if t.has(&[
        "pas",
        "plus",
        "jamais",
        "personne",
        "hier",
        "souviens",
        "rappelles",
    ]) {
        return;
    }
    if t.n == "toi" && !t.question && v.prior.is_empty() && t.text.ends_with('!') {
        out.push(Idea::new("exp_greet", Mode::Ask, None, 5));
        return;
    }
    if t.question
        && t.has(&[
            "tu t y connais",
            "vous vous y connaissez",
            "tu connais un peu",
            "tu peux m aider en",
            "tu peux me conseiller en",
        ])
    {
        let subject = re(r"(?i)\b(?:en|sur|pour)\s+([\p{L}’' -]{3,53})$");
        if let Some(c) = subject.captures(tidy(&t.text)) {
            out.push(Idea::new("exp_subject", Mode::Ask, None, 7).slot("subject", &c[1]));
        }
    }
    let floor = t.has(&[
        "je peux",
        "j ai envie",
        "j ai besoin",
        "je voudrais",
        "tu veux",
        "je vais",
        "faut que je",
        "on peut",
    ]);
    let narration=re(r"\b(?:(?:te|vous) (?:raconter|confier|parler de)|que je (?:te |vous )?raconte|vider mon sac|me confier)\b").is_match(&t.n);
    let available=re(r"^(?:(?:dis|allo|iris|excuse moi|bonjour|salut|hey|pardon|juste) )*(?:(?:tu es|t es) (?:la|dispo)|tu as|t as|vous avez|tu aurais|je peux t emprunter|je peux te prendre) (?:encore |juste )?(?:une?|deux|quelques|[0-9]+) (?:secondes?|minutes?|instants?|moment)(?: pour moi)?$").is_match(&t.n);
    if (floor && narration) || available {
        out.push(
            Idea::new("exp_invitation", Mode::Tell, None, 6)
                .slot("floor", if narration { "story" } else { "contact" })
                .signal("speaker_request", i64::from(floor)),
        );
    }
    // There is no witness for a lived experience of the local persona.
    // Prior exchanges and actions, on the other hand, may have witnesses.
    if t.question
        && t.has(&["deja", "aussi", "toi", "vous"])
        && t.has(&[
            "ca t est arrive",
            "t est deja arrive",
            "vous est deja arrive",
            "t arrive",
            "tu as deja vecu",
            "tu as deja ressenti",
            "tu connais cette sensation",
            "tu as deja eu peur",
            "ca t arrive",
            "tu as deja connu",
        ])
        && !t.has(&[
            "dit",
            "message",
            "question",
            "fait le calcul",
            "demande",
            "ecrit",
            "appele",
            "envoye",
        ])
    {
        out.push(Idea::new("exp_persona", Mode::Abstain, None, 8).slot("actor", "local_persona"));
    }
}

fn previous(v: &View<'_>) -> Option<usize> {
    // A reply may be separated from an account by a courtesy turn.
    // Never use proximity alone to attach an old event to a new narrative.
    v.prior
        .iter()
        .take(4)
        .enumerate()
        .find(|(_, p)| {
            !matches!(
                p.n.as_str(),
                "merci" | "merci beaucoup" | "de rien" | "a tout de suite" | "ok" | "d accord"
            )
        })
        .filter(|(_, p)| {
            // A replayed v5 celebration already resolved the speaker's
            // stance. Never promote an unselected candidate, a past
            // mention, or a successful action of a third party.
            !boundary(p)
                && (p.operation.starts_with("exp_")
                    || (p.act == "grounding_v5_listen"
                        && p.operation == "social_celebrate"
                        && links::episode(p)
                        && !p.has(&["pas", "perdu", "jamais", "rien", "echec", "rate"])))
        })
        .map(|(n, _)| n)
}

fn continued(v: &View<'_>, out: &mut Vec<Idea>) {
    let t = &v.now;
    let Some(k) = previous(v) else { return };
    let prior = &v.prior[k];
    let achievement = matches!(prior.operation.as_str(), "exp_success" | "social_celebrate");
    if t.question {
        if prior.operation == "exp_wait"
            && t.has(&[
                "ton avis",
                "tu crois",
                "tu penses",
                "ca veut dire",
                "tu trouves",
                "c est mauvais signe",
            ])
        {
            out.push(
                Idea::new("exp_uncertain", Mode::Abstain, Some(k), 8).slot("missing", "answer"),
            );
        }
        if achievement
            && t.has(&[
                "fete", "feter", "celebre", "celebrer", "fiere", "fier", "rejouir", "savoure",
                "profite",
            ])
            && !t.has(&["qui", "quand", "pourquoi", "comment"])
        {
            let mut reaction = Idea::new("exp_encourage", Mode::Tell, Some(k), 8).slot(
                "occasion",
                if t.has(&["fier", "fiere"]) {
                    "pride"
                } else {
                    "celebrate"
                },
            );
            if let Some(action) = achieved(prior, v.formal) {
                reaction = reaction
                    .slot("action", action)
                    .signal("achievement_object", 1);
            }
            out.push(reaction);
        }
        if prior.operation == "exp_lost"
            && t.has(&[
                "chercher",
                "regarde",
                "fouille",
                "commence",
                "regarder",
                "chercherais",
                "cherche",
                "retrouver",
            ])
        {
            let mut idea = Idea::new("exp_search", Mode::Propose, Some(k), 7);
            // Give advice conditional on the last sighting, never certify
            // that a missing object is still there.
            if let Some(m) = re(r"(?i)\b(?:dans|sur|sous|devant|derrière|près de|chez)\s+[\p{L}’' -]{2,45}(?:$|[.!?,])")
                .find(&prior.text) {
                idea=idea.slot("place",m.as_str().trim_end_matches(['.', '!', '?', ',']));
            }
            out.push(idea);
        }
    }
    if !links::episode(t) {
        return;
    }
    if prior.operation == "exp_wait"
        && t.has(&[
            "promis",
            "toujours rien",
            "rien recu",
            "depuis",
            "deja",
            "attends encore",
            "aucune reponse",
            "pas de retour",
        ])
    {
        out.push(Idea::new("exp_delay", Mode::Tell, Some(k), 8).slot("state", "unanswered"));
    }
    if achievement
        && t.has(&[
            "essais",
            "efforts",
            "temps",
            "mois",
            "annees",
            "semaines",
            "tentatives",
            "persevere",
            "abandonner",
            "lache",
        ])
    {
        out.push(Idea::new("exp_effort", Mode::Tell, Some(k), 8));
    }
}

// Retain the existing social graph when it can bind the full turn against
// the actual journal. In particular its questions, competing antecedents
// and style commitments must survive an otherwise plausible story reading.
pub(super) fn expand(v: &View<'_>, records: &[Record], out: &mut Vec<Idea>) {
    let mut candidates = Vec::new();
    propose(v, &mut candidates);
    if !candidates.is_empty() && social_exchange::situated(&v.now.text, records).is_none() {
        out.extend(candidates);
    }
}

// Evidence for a reaction is not evidence that the speaker feels a
// particular way. Keep outcome, personal evaluation and subject separate.
fn propose(v: &View<'_>, out: &mut Vec<Idea>) {
    let t = &v.now;
    if boundary(t) || discourse::mood(&t.text).is_some() || discourse::state_question(&t.n) {
        return;
    }
    addressed(v, out);
    continued(v, out);
    if !links::episode(t)
        || t.has(&[
            "j habite",
            "je m appelle",
            "je prefere",
            "je veux",
            "je prepare",
            "je cherche",
            "j aimerais",
            "je voudrais",
            "je vous demande",
            "mon prenom",
            "je dois",
            "je suis ne",
            "je suis nee",
            "appelle toi",
            "je te demande",
            "je vous dis",
            "j ai demande",
            "je change",
            "tu peux",
            "tu dois",
            "je vais bien",
            "je vais mal",
            "reponds",
            "a bientot",
            "a plus tard",
            "envoie",
            "a demain",
            "je dois filer",
        ])
    {
        return;
    }
    let personal = t.has(&[
        "je", "j", "ma", "mon", "mes", "me", "moi", "on a", "nous", "m a", "ca m",
    ]);
    let delayed = t.has(&[
        "pas de nouvelles",
        "pas eu de nouvelles",
        "pas de reponse",
        "aucune nouvelle",
        "aucun retour",
        "aucune reponse",
        "pas de retour",
        "toujours rien",
        "attends toujours",
        "toujours pas recu",
    ]);
    if delayed
        && (personal || t.has(&["toujours", "pfff", "depuis"]))
        && !t.has(&["tu", "vous", "il", "elle", "ils", "elles", "plus besoin"])
    {
        out.push(Idea::new("exp_wait", Mode::Ask, None, 7).slot("state", "unanswered"));
    }
    if !personal
        || t.text.contains('?')
        || t.has(&[
            "aujourd hui tu",
            "selon",
            "ils disent",
            "on dit",
            "j ai dit",
            "je dis",
            "je cite",
            "tu as",
            "vous avez",
            "c est un exemple",
            "au cas ou",
            "en realite",
            "on m a demande",
        ])
    {
        return;
    }
    let linked = previous(v);
    let familiar = linked.is_some_and(|k| v.prior[k].operation == "exp_invitation");
    let emphatic = t.text.ends_with('!')
        || t.has(&[
            "enfin",
            "premiere fois",
            "pour la premiere fois",
            "devine",
            "bonne nouvelle",
            "mauvaise nouvelle",
            "victoire",
            "ca y est",
            "tiens",
            "eh ben",
            "incroyable",
            "dingue",
        ]);
    let past=re(r"\b(?:je (?:viens d[e]?|me suis|suis allee?|reviens de|rentre de)|j (?:ai|avais|etais)|on (?:a|est alles?)|m a)\b").is_match(&t.n);
    // Imperfect tense is shared with polite requests and repairs. Only
    // use it as evidence in a narrative frame or after a story opening.
    let in_story = linked.is_some_and(|k| {
        matches!(
            v.prior[k].operation.as_str(),
            "exp_scene" | "exp_invitation" | "exp_story"
        )
    }) || t.has(&[
        "quand",
        "souvent",
        "hier",
        "a ce moment",
        "ce matin",
        "ce soir la",
        "chaque fois",
        "tous les",
        "d habitude",
        "la derniere fois",
    ]);
    let scene = t.has(&[
        "quand j etais",
        "a l epoque",
        "quand on etait",
        "je me souviens",
        "je me rappelle",
        "quand nous etions",
        "dans mon enfance",
        "autrefois",
        "je repense",
        "je repensais",
    ]) || in_story && re(
        r"\b(?:(?:j|je|on) (?:(?:ne|me|le|la|les|l|en|y|nous|m|s|se) ){0,2}[a-z]{3,}(?:ais|ait)|nous (?:nous )?[a-z]{3,}ions)\b",
    )
    .is_match(&t.n);
    let negative = t.has(&[
        "pas", "jamais", "rien", "aucun", "aucune", "sans", "ni", "plus de", "ne", "n ai",
        "presque", "failli", "cesser", "a peine",
    ]);
    let mut social = Vec::new();
    if past || emphatic || t.has(&["je me sens", "je suis", "ca me"]) {
        dialogue::expand(v, &mut social);
    }
    // Preserve the phase and affect evidence of the existing social lens.
    // These are candidates, not an instruction to select the social plan.
    let outcome = |state| {
        social
            .iter()
            .any(|i| i.kind == "social_outcome" && i.get("outcome") == Some(state))
    };
    let failure = outcome("setback") || t.has(&["j ai casse", "j ai fait une betise"]);
    let success = outcome("success")
        || re(r"\b(?:je viens de (?:reussir|gagner|decrocher)|fiere? de|bonne nouvelle)\b")
            .is_match(&t.n);
    let loss = re(r"\b(?:j ai (?:encore )?(?:perdu|paume|egare)|je ne (?:re)?trouve plus|impossible de retrouver)\b").is_match(&t.n);
    let grief = t.has(&[
        "deces",
        "decede",
        "decedee",
        "enterrement",
        "funerailles",
        "deuil",
    ]);
    let regret = t.has(&[
        "je m en veux",
        "j ai honte",
        "ca me travaille",
        "je regrette",
        "je culpabilise",
    ]);
    let joy = re(
        r"\b(?:m a fait (?:plaisir|rire|sourire)|j ai (?:adore|rigole)|(?:j ai|on a) bien ri)\b",
    )
    .is_match(&t.n);
    let found = re(r"\b(?:j ai (?:enfin )?(?:retrouve|remis la main)|je viens de retrouver)\b")
        .is_match(&t.n);
    let named = topic(t);
    // Loss of an object and bereavement are not interchangeable. Without
    // evidence of physical search, keep the loss untyped.
    let tangible = t.has(&[
        "derniere fois",
        "fouille",
        "cherche partout",
        "introuvable",
        "retrouver",
        "egare",
        "paume",
    ]);
    if named.is_some() && loss && tangible && !grief {
        out.push(Idea::new("exp_lost", Mode::Ask, None, 8).slot("state", "missing"));
    }
    if grief && !negative {
        out.push(Idea::new("exp_sympathy", Mode::Tell, None, 9));
    }
    if regret
        && !t.has(&[
            "aucun regret",
            "ne regrette pas",
            "pas honte",
            "m en veux pas",
            "je culpabilise pas",
        ])
    {
        out.push(Idea::new("exp_regret", Mode::Ask, None, 8));
    }
    if failure && !grief && (!negative || t.has(&["pas reussi", "n a pas marche"])) {
        out.push(Idea::new("exp_setback", Mode::Ask, None, 7));
    }
    if success
        && !found
        && !negative
        && !failure
        && !grief
        && !regret
        && !t.has(&[
            "perdu",
            "rater",
            "echouer",
            "casser",
            "mauvaise nouvelle",
            "malheureusement",
            "probleme",
        ])
    {
        let mut idea = Idea::new("exp_success", Mode::Ask, None, 7)
            .signal("emphasis", i64::from(emphatic))
            .slot("outcome", "achieved");
        if let Some(action) = achieved(t, v.formal) {
            idea = idea.slot("action", action).signal("achievement_object", 1);
        }
        if let Some(parent) = social
            .iter()
            .find(|i| i.kind == "social_outcome" && i.get("outcome") == Some("success"))
        {
            for &k in &parent.support {
                idea = idea.via(k)
            }
        }
        out.push(idea);
    }
    if joy && !negative && !grief && !failure {
        out.push(Idea::new("exp_joy", Mode::Ask, None, 7));
    }
    if found && !negative && !grief {
        out.push(Idea::new("exp_rediscovery", Mode::Ask, None, 7));
    }
    if scene
        && !t.has(&[
            "j etais ne",
            "j etais nee",
            "j habitais",
            "j avais dit",
            "j avais demande",
            "je me souviens plus",
            "je me rappelle plus",
            "en retard",
        ])
    {
        let previous_scene = linked.filter(|&k| v.prior[k].operation == "exp_scene" || familiar);
        out.push(Idea::new("exp_scene", Mode::Ask, previous_scene, 5).signal(
            "narrative_continuation",
            i64::from(previous_scene.is_some()),
        ));
    }
    let setting = t.has(&[
        "je viens de",
        "je viens d",
        "hier",
        "ce matin",
        "ce soir",
        "tout seul",
        "toute seule",
        "un truc",
        "pour la premiere fois",
        "ce week end",
        "au boulot",
        "la derniere fois",
    ]);
    let narrated = past
        && !negative
        && (familiar || emphatic || setting)
        && re(concat!(
            r"\b(?:ai|avais|a|suis|est|m a|viens de|viens d) (?:[a-z]+ ){0,2}",
            r"(?:[a-z]{3,}(?:e|u|i|er|ee|es|ees|ir)|fait|pris|mis|vu|lu)\b"
        ))
        .is_match(&t.n);
    if narrated
        && !t.has(&[
            "j ai pose",
            "j ai range",
            "j ai laisse",
            "j ai mis",
            "j ai achete",
            "j ai commande",
            "j ai reserve",
            "je l ai mis",
            "j ai ajoute",
            "j ai retire",
            "j ai donne",
            "j ai recu",
            "j ai adopte",
            "demain",
            "euros",
            "kg",
            "il reste",
            "j ai besoin de",
        ])
    {
        let mut idea = Idea::new("exp_story", Mode::Ask, None, 4);
        if let Some(k) = linked.filter(|_| familiar) {
            idea = idea.via(k);
        }
        out.push(idea.signal("emphasis", i64::from(emphatic)));
    }
    for i in out
        .iter_mut()
        .filter(|i| i.kind.starts_with("exp_") && i.origin.is_none())
    {
        if let Some(raw) = named {
            *i = i.clone().slot("topic", raw);
        }
        if let Some(k) = linked.filter(|&k| v.prior[k].operation == i.kind) {
            *i = i.clone().via(k);
        }
    }
}

// Only shift closed first-person deictics inside an infinitive. Keep an
// unrenderable span in the trace rather than speaking as the narrator.
fn achieved(t: &Turn, formal: bool) -> Option<String> {
    let c =
        re(r"(?i)\b(?:réussi à|parvenu[e]? à|enfin pu)\s+([^,;:!?.]{3,76})").captures(&t.text)?;
    let raw = c[1].trim();
    let n = normal(raw);
    if !re(r"^(?:(?:me|m|nous|en|y|le|la|les|l) ){0,2}[a-z]{3,}(?:er|ir|re)\b").is_match(&n)
        || re(r"\b(?:je|j|moi|nous|toi|tu|vous|mais|et|car|quand|que|qui|qu|mon|ma|mes|on|te|ta|ton|tes|nos|notre)\b").is_match(&n) {
        return None;
    }
    let raw = if let Some(rest) = raw.strip_prefix("me ") {
        format!("{} {rest}", if formal { "vous" } else { "te" })
    } else if let Some(rest) = raw.strip_prefix("m’").or_else(|| raw.strip_prefix("m'")) {
        format!("{}{rest}", if formal { "vous " } else { "t’" })
    } else {
        raw.to_string()
    };
    Some(raw)
}

pub(super) fn render(v: &View<'_>, i: &Idea) -> Option<String> {
    let polite = v.formal;
    let u = |a: &'static str, b: &'static str| if polite { b } else { a };
    let t = &v.now;
    let focus = i.get("topic").map(|s| projected(s, polite));
    let topic = focus.as_deref();
    let again = previous(v).is_some_and(|k| v.prior[k].operation == i.kind);
    let answered = v.prior.iter().take_while(|p| p.operation == i.kind).count();
    let response = match i.kind {
        "exp_greet" => u("Comment ça va aujourd’hui ?", "Comment allez-vous aujourd’hui ?"),
        "exp_invitation" if i.get("floor")==Some("story") =>
            u("Bien sûr, je t’écoute. Raconte-moi !","Bien sûr, je vous écoute. Racontez-moi !"),
        "exp_invitation" => u("Oui, je suis là. Je t’écoute.","Oui, je suis là. Je vous écoute."),
        "exp_subject" => return Some(format!("On peut en parler ! {} quoi en {} ?",u("Tu voudrais savoir","Vous voudriez savoir"),i.get("subject")?)),
        "exp_persona" => "Je n’ai pas de vécu personnel à raconter. On peut en parler ensemble.",
        "exp_uncertain" => "Le silence ne permet pas de conclure. Il faudrait une réponse explicite pour en être sûr.",
        "exp_encourage" if i.get("occasion")==Some("pride") => "Oui, ça mérite un peu de fierté !",
        "exp_encourage" => match i.get("action") {
            Some(action) => return Some(format!("Oui, avoir réussi à {action}, ça se fête !")),
            None => "Oui, même une petite victoire, ça se fête !",
        },
        "exp_search" => return Some(match i.get("place") {
            Some(place)=>format!("Je commencerais {place}, puis je referais le trajet à partir de là."),
            None=>"Je repartirais du dernier endroit où l’objet a servi, puis je referais le trajet dans l’ordre.".into(),
        }),
        "exp_effort" => "Après tous ces efforts, ça donne encore plus de poids à cette réussite !",
        "exp_delay" => "L’attente est d’autant plus frustrante quand on compte sur une réponse.",
        "exp_wait" if again => "Toujours rien… L’attente commence à faire long.",
        "exp_wait" => "C’est long, cette attente…",
        "exp_lost" if t.has(&["derniere fois","derniere","vu","vues"]) =>
            "Je repartirais de la dernière fois où l’objet était encore là.",
        "exp_lost" => "Ah, mince…",
        "exp_sympathy" => u("Je suis désolée. Je suis là si tu as envie d’en parler.","Je suis désolée. Je suis là si vous avez envie d’en parler."),
        "exp_regret" => "C’est dur de ressasser ce qui s’est passé.",
        "exp_setback" if again => "Ça fait beaucoup à encaisser.",
        "exp_setback" => "Ah mince, je suis désolée.",
        "exp_success" => "Bravo !",
        "exp_joy" if t.has(&["rire","rigole","ri","sourire"]) => "Ça devait être drôle !",
        "exp_joy" => "Quel bon moment !",
        "exp_rediscovery" => "Ah, bonne nouvelle !",
        "exp_scene" | "exp_story" if answered > 1 => {
            if let Some(s)=topic.filter(|s| !listening(v) && !s.starts_with("un ") && !s.starts_with("une ")) {
                return Some(format!("Et {s}, {} ?", u("ça te fait quoi d’y repenser","ça vous fait quoi d’y repenser")));
            }
            u("Je te suis.", "Je vous suis.")
        }
        "exp_scene" if again => "Et ensuite ?",
        "exp_story" if again => "Et après ?",
        "exp_scene" | "exp_story" => u("Je t’écoute.","Je vous écoute."),
        _ => return None,
    };
    let silent = listening(v);
    if silent || i.mode != Mode::Ask || (again && !matches!(i.kind, "exp_scene" | "exp_story")) {
        return Some(
            if silent && response.ends_with('?') {
                u("Je t’écoute.", "Je vous écoute.")
            } else {
                response
            }
            .into(),
        );
    }
    let prompt = match i.kind {
        "exp_lost" => match topic {
            Some(s) if !t.has(&["derniere fois", "vu", "vues"]) => format!(
                "{} vu {s} pour la dernière fois ?",
                u("Où as-tu", "Où avez-vous")
            ),
            _ => return Some(response.into()),
        },
        "exp_wait" => if t.has(&["depuis"]) {
            u(
                "On t’avait donné un délai ?",
                "On vous avait donné un délai ?",
            )
        } else {
            u(
                "Ça fait longtemps que tu attends ?",
                "Ça fait longtemps que vous attendez ?",
            )
        }
        .into(),
        "exp_setback" => "Qu’est-ce qui s’est passé ?".into(),
        "exp_regret" => u(
            "Qu’est-ce que tu aurais aimé faire autrement ?",
            "Qu’auriez-vous aimé faire autrement ?",
        )
        .into(),
        "exp_success" => match i.get("action") {
            Some(action) => format!("Qu’est-ce qui {} aidé à {action} ?", u("t’a", "vous a")),
            None if i.support.is_empty() => u(
                "Comment tu t’y es pris ?",
                "Comment vous y êtes-vous pris ?",
            )
            .into(),
            None => u(
                "Et maintenant, comment tu te sens ?",
                "Et maintenant, comment vous sentez-vous ?",
            )
            .into(),
        },
        "exp_joy" => u(
            "Qu’est-ce qui t’a le plus marqué ?",
            "Qu’est-ce qui vous a le plus marqué ?",
        )
        .into(),
        "exp_rediscovery" => "Comment ça s’est passé ?".into(),
        "exp_story" | "exp_scene" => {
            if again {
                return Some(response.into());
            }
            if let Some(s) = topic.filter(|s| !s.starts_with("un ") && !s.starts_with("une ")) {
                if i.kind == "exp_scene" {
                    return Some(format!(
                        "Et {s}, {} quel souvenir ?",
                        u("tu en gardes", "vous en gardez")
                    ));
                }
                return Some(format!("Et pour {s}, comment ça s’est passé ?"));
            }
            if i.kind == "exp_scene" {
                u(
                    "Qu’est-ce qui te revient de ce moment ?",
                    "Qu’est-ce qui vous revient de ce moment ?",
                )
            } else {
                u(
                    "Tu veux me raconter la suite ?",
                    "Vous voulez me raconter la suite ?",
                )
            }
            .into()
        }
        _ => return Some(response.into()),
    };
    Some(format!("{response} {prompt}"))
}
