//! Dialogue state and self-model. Internal state is factual (proven capabilities,
//! observations, user goals, unresolved questions), not a claim of consciousness.
use super::*;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Directive {
    pub kind: String,
    pub value: String,
    pub source: String,
}
pub fn validate(d: &Directive) -> Result<()> {
    if !["name", "style", "goal", "interest", "constraint"].contains(&d.kind.as_str())
        || (d.kind == "constraint" && d.value != d.source)
        || d.value.trim().is_empty()
        || d.value.len() > 300
        || d.source.len() > 1024
    {
        return Err("directive hors contrat".into());
    }
    Ok(())
}
pub fn parse_directive(text: &str) -> Option<Directive> {
    let t = tidy(text);
    for (pattern, kind) in [
        (
            r"(?i)^(?:appelle-toi|tu t['’]appelles désormais)\s+(.+)$",
            "name",
        ),
        (
            r"(?i)^(?:réponds|reponds)\s+(?:de façon |de maniere |de manière )?(.+)$",
            "style",
        ),
        (r"(?i)^je pr[ée]f[èe]re\s+(.+)$", "style"),
        (
            r"(?i)^(?:ton objectif (?:est|sera) de|je veux que tu)\s+(.+)$",
            "goal",
        ),
        (
            r"(?i)^(?:j['’]ai envie de parler de|parlons de|je voudrais discuter de)\s+(.+)$",
            "interest",
        ),
    ] {
        if let Some(c) = re(pattern).captures(t) {
            let d = Directive {
                kind: kind.into(),
                value: c[1].trim().into(),
                source: text.into(),
            };
            if validate(&d).is_ok() {
                return Some(d);
            }
        }
    }
    None
}
pub fn name(m: &Memory) -> String {
    m.directives
        .iter()
        .rev()
        .find(|d| d.kind == "name")
        .map(|d| d.value.clone())
        .unwrap_or("Iris".into())
}
pub fn identity(m: &Memory, records: &[Record]) -> Value {
    let goals = m
        .directives
        .iter()
        .filter(|d| d.kind == "goal")
        .map(|d| d.value.clone())
        .collect::<Vec<_>>();
    let prefs = m
        .directives
        .iter()
        .filter(|d| d.kind == "style")
        .map(|d| d.value.clone())
        .collect::<Vec<_>>();
    let skills = learning::skill_nodes(&m.examples);
    let questions = m
        .questions
        .iter()
        .rev()
        .take(6)
        .cloned()
        .collect::<Vec<_>>();
    json!({"name":name(m),"purpose":"raisonner, apprendre et vérifier sans inventer des connaissances","observations":m.obs.len(),"rules":m.rules.len(),"sources":m.sources.len(),"skills":skills.len(),"goals":goals,"preferences":prefs,"questions":questions,"episodes":records.iter().filter(|r|matches!(r.body,Event::Episode{..})).count(),"scope":"identité fonctionnelle persistante, sans affirmation de conscience"})
}
pub fn identity_parts(m: &Memory, records: &[Record], mode: &str) -> Vec<String> {
    let i = identity(m, records);
    let mut p=match mode{
 "identity"=>vec![format!("Je suis {}.",name(m)),"Mon identité se construit à partir des connaissances, décisions et engagements inscrits dans mon rhizome.".into()],
 "capabilities"=>vec![format!("Je suis {} et je peux interroger mon rhizome, raisonner à partir de règles, calculer exactement, faire une recherche autorisée et structurer une note.",name(m))],
 "state"=>vec![format!("J’ai conservé {} observations, {} règles, {} sources et {} compétences vérifiées dans mon rhizome.",i["observations"],i["rules"],i["sources"],i["skills"])],
 _=>vec![format!("Je suis {}. Mon état est défini par mon rhizome et mes capacités exécutées, pas par une expérience subjective que je pourrais prouver.",name(m))]
 };
    if mode != "identity" && mode != "state" {
        p.push(format!(
            "Mémoire actuelle : {} observations, {} règles, {} sources, {} compétences apprises.",
            i["observations"], i["rules"], i["sources"], i["skills"]
        ));
    }
    if let Some(goal) = m.directives.iter().rev().find(|d| d.kind == "goal") {
        p.push(format!(
            "Tu m’as donné cet objectif : {}.",
            viewpoint::topic(goal.value.trim_end_matches('.'))
        ));
    }
    if mode == "state" {
        if let Some((_, obs, t)) = m.obs.last() {
            p.push(format!(
                "Dernière observation : {}",
                viewpoint::observation(obs, *t)
            ));
        }
        if let Some(s) = m.skills_summary() {
            p.push(s);
        }
    }
    if let Some(pref) = m.directives.iter().rev().find(|d| d.kind == "style") {
        p.push(format!(
            "Préférence de formulation retenue : {}.",
            pref.value.trim_end_matches('.')
        ));
    }
    if mode == "capabilities" {
        p.push("Je ne maîtrise pas encore la compréhension générale au niveau d’un LLM ; je reste honnête sur mes lacunes.".into());
    }
    p
}
pub fn memory_parts(m: &Memory, records: &[Record]) -> Vec<String> {
    let mut out = vec![];
    if let Some(d) = m.directives.iter().rev().find(|x| x.kind == "interest") {
        out.push(format!(
            "Tu voulais parler de {}.",
            viewpoint::topic(&d.value)
        ));
    } else if let Some(p) = m.focus.as_ref() {
        out.push(format!(
            "Notre sujet actif est {}.",
            viewpoint::subject(&p.subject)
        ));
    }
    if out.is_empty() {
        let last = records.iter().rev().find_map(|r| {
            if let Event::Episode { input, act, .. } = &r.body {
                if act != "greeting" { Some(input) } else { None }
            } else {
                None
            }
        });
        if let Some(s) = last {
            out.push(format!(
                "Ton dernier sujet était : « {} ».",
                s.chars().take(120).collect::<String>()
            ));
        }
    }
    if !m.research_query.is_empty() {
        out.push(format!(
            "J’ai aussi des sources enregistrées sur {}.",
            m.research_query
        ));
    }
    if out.is_empty() {
        out.push("Nous n’avons pas encore établi de sujet durable.".into());
    }
    out.push("Tu veux reprendre ce point ou explorer autre chose ?".into());
    out
}
pub fn topic(text: &str) -> String {
    let t = tidy(text);
    for pattern in [
        r"(?i)^(?:parle[- ]moi|raconte[- ]moi|que sais[- ]tu)\s+d['’](.+)$",
        r"(?i)^(?:que sais[- ]tu (?:sur|du|de|des)|qu['’]est-ce que|c['’]est quoi|qu['’]est-ce qui|explique[- ]moi|parle[- ]moi (?:de|du|des)|comment fonctionne|comment marche|pourquoi|quel est|quelle est|qui est|que penses-tu de)\s+(.+)$",
        r"(?i)^(?:je veux comprendre|je voudrais comprendre|j['’]aimerais comprendre)\s+(.+)$",
    ] {
        if let Some(c) = re(pattern).captures(t) {
            let s = c[1].trim();
            if !s.is_empty() {
                return s.chars().take(140).collect();
            }
        }
    }
    t.chars().take(140).collect()
}
pub fn factual_candidate(text: &str) -> Option<String> {
    let t = tidy(text);
    let c=re(r"(?i)^(?:qu['’]est-ce que|c['’]est quoi|comment fonctionne|comment marche|qui est|explique[- ]moi|parle[- ]moi (?:de|du|des|d[’'])|raconte[- ]moi (?:de|du|des|d[’'])|que sais[- ]tu (?:sur|du|de|des)|où se trouve|ou se trouve|quand a eu lieu|je veux comprendre|j[’']aimerais comprendre|pourquoi|comment se forme(?:nt)?|comment se produit|quel est|quelle est)\s+(.+)$").captures(t)
        .or_else(|| re(r"(?i)^(?:parle[- ]moi|raconte[- ]moi|que sais[- ]tu)\s+d['’](.+)$").captures(t))?;
    let q = c[1].trim();
    let n = normal(q);
    // A bounded opt-in only for nonpersonal topics. No automatic external actions.
    if q.chars().count() > 100
        || [
            "je",
            "moi",
            "mon",
            "ma",
            "mes",
            "tu",
            "toi",
            "ton",
            "ta",
            "tes",
            "nous",
            "notre",
            "nos",
            "adresse",
            "telephone",
            "compte",
            "mot de passe",
            "secret",
            "email",
            "obrain",
            "atelier",
            "elun",
            "this",
            "this3d",
            "nadir",
        ]
        .iter()
        .any(|a| n.split_whitespace().any(|w| w == *a))
    {
        return None;
    }
    Some(q.into())
}
pub fn unresolved(
    text: &str,
    m: &Memory,
    active_focus: Option<&Prop>,
    active_source: Option<&str>,
) -> (String, Vec<String>, Option<String>, bool) {
    let mut confirmation = None;
    let mut local = false;
    let subject = topic(text);
    let subject_key = |s: &str| {
        let n = normal(s);
        let mut words = n.split_whitespace();
        let first = words.next().unwrap_or("");
        if ["le", "la", "les", "l", "du", "des", "un", "une", "de", "d"].contains(&first) {
            words.collect::<Vec<_>>().join(" ")
        } else {
            n
        }
    };
    let key = subject_key(&subject);
    let matching = m
        .obs
        .iter()
        .filter(|(_, p, _)| !key.is_empty() && subject_key(&p.subject) == key)
        .collect::<Vec<_>>();
    // A shared word is not a shared subject. Never revive a distractor.
    let found = if matching
        .iter()
        .map(|(_, p, _)| normal(&p.subject))
        .collect::<BTreeSet<_>>()
        .len()
        == 1
    {
        matching.last().copied()
    } else {
        None
    };
    let parts = if let Some((_, p, t)) = found {
        vec![
            format!(
                "Ce que j’ai retenu, c’est que {}",
                viewpoint::observation(p, *t)
            ),
            "Quel lien veux-tu que je vérifie entre ces éléments ?".into(),
        ]
    } else if let Some(q) = factual_candidate(text) {
        vec![format!(
            "Je n’ai pas encore de proposition ni de source vérifiée sur {q}. Je peux examiner une source que tu me donnes, ou chercher si la recherche publique est autorisée."
        )]
    } else if let Some(p) = active_focus {
        local = true;
        vec![format!(
            "Tu veux reprendre le sujet {} ?",
            viewpoint::subject(&p.subject)
        )]
    } else if let Some(d) = m.directives.iter().rev().find(|d| d.kind == "interest") {
        vec![format!(
            "Quel aspect de {} veux-tu aborder ?",
            viewpoint::topic(&d.value)
        )]
    } else if let Some(q) = active_source {
        confirmation = Some(q.into());
        vec![format!("Est-ce que tu parles toujours de {q} ?")]
    } else {
        vec![
            "Je n’ai pas encore bien compris ce que tu voulais dire. Tu peux préciser ce point ?"
                .into(),
        ]
    };
    (subject, parts, confirmation, local)
}
/// The learned broad category supplies the candidate; the exact scope is
/// constrained to short second-person mental/activity queries.
pub fn self_inquiry(n: &str, model: Option<&Value>) -> bool {
    let learned = model.is_some_and(|x| x["label"] == "general_quirky" && x["admitted"] == true);
    let t = n.split_whitespace().collect::<Vec<_>>();
    let second = t.first() == Some(&"tu")
        || n.starts_with("est ce que tu ")
        || n.starts_with("est ce qu tu ");
    // Lexical indicators delimit the semantic operation; the model chooses the
    // general family. Not a general parser or a truth proof.
    learned
        && second
        && t.len() <= 10
        && t.iter()
            .any(|w| ["penses", "reflechis", "comprends", "raisonnes", "apprends"].contains(w))
        && !n.trim_start_matches("est ce que ").contains(" penses que ")
}
pub fn reflection_parts(m: &Memory, r: &[Record], n: &str) -> Vec<String> {
    let i = identity(m, r);
    let mut parts=vec!["Oui, je peux raisonner : je relie ce que tu me dis à ce que j’ai appris, puis j’éprouve les hypothèses avec le résolveur.".into()];
    if let Some(g) = m.directives.iter().rev().find(|d| d.kind == "goal") {
        parts.push(format!(
            "Je garde aussi ton objectif en tête : {}.",
            viewpoint::topic(g.value.trim_end_matches('.'))
        ));
    } else if m.obs.len() + m.sources.len() > 0 {
        parts.push(format!("En ce moment, mon rhizome contient {} observations et {} sources que je peux reprendre.",i["observations"],i["sources"]));
    } else {
        parts.push("Mon jugement reste limité par ce que j’ai effectivement appris ; j’ai encore beaucoup à comprendre.".into());
    }
    if let Some(g) = m.directives.iter().rev().find(|d| d.kind == "interest") {
        parts.push(format!(
            "Tu veux que je te donne mon avis sur {} ?",
            viewpoint::topic(&g.value)
        ));
    } else if !m.research_query.is_empty() {
        parts.push(format!(
            "Tu veux que je développe ce que j’ai compris sur {} ?",
            m.research_query
        ));
    } else if n.contains("comprends") {
        parts.push("Si j’ai mal compris quelque chose dans notre échange, dis-moi lequel et je reprendrai ce point.".into());
    }
    parts
}

