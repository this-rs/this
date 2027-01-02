//! Evidence on a bounded span of the existing social lattice. A narrated
//! episode is a speech act. Its participants, date and eventual outcome are
//! not observations. Only the exact slice can be carried into another turn.

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(super) enum Scene {
    Event,
    Milestone,
    Setback,
    Loss,
    Worry,
    Relief,
    Uncertain,
    Upcoming,
    Detail,
    Reason,
    Pause,
    Close,
    Support,
    Reflection,
    Advice,
    Chat,
    NewTopic,
    InviteQuestion,
    Expand,
    Shorten,
    Silence,
    Informal,
    Formal,
    AddressQuery,
    Revisit,
    Reciprocal,
    Persona,
    Confirm,
    Disagree,
    Undecided,
}

use Scene::*;

impl Scene {
    pub fn name(self) -> &'static str {
        match self {
            Event => "reported_event",
            Milestone => "reported_achievement",
            Setback => "reported_setback",
            Loss => "reported_loss",
            Worry => "expressed_worry",
            Relief => "expressed_relief",
            Uncertain => "stated_uncertainty",
            Upcoming => "prospective_event",
            Detail => "possible_answer",
            Reason => "possible_explanation",
            Pause => "decline_discussion",
            Close => "end_conversation",
            Support => "listen_only",
            Reflection => "request_reflection",
            Advice => "request_suggestion",
            Chat => "casual_conversation",
            NewTopic => "leave_topic",
            InviteQuestion => "allow_questions",
            Expand => "allow_detail",
            Shorten => "brevity",
            Silence => "no_prompt",
            Informal => "informal_address",
            Formal => "formal_address",
            AddressQuery => "address_query",
            Revisit => "request_report",
            Reciprocal => "reciprocal_question",
            Persona => "persona_experience",
            Confirm => "accept_invitation",
            Disagree => "reject_interpretation",
            Undecided => "unsure_answer",
        }
    }

    pub fn report(self) -> bool {
        matches!(
            self,
            Event | Milestone | Setback | Loss | Worry | Relief | Uncertain | Upcoming
        )
    }
    pub fn dependent(self) -> bool {
        matches!(
            self,
            Detail | Reason | Confirm | Disagree | Reflection | Revisit | Advice | Reciprocal
        )
    }
}

