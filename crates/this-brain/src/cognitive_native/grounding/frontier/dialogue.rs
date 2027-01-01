//! Social roles are readings of a turn, never evidence of another person's
//! feelings. In particular a request to listen, an invitation to ask and
//! a request for advice are different obligations on the same narrative.
use super::*;
mod account;
mod message;
#[cfg(test)]
mod tests;

fn channel(t: &Turn) -> Option<&'static str> {
    if !t.question
        || sensors::perception_kind(&t.n).is_some()
        || historical(t)
        || t.has(&[
            "ce que j ai ecrit",
            "dans ce texte",
            "mon message",
            "la conversation",
            "notre discussion",
            "dans le texte",
            "tu te souviens",
            "tu te rappelles",
            "en memoire",
            "l historique",
        ])
    {
        return None;
    }
    if t.has(&[
        "tu entends",
        "t entends",
        "entends tu",
        "vous entendez",
        "tu as entendu",
        "t as entendu",
        "tu peux entendre",
    ]) && !t.has(&[
        "tu entends par",
        "tu veux dire",
        "parler de",
        "ce que je dis",
        "le nom",
    ]) {
        return Some("sound");
    }
    let on_paper = t.has(&["tu lis", "tu arrives a lire", "tu peux lire"])
        && t.has(&[
            "sur le panneau",
            "sur la feuille",
            "sur l affiche",
            "sur le mur",
            "sur mon ecran",
            "sur la photo",
            "sur le papier",
            "sur ma main",
        ]);
    if (on_paper
        || t.has(&[
            "tu vois",
            "vois tu",
            "vous voyez",
            "tu peux voir",
            "tu arrives a voir",
            "tu distingues",
            "tu as vu",
            "t as vu",
        ]))
        && !t.has(&[
            "ce que",
            "ce qu",
            "pourquoi",
            "comment",
            "de quoi",
            "ce serait",
            "un probleme",
            "dans mon message",
            "dans ma phrase",
            "ce mot",
            "mes messages",
        ])
    {
        return Some("sight");
    }
    if t.has(&["tu sens", "tu peux sentir", "vous sentez"])
        && t.has(&["odeur", "parfum", "senteur"])
    {
        return Some("smell");
    }
    None
}

/// Questions about an earlier action must not replay that action. The
/// tense distinction matters even without final punctuation in a transcript.
fn historical(t: &Turn) -> bool {
    t.has(&[
        "je t ai dit",
        "je t ai demande",
        "j avais dit",
        "j avais demande",
        "j ai dit",
        "tu avais dit",
        "je disais",
        "j ai laisse tomber",
        "j avais laisse tomber",
        "il a laisse tomber",
        "elle a laisse tomber",
        "rappelle moi",
        "rappelles tu",
        "tu te rappelles",
        "te souviens",
        "souviens tu",
        "avant tu",
        "dans ma phrase",
        "dans ma question",
        "au dernier tour",
        "ce que j ai dit",
        "ce qu on a dit",
        "tout a l heure tu",
    ])
}

fn presence(t: &Turn) -> bool {
    if historical(t) || t.n.split_whitespace().count() > 11 {
        return false;
    }
    // An existential with a location asks about the world, not the
    // conversational connection. Keep the final complement attached.
    if !t.has(&[
        "tu",
        "t",
        "vous",
        "allo",
        "je",
        "quelqu un",
        "on peut se parler",
    ]) {
        return false;
    }
    re(concat!(
        r"^(?:(?:allo|bon|alors|dis|dis moi|excuse moi|pardon|hey|eh|iris|est ce que|est ce qu|et|encore|juste|salut|bonjour|coucou) )*",
        r"(?:(?:il )?y a (?:t il )?quelqu un|quelqu un|allo|",
        r"(?:tu es|t es|es tu|vous etes|etes vous) (?:encore |toujours )?(?:la|dispo|disponible|libre)|",
        r"(?:tu|vous) (?:me lis|me lisez|me recois|m ecoutes|m ecoutez)|",
        r"(?:tu as|t as|vous avez|as tu|avez vous) (?:une minute|un moment)|",
        r"je (?:te derange|vous derange|t embete|tombe mal)|",
        r"je peux (?:te deranger|vous deranger|t embeter|te parler|vous parler|te raconter)|on peut se parler)",
        r"(?: (?:ici|la|la dedans|un peu|deux minutes|par ici|en ce moment|maintenant|pour moi|pour discuter|iris|ou pas|encore|toujours|un truc|quelque chose))*$"
    )).is_match(&t.n)
}

