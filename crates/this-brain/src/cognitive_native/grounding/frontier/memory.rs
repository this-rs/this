use super::*;
pub(super) fn anaphor(t: &Turn) -> Option<&str> {
    let c=re(r"(?i)^(?:(?:non|oups|en fait|mais|et|pardon|finalement|tout compte fait|désormais|maintenant|plutôt|rectification|au fait|correction|je rectifie|je corrige|en réalité)[,: ]+)+((?:elle|il|lui)\b.+)$").captures(&t.text)?;
    Some(c.get(1)?.as_str())
}

use hypotheses::frames::shift;
pub(super) mod preferences;
pub(super) mod roles;

/// Keep the grammatical argument even when capitalization cannot help.
/// A named participant cannot be replaced by the most recent subject.
fn quantity_actor(t: &Turn) -> Option<&str> {
    if !t.has(&["combien"]) {
        return None;
    }
    let c=re(r"^(?:(?:et |alors |dis moi |maintenant )?([\p{L}]+) (?:a|possede|avait|garde|achete|en a) combien\b|.*\bcombien (?:de |d )?[\p{L} ]+? (?:a|possede|avait|garde) ([\p{L}]+)(?: en tout| maintenant| au total)?$)").captures(&t.n)?;
    let name = c.get(1).or_else(|| c.get(2))?.as_str();
    (!matches!(
        name,
        "il" | "elle"
            | "on"
            | "y"
            | "t"
            | "moi"
            | "lui"
            | "qui"
            | "nous"
            | "en"
            | "j"
            | "ce"
            | "ca"
            | "la"
            | "le"
            | "mon"
            | "ma"
            | "et"
            | "tu"
            | "je"
            | "m"
            | "reste"
            | "plus"
            | "moins"
            | "ajouter"
            | "donner"
            | "partager"
            | "prevoir"
            | "payer"
            | "faire"
    ))
    .then_some(name)
}
fn unknown_actor(t: &Turn, m: &Memory) -> Option<String> {
    let name = quantity_actor(t)?;
    let mut measures = m
        .obs
        .iter()
        .filter(|(_, p, _)| matches!(p.predicate.as_str(), "quantité" | "a" | "possède"))
        .peekable();
    measures.peek()?;
    (!measures.any(|(_, p, _)| labels(m, &p.subject).contains(name))).then(|| cap(name))
}

pub(super) fn where_about(t: &Turn) -> bool {
    t.question
        && t.has(&[
            "ou",
            "quel endroit",
            "retrouve",
            "rangees",
            "situe",
            "trouve",
        ])
        && !t.has(&[
            "ne",
            "nee",
            "nes",
            "nees",
            "habite",
            "habites",
            "vis",
            "vit",
            "travaille",
            "vais",
            "va",
            "aller",
            "vient",
            "part",
            "demenage",
            "pourquoi",
            "avant",
            "hier",
            "ancien",
            "precedent",
            "changé",
            "quand",
            "sinon",
            "si",
            "comment",
            "ou bien",
        ])
}
fn short(t: &Turn) -> bool {
    t.n.split_whitespace().count() <= 6
        && !t.has(&[
            "pas", "ne", "ou", "si", "peut", "pense", "ignore", "elle", "lui", "qui", "je",
            "mesure", "combien", "pourquoi", "comment", "veux", "appelle",
        ])
}
pub(super) fn move_prop(t: &Turn) -> Option<Prop> {
    if t.question
        || !t.has(&[
            "glisse", "glissees", "deplace", "cache", "planque", "remis", "depose", "replace",
            "remets", "remettre", "fourre", "accroche", "suspendu", "installe", "stocke", "laisse",
            "pose", "mis", "range", "rangees", "place", "retrouve", "mets",
        ])
    {
        return None;
    }
    let fixed = re(
        r"(?i)^(?:(?:finalement|en fait|maintenant|ensuite|puis|non|après|depuis|correction|cette fois)[ ,:]+)?(?:j['’]ai (?:glissé|déplacé|planqué|remis|replacé|fourré|accroché|suspendu|installé|stocké|retrouvé)|je (?:glisse|déplace|planque|remets|replace|fourre|accroche|suspends|installe|stocke))\s+",
    );
    let body = fixed.replace(tidy(&t.text), "j’ai mis ");
    let (p, true, _) = assertion(&body, None)? else {
        return None;
    };
    (p.predicate == "lieu").then_some(p)
}

