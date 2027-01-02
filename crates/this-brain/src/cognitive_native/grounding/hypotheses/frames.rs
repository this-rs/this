//! Extend the existing predicate reader with typed arguments for events,
//! deictic movements, and incomplete corrections. Values are asserted by
//! the speaker. Never store a computed reply, a question or a modal as one.
use super::*;

pub(in crate::cognitive_native::grounding) fn shift(s: &str) -> String {
    re(r"(?i)\b(mon|ma|mes|moi)\b")
        .replace_all(s, |c: &regex::Captures<'_>| match normal(&c[1]).as_str() {
            "ma" => "ta",
            "mon" => "ton",
            "mes" => "tes",
            _ => "toi",
        })
        .into_owned()
}

pub(in crate::cognitive_native) fn phrase(p: &Prop, t: bool) -> Option<String> {
    let s = person(&p.subject);
    let obj = shift(&p.object);
    let neg = if t { "" } else { "ne " };
    let post = if t { "" } else { " pas" };
    let result = match p.predicate.as_str() {
        "naissance" => format!(
            "Lieu de naissance indiqué pour {} : {obj}",
            if p.subject == "toi" {
                "toi"
            } else {
                &p.subject
            }
        ),
        "horaire prévu" | "activité" => format!("{s} {obj}"),
        "quantité" => format!(
            "{} {neg}{}{post} {obj}",
            s,
            if p.subject == "toi" { "as" } else { "a" }
        ),
        "désignation" => format!("{s} {} {obj}", if t { "est" } else { "n’est pas" }),
        "appartient" => format!("{s} {neg}appartient{post} à {obj}"),
        "classement" => format!("{s} {} {obj}", if t { "est" } else { "n’est pas" }),
        _ => return None,
    };
    Some(format!("{result}."))
}

pub(in crate::cognitive_native::grounding) fn statement(p: &Prop, t: bool, m: &Memory) -> String {
    if p.predicate == "naissance" && t {
        if p.subject == "toi" {
            return format!(
                "Tu m’as indiqué {} comme lieu de naissance.",
                p.object.trim_start_matches("à ")
            );
        }
        return format!(
            "Tu m’as indiqué {} comme lieu de naissance de {}.",
            p.object.trim_start_matches("à "),
            display_name(m, &p.subject)
        );
    }
    let mut translated = p.clone();
    if p.subject != "toi" && field(&p.predicate) != "name" && p.predicate != "appartient" {
        translated.subject = display_name(m, &p.subject)
    } else if p.subject != "toi" {
        translated.subject = person(&p.subject)
    }
    translated.object = shift(&p.object);
    translated.phrase(t)
}

pub(super) fn actor(source: &str, focus: Option<&Prop>) -> Option<String> {
    let n = normal(source);
    if matches!(n.as_str(), "je" | "j" | "moi") {
        return Some("toi".into());
    }
    if matches!(n.as_str(), "il" | "elle" | "lui" | "celui ci" | "celle ci") {
        return Some(focus.filter(|p| p.subject != "toi")?.subject.clone());
    }
    valid_subject(source).then(|| source.to_string())
}

pub(super) fn prop(s: &str, p: &str, o: &str) -> Option<Prop> {
    let x = Prop {
        subject: s.into(),
        predicate: p.into(),
        object: tidy(o).into(),
    };
    (x.valid() && !o.contains(['?', ';', ':', '!']) && !s.contains(['?', ';', ':', '!']))
        .then_some(x)
}

const DAYS: [&str; 10] = [
    "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche", "demain", "hier",
    "aujourd",
];
pub(super) fn day(text: &str) -> Option<&'static str> {
    let n = normal(text);
    DAYS.into_iter().find(|d| contains_term(&n, d))
}
pub(super) fn focus_thing(records: &[Record], m: &Memory) -> Option<String> {
    for record in records.iter().rev().take(12) {
        if let Event::Episode {
            input, act, focus, ..
        } = &record.body
        {
            if act == "context_shift" {
                return None;
            }
            if let Some(p) = focus {
                if field(&p.predicate) == "place" && m.obs.iter().any(|(_, v, _)| v == p) {
                    return Some(p.subject.clone());
                }
                if p.predicate == "possède" {
                    return Some(p.object.clone());
                }
            }
            if !question_text(input) && speech_admission::admit(input, false).is_none() {
                if let Some(c)=re(r"(?i)^(?:j['’]ai|je viens de) (?:perdu|perdre|oublié|oublier|égaré|égarer|retrouvé|retrouver) ((?:mon |ma |mes |les |le |la |l['’])[\p{L}-]+)$").captures(tidy(input)){
                    return Some(c[1].to_owned())
                }
            }
        }
    }
    None
}

