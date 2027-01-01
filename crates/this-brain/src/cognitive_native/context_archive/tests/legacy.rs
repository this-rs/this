use super::*;

#[test]
fn export_723_keeps_the_complete_prefix_and_preserves_the_modern_head() -> Result<()> {
    let (a, ..) = fixture(500)?;
    let mut source = DurableSession::reopen(&a.records, &a.checkpoint("original", 9)?.head)?;
    let read = source.capsule("")?;
    let other = source.capsule("le capteur ancien")?;
    admit(source.head(), &other)?;
    assert!(source.export_723(&json!(other), "fork", 10).is_err());
    let all = source.export_723(&json!(read), "fork", 10)?;
    assert_eq!(all["omitted"], 0);
    assert_eq!(
        all["projection"]["head"]["records_root"],
        source.head().records_root
    );
    assert_ne!(
        all["projection"]["head"]["index_root"],
        source.head().index_root
    );

    let first = publish(&mut source, "Départ lundi.")?;
    assert!(
        first.receipt["act"]
            .as_str()
            .unwrap()
            .starts_with("grounding_v6_")
    );
    publish(&mut source, "Retour dimanche.")?;
    publish(&mut source, "Merci.")?;
    let edit = publish(&mut source, "On part mardi finalement.")?;
    assert_eq!(
        edit.receipt["world"]["references"]["selected"]["target"],
        first.records[0].digest
    );
    let before = source.projection();
    assert!(source.archive.legacy_goal_start().is_err());
    let current = json!(source.capsule("")?);
    assert!(source.export_723(&json!(read), "fork", 10).is_err());
    let fork = source.export_723(&current, "fork", 10)?;
    assert_eq!(fork["source"], before["head"]);
    assert_eq!(fork["external_effect"], false);
    assert_eq!(fork["omitted"], source.head().version - a.records.len());
    assert_eq!(fork["projection"], all["projection"]);
    assert_eq!(fork["selector"], all["selector"]);
    assert!(fork["projection"].get("records").is_none());
    let head: Head = serde_json::from_value(fork["projection"]["head"].clone()).unwrap();
    let selector: Resume = serde_json::from_value(fork["selector"].clone()).unwrap();
    admit(&head, &selector)?;
    assert!(admit(source.head(), &selector).is_err());
    assert!(admit(&head, &read).is_err());
    let retained = &source.archive.records[..head.version];
    assert_eq!(retained, a.records);
    DurableSession::reopen(retained, &head)?;
    assert!(DurableSession::reopen(&source.archive.records, &head).is_err());
    assert_eq!(source.projection(), before);
    let mut reopened = DurableSession::reopen(&source.archive.records, source.head())?;
    assert!(
        publish(&mut reopened, "Quand est le départ ?")?.receipt["text"]
            .as_str()
            .unwrap()
            .contains("mardi")
    );
    Ok(())
}

#[test]
fn export_723_excludes_every_write_of_a_newly_rendered_project() -> Result<()> {
    let (_, records, _) = fixture(0)?;
    let mut source = DurableSession::migrate(&records, "original", 9)?;
    let delta = publish(&mut source, "Je voudrais fabriquer ma bibliothèque.")?;
    assert!(matches!(
        delta.records.first().unwrap().body,
        Event::Directive { .. }
    ));
    assert!(matches!(
        delta.records.last().unwrap().body,
        Event::Episode {
            rendering: Some(_),
            ..
        }
    ));
    publish(&mut source, "Merci.")?;
    assert!(source.archive.legacy_goal_start().is_err());
    let plan = source.export_723(&json!(source.capsule("")?), "fork", 10)?;
    assert_eq!(plan["projection"]["head"]["version"], records.len());
    assert_eq!(
        plan["projection"]["head"]["archive_head"],
        delta.expected.archive_head
    );
    assert_eq!(plan["omitted"], delta.records.len() + 1);
    DurableSession::reopen(&source.archive.records, source.head())?;
    Ok(())
}

#[test]
fn export_723_refuses_to_invent_a_prefix() -> Result<()> {
    let response = turn(&json!({"text":"Départ lundi.","records":[]}))?;
    let records: Vec<Record> = serde_json::from_value(response["records"].clone()).unwrap();
    let s = DurableSession::migrate(&records, "original", 9)?;
    assert!(s.export_723(&json!(s.capsule("")?), "fork", 10).is_err());
    Ok(())
}

#[cfg(feature = "lab-archive-worker")]
#[test]
fn export_723_validates_scope_epoch_readback_and_pending_state() -> Result<()> {
    let (_, records, _) = fixture(0)?;
    let migrated = worker_call(&json!({
        "action":"migrate","scope":"original","context_epoch":9,"records":records
    }))?;
    let head = &migrated["projection"]["head"];
    let read = worker_call(&json!({"action":"selector","text":""}))?;
    let valid = json!({
        "action":"export_723","scope":"fork","context_epoch":10,
        "head":head,"readback":read["selector"]
    });
    let expected = worker_call(&valid)?;
    assert_eq!(expected["status"], "prefix_723");
    for (field, value) in [
        ("scope", json!("original")),
        ("scope", json!("outside/owner")),
        ("context_epoch", json!(9)),
        ("context_epoch", json!(1u64 << 53)),
        ("head", expected["projection"]["head"].clone()),
        ("readback", expected["selector"].clone()),
    ] {
        let mut bad = valid.clone();
        bad[field] = value;
        assert!(worker_call(&bad).is_err());
    }
    let mut bad = valid.clone();
    bad["readback"]["index"][0]["bucket"]["dependencies"] = json!(["absent"]);
    assert!(worker_call(&bad).is_err());
    let mut bad = valid.clone();
    bad["readback"]["entries"].as_array_mut().unwrap().pop();
    assert!(worker_call(&bad).is_err());
    let staged =
        worker_call(&json!({"action":"stage","text":"Merci","readback":read["selector"]}))?;
    assert!(worker_call(&valid).is_err());
    worker_call(&json!({"action":"rollback","token":staged["token"],"persisted_head":head}))?;
    worker_call(&json!({"action":"open_begin","head":head}))?;
    assert!(worker_call(&valid).is_err());
    worker_call(&json!({"action":"open_batch","records":records}))?;
    worker_call(&json!({"action":"open_finish"}))?;
    assert_eq!(worker_call(&valid)?, expected);
    Ok(())
}