fn invite(t: &Turn) -> bool {
    t.has(&[
        "papoter",
        "bavarder",
        "discuter",
        "causer",
        "parler un peu",
        "faire connaissance",
        "un peu de compagnie",
        "besoin de parler",
    ]) && !t.has(&[
        "pas",
        "plus envie",
        "personne",
        "avec lui",
        "avec elle",
        "dois discuter",
        "avec mon",
        "avec ma",
    ])
}
fn ask_back(t: &Turn) -> bool {
    t.has(&[
        "demande moi",
        "interroge moi",
        "pose moi",
        "lance un sujet",
        "ouvre la conversation",
        "choisis un sujet",
        "a toi de choisir",
    ]) && t.has(&[
        "question",
        "questions",
        "sujet",
        "conversation",
        "comment",
        "ce que",
        "journee",
    ]) && !t.has(&["pas", "plus", "aucune", "sans"])
}
fn wants_support(t: &Turn) -> bool {
    if historical(t)
        || t.has(&[
            "ne m encourage pas",
            "ne me rassure pas",
            "pas d encouragement",
            "pas d encouragements",
            "refuse de",
            "pour la rassurer",
            "pour le rassurer",
            "merci pour",
            "m a dit",
            "m a donne",
        ])
    {
        return false;
    }
    t.has(&[
        "encourage moi",
        "encouragement",
        "encouragements",
        "rassure moi",
        "remonte moi",
        "mot gentil",
        "mot sympa",
        "petit mot doux",
        "un peu de courage",
        "souhaite moi",
        "un peu de soutien",
        "de quoi me rassurer",
        "me rassurer",
        "m encourager",
        "me soutenir",
        "m ecouter",
        "ecoute moi",
        "besoin d etre ecoute",
        "besoin d etre ecoutee",
        "besoin de vider mon sac",
        "pas de conseil",
        "pas de conseils",
        "sans conseil",
        "sans conseils",
    ])
}
fn depart(t: &Turn) -> bool {
    !t.question
        && !historical(t)
        && (t.n.ends_with("a plus")
            || t.has(&[
                "a plus tard",
                "a demain",
                "a bientot",
                "a tout a l heure",
                "a toute a l heure",
                "a la prochaine",
                "je dois filer",
                "je file",
                "je te laisse",
                "je vous laisse",
                "je raccroche",
                "je m en vais",
                "bonne soiree",
                "bonne nuit",
                "au revoir",
                "bye",
                "ciao",
                "bonne journee",
                "j y retourne",
                "a tantot",
            ]))
        && !t.has(&[
            "decale",
            "remets",
            "reporte",
            "prevu",
            "on reporte",
            "pas tout de suite",
            "repousse",
            "souhaite",
            "souhaiter",
            "prevoyons",
            "remettons",
            "laisse le",
            "laisse la",
            "laisse mon",
            "laisse ma",
            "laisse faire",
            "laisse choisir",
            "laisse deviner",
            "laisse decider",
            "laisse terminer",
        ])
}
fn tease(t: &Turn) -> bool {
    t.has(&[
        "devine",
        "devinez",
        "tu sais quoi",
        "tu sais pas quoi",
        "j ai quelque chose a te raconter",
        "j ai un truc a te raconter",
        "j ai un truc a te dire",
        "j ai une nouvelle",
        "j ai des nouvelles",
        "il m est arrive un truc",
    ]) && !t.has(&[
        "nombre",
        "mot",
        "enigme",
        "devinette",
        "couleur",
        "nom",
        "age",
        "ville",
        "main",
        "habite",
        "veux",
        "sais deja",
    ]) && t.n.split_whitespace().count() <= 13
}
fn no_prompt(t: &Turn) -> bool {
    t.has(&[
        "pas de question",
        "pas de questions",
        "sans question",
        "sans questions",
        "sans poser",
        "pas envie d en parler",
        "n en parlons plus",
        "ne me demande pas",
    ])
}
fn grateful(t: &Turn) -> bool {
    t.has(&[
        "merci",
        "je te remercie",
        "je vous remercie",
        "je t en remercie",
    ]) && !t.has(&[
        "non merci",
        "sans merci",
        "pas merci",
        "dire merci",
        "dis merci",
        "remercier",
    ])
}
fn stopping(t: &Turn) -> bool {
    if t.question
        || historical(t)
        || t.has(&[
            "je laisse tomber",
            "il laisse tomber",
            "elle laisse tomber",
            "quand",
            "pourquoi",
            "deja",
            "hier",
            "tu as dit",
            "dit de",
            "il dit",
            "elle dit",
        ])
    {
        return false;
    }
    t.has(&[
        "changeons de sujet",
        "arretons la",
        "parlons d autre chose",
        "laisse tomber",
        "je prefere ne pas en parler",
        "on arrete",
        "n insiste pas",
        "pas envie d en parler",
        "j ai pas envie d en discuter",
    ])
}