fn spot(body: &str, records: &[Record], m: &Memory) -> Option<(Prop, bool)> {
    // A movement away from a surface retracts that location, it does not
    // imply any particular destination.
    if let Some(c)=re(r"(?i)^(?:je viens de |j['’]ai |je )(?:sortir|sorti|retirer|retiré|enlever|enlevé|déplacé|déplace) (.+?) (?:du |de |d['’])(.+)$").captures(body){
        let key=canonical_subject(&c[1]);
        let (_,v,_)=m.obs.iter().rev().find(|(_,p,t)|*t&&p.predicate=="lieu"&&canonical_subject(&p.subject)==key&&contains_term(&normal(&p.object),&canonical_subject(&c[2])))?;
        return Some((v.clone(),false))
    }
    let c=re(r"(?i)^(?:(?:ça y est|maintenant|finalement|ensuite),? )?(?:je (?:le |la |les |l['’])(?:mets|pose|range|laisse|dépose)|je (?:l['’]ai|les ai) (?:mis|mise|mises|posés?|posée?s?|laissés?|retrouvé(?:e?s?)|rangé(?:e?s?))|(?:il|elle|ils|elles) (?:est|sont|se trouve|se trouvent)) ((?:à|au|aux|en|sur|sous|dans|derrière|devant|contre|près de|chez|entre) .+)$").captures(body)?;
    let thing = focus_thing(records, m)?;
    Some((prop(&thing, "lieu", &c[1])?, true))
}

fn timing(s: &str, focus: Option<&Prop>) -> Option<Prop> {
    let c=re(r"(?i)^(?:(lundi|mardi|mercredi|jeudi|vendredi|samedi|dimanche|demain|hier|ce (?:soir|matin|midi))[,]? )?(.{1,62}?) (viens|vient|passe|pars|part|arrive|débute|commence|finit|rencontre|retrouve|vais|va|déjeune|dîne|travaille|rentre|reçois|reçoit|joue|prends|prend|visite|a lieu|est prévu[e]?|est fixé[e]?|est reporté[e]?|est décalé[e]?|est|dois|doit|ouvre|ferme|rejoins|rejoint|vois|voit|sors|sort) (.+)$").captures(s)?;
    let subject = actor(&c[2], focus)?;
    if matches!(
        normal(&subject).as_str(),
        "ca" | "cela" | "tout" | "ce" | "c" | "personne" | "rien"
    ) {
        return None;
    }
    let rest = c[4]
        .trim_end_matches(" à la place")
        .trim_end_matches(" finalement")
        .trim();
    if rest.contains(',')
        || has(
            &normal(rest).split_whitespace().collect::<Vec<_>>(),
            &["car", "qui", "mais", "que", "ou", "si", "et"],
        )
    {
        return None;
    }
    let when = c.get(1).map(|d| d.as_str());
    if when.is_none()&&day(rest).is_none()&&!re(r"(?i)\b(?:ce (?:soir|matin|midi|week-end)|à \d{1,2}\s*(?:h|heures?)\s*\d*|le \d+ \p{L}+)\b").is_match(rest){return None}
    let v = normal(&c[3]);
    if matches!(v.as_str(), "commence" | "est" | "a lieu" | "debute")
        && anchors::clock(rest).is_some()
    {
        return None;
    }
    let verb = if subject == "toi" {
        match v.as_str() {
            "arrive" => "arrives",
            "rencontre" => "rencontres",
            "visite" => "visites",
            "retrouve" => "retrouves",
            "vais" => "vas",
            "dejeune" => "déjeunes",
            "dine" => "dînes",
            "joue" => "joues",
            "passe" => "passes",
            "travaille" => "travailles",
            "rentre" => "rentres",
            "commence" => "commences",
            "debute" => "débutes",
            _ => &c[3],
        }
    } else {
        &c[3]
    };
    let val = if let Some(day) = when {
        format!("{verb} {rest} {}", day.to_lowercase())
    } else {
        format!("{verb} {rest}")
    };
    prop(
        &subject,
        if subject == "toi" {
            "activité"
        } else {
            "horaire prévu"
        },
        &val,
    )
}