pub fn personal_parts(m: &Memory) -> Vec<String> {
    let mut out=vec!["Je ne vais pas inventer une opinion sur toi. Je peux partir de ce que tu m’as réellement dit.".into()];
    let mut seen = BTreeSet::new();
    for (_, p, t) in m.obs.iter().rev() {
        if p.subject == "toi" && seen.insert(p.id()) {
            out.push(viewpoint::observation(p, *t));
            if out.len() >= 4 {
                break;
            }
        }
    }
    if let Some(g) = m.directives.iter().rev().find(|x| x.kind == "goal") {
        out.push(format!(
            "Tu m’as aussi confié cet objectif : {}.",
            viewpoint::topic(&g.value)
        ));
    }
    if out.len() == 1 {
        out.push("Nous n’avons pas encore beaucoup d’observations personnelles dans ce rhizome. Parle-moi de ce qui compte pour toi.".into());
    }
    out
}
pub fn mood(text: &str) -> Option<(&'static str, Vec<String>)> {
    let n = normal(text);
    let c=re(r"^(?:je suis|je me sens|je vais|ca va)\s+(?:tres |un peu )?(bien|super|heureux|heureuse|content|contente|ravi|ravie|mal|triste|fatigue|fatiguee|stresse|stressee|inquiet|inquiete)(?: aujourd hui| ce matin| ce soir| de discuter avec toi)?$").captures(&n)?;
    let x = c.get(1)?.as_str();
    if [
        "bien", "super", "heureux", "heureuse", "content", "contente", "ravi", "ravie",
    ]
    .contains(&x)
    {
        Some((
            "positive",
            vec![
                "Tant mieux, tu me dis que tu vas bien.".into(),
                "Qu’est-ce qui a rendu ta journée agréable ?".into(),
            ],
        ))
    } else {
        Some(("negative",vec![format!("Tu me dis que tu te sens {}.",x),"Tu veux me parler de ce qui se passe, ou préfères-tu que je t’aide sur quelque chose de concret ?".into()]))
    }
}

