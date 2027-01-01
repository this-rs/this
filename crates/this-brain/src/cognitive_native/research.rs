use super::*;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Source {
    pub title: String,
    pub url: String,
    pub excerpt: String,
    pub page_id: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ResearchRequest {
    pub id: String,
    pub query: String,
    pub provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_prompt: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub make_document: bool,
}
fn is_false(v: &bool) -> bool {
    !*v
}
pub fn make_request(text: &str, prev: &str) -> Option<ResearchRequest> {
    let c=re(r"(?i)^(?:(?:peux-tu|peux tu|pourrais-tu|pourrais tu|tu peux)\s+)?(?:recherche(?:r)?|cherche(?:r)?|trouve(?:r)?|fais une recherche)\s+(?:(?:sur internet|sur le web|en ligne)\s+)?(?:des informations sur\s+)?(.+)$").captures(tidy(text))?;
    let raw = c[1].trim();
    let compound=re(r"(?i)^(.+?)\s+(?:et|puis)\s+(?:rédige|redige|fais|prépare|prepare)\s+(?:une note|un document|un rapport)$").captures(raw);
    let q = compound
        .as_ref()
        .map(|c| c.get(1).unwrap().as_str())
        .unwrap_or(raw)
        .trim();
    if q.is_empty() || q.chars().count() > 120 || q.contains(['\n', '\r']) {
        return None;
    }
    let mut req = make_from_query(q, prev)?;
    req.make_document = compound.is_some();
    Some(req)
}
pub fn make_from_query(q: &str, prev: &str) -> Option<ResearchRequest> {
    if q.is_empty() || q.chars().count() > 120 || q.contains(['\n', '\r']) {
        return None;
    }
    let digest = hash(&(VERSION, prev, q, "fr.wikipedia.org:query/search")).ok()?;
    Some(ResearchRequest {
        id: digest,
        query: q.into(),
        provider: "wikipedia_fr_public_readonly_v1".into(),
        original_prompt: None,
        make_document: false,
    })
}
pub fn make_for_answer(q: &str, text: &str, prev: &str) -> Option<ResearchRequest> {
    let mut r = make_from_query(q, prev)?;
    r.original_prompt = Some(text.chars().take(250).collect());
    Some(r)
}
pub fn validate_request(req: &ResearchRequest) -> Result<()> {
    if req.id.len() != 64
        || req.provider != "wikipedia_fr_public_readonly_v1"
        || req.query.is_empty()
        || req.query.chars().count() > 120
        || req.query.contains(['\n', '\r'])
        || req
            .original_prompt
            .as_ref()
            .is_some_and(|x| x.chars().count() > 250)
    {
        return Err("requête de recherche non admise".into());
    }
    Ok(())
}
pub fn validate_sources(s: &[Source]) -> Result<()> {
    if s.len() > 3 {
        return Err("budget de sources dépassé".into());
    }
    let mut seen = BTreeSet::new();
    for p in s {
        if p.page_id == 0
            || !seen.insert(p.page_id)
            || p.title.trim().is_empty()
            || p.title.len() > 250
            || p.excerpt.trim().is_empty()
            || p.excerpt.chars().count() > 1600
            || !p.url.starts_with("https://fr.wikipedia.org/wiki/")
            || p.url.len() > 512
            || p.url.contains(['\n', '\r'])
        {
            return Err("source hors contrat".into());
        }
    }
    Ok(())
}
pub fn brief(s: &[Source], q: &str) -> Result<(Vec<String>, Value)> {
    if s.is_empty() {
        return Ok((
            vec!["Je n'ai pas trouvé de source exploitable dans ce périmètre.".into()],
            json!({"sources":[],"query":q}),
        ));
    }
    let mut parts = vec![format!("J’ai trouvé {} source(s) pour « {} ».", s.len(), q)];
    for src in s {
        // Quoted excerpt is evidence of what this source states, not a fact inferred by the solver.
        let extract = src
            .excerpt
            .split_terminator(['.', '!', '?'])
            .filter(|x| !x.trim().is_empty())
            .find(|x| x.chars().count() >= 35)
            .unwrap_or(src.excerpt.as_str())
            .trim();
        let short = extract
            .split_whitespace()
            .take(20)
            .collect::<Vec<_>>()
            .join(" ");
        parts.push(format!(
            "{} : « {} » [source : {}]",
            src.title, short, src.url
        ));
    }
    // Long URLs can violate the formulation slot budget. Keep actual URLs in a separate
    // evidence field and short title/extract in the solver's response.
    for (i, p) in parts.iter_mut().enumerate().skip(1) {
        if p.len() > 350 {
            let src = &s[i - 1];
            *p = format!(
                "{} : « {} »",
                src.title.chars().take(65).collect::<String>(),
                src.excerpt
                    .split_whitespace()
                    .take(15)
                    .collect::<Vec<_>>()
                    .join(" ")
            );
        }
    }
    Ok((
        parts,
        json!({"query":q,"sources":s,"scope":"provenance et extrait, pas vérité scientifique indépendante"}),
    ))
}
pub fn document(s: &[Source], q: &str) -> Result<Value> {
    if s.is_empty() {
        return Err("aucune source enregistrée".into());
    }
    // Fractal document: decide a structure in the native descent, then compose
    // each subdivision and keep evidence at the finest retained paragraphs.
    let (mode, structure) = select_native(vec![("outline", 1), ("memo", s.len() as i64 + 2)])?;
    if mode != "memo" {
        return Err("structure non admise".into());
    }
    let mut sections = Vec::new();
    let intro=compose("doc_intro",vec![format!("Objet : {}.",q),"Cette note rassemble les extraits attribués. Elle n'établit pas à elle seule une validation indépendante.".into()])?;
    sections.push(
        json!({"title":"Objet et portée","paragraph":intro["text"],"receipt":intro["descent"]}),
    );
    for p in s {
        let selection = passage(q, std::slice::from_ref(p));
        let mut parts = vec![format!(
            "Source : {}.",
            p.title.chars().take(80).collect::<String>()
        )];
        if let Some((_, quote, _)) = selection {
            parts.push(format!("Extrait attribué : « {quote} »."));
        }
        parts.push("Texte de Wikipédia, licence CC BY-SA ; consulter la page et son historique pour l'attribution complète.".into());
        let composed = compose("doc_evidence", parts)?;
        sections.push(json!({"title":p.title,"paragraph":composed["text"],"url":p.url,"receipt":composed["descent"],"quoted":true}));
    }
    let limit=compose("doc_limit",vec!["Les extraits sont attribués aux pages d’origine.".into(),"Les contradictions, méthodes et affirmations nouvelles doivent être contrôlées auprès de sources indépendantes avant d'être admises comme connaissances.".into()])?;
    sections.push(json!({"title":"Limites et vérifications","paragraph":limit["text"],"receipt":limit["descent"]}));
    let mut markdown = format!("# Note de recherche : {q}\n\n");
    for sec in &sections {
        markdown += &format!(
            "## {}\n\n{}\n\n",
            sec["title"].as_str().unwrap_or(""),
            sec["paragraph"].as_str().unwrap_or("")
        );
        if let Some(url) = sec["url"].as_str() {
            markdown += &format!("Source : {url}\n\n");
        }
    }
    Ok(
        json!({"mime":"text/markdown","filename":"note-de-recherche.md","content":markdown,"structure":structure,"sections":sections}),
    )
}

fn keywords(s: &str) -> BTreeSet<String> {
    let stop = [
        "dans",
        "avec",
        "pour",
        "cette",
        "comment",
        "fonctionne",
        "marche",
        "explique",
        "parle",
        "moi",
        "trouve",
        "cherche",
        "recherche",
        "quelle",
        "quels",
        "quelles",
        "quoi",
        "sais",
        "source",
        "sources",
        "information",
        "informations",
        "sur",
        "etre",
        "plus",
        "sont",
        "les",
        "des",
        "une",
        "est",
        "que",
        "qui",
        "par",
        "aux",
        "de",
        "du",
        "la",
        "le",
        "un",
        "et",
        "ou",
        "ce",
        "ces",
        "tu",
        "nous",
        "vous",
        "selon",
    ];
    normal(s)
        .split_whitespace()
        .filter(|w| w.len() >= 3 && !stop.contains(w))
        .map(str::to_string)
        .collect()
}
pub fn passage(q: &str, s: &[Source]) -> Option<(usize, String, Value)> {
    let words = keywords(q);
    if words.is_empty() {
        return None;
    }
    let mut opts = Vec::<(usize, String, i64, String)>::new();
    for (i, p) in s.iter().enumerate() {
        for (j, sentence) in p
            .excerpt
            .split_terminator(['.', '!', '?'])
            .take(16)
            .enumerate()
        {
            let sentence = sentence.trim();
            if sentence.chars().count() < 25 {
                continue;
            }
            let tokens = keywords(sentence);
            let title = keywords(&p.title);
            let overlap = words.intersection(&tokens).count() as i64;
            let title_hits = words.intersection(&title).count() as i64;
            let union = tokens.union(&title).cloned().collect::<BTreeSet<_>>();
            let coverage = words.intersection(&union).count();
            let required = if words.len() <= 3 {
                words.len()
            } else {
                words.len().div_ceil(2)
            };
            let score = 2 * overlap + title_hits;
            if coverage >= required && score > 0 {
                let short = sentence
                    .split_whitespace()
                    .take(20)
                    .collect::<Vec<_>>()
                    .join(" ");
                opts.push((i, short, score, format!("source_{i}_passage_{j}")));
            }
        }
    }
    if opts.is_empty() {
        return None;
    }
    opts.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.3.cmp(&b.3)));
    opts.truncate(16);
    let mut choices = opts.iter().map(|x| (x.3.as_str(), x.2)).collect::<Vec<_>>();
    choices.push(("no_evidence", 0));
    let (id, proof) = select_native(choices).ok()?;
    let (i, txt, _, _) = opts.into_iter().find(|x| x.3 == id)?;
    Some((i, txt, proof))
}

