//! Lift typed observations into episode variables. An observation can
//! participate only via a verified source, never a generated response.
use super::*;

pub(super) fn adapter(p: &Prop, effects: bool) -> Option<(Kind, String)> {
    let s = &p.object;
    let (kind, value) = match p.predicate.as_str() {
        "pèse" if effects => (Kind::Measure, weight(s)?),
        "lieu" | "habite" => (Kind::Place, s.clone()),
        "nom" if p.subject != "toi" => (Kind::Name, s.clone()),
        "est" if cues::colour(s) == Some(s) => (Kind::Colour, s.clone()),
        "horaire prévu" | "horaire" => (Kind::Clock, agenda::hm(agenda::wall(s)?)),
        "activité" => {
            let m=re(r"(?i)\b(?:en|à) (?:train|bus|tram(?:way)?|taxi|m[ée]tro|v[ée]lo|voiture|pied|avion|bateau|trottinette|moto|car)\b").find(s)?;
            (Kind::Route, m.as_str().into())
        }
        "aime" | "préfère" | "adore" => (Kind::Preference, s.clone()),
        _ => return None,
    };
    Some((kind, value))
}

pub(super) fn bridge(v: &View<'_>, records: &[Record], h: &mut Timeline, effects: bool) {
    for (witness, t) in v.prior.iter().enumerate() {
        if blocked(t) || qualified(t) || t.question {
            continue;
        }
        let Some(end) = records.iter().rposition(|r| r.digest == t.id) else {
            continue;
        };
        let mut seq = records[end].seq;
        for (n, r) in records[..end].iter().rev().take(12).enumerate() {
            if seq != r.seq + 1 {
                break;
            }
            seq = r.seq;
            if matches!(r.body, Event::Retract { .. }) {
                continue;
            }
            let Event::Observation {
                prop,
                truth: true,
                source,
            } = &r.body
            else {
                break;
            };
            let Some((kind, value)) = adapter(prop, effects) else {
                continue;
            };
            // Bind an existing projection to the graph version created
            // by the same transaction. Old detached rows can be read as
            // history, never as targets of a new write.
            if joint_episode(&t.act) {
                if let Some(row) = h.rows.iter_mut().find(|row| {
                    row.witness == witness
                        && row.edge.relation == kind
                        && cues::same(&prop.subject, &row.edge.subject)
                        && normal(&row.edge.value) == normal(&value)
                }) {
                    row.observation = Some(r.digest.clone());
                    row.live &= v
                        .memory
                        .obs
                        .iter()
                        .any(|(id, _, ok)| *ok && *id == r.digest);
                }
                continue;
            }
            let Some(lo) = t.text.find(source) else {
                continue;
            };
            let edge = Edge::new(&prop.subject, kind, &value, [lo, lo + source.len()]);
            if h.rows
                .iter()
                .any(|e| e.witness == witness && e.edge.same_slot(&edge))
            {
                continue;
            }
            let mut row = Entry {
                observation: Some(r.digest.clone()),
                witness,
                key: 32 + n,
                edge,
                live: v
                    .memory
                    .obs
                    .iter()
                    .any(|(id, _, ok)| *ok && *id == r.digest),
            };
            let link = row.link(v);
            if h.rows
                .iter()
                .any(|x| x.edge.replaces.as_ref() == Some(&link))
            {
                row.live = false
            }
            h.rows.push(row)
        }
    }
    h.rows.sort_by_key(|r| std::cmp::Reverse(r.witness));
    // A confirmation creates a new episode but inherits its version.
    // In particular a subsequent edit must retract that same observation.
    for i in 0..h.rows.len() {
        let (before, tail) = h.rows.split_at_mut(i);
        let row = &mut tail[0];
        let Some(link) = &row.edge.replaces else {
            continue;
        };
        if row.observation.is_none() {
            if let Some(previous) = before.iter().find(|r| {
                r.link(v) == *link
                    && r.edge.same_slot(&row.edge)
                    && normal(&r.edge.value) == normal(&row.edge.value)
            }) {
                row.observation.clone_from(&previous.observation)
            }
        }
        if let Some(id) = &row.observation {
            row.live &= v
                .memory
                .obs
                .iter()
                .any(|(version, _, ok)| *ok && version == id);
        }
    }
    // A legacy generic observation of a mass may supersede an episode-only
    // value. Its journal id remains the only authority for any retraction.
    if effects {
        for i in 0..h.rows.len() {
            let (before, tail) = h.rows.split_at_mut(i);
            let row = &mut tail[0];
            if row.edge.relation != Kind::Measure || !row.live || row.observation.is_none() {
                continue;
            }
            for prev in before.iter_mut() {
                if !prev.live
                    || prev.observation.is_some()
                    || prev.witness <= row.witness
                    || !prev.edge.same_slot(&row.edge)
                {
                    continue;
                }
                if row.edge.replaces.is_none() {
                    row.edge.replaces = Some(prev.link(v))
                }
                prev.live = false;
            }
        }
    }
    h.waiting.retain(|p| {
        p.domain
            .iter()
            .any(|b| h.rows.iter().any(|r| r.live && r.link(v) == *b))
    });
}