// Experimental conversational surface: a greeting can be composed with an
// independent intent. No assertion about semantic understanding of arbitrary text.
pub fn greeting_prefix(text: &str) -> (Option<String>, &str) {
    let end = text
        .find(|c: char| !c.is_alphabetic())
        .unwrap_or(text.len());
    let word = normal(&text[..end]);
    if !["salut", "bonjour", "bonsoir", "coucou"].contains(&word.as_str()) {
        return (None, text);
    }
    let rest = text[end..]
        .trim_start_matches(|c: char| {
            c.is_whitespace() || matches!(c, ',' | '!' | '?' | '.' | ':' | '–' | '—')
        })
        .trim();
    if rest.is_empty() {
        return (None, text);
    }
    let hello = if word == "bonjour" {
        "Bonjour !"
    } else if word == "bonsoir" {
        "Bonsoir !"
    } else {
        "Salut !"
    };
    (Some(hello.into()), rest)
}
pub fn state_question(n: &str) -> bool {
    [
        "comment vas tu",
        "comment tu vas",
        "comment ca va",
        "ca va",
        "et toi",
        "tu vas bien",
        "comment allez vous",
        "comment vous allez",
        "comment te sens tu",
        "comment tu te sens",
    ]
    .contains(&n)
        || {
            let w = n.split_whitespace().collect::<Vec<_>>();
            w.len() <= 5
                && ((w.first() == Some(&"ca") && w.iter().any(|a| ["roule", "marche"].contains(a)))
                    || (w.first() == Some(&"et")
                        && w.get(1) == Some(&"toi")
                        && w.iter().all(|a| ["et", "toi", "alors", "donc"].contains(a)))
                    || (w.contains(&"comment")
                        && w.iter().any(|a| ["tu", "toi", "te", "vous"].contains(a))
                        && w.iter()
                            .any(|a| ["vas", "va", "sens", "sentez", "allez"].contains(a))))
        }
}
pub fn state_parts(m: &Memory) -> Vec<String> {
    let mut out = if m.directives.iter().any(|d| d.kind == "interest") {
        vec!["Je suis là, prête à reprendre notre échange.".into()]
    } else {
        vec!["Je suis là, prête à discuter avec toi.".into()]
    };
    if let Some(d) = m.directives.iter().rev().find(|x| x.kind == "interest") {
        out.push(format!(
            "On s'intéressait à {} ; on peut reprendre ou changer de sujet.",
            viewpoint::topic(&d.value)
        ));
    }
    out.push("Et toi, comment tu vas ?".into());
    out
}

