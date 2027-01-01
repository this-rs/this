use super::*;
use context_archive::DurableSession;

fn say(records: &Value, text: &str) -> Result<Value> {
    let init = turn(&json!({"op":"inspect","records": records}))?;
    turn(&json!({"text": text,"records":records,"actual_graph":init["graph"],"require_graph":true}))
}

#[test]
fn direct_observation_keeps_the_speakers_original_fields() -> Result<()> {
    for (input, message, original) in [
        (
            "J’ai croisé mon voisin.",
            "Tu as croisé ton voisin.",
            "croisé mon voisin",
        ),
        (
            "Ma tante a apporté mes clés à mon frère.",
            "Ta tante a apporté tes clés à ton frère.",
            "apporté mes clés à mon frère",
        ),
    ] {
        let out = say(&json!([]), input)?;
        assert_eq!(out["act"], "observe", "{input} -> {}", out["text"]);
        assert!(
            out["text"].as_str().unwrap().ends_with(message),
            "{}",
            out["text"]
        );
        let records = &out["records"];
        assert_eq!(records[0]["body"]["source"], input);
        assert_eq!(records[0]["body"]["prop"]["object"], original);
        let reopened = turn(&json!({"op":"inspect","records": records}))?;
        assert_eq!(reopened["graph"], out["graph"]);
        assert_eq!(reopened["records"], *records);
    }
    Ok(())
}

#[test]
fn preserve_mentions_names_and_imperatives() {
    for text in [
        "Dis-moi ce que je dois faire de mon manteau",
        "Rends-moi ma montre",
        "le texte « prends ma place »",
        "la phrase 'mon vélo est bleu'",
        "le titre Mon bel été",
        "mes favoris : ma sœur, mon frère",
        "Jules dit que ma valise est prête",
        "moi et maëlle",
        "Monaco",
    ] {
        assert_eq!(possessives(text), text);
    }
    let alias = Prop {
        subject: "toi".into(),
        predicate: "surnom".into(),
        object: "ma puce".into(),
    };
    assert_eq!(observation(&alias, true), alias.phrase(true));
}

#[test]
fn observation_and_project_keep_the_same_owner_in_archive() -> Result<()> {
    let seed = say(&json!([]), "Le capteur ancien est rouge.")?;
    let prefix: Vec<Record> = serde_json::from_value(seed["records"].clone()).unwrap();
    for (input, content) in [
        ("J’ai croisé mon voisin.", "Tu as croisé ton voisin."),
        (
            "Je prépare une soirée pour ma famille.",
            "une soirée pour ta famille",
        ),
    ] {
        let mut archive = DurableSession::migrate(&prefix, "viewpoint", 1)?;
        let staged = archive.stage_turn(input, &archive.capsule("")?)?;
        assert!(
            staged.receipt["text"].as_str().unwrap().contains(content),
            "{}",
            staged.receipt["text"]
        );
        let mut history = prefix.clone();
        history.extend(staged.records);
        let reopened = DurableSession::reopen(&history, &staged.next)?;
        assert_eq!(reopened.projection()["records"], json!(history));
    }
    Ok(())
}

#[test]
fn project_rendering_cannot_rewrite_the_anchored_topic() -> Result<()> {
    let topic = "un album pour ma tante et mon frère";
    let plan = say(&json!([]), &format!("Je prépare {topic}."))?;
    assert_eq!(plan["act"], "project_plan", "{}", plan["text"]);
    assert_eq!(plan["world"]["project"], topic);
    assert_eq!(plan["records"][0]["body"]["directive"]["value"], topic);
    let spoken = "un album pour ta tante et ton frère";
    let current = plan["text"].as_str().unwrap();
    assert!(current.contains(spoken), "{current}");
    let mut records: Vec<Record> = serde_json::from_value(plan["records"].clone()).unwrap();
    let m = Memory::replay(&records);
    let (_, clarification, _, _) = discourse::unresolved("Ah bon ?", &m, None, None);
    assert!(clarification[0].contains(spoken));
    assert!(discourse::memory_parts(&m, &records)[0].contains(spoken));
    let mut last = records.pop().unwrap();
    for (wording, valid) in [
        (current.replace(spoken, topic), true),
        (current.replace("ton frère", "mon frère"), false),
        (current.replace("ta tante", "ma tante"), false),
        (current.replace("ton frère", "ton cousin"), false),
    ] {
        let Event::Episode { output, .. } = &mut last.body else {
            unreachable!()
        };
        output.clone_from(&wording);
        records.push(record(last.seq, last.previous.clone(), last.body.clone())?);
        assert_eq!(verify(&records).is_ok(), valid, "{wording}");
        let archive = DurableSession::migrate(&records, "viewpoint", 1);
        assert_eq!(archive.is_ok(), valid, "{wording}");
        if valid {
            DurableSession::reopen(&records, archive?.head())?;
            let prior = json!(records);
            let resumed = say(&prior, "On commence par quoi ?")?;
            assert_eq!(resumed["world"]["anchor"], plan["world"]["anchor"]);
            assert!(
                resumed["text"].as_str().unwrap().contains(spoken),
                "{}",
                resumed["text"]
            );
            assert_eq!(
                &resumed["records"].as_array().unwrap()[..records.len()],
                prior.as_array().unwrap()
            );
        }
        records.pop();
    }
    Ok(())
}