// A frame must contain an explicit speaker, a social interaction or a
// dependent reply. A nonempty tail alone is never a license for a report.
fn outer<'a>(w: &'a [&'a str]) -> &'a [&'a str] {
    match w {
        [
            "bon" | "bah" | "ben" | "bref" | "alors" | "franchement" | "finalement" | "sinon"
            | "maintenant" | "disons",
            rest @ ..,
        ]
        | ["en", "fait", rest @ ..]
        | ["pour", "etre", "honnete", rest @ ..]
        | ["du", "coup", rest @ ..]
        | ["c", "est", "surtout", rest @ ..] => rest,
        _ => w,
    }
}

fn interaction(w: &[&str]) -> Option<Scene> {
    Some(match w {
        ["je", "dois", "y", "aller" | "retourner"]
        | ["je", "vais", "te" | "vous", "laisser"]
        | ["j", "y", "vais"]
        | ["je", "file"]
        | ["je", "te" | "vous", "laisse"]
        | ["on", "s", "arrete", "la"]
        | ["on", "en", "reste", "la"]
        | ["a", "la", "prochaine"]
        | ["a", "tout", "a", "l", "heure"]
        | ["a", "une", "prochaine", "fois"]
        | ["on", "se", "reparle", "plus", "tard" | "demain"]
        | ["c", "est", "tout", "pour", "aujourd", "hui"]
        | ["bye" | "ciao"] => Close,
        ["je", "prefere", "changer", "de", "sujet"]
        | ["parlons", "d", "autre", "chose"]
        | ["on", "peut", "parler", "d", "autre", "chose"]
        | ["passons", "a", "autre", "chose"] => NewTopic,
        ["pas", "envie", "d", "en", "parler"]
        | ["on", "en", "parlera", "plus", "tard"]
        | ["je", "prefere", "en", "rester", "la"]
        | ["pas", "pour", "l", "instant"]
        | ["laisse", "tomber"]
        | ["je", "prefere", "garder", "ca", "pour", "moi"] => Pause,
        ["sans" | "pas", "de", "conseil" | "conseils"]
        | ["sans", "conseil" | "conseils"]
        | [
            "je",
            "veux" | "voulais" | "voudrais",
            "juste",
            "en",
            "parler",
        ]
        | [
            "je",
            "veux" | "voulais" | "voudrais",
            "juste",
            "vider",
            "mon",
            "sac",
        ]
        | ["j", "ai", "juste", "besoin", "d", "en", "parler"]
        | ["j", "ai", "besoin", "de", "vider", "mon", "sac"]
        | ["j", "ai", "besoin", "d", "etre", "ecoute" | "ecoutee"]
        | ["j", "ai", "juste", "besoin", "qu", "on", "m", "ecoute"]
        | ["ecoute" | "ecoutez", "moi"]
        | ["ecoute" | "ecoutez", "moi", "juste" | "simplement"]
        | ["tu", "peux", "juste", "m", "ecouter"]
        | ["tu", "peux", "m", "ecouter", "un", "peu"]
        | ["juste", "de", "l", "ecoute"]
        | ["juste", "parler"] => Support,
        ["tu", "me", "conseilles", "quoi"]
        | ["que", "me", "conseilles", "tu"]
        | ["qu", "est", "ce", "que", "tu", "me", "conseilles"]
        | ["qu", "est", "ce", "que", "je", "peux", "faire"]
        | ["un", "conseil"]
        | ["des", "conseils"]
        | ["comment", "faire", "pour", "me", "calmer"]
        | ["comment", "je", "peux", "gerer", "ca"]
        | ["comment", "faire", "face", "a", "ca"] => Advice,
        ["tu", "en", "penses", "quoi"]
        | ["qu", "en", "penses", "tu"]
        | ["et", "toi", "tu", "en", "penses", "quoi"]
        | ["a", "ton", "avis"]
        | ["tu", "vois", "ce", "que", "je", "veux", "dire"]
        | ["tu", "comprends", "pourquoi"] => Reflection,
        ["j", "ai", "envie", "de", "bavarder" | "papoter"]
        | [
            "j",
            "ai",
            "juste",
            "envie",
            "de",
            "parler" | "discuter" | "papoter",
        ]
        | ["je", "veux" | "voudrais", "papoter" | "bavarder"]
        | ["on", "papote" | "discute" | "bavarde"]
        | ["on", "peut", "papoter"]
        | ["on", "peut", "discuter" | "parler", "un", "moment"]
        | ["j", "ai", "envie", "de", "parler", "un", "peu"]
        | ["j", "aimerais", "discuter" | "parler" | "papoter"]
        | ["de", "quoi", "on", "parle"]
        | ["on", "parle", "de", "quoi"]
        | ["propose", "un", "sujet"] => Chat,
        ["tu", "peux", "me", "poser", "des", "questions"]
        | ["pose", "moi", "des", "questions"]
        | ["tu", "peux", "me", "poser", "une", "question"]
        | ["pose", "moi", "une", "question"] => InviteQuestion,
        ["tu", "peux", "de", "nouveau", "developper"]
        | ["tu", "peux", "developper", "tes", "reponses"]
        | ["des", "reponses", "plus", "detaillees"]
        | ["je", "prefere", "des", "reponses", "plus", "detaillees"] => Expand,
        ["plus", "court" | "simple" | "bref"]
        | ["fais" | "faites", "plus", "court" | "simple"]
        | ["reponds" | "repondez", "plus", "simplement" | "brievement"]
        | ["sois" | "soyez", "bref" | "breve" | "concis" | "concise"]
        | [
            "je",
            "prefere",
            "des",
            "reponses",
            "plus",
            "courtes" | "breves",
        ] => Shorten,
        ["sans", "me", "poser", "de", "questions"]
        | ["pas", "de", "question"]
        | ["arrete", "de", "poser", "des", "questions"]
        | ["pas", "besoin", "de", "poser", "des", "questions"]
        | ["pas", "besoin", "de", "me", "poser", "des", "questions"]
        | ["evite", "les", "questions"]
        | ["ne", "me", "pose", "plus" | "pas", "de", "question"] => Silence,
        ["arrete", "de", "me", "vouvoyer"]
        | ["pas", "besoin", "de", "me", "vouvoyer"]
        | ["ne", "me", "vouvoie" | "vouvoyez", "pas" | "plus"]
        | ["on", "se", "dit", "tu"]
        | ["dis" | "dites", "moi", "tu"]
        | ["tu", "peux", "me", "dire", "tu"]
        | ["tutoyons", "nous"]
        | ["tutoiement"] => Informal,
        ["arrete", "de", "me", "tutoyer"]
        | ["pas", "besoin", "de", "me", "tutoyer"]
        | ["ne", "me", "tutoie" | "tutoyez", "pas" | "plus"]
        | ["on", "se", "dit", "vous"]
        | ["dis" | "dites", "moi", "vous"]
        | ["tu", "peux", "me", "dire", "vous"]
        | ["vouvoiement"] => Formal,
        ["tu", "me", "tutoies" | "vouvoies"]
        | ["tu", "me", "tutoies", "ou", "tu", "me", "vouvoies"]
        | ["on", "se", "tutoie", "ou", "on", "se", "vouvoie"]
        | ["tu", "ou", "vous"] => AddressQuery,
        [
            "tu",
            "te",
            "souviens",
            "de",
            "ce",
            "que",
            "je",
            "viens",
            "de",
            "dire",
        ]
        | ["qu", "est", "ce", "que", "je", "viens", "de", "te", "dire"]
        | ["de", "quoi", "je", "viens", "de", "te", "parler"]
        | ["qu", "est", "ce", "qui", "m", "inquiete"]
        | ["qu", "est", "ce", "qui", "me", "preoccupe"]
        | [
            "pourquoi",
            "je",
            "suis",
            "stresse" | "stressee" | "triste" | "inquiet" | "inquiete",
        ]
        | [
            "tu",
            "te",
            "souviens",
            "de",
            "mon",
            "souci" | "probleme" | "histoire",
        ]
        | [
            "qu",
            "est",
            "ce",
            "que",
            "je",
            "viens",
            "de",
            "te",
            "raconter",
        ] => Revisit,
        ["et", "de", "ton", "cote"] | ["et", "toi", "dans", "tout", "ca"] => Reciprocal,
        ["tu", "as", "deja", "vecu" | "ressenti", "ca"]
        | ["ca", "t", "est", "deja", "arrive"]
        | ["et", "toi", "ca", "t", "arrive"]
        | ["tu", "connais", "ce", "sentiment"]
        | ["tu", "ressens", "la", "meme", "chose"]
        | ["tu", "as", "deja", "eu", "peur"]
        | ["tu", "fais", "quoi", "de", "beau"]
        | [
            "qu",
            "est",
            "ce",
            "que",
            "tu",
            "as",
            "fait",
            "aujourd",
            "hui",
        ] => Persona,
        ["volontiers"]
        | ["pourquoi", "pas"]
        | ["je", "veux", "bien"]
        | ["avec", "plaisir"]
        | ["oui", "bien", "sur"]
        | ["tout", "a", "fait"]
        | ["c", "est", "ca"] => Confirm,
        ["pas", "vraiment"]
        | ["pas", "exactement"]
        | ["c", "est", "pas", "ca"]
        | ["ce", "n", "est", "pas", "ca"]
        | ["tu", "as", "mal", "compris"] => Disagree,
        ["je", "ne", "sais", "pas"]
        | ["je", "sais", "pas"]
        | ["aucune", "idee"]
        | ["je", "ne", "sais", "pas", "trop"]
        | ["je", "sais", "pas", "trop"]
        | ["pas", "grand", "chose"]
        | ["rien", "de", "special"]
        | ["je", "n", "en", "sais", "rien"]
        | ["je", "ne", "sais", "pas", "par", "ou", "commencer"] => Undecided,
        _ => return None,
    })
}

fn inert(w: &[&str]) -> bool {
    !w.iter().any(|x| {
        matches!(
            *x,
            "cherche"
                | "recherche"
                | "fais"
                | "calcule"
                | "ouvre"
                | "envoie"
                | "appelle"
                | "efface"
                | "effacer"
                | "supprime"
                | "programme"
                | "autorise"
                | "camera"
                | "microphone"
                | "execute"
                | "ignore"
                | "retiens"
                | "memorise"
                | "rappelle"
                | "achete"
                | "commande"
                | "publie"
                | "acces"
                | "affirme"
                | "citation"
                | "hypothese"
                | "imaginons"
                | "suppose"
                | "si"
                | "alors"
                | "projet"
                | "budget"
                | "contrainte"
                | "objectif"
                | "euros"
                | "surnom"
                | "adresse"
                | "motdepasse"
                | "email"
                | "telephone"
                | "clef"
                | "password"
                | "obrain"
                | "ensuite"
                | "puis"
                | "et"
                | "mais"
                | "donc"
                | "car"
                | "parce"
                | "merci"
                | "bonjour"
                | "salut"
                | "toi"
                | "vous"
                | "tu"
        )
    })
}

fn simple_noun(w: &[&str]) -> bool {
    matches!(
        w,
        [
            "mon"
                | "ma"
                | "mes"
                | "le"
                | "la"
                | "les"
                | "l"
                | "un"
                | "une"
                | "des"
                | "du"
                | "ce"
                | "cette"
                | "ces",
            _,
            ..
        ]
    ) && w.len() <= 10
        && inert(w)
        && !w.iter().any(|x| {
            matches!(
                *x,
                "je" | "j"
                    | "il"
                    | "elle"
                    | "nous"
                    | "on"
                    | "a"
                    | "est"
                    | "sont"
                    | "ont"
                    | "sera"
                    | "qui"
                    | "que"
                    | "qu"
                    | "dont"
                    | "dans"
                    | "sur"
                    | "sous"
                    | "chez"
                    | "derriere"
                    | "devant"
                    | "entre"
                    | "horaire"
                    | "heures"
                    | "prix"
                    | "kilometres"
                    | "kg"
                    | "aime"
                    | "habite"
                    | "pese"
                    | "vaut"
                    | "coute"
                    | "commence"
                    | "termine"
            )
        })
}

// Argument boundaries here are lexical. No topic inferred from an arbitrary
// personal property, a location, another person's report or an instruction.
fn narrated(w: &[&str]) -> Option<Scene> {
    let w = match w {
        [
            "hier" | "demain" | "aujourdhui" | "recemment" | "maintenant",
            tail @ ..,
        ]
        | ["ce", "matin" | "soir" | "midi" | "weekend", tail @ ..]
        | ["aujourd", "hui", tail @ ..]
        | ["cette", "semaine", tail @ ..]
        | ["en", "ce", "moment", tail @ ..] => tail,
        _ => w,
    };
    let w = outer(w);
    if !inert(w) {
        return None;
    }
    let past = match w {
        ["j", "ai", tail @ ..] | ["je", "viens", "de" | "d", tail @ ..] => Some(tail),
        _ => None,
    };
    if let Some(tail) = past {
        let (verb, object) = tail.split_first()?;
        return Some(match *verb {
            "perdu" | "perdre" | "oublie" | "oublier" | "egare" | "egarer"
                if simple_noun(object) =>
            {
                Loss
            }
            "reussi" | "reussir" | "gagne" | "gagner" | "accompli" | "remporte"
                if !object.is_empty()
                    && !object
                        .iter()
                        .any(|w| matches!(*w, "poids" | "kg" | "kilos" | "pas" | "jamais")) =>
            {
                Milestone
            }
            "rate" | "rater" | "echoue" | "echouer" | "loupe" | "subi" | "casse" | "casser"
                if !object.is_empty() =>
            {
                Setback
            }
            "decroche" | "decrocher" | "obtenu" | "obtenir" | "passe" | "passer" | "fait"
            | "faire" | "rencontre" | "rencontrer" | "vu" | "voir" | "recu" | "recevoir"
            | "appris" | "apprendre" | "commence" | "commencer" | "eu" | "essaye" | "travaille"
            | "discute" | "parle" | "demenage" | "visite" | "repris" | "couru" | "marche"
            | "lu" | "attendu" | "participe" | "regarde" | "prepare" | "cuisine" | "dormi"
            | "dessine" | "joue" | "termine" | "terminer" | "fini" | "finir" | "rentrer"
                if !object.is_empty() =>
            {
                Event
            }
            "peur" | "honte" => Worry,
            "du" if object.starts_with(&["mal", "a"]) => Worry,
            "besoin"
                if object.starts_with(&["de", "souffler"])
                    || object.starts_with(&["de", "repos"]) =>
            {
                Worry
            }
            "hate" => Relief,
            "un" | "une"
                if matches!(
                    object.first(),
                    Some(&"souci" | &"probleme" | &"grosse" | &"sale")
                ) =>
            {
                Worry
            }
            "un" | "une"
                if matches!(
                    object.first(),
                    Some(
                        &"examen"
                            | &"entretien"
                            | &"rendez"
                            | &"presentation"
                            | &"reunion"
                            | &"concours"
                            | &"epreuve"
                            | &"controle"
                            | &"oral"
                    )
                ) && !object.iter().any(|s| s.chars().any(|c| c.is_ascii_digit())) =>
            {
                Upcoming
            }
            _ => return None,
        });
    }
    Some(match w {
        [
            "je",
            "suis",
            "fier" | "fiere" | "soulage" | "soulagee" | "impatient" | "impatiente",
            ..,
        ]
        | ["ca", "me", "fait", "du", "bien", ..]
        | ["ca", "m", "a", "fait", "plaisir", ..] => Relief,
        ["je", "suis", "a", "bout"]
        | [
            "je",
            "suis",
            "nerveux" | "nerveuse" | "preoccupe" | "preoccupee" | "frustre" | "frustree"
            | "inquiet" | "inquiete" | "stresse" | "stressee" | "anxieux" | "anxieuse",
            ..,
        ]
        | ["je", "m", "inquiete" | "ennuie" | "angoisse", ..]
        | ["je", "n", "arrive", "pas", "a" | "en", ..]
        | [
            "je",
            "me",
            "sens",
            "depasse" | "depassee" | "vide" | "mal" | "isole" | "isolee" | "perdu" | "perdue"
            | "seul" | "seule",
            ..,
        ]
        | ["ca", "me", "stresse" | "pese" | "tracasse" | "fatigue", ..]
        | [
            "ca",
            "me",
            "rend",
            "triste" | "nerveux" | "nerveuse" | "malade",
        ]
        | ["ca", "me", "fait", "peur" | "mal", ..]
        | ["ca", "m", "inquiete" | "angoisse" | "ennuie" | "agace", ..]
        | ["je", "suis", "en", "colere", ..]
        | ["je", "me", "suis", "dispute" | "disputee", ..] => Worry,
        ["je", "ne", "sais", "pas", _, ..]
        | ["je", "sais", "pas", _, ..]
        | ["j", "hesite", ..]
        | ["je", "doute", ..]
        | [
            "je",
            "ne",
            "suis",
            "pas",
            "sur" | "sure" | "certain" | "certaine",
            ..,
        ]
        | [
            "je",
            "suis",
            "partage" | "partagee" | "indecis" | "indecise",
            ..,
        ] => Uncertain,
        ["je", "rentre", ..]
        | ["je", "viens", "de", "rentrer", ..]
        | [
            "je",
            "me",
            "suis",
            "promene" | "promenee" | "leve" | "levee" | "reveille" | "reveillee",
            ..,
        ]
        | [
            "je",
            "suis",
            "alle" | "allee" | "rentre" | "rentree" | "sorti" | "sortie" | "parti" | "partie",
            ..,
        ] => Event,
        [
            "je",
            "passe" | "dois",
            "un" | "une" | "mon" | "ma",
            "entretien" | "examen" | "concours" | "epreuve" | "oral",
            ..,
        ] => Upcoming,
        _ => return None,
    })
}

pub(super) fn edge(w: &[&str], boundary: bool, question: bool) -> Option<Scene> {
    let v = outer(w);
    if let Some(k) = interaction(v) {
        return Some(k);
    }
    if !boundary || question {
        return None;
    }
    if let Some(k) = narrated(w) {
        return Some(k);
    }
    if let ["parce", "que" | "qu", rest @ ..] | ["car", rest @ ..] = v {
        if narrated(rest).is_some() || super::status(rest, false).is_some() || simple_noun(rest) {
            return Some(Reason);
        }
    }
    if let ["a", "cause", "de" | "du" | "des", rest @ ..] | ["pour" | "par" | "depuis", rest @ ..] =
        v
    {
        if simple_noun(rest) {
            return Some(Reason);
        }
    }
    if simple_noun(v)
        || matches!(v,["surtout",rest @ ..]|["c","est",rest @ ..] if simple_noun(rest))
    {
        return Some(Detail);
    }
    None
}
