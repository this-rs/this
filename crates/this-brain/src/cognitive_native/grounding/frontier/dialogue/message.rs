//! Distinguish proposing words from acting on them. A draft can borrow a
//! first-person clause. It never gives rise to a delivery observation.
use super::*;

/// Resolve agency before interpreting the communicative verb. A form of
/// *appeler* in a relative or reflexive clause does not request a phone call.
fn medium(t: &Turn) -> bool {
    t.has(&[
        "sms",
        "texto",
        "message",
        "mail",
        "courriel",
        "formulation",
        "petite phrase",
        "petit mot",
        "annoncer",
        "leur dire",
        "lui dire",
        "prevenir",
        "previens",
        "dire quoi",
        "dis quoi",
        "mots pour",
        "repondre quoi",
        "lui repondre",
        "leur repondre",
        "je reponds quoi",
        "lui envoyer",
        "leur envoyer",
        "leur envoie",
        "lui envoie",
        "leur dis",
        "lui dis",
        "je leur ecris",
        "je lui ecris",
    ])
}

fn obligation(t: &Turn) -> bool {
    !t.question
        && !historical(t)
        && medium(t)
        && t.has(&[
            "ecrire", "annoncer", "prevenir", "envoyer", "dire", "repondre", "rediger", "appeler",
        ])
        && t.has(&[
            "je dois",
            "il faut que je",
            "faut que je",
            "j ai besoin de",
            "il me faut",
            "je compte",
            "je voudrais",
            "je veux",
            "je vais",
        ])
        && !t.has(&[
            "pas",
            "plus",
            "jamais",
            "sans",
            "crois",
            "semble",
            "parait",
            "pourrait",
            "hier",
            "je t ai dit",
        ])
}

fn composing(t: &Turn) -> bool {
    if !medium(t)
        || historical(t)
        || t.has(&[
            "souviens",
            "rappelle",
            "tu veux dire",
            "vous voulez dire",
            "tu voulais dire",
            "vous vouliez dire",
            "ca veut dire",
            "tu dis quoi",
            "qu est ce que ca signifie",
            "veux tu dire",
            "voulez vous dire",
            "redis moi",
            "mot de passe",
            "mot a mot",
            "mots exacts",
            "dans mon message",
            "mon dernier message",
            "j ai dit",
            "je t ai dit",
            "quel mot",
            "ce mot",
            "pas de message",
            "pas besoin",
            "ne redige pas",
            "ne veux pas",
            "n ecris pas",
            "ne fais pas",
            "pas de brouillon",
            "ce que j ai",
            "qui a ecrit",
        ])
    {
        return false;
    }
    let ask = t.has(&[
        "quelle formulation",
        "qu ecrire",
        "que dire",
        "que dois je dire",
        "que puis je dire",
        "aide moi",
        "m aider",
        "brouillon",
        "exemple",
        "une facon",
        "une idee",
        "une suggestion",
        "un modele",
    ]);
    let instruction=re(r"^(?:(?:alors|donc|bon|merci|maintenant|stp|s il te plait|ok|oui|enfin|et) )*(?:redige|reformule|ecris|suggere|propose|prepare|compose|trouve|fais|donne|formule)(?: |$)").is_match(&t.n);
    let agent = t.has(&["tu", "vous"])
        && !t.has(&[
            "je t ecris",
            "j ecris",
            "je te fais",
            "je vous ecris",
            "je propose",
            "je redige",
        ]);
    let compose = t.has(&[
        "rediger",
        "redige",
        "rediges",
        "redigez",
        "ecrire",
        "ecris",
        "ecrivez",
        "formuler",
        "reformuler",
        "reformules",
        "reformulez",
        "propose",
        "proposes",
        "proposer",
        "suggerer",
        "preparer",
        "prepares",
        "composes",
        "composer",
        "fais",
        "faire",
    ]);
    let interrogative = t.has(&["comment", "quoi"])
        && t.has(&[
            "dire", "dis", "ecrire", "ecris", "repondre", "reponds", "annoncer", "prevenir",
            "envoyer", "envoie", "formuler", "rediger",
        ])
        && !t.has(&[
            "tu m as",
            "je t ai",
            "tu avais",
            "tu lui as",
            "il a",
            "elle a",
        ]);
    ask || instruction || agent && compose || interrogative
}

