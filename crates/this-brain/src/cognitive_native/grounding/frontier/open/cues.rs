//! Relation arguments taken from existing clause spans. A mention, a
//! qualifier and a proposed mutation have different evidential force.
use super::*;

pub(super) fn admitted_body(t: &Turn, admitted: bool) -> Option<String> {
    if admitted {
        return Some(t.text.clone());
    }
    // An attributed tail cannot promote anything in its scope. Only an
    // independently closed sentence *before* that scope can stand alone.
    if !matches!(
        speech_admission::admit(&t.text, t.question),
        Some(speech_admission::Scope::Mention | speech_admission::Scope::Reported)
    ) {
        return None;
    }
    let cut = t.text.find(['«', '“', '"', '‘', '‹', '\u{60}'])?;
    let end = t.text[..cut].rfind(['.', '!', ';', '\n'])?;
    let left = tidy(&t.text[..end]);
    let first = Turn::new(left, "", "");
    if blocked(&first)
        || first.question
        || reference::uncorroborated(&first)
        || left.contains(':')
        || first.has(&[
            "dit",
            "lu",
            "son message",
            "il parait",
            "exemple",
            "dans le texte",
            "imagine",
            "affiche",
            "aurait",
            "peut etre",
        ])
    {
        return None;
    }
    Some(left.to_owned())
}

