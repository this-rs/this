//! Exploratory, after the primary result. Never invoked by selection.
use super::*;

pub(super) fn run(root: &Path, b: &Bank) -> Result<(), String> {
    let text = fs::read_to_string(root.join("runs.jsonl")).map_err(err)?;
    let rows: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).map_err(err))
        .collect::<Result<_, _>>()?;
    let primary = analysis::summarize(&rows)?;
    let mut matrix = BTreeMap::new();
    let mut changes = String::new();
    for omit in NAMES {
        let donors = sources(root, b, Some(omit))?;
        let credit = TransferCredit::from_peer_domains(&donors.iter().collect::<Vec<_>>())?;
        let mut batch = rows.clone();
        for row in &mut batch {
            if row["arm"] != "peers" {
                continue;
            }
            let case = row["case"].as_u64().ok_or("missing index")? as usize;
            let t = Trial::target(
                "peers",
                case,
                row["reverse"].as_bool().ok_or("missing order")?,
            );
            let s = t.study(b);
            let mut j = Journal::new(s.clone())?;
            t.search(b, &mut j, Some(&credit), 6)?;
            let alt = t.finish(b, &mut j)?;
            let checkpoint = j.checkpoint()?;
            if Journal::restore_with_credit(s, &checkpoint, &credit)?.checkpoint()? != checkpoint {
                return Err("unreplayable control".into());
            }
            changes.push_str(&format!("{}\n", json!({"without":omit,"result":alt})));
            *row = alt;
        }
        let revised = analysis::summarize(&batch)?;
        let mut engines = BTreeMap::new();
        for domain in NAMES {
            let before = &primary["engines"][domain]["peers"];
            let after = &revised["engines"][domain]["peers"];
            engines.insert(
                domain,
                json!({"search":[before["search"],after["search"]],
        "qualified":[before["class"]["valid"],after["class"]["valid"]],
        "novel":[before["novel"]["valid"],after["novel"]["valid"]]}),
            );
        }
        let changed = rows
            .iter()
            .zip(&batch)
            .filter(|(x, y)| x["plan"] != y["plan"])
            .count();
        matrix.insert(
            omit,
            json!({"donors":donors.len(),"changed_plans":changed,"engines":engines,
      "control":revised["arms"]["peers"]}),
        );
    }
    fs::write(root.join("ablation.jsonl"), changes).map_err(err)?;
    let mut costs = BTreeMap::new();
    for domain in NAMES {
        let mut profile = [[0usize; 3]; 3];
        for a in rows.iter().filter(|x| x["arm"] == "local") {
            let peer = rows
                .iter()
                .find(|x| {
                    x["arm"] == "peers" && x["case"] == a["case"] && x["reverse"] == a["reverse"]
                })
                .ok_or("missing peer")?;
            let (l, r) = (&a["outcomes"][domain], &peer["outcomes"][domain]);
            let diff = |k: &str| -> Result<usize, String> {
                let v = |o: &Value| {
                    o[k].as_i64()
                        .or_else(|| o[k].as_bool().map(i64::from))
                        .ok_or_else(|| "missing score".to_string())
                };
                Ok((1 + (v(r)? - v(l)?).signum()) as usize)
            };
            profile[diff("search")?][diff("qualified")?] += 1;
        }
        costs.insert(domain, profile);
    }
    save(
        &root.join("ablation.json"),
        &json!({"without":matrix,"search_by_qualification":costs}),
    )
}