/// Only override a weak generic reading when a more specific speech role
/// can be supported. A host-supplied sensor answer always has precedence.
pub(super) fn guard(t: &Turn) -> bool {
    if t.has(&["appelle toi", "appelle moi", "appelez vous", "appelez moi"])
        || discourse::mood(&t.text).is_some()
    {
        return false;
    }
    presence(t)
        || channel(t).is_some()
        || ask_back(t)
        || wants_support(t)
        || depart(t)
        || tease(t)
        || account::somatic_signal(t)
        || message::request(t)
}

fn addressee(v: &View<'_>) -> Option<Idea> {
    let t = &v.now;
    if !t.has(&["bonjour", "bonsoir", "salut", "coucou", "salue", "saluez"])
        || !t.has(&[
            "mon prenom",
            "mon nom",
            "mon surnom",
            "m appeler",
            "m appelant",
        ])
    {
        return None;
    }
    let field = if t.has(&["mon surnom"]) {
        "surnom"
    } else {
        "nom"
    };
    let mut names = v
        .memory
        .obs
        .iter()
        .filter(|(_, p, yes)| *yes && p.subject == "toi" && p.predicate == field);
    let f = names.next()?;
    if names.next().is_some() || !valid_name(&f.1.object) {
        return None;
    }
    proof_for(v.memory, f)?;
    let greeting = if t.has(&["bonsoir"]) {
        "Bonsoir"
    } else if t.has(&["salut"]) {
        "Salut"
    } else {
        "Bonjour"
    };
    Some(
        Idea::new("social_address", Mode::Tell, None, 13)
            .slot("name", &f.1.object)
            .slot("event", &f.0)
            .slot("greeting", greeting)
            .signal("address_by_name", 2),
    )
}
pub(super) fn expand(v: &View<'_>, ideas: &mut Vec<Idea>) {
    let t = &v.now;
    if let Some(channel) = channel(t) {
        ideas.push(
            Idea::new("social_perception", Mode::Abstain, None, 13)
                .slot("channel", channel)
                .signal("no_semantic_observation", 3),
        );
        return;
    }
    // A reply to a perception question supplies a description, never
    // an observation from a sensor. Keep the modality of comparisons.
    if !t.question && !historical(t) {
        if let Some(previous) = v.prior.first().and_then(channel) {
            let analogy = t.has(&[
                "on dirait",
                "ca ressemble",
                "comme si",
                "j ai l impression",
                "ca fait comme",
                "ca me fait penser",
            ]);
            let elaboration = t.has(&[
                "il est",
                "elle est",
                "ils sont",
                "elles sont",
                "je vois",
                "j entends",
                "je sens",
                "il y a",
                "avec",
                "c est un",
                "c est une",
            ]);
            if analogy || elaboration {
                ideas.push(
                    Idea::new("social_description", Mode::Ask, Some(0), 8)
                        .slot("channel", previous)
                        .slot(
                            "evidence",
                            if analogy { "comparison" } else { "description" },
                        )
                        .signal("adjacent_description", 1),
                );
            }
        }
    }
    let prior = v.prior.first();
    if grateful(t)
        && !t.question
        && t.n.split_whitespace().count() <= 6
        && !t.has(&[
            "et",
            "mais",
            "aussi",
            "plutot",
            "avec",
            "sans",
            "pourtant",
            "maintenant",
            "change",
            "remplace",
        ])
    {
        ideas.push(Idea::new("social_thanks", Mode::Tell, None, 6));
    }
    if depart(t) {
        ideas.push(
            Idea::new("social_leave", Mode::Tell, None, 13)
                .slot(
                    "period",
                    if t.has(&["bonne nuit"]) {
                        "night"
                    } else if t.has(&["demain"]) {
                        "tomorrow"
                    } else if t.has(&["bonne soiree"]) {
                        "evening"
                    } else {
                        "later"
                    },
                )
                .signal("conversation_end", 3),
        );
    }
    if let Some(i) = addressee(v) {
        ideas.push(if ask_back(t) {
            i.slot("prompt", "status").signal("joint_request", 3)
        } else {
            i
        });
    }
    if presence(t) {
        ideas.push(Idea::new("social_contact", Mode::Tell, None, 10).slot(
            "motive",
            if t.has(&["derange", "deranger", "embete", "embeter", "tombe mal"]) {
                "intrusion"
            } else {
                "connection"
            },
        ));
    }
    if t.question
        && t.has(&["francais", "anglais", "langue", "langues"])
        && t.has(&[
            "parles",
            "parlez",
            "comprends",
            "comprenez",
            "peut parler",
            "peux parler",
            "peux repondre",
        ])
    {
        ideas.push(Idea::new("social_language", Mode::Tell, None, 10).slot(
            "language",
            if t.has(&["anglais"]) {
                "english"
            } else {
                "french"
            },
        ));
    }
    if t.question
        && t.has(&["tu", "t es", "vous"])
        && t.has(&[
            "de ma famille",
            "ma soeur",
            "mon frere",
            "ma mere",
            "mon pere",
            "ma cousine",
            "mon cousin",
            "une vraie personne",
            "un humain",
            "une personne",
            "un robot",
            "mon amie",
            "mon ami",
        ])
        && t.has(&["tu es", "t es", "etes vous", "vous etes", "es tu"])
    {
        ideas.push(
            Idea::new("social_persona", Mode::Tell, None, 12)
                .slot("identity", discourse::name(v.memory)),
        );
    }
    if invite(t) || ask_back(t) || tease(t) {
        let after_chat = prior.filter(|p| invite(p) || presence(p)).map(|_| 0);
        ideas.push(Idea::new("social_join", Mode::Ask, after_chat, 8).slot("prompt", "chat"));
        if tease(t) {
            ideas.push(Idea::new("social_join", Mode::Ask, None, 12).slot("prompt", "news"));
        }
        if ask_back(t) {
            let topic = if t.has(&["comment je vais", "comment je me sens", "ma journee"]) {
                "status"
            } else if t.has(&[
                "drole",
                "rigolote",
                "amusante",
                "marrante",
                "insolite",
                "originale",
            ]) {
                "playful"
            } else {
                "curiosity"
            };
            ideas.push(Idea::new("social_join", Mode::Ask, after_chat, 12).slot("prompt", topic));
        }
    }
    if wants_support(t) {
        let listen = t.has(&[
            "m ecouter",
            "ecoute moi",
            "vider mon sac",
            "juste parler",
            "ecoute",
            "pas de solution",
            "pas de solutions",
            "besoin d etre ecoute",
            "besoin d etre ecoutee",
        ]);
        let previous = v
            .prior
            .iter()
            .take(4)
            .take_while(|p| !depart(p) && !stopping(p))
            .position(account::expressive);
        let explicit = t.has(&[
            "encourage moi",
            "encouragement",
            "encouragements",
            "rassure moi",
            "mot gentil",
            "mot sympa",
            "petit mot doux",
            "de quoi me rassurer",
            "me rassurer",
            "m encourager",
            "me soutenir",
            "un peu de courage",
            "remonte moi",
            "souhaite moi",
            "un peu de soutien",
        ]);
        let no_advice = t.has(&[
            "pas de conseil",
            "pas de conseils",
            "sans conseil",
            "sans conseils",
            "pas de solution",
            "pas de solutions",
        ]);
        if listen || no_advice {
            ideas.push(
                Idea::new("social_support", Mode::Tell, previous, 11)
                    .slot("style", "listen")
                    .slot("no_advice", no_advice)
                    .signal("explicit_listen", 2 * i64::from(listen)),
            );
        }
        if explicit {
            ideas.push(
                Idea::new("social_support", Mode::Tell, previous, 12)
                    .slot(
                        "style",
                        if t.has(&["chance", "merde"]) {
                            "wish"
                        } else {
                            "encourage"
                        },
                    )
                    .slot("no_advice", no_advice)
                    .signal("explicit_support", 2),
            );
        }
    }
    if !historical(t) && (no_prompt(t) || stopping(t) && t.n.split_whitespace().count() <= 8) {
        ideas.push(
            Idea::new("social_pause", Mode::Tell, None, 11)
                .slot("boundary", if stopping(t) { "stop" } else { "listen" }),
        );
    }
    account::expand(v, ideas);
    message::expand(v, ideas);
}

