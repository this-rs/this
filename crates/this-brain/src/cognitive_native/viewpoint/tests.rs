use super::*;
use context_archive::DurableSession;

fn say(before: &[Record], text: &str) -> Result<Value> {
    let start = turn(&json!({"op":"inspect","records":before}))?;
    let out = turn(
        &json!({"op":"turn","records":before,"text":text,"actual_graph":start["graph"],"require_graph":true}),
    )?;
    assert_eq!(
        &out["records"].as_array().unwrap()[..before.len()],
        json!(before).as_array().unwrap()
    );
    assert!(out["tool_request"].is_null() && out["avatar_request"].is_null());
    Ok(out)
}

fn records(out: &Value) -> Vec<Record> {
    serde_json::from_value(out["records"].clone()).unwrap()
}

fn projected(out: &Value, want: &str) {
    let record = out["records"].as_array().unwrap().last().unwrap();
    assert_eq!(
        record["body"]["rendering"], "speaker_v2",
        "{} -> {}",
        out["act"], out["text"]
    );
    assert_eq!(record["body"]["output"], out["text"]);
    assert!(
        out["text"].as_str().unwrap().contains(want),
        "{}",
        out["text"]
    );
}

#[test]
fn plans_keep_the_original_owner_in_proofs_and_address_the_listener() -> Result<()> {
    for (input, original, spoken) in [
        ("Je prépare mon mariage.", "mon mariage", "ton mariage"),
        (
            "Aide-moi à préparer une soirée pour ma famille.",
            "une soirée pour ma famille",
            "une soirée pour ta famille",
        ),
        ("Je veux organiser mes études.", "mes études", "tes études"),
        (
            "Bonjour, je veux construire un abri pour mon frère et ma sœur.",
            "un abri pour mon frère et ma sœur",
            "un abri pour ton frère et ta sœur",
        ),
    ] {
        let start = say(&[], input)?;
        projected(&start, spoken);
        assert_eq!(start["world"]["project"], original);
        assert_eq!(start["records"][0]["body"]["directive"]["value"], original);
        let mut state = records(&start);
        for prompt in [
            "On commence par quoi ?",
            "Quel était mon objectif ?",
            "Et si on ajoutait ma liste ?",
        ] {
            let out = say(&state, prompt)?;
            projected(&out, spoken);
            assert_eq!(out["world"]["anchor"], start["world"]["anchor"]);
            if prompt.starts_with("Et si") {
                assert!(out["text"].as_str().unwrap().contains("ta liste"));
                assert_eq!(out["world"]["addition"], "ma liste");
            }
            state = records(&out);
        }
        let recall = say(&state, "De quoi parlions-nous ?")?;
        assert!(
            recall["text"].as_str().unwrap().contains(spoken),
            "{}",
            recall["text"]
        );
    }
    Ok(())
}

#[test]
fn coupled_goals_and_budget_followups_use_their_own_bound_topic() -> Result<()> {
    let start = say(
        &[],
        "Je veux préparer ma fête. J’aimerais construire mon vélo.",
    )?;
    projected(&start, "ta fête");
    projected(&start, "ton vélo");
    let recall = say(&records(&start), "Quels étaient mes objectifs ?")?;
    projected(&recall, "ta fête");
    projected(&recall, "ton vélo");
    let start = say(
        &[],
        "Peux-tu m’aider à organiser le mariage de ma sœur avec un budget de 300 euros ?",
    )?;
    projected(&start, "le mariage de ta sœur");
    assert!(!start["text"].as_str().unwrap().contains("ma sœur"));
    let simulation = say(&records(&start), "Et avec 400 euros ?")?;
    projected(&simulation, "le mariage de ta sœur");
    assert_eq!(
        simulation["world"]["continuation"]["simulation"]["absolute_difference"]["numerator"],
        "100"
    );
    let root = say(&[], "Je prépare mon exposition.")?;
    let read = say(&records(&root), "Quelles contraintes ?")?;
    projected(&read, "ton exposition");
    let next = say(&records(&read), "Et ensuite ?")?;
    projected(&next, "ton exposition");
    Ok(())
}