fn receipt(t: &Turn) -> Option<&'static str> {
    if !t.question
        || historical(t)
        || t.has(&[
            "ma question",
            "tu me lis",
            "recu ce que",
            "ce que je",
            "m as appele",
            "mon nom",
            "mon prenom",
            "comment",
            "pourquoi",
            "qui a",
            "tu lui as donne quel nom",
            "tu l as appele comment",
            "quel surnom",
            "qu as tu",
            "que t ai",
            "que je t ai",
            "as tu recu mon message",
            "tu as recu mon message",
            "je t ai envoye",
            "je t ai dit",
            "souviens",
            "quand",
            "a qui",
            "quel message",
        ])
    {
        return None;
    }
    let completion = t.has(&[
        "tu l as",
        "t as",
        "tu as",
        "avez vous",
        "vous l avez",
        "c est",
        "il est",
        "elle a",
        "il a",
        "ils ont",
        "elles ont",
        "ils l ont",
        "elles l ont",
        "il l a",
        "elle l a",
        "l a t il",
        "l a t elle",
        "as tu",
        "tu lui as",
        "tu leur as",
        "a ete",
        "a t il",
        "a t elle",
        "ont ils",
        "ont elles",
    ]);
    if !completion {
        return None;
    }
    if t.has(&["lu", "lue", "lus", "lues"])
        && !t.has(&[
            "tu as lu",
            "avez vous lu",
            "tu l as lu",
            "as tu lu",
            "vous l avez lu",
        ])
        && (medium(t) || t.has(&["l a", "l ont", "l a t il", "l a t elle"]))
    {
        return Some("read");
    }
    if t.has(&[
        "envoye",
        "envoyee",
        "transmis",
        "expedie",
        "expediee",
        "recu",
        "recue",
        "contacte",
        "contactee",
        "prevenu",
        "prevenue",
    ]) || t.has(&["appele", "appelee"])
        && !t.has(&["s est", "t es", "m a", "l a appele", "l a appelee"])
    {
        return Some("receipt");
    }
    None
}

