//! Offline voice review witness. The operator supplies the policy and the facts.
//! This checks local provenance and logical consequences. There is no actuator.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Component, Path};
use this_brain::resolve::{self, Query, Rule, Theory};
use this_descriptor::module::{ArgSource, MAX_USAGE_STEPS, ModuleDescriptor, UsageDesc, UsageStep};

type Result<T> = std::result::Result<T, String>;
const MAX_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Key {
    id: String,
    revision: u32,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Link {
    path: String,
    sha256: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Hypothesis {
    id: String,
    revision: u32,
    requires: Vec<Key>,
    tests: Vec<String>,
    evidence: Vec<Link>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema: String,
    hypotheses: Vec<Hypothesis>,
}

// Measurement details in the original evidence file are protected by its digest.
// Only these structured fields are interpreted as propositions.
#[derive(Deserialize)]
struct Report {
    id: String,
    revision: u32,
    requires: Vec<Key>,
    facts: Vec<Fact>,
}

#[derive(Deserialize)]
struct Fact {
    test: String,
    pass: bool,
}

fn digest(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut hex = String::with_capacity(64);
    for b in Sha256::digest(bytes) {
        write!(hex, "{b:02x}").unwrap();
    }
    hex
}

fn read(path: &Path) -> Result<Vec<u8>> {
    if !path.is_file() {
        return Err(format!("expected regular file {}", path.display()));
    }
    let mut bytes = vec![];
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("file over 1 MiB".into());
    }
    Ok(bytes)
}

fn valid_name(s: &str) -> bool {
    s.len() <= 40
        && s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

impl Hypothesis {
    fn observations(&self, base: &Path) -> Result<BTreeMap<String, bool>> {
        let mut observed = BTreeMap::new();
        for link in &self.evidence {
            let path = Path::new(&link.path);
            if path
                .components()
                .any(|c| !matches!(c, Component::Normal(_)))
            {
                return Err("non-local evidence path".into());
            }
            let file = base.join(path).canonicalize().map_err(|e| e.to_string())?;
            if !file.starts_with(base) {
                return Err("evidence outside manifest directory".into());
            }
            let bytes = read(&file)?;
            if digest(&bytes) != link.sha256 {
                return Err(format!("evidence SHA-256 mismatch {}", link.path));
            }
            let report: Report = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            if report.id != self.id
                || report.revision != self.revision
                || report.requires != self.requires
            {
                return Err(format!("stale or misbound evidence {}", link.path));
            }
            for fact in report.facts {
                if !self.tests.contains(&fact.test) {
                    return Err(format!("undeclared test {}", fact.test));
                }
                if let Some(old) = observed.insert(fact.test.clone(), fact.pass) {
                    return Err(format!(
                        "{} fact {}",
                        if old == fact.pass {
                            "repeated"
                        } else {
                            "contradictory"
                        },
                        fact.test
                    ));
                }
            }
        }
        Ok(observed)
    }
}

// One checked UsageDesc for the complete, bounded review. Each dependency
// supplies the verdict of an earlier step, never a request to execute code.
fn plan(nodes: &[Hypothesis]) -> Result<(Vec<usize>, UsageDesc)> {
    if nodes.is_empty() || nodes.len() > MAX_USAGE_STEPS {
        return Err("invalid hypothesis count".into());
    }
    let mut versions = BTreeMap::new();
    for h in nodes {
        if !valid_name(&h.id) || h.revision == 0 || versions.insert(&h.id, h.revision).is_some() {
            return Err("invalid or duplicate hypothesis".into());
        }
        if !(1..=32).contains(&h.tests.len())
            || h.tests.iter().any(|s| !valid_name(s))
            || h.tests.iter().collect::<BTreeSet<_>>().len() != h.tests.len()
            || h.evidence.len() > h.tests.len()
        {
            return Err("invalid or repeated tests or too many reports".into());
        }
    }
    for h in nodes {
        let mut seen = BTreeSet::new();
        for dep in &h.requires {
            if versions.get(&dep.id) != Some(&dep.revision) || !seen.insert(&dep.id) {
                return Err(format!("missing, stale or duplicate dependency {}", dep.id));
            }
        }
    }
    let mut order = vec![];
    let mut positions = BTreeMap::new();
    let mut steps = vec![];
    while order.len() < nodes.len() {
        let (index, h) = nodes
            .iter()
            .enumerate()
            .find(|(_, h)| {
                !positions.contains_key(&h.id)
                    && h.requires.iter().all(|d| positions.contains_key(&d.id))
            })
            .ok_or("cyclic dependency")?;
        let mut args =
            BTreeMap::from([("hypothesis".into(), ArgSource::Literal { value: json!(h) })]);
        for (i, d) in h.requires.iter().enumerate() {
            args.insert(
                format!("dep_{i}"),
                ArgSource::Step {
                    index: positions[&d.id],
                    field: "verdict".into(),
                },
            );
        }
        positions.insert(&h.id, order.len());
        order.push(index);
        steps.push(UsageStep {
            tool: "review_voice_hypothesis".into(),
            args,
        });
    }
    let usage = UsageDesc {
        name: "review_voice".into(),
        label: None,
        params: vec![],
        steps,
    };
    let mut module = ModuleDescriptor::new("voice_review", "1.0.0");
    module.usages.push(usage.clone());
    if let Some(issue) = module.check_usages().first() {
        return Err(issue.message.clone());
    }
    Ok((order, usage))
}

fn review(path: &Path) -> Result<Value> {
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    let base = path.parent().ok_or("manifest directory missing")?;
    let bytes = read(&path)?;
    let manifest: Manifest = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if manifest.schema != "iris.voice.qualification/1" {
        return Err("wrong manifest schema".into());
    }
    let nodes = manifest.hypotheses;
    let (order, usage) = plan(&nodes)?;
    let mut theory = Theory::new();
    let mut literals = vec![];
    let mut results = vec![];
    let mut expected = vec![];
    for (i, &index) in order.iter().enumerate() {
        let h = &nodes[index];
        let observed = h.observations(base)?;
        let target = theory.claim(&format!("hypothesis_{i}"))?;
        let mut required = vec![];
        let mut failed = vec![];
        let mut missing = vec![];
        for (j, test) in h.tests.iter().enumerate() {
            let fact = theory.claim(&format!("test_{i}_{j}"))?;
            match observed.get(test) {
                Some(true) => {
                    theory.known(fact)?;
                }
                Some(false) => {
                    theory.known(!fact)?;
                    failed.push(test);
                }
                None => missing.push(test),
            }
            required.push(fact);
        }
        let mut rejected = !failed.is_empty();
        let mut incomplete = !missing.is_empty();
        for arg in usage.steps[i].args.values() {
            if let ArgSource::Step { index, .. } = arg {
                required.push(literals[*index]);
                rejected |= expected[*index] == "ruled_out";
                incomplete |= expected[*index] == "open";
            }
        }
        // Every prerequisite is necessary. Their conjunction is sufficient
        // only for this exact manifest, with no inference about human hearing.
        theory.rule(Rule::when([target]).then(required.iter().copied()))?;
        theory.rule(Rule::when(required).then([target]))?;
        literals.push(target);
        expected.push(if rejected {
            "ruled_out"
        } else if incomplete {
            "open"
        } else {
            "follows"
        });
        results.push(
            json!({"id":h.id,"revision":h.revision,"requires":h.requires,
            "tests":h.tests,"observed":observed,"failed":failed,"missing":missing}),
        );
    }

    let answer = theory.resolve(
        &Query {
            why: literals,
            ..Query::default()
        },
        resolve::Limits::DEFAULT,
    );
    if !answer.matches_theory(&theory) || !answer.known_holds() {
        return Err("theory mismatch or inconsistent premises".into());
    }
    let proof = answer.json(&theory);
    let whys = proof["why"].as_array().ok_or("missing proof")?;
    for (i, row) in results.iter_mut().enumerate() {
        let name = format!("hypothesis_{i}");
        let why = whys
            .iter()
            .find(|w| w["literal"] == name)
            .ok_or("missing verdict")?;
        let decided = expected[i] != "open";
        if why["verdict"] != expected[i]
            || why["proved"] != decided
            || (decided && why["level"] != "certain")
        {
            return Err(format!("unproved or inconsistent verdict {name}"));
        }
        row["literal"] = json!(name);
        row["verdict"] = why["verdict"].clone();
    }
    Ok(
        json!({"schema":"iris.voice.review/1","manifest_sha256":digest(&bytes),
        "scope":"declared_tests_and_dependencies_only","activation":false,
        "usage":usage,"hypotheses":results,"proof":proof}),
    )
}

fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() != 2 {
        eprintln!("usage: voice-qualification MANIFEST.json");
        return std::process::ExitCode::FAILURE;
    }
    match review(Path::new(&args[1])) {
        Ok(v) => {
            println!("{}", serde_json::to_string_pretty(&v).unwrap());
            std::process::ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("voice-qualification: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests;
