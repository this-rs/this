use super::*;
use std::fs;
use std::path::PathBuf;

// One private directory per test, also when Cargo uses a shared target.
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "this-voice-proof-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn save(&self, id: &str, v: Value) -> Value {
        let file = format!("{id}.json");
        let bytes = serde_json::to_vec(&v).unwrap();
        fs::write(self.0.join(&file), &bytes).unwrap();
        json!({"path":file,"sha256":digest(&bytes)})
    }
    fn node(&self, id: &str, deps: &[&str], pass: Option<bool>) -> Value {
        let keys: Vec<_> = deps.iter().map(|d| json!({"id":d,"revision":1})).collect();
        let evidence: Vec<_> = pass
            .into_iter()
            .map(|p| {
                self.save(
                    id,
                    json!({
                        "id":id,"revision":1,"requires":keys,"facts":[{"test":"pcm","pass":p}],
                        "scope":"test fixture"
                    }),
                )
            })
            .collect();
        json!({"id":id,"revision":1,"requires":keys,"tests":["pcm"],"evidence":evidence})
    }
    fn run(&self, nodes: Vec<Value>) -> Result<Value> {
        self.save(
            "manifest",
            json!({"schema":"iris.voice.qualification/1","hypotheses":nodes}),
        );
        review(&self.0.join("manifest.json"))
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn shared_dependency_failure_invalidates_only_dependents() {
    let f = Fixture::new();
    let nodes = vec![
        f.node("voice", &["source", "tract"], Some(true)),
        f.node("source", &["clock"], Some(true)),
        f.node("tract", &["clock"], None),
        f.node("clock", &[], Some(false)),
        f.node("detector", &[], Some(true)),
    ];
    let got = f.run(nodes.clone()).unwrap();
    assert_eq!(got, f.run(nodes).unwrap());
    assert_eq!(got["activation"], false);
    for row in got["hypotheses"].as_array().unwrap() {
        assert_eq!(
            row["verdict"],
            if row["id"] == "detector" {
                "follows"
            } else {
                "ruled_out"
            }
        );
    }
}

#[test]
fn missing_human_test_stays_open_transitively() {
    let f = Fixture::new();
    let mut heard = f.node("listening", &[], Some(true));
    heard["tests"] = json!(["pcm", "human"]);
    let got = f
        .run(vec![heard, f.node("voice", &["listening"], Some(true))])
        .unwrap();
    assert_eq!(got["hypotheses"][0]["missing"], json!(["human"]));
    assert_eq!(got["hypotheses"][1]["verdict"], "open");
    assert_eq!(got["proof"]["why"][0]["proved"], false);
}

#[test]
fn same_digest_for_old_revision_is_stale() {
    let f = Fixture::new();
    let mut bad = f.node("jet", &[], Some(true));
    bad["revision"] = json!(2);
    assert!(f.run(vec![bad]).unwrap_err().contains("misbound"));
}

#[test]
fn requires_match_even_after_simultaneous_dependency_upgrade() {
    let f = Fixture::new();
    let mut voice = f.node("voice", &["jet"], Some(true));
    let jet = f.node("jet", &[], None);
    voice["requires"][0]["revision"] = json!(2);
    assert!(
        f.run(vec![voice.clone(), jet.clone()])
            .unwrap_err()
            .contains("dependency")
    );
    let mut upgraded = jet;
    upgraded["revision"] = json!(2);
    assert!(
        f.run(vec![voice, upgraded])
            .unwrap_err()
            .contains("misbound")
    );
}

#[test]
fn modified_file_and_escaping_path_are_rejected() {
    let f = Fixture::new();
    let mut bad = f.node("jet", &[], Some(true));
    fs::write(f.0.join("jet.json"), b"{}").unwrap();
    assert!(f.run(vec![bad.clone()]).unwrap_err().contains("SHA-256"));
    bad["evidence"][0]["path"] = json!("../jet.json");
    assert!(f.run(vec![bad]).unwrap_err().contains("non-local"));
}

#[test]
fn contradictory_or_undeclared_facts_cannot_be_cherry_picked() {
    let f = Fixture::new();
    for test in ["pcm", "wrong"] {
        let mut bad = f.node("jet", &[], None);
        bad["evidence"] = json!([f.save(
            "acts",
            json!({"id":"jet","revision":1,"requires":[],
            "facts":[{"test":"pcm","pass":true},{"test":test,"pass":false}]})
        )]);
        let error = f.run(vec![bad]).unwrap_err();
        assert!(error.contains(if test == "pcm" {
            "contradictory"
        } else {
            "undeclared"
        }));
    }
}

#[test]
fn a_cycle_never_supplies_a_ground() {
    let f = Fixture::new();
    assert!(
        f.run(vec![
            f.node("jet", &["air"], Some(true)),
            f.node("air", &["jet"], Some(true))
        ])
        .unwrap_err()
        .contains("cyclic")
    );
}

#[test]
fn no_vacuous_test_or_duplicate_identity() {
    let f = Fixture::new();
    let mut h = f.node("air", &[], None);
    assert!(f.run(vec![h.clone(), h.clone()]).is_err());
    h["tests"] = json!([]);
    assert!(f.run(vec![h]).is_err());
}

#[test]
fn all_premises_required_and_no_counterexample_is_lost() {
    let f = Fixture::new();
    let mut voice = f.node("voice", &["source"], Some(true));
    voice["tests"] = json!(["pcm", "reserved"]);
    let source = f.node("source", &[], Some(true));
    for (pass, expected) in [
        (None, "open"),
        (Some(true), "follows"),
        (Some(false), "ruled_out"),
    ] {
        let mut h = voice.clone();
        if let Some(ok) = pass {
            let extra = f.save(
                "additional",
                json!({
                    "id":"voice","revision":1,"requires":voice["requires"],
                    "facts":[{"test":"reserved","pass":ok}]
                }),
            );
            h["evidence"].as_array_mut().unwrap().push(extra);
        }
        let receipt = f.run(vec![h, source.clone()]).unwrap();
        assert_eq!(receipt["hypotheses"][1]["verdict"], expected);
        assert_eq!(receipt["hypotheses"][0]["verdict"], "follows");
    }
}