pub(super) fn time(s: &str) -> Option<String> {
    if !re(r"(?i)\b\d{1,2}\s*(?:h(?:eures?)?|:)\s*\d{0,2}\b|\b(?:midi|minuit)\b").is_match(s) {
        return None;
    }
    agenda::wall(s).map(agenda::hm)
}

pub(super) fn unseen_event(t: &Turn, rows: &[&Entry]) -> bool {
    if rows.iter().any(|e| cues::mentions(t, &e.edge.subject)) {
        return false;
    }
    agenda::event_name(t).is_some_and(|x| !matches!(normal(&x).as_str(), "depart" | "arrivee"))
        || re(r"(?i)\b(?:le|la|mon|ma|notre) (?:avion|navette|ferry|car|bateau)\b")
            .is_match(&t.text)
}
fn actor(x: &str) -> String {
    match normal(x).as_str() {
        "je" | "moi" | "j" => "toi".into(),
        _ => x.to_string(),
    }
}
fn noun(x: &str) -> String {
    if let Some((a, b)) = x.split_once(' ') {
        match normal(a).as_str() {
            "sa" | "une" => return format!("la {b}"),
            "son" | "un" => return format!("le {b}"),
            "ses" => return format!("les {b}"),
            _ => {}
        }
    }
    x.to_owned()
}
pub(super) fn place(s: &str) -> Option<String> {
    let m=re(r"(?i)\b((?:devant|chez|derri[èe]re|sous|dans|sur|au|à la|à l['’]|à c[oô]t[ée] de)\s*(?:(?:le|la|les|du|un|une|ma|mon|notre) )?(?:l['’])?[\p{L}’'-]+)(?: à la place| (?:[àa]|vers) \d| (?:lundi|mardi|mercredi|jeudi|vendredi|samedi|dimanche)|[.,!?]|$)").captures(s)?;
    Some(m[1].trim().into())
}