fn revise_value(s: &str, p: &Prop) -> Option<Prop> {
    let bare = s
        .trim()
        .trim_end_matches(" finalement")
        .trim_end_matches(" en fait")
        .trim();
    let n = normal(bare);
    if n.split_whitespace().count() > 6
        || n.split_whitespace().any(|w| {
            matches!(
                w,
                "est"
                    | "plus"
                    | "pas"
                    | "jamais"
                    | "sans"
                    | "que"
                    | "je"
                    | "tu"
                    | "il"
                    | "elle"
                    | "pour"
                    | "mais"
                    | "ou"
                    | "et"
                    | "ca"
                    | "c"
                    | "on"
                    | "lequel"
                    | "veux"
                    | "soit"
                    | "moi"
                    | "lui"
                    | "merci"
                    | "parle"
            )
        })
    {
        return None;
    }
    let x = match field(&p.predicate) {
        "name" if valid_name(bare) && bare.starts_with(char::is_uppercase) => bare.to_owned(),
        "home" | "birth" if bare.starts_with(char::is_uppercase) && valid_name(bare) => {
            format!("à {bare}")
        }
        "home" | "birth" if re(r"(?i)^(à|au|aux|en) [\p{L} -]+$").is_match(bare) => bare.into(),
        "place"
            if re(r"(?i)^(à|au|aux|en|chez|sur|sous|devant|derrière|dans|près de) .+$")
                .is_match(bare) =>
        {
            bare.into()
        }
        "time" if anchors::clock(bare).is_some() => bare.into(),
        "agenda" if day(bare).is_some() && n.split_whitespace().count() == 1 => {
            let old = day(&p.object)?;
            if old == "aujourd" {
                return None;
            }
            p.object.replace(old, bare)
        }
        "count" if goal_graph::decimal(bare).is_some() => format!(
            "{} {}",
            number(&goal_graph::decimal(bare)?),
            p.object.split_once(' ')?.1
        ),
        "taste" if re(r"(?i)^(?:les?|la|l['’]|un|une|du|des)\b").is_match(bare) => bare.into(),
        _ => return None,
    };
    prop(&p.subject, &p.predicate, &x)
}