fn mentions(t: &Turn, s: &str) -> bool {
    let key = canonical_subject(s);
    contains_term(&t.n, &key) || !distinctive(t).is_disjoint(&links::terms(&key))
}
pub(super) fn place_request(t: &Turn, m: &Memory) -> bool {
    let places = m
        .obs
        .iter()
        .filter(|(_, p, b)| *b && p.predicate == "lieu")
        .map(|(_, p, _)| p)
        .collect::<Vec<_>>();
    if places.is_empty() {
        return false;
    }
    if where_about(t) {
        return places.iter().any(|p| mentions(t, &p.subject))
            || t.has(&[
                "elle", "il", "elles", "ils", "mis", "mise", "range", "rangee", "pose", "posee",
                "laisse", "laissees", "glisse", "remis", "cache", "retrouve", "les ai", "l ai",
            ]);
    }
    t.question && short(t) && places.iter().any(|p| mentions(t, &p.subject))
}
pub(super) fn distinctive(t: &Turn) -> BTreeSet<String> {
    t.terms
        .iter()
        .filter(|s| {
            !matches!(
                s.as_str(),
                "trouve"
                    | "trouvent"
                    | "retrouve"
                    | "sont"
                    | "puis"
                    | "maintenant"
                    | "pose"
                    | "mise"
                    | "mis"
                    | "range"
                    | "rangee"
                    | "remis"
                    | "laisse"
                    | "glisse"
                    | "cache"
                    | "endroit"
                    | "aussi"
                    | "sais"
                    | "situe"
                    | "retrouver"
                    | "ranger"
                    | "tous"
                    | "bien"
                    | "celle"
                    | "donc"
                    | "parlai"
                    | "voulais"
                    | "parlais"
                    | "veux"
                    | "plutot"
                    | "savoir"
                    | "depuis"
                    | "actuellement"
                    | "finalement"
                    | "pourrai"
                    | "pense"
                    | "suite"
                    | "fait"
                    | "celui"
                    | "serai"
            )
        })
        .cloned()
        .collect()
}
fn topic(t: &Turn) -> Option<&str> {
    if !links::episode(t)
        || t.has(&[
            "ne", "n ai pas", "jamais", "pas", "voudrais", "vais", "crois", "imagine", "peux",
            "peut", "devrais", "cherche", "achete", "besoin", "aimerais",
        ])
    {
        return None;
    }
    let c=re(r"(?i)^(?:je |j['’]|nous |on )(?:(?:ai|viens de|sommes|est|suis|avons) )?(?:(?:en train de|commence à|viens juste de|fini de) )?([\p{L}’-]+ (?:un |une |des |le |la |mon |ma |mes |avec |du |en |au |aux |à |dans |chez |de |pour |ce |cette ).+)$").captures(tidy(&t.text))?;
    let span = c.get(1)?.as_str();
    (span.len() < 160 && !span.contains([',', ';', '!', '?', '.'])).then_some(span)
}
pub(super) fn guard(t: &Turn, records: &[Record]) -> bool {
    if anaphor(t).is_some()
        && !t.question
        && episode::group(&Memory::replay(records), records).len() > 1
    {
        return true;
    }
    if quantity_actor(t).is_some() && unknown_actor(t, &Memory::replay(records)).is_some() {
        return true;
    }
    if roles::guard(t, records) {
        return true;
    }
    if let Some(p) = move_prop(t) {
        let key = canonical_subject(&p.subject);
        return t.has(&[
            "glisse", "deplace", "planque", "remis", "replace", "remets", "fourre", "accroche",
            "suspendu", "installe", "stocke",
        ]) || Memory::replay(records).obs.iter().any(|(_, q, _)| {
            q.predicate == "lieu"
                && canonical_subject(&q.subject) != key
                && contains_term(&canonical_subject(&q.subject), &key)
        });
    }
    if t.question && (where_about(t) || short(t)) {
        let m = Memory::replay(records);
        if place_request(t, &m) {
            let places = m
                .obs
                .iter()
                .filter(|(_, p, b)| *b && p.predicate == "lieu")
                .map(|(_, p, _)| p)
                .collect::<Vec<_>>();
            let exact = places
                .iter()
                .filter(|p| contains_term(&t.n, &canonical_subject(&p.subject)))
                .count();
            return exact == 0 || places.iter().filter(|p| mentions(t, &p.subject)).count() > 1;
        }
    }
    short(t)
        && records
            .iter()
            .rev()
            .take(6)
            .any(|r| matches!(&r.body,Event::Episode{act,..} if act=="grounding_v4_ask"))
}
pub(super) fn expand(v: &View<'_>, ideas: &mut Vec<Idea>) {
    let t = &v.now;
    if let Some(name) = unknown_actor(t, v.memory) {
        ideas.push(Idea::new("mem_unknown", Mode::Abstain, None, 24).slot("actor", name));
        return;
    }
    roles::expand(v, ideas);
    if let Some(p) = move_prop(t) {
        ideas.push(
            Idea::new("mem_move", Mode::Revise, None, 15)
                .slot("variable", "affected")
                .slot("entity", p.subject)
                .slot("place", p.object),
        );
    }
    if short(t)
        && !distinctive(t).is_empty()
        && v.memory
            .obs
            .iter()
            .any(|(_, q, b)| *b && q.predicate == "lieu" && mentions(t, &q.subject))
    {
        // An answer to an open disjunction refines that *same* set. A
        // new observation or a resolution cuts the old write path.
        for (idx, p) in v.prior.iter().enumerate() {
            match p.act.as_str() {
                "grounding_v4_ask" => {
                    if where_about(p) {
                        ideas.push(
                            Idea::new("mem_place", Mode::Read, Some(idx), 16)
                                .slot("variable", "place")
                                .slot("resume", &p.id),
                        );
                    } else if !t.question {
                        if let Some(prop) = move_prop(p) {
                            ideas.push(
                                Idea::new("mem_move", Mode::Revise, Some(idx), 16)
                                    .slot("variable", "affected")
                                    .slot("resume", &p.id)
                                    .slot("entity", prop.subject)
                                    .slot("place", prop.object),
                            );
                        }
                    }
                    break;
                }
                "social_exchange"
                | "social"
                | "social_continue"
                | "grounding_v4_listen"
                | "greeting" => continue,
                _ => break,
            }
        }
    }
    if place_request(t, v.memory) {
        ideas.push(Idea::new("mem_place", Mode::Read, None, 13).slot("variable", "place"));
        ideas.push(Idea::new("mem_no_place", Mode::Abstain, None, 11));
    }
    if let Some(tail) = topic(t) {
        ideas.push(Idea::new("mem_story", Mode::Tell, None, 5).slot("topic", tail));
    }
}