fn dispatch(t: &Turn) -> Option<&'static str> {
    if !t.has(&[
        "envoie",
        "envoyez",
        "appelle",
        "appelez",
        "transmets",
        "transmettez",
        "previens",
        "prevenez",
        "contacte",
        "contactez",
        "telephone",
        "telephonez",
        "envoyer",
        "transmettre",
        "passer un appel",
        "appeler",
        "contacter",
        "prevenir",
        "expedier",
        "telephoner",
    ]) {
        return None;
    }
    let command = re(r"^(?:(?:et|bon|merci|stp|s il te plait|alors|maintenant|ok|oui) )*(?:envoie|envoyez|appelle|appelez|transmets|transmettez|previens|prevenez|contacte|contactez|telephone|telephonez)(?: |$)").is_match(&t.n);
    let delegated = t.has(&[
        "tu peux",
        "peux tu",
        "pourrais tu",
        "tu pourrais",
        "pouvez vous",
        "vous pouvez",
        "veux tu",
        "fais le",
        "a ma place",
    ]) && t.has(&[
        "envoyer",
        "transmettre",
        "passer un appel",
        "appeler",
        "contacter",
        "prevenir",
        "expedier",
        "telephoner",
    ]);
    if !command && !delegated {
        return None;
    }
    let nominal = re(r"(?i:\bappel(?:le|ez)-(?:le|la|les)) +\p{Lu}").is_match(&t.text)
        && !t.has(&[
            "pour",
            "par telephone",
            "au telephone",
            "maintenant",
            "a ma place",
        ]);
    if historical(t)
        || nominal
        || t.has(&[
            "sans",
            "pas",
            "ne rien",
            "appelle moi",
            "appelle toi",
            "appelez vous",
            "appelez moi",
            "m appeler",
            "me rappeler",
            "m envoyer",
            "s appelle",
            "s appellent",
            "t appeler",
            "t appelle",
            "te nommer",
            "appelons",
            "pour le nom",
            "comment tu",
            "appelle cette",
            "appeler cette",
            "appelle ce",
            "appelle mon projet",
            "appelle ma ville",
            "appelle la ville",
            "appelle le projet",
            "appelle le fichier",
            "appelle cela",
            "appelle cette chose",
            "appeler ce",
            "appelle les choses",
            "appeler les choses",
            "s appeler",
            "comment",
            "quoi",
            "brouillon",
            "a envoyer",
            "pour envoyer",
            "a lui envoyer",
            "a leur envoyer",
            "a transmettre",
            "a dire",
            "rediger",
            "ecrire",
            "ecris",
            "pour prevenir",
            "pour l appeler",
            "mon prenom",
            "mon nom",
            "appelle ca",
            "appeler ca",
            "on appelle",
            "me dire",
            "surnom",
            "nommer",
            "renommer",
            "tu m appelles",
            "tu t appelles",
        ])
    {
        return None;
    }
    if t.has(&[
        "appelle",
        "appelez",
        "appeler",
        "appel",
        "telephoner",
        "telephone",
        "telephonez",
    ]) {
        Some("call")
    } else {
        Some("send")
    }
}

fn sent(t: &Turn) -> bool {
    !t.question
        && t.has(&[
            "c est envoye",
            "message envoye",
            "je l ai envoye",
            "je viens de l envoyer",
            "je lui ai envoye",
            "je leur ai envoye",
        ])
        && !t.has(&[
            "pas",
            "jamais",
            "rien",
            "crois",
            "selon",
            "dis",
            "dit",
            "peut etre",
        ])
}

pub(super) fn request(t: &Turn) -> bool {
    dispatch(t).is_some() || receipt(t).is_some() || composing(t) || obligation(t) || sent(t)
}

// Extract only the utterance that the speaker explicitly asks to relay.
// Quoted, hypothetical and attributed material is outside this lens.
fn body(t: &Turn) -> Option<String> {
    if blocked(t)
        || t.text.len() > 280
        || t.text.contains(['«', '»', '"', '“', '”'])
        || t.has(&[
            "selon",
            "imagine",
            "si",
            "suppose",
            "parait",
            "peut etre",
            "pretend",
            "a dit",
            "on dit",
            "il dit",
            "elle dit",
            "me dit",
            "que tu",
            "que vous",
        ])
    {
        return None;
    }
    let s = tidy(&t.text);
    if t.has(&[
        "prevenir",
        "dire",
        "annoncer",
        "signaler",
        "explique",
        "expliquer",
        "previens",
        "direz",
        "informer",
        "dis lui",
        "dis leur",
        "expliquant",
        "indiquer",
        "indiquant",
        "disant",
    ]) {
        let captures=re(r"(?i)\b(?:que +|qu['’])((?:j['’]|je |on |nous |le |la |les |il |elle |ils |elles |mon |ma |mes |c['’]).+)").captures(s)?;
        return Some(captures.get(1)?.as_str().to_owned());
    }
    if !links::episode(t) {
        return None;
    }
    if account::achievement(t)
        || t.has(&[
            "je vais arriver",
            "je serai",
            "je suis en retard",
            "je vais etre en retard",
            "je ne pourrai pas",
            "je ne peux pas venir",
            "je ne viendrai pas",
            "je risque d arriver",
            "j ai du retard",
            "je suis coince",
            "je suis coincee",
            "j arrive dans",
            "je dois annuler",
            "j ai rate le",
            "je suis bloque",
            "je suis bloquee",
        ])
    {
        let fragment = re(r"(?i)\b(?:j['’]|je |on |nous )[^.?!]+")
            .find(s)?
            .as_str();
        if !fragment.contains([';', ':']) {
            return Some(fragment.to_owned());
        }
    }
    None
}