fn extend(
    span: &str,
    focus: Option<&Prop>,
    records: &[Record],
    m: &Memory,
) -> Option<(Prop, bool, Value)> {
    let original = tidy(span);
    let adapt=re(r"(?i)^(?:(?:au fait|ensuite|en revanche|par contre|eh bien|et puis|bon|alors|au passage|ah|d['’]accord|en tout cas|d['’]ailleurs|sinon|et|mais|aussi)[ ,:]+)+").replace(original,"");
    let corrected=re(r"(?i)^(?:(?:non|oups|pardon|en fait|plutôt|finalement|correction|petite correction|en réalité|je (?:rectifie|corrige|voulais dire|me suis tromp[ée]e?)|j['’]ai changé d['’]avis|maintenant|désormais|c['’]est plutôt)[,: ]+)+").find(&adapt);
    let body = adapt[corrected.map_or(0, |x| x.end())..].trim();
    if body.is_empty() || question_text(body) || speech_admission::admit(body, false).is_some() {
        return None;
    }
    let normalized = normal(body);
    let w = normalized.split_whitespace().collect::<Vec<_>>();
    if has(
        &w,
        &[
            "peut",
            "pouvais",
            "pouvait",
            "croirais",
            "pourrait",
            "semblerait",
            "probable",
            "savais",
            "dirais",
            "vais-je",
            "jamais",
            "incertain",
            "aurions",
            "seraient",
            "aimerais",
            "parle",
            "dis",
            "pretend",
            "raconte",
            "annonce",
            "selon",
            "apparemment",
            "rapporte",
            "aurait",
            "certains",
            "probablement",
            "environ",
            "espere",
        ],
    ) {
        return None;
    }
    if has(
        &w,
        &[
            "voudrais",
            "croyais",
            "sans",
            "ou",
            "pourrais",
            "aurai",
            "crois",
            "imagine",
            "suppose",
            "pense",
            "serai",
            "devrait",
            "donne",
            "demande",
            "trouve",
            "veux",
            "cherche",
            "faut",
            "confirme",
            "projet",
            "sais",
            "doute",
            "entre",
            "deviendra",
            "disait",
            "pourrait",
            "ouvre",
            "ecris",
            "lance",
            "envoie",
            "annule",
            "ajoute",
            "retire",
            "achete",
            "change",
            "souhaite",
            "espere",
        ],
    ) {
        // Only a complete arithmetic predicate can use a transfer verb.
        return amounts::count(body, m, focus);
    }
    if let Some(a) = amounts::count(body, m, focus) {
        return Some(a);
    }
    if has(&w, &["que", "qu"]) && !has(&w, &["plus", "moins", "prefere"]) {
        return None;
    }
    if let Some((p, t)) = spot(body, records, m) {
        return Some((p, t, json!({"via":"movement"})));
    }
    if let Some(p) = timing(body, focus) {
        return Some((p, true, json!({"via":"dated_event"})));
    }
    if let Some(c) =
        re(r"(?i)^(.+?) (?:suis|est) (?:né|née) ((?:à|au|aux|en) [\p{L}’' -]+)$").captures(body)
    {
        let subject = actor(&c[1], focus)?;
        return Some((
            prop(&subject, "naissance", &c[2])?,
            true,
            json!({"via":"birthplace"}),
        ));
    }
    if let Some(c)=re(r"(?i)^(?:c['’]est |je suis |mon prénom c['’]est |moi c['’]est )([\p{L}-]+(?: [\p{L}-]+)?)$").captures(body){
        if !normalized.starts_with("c est ")&&(!normalized.starts_with("je suis ")||!m.obs.iter().any(|(_,p,t)|*t&&p.subject=="toi"&&p.predicate=="nom"))&&valid_name(&c[1])&&c[1].split_whitespace().all(|n|n.starts_with(char::is_uppercase)){
            return Some((prop("toi","nom",&c[1])?,true,json!({"via":"speaker_introduction"})))
        }
    }
    if let Some(c)=re(r"(?i)^(?:tu peux m['’]appeler|appelle[- ]moi|je pr[ée]f[èe]re (?:que tu m['’]appelles|qu['’]on m['’]appelle)) (?:plutôt |juste |désormais )?(.+)$").captures(body){
        if valid_name(&c[1])&&c[1].starts_with(char::is_uppercase){return Some((prop("toi","surnom",&c[1])?,true,json!({"via":"address_preference"})))}
    }
    if let Some(c) = re(r"(?i)^(.+?) (?:a|possède|poss[èe]de) (un|une) ([\p{L}-]+)$").captures(body)
    {
        if matches!(
            normal(&c[3]).as_str(),
            "chien"
                | "chat"
                | "cheval"
                | "lapin"
                | "hamster"
                | "poisson"
                | "velo"
                | "appartement"
                | "maison"
                | "voiture"
                | "bateau"
                | "moto"
                | "sac"
                | "livre"
                | "ordinateur"
                | "stylo"
                | "cahier"
        ) {
            let owner = actor(&c[1], focus)?;
            let det = if &c[2] == "une" { "la" } else { "le" };
            return Some((
                prop(&format!("{det} {}", &c[3]), "appartient", &owner)?,
                true,
                json!({"via":"owner"}),
            ));
        }
    }
    if let Some(c)=re(r"(?i)^(.+?),\s*(?:(?:en revanche|par contre|moi),?\s*)?(je |j['’])((?:n['’]|ne )?(?:aime|adore|déteste|préfère)(?: pas| plus)?)$").captures(body){
        if let Some((p,t))=predicate(&format!("{}{} {}",&c[2],&c[3],&c[1]),focus){
            return Some((p,t,json!({"via":"fronted_object"})))
        }
    }
    if let Some(c)=re(r"(?i)^(?:j['’]ai |je viens de )(?:rangé|placé|posé|laissé|mis|déposé|caché|retrouvé|retrouver|mettre|poser|ranger) (.+?) ((?:sur|dans|sous|derrière|devant|chez|près de|à côté de) .+)$").captures(body){
        if valid_subject(&c[1]) {
            return Some((prop(&c[1],"lieu",&c[2])?,true,json!({"via":"direct_location"})))
        }
    }
    if let Some(c) =
        re(r"(?i)^(.+?) (?:est|se trouve|se situe) (plus|moins|aussi) ([\p{L}-]+) que (.+)$")
            .captures(body)
    {
        let rhs = actor(&c[4], focus)?;
        let lhs = actor(&c[1], focus)?;
        if let Some(value) = amounts::order(&c[2], &c[3], &rhs) {
            return Some((
                prop(&lhs, "classement", &value)?,
                true,
                json!({"via":"relative_measure"}),
            ));
        }
    }
    if let Some(c)=re(r"(?i)^((?:mon|ma|le|la|son|sa) (?:\p{L}+ )?(?:couleur|plat|fruit|animal|film|livre|sport|chanson|dessert|jeu|boisson|saison|fleur|gâteau|ville|musique|mot|parfum|repas|cadeau|titre|date|jour)(?: (?:favori[e]?|pr[ée]f[ée]r[ée]e?|de [\p{L} -]+))?)\s*(?:,? c['’]est | est | : )(.+)$").captures(body){
        if !c[2].contains([',',';'])&&simple_value(&c[2]) && !normal(&c[1]).starts_with("son ") && !normal(&c[1]).starts_with("sa ") {
            return Some((prop(&c[1],"désignation",&c[2])?,true,json!({"via":"attribute"})))
        }
    }
    if let Some((p, t, _)) = assertion(body, focus) {
        return Some((
            p,
            t,
            json!({"via":"shared_relation","correction":corrected.is_some()}),
        ));
    }
    if corrected.is_some() {
        let old = focus?;
        let source = m.obs.iter().find(|(_, p, t)| *t && p == old)?;
        let p = revise_value(body, old)?;
        return Some((
            p,
            true,
            json!({"via":"slot_completion","dependency":source.0}),
        ));
    }
    None
}