pub(super) fn render(v: &View<'_>, i: &Idea) -> Option<String> {
    let content = realize(v, i)?;
    if grateful(&v.now)
        && i.mode != Mode::Abstain
        && i.kind != "social_thanks"
        && !content.starts_with("Avec plaisir")
    {
        Some(format!("Avec plaisir. {content}"))
    } else {
        Some(content)
    }
}

fn realize(v: &View<'_>, i: &Idea) -> Option<String> {
    let t = &v.now;
    let formal = v.formal;
    let s = match i.kind {
        "social_perception" => match i.get("channel")? {
            "sound" => {
                "Je ne peux pas identifier les sons autour de toi. À quoi ressemble ce bruit ?"
            }
            "sight" => "Je n’ai pas de vue directe sur ce qui t’entoure. Tu peux me le décrire ?",
            _ => "Je ne peux pas sentir les odeurs. Qu’est-ce que tu sens ?",
        },
        "social_description" => match (i.get("channel")?, i.get("evidence")?) {
            ("sound", "comparison") => "C’est une piste. Est-ce que le bruit se répète ?",
            ("sound", _) => {
                "Difficile d’en reconnaître la source d’ici. Ça dure depuis longtemps ?"
            }
            ("sight", _) => "Merci, je me le représente mieux. Qu’est-ce que tu voudrais savoir ?",
            _ => "Tu arrives à repérer d’où ça vient ?",
        },
        "social_thanks" => "Avec plaisir !",
        "social_leave" => match i.get("period")? {
            "night" => "Bonne nuit !",
            "tomorrow" => "À demain !",
            "evening" => "Bonne soirée !",
            _ => "À bientôt !",
        },
        "social_contact" => match i.get("motive")? {
            "intrusion" if formal => "Vous ne me dérangez pas. Je vous écoute.",
            "intrusion" => "Tu ne me déranges pas. Je t’écoute.",
            _ if formal => "Oui, je suis là. Je vous écoute.",
            _ => "Oui, je suis là. Je t’écoute.",
        },
        "social_language" => {
            if i.get("language")? == "french" {
                "Oui, on peut continuer en français."
            } else {
                "Je peux poursuivre la conversation en français. Mon anglais est limité."
            }
        }
        "social_persona" => {
            return Some(format!(
                "Je suis {}, une assistante virtuelle.{}",
                i.get("identity")?,
                if t.has(&[
                    "famille", "frere", "soeur", "pere", "mere", "cousin", "cousine"
                ]) {
                    " Je n’ai pas de liens de parenté avec toi."
                } else {
                    ""
                }
            ));
        }
        "social_address" => {
            let mut s = format!("{} {} !", i.get("greeting")?, i.get("name")?);
            if i.get("prompt") == Some("status") {
                s.push_str(if formal {
                    " Comment allez-vous ?"
                } else {
                    " Comment vas-tu ?"
                })
            }
            return Some(s);
        }
        "social_join" => match i.get("prompt")? {
            _ if no_prompt(t) => "Avec plaisir. Je te laisse commencer.",
            "news" if formal => "Racontez-moi !",
            "news" => "Oh, qu’est-ce qui s’est passé ?",
            "status" if formal => "Comment allez-vous aujourd’hui ?",
            "status" => "Comment tu te sens aujourd’hui ?",
            "curiosity" if formal => "Qu’est-ce qui vous a fait sourire récemment ?",
            "curiosity" => "Qu’est-ce qui t’a fait sourire récemment ?",
            "playful" => "Si on pouvait ajouter une heure à la journée, on en ferait quoi ?",
            _ if formal => "Avec plaisir. De quoi avez-vous envie de parler ?",
            _ => "Avec plaisir. Qu’est-ce qui te passe par la tête ?",
        },
        "social_support" => match i.get("style")? {
            "wish" => "Bonne chance !",
            "listen" if formal => "Je vous écoute. Prenez votre temps.",
            "listen" => "Je t’écoute. Prends ton temps.",
            _ if formal => "Je suis de tout cœur avec vous. Courage !",
            _ => "Je suis de tout cœur avec toi. Tu peux le faire !",
        },
        "social_pause" => {
            if i.get("boundary")? == "stop" {
                "D’accord, on laisse ça de côté."
            } else if formal {
                "Je vous écoute, sans vous interrompre."
            } else {
                "Je t’écoute, sans t’interrompre."
            }
        }
        _ => {
            return message::render(i)
                .or_else(|| account::render(v, i))
                .or_else(|| address::render(v, i))
                .or_else(|| conversation::render(v, i))
                .or_else(|| perspective::render(v, i));
        }
    };
    Some(s.to_owned())
}

// Additional readings are kept out of the v4 producer. A sealed v4
// episode must be replayable with precisely its original competitors.
mod address;
mod conversation;
mod perspective;

fn social(kind: &'static str, mode: Mode) -> Idea {
    Idea::new(kind, mode, None, 12).signal("personal_turn", 3)
}

fn supported(i: &Idea, n: usize) -> Idea {
    let mut r = i.clone().via(n);
    r.origin = Some(n);
    r
}

pub(super) fn prompt(t: &Turn) -> bool {
    conversation::followup(t)
}

pub(super) fn extend(v: &View<'_>, ideas: &mut Vec<Idea>) {
    if sensors::perception_kind(&v.now.n).is_some() {
        return;
    }
    address::expand(&v.now, &v.prior, ideas);
    conversation::expand(&v.now, &v.prior, ideas);
    perspective::expand(&v.now, &v.prior, ideas);
}

pub(super) fn bind(v: &View<'_>, i: &Idea) -> Vec<Idea> {
    match i.get("variable") {
        Some("personal_name") => address::bind(v, i),
        Some("personal_topic") => conversation::bind(v, i),
        Some("personal_description") => perspective::bind(v, i),
        _ => vec![],
    }
}
