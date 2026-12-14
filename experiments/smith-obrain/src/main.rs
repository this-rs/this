mod evidence;
use async_trait::async_trait;
use evidence::{Publication, params};
use obrain::ObrainDB;
use serde_json::{Value as Json, json};
use std::{
    cell::{Cell, RefCell},
    path::Path,
    rc::Rc,
};
use this_harness::{
    Cancel, Delta, Failure, Finish, Harness, Limits, Reply, Request, ToolCall, Transport,
    exact_smith::{SmithEvidenceSink, SmithStorageError, SmithTool, SmithWitness, TOOL},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

type Recorded = (String, Publication);
struct Sink(ObrainDB, RefCell<Vec<Recorded>>, Cell<usize>);
#[async_trait(?Send)]
impl SmithEvidenceSink for Sink {
    async fn record_verified(
        &self,
        witness: &SmithWitness,
        cancel: &Cancel,
    ) -> std::result::Result<(), SmithStorageError> {
        self.2.set(self.2.get() + 1);
        let write = || -> Result<()> {
            let proof = Publication::from_verified(witness)?;
            if cancel.is_cancelled() {
                return Err("cancelled before write".into());
            }
            proof.inventory(&self.0, true)?;
            self.1
                .borrow_mut()
                .push((witness.witness_id.clone(), proof));
            Ok(())
        };
        write().map_err(|e| {
            eprintln!("{e}");
            SmithStorageError
        })
    }
}
struct Script(Json, &'static str, Cell<usize>);
#[async_trait(?Send)]
impl Transport for Script {
    async fn stream(
        &self,
        r: &Request,
        _: &Cancel,
        emit: Delta,
    ) -> std::result::Result<Reply, Failure> {
        let n = self.2.get();
        self.2.set(n + 1);
        assert!(r.tools().iter().any(|t| t.name == TOOL));
        if n.is_multiple_of(2) {
            return Ok(Reply {
                finish: Finish::Tools,
                calls: vec![ToolCall {
                    id: format!("smith-pilot-{n}"),
                    name: TOOL.into(),
                    arguments: self.0.clone(),
                }],
                ..Reply::default()
            });
        }
        let m = r.openai_messages();
        let data = m
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .find(|m| m["role"] == "tool")
            .unwrap()["content"]
            .as_str()
            .unwrap();
        assert!(data.contains(self.1), "{data}");
        if self.1 != "Witness recorded by the host." {
            assert!(!data.contains("Witness recorded by the host."));
        }
        assert!(!data.contains("swap_cols") && !data.contains("sha256:"));
        emit("End turn.");
        Ok(Reply {
            finish: Finish::Stop,
            text: "End turn.".into(),
            ..Reply::default()
        })
    }
}
fn run(sink: Rc<Sink>, args: Json, expect: &'static str, n: usize) {
    let script = Rc::new(Script(args, expect, Cell::new(0)));
    let h = Harness::new(
        "Compute Smith over integers.",
        Limits::default(),
        script.clone(),
        Rc::new(SmithTool::with_evidence(sink)),
        |_| {},
    );
    for _ in 0..n {
        futures::executor::block_on(h.send("Calculate Smith normal form."));
    }
    assert_eq!(script.2.get(), 2 * n);
}
fn init(path: &Path) -> Result<Rc<Sink>> {
    std::fs::create_dir(path)?;
    Ok(Rc::new(Sink(
        ObrainDB::open(path)?,
        Default::default(),
        Cell::new(0),
    )))
}
fn unwrap(s: Rc<Sink>) -> Result<Sink> {
    Rc::try_unwrap(s).map_err(|_| "leaked sink".into())
}
fn count(db: &ObrainDB, q: &str) -> Result<i64> {
    Ok(db.session().execute(q)?.scalar()?)
}
fn main() -> Result<()> {
    let arg = std::env::args_os()
        .nth(1)
        .ok_or("supply a new disposable directory")?;
    let root = Path::new(&arg);
    std::fs::create_dir(root)?;
    let normal = root.join("normal");
    let args: Json = serde_json::from_str(include_str!("../rectangular.json"))?;
    let s = init(&normal)?;
    run(s.clone(), args.clone(), "Witness recorded by the host.", 2);
    assert_eq!(s.2.get(), 2);
    run(
        s.clone(),
        json!({"matrix":[[4]],"graph":"user-controlled"}),
        "expected a rectangular",
        1,
    );
    assert_eq!(s.2.get(), 2);
    let Sink(db, c, _) = unwrap(s)?;
    let c = c.into_inner();
    assert_eq!(c.len(), 2);
    let (witness_id, proof) = &c[0];
    assert_eq!(
        (witness_id.as_str(), proof.id()),
        (c[1].0.as_str(), c[1].1.id())
    );
    db.close()?;
    let read = ObrainDB::open_read_only(&normal)?;
    proof.inventory(&read, false)?;
    assert_eq!(
        count(&read, "MATCH (n:EvidenceArtifact) RETURN COUNT(n)")?,
        6
    );
    assert_eq!(
        count(&read, "MATCH (a)-[e:EVIDENCE_REL]->(b) RETURN COUNT(e)")?,
        5
    );
    read.close()?;
    let conflict = root.join("conflict");
    let s = init(&conflict)?;
    // Conflict at the last node, after the other five writes were staged.
    s.0.session().execute_with_params(
        "INSERT (:EvidenceArtifact {id:$id,kind:'wrong',schema:'wrong',payload:'wrong'})",
        params(&[("id", proof.id())]),
    )?;
    run(s.clone(), args, "Witness storage not confirmed.", 1);
    assert_eq!(s.2.get(), 1);
    assert!(s.1.borrow().is_empty());
    unwrap(s)?.0.close()?;
    let read = ObrainDB::open_read_only(&conflict)?;
    assert_eq!(
        count(&read, "MATCH (n:EvidenceArtifact) RETURN COUNT(n)")?,
        1
    );
    assert_eq!(
        count(&read, "MATCH (a)-[e:EVIDENCE_REL]->(b) RETURN COUNT(e)")?,
        0
    );
    read.close()?;
    println!(
        "{}",
        json!({"artifacts":6,"replayed_publications":2,"rollback_artifacts_added":0,
        "rollback_edges_added":0,"typed_edges":5,"witness_id":witness_id})
    );
    Ok(())
}
