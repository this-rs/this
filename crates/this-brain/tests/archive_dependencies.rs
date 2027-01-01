//! Replay an actual old journal, including its original authenticated index.
//! No application can publish a turn just by supplying a history string.
#![cfg(feature = "lab-archive-worker")]
use serde_json::{Value, json};
use this_brain::lab_turn;

type Result<T> = std::result::Result<T, String>;

fn worker(action: &str, mut req: Value) -> Result<Value> {
    req["op"] = json!("archive_worker");
    req["action"] = json!(action);
    lab_turn(&req)
}

fn reopen(records: &Value, head: &Value) -> Result<()> {
    worker("open_begin", json!({"head":head}))?;
    worker("open_batch", json!({"records":records}))?;
    assert_eq!(worker("open_finish", json!({}))?["head"], *head);
    Ok(())
}

// #730, 1238b394, classic turns 1–3. The second turn replaces an
// observation by pointing at its episode. The third refers to the second.
fn historic() -> Value {
    let source = "65d159cb33e902e40b342525719897de5734cd9f7ace4f2fa2b0d5b5c0a13f0e";
    let episode = "6354fac5d4287fa13c88f055e3d3506b113307ec175978215bac16a9ff8bf858";
    let edit = "0d007638ef388deb01317805a785900387787639aae9167968a3664fbacc5f30";
    let recall = "5e97eed5302967cb160f2d1de91f2b09d3e622f3227310d2cbdc272e5794c571";
    let fact = json!({"subject":"La veste","predicate":"est","object":"rouge"});
    let link = json!({"key":"edge_0","target":edit});
    json!([
        {"seq":0,"previous":"","digest":source,"body":{
            "kind":"observation","prop":fact,"source":"La veste est rouge.","truth":true
        }},
        {"seq":1,"previous":source,"digest":episode,"body":{
            "kind":"episode","act":"observe","focus":fact,"input":"La veste est rouge.",
            "output":"Je conserve ton observation, avec sa provenance. La veste est rouge."
        }},
        {"seq":2,"previous":episode,"digest":edit,"body":{
            "kind":"episode","act":"grounding_v8_revise","focus":null,
            "input":"La veste est bleue.","output":"La veste est bleue.",
            "reading":{"operation":"rel_change","parent":"rel_change",
                "references":{"domain":[],"selected":null,"version":1},
                "projection":{"edges":[{"relation":"colour","subject":"La veste",
                    "value":"bleue","span":[0,18],"withdrawn":false,
                    "replaces":{"key":"edge_0","target":episode}}]}
            }
        }},
        {"seq":3,"previous":edit,"digest":recall,"body":{
            "kind":"episode","act":"grounding_v8_recall","focus":null,
            "input":"De quelle couleur est la veste ?","output":"La veste est bleue.",
            "reading":{"operation":"rel_answer","parent":"rel_lookup",
                "references":{"domain":[link],"selected":link,"version":1},
                "projection":{"edges":[]}
            }
        }}
    ])
}

#[test]
fn historical_relation_closes_over_source_before_and_after_first_publication() -> Result<()> {
    let mut records = historic();
    let m = worker(
        "migrate",
        json!({"scope":"historic","context_epoch":2,"records":records}),
    )?;
    assert_eq!(m["projection"]["records"], records);
    let head = &m["projection"]["head"];
    assert_eq!(
        head["index_root"],
        "9ead7dbbce35433ff7d7fda63f7f3169c4b8d857a639d9578ed8ccc4ce90b911"
    );
    reopen(&records, head)?;
    let text = "Et avant ?";
    let c = worker("selector", json!({"text":text}))?;
    let selector = &c["selector"];
    assert_eq!(selector["entries"][0]["record"], records[0]);
    let mut missing = selector.clone();
    missing["entries"].as_array_mut().unwrap().remove(0);
    assert!(worker("stage", json!({"text":text,"readback":missing})).is_err());

    let request = json!({"text":text,"readback":selector});
    let staged = worker("stage", request.clone())?;
    assert_eq!(staged["expected"], *head);
    assert!(
        staged["receipt"]["text"]
            .as_str()
            .unwrap()
            .contains("rouge")
    );
    worker(
        "rollback",
        json!({"token":staged["token"],"persisted_head":head}),
    )?;
    reopen(&records, head)?;
    let retry = worker("stage", request)?;
    assert_eq!(retry["next"], staged["next"]);
    assert_eq!(retry["records"], staged["records"]);
    let next = &retry["next"];
    worker(
        "commit",
        json!({"token":retry["token"],"published_head":next,
        "readback":retry["readback_selector"]}),
    )?;
    records
        .as_array_mut()
        .unwrap()
        .extend(retry["records"].as_array().unwrap().iter().cloned());
    reopen(&records, next)?;
    let c = worker("selector", json!({"text":"Et maintenant ?"}))?;
    let front = c["selector"]["index"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["bucket"]["key"] == "experience/frontier")
        .unwrap();
    assert!(
        front["bucket"]["dependencies"]
            .as_array()
            .unwrap()
            .iter()
            .any(|k| k == "knowledge/la veste")
    );
    Ok(())
}