// Salience tokens deliberately lose short words and morphology. They
// cannot establish identity for a write. Require the exact noun head and
// a complete ordered prefix, including qualifiers, even after a detour.
fn refers_to(name: &str, key: &str) -> bool {
    let name = canonical_subject(name);
    !name.is_empty() && (key == name || key.strip_prefix(&name).is_some_and(|s| s.starts_with(' ')))
}

/// A location is a functional relation. Compare only active versions. The
/// new statement can revise a short reference, but not two matching objects.
pub(super) fn bind(v: &View<'_>, i: &Idea) -> Vec<Idea> {
    let affected = i.get("variable") == Some("affected");
    if !affected && i.get("variable") != Some("place") {
        return roles::bind(v, i);
    }
    let wanted = if i.get("resume").is_some() {
        distinctive(&v.now)
    } else if let Some(name) = i.get("entity") {
        links::terms(&canonical_subject(name))
    } else {
        distinctive(&v.now)
    };
    let mut forms = vec![];
    for (id, p, b) in &v.memory.obs {
        if !b || p.predicate != "lieu" {
            continue;
        }
        let key = canonical_subject(&p.subject);
        if affected && !i.get("entity").is_some_and(|name| refers_to(name, &key)) {
            continue;
        }
        let terms = links::terms(&key);
        if !affected
            && wanted.is_empty()
            && !v
                .now
                .has(&["elle", "il", "les", "elles", "ils", "l ai", "les ai"])
            && !v.now.has(&[&key])
        {
            continue;
        }
        let shared = wanted.intersection(&terms).count();
        if !wanted.is_subset(&terms) {
            continue;
        }
        if i.get("resume").is_some() {
            let Some(prompt) = i.origin.map(|idx| &v.prior[idx]) else {
                continue;
            };
            let before = if affected {
                links::terms(&canonical_subject(i.get("entity").unwrap_or_default()))
            } else {
                distinctive(prompt)
            };
            if !before.is_subset(&terms) {
                continue;
            }
        }
        let mut row = i
            .clone()
            .slot("entity", &p.subject)
            .slot("version", id)
            .signal("specificity", 2 * shared as i64)
            .signal("full_name", i64::from(wanted == terms));
        if !affected {
            row = row
                .slot("place", &p.object)
                .slot("answer", normal(&p.object))
        }
        forms.push(row)
    }
    if affected
        && i.origin.is_none()
        && !forms.is_empty()
        && i.get("entity").is_some_and(|s| {
            matches!(
                normal(s).split_whitespace().next(),
                Some("un" | "une" | "des")
            )
        })
    {
        // An indefinite description may introduce another object.
        for r in &mut forms {
            r.kind = "mem_identify";
            r.mode = Mode::Ask;
        }
    }
    if affected && forms.is_empty() && i.origin.is_none() {
        forms.push(i.clone())
    }
    forms
}

