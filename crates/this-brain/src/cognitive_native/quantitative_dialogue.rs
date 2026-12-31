//! Runtime admission and realization of the native quantitative lens.
//! A proof concerns declared measurements in a verified local journal prefix;
//! it does not assert real-world measurements or create a new proposition.
use super::*;

fn dimension(r: &Value) -> Option<&'static str> {
    Some(match r["dimension"].as_str()? {
        "Length" => "longueur",
        "Area" => "surface",
        "Volume" => "volume",
        "Velocity" => "vitesse",
        "Temperature" => "température",
        _ => return None,
    })
}
fn target_value<'a>(r: &'a Value, index: usize) -> Option<(&'a str, &'a str)> {
    let source = r["sources"].get(index)?.get(0)?;
    let prop = &source["prop"];
    Some((prop["subject"].as_str()?, prop["object"].as_str()?))
}
fn render(r: &Value) -> Result<(&'static str, Vec<String>)> {
    if r["state"] == "refused" {
        let detail = match r["reason"].as_str() {
            Some("temporal_scope") => "L’état temporel demandé n’est pas établi pour ces mesures.",
            Some("unknown_entity" | "ambiguous_entity" | "ambiguous_referent") => {
                "Je ne peux pas identifier les deux objets sans ambiguïté."
            }
            Some("missing_evidence" | "missing_or_incompatible_dimension") => {
                "Il manque des mesures comparables de même dimension pour les deux objets."
            }
            Some("negative_or_conflicting_evidence" | "conflicting_measurements") => {
                "Les mesures déclarées sont contradictoires ou rétractées."
            }
            Some("unanchored_observation" | "invalid_evidence") => {
                "Je ne retrouve pas la provenance vérifiée d'une mesure."
            }
            _ => "La comparaison ne peut pas être vérifiée dans ce préfixe du rhizome.",
        };
        return Ok(("quantitative_refusal", vec![detail.into()]));
    }
    if r["state"] != "compared" {
        return Err("plan quantitatif invalide".into());
    }
    let dim = dimension(r).ok_or("dimension absente")?;
    let (a, av) = target_value(r, 0).ok_or("mesure gauche absente")?;
    let (b, bv) = target_value(r, 1).ok_or("mesure droite absente")?;
    let relation = match r["operation"].as_str() {
        Some("gt") => "supérieure",
        Some("lt") => "inférieure",
        Some("eq") => "égale",
        _ => return Err("opération inconnue".into()),
    };
    let verdict = r["verdict"].as_str().ok_or("verdict absent")?;
    let p = &r["proof"]["why"][0];
    if p["verdict"] != verdict || !r["proof"]["known_holds"].as_bool().unwrap_or(false) {
        return Err("preuve quantitative incompatible".into());
    }
    let first = match verdict {
        "follows" if p["proved"] == true => {
            format!("Oui. La {dim} déclarée de {a} est {relation} à celle de {b}.")
        }
        "ruled_out" if p["proved"] == true => {
            format!("Non. La comparaison exacte réfute cette relation entre {a} et {b}.")
        }
        "open" => format!("Je ne peux pas établir cet ordre entre {a} et {b} avec ces mesures."),
        _ => return Err("preuve quantitative non admise".into()),
    };
    Ok(("quantitative_compare",vec![first,format!("Mesures déclarées : {a}, {av} ; {b}, {bv}."),"Je compare les unités et les valeurs exactement, à partir de ces observations conservées dans le rhizome.".into()]))
}

fn answer_parts(plan: &Value, explain: bool) -> Result<(&'static str, Vec<String>)> {
    let (act, mut parts) = render(plan)?;
    if explain && act == "quantitative_compare" {
        parts.push(format!("La preuve native indique {}, après admission des unités compatibles ; aucune autre mesure n’est supposée.",plan["verdict"].as_str().ok_or("verdict absent")?));
        return Ok(("quantitative_explain", parts));
    }
    Ok((act, parts))
}

fn active_comparison(records: &[Record]) -> Option<(&Record, &str)> {
    for r in records.iter().rev() {
        match &r.body {
            Event::Episode { act, input, .. } if act == "quantitative_compare" => {
                return Some((r, input));
            }
            Event::Episode { act, .. }
                if matches!(act.as_str(), "quantitative_explain" | "social" | "greeting") =>
            {
                continue;
            }
            Event::Episode { .. }
            | Event::ResearchResult { .. }
            | Event::ResearchRequest { .. }
            | Event::ResearchFailure { .. } => return None,
            _ => {}
        }
    }
    None
}

pub(super) fn plan(
    text: &str,
    isq: bool,
    records: &[Record],
    graph: &Value,
) -> Result<Option<(Value, bool)>> {
    if let Some(p) = quantitative_turn::native_plan(records, graph, text, isq)? {
        return Ok(Some((p, false)));
    }
    if context_core::parse(&normal(text)) != Some(context_core::Operation::Evidence) {
        return Ok(None);
    }
    let Some((r, original)) = active_comparison(records) else {
        return Ok(None);
    };
    let before = records
        .get(..r.seq as usize)
        .ok_or("prefixe quantitatif absent")?;
    let memory = Memory::replay(before);
    let prefix = Rhizome::from_memory(&memory, None).plan(before);
    let (_, q) = discourse::greeting_prefix(original);
    let mut p = quantitative_turn::native_plan_verified(before, &prefix, q, true)?
        .ok_or("comparaison antérieure absente")?;
    p["explanation_anchor"] = json!(r.digest);
    Ok(Some((p, true)))
}