// Only attest a facet in a clause with a predicate and its arguments.
// A bare value belongs to the binding stage, where zero or many events
// may accept it. All offsets are from the unmodified input.
pub(super) fn facets(t: &Turn, parts: &[fragments::Piece]) -> Vec<Edge> {
    scoped_facets(t, parts, false)
}
pub(super) fn scoped_facets(t: &Turn, parts: &[fragments::Piece], scope: bool) -> Vec<Edge> {
    let mut edges = Vec::<Edge>::new();
    for piece in parts {
        let x = &piece.turn;
        if x.has(&[
            "pas", "jamais", "plus", "sans", "ou", "aucun", "annule", "annulee", "ni", "ignore",
            "exemple", "disait", "m a dit", "dit que",
        ]) {
            continue;
        }
        let raw = tidy(&x.text);
        // Keep the original fragment boundaries. Only remove the discourse
        // particle for matching the assertion within it.
        let s = if scope {
            re(r"(?i)^(?:(?:en fait|finalement|en r[ée]alit[ée]|maintenant|donc|je (?:corrige|rectifie))\s*[:–-]?\s+)").find(raw).map_or(raw,|m| &raw[m.end()..])
        } else {
            raw
        };
        let s = if scope && x.n.starts_with("moi je ") {
            s.split_once(' ').map_or(s, |(_, b)| b)
        } else {
            s
        };
        let span = [piece.lo, piece.hi];
        let mut put = |sub: &str, relation: Kind, value: &str| {
            if sub.is_empty() || sub.len() > 100 || value.is_empty() || value.len() > 90 {
                return;
            }
            edges.push(Edge::new(sub, relation, value, span));
        };
        // One encounter can expose place, date and time together.
        let meeting = x.has(&[
            "on se voit",
            "on se retrouve",
            "on se rejoint",
            "on retrouve",
            "nous nous retrouvons",
            "nous nous rejoignons",
            "retrouvons nous",
            "on se donne rendez vous",
        ]);
        let transport=re(r"(?i)\b((?:mon|ma|le|la|notre|un|une) (?:train|bus|car|vol|avion|ferry|navette|bateau)(?: \d+)?) (?:part|quitte|d[ée]marre|d[ée]colle)").captures(s);
        let topic = transport
            .as_ref()
            .map(|m| &m[1])
            .or(meeting.then_some("le rendez-vous"));
        if meeting && x.has(&["avec"]) {
            continue;
        }
        if let Some(topic) = topic {
            if let Some(time) = time(s) {
                put(topic, Kind::Clock, &time)
            }
            if let Some(day) = cues::day(s) {
                put(topic, Kind::Day, day)
            }
            if let Some(place) = place(s) {
                put(topic, Kind::Place, &place)
            }
            continue;
        }
        if let Some(m)=re(r"(?i)\b((?:une? |l['’]|la |le |ma |mon |notre |cette |ce )[\p{L}’'-]+)(?: [^,.;!?]{0,50})? (?:en|de|date de) ((?:1[0-9]|20)\d{2})$").captures(s){
            let topic=noun(&m[1]);
            put(&topic,Kind::Year,&m[2]);
            if let Some(city)=re(r"\bà ([\p{Lu}][\p{L}’-]+)(?: (?:en|de) \d{4})").captures(s){put(&topic,Kind::EventPlace,&format!("à {}",&city[1]))}
        }
        if let Some(m)=re(r"(?i)\b(?:peindre|repeindre|peins|repeins|colorie|teins|teindre|peint|repeint) ((?:la|le|ma|mon|les|mes|une?) [\p{L}'’-]+) en ([\p{L}]+)").captures(s){
            if let Some(c)=cues::colour(&m[2]){
                let mode = if x.has(&["peindre","repeindre","teindre","vais","compte","prevois","veux"]){
                    Kind::PlannedColour
                } else { Kind::Colour };
                put(&m[1],mode,c)
            }
        }
        if let Some(m)=re(r"(?i)\b(?:m['’]a pr[êe]t[ée]|m['’]a confi[ée]|me pr[êe]te) ((?:son|sa|ses) [\p{L}'’-]+)").captures(s){
            let source=s[..m.get(0).unwrap().start()].trim();
            let person=source.split_whitespace().next_back().unwrap_or("");
            if cues::is_name(person){
                let subject=noun(&m[1]);
                put(&subject,Kind::Owner,person);
                put(&subject,Kind::Holder,"toi");
            }
        }
        if let Some(m) = re(r"^([\p{Lu}][\p{L}’'-]+|moi) (?:au |à la |aux )(\p{L}+)$")
            .captures(s)
            .filter(|_| {
                scope
                    && x.has(&[
                        "chant",
                        "basse",
                        "piano",
                        "guitare",
                        "clavier",
                        "batterie",
                        "violon",
                        "accordeon",
                        "violoncelle",
                        "flute",
                        "trompette",
                        "saxophone",
                        "harpe",
                    ])
            })
        {
            let article = if x.has(&["a la"]) {
                "la"
            } else if x.has(&["aux"]) {
                "les"
            } else {
                "le"
            };
            put(&actor(&m[1]), Kind::Role, &format!("{article} {}", &m[2]))
        }
        if let Some(m)=re(r"^(?i:en fait |maintenant |c['’]est )?([\p{Lu}][\p{L}'’-]+|je|moi) (?:qui )?(?:joue|tiens|tient|est au|est à la|est aux|suis au|suis à la|a pris|a repris|m['’]occupe de|s['’]occupe de|est charg[ée]e? de) (.{2,45})$").captures(s){
            let label=&m[2];
            let locative=x.has(&["a pris","a repris","tient","tiens","est au","est a la","est aux","suis au","suis a la"]);
            let has_domain=x.has(&["chant","basse","piano","guitare","clavier","batterie","violon","accordeon","violoncelle","flute","trompette","saxophone","harpe"]);
            if (!locative || has_domain) && !label.contains(" et ") && !label.contains(" à ") && !label.contains(" pour ") && !label.contains(" en ") {
                put(&actor(&m[1]),Kind::Role,label)
            }
        }
        if let Some(m)=re(r"^(?i:c['’]est )?([\p{Lu}][\p{L}'’-]+|je|moi) (?:qui )?(?:chante|chantes|chante maintenant)$").captures(s){put(&actor(&m[1]),Kind::Role,"le chant")}
        if let Some(m)=re(r"^([\p{Lu}][\p{L}'’-]+|[Mm]amie|[Pp]api|[Pp]apy|[Pp]apa|[Mm]aman|[Mm]on [\p{L}'’-]+|[Mm]a [\p{L}'’-]+) (?:s['’]appelait|se nommait|c['’][ée]tait) ([\p{Lu}][\p{L}'’-]+)$").captures(s){
            put(&m[1],Kind::Name,&m[2])
        }
        if let Some(m)=re(r"(?i)^(?:un|une|ma|mon|le|la|les|mes|notre) [\p{L}'’-]+ (?:supporte|peut porter|peut contenir|peut supporter|p[èe]se|fait) (?:jusqu['’]à )?(\d{1,5}) ?(kg|kilos?|grammes?|g)\b").captures(s){
            let slot=if x.has(&["pese","fait"]){Kind::Measure}else{Kind::Capacity};
            let label=s.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
            if let Some(n)=mass(&m[1],&m[2]){put(&label,slot,&n)}
        }
    }
    if let Some(pair)=re(r"(?i)\b(?:dont |un[e]? (?:de |à )?)(\d{1,5}) ?(kg|kilos?|grammes?|g) et (?:l['’]autre|un[e]?)(?: de| à)? (\d{1,5})(?: ?(kg|kilos?|grammes?|g))?(?:[.!?]|$)").captures(&t.text){
        let second=pair.get(4).map_or(&pair[2],|m|m.as_str());
        if let (Some(a),Some(b))=(mass(&pair[1],&pair[2]),mass(&pair[3],second)){
            for (name,value) in [("le premier",a),("le second",b)]{edges.push(Edge::new(name,Kind::Measure,&value,[pair.get(0).unwrap().start(),pair.get(0).unwrap().end()]))}
        }
    }
    edges
}

pub(super) fn mass(n: &str, u: &str) -> Option<String> {
    let scale = if normal(u).starts_with('k') { 1000 } else { 1 };
    Some(n.parse::<u32>().ok()?.checked_mul(scale)?.to_string())
}

pub(super) fn weight(s: &str) -> Option<String> {
    let c = re(r"(?i)^(\d{1,5})\s*(kg|kilos?|grammes?|g)$").captures(s.trim())?;
    mass(&c[1], &c[2])
}