/// A provisional prefix is local. No mutation escapes a failed conjunction.
/// A reference to a fact within the same utterance uses its real journal id.
pub(super) fn declare(
    spans: &[&str],
    records: &[Record],
    m: &Memory,
    allow_shared: bool,
) -> Option<Plan> {
    bound_declaration(spans, records, m, allow_shared, None)
}

pub(in crate::cognitive_native::grounding) fn ambiguous(
    text: &str,
    records: &[Record],
    m: &Memory,
) -> Option<Plan> {
    if !matches!(
        normal(text).split_whitespace().next(),
        Some("il" | "elle" | "lui")
    ) || question_text(text)
    {
        return None;
    }
    let group = episode::group(m, records);
    let options = group
        .iter()
        .map(|p| p.subject.clone())
        .collect::<BTreeSet<_>>();
    if options.len() < 2 {
        return None;
    }
    let (_, choice) = resolve_actors(&options, &[], false)?;
    let choices = group
        .iter()
        .map(|p| m.obs.iter().find(|(_, v, _)| v == *p))
        .collect::<Option<Vec<_>>>()?;
    let projections = group
        .iter()
        .map(|p| {
            let (hypothesis, t, _) = extend(text, Some(p), records, m)?;
            (hypothesis.subject == p.subject).then_some(json!({"proposal":hypothesis,"truth":t}))
        })
        .collect::<Option<Vec<_>>>();
    if projections.is_none() {
        return reserve("ambiguous_subject", "De qui parles-tu ?".into());
    }
    bindings::clarify(
        text,
        m,
        &choices,
        json!({"choice":choice,"projections":projections}),
    )
}