pub(super) fn expand(v: &View<'_>, ideas: &mut Vec<Idea>) {
    let t = &v.now;
    let previous = v
        .prior
        .iter()
        .take(5)
        .take_while(|p| !depart(p) && !stopping(p))
        .position(|p| sent(p) || obligation(p) || composing(p));
    if let Some(action) = dispatch(t).or_else(|| receipt(t)) {
        ideas.push(
            Idea::new("social_dispatch", Mode::Abstain, previous, 13)
                .slot("event", action)
                .slot(
                    "medium",
                    if previous.is_some() || medium(t) {
                        "message"
                    } else {
                        "unspecified"
                    },
                )
                .signal("external_boundary", 3),
        );
        return;
    }
    if sent(t) {
        ideas.push(
            Idea::new("social_report", Mode::Tell, previous, 12)
                .slot("event", "sent")
                .signal("speaker_only", 1),
        );
        return;
    }
    if obligation(t) {
        let known = body(t).is_some();
        ideas.push(
            Idea::new("social_contact_plan", Mode::Ask, None, 9)
                .slot("content", known)
                .slot("goal", "relay"),
        );
    }
    let revise = previous.is_some()
        && t.has(&[
            "plus court",
            "plus courte",
            "raccourcis",
            "raccourcir",
            "encore plus",
            "plus poli",
            "plus polie",
            "plus formel",
            "plus formelle",
            "plus chaleureux",
            "plus sympa",
            "moins sec",
            "moins formel",
            "plus drole",
            "plus marrant",
            "plus marrante",
            "plus leger",
            "plus simple",
            "retouche",
        ]);
    let accepting = previous == Some(0)
        && v.prior
            .first()
            .is_some_and(|p| p.act == "grounding_v4_ask" && obligation(p) && body(p).is_some())
        && t.n.split_whitespace().count() <= 5
        && t.has(&[
            "oui",
            "vas y",
            "d accord",
            "je veux bien",
            "volontiers",
            "ok",
            "avec plaisir",
        ])
        && !t.has(&["non", "pas", "mais", "sauf", "jamais", "sans", "oublie"]);
    if !revise && !accepting && !composing(t) {
        return;
    }
    let tone = if t.has(&[
        "drole", "rigolote", "rigolo", "marrant", "marrante", "amusant", "amusante", "humour",
        "blague", "decalee",
    ]) {
        "fun"
    } else if t.has(&[
        "plus court",
        "plus courte",
        "bref",
        "court",
        "raccourcis",
        "raccourcir",
        "simple",
    ]) {
        "brief"
    } else if t.has(&[
        "poliment",
        "gentiment",
        "poli",
        "polie",
        "formel",
        "formelle",
        "professionnel",
        "professionnelle",
    ]) {
        "formal"
    } else {
        "plain"
    };
    let apology = t.has(&[
        "excuser", "excuses", "excuse", "desole", "desolee", "pardon", "retard",
    ]);
    let mut draft = Idea::new("social_draft", Mode::Propose, None, 10)
        .slot("tone", tone)
        .slot("apology", apology);
    if accepting {
        draft = draft.via(0).signal("accepted_offer", 2);
    }
    if let Some(k) = previous.filter(|_| revise) {
        draft = draft.via(k).signal("same_request", 1)
    }
    ideas.push(Idea::new("social_draft_open", Mode::Ask, previous, 8).slot("missing", "content"));
    if let Some(content) = body(t) {
        ideas.push(draft.slot("body", content).signal("given_content", 3));
        return;
    }
    if t.has(&["demander", "demande", "question", "interroger"])
        && t.has(&["quoi", "comment", "gentiment", "poliment"])
    {
        let mut ask = draft.clone().slot("question", true).signal("request", 2);
        if let Some(k) = v
            .prior
            .iter()
            .take(4)
            .take_while(|p| !depart(p) && !stopping(p))
            .position(|p| {
                channel(p) == Some("sound")
                    && p.has(&[
                        "bruit",
                        "boucan",
                        "vacarme",
                        "fracas",
                        "grincement",
                        "tapage",
                    ])
            })
        {
            ask.origin = Some(k);
            ask = ask
                .via(k)
                .slot("topic", "sound")
                .signal("shared_perception_topic", 1)
        }
        ideas.push(ask)
    }
    for (k, p) in v.prior.iter().take(5).enumerate() {
        if depart(p)
            || stopping(p)
            || sent(p)
            || p.has(&[
                "laisse tomber",
                "ne lui ecris pas",
                "annule",
                "annuler",
                "finalement non",
                "j ai change d avis",
            ])
        {
            break;
        }
        if let Some(content) = body(p) {
            if k > 0
                && !revise
                && !t.has(&[
                    "lui",
                    "leur",
                    "l annoncer",
                    "le",
                    "la",
                    "un texto",
                    "un message",
                    "un courriel",
                    "un mail",
                    "un sms",
                    "l ecrire",
                ])
                && links::overlap(t, p) == 0
            {
                continue;
            }
            let mut idea = draft.clone().slot("body", content).via(k);
            idea.origin = Some(k);
            ideas.push(
                idea.signal("shared_content", links::overlap(t, p).min(2) as i64)
                    .signal("proximity", i64::from(k == 0)),
            );
            if k >= 2 || accepting {
                break;
            }
        }
    }
}

