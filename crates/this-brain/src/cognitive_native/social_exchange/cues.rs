//! Lexical evidence for edges in the social span graph. All predicates consume
//! a complete span. No suffix of an unknown utterance is an instruction here.
use super::{Kind, discourse};
use Kind::*;

fn unframe<'a>(w: &'a [&'a str]) -> &'a [&'a str] {
    let w = match w {
        ["aujourd", "hui", rest @ ..]
        | ["en", "ce", "moment", rest @ ..]
        | ["ce", "matin" | "soir", rest @ ..]
        | ["moi" | "franchement" | "maintenant", rest @ ..] => rest,
        _ => w,
    };
    match w {
        [rest @ .., "aujourd", "hui"]
        | [rest @ .., "en", "ce", "moment"]
        | [rest @ .., "ce", "matin" | "soir"]
        | [rest @ .., "maintenant"] => rest,
        _ => w,
    }
}

fn valence(w: &str) -> Option<Kind> {
    Some(match w {
        "bien" | "super" | "heureux" | "heureuse" | "content" | "contente" | "ravi" | "ravie"
        | "excellent" | "excellente" | "mieux" | "joyeux" | "joyeuse" | "genial" | "geniale"
        | "soulage" | "soulagee" | "top" | "positif" | "motive" | "motivee" | "parfait"
        | "cool" | "nickel" | "serein" | "sereine" | "formidable" | "impeccable" => UserPositive,
        "mal" | "triste" | "fatigue" | "fatiguee" | "stresse" | "stressee" | "inquiet"
        | "inquiete" | "terrible" | "difficile" | "epuise" | "epuisee" | "creve" | "crevee"
        | "anxieux" | "anxieuse" | "decourage" | "decouragee" | "decu" | "decue" | "nul"
        | "nulle" | "mauvais" | "mauvaise" | "dur" | "dure" | "seul" | "seule" | "enerve"
        | "enervee" | "deprime" | "deprimee" | "penible" | "complique" | "compliquee"
        | "longue" | "fatigante" | "chargee" | "eprouvante" | "stressante" | "deborde"
        | "debordee" | "tendu" | "tendue" | "perdu" | "perdue" | "contrarie" | "contrariee"
        | "morose" | "angoisse" | "angoissee" | "vexe" | "vexee" => UserNegative,
        "bof" | "moyen" | "moyenne" | "correct" | "correcte" | "tranquille" | "mitige"
        | "mitigee" => UserNeutral,
        _ => return None,
    })
}

pub(super) fn status(words: &[&str], bare: bool) -> Option<Kind> {
    let w = unframe(words);
    if w.starts_with(&["je"]) || w.starts_with(&["ca"]) {
        if let Some((v, _)) = discourse::mood(&w.join(" ")) {
            return Some(if v == "positive" {
                UserPositive
            } else {
                UserNegative
            });
        }
    }
    let tail = match w {
        ["ca", "va"]
        | ["ca", "peut", "aller"]
        | ["je", "fais", "aller"]
        | ["on", "fait", "aller"] => return Some(UserNeutral),
        ["ca", "pourrait", "aller", "mieux"]
        | ["j", "ai", "le", "cafard"]
        | ["j", "ai", "mal", "dormi"]
        | ["je", "n", "ai", "pas", "le", "moral"]
        | ["j", "en", "ai", "marre"] => return Some(UserNegative),
        ["tout", "va", "bien"] | ["j", "ai", "la", "forme"] | ["j", "ai", "bien", "dormi"] => {
            return Some(UserPositive);
        }
        ["j", "ai", "passe" | "eu", "une", day @ ..] if day.contains(&"journee") => {
            let descriptor = match day {
                [m, "journee"]
                | ["journee", m]
                | ["tres", m, "journee"]
                | ["journee", "tres", m]
                | [m] => m,
                _ => return None,
            };
            return if *descriptor == "bonne" {
                Some(UserPositive)
            } else {
                valence(descriptor)
            };
        }
        ["ma", "journee", "a", "ete", rest @ ..]
        | ["ma", "journee", "est", rest @ ..]
        | ["je", "me", "sens", rest @ ..]
        | ["je", "ne", "me", "sens", rest @ ..]
        | ["je", "vais" | "suis", rest @ ..]
        | ["je", "ne", "vais" | "suis", rest @ ..]
        | ["ca", "ne", "va", rest @ ..]
        | ["ca", "va", rest @ ..] => rest,
        _ if bare => w,
        _ => return None,
    };
    if matches!(
        tail,
        ["pas"]
            | ["pas", "trop" | "fort" | "vraiment" | "super" | "terrible"]
            | ["pas", "la", "forme"]
            | ["pas", "du", "tout"]
            | ["pas", "en", "forme"]
    ) {
        return Some(UserNegative);
    }
    if matches!(
        tail,
        ["comme", "ci", "comme", "ca"] | ["comme", "ca"] | ["ca", "va"]
    ) {
        return Some(UserNeutral);
    }
    if matches!(
        tail,
        ["en", "forme"]
            | ["en", "pleine", "forme"]
            | ["de", "bonne", "humeur"]
            | ["plutot", "pas", "mal"]
    ) {
        return Some(UserPositive);
    }
    let negated = tail.first() == Some(&"pas");
    let mut t = if negated { &tail[1..] } else { tail };
    while let [
        "tres" | "plutot" | "assez" | "vraiment" | "super" | "trop" | "toujours" | "encore"
        | "beaucoup" | "tellement" | "aussi",
        _,
        ..,
    ] = t
    {
        t = &t[1..];
    }
    if t.starts_with(&["un", "peu"]) {
        t = &t[2..];
    }
    let [word] = t else { return None };
    if negated {
        return match *word {
            "mal" => Some(UserPositive),
            "terrible" | "fort" => Some(UserNegative),
            _ if valence(word) == Some(UserPositive) => Some(UserNegative),
            _ => None,
        };
    }
    valence(word)
}

pub(super) fn register(w: &[&str]) -> Option<Kind> {
    let w = match w {
        ["est", "ce", "que", rest @ ..]
        | ["je", "prefere", rest @ ..]
        | ["je", "veux", rest @ ..] => rest,
        _ => w,
    };
    let verb = match w {
        [v, "moi"]
        | ["tu", "peux" | "pourrais" | "vas", "me", v]
        | ["vous", "pouvez" | "pourriez", "me", v]
        | ["peux" | "pourrais", "tu", "me", v]
        | ["pouvez" | "pourriez", "vous", "me", v]
        | ["on", "peut" | "pourrait" | "va", "se", v]
        | ["on", "se", v]
        | ["qu", "on", "se", v]
        | ["peut", "on", "se", v]
        | ["que", "tu", "me", v]
        | ["que", "vous", "me", v]
        | ["le", v] => *v,
        ["parle" | "parlez", "moi", "en", "me", v] => *v,
        ["reponds" | "repondez", rest @ ..] | ["des", "reponses", rest @ ..] => {
            return match rest {
                [
                    "brievement" | "court" | "simplement" | "courtes" | "breves" | "concis"
                    | "concisement" | "concises",
                ]
                | ["en", "quelques", "mots"]
                | ["de", "facon" | "maniere", "concise" | "breve" | "simple"] => Some(Brief),
                ["sans", "poser", "de", "questions"]
                | ["sans", "me", "poser", "de", "questions"] => Some(NoQuestions),
                _ => None,
            };
        }
        ["pas", "de", "questions"]
        | ["ne", "me", "pose", "pas" | "plus", "de", "questions"]
        | ["arrete", "de", "me", "poser", "des", "questions"]
        | ["sans", "questions"] => return Some(NoQuestions),
        _ => return None,
    };
    match verb {
        "tutoie" | "tutoies" | "tutoyez" | "tutoyer" | "tutoiement" | "tutoyant" => Some(Informal),
        "vouvoie" | "vouvoies" | "vouvoyez" | "vouvoyer" | "vouvoiement" | "vouvoyant" => {
            Some(Formal)
        }
        _ => None,
    }
}

// Direct persona preference questions may contain a bounded nominal object.
// Do not treat coordinated commands or embedded clauses as part of the noun.
fn nominal(w: &[&str]) -> bool {
    matches!(
        w,
        [
            "le" | "la" | "les" | "du" | "des" | "l" | "un" | "une",
            _,
            ..
        ]
    ) && w.len() <= 6
        && !w.iter().any(|t| {
            matches!(
                *t,
                "tu" | "et"
                    | "que"
                    | "qui"
                    | "si"
                    | "puis"
                    | "je"
                    | "moi"
                    | "mais"
                    | "pour"
                    | "ou"
                    | "non"
                    | "pas"
                    | "envoie"
                    | "efface"
                    | "supprime"
                    | "recherche"
                    | "appelle"
                    | "ouvre"
                    | "autorise"
                    | "merci"
            )
        })
}

fn person(w: &[&str]) -> Option<(Kind, bool)> {
    let w = match unframe(w) {
        ["et", "toi" | "vous"]
        | ["toi" | "vous"]
        | ["et", "toi" | "vous", "alors" | "sinon" | "donc"] => {
            return Some((PersonaState, true));
        }
        ["et", "toi" | "vous", rest @ ..]
        | ["toi", rest @ ..]
        | ["est", "ce", "que", rest @ ..] => rest,
        rest => rest,
    };
    let w = match w {
        [rest @ .., "pour", "parler" | "discuter"] | [rest @ .., "pour", "m", "ecouter"] => rest,
        _ => w,
    };
    let k = match w {
        [
            "tu",
            "aimes" | "adores" | "preferes" | "detestes",
            tail @ ..,
        ]
        | [
            "aimes" | "adores" | "preferes" | "detestes",
            "tu",
            tail @ ..,
        ]
        | [
            "vous",
            "aimez" | "adorez" | "preferez" | "detestez",
            tail @ ..,
        ]
        | [
            "aimez" | "adorez" | "preferez" | "detestez",
            "vous",
            tail @ ..,
        ] if nominal(tail) => Taste,
        ["qu", "est", "ce", "que", "tu", "aimes" | "preferes"]
        | ["tu", "aimes" | "preferes", "quoi"]
        | ["tes", "gouts"]
        | ["et", "tes", "gouts"]
        | [
            "quel" | "quelle",
            "est",
            "ton" | "ta",
            _,
            "prefere" | "preferee",
        ] => Taste,
        ["comment", "tu", "t", "appelles"]
        | ["comment", "t", "appelles", "tu"]
        | ["comment", "vous", "appelez", "vous"]
        | ["ton", "prenom"]
        | ["ton", "nom"]
        | ["c", "est", "quoi", "ton", "prenom" | "nom"] => PersonaName,
        ["ou", "habites", "tu"]
        | ["tu", "habites" | "vis", "ou"]
        | ["ou", "vis", "tu"]
        | ["ou", "est", "ce", "que", "tu", "habites" | "vis"] => Residence,
        ["tu", "es", a]
        | ["t", "es", a]
        | ["es", "tu", a]
        | ["vous", "etes", a]
        | ["etes", "vous", a] => match *a {
            "la" | "disponible" | "dispo" | "libre" | "prete" | "present" | "presente" => Available,
            _ if valence(a).is_some() => Experience,
            _ => return None,
        },
        ["tu", "as", "un", "moment"] | ["tu", "as", "du", "temps"] | ["tu", "m", "ecoutes"] => {
            Available
        }
        ["tu", "as", "passe", "une", a, "journee"] | ["tu", "as", "passe", "une", "journee", a]
            if *a == "bonne" || valence(a).is_some() =>
        {
            Experience
        }
        ["et", "ta", "journee"]
        | ["comment", "s", "est", "passee", "ta", "journee"]
        | ["comment", "se", "passe", "ta", "journee"]
        | ["comment", "etait", "ta", "journee"]
        | ["ta", "journee"]
        | ["tu", "as", "fait", "quoi"]
        | ["qu", "as", "tu", "fait"]
        | ["tu", "te", "sens", "comment"]
        | ["tu", "ressens", "des", "emotions"] => Experience,
        ["ca", "va"]
        | ["ca", "va", "bien"]
        | ["tu", "vas", "comment"]
        | ["vous", "allez", "bien"]
        | ["tu", "vas", "bien", "toi"]
        | ["comment", "vas", "tu", "toi"]
        | ["comment", "tu", "vas", "toi"] => PersonaState,
        _ if discourse::state_question(&w.join(" "))
            && w.iter().all(|x| {
                matches!(
                    *x,
                    "comment"
                        | "vas"
                        | "va"
                        | "tu"
                        | "toi"
                        | "te"
                        | "sens"
                        | "sentez"
                        | "allez"
                        | "vous"
                        | "ca"
                        | "et"
                        | "roule"
                        | "marche"
                        | "bien"
                        | "alors"
                        | "donc"
                )
            }) =>
        {
            PersonaState
        }
        _ => return None,
    };
    Some((k, false))
}

// A circumstance is meaningful only in the scope of a self-report. Its object
// is a short nominal phrase. A command or another asserted clause cannot fit.
fn circumstance(w: &[&str]) -> bool {
    let tail = match w {
        ["apres" | "au" | "par" | "pour", rest @ ..]
        | ["a", "cause", "de" | "du" | "des", rest @ ..]
        | ["a", "la" | "l", rest @ ..]
        | ["c", "est", rest @ ..] => rest,
        _ => return false,
    };
    let noun = match tail {
        [
            "un" | "une" | "le" | "la" | "les" | "mon" | "ma" | "mes",
            rest @ ..,
        ] => rest,
        rest => rest,
    };
    matches!(
        noun,
        ["boulot"
            | "travail"
            | "bureau"
            | "ecole"
            | "maison"
            | "examens"
            | "examen"
            | "cours"
            | "journee"
            | "journees"
            | "projet"
            | "projets"
            | "voyage"
            | "famille"
            | "sport"
            | "reunion"
            | "entretien"
            | "deplacement"
            | "stage"
            | "demenagement"]
            | ["journee", "de", "travail" | "cours"]
            | ["longue" | "grosse" | "dure", "journee"]
            | [
                "longue" | "grosse" | "dure",
                "journee",
                "de",
                "travail" | "cours"
            ]
            | ["journee", "chargee" | "difficile" | "compliquee"]
    )
}

pub(super) fn clause(w: &[&str], bare: bool, question: bool) -> Vec<(Kind, bool)> {
    let mut out = Vec::new();
    let directed = person(w);
    let ambiguous = matches!(unframe(w), ["ca", "va"] | ["ca", "va", "bien"]);
    if let Some(kind) = status(w, bare).filter(|_| !ambiguous || !question) {
        out.push((kind, false));
    }
    if let Some(p) = directed.filter(|(k, _)| (!ambiguous || question) && (*k != Taste || question))
    {
        out.push(p);
    }
    let tail = match w {
        [rest @ .., "un", "peu"]
        | [rest @ .., "avec", "toi" | "vous"]
        | [rest @ .., "ensemble"] => rest,
        _ => w,
    };
    let kind = match w {
        ["merci"]
        | ["merci", "beaucoup" | "bien"]
        | ["merci", "a", "toi" | "vous"]
        | ["je", "te" | "vous", "remercie"]
        | ["merci", "de", "demander"]
        | ["merci", "pour", "ton" | "votre", "aide"] => Gratitude,
        ["s", "il", "te" | "vous", "plait"]
        | ["stp" | "svp"]
        | ["de", "rien"]
        | ["avec", "plaisir"]
        | [
            "ravi" | "ravie" | "heureux" | "heureuse" | "content" | "contente",
            "de",
            "te" | "vous",
            "rencontrer" | "parler" | "retrouver" | "revoir",
        ]
        | ["enchante" | "enchantee"]
        | ["a", "toi" | "vous", "aussi"] => Courtesy,
        ["au", "revoir"]
        | ["a", "bientot" | "demain" | "plus" | "toute"]
        | ["bonne", "journee" | "soiree" | "nuit" | "continuation"]
        | ["prends", "soin", "de", "toi"]
        | ["a", "plus", "tard"] => Farewell,
        ["oui" | "ouais" | "ok" | "okey" | "dac" | "exactement"] | ["d", "accord"] if bare => {
            Acknowledge
        }
        ["non"]
        | ["pas", "maintenant"]
        | ["plus", "tard"]
        | ["une", "autre", "fois"]
        | ["je", "prefere", "pas"]
        | ["je", "prefere", "ne", "pas", "en", "parler"]
            if bare =>
        {
            Decline
        }
        _ if matches!(
            tail,
            [
                "on",
                "peut" | "pourrait",
                "parler" | "discuter" | "bavarder" | "echanger",
            ] | ["tu", "veux" | "peux", "parler" | "discuter" | "bavarder"]
                | ["parlons" | "discutons" | "bavardons"]
                | [
                    "on",
                    "peut" | "pourrait",
                    "juste",
                    "discuter" | "parler" | "bavarder"
                ]
                | [
                    "je",
                    "veux" | "voudrais",
                    "juste",
                    "discuter" | "parler" | "bavarder"
                ]
                | ["je", "veux" | "voudrais", "te", "parler"]
                | ["tu", "peux", "m", "ecouter"]
                | ["j", "ai", "envie" | "besoin", "de", "parler" | "discuter"]
                | ["j", "ai", "besoin", "d", "en", "parler"]
                | ["je", "veux" | "voudrais", "parler" | "discuter"]
                | ["oui", "je", "veux", "bien"]
                | ["je", "veux", "bien", "en", "parler"]
                | ["oui", "volontiers"]
                | ["oui", "pourquoi", "pas"]
        ) =>
        {
            Invite
        }
        ["bonjour" | "salut" | "bonsoir" | "coucou" | "hello" | "hey" | "rebonjour"] => Greeting,
        ["et" | "mais"] => Connective,
        _ if bare && circumstance(w) => Situation,
        _ => {
            if let Some(k) = register(w) {
                k
            } else {
                return out;
            }
        }
    };
    out.push((kind, false));
    out
}