pub(super) fn bound_declaration(
    spans: &[&str],
    records: &[Record],
    m: &Memory,
    allow_shared: bool,
    selected: Option<&Prop>,
) -> Option<Plan> {
    let mut prefix = records.to_vec();
    let mut changes = vec![];
    let mut evidence = vec![];
    let mut focus = selected.cloned().or_else(|| last_focus(records, m));
    let mut parts = vec![];
    let mut extended = false;
    for span in spans {
        let n = normal(span);
        if matches!(
            n.as_str(),
            "merci"
                | "salut"
                | "bonjour"
                | "en fait"
                | "ah"
                | "et toi"
                | "toi"
                | "ok"
                | "bon"
                | "alors"
                | "au fait"
                | "sinon"
                | "pardon"
                | "oups"
                | "en revanche"
                | "par contre"
                | "ca y est"
                | "d accord"
                | "d ailleurs"
        ) {
            continue;
        }
        let live = Memory::replay(&prefix);
        if selected.is_none()
            && matches!(
                n.split_whitespace().next(),
                Some("il" | "elle" | "lui" | "ils" | "elles")
            )
            && episode::group(&live, &prefix)
                .iter()
                .map(|p| &p.subject)
                .collect::<BTreeSet<_>>()
                .len()
                > 1
        {
            return None;
        }
        let (mut p, t, reading) = extend(span, focus.as_ref(), &prefix, &live)?;
        let shared = reading["via"] == "shared_relation";
        extended |= !shared;
        if shared && p.predicate == "a" {
            return None;
        }
        p.subject = actor_for(&p, &live)?;
        let key = normal(&p.subject);
        if let Some((det, rest)) = key.split_once(' ') {
            if matches!(det, "ce" | "cet" | "cette" | "ces" | "le" | "la" | "les") {
                let candidates = live
                    .obs
                    .iter()
                    .map(|(_, v, _)| &v.subject)
                    .filter(|name| canonical_subject(name) == rest)
                    .collect::<BTreeSet<_>>();
                if candidates.len() > 1 {
                    return None;
                }
                if let Some(name) = candidates.first() {
                    extended |= p.subject != **name;
                    p.subject = (*name).clone();
                }
            }
        }
        if p.subject == "toi" && field(&p.predicate) == "name" && !t {
            return None;
        }
        let kind = field(&p.predicate);
        let dependency = reading["dependency"].as_str();
        let exclusive = matches!(
            kind,
            "name"
                | "home"
                | "birth"
                | "place"
                | "attribute"
                | "time"
                | "mass"
                | "price"
                | "length"
        ) || p.predicate == "préfère";
        let revision=kind=="agenda"&&re(r"\b(?:a la place|finalement|plutot|en fait|au lieu|correction|desormais|decalee?|reportee?)\b").is_match(&n);
        let targets = live
            .obs
            .iter()
            .filter(|(id, v, truth)| {
                if normal(&v.subject) != normal(&p.subject) || v.predicate != p.predicate {
                    return false;
                }
                v.id() == p.id()
                    || t && *truth
                        && (exclusive
                            || revision
                                && (p.object.split_whitespace().next()
                                    == v.object.split_whitespace().next()
                                    || p.object.starts_with("est "))
                            || dependency == Some(id)
                            || kind == "count"
                                && amounts::same_unit(
                                    p.object.split_once(' ').map_or("", |x| x.1),
                                    &v.object,
                                ))
            })
            .collect::<Vec<_>>();
        if revision && targets.len() > 1 {
            return None;
        }
        let mut delta = vec![];
        if !matches!(targets.as_slice(),[(_,old,truth)] if *old==p && *truth==t) {
            for (id, _, _) in targets {
                if !records.iter().any(|r| &r.digest == id) {
                    return None;
                }
                delta.push(Event::Retract {
                    target: id.to_owned(),
                    source: span.to_string(),
                });
            }
            delta.push(Event::Observation {
                prop: p.clone(),
                truth: t,
                source: span.to_string(),
            });
        }
        for change in delta {
            let prev = prefix.last().map(|r| r.digest.clone()).unwrap_or_default();
            prefix.push(record(next_seq(&prefix)?, prev, change.clone()).ok()?);
            changes.push(change);
        }
        let basis = if reading["via"] == "inventory_transfer" {
            "computed_from_declared_change"
        } else {
            "speaker_declaration"
        };
        evidence
            .push(json!({"clause":span,"reading":reading,"relation":p,"truth":t,"basis":basis}));
        parts.push(statement(&p, t, &live));
        focus = Some(p);
    }
    if selected.is_none()
        && !extended
        && (!allow_shared || spans.len() == 1 && !normal(spans[0]).starts_with("et "))
    {
        return None;
    }
    answer(
        INFORM,
        parts,
        focus,
        changes,
        json!({"operation":"revise","clauses":evidence}),
    )
}