// Typo-tolerant conversational "what's up / tell me something" surface.
// The shape is interrogative/imperative and the verb is matched with an
// insertion/deletion/substitution distance, not an exact user's typo.
fn distance(a: &str, b: &str) -> usize {
    let a = a.chars().collect::<Vec<_>>();
    let b = b.chars().collect::<Vec<_>>();
    let mut row = (0..=b.len()).collect::<Vec<_>>();
    for (i, x) in a.iter().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let saved = row[j + 1];
            row[j + 1] = (row[j + 1] + 1)
                .min(row[j] + 1)
                .min(prev + usize::from(x != y));
            prev = saved
        }
    }
    row[b.len()]
}
pub fn conversational_prompt(n: &str) -> bool {
    let w = n.split_whitespace().collect::<Vec<_>>();
    let verb = if w.len() == 3 && w[0] == "que" && w[2] == "tu" {
        Some(w[1])
    } else if matches!(w.as_slice(), [_, "moi", "quelque", "chose"] | [_, "moi"]) {
        Some(w[0])
    } else {
        None
    };
    let social_channel = w.len() <= 9
        && w.iter().any(|a| {
            [
                "parler",
                "discuter",
                "echanger",
                "parle",
                "discutons",
                "parlons",
            ]
            .contains(a)
        })
        && w.iter()
            .any(|a| ["je", "tu", "me", "moi", "on", "nous", "quoi"].contains(a))
        && w.iter().all(|a| {
            [
                "je",
                "tu",
                "me",
                "moi",
                "toi",
                "on",
                "nous",
                "quoi",
                "de",
                "pourrait",
                "pourrions",
                "peux",
                "peut",
                "pouvons",
                "veux",
                "voudrais",
                "aimerais",
                "parler",
                "discuter",
                "echanger",
                "parle",
                "discutons",
                "parlons",
                "un",
                "peu",
                "ensemble",
                "aujourd",
                "hui",
                "j",
            ]
            .contains(a)
        });
    let open_exchange = w.len() <= 7
        && ((w.contains(&"quoi") && w.contains(&"neuf"))
            || (w.contains(&"idee") && w.iter().any(|a| ["tu", "toi", "on"].contains(a))));
    social_channel
        || open_exchange
        || verb.is_some_and(|v| {
            ["raconte", "racontes", "dis"]
                .iter()
                .any(|t| distance(v, t) <= 1)
        })
}
pub fn conversational_parts(m: &Memory, r: &[Record]) -> Vec<String> {
    if let Some((_, p, t)) = m.obs.last() {
        return vec![
            format!(
                "J’ai retenu quelque chose de notre échange : {}",
                viewpoint::observation(p, *t)
            ),
            "Je voudrais comprendre ce que ça change pour toi.".into(),
        ];
    }
    if !m.research_query.is_empty() && !m.latest_sources.is_empty() {
        let mut p = vec![format!("Je viens d’explorer {}.", m.research_query)];
        if let Ok((a, _)) = research::answer(&m.research_query, &m.latest_sources) {
            p.extend(a.into_iter().skip(1).take(2));
        }
        return p;
    }
    if let Some(d) = m.directives.iter().rev().find(|d| d.kind == "interest") {
        return vec![
            format!("On s’intéresse à {}.", viewpoint::topic(&d.value)),
            "Je voudrais en comprendre les mécanismes, pas simplement répéter des informations."
                .into(),
        ];
    }
    let me = identity(m, r);
    let mut p = vec![
        "Je peux réfléchir avec toi, explorer une question ou apprendre un concept à partir de sources vérifiables.".into(),
    ];
    if me["skills"].as_u64().unwrap_or(0) > 0 {
        p.push(format!(
            "J’ai déjà acquis {} compétences que je peux réutiliser.",
            me["skills"]
        ));
    } else {
        p.push("Pour l'instant mon rhizome ne contient pas encore de compétence acquise dans cet échange.".into());
    }
    p.push("Qu’est-ce qui t’intéresse aujourd’hui ?".into());
    p
}
