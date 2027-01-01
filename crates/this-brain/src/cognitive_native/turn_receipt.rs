//! Pure compare-and-append contract. The host authenticates the scope,
//! stores the opaque token with its OBrain head and publishes atomically.
//! Old journals and their graph projection are never rewritten to opt in.
use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Control {
    scope: String,
    epoch: u64,
    expected: String,
}

pub(super) fn run(input: &Value) -> Result<Value> {
    let op = input["op"].as_str().unwrap_or("turn");
    if op != "turn" {
        if input.get("turn_control").is_some() {
            return Err("précondition réservée aux tours".into());
        }
        return execute(input);
    }
    let prior = input["records"].as_array();
    let start = prior.map_or(0, Vec::len);
    let parent = prior
        .and_then(|r| r.last())
        .and_then(|r| r["digest"].as_str())
        .unwrap_or("");
    let control = input
        .get("turn_control")
        .map(|v| serde_json::from_value::<Control>(v.clone()).map_err(|e| e.to_string()))
        .transpose()?;
    let scope = control.as_ref().map(|c| (&c.scope, c.epoch));
    let token = |head: &str| hash(&("this-conversation-head/1", scope, head));
    if let Some(c) = &control {
        if c.scope.trim().is_empty() || c.scope.len() > 128 || input["require_graph"] != true {
            return Err("tour isolé sans portée ou relecture OBrain".into());
        }
        let expected = if start == 0 {
            String::new()
        } else {
            token(parent)?
        };
        if expected != c.expected {
            return Err("tête de conversation périmée ou étrangère".into());
        }
    }
    let mut response = execute(input)?;
    let records = response["records"].as_array().ok_or("journal absent")?;
    let tail = records.get(start..).ok_or("journal raccourci")?;
    let head = tail
        .last()
        .and_then(|r| r["digest"].as_str())
        .ok_or("tour sans épisode")?;
    let delta = tail
        .iter()
        .map(|r| json!({"kind":r["body"]["kind"],"version":r["seq"],"id":r["digest"]}))
        .collect::<Vec<_>>();
    // The key covers the host's actual request (including permissions and
    // input modality). No inferred or simulated tool receipt is included.
    let key = hash(&("this-turn/1", input))?;
    let proof = hash(&(
        "this-proof/1",
        &response["world"],
        &response["decision"],
        &response["semantic"],
    ))?;
    let receipt = json!({"schema":"this-turn/1","id":key,"journal":VERSION,"prefix":parent,"head":head,
        "next":token(head)?,"scoped":control.is_some(),"projection_checked":input["require_graph"]==true,
        "input_mode":input["input_mode"].as_str().unwrap_or("text"),"effects":delta,
        "proof":{"schema":"this-proof/1","digest":proof},"actor":"local_interlocutor"});
    response["turn_receipt"] = receipt;
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compare_append_retry_and_isolation() {
        let init = turn(&json!({"op":"inspect","records":[]})).unwrap();
        let mut req = json!({"op":"turn","text":"Salut","actual_graph":init["graph"],"records":[],"require_graph":true,
            "turn_control":{"scope":"local-A","epoch":7,"expected":""}});
        let a = turn(&req).unwrap();
        assert_eq!(a, turn(&req).unwrap());
        req["records"] = a["records"].clone();
        req["actual_graph"] = a["graph"].clone();
        assert!(turn(&req).is_err());
        req["turn_control"]["expected"] = a["turn_receipt"]["next"].clone();
        req["text"] = json!("Ça va et toi ?");
        let b = turn(&req).unwrap();
        assert_eq!(b["turn_receipt"]["prefix"], a["turn_receipt"]["head"]);
        assert_eq!(b["turn_receipt"]["effects"].as_array().unwrap().len(), 1);
        for (k, v) in [("scope", json!("local-B")), ("epoch", json!(8))] {
            let mut foreign = req.clone();
            foreign["turn_control"][k] = v;
            assert!(turn(&foreign).is_err());
        }
        req["actual_graph"]["nodes"] = json!([]);
        assert!(turn(&req).is_err());
    }
}
