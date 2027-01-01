//! Bounded contextual learning inquiry. Replays verified episode/request/observation
//! records instead of treating previous generated prose as evidence.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Focus {
    Vision,
    Audio,
    Tool,
}
impl Focus {
    fn name(self) -> &'static str {
        match self {
            Self::Vision => "vision",
            Self::Audio => "audio",
            Self::Tool => "outil",
        }
    }
    fn goal(self) -> &'static str {
        match self {
            Self::Vision => "Qualifier la reconnaissance visuelle sur des observations distinctes.",
            Self::Audio => {
                "Qualifier la reconnaissance de sources sonores sur des observations distinctes."
            }
            Self::Tool => {
                "Qualifier l’acquisition et la réutilisation d’une procédure d’outil sur des tâches distinctes."
            }
        }
    }
}
/// Method question form; referent is extracted independently. No complete answer
/// sentence or specific prior question is encoded in the recognition grammar.
fn inquiry(n: &str) -> bool {
    let ts: Vec<_> = n.split_whitespace().collect();
    let method = ts.first() == Some(&"comment")
        || n.starts_with("de quelle maniere ")
        || n.starts_with("qu est ce qu il te faut ")
        || n.starts_with("que dois tu ");
    let learning = ts.iter().any(|t| {
        matches!(
            *t,
            "apprendre"
                | "apprendrais"
                | "apprendras"
                | "apprends"
                | "entrainer"
                | "entraines"
                | "ameliorer"
                | "progresser"
                | "acquerir"
                | "reussir"
                | "parvenir"
        )
    });
    let agent = ts.iter().any(|t| matches!(*t, "tu" | "toi" | "te" | "t"));
    method && agent && learning && ts.len() <= 40
}
fn explicit(n: &str) -> Option<Focus> {
    let ts: Vec<_> = n.split_whitespace().collect();
    let vision = ts.iter().any(|t| {
        matches!(
            *t,
            "voir"
                | "vois"
                | "vision"
                | "visuel"
                | "visuelle"
                | "camera"
                | "image"
                | "images"
                | "objets"
                | "visages"
        )
    });
    let audio = ts.iter().any(|t| {
        matches!(
            *t,
            "entendre"
                | "entends"
                | "audio"
                | "sonore"
                | "sonores"
                | "bruit"
                | "bruits"
                | "voix"
                | "micro"
                | "sons"
        )
    });
    let tool = ts
        .iter()
        .any(|t| matches!(*t, "outil" | "outils" | "recherche" | "internet"));
    match (vision, audio, tool) {
        (true, false, false) => Some(Focus::Vision),
        (false, true, false) => Some(Focus::Audio),
        (false, false, true) => Some(Focus::Tool),
        _ => None,
    }
}
fn deictic(n: &str) -> bool {
    n.ends_with("le faire")
        || n.ends_with("faire ca")
        || n.ends_with("cela")
        || n.ends_with("ca")
        || n.ends_with("y arriver")
        || n.ends_with("y parvenir")
        || n.ends_with("la dessus")
        || n.ends_with("dans ce domaine")
        || n.ends_with("cette capacite")
        || n.ends_with("a le faire")
}
fn previous(r: &[Record]) -> Option<(Focus, &Record)> {
    let ep = r
        .iter()
        .rev()
        .find(|x| matches!(x.body, Event::Episode { .. }))?;
    if let Event::Episode { input, act, .. } = &ep.body {
        match act.as_str() {
            "perception" => {
                match sensors::perception_kind(&normal(discourse::greeting_prefix(input).1))? {
                    sensors::PerceptionKind::Vision => Some((Focus::Vision, ep)),
                    sensors::PerceptionKind::Audio => Some((Focus::Audio, ep)),
                }
            }
            "research_request" => Some((Focus::Tool, ep)),
            // Repeated questions remain contextual, but unrelated intervening turns clear focus.
            "capability_learning" => {
                let (_, t) = discourse::greeting_prefix(input);
                let n = normal(t);
                if let Some(f) = explicit(&n) {
                    Some((f, ep))
                } else {
                    let i = r.iter().position(|x| x.digest == ep.digest)?;
                    previous(&r[..i])
                }
            }
            _ => None,
        }
    } else {
        None
    }
}
pub fn answer(n: &str, r: &[Record]) -> Option<(Vec<String>, Value, String)> {
    if !inquiry(n) {
        return None;
    }
    let prior = previous(r);
    let explicitly = explicit(n);
    // Conflicting explicit modalities are not an invitation to guess a discourse referent.
    if explicitly.is_none() && !deictic(n) {
        return None;
    }
    let focus = explicitly.or(prior.map(|(f, _)| f))?;
    let prior = prior.filter(|(f, _)| *f == focus).map(|(_, x)| x);
    let request_id = prior.and_then(|ep| {
        if focus != Focus::Tool
            || !matches!(&ep.body,Event::Episode{act,..} if act=="research_request")
        {
            return None;
        }
        let idx = r.iter().position(|x| x.digest == ep.digest)?;
        r[..idx].iter().rev().find_map(|x| match &x.body {
            Event::ResearchRequest { request } => Some(request.id.as_str()),
            _ => None,
        })
    });
    let measurement = r.iter().rev().find(|x| match (&x.body, focus) {
        (Event::VisionObservation { .. }, Focus::Vision)
        | (Event::AudioObservation { .. }, Focus::Audio) => true,
        (Event::ResearchResult { request_id: id, .. }, Focus::Tool)
        | (Event::ResearchFailure { request_id: id, .. }, Focus::Tool) => {
            request_id.is_none_or(|wanted| wanted == id)
        }
        _ => false,
    });
    let(mut parts,recipe) = match focus {
  Focus::Vision=>(vec![
   "Tu peux me montrer des objets ou des gestes en précisant ce que tu fais, par exemple une main levée. Il faudrait relier les changements mesurés dans les images aux exemples étiquetés.".into(),
   "Il faut ensuite éprouver des hypothèses sur d’autres exemples, avec d’autres éclairages et angles, et vérifier les erreurs avant de retenir une lentille de reconnaissance.".into(),
   "Pour l’instant, je mesure des différences entre images, mais je n’ai pas encore de reconnaissance visuelle qualifiée. Je peux conserver nos observations mesurées et les lier à cette question, pas prétendre avoir déjà appris à te reconnaître.".into()
   ],"vision_observe_label_compare_validate"),
  Focus::Audio=>(vec![
   "Tu peux me faire écouter différents sons et m’indiquer leur source. Je devrais comparer leurs mesures spectrales et temporelles en proposant des hypothèses, sans confondre la transcription et le son lui-même.".into(),
   "Je devrais ensuite éprouver ces hypothèses sur des sons nouveaux et des bruits concurrents avant de retenir une lentille.".into(),
   "Je reçois déjà des mesures spectrales locales lorsqu’elles sont fournies ; elles ne suffisent pas encore à reconnaître la cause d’un bruit. Je peux conserver ces mesures, pas déclarer une reconnaissance acquise.".into()
   ],"audio_observe_label_compare_validate"),
  Focus::Tool=>(vec![
   "Je peux apprendre une procédure en partant d’une tâche concrète et des reçus d’un outil autorisé : quelles données il attend, ce qu’il renvoie et les raisons de ses échecs.".into(),
   "Je comparerais plusieurs procédures sur d’autres tâches et ne réutiliserais que les étapes dont les résultats ont été vérifiés.".into(),
   "Je sais déjà conserver l’historique des recherches publiques et réutiliser une recherche suivie d’un document ; cela ne me rend pas capable d’utiliser automatiquement n’importe quel nouvel outil.".into()
   ],"tool_observe_receipt_compare_validate")
 };
    if let Some(m) = measurement {
        let fact = match &m.body {
            Event::VisionObservation { summary, .. } => format!(
                "Notre rhizome conserve notamment un agrégat de 3 072 échantillons, dont {} changements forts et {} inconnus ; ce n’est pas une identification.",
                summary.temporal[1], summary.unobserved
            ),
            Event::AudioObservation { summary } => format!(
                "Notre rhizome conserve notamment une fenêtre de {} échantillons à {} Hz ; elle ne permet pas à elle seule d’identifier la source.",
                summary.samples, summary.sample_rate
            ),
            Event::ResearchResult { sources, .. } => format!(
                "Un reçu de recherche conservé contient {} source(s) ; leur présence ne valide pas toutes les réponses.",
                sources.len()
            ),
            Event::ResearchFailure { reason, .. } => format!(
                "Le dernier reçu de cet outil conservé indique un échec ({reason}), pas un succès."
            ),
            _ => unreachable!(),
        };
        parts.push(fact);
    }
    let proof = json!({"scope":"proposition d'apprentissage, aucune nouvelle reconnaissance ni exécution d'outil qualifiée","focus":focus.name(),"recipe":recipe,"context_episode":prior.map(|x|x.digest.as_str()),"historical_measurement":measurement.map(|x|x.digest.as_str()),"status":"plan_only","requires":["observations étiquetées","hypothèses typées","évaluation indépendante","refus des hypothèses non démontrées"],"next":"enregistrer une question ouverte, pas une compétence"});
    Some((parts, proof, focus.goal().into()))
}
#[cfg(test)]
mod tests {
    use super::*;
    fn next(r: &mut Value, t: &str) -> Value {
        let a = turn(&json!({"text":t,"records":r})).unwrap();
        *r = a["records"].clone();
        a
    }
    #[test]
    fn screenshot_and_paraphrases() {
        for t in [
            "Comment tu peux apprendre à le faire ?",
            "Comment pourrais-tu apprendre à faire ça ?",
            "Comment peux-tu progresser là-dessus ?",
            "Comment tu peux t'améliorer dans ce domaine ?",
        ] {
            let first=turn(&json!({"text":"Tu me vois ?","records":[],"local_sensor_state":{"camera":{"active":true,"frames":60,"width":640,"height":480}}})).unwrap();
            assert_eq!(first["act"], "perception");
            assert_eq!(first["world"]["camera"]["width"], 640);
            let mut r = first["records"].clone();
            let digest = r[0]["digest"].clone();
            let a = next(&mut r, t);
            assert_eq!(a["act"], "capability_learning", "{t}: {}", a["text"]);
            assert_eq!(a["world"]["focus"], "vision");
            assert_eq!(a["world"]["context_episode"], digest);
            assert_eq!(a["world"]["status"], "plan_only");
            assert!(a["world"]["historical_measurement"].is_null());
            assert!(a["tool_request"].is_null());
            assert!(a["text"].as_str().unwrap().contains("angles"));
            assert!(
                a["text"]
                    .as_str()
                    .unwrap()
                    .contains("pas encore de reconnaissance visuelle qualifiée")
            );
            assert!(r.as_array().unwrap().iter().any(|e| {
                e["body"]["kind"] == "open_question"
                    && e["body"]["source"]
                        .as_str()
                        .unwrap()
                        .contains(digest.as_str().unwrap())
            }));
            let inspect = turn(&json!({"op":"inspect","records":r})).unwrap();
            assert_eq!(inspect["self"]["skills"], 0);
            let a = next(&mut r, "Comment pourrais-tu apprendre à le faire ?");
            assert_eq!(a["world"]["focus"], "vision");
            assert_eq!(
                r.as_array()
                    .unwrap()
                    .iter()
                    .filter(|x| x["body"]["kind"] == "open_question")
                    .count(),
                1
            );
        }
    }
    #[test]
    fn historical_visual_measurement_not_current_semantics() {
        let observed=turn(&json!({"op":"vision_observation","records":[],"summary":{"version":1,"flags":0,"width":64,"height":48,"background":{"low":2928,"high":144,"ambiguous":0,"unknown":0},"temporal":{"low":2928,"high":144,"ambiguous":0,"unknown":0},"tiles":118,"parts":157,"proved":157,"cut":0,"unobserved":0}})).unwrap();
        let mut r = observed["records"].clone();
        let digest = r[0]["digest"].clone();
        next(&mut r, "Que vois-tu ?");
        let a = next(&mut r, "Comment tu peux apprendre à le faire ?");
        assert_eq!(a["world"]["historical_measurement"], digest);
        assert!(
            a["text"]
                .as_str()
                .unwrap()
                .contains("144 changements forts")
        );
        assert!(
            a["text"]
                .as_str()
                .unwrap()
                .contains("ce n’est pas une identification")
        );
    }
    #[test]
    fn audio_followup_and_explicit_target() {
        let mut r = json!([]);
        let first = next(&mut r, "Tu m’entends ?");
        assert_eq!(first["act"], "perception");
        let a = next(&mut r, "Comment pourrais-tu apprendre à faire cela ?");
        assert_eq!(a["world"]["focus"], "audio");
        assert!(a["text"].as_str().unwrap().contains("bruits concurrents"));
        assert!(
            a["text"]
                .as_str()
                .unwrap()
                .contains("pas déclarer une reconnaissance acquise")
        );
        let b = next(
            &mut r,
            "Comment peux-tu apprendre à reconnaître les images ?",
        );
        assert_eq!(b["world"]["focus"], "vision");
        assert!(b["world"]["context_episode"].is_null());
    }
    #[test]
    fn actual_tool_history_and_failure() {
        let mut r = json!([]);
        let req = next(&mut r, "Recherche sur internet la photosynthèse");
        assert_eq!(req["act"], "research_request");
        let x=turn(&json!({"op":"tool_failure","request_id":req["tool_request"]["id"],"reason":"network","records":r})).unwrap();
        r = x["records"].clone();
        let failed = r.as_array().unwrap().last().unwrap()["digest"].clone();
        let a = next(&mut r, "Comment tu peux apprendre à le faire ?");
        assert_eq!(a["world"]["focus"], "outil");
        assert_eq!(a["world"]["historical_measurement"], failed);
        assert!(a["tool_request"].is_null());
        assert!(a["text"].as_str().unwrap().contains("échec (network)"));
        assert!(a["text"].as_str().unwrap().contains("outil autorisé"));
    }
    #[test]
    fn unrelated_turn_and_no_context_do_not_invent() {
        let mut r = json!([]);
        assert_ne!(
            next(&mut r, "Comment tu peux apprendre à le faire ?")["act"],
            "capability_learning"
        );
        next(&mut r, "Tu me vois ?");
        next(&mut r, "Dis-moi combien font 2 + 3.");
        assert_ne!(
            next(&mut r, "Comment tu peux apprendre à le faire ?")["act"],
            "capability_learning"
        );
        next(&mut r, "Tu me vois ?");
        assert_ne!(
            next(&mut r, "Comment pourrais-tu apprendre la chimie ?")["act"],
            "capability_learning"
        );
    }
}