/// Reuse the journal's exclusive-slot semantics. A tied reading has no
/// write authority. On replay the same live id must be found in the prefix.
pub(super) fn apply(v: &View<'_>, i: &Idea, p: &mut Plan) -> Option<()> {
    if i.kind != "mem_move" {
        return Some(());
    }
    let declaration = i.origin.map_or(&v.now, |idx| &v.prior[idx]);
    let mut prop = move_prop(declaration)?;
    if let Some(id) = i.get("version") {
        let (_, previous, _) = v.memory.obs.iter().find(|f| f.0 == id)?;
        if !refers_to(&prop.subject, &canonical_subject(&previous.subject)) {
            return None;
        }
        prop.subject = previous.subject.clone();
        if previous == &prop {
            return Some(());
        }
        p.changes.push(Event::Retract {
            target: id.to_string(),
            source: declaration.text.clone(),
        })
    }
    if !prop.valid()
        || i.get("entity") != Some(&prop.subject)
        || i.get("place") != Some(&prop.object)
    {
        return None;
    }
    p.focus = Some(prop.clone());
    p.proof["basis"] = json!("speaker_declaration");
    p.proof["writes"] = json!("bound_location");
    p.changes.push(Event::Observation {
        prop,
        truth: true,
        source: declaration.text.clone(),
    });
    Some(())
}
pub(super) fn render(v: &View<'_>, i: &Idea) -> Option<String> {
    if i.kind.starts_with("mem_choice_") {
        return preferences::render(v, i);
    }
    match i.kind {
        "mem_unknown" => Some(format!("Je n’ai pas de quantité pour {}.", i.get("actor")?)),
        "mem_no_place" => {
            Some("Je n’ai pas d’indication assez précise pour te dire où chercher.".into())
        }
        "mem_place" if i.get("consensus").is_some() => Some(format!(
            "Tu les as tous situés au même endroit, {}.",
            shift(i.get("place")?)
        )),
        "mem_identify" => Some(format!(
            "Tu parles de {} ou d’un autre objet ?",
            shift(i.get("entity")?)
        )),
        "mem_place" | "mem_move" => {
            let subject = i.get("entity")?;
            let verb = if re(r"^(mes|les|tes|des) ").is_match(&normal(subject)) {
                "sont"
            } else {
                "est"
            };
            Some(format!(
                "{} {verb} {}.",
                cap(&shift(subject)),
                shift(i.get("place")?)
            ))
        }
        "mem_story" => {
            let (_, object) = i.get("topic")?.split_once(' ')?;
            let phrase = shift(object);
            if v.now.has(&[
                "commence",
                "commencer",
                "reprends",
                "apprends",
                "decouvre",
                "lance",
            ]) {
                Some("Qu’est-ce qui t’a donné envie de te lancer ?".into())
            } else if v
                .now
                .has(&["prepare", "organise", "prevois", "monte", "planifie"])
            {
                Some(format!("Pour {}, tu as déjà une date en tête ?", phrase))
            } else if v.now.has(&["perdu", "oublie", "egare"]) {
                Some(format!(
                    "Tu te souviens de la dernière fois où tu avais {phrase} ?"
                ))
            } else if v.now.has(&["avec", "dans", "chez", "en", "au"]) {
                Some(format!("Et comment ça se passe {phrase} ?"))
            } else {
                None
            }
        }
        _ => roles::render(v, i),
    }
}
