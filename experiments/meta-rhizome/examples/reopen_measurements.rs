//! Local round-trip of trusted monitor output through #728. This CLI audits
//! history, never grants a live capability or reinstates a withdrawn claim.
use serde_json::{Value, json};
use std::io::Read;
use this_inert_generator::descent::instrument::audit_group;
use this_meta_rhizome::obrain::Archive;

fn main() -> Result<(), String> {
    let mut bytes = vec![];
    std::io::stdin()
        .take(8_388_609)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 8_388_608 {
        return Err("snapshot too large".into());
    }
    let view: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if view["schema"] != "this.monitor/1" {
        return Err("foreign format".into());
    }
    let receipts = view["receipts"].as_array().ok_or("missing receipts")?;
    for trace in view["diagnoses"].as_array().ok_or("missing diagnoses")? {
        if !matches!(
            trace["status"].as_str(),
            Some("Conditional" | "Ambiguous" | "Contradiction")
        ) {
            println!("{}", json!({"id":trace["id"],"skip":trace["status"]}));
            continue;
        }
        let payload = serde_json::to_vec(&trace["journal"]).map_err(|e| e.to_string())?;
        let study =
            serde_json::from_value(trace["journal"]["study"].clone()).map_err(|e| e.to_string())?;
        let mut archive = Archive::temporary()?;
        archive.append(0, &payload)?;
        let (revision, restored) = archive.resume(study)?;
        if archive.reopen(revision)? != payload
            || serde_json::from_slice::<Value>(&restored.checkpoint()?)
                .map_err(|e| e.to_string())?
                != trace["journal"]
        {
            return Err("OBRain changed journal".into());
        }
        let mut links = vec![];
        let mut group = if trace["group"]["accepted"].is_boolean() {
            let id = usize::try_from(trace["id"].as_u64().ok_or("missing id")?)
                .map_err(|e| e.to_string())?;
            Some(audit_group(&view, id, &restored, 10_000_000)?)
        } else {
            None
        };
        let mut support = trace["support"].as_array().ok_or("missing support")?.iter();
        let mut reviews: Vec<_> = trace["forecasts"]
            .as_array()
            .ok_or("missing forecasts")?
            .iter()
            .filter(|f| f["accepted"].is_boolean())
            .collect();
        reviews.sort_by_key(|f| f["review_index"].as_u64());
        let mut reviews = reviews.into_iter();
        for event in trace["journal"]["events"]
            .as_array()
            .ok_or("missing events")?
        {
            let (n, sample) = if let Some(r) = event.get("Acquire") {
                (support.next().ok_or("missing support link")?, &r["sample"])
            } else if let Some(r) = event.get("Review") {
                if let Some(receipts) = group.take() {
                    links.extend(receipts);
                    continue;
                }
                (
                    &reviews.next().ok_or("missing external link")?["receipt"],
                    &r["sample"],
                )
            } else {
                return Err("unexpected live event".into());
            };
            let id =
                usize::try_from(n.as_u64().ok_or("invalid link")?).map_err(|e| e.to_string())?;
            let receipt = receipts.get(id).ok_or("stale index")?;
            if !sample["source"].is_string()
                || receipt["proof"] != sample["source"]
                || sample["value"]
                    .as_str()
                    .ok_or("missing code")?
                    .parse::<i64>()
                    .map_err(|e| e.to_string())?
                    != receipt["reading"]["Ok"]["value"]
                        .as_i64()
                        .ok_or("missing measurement")?
            {
                return Err("detached journal sample".into());
            }
            links.push(id);
        }
        if group.is_some() || reviews.next().is_some() || support.next().is_some() {
            return Err("orphaned link".into());
        }
        println!(
            "{}",
            json!({"id":trace["id"],"revision":revision,"history_links":links,"objective":trace["objective"]})
        );
    }
    Ok(())
}