fn attributed_sentence(src: &Source, topic: &BTreeSet<String>) -> Option<String> {
    let mut best = None::<(i64, String)>;
    for (i, p) in src
        .excerpt
        .split_terminator(['.', '!', '?'])
        .take(12)
        .enumerate()
    {
        let p = p.trim();
        let count = p.split_whitespace().count();
        if !(5..=24).contains(&count) {
            continue;
        }
        let words = keywords(p);
        let overlap = topic.intersection(&words).count() as i64;
        let score = 7 * overlap - (i as i64);
        if overlap > 0 && best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((score, p.into()))
        }
    }
    best.map(|(_, s)| s)
}
pub fn answer(q: &str, s: &[Source]) -> Result<(Vec<String>, Value)> {
    let words = keywords(q);
    let direct = s
        .iter()
        .enumerate()
        .find(|(_, src)| keywords(&src.title) == words && !words.is_empty())
        .map(|(i, _)| i);
    if let Some(i) = direct {
        let primary = &s[i];
        let material = keywords(&primary.excerpt);
        let mut parts = vec![];
        let mut related = vec![];
        let first = attributed_sentence(primary, &words)
            .or_else(|| passage(q, std::slice::from_ref(primary)).map(|(_, x, _)| x));
        if let Some(x) = first {
            parts.push(format!(
                "{} : « {} ».",
                primary.title,
                x.trim_end_matches('.')
            ));
            for (j, other) in s.iter().enumerate() {
                if j == i {
                    continue;
                }
                let other_words = keywords(&other.excerpt);
                let other_title = keywords(&other.title);
                let common = material
                    .intersection(&other_words)
                    .filter(|w| !words.contains(*w))
                    .count();
                // Require title relationship and independent overlap beyond the ambiguous
                // keyword. Discard unrelated homonyms rather than inventing a connection.
                if words.intersection(&other_title).count() == 0 || common < 3 {
                    continue;
                }
                if let Some(x) = attributed_sentence(other, &words) {
                    parts.push(format!(
                        "{} : « {} ».",
                        other.title,
                        x.trim_end_matches('.')
                    ));
                    related.push(other.clone());
                }
                if related.len() >= 2 {
                    break;
                }
            }
            if !related.is_empty() {
                let titles = related
                    .iter()
                    .map(|x| x.title.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                parts.push(format!(
                    "On peut donc approfondir {} en distinguant notamment {}.",
                    primary.title, titles
                ));
            }
            parts.push(format!(
                "Sources : {}{}",
                primary.url,
                related
                    .iter()
                    .map(|x| format!(" ; {}", x.url))
                    .collect::<String>()
            ));
            return Ok((
                parts,
                json!({"query":q,"source":primary,"supporting":related,"scope":"extraits attribués, homonymes écartés par recoupement lexical ; pas de vérité scientifique indépendante"}),
            ));
        }
    }
    if let Some((i, quote, proof)) = passage(q, s) {
        let source = &s[i];
        let parts = vec![
            format!("{} : « {} ».", source.title, quote.trim_end_matches('.')),
            format!("Source : {}", source.url),
        ];
        return Ok((
            parts,
            json!({"query":q,"source":source,"selection":proof,"scope":"passage retrouvé ; pas une nouvelle vérité indépendante"}),
        ));
    }
    Ok((
        vec![
            "Je n'ai pas trouvé de passage suffisamment pertinent dans les sources du rhizome."
                .into(),
            "Il faut préciser la question ou rechercher de nouvelles sources.".into(),
        ],
        json!({"query":q,"found":false}),
    ))
}