pub(super) fn answer(
    plan: Value,
    explain: bool,
    raw: &str,
    greeting: Option<String>,
    mut records: Vec<Record>,
) -> Result<Value> {
    let (act, mut parts) = answer_parts(&plan, explain)?;
    if let Some(g) = greeting {
        parts.insert(0, g);
    }
    let (selected, decision) = select_native(vec![(act, 1)])?;
    if selected != act {
        return Err("acte quantitatif divergent".into());
    }
    let mut response = compose(act, parts)?;
    let output = response["text"].as_str().ok_or("texte absent")?.to_owned();
    append(
        &mut records,
        Event::Episode {
            input: raw.into(),
            act: act.into(),
            output,
            focus: None,
        },
    )?;
    verify(&records)?;
    let updated = Memory::replay(&records);
    response["world"] = json!({"proof":plan["proof"],"quantitative":plan,"scope":"declared measurements only; no inferred observation or tool permission"});
    response["document"] = Value::Null;
    response["science"] = Value::Null;
    response["decision"] = decision;
    response["language"] =
        intent_model::classify(raw).unwrap_or(json!({"scope":"encodeur appris indisponible"}));
    response["act"] = json!(act);
    response["records"] = json!(records);
    response["graph"] = Rhizome::from_memory(&updated, None).plan(&records);
    response["version"] = json!(VERSION);
    response["self"] = discourse::identity(&updated, &records);
    Ok(response)
}

pub(super) fn verify_episode(
    input: &str,
    output: &str,
    act: &str,
    focus: &Option<Prop>,
    before: &[Record],
) -> Result<()> {
    if focus.is_some() {
        return Err("comparaison devenue fait".into());
    }
    let (greeting, text) = discourse::greeting_prefix(input);
    if act == "quantitative_explain"
        && context_core::parse(&normal(text)) != Some(context_core::Operation::Evidence)
    {
        return Err("explication quantitative non demandée".into());
    }
    if act != "quantitative_explain"
        && !text.ends_with('?')
        && !["est ce", "qui ", "quel", "ou ", "comment ", "pourquoi "]
            .iter()
            .any(|a| normal(text).starts_with(a))
    {
        return Err("comparaison non interrogative".into());
    }
    let (plan, explain) = if act == "quantitative_explain" {
        let (r, original) = active_comparison(before).ok_or("ancre quantitative absente")?;
        let pre = before
            .get(..r.seq as usize)
            .ok_or("prefixe quantitatif absent")?;
        let m = Memory::replay(pre);
        let g = Rhizome::from_memory(&m, None).plan(pre);
        let (_, q) = discourse::greeting_prefix(original);
        (
            quantitative_turn::native_plan_verified(pre, &g, q, true)?
                .ok_or("plan historique absent")?,
            true,
        )
    } else {
        let m = Memory::replay(before);
        let g = Rhizome::from_memory(&m, None).plan(before);
        (
            quantitative_turn::native_plan_verified(before, &g, text, true)?
                .ok_or("plan quantitatif absent")?,
            false,
        )
    };
    let (want, mut parts) = answer_parts(&plan, explain)?;
    if want != act {
        return Err("acte quantitatif non rejouable".into());
    }
    if let Some(g) = greeting {
        parts.insert(0, g);
    }
    let r = compose(act, parts)?;
    if r["text"].as_str() != Some(output) {
        return Err("texte quantitatif divergent".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actual_registered_turn_proves_quantitative_or_refuses_without_fact_mutation() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("quantitative_turn_fixtures.json")).unwrap();
        let mut proofs = 0;
        let mut refusals = 0;
        for c in cases {
            let r=turn(&json!({"op":"turn","text":c["q"],"records":c["records"],"require_graph":true,"actual_graph":c["graph"],"allow_public_research":true})).unwrap();
            let expected = c["expected"].as_str().unwrap();
            if expected == "refused" {
                assert_eq!(r["act"], "quantitative_refusal", "{r}");
                assert_eq!(r["world"]["quantitative"]["state"], "refused");
                refusals += 1;
            } else {
                assert_eq!(r["act"], "quantitative_compare", "{r}");
                assert_eq!(r["world"]["proof"]["why"][0]["verdict"], expected);
                assert_eq!(r["world"]["proof"]["why"][0]["proved"], true);
                proofs += 1;
            }
            assert!(r["tool_request"].is_null() && r["avatar_request"].is_null());
            let prior = c["records"].as_array().unwrap();
            let now = r["records"].as_array().unwrap();
            assert_eq!(now.len(), prior.len() + 1);
            assert_eq!(&now[..prior.len()], &prior[..]);
            assert_eq!(now.last().unwrap()["body"]["kind"], "episode");
            let resumed=turn(&json!({"op":"inspect","records":r["records"],"require_graph":true,"actual_graph":r["graph"]})).unwrap();
            assert_eq!(resumed["records"], r["records"]);
            if expected != "refused" {
                let why=turn(&json!({"op":"turn","text":"Pourquoi ?","records":r["records"],"require_graph":true,"actual_graph":r["graph"]})).unwrap();
                assert_eq!(why["act"], "quantitative_explain", "{why}");
                assert_eq!(why["world"]["proof"]["why"][0]["verdict"], expected);
                assert_eq!(
                    why["world"]["quantitative"]["prefix"],
                    r["world"]["quantitative"]["prefix"]
                );
            }
        }
        assert_eq!((proofs, refusals), (24, 6));
    }
}