pub(super) fn render(i: &Idea) -> Option<String> {
    let s = match i.kind {
        "social_contact_plan" => {
            if i.get("content") == Some("true") {
                "Tu veux que je t’aide à trouver les mots ?"
            } else {
                "Tu voudrais dire quoi exactement ?"
            }
        }
        "social_report" => "D’accord. J’espère que tu auras bientôt une réponse.",
        "social_dispatch" => match i.get("event")? {
            "read" if i.get("medium") == Some("unspecified") => {
                "Je n’ai pas de confirmation de lecture."
            }
            "read" => {
                "Je ne peux pas savoir si le message a été lu. Je n’ai pas de confirmation de lecture."
            }
            "receipt" => "Je n’ai aucune confirmation d’envoi ni de réception.",
            "call" => "Je ne peux pas téléphoner. Je peux t’aider à préparer ce que tu veux dire.",
            _ => "Je ne peux pas envoyer de message. Je peux t’aider à le rédiger ici.",
        },
        "social_draft_open" => "Qu’est-ce que tu veux faire passer dans ce message ?",
        "social_draft" => {
            let tone = i.get("tone")?;
            let greeting = match tone {
                "brief" => "",
                "fun" => "Roulement de tambour… ",
                "formal" => "Bonjour. ",
                _ => "Salut ! ",
            };
            let mut message = greeting.to_owned();
            if i.get("question").is_some() {
                message.push_str(if i.get("topic") == Some("sound") {
                    "Est-ce que vous savez d’où vient ce bruit, s’il vous plaît ?"
                } else {
                    "Est-ce que vous pourriez m’en dire un peu plus, s’il vous plaît ?"
                });
            } else {
                let body = i.get("body")?;
                message.push_str(&cap(tidy(body)));
                message.push_str(if tone == "fun" { " !" } else { "." });
                if i.get("apology") == Some("true") || contains_term(&normal(body), "retard") {
                    message.push_str(if tone == "formal" {
                        " Veuillez m’excuser pour ce contretemps."
                    } else {
                        " Toutes mes excuses."
                    })
                }
            }
            return Some(format!("« {message} »"));
        }
        _ => return None,
    };
    Some(s.to_owned())
}