fn key(x: &str) -> String {
    let s = normal(x);
    s.split_whitespace()
        .filter(|w| {
            !matches!(
                *w,
                "du" | "l"
                    | "les"
                    | "la"
                    | "le"
                    | "d"
                    | "un"
                    | "une"
                    | "de"
                    | "des"
                    | "mon"
                    | "ma"
                    | "mes"
                    | "ton"
                    | "ta"
                    | "tes"
                    | "notre"
                    | "nos"
                    | "son"
                    | "sa"
                    | "ses"
                    | "ce"
                    | "ces"
                    | "cette"
                    | "au"
                    | "aux"
                    | "en"
                    | "chez"
                    | "sur"
                    | "dans"
                    | "a"
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}
fn owner(x: &str) -> Option<u8> {
    match normal(x).split_whitespace().next()? {
        "ma" | "mon" | "mes" => Some(1),
        "notre" | "nos" => Some(2),
        "sa" | "son" | "ses" => Some(3),
        "ta" | "ton" | "tes" => Some(4),
        _ => None,
    }
}
pub(super) fn same(a: &str, b: &str) -> bool {
    if owner(a).zip(owner(b)).is_some_and(|(x, y)| x != y) {
        return false;
    }
    let a = key(a);
    !a.is_empty() && a == key(b)
}
pub(super) fn mentions(t: &Turn, x: &str) -> bool {
    let k = key(x);
    if k.is_empty() {
        return false;
    }
    if let Some(expected) = owner(x) {
        for (i, _) in t.n.match_indices(&k) {
            if let Some(w) = t.n[..i].split_whitespace().next_back() {
                if owner(w).is_some_and(|o| o != expected) {
                    return false;
                }
            }
        }
    }
    if t.has(&[&k]) {
        return true;
    }
    let observed: Vec<_> = t.n.split_whitespace().collect();
    k.split_whitespace().all(|w| {
        observed.iter().any(|a| {
            *a == w || (w.len() >= 4 && a.trim_end_matches('s') == w.trim_end_matches('s'))
        })
    })
}

pub(super) fn repair(t: &Turn) -> bool {
    t.has(&[
        "corrige",
        "correction",
        "rectifie",
        "rectification",
        "erreur",
        "erreur de ma part",
        "pardon",
        "en fait",
        "finalement",
        "plutot",
        "en realite",
        "a la place",
        "au lieu",
        "changement",
        "non",
        "enfin",
        "me suis trompe",
        "me suis trompee",
        "confondu",
        "confonds",
        "remplace",
        "desormais",
        "maintenant",
        "change",
        "rectificatif",
        "inverse",
        "melange",
        "me suis plante",
        "me suis plantee",
        "pas",
        "je voulais dire",
        "apres verification",
        "faux",
        "nouveau",
        "nouvelle",
    ])
}
pub(super) fn unasserted(t: &Turn) -> bool {
    t.question
        || t.text.contains('?')
        || blocked(t)
        || reference::uncorroborated(t)
        || t.has(&[
            "peut etre",
            "probablement",
            "hypothese",
            "sans doute",
            "j imagine",
            "a dit",
            "on dit",
            "j ai lu",
            "d apres",
            "aurait",
            "serait",
            "suppose",
            "selon",
            "imagine",
            "disait",
            "annonce",
            "theorie",
            "hesite",
            "croit",
            "je crois",
            "je pense",
            "convaincu",
            "j ai entendu",
            "il parait",
            "saurais",
            "je voudrais",
            "voudrais",
            "j aimerais",
            "pourrait",
            "pouvoir",
            "je veux",
            "si jamais",
            "annule",
            "ne",
            "n est pas",
        ])
}
pub(super) fn prior_question(t: &Turn) -> bool {
    t.has(&[
        "avant",
        "auparavant",
        "initialement",
        "au debut",
        "au depart",
        "origine",
        "ancien",
        "ancienne",
        "initial",
        "premier",
        "premiere",
        "au tout debut",
        "a la base",
    ])
}
pub(super) fn safe_label(label: &str) -> bool {
    let n = normal(label);
    (1..=5).contains(&n.split_whitespace().count()) && label.len()<=72
        && label.chars().all(|c|c.is_alphabetic()||" ’'-".contains(c))
        && !key(label).is_empty() && !re(r"\b(?:il|elle|elles|ils|tu|je|on|nous|vous|ca|que|qui|qu|pas|rien|comment|quoi|merci|pourquoi|trop|oui|non|mais|ou|et|deja|plutot|avant|suis|semble|jamais|plus|quand)\b").is_match(&n)
}
fn named(x: &str) -> bool {
    x.chars().next().is_some_and(char::is_uppercase)
        && valid_name(x)
        && safe_label(x)
        && !matches!(
            normal(x).as_str(),
            "moi"
                | "lui"
                | "ici"
                | "enfin"
                | "demain"
                | "maintenant"
                | "bonjour"
                | "salut"
                | "alors"
                | "bref"
                | "pardon"
        )
}
pub(super) fn colour(s: &str) -> Option<&str> {
    re(r"(?i)\b(?:bleue?s?|vert(?:e|s|es)?|rouges?|jaunes?|noire?s?|blanc(?:he)?s?|violet(?:te)?s?|rose?s?|gris(?:e|es)?|orange|brune?s?|beiges?|marron|turquoise|bordeaux|dor[ée]e?s?)\b").find(s).map(|m|m.as_str())
}
pub(super) fn day(s: &str) -> Option<&str> {
    re(r"(?i)\b(?:lundi|mardi|mercredi|jeudi|vendredi|samedi|dimanche)\b")
        .find(s)
        .map(|m| m.as_str())
}
pub(super) fn amount(s: &str) -> Option<u32> {
    if s.len() > 6 && s.chars().all(|c| c.is_numeric()) {
        return None;
    }
    if let Ok(n) = s.parse() {
        return Some(n);
    }
    let n = normal(s);
    [
        "zero", "un", "deux", "trois", "quatre", "cinq", "six", "sept", "huit", "neuf", "dix",
        "onze", "douze", "treize", "quatorze", "quinze", "seize", "dix sept", "dix huit",
        "dix neuf", "vingt",
    ]
    .iter()
    .position(|&s| s == n)
    .map(|n| n as u32)
}
fn short(s: &str) -> &str {
    let clean = tidy(s);
    let at=re(r"(?i)\s+(?:en fait|finalement|plut[oô]t|maintenant|désormais|cette fois|au lieu de|[àa] la place(?: de)?)\b").find(clean).map_or(clean.len(),|m|m.start());
    clean[..at].trim()
}

fn material(s: &str) -> bool {
    !matches!(
        normal(s).as_str(),
        "m" | "cm"
            | "km"
            | "kg"
            | "g"
            | "euros"
            | "euro"
            | "h"
            | "heures"
            | "minutes"
            | "litres"
            | "fois"
            | "ans"
            | "jours"
            | "semaines"
            | "mois"
            | "personnes"
            | "places"
            | "points"
            | "de"
            | "pour"
    )
}

// Keep legacy clause evidence when supplied. Scoped composition needs
// the narrower byte interval of each quantity in the original input.
pub(super) fn counts(s: &str, offset: usize, span: Option<[usize; 2]>) -> Vec<Edge> {
    let mut amounts = vec![];
    for c in re(r"(?i)\b(\d{1,5}|deux|trois|quatre|cinq|six|sept|huit|neuf|dix|onze|douze|treize|quatorze|quinze|seize|vingt) ([\p{L}’-]+)\b").captures_iter(s){
            if let Some(n)=amount(&c[1]).filter(|_|material(&c[2])&&safe_label(&c[2])){
                let m=c.get(0).unwrap();
                let span=span.unwrap_or([offset+m.start(),offset+m.end()]);
                amounts.push(Edge::new(&c[2],Kind::Count,&n.to_string(),span));
            }
        }
    amounts
}

pub(super) fn derive(t: &Turn) -> Vec<Edge> {
    let Some(parts) = fragments::pieces(&t.text) else {
        return vec![];
    };
    let mut edges = Vec::new();
    let mut amounts = Vec::new();
    let mut colors = Vec::new();
    for x in &parts {
        let span = [x.lo, x.hi];
        let raw = short(&x.turn.text);
        let s=re(r"(?i)^(?:(?:au fait|bon|en fait|en r[ée]alit[ée]|finalement|plut[oô]t|donc|pardon|non|correction|rectification|cette fois|maintenant)\s*[:–-]?\s+)").replace(raw,"");
        let s = s.trim();
        if s.is_empty()
            || unasserted(&x.turn)
            || x.turn.has(&[
                "pas",
                "jamais",
                "plus",
                "il faut",
                "aucun",
                "normalement",
                "sans doute",
            ])
        {
            continue;
        }

        // Both directions of a naming edge use the same canonical slot.
        if let Some((p, true)) = predicate(s, None) {
            if p.predicate == "nom"
                && p.subject != "toi"
                && named(&p.object)
                && safe_label(&p.subject)
                && re(r"(?i)^(le |la |mon |ma |l['’]|notre )").is_match(&p.subject)
            {
                edges.push(Edge::new(&p.subject, Kind::Name, &p.object, span));
            }
            continue;
        }
        if let Some(c)=re(r"(?i)^(.{1,68}?)\s+(?:c['’]est|c['’][ée]tait|ce sera|est en fait|est d[ée]sormais)\s+(.+)$").captures(s){
            let (a,b)=(c[1].trim(),c[2].trim());
            if safe_label(a) && safe_label(b){
                let noun=re(r"(?i)^(?:le |la |l['’]|mon |ma |notre |ma petite |mon petit )");
                if named(a)&&noun.is_match(b){
                    edges.push(Edge::new(b,Kind::Name,a,span));continue
                }
                if named(b)&&noun.is_match(a){
                    edges.push(Edge::new(a,Kind::Name,b,span));continue
                }
            }
        }
        // Role labels are open vocabulary. Keep both parties separate
        // from their surface order (agent first or object first).
        if let Some(c)=re(r"(?i)^(.{1,55}?)\s+(?:s['’]occupe de|se charge de|s['’]occupe du|se charge du|g[èe]re|prend en charge|est responsable de|supervise|coordonne|organise|assure|pr[ée]pare|r[ée]cup[èe]re|va chercher|doit r[ée]cup[ée]rer|conduit|ram[èe]ne|accompagne)\s+(.+)$").captures(s){
            let who=c[1].trim();let what=c[2].trim();
            if named(who) && safe_label(what) && !what.contains(" à ") {
                edges.push(Edge::new(what,Kind::Duty,who,span));continue
            }
        }
        if let Some(c)=re(r"(?i)^(.{1,58}?)\s+(?:est|sont|se trouve|se trouvent|reste|restent|est rang[ée]e?|sont rang[ée]e?s|est arriv[ée]e?|est pass[ée]e?)\s+((?:chez|sous|dans|devant|derri[èe]re|sur|au fond de|entre|contre|[àa] c[oô]t[ée] de)\s+.+)$").captures(s){
            let (what,where_)=(c[1].trim(),c[2].trim());
            if safe_label(what)&&safe_label(where_)&&!is_name(what)&&!where_.starts_with("dans un ") {
                edges.push(Edge::new(what,Kind::Place,where_,span));continue
            }
        }
        if let Some(c)=re(r"(?i)^(?:j['’]ai|on a|nous avons)\s+(?:mis|pos[ée]|laiss[ée]|rang[ée]|cach[ée]|plac[ée]|d[ée]pos[ée]|retrouv[ée])\s+(.{2,52}?)\s+((?:au|chez|sous|dans|devant|derri[èe]re|sur|entre|contre|[àa] c[oô]t[ée] de)\s+.+)$").captures(s){
            if safe_label(&c[1])&&safe_label(&c[2]){edges.push(Edge::new(&c[1],Kind::Place,&c[2],span));continue}
        }
        // A named destination and its means are distinct arguments.
        if let Some(c)=re(r"(?i)^(?:je vais|je pars|je file|je voyage|je me rends|on va|on part|nous partons) (?:[àa]|pour|vers) ([\p{L}'’-]+) (?:en|par|[àa]) ([\p{L}'’-]+)").captures(s){
            if named(&c[1]) && safe_label(&c[2]){
                let who=if x.turn.has(&["on","nous"]){"vous"}else{"toi"};
                edges.push(Edge::new(who,Kind::Place,&c[1],span));
                edges.push(Edge::new(who,Kind::Route,&c[2],span));continue
            }
        }
        if let Some(c)=re(r"(?i)^(?:c['’]est |voici |voil[àa] |j['’]attends |j['’]ai (?:re[çc]u|pr[ée]par[ée]|achet[ée]|command[ée]) )?((?:le|la|mon|ma|notre|un|une) [\p{L}'’-]+) (?:est |c['’]est )?(?:destin[ée]e? )?pour (?:mon |ma |le |la )?(?:\p{Ll}+ )?(\p{L}[\p{L}’-]*)(?: depuis [^,.;!?]{1,28})?$").captures(s){
            if named(&c[2]) && safe_label(&c[1]){
                edges.push(Edge::new(&c[1],Kind::Recipient,&c[2],span));continue
            }
        }
        // A coordinated set of quantities is one utterance with several
        // independently addressable edges. Do not mix counts with units.
        amounts.extend(counts(s, 0, Some(span)));
        for item in re(r"(?i)\s+(?:et|avec)\s+").split(s) {
            if let Some(tone) = colour(item) {
                let Some(pos) = item.find(tone) else { continue };
                let left = item[..pos].trim_end();
                let left = re(r"(?i)\s+(?:est|sont|sera|seront)$").replace(left, "");
                if let Some(c)=re(r"(?i)\b((?:le |la |l['’]|les |un |une |des |mon |ma |mes |notre |nos )[\p{L}'’-]+)$").captures(&left) {
                    if safe_label(&c[1]) && colour(&c[1]).is_none() && item[pos+tone.len()..].trim().is_empty(){
                        colors.push(Edge::new(&c[1],Kind::Colour,tone,span));
                    }
                }
            }
        }
    }
    if amounts.len() >= 2
        && (t.has(&[
            "commande",
            "achete",
            "achetes",
            "prevois",
            "prevu",
            "on part sur",
            "on prend",
            "commander",
            "preparer",
            "prepare",
            "liste",
            "faut",
            "achetons",
            "prends",
            "il nous faut",
        ]) || t.text.contains(':'))
    {
        edges.extend(amounts)
    }
    if colors.len() >= 2
        || (colors.len() == 1
            && (t.has(&[
                "est", "sont", "sera", "seront", "choisi", "achete", "commande",
            ]) || repair(t)))
    {
        edges.extend(colors)
    }
    if edges.len() > 8
        || edges
            .iter()
            .enumerate()
            .any(|(i, e)| edges[..i].iter().any(|z| e.same_slot(z)))
    {
        return vec![];
    }
    edges
}

/// A label can also be the only typed argument. E.g. a two-column
/// allocation with no verb. No closed vocabulary of subjects is required.
pub(super) fn pairs(t: &Turn) -> Vec<Edge> {
    let mut result = vec![];
    for p in fragments::pieces(&t.text).unwrap_or_default() {
        if unasserted(&p.turn)
            || p.turn.has(&[
                "dit", "message", "annonce", "exemple", "texte", "écrit", "ecrit", "note", "info",
                "citation",
            ])
        {
            continue;
        }
        let s = short(&p.turn.text);
        let scope = [p.lo, p.hi];
        if let Some(c) = re(r"(?i)^([^:]{2,52}?)\s*(?::|=|→)\s*([^:]{1,48})$").captures(s) {
            if safe_label(&c[1])
                && safe_label(&c[2])
                && !p.turn.has(&[
                    "correction",
                    "rectification",
                    "attention",
                    "reponse",
                    "question",
                    "confirme",
                    "voici",
                    "changement",
                ])
            {
                result.push(Edge::new(c[1].trim(), Kind::Property, c[2].trim(), scope))
            }
        }
        // Keep a day without a clock as an independent argument, even
        // when the event type has no calendar lens.
        if let Some(c)=re(r"(?i)^((?:(?:notre|le|la|ma|mon|un|une) )?[\p{L}’-]+(?: [\p{L}’-]+){0,3}?) (?:est |a lieu |aura lieu |est pr[ée]vue? |ce sera |c['’]est |passe [àa] |report[ée]e? [àa] )?(lundi|mardi|mercredi|jeudi|vendredi|samedi|dimanche)$").captures(s){
            if safe_label(&c[1])&&!p.turn.has(&["depart","aller","retour","reunion","rdv","rendez vous","suis","travaille","pars","viens","vois","irais","peut","pour","prends","apres","depuis","ce sera","moi","on","nous","va","non","en fait","est ne"])&&!repair(&p.turn){
                result.push(Edge::new(&c[1],Kind::Day,&c[2],scope));
            }
        }
    }
    result
}

pub(super) fn holder(t: &Turn) -> Option<&str> {
    let c=re(r"(?i)([\p{L}’'-]+) (?:l['’]a|les a) (?:r[ée]cup[ée]r[ée]|gard[ée]|repris|ramass[ée]|emport[ée]|pris|re[çc]u)").captures(&t.text)?;
    let name = c.get(1)?.as_str();
    named(name).then_some(name)
}
pub(super) fn query_kind(t: &Turn) -> Option<Kind> {
    if t.has(&["couleur", "couleurs", "teinte"]) {
        return Some(Kind::Colour);
    }
    if t.has(&[
        "quel jour",
        "quelle date",
        "la date",
        "quand",
        "le jour",
        "pour quel jour",
    ]) {
        return Some(Kind::Day);
    }
    if t.has(&["combien", "nombre", "quantite", "total"]) {
        return Some(Kind::Count);
    }
    if t.has(&["pour qui", "destinataire", "destine", "destinee"]) {
        return Some(Kind::Recipient);
    }
    if t.has(&[
        "chez qui",
        "qui l a",
        "qui les a",
        "qui a garde",
        "qui detient",
        "qui a recupere",
    ]) {
        return Some(Kind::Holder);
    }
    if t.has(&[
        "ou est",
        "ou sont",
        "ou se",
        "ou as",
        "ou j ai",
        "ou ai",
        "c est ou",
        "c etait ou",
        "a quel endroit",
        "quel endroit",
        "quelle ville",
        "destination",
        "ou je",
        "je vais ou",
    ]) || t.n.starts_with("ou ")
    {
        return Some(Kind::Place);
    }
    if t.has(&[
        "comment je",
        "transport",
        "comment tu",
        "comment j y",
        "par quel moyen",
        "je fais comment",
        "quel moyen",
        "en quoi",
    ]) {
        return Some(Kind::Route);
    }
    if t.has(&["nom", "prenom", "appelle", "s appelle", "s appellent"]) {
        return Some(Kind::Name);
    }
    None
}
pub(super) fn replacement(t: &Turn) -> Option<(&str, &str)> {
    let s = tidy(&t.text);
    for pattern in [
        r"(?i)\b(?:remplace|remplac[ée]|change|chang[ée]) (.{1,55}?) (?:par|contre|pour) ([^.,!?;]+)",
        r"(?i)\b(?:pas|plus) ([^.,!?;]+?)[, ]+\s*(?:mais|plut[oô]t|c['’]est) ([^.,!?;]+)",
        r"(?i)\b([^.,!?;]+?) (?:au lieu de|[àa] la place de) ([^.,!?;]+)",
    ] {
        if let Some(c) = re(pattern).captures(s) {
            let mut a = c.get(1)?.as_str().trim();
            let mut b = short(c.get(2)?.as_str());
            if pattern.contains("au lieu") {
                std::mem::swap(&mut a, &mut b)
            }
            if safe_label(a) && safe_label(b) {
                return Some((a, b));
            }
        }
    }
    None
}
pub(super) fn bare(s: &str) -> Option<&str> {
    let s = short(s);
    let prefix = re(
        r"(?i)^(?:(?:non|pardon|finalement|plut[oô]t|correction|rectification|en fait|en r[ée]alit[ée]|alors|donc|ce sera|c['’]est|je voulais dire|j['’]ai pris|je prends|on prend|j['’]ai choisi|on met|je mets|ce serait|on garde|je garde|j['’]opte pour)\b[ :–-]+)+",
    );
    let value = s[prefix.find(s).map_or(0, |m| m.end())..].trim();
    if value.is_empty() || normal(value).split_whitespace().count()>4 || re(r"\b(?:merci|attends|voila|maintenant|bon|bref|enfin|desole|desolee|idem|oui|ca|autre|erreur|finalement|rien|pardon|premier|deuxieme|pour|moi|ok|d accord|ce sera|c est)\b").is_match(&normal(value)){return None}
    (safe_label(value) || amount(value).is_some()).then_some(value)
}
pub(super) fn is_name(s: &str) -> bool {
    named(s) && !s.contains(' ')
}

pub(super) fn unasserted_query(t: &Turn) -> bool {
    t.has(&[
        "tu sais faire",
        "j ai dit",
        "j avais dit",
        "puis je",
        "ne pas",
        "premiere fois",
        "en vrai",
        "appeler",
        "probable",
        "comment faire",
        "conseil",
        "conseilles",
        "suggestion",
        "voudrais",
        "toi",
        "ton",
        "tes",
        "ta",
        "saurais",
        "idees",
        "idee",
        "impression",
        "ce que tu",
        "penses",
        "dois je",
    ])
}
pub(super) fn generic(t: &Turn) -> bool {
    // An underspecified question may borrow the active topic, not an
    // unrelated explicit subject. Closed-class query words do not anchor it.
    t.n.split_whitespace().all(|w| {
        matches!(
            w,
            "quel"
                | "quelle"
                | "quels"
                | "quelles"
                | "en"
                | "au"
                | "de"
                | "du"
                | "a"
                | "d"
                | "s"
                | "l"
                | "ce"
                | "ces"
                | "c"
                | "est"
                | "ca"
                | "elle"
                | "il"
                | "elles"
                | "ils"
                | "on"
                | "le"
                | "la"
                | "les"
                | "qui"
                | "quand"
                | "ou"
                | "comment"
                | "quoi"
                | "qu"
                | "pour"
                | "et"
                | "tu"
                | "as"
                | "je"
                | "moi"
                | "m"
                | "un"
                | "une"
                | "des"
                | "chez"
                | "donc"
                | "alors"
                | "rappelle"
                | "rappelles"
                | "nom"
                | "prenom"
                | "date"
                | "couleur"
                | "jour"
                | "deja"
                | "appelle"
                | "souviens"
                | "bloc"
                | "bloque"
                | "retiens"
                | "exactement"
                | "descends"
                | "va"
                | "moment"
                | "maintenant"
                | "actuellement"
                | "finalement"
                | "final"
                | "avant"
                | "apres"
                | "retrouve"
                | "origine"
                | "base"
        )
    })
}