#[test]
fn retain_historical_wording_and_reject_mixed_or_relabelled_recompositions() -> Result<()> {
    let root = say(&[], "Je prépare une soirée pour ma tante et mon voisin.")?;
    let mut state = records(&root);
    let last = state.pop().unwrap();
    let expected = root["text"].as_str().unwrap();
    let old = expected.replace("ta tante et ton voisin", "ma tante et mon voisin");
    assert_ne!(expected, old);
    let v2 = Some(Rendering::SpeakerV2);
    for (tag, text, valid) in [
        (None, old.clone(), true),
        (v2, expected.into(), true),
        (v2, old, false),
        (None, expected.into(), false),
        (v2, expected.replace("ta tante", "ma tante"), false),
        (v2, expected.replace("ton voisin", "ton oncle"), false),
    ] {
        let mut body = last.body.clone();
        let Event::Episode {
            rendering, output, ..
        } = &mut body
        else {
            unreachable!()
        };
        *rendering = tag;
        *output = text;
        state.push(record(last.seq, last.previous.clone(), body)?);
        assert_eq!(verify(&state).is_ok(), valid);
        let archive = DurableSession::migrate(&state, "speaker", 1);
        assert_eq!(archive.is_ok(), valid);
        if valid {
            let restored = DurableSession::reopen(&state, archive?.head())?;
            assert_eq!(restored.projection()["records"], json!(state));
            let out = say(&state, "On commence par quoi ?")?;
            projected(&out, "ta tante et ton voisin");
            assert_eq!(out["world"]["anchor"], root["world"]["anchor"]);
        }
        state.pop();
    }
    Ok(())
}

#[test]
fn project_and_observation_survive_cold_archive_replay() -> Result<()> {
    let mut history = records(&say(&[], "La lampe est bleue.")?);
    let mut archive = DurableSession::migrate(&history, "speaker", 1)?;
    for (text, want) in [
        ("Je prépare mon exposé.", "ton exposé"),
        ("On commence par quoi ?", "ton exposé"),
        ("J’ai croisé mon voisin.", "Tu as croisé ton voisin."),
    ] {
        let delta = archive.stage_turn(text, &archive.capsule("")?)?;
        assert!(
            delta.receipt["text"].as_str().unwrap().contains(want),
            "{}",
            delta.receipt["text"]
        );
        history.extend(delta.records);
        archive = DurableSession::reopen(&history, &delta.next)?;
        assert_eq!(archive.projection()["records"], json!(history));
    }
    Ok(())
}

#[test]
fn preserve_names_negation_quotes_and_explicit_sources() -> Result<()> {
    for raw in [
        "le texte « garde ma place »",
        "le titre Mon bel été",
        "Jules dit que ma valise est prête",
        "Rends-moi ma montre",
        "mon Atelier",
        "moi et maëlle",
        "Monaco",
    ] {
        assert_eq!(topic(raw), raw);
    }
    let unchanged = say(&[], "Je veux préparer une exposition.")?;
    assert!(unchanged["records"][1]["body"].get("rendering").is_none());
    let quoted = say(&[], "Il dit « Je prépare mon mariage. »")?;
    assert_eq!(quoted["act"], "scope_mention");
    assert_eq!(records(&quoted).len(), 1);
    let denied = say(&[], "Je ne veux pas organiser mon mariage.")?;
    assert!(
        !records(&denied)
            .iter()
            .any(|r| matches!(r.body, Event::Directive { .. }))
    );
    for (text, want, literal) in [
        (
            "Ma tante a apporté mes clés à mon frère.",
            "Ta tante a apporté tes clés à ton frère.",
            "apporté mes clés à mon frère",
        ),
        (
            "Ma voisine n’a pas mon livre.",
            "Ta voisine n’a pas ton livre.",
            "mon livre",
        ),
    ] {
        let out = say(&[], text)?;
        assert!(
            out["text"].as_str().unwrap().contains(want),
            "{}",
            out["text"]
        );
        assert_eq!(out["records"][0]["body"]["prop"]["object"], literal);
        assert_eq!(out["records"][0]["body"]["source"], text);
    }
    Ok(())
}

#[test]
fn ambiguous_scope_projects_both_topics_without_choosing_or_writing_either() -> Result<()> {
    let roots = say(
        &[],
        "Je veux préparer ma fête. J’aimerais construire mon vélo.",
    )?;
    let before = records(&roots);
    for prompt in ["Budget de 50 euros.", "Et si on passait à 100 euros ?"] {
        let reply = say(&before, prompt)?;
        projected(&reply, "ta fête ou ton vélo");
        assert_eq!(records(&reply).len(), before.len() + 1);
        assert!(reply["world"]["goal_revision"]["root"].is_null());
        assert!(reply["world"]["continuation"]["root"].is_null());
        let archive = DurableSession::migrate(&records(&reply), "ambiguous", 1)?;
        DurableSession::reopen(&records(&reply), archive.head())?;
    }
    let chosen = say(&before, "Pour le premier, budget 300 euros.")?;
    projected(&chosen, "ta fête");
    assert!(!chosen["text"].as_str().unwrap().contains("ton vélo"));
    assert_eq!(
        chosen["world"]["goal_revision"]["root"],
        roots["world"]["act_dispatch"]["roots"][0]["digest"]
    );
    Ok(())
}

#[test]
fn marker_rejected_without_its_producer_or_a_real_change() -> Result<()> {
    for input in ["Bonjour.", "Je prépare une soirée."] {
        let mut history = records(&say(&[], input)?);
        let mut last = history.pop().unwrap();
        let Event::Episode { rendering, .. } = &mut last.body else {
            unreachable!()
        };
        *rendering = Some(Rendering::SpeakerV2);
        history.push(record(last.seq, last.previous, last.body)?);
        assert!(verify(&history).is_err());
        assert!(DurableSession::migrate(&history, "guard", 1).is_err());
    }
    Ok(())
}

#[test]
fn evidence_keeps_the_same_verdict_and_only_direct_quotation_keeps_first_person() -> Result<()> {
    let stated = say(&[], "J’ai croisé mon voisin.")?;
    let records = records(&stated);
    let focus = context_followup::active_focus(&records).unwrap();
    let memory = Memory::replay(&records);
    let (old_parts, old_proof) = query(&focus, true, &memory)?;
    assert!(old_parts.iter().any(|s| s.contains("mon voisin")));
    let why = say(&records, "Pourquoi ?")?;
    let answer = why["text"].as_str().unwrap();
    assert!(answer.contains("Tu as croisé ton voisin."), "{answer}");
    assert!(!answer.contains("mon voisin"), "{answer}");
    assert_eq!(why["world"]["query"], old_proof);
    let quote = say(&records, "Qu’est-ce que j’ai dit ?")?;
    assert!(
        quote["text"]
            .as_str()
            .unwrap()
            .contains("« J’ai croisé mon voisin »")
    );
    let directive = say(&[], "Parlons de ma randonnée.")?;
    assert!(directive["text"].as_str().unwrap().contains("ta randonnée"));
    assert_eq!(
        directive["records"][0]["body"]["directive"]["value"],
        "ma randonnée"
    );
    Ok(())
}

#[test]
fn explicit_veto_keeps_a_proposed_update_out_of_both_journals() -> Result<()> {
    let stated = say(&[], "Rendez-vous avec Nina lundi à 10 h.")?;
    let old = records(&stated);
    for text in [
        "Le rendez-vous est déplacé à 16 h, mais ne change rien.",
        "Je veux préparer ma réunion, ne modifie rien.",
        "On part demain. Ne corrigez rien !",
        "Je veux préparer ma réunion, mais n’enregistre rien.",
        "Départ mercredi. N'enregistrez rien !",
        "Je veux préparer ma réunion : ne change rien.",
        "Je veux préparer ma réunion – ne change rien.",
        "Je veux préparer ma réunion — ne change rien.",
        "Je veux préparer ma réunion - ne change rien.",
    ] {
        let reply = say(&old, text)?;
        assert_eq!(reply["act"], "scope_declined", "{text}");
        let retained = records(&reply);
        assert_eq!(retained.len(), old.len() + 1);
        assert!(matches!(
            retained.last().unwrap().body,
            Event::Episode { .. }
        ));
        let mut archive = DurableSession::migrate(&old, "veto", 1)?;
        let delta = archive.stage_turn(text, &archive.capsule("")?)?;
        assert_eq!(delta.receipt["act"], reply["act"]);
        assert_eq!(delta.records, &retained[old.len()..]);
        DurableSession::reopen(&retained, &delta.next)?;
        let answer = say(&retained, "À quelle heure est le rendez-vous ?")?;
        assert!(
            answer["text"].as_str().unwrap().contains("10 h"),
            "{}",
            answer["text"]
        );
    }
    for text in [
        "Il dit « Ne change rien. »",
        "Elle a dit « note ceci, mais n’enregistre rien ».",
        "Je n'enregistre rien.",
        "Je prépare mon dossier et je n’enregistre rien.",
        "Elle dit que je dois partir : ne change rien.",
        "Cela ne change rien.",
        "Elle dit que je ne modifie rien.",
    ] {
        assert!(speech_admission::veto(text).is_none(), "{text}");
    }
    Ok(())
}
