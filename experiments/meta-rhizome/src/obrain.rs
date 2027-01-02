//! Single-writer checkpoint adapter for the native research journal.
//! Validation of the research evidence belongs to the solver on restore.
use obrain_common::types::{NodeId, Value};
use obrain_engine::ObrainDB;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

use std::path::{Path, PathBuf};
use this_inert_generator::descent::research::{Journal, Study, TransferCredit};

/// Dedicated directory in a trusted, host-controlled workspace.
pub struct Archive {
    path: PathBuf,
    _temporary: Option<tempfile::TempDir>,
}

fn check_marker(db: &ObrainDB) -> Result<(), String> {
    let rows = db
        .session()
        .execute("MATCH (a:ResearchArchive) RETURN a.version")
        .map_err(err)?
        .rows;
    if rows.len() != 1 || !matches!(rows[0].as_slice(), [Value::Int64(1)]) {
        return Err("not a research archive".into());
    }
    Ok(())
}

#[derive(serde::Deserialize)]
struct Snapshot {
    schema: u32,
    study: Study,
    events: Vec<serde_json::Value>,
    transfer: Option<Manifest>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    reserve: Option<ReserveVersion>,
    sources: Vec<String>,
    steps: Vec<usize>,
}

#[derive(serde::Deserialize, PartialEq, Eq)]
enum ReserveVersion {
    #[serde(rename = "refinement-reserve/1")]
    RefinementV1,
    #[serde(rename = "conditional-reserve/1")]
    ConditionalV1,
    #[serde(rename = "dual-reserve/1")]
    DualV1,
}

impl Snapshot {
    fn extends(&self, parent: &Self) -> bool {
        if self.study != parent.study
            || self.events.len() <= parent.events.len()
            || !self.events.starts_with(&parent.events)
        {
            return false;
        }
        // A later opt-in cannot retroactively credit an uncredited event,
        // even one that failed before producing a selection certificate.
        match (&parent.transfer, &self.transfer) {
            (None, None) => true,
            (Some(_), None) => false,
            (previous, Some(next)) => {
                let old_steps = previous.as_ref().map_or(&[][..], |m| m.steps.as_slice());
                previous
                    .as_ref()
                    .is_none_or(|m| m.sources == next.sources && m.reserve == next.reserve)
                    && next.steps.starts_with(old_steps)
                    && next.steps[old_steps.len()..]
                        .iter()
                        .all(|&i| i >= parent.events.len())
            }
        }
    }
}

fn snapshot(payload: &str) -> Result<Snapshot, String> {
    let s: Snapshot = serde_json::from_str(payload).map_err(err)?;
    match (s.schema, &s.transfer) {
        (1, None) => Ok(s),
        (2, Some(m))
            if (1..=32).contains(&m.sources.len())
                && (m.reserve.is_none()
                    || (m.sources.len() == 1 && m.steps.iter().copied().eq(0..m.steps.len())))
                && m.steps.last().is_some_and(|&i| i < s.events.len())
                && m.steps.windows(2).all(|p| p[0] < p[1]) =>
        {
            Ok(s)
        }
        _ => Err("invalid journal schema or credit manifest".into()),
    }
}

struct Checkpoint {
    node: NodeId,
    payload: String,
    digest: String,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn digest(previous: &str, payload: &str) -> String {
    Sha256::new()
        .chain_update(b"This/ResearchCheckpoint/1\0")
        .chain_update(previous.as_bytes())
        .chain_update(payload.as_bytes())
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn node(id: i64) -> Result<NodeId, String> {
    Ok(NodeId(u64::try_from(id).map_err(err)?))
}

// Do not rely on row order, assume implicit adjacency or silently overwrite a fork.
fn history(db: &ObrainDB) -> Result<Vec<Checkpoint>, String> {
    use Value::{Int64, String as Text};
    let session = db.session();
    let mut by_revision = BTreeMap::new();
    let nodes = session
        .execute("MATCH (c:ResearchCheckpoint) RETURN id(c),c.revision,c.payload,c.digest")
        .map_err(err)?;
    for row in nodes.rows {
        let [Int64(id), Int64(revision), Text(payload), Text(hash)] = row.as_slice() else {
            return Err("malformed checkpoint".into());
        };
        let checkpoint = Checkpoint {
            node: node(*id)?,
            payload: payload.to_string(),
            digest: hash.to_string(),
        };
        if by_revision.insert(*revision, checkpoint).is_some() {
            return Err("duplicate revision".into());
        }
    }

    let mut previous = BTreeMap::new();
    let edges = session
        .execute(
            "MATCH (c:ResearchCheckpoint)-[:PREVIOUS]->(p:ResearchCheckpoint) RETURN id(c),id(p)",
        )
        .map_err(err)?;
    for row in edges.rows {
        let [Int64(child), Int64(parent)] = row.as_slice() else {
            return Err("malformed predecessor".into());
        };
        if previous.insert(node(*child)?, node(*parent)?).is_some() {
            return Err("duplicate predecessor".into());
        }
    }
    let mut records: Vec<Checkpoint> = Vec::new();
    let mut prior = None;
    for (revision, record) in by_revision {
        let parent = records.last();
        if usize::try_from(revision).map_err(err)? != records.len() + 1
            || previous.remove(&record.node) != parent.map(|p| p.node)
            || record.digest != digest(parent.map_or("", |p| &p.digest), &record.payload)
        {
            return Err("broken checkpoint chain".into());
        }
        let current = snapshot(&record.payload)?;
        if prior.as_ref().is_some_and(|old| !current.extends(old)) {
            return Err("discontinuous checkpoint history".into());
        }
        prior = Some(current);
        records.push(record);
    }
    Ok(records)
}

fn replay(
    study: Study,
    bytes: &[u8],
    credit: Option<&TransferCredit<'_>>,
) -> Result<Journal, String> {
    let Some(c) = credit else {
        return Journal::restore(study, bytes);
    };
    let journal = Journal::restore_with_credit(study, bytes, c)?;
    // Schema 2 may not smuggle extra state into ignored fields. Accept
    // harmless formatting changes and preserve the original bytes on disk.
    let json = |b: &[u8]| serde_json::from_slice::<serde_json::Value>(b).map_err(err);
    if json(&journal.checkpoint()?)? != json(bytes)? {
        return Err("non-replayable credited payload".into());
    }
    Ok(journal)
}

impl Archive {
    /// Create a new journal. Even an empty existing directory is refused.
    pub fn create(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        std::fs::create_dir(path).map_err(err)?;
        let db = ObrainDB::open_substrate(path).map_err(err)?;
        db.session()
            .create_node_with_props(&["ResearchArchive"], [("version", Value::Int64(1))]);
        db.flush_wal().map_err(err)?;
        drop(db);
        Self::open(path)
    }

    /// Validate an existing journal read-only. No create-on-open fallback.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        if path.is_symlink() {
            return Err("symlinked archive".into());
        }
        let archive = Self {
            path: path.canonicalize().map_err(err)?,
            _temporary: None,
        };
        archive.read()?;
        Ok(archive)
    }

    fn read(&self) -> Result<ObrainDB, String> {
        if self.path.is_symlink() {
            return Err("symlinked archive".into());
        }
        let db = ObrainDB::open_read_only(&self.path).map_err(err)?;
        check_marker(&db)?;
        Ok(db)
    }

    /// Allocate an isolated archive whose directory is removed on drop.
    pub fn temporary() -> Result<Self, String> {
        let tmp = tempfile::tempdir().map_err(err)?;
        let mut archive = Self::create(tmp.path().join("journal"))?;
        archive._temporary = Some(tmp);
        Ok(archive)
    }

    /// Number of linked checkpoints, zero for an empty archive. This only
    /// validates the chain and prefixes, not the qualifications or proofs.
    pub fn head_revision(&self) -> Result<usize, String> {
        Ok(history(&self.read()?)?.len())
    }

    /// Replay an uncredited tip against the independently supplied study.
    pub fn resume(&self, study: Study) -> Result<(usize, Journal), String> {
        self.restore_tip(study, None)
    }

    /// Schema 2 only. The caller must reconstruct current credit separately.
    pub fn resume_with_credit(
        &self,
        study: Study,
        credit: &TransferCredit<'_>,
    ) -> Result<(usize, Journal), String> {
        self.restore_tip(study, Some(credit))
    }

    fn restore_tip(
        &self,
        study: Study,
        credit: Option<&TransferCredit<'_>>,
    ) -> Result<(usize, Journal), String> {
        let checkpoints = history(&self.read()?)?;
        let tip = checkpoints.last().ok_or("empty archive")?;
        Ok((
            checkpoints.len(),
            replay(study, tip.payload.as_bytes(), credit)?,
        ))
    }

    /// The caller must supply the exact previous revision, or zero at creation.
    pub fn append(&mut self, expected: usize, bytes: &[u8]) -> Result<(), String> {
        self.store(expected, bytes, None)
    }

    /// Start or extend a credited journal without changing its prior donors.
    pub fn append_with_credit(
        &mut self,
        expected: usize,
        bytes: &[u8],
        credit: &TransferCredit<'_>,
    ) -> Result<(), String> {
        self.store(expected, bytes, Some(credit))
    }

    fn store(
        &mut self,
        expected: usize,
        bytes: &[u8],
        credit: Option<&TransferCredit<'_>>,
    ) -> Result<(), String> {
        let payload = std::str::from_utf8(bytes).map_err(err)?;
        let next = snapshot(payload)?;
        replay(next.study.clone(), bytes, credit)?;
        drop(self.read()?);
        let db = ObrainDB::open_existing_current_format(&self.path).map_err(err)?;
        check_marker(&db)?;
        let checkpoints = history(&db)?;
        if checkpoints.len() != expected {
            return Err("stale checkpoint writer".into());
        }
        let revision = i64::try_from(checkpoints.len() + 1).map_err(err)?;
        let parent = checkpoints.last();
        if let Some(head) = parent {
            let old = snapshot(&head.payload)?;
            if !next.extends(&old) {
                return Err("checkpoint does not extend the active journal".into());
            }
        }
        let hash = digest(parent.map_or("", |p| &p.digest), payload);
        let mut session = db.session();
        session.begin_transaction().map_err(err)?;
        let id = session.create_node_with_props(
            &["ResearchCheckpoint"],
            [
                ("revision", Value::Int64(revision)),
                ("payload", Value::from(payload)),
                ("digest", Value::from(hash)),
            ],
        );
        if let Some(head) = parent {
            session.create_edge(id, head.node, "PREVIOUS");
        }
        session.commit().map_err(err)?;
        db.flush_wal().map_err(err)
    }

    /// No in-memory journal, graph handles or read caches cross the boundary.
    pub fn reopen(&self, revision: usize) -> Result<Vec<u8>, String> {
        let db = self.read()?;
        history(&db)?
            .into_iter()
            .nth(revision.checked_sub(1).ok_or("zero revision")?)
            .map(|c| c.payload.into_bytes())
            .ok_or_else(|| "missing checkpoint".into())
    }
}

#[test]
fn checkpoints_survive_reopen_and_reject_stale_writes_and_damage() -> Result<(), String> {
    use this_inert_generator::descent::research::{Experiment, Factor, Policy, Sample, Scope};
    let study = Study {
        objective: "étoile".repeat(256),
        revision: 1,
        factors: vec![Factor {
            id: "direction".into(),
            scope: Scope::Unknown,
            models: vec!["direct".into(), "inverse".into()],
        }],
        pool: vec![Experiment {
            factor: 0,
            context: "first".into(),
            predictions: vec!["left".into(), "right".into()],
            cost: 1,
        }],
        grafts: vec![],
        policy: Policy::Adaptive,
        lambda: 1,
        units: 1,
        steps: 2_000_000,
        slice: 1_000_000,
    };
    let tmp = tempfile::tempdir().map_err(err)?;
    let path = tmp.path().join("journal");
    assert!(Archive::create(tmp.path()).is_err());
    assert!(Archive::open(tmp.path()).is_err());
    let mut db = Archive::create(&path)?;
    assert!(Archive::create(&path).is_err());
    let first = Journal::new(study.clone())?.checkpoint()?;
    assert!(db.append(0, b"{").is_err());
    db.append(0, &first)?;
    drop(db);
    let mut db = Archive::open(&path)?;
    let (version, mut journal) = db.resume(study)?;
    assert_eq!(version, 1);
    journal.step(|_| Sample {
        source: "lab".into(),
        value: "left".into(),
    })?;
    let next = journal.checkpoint()?;
    assert!(db.append(0, &next).is_err());
    assert!(db.reopen(2).is_err());
    db.append(version, &next)?;
    assert!(db.append(2, &first).is_err());
    assert_eq!(db.reopen(2)?, next);
    assert_eq!(db.reopen(1)?, first);

    // Damage an earlier payload. The tip must no longer be trusted either.
    {
        let store = ObrainDB::open_existing_current_format(&path).map_err(err)?;
        let old = history(&store)?[0].node;
        store
            .session()
            .set_node_property(old, "payload", Value::from("[]"));
        store.flush_wal().map_err(err)?;
    }
    assert!(db.reopen(2).is_err());
    assert!(db.append(2, &next).is_err());
    Ok(())
}

#[test]
fn reserve_cannot_change_mid_chain_or_mask_unknown_fields() -> Result<(), String> {
    use serde_json::json;
    let mut payload = json!({
        "schema":2, "events":[{}],
        "study":{"objective":"fixture", "revision":1, "factors":[], "pool":[],
            "grafts":[], "policy":"Adaptive", "lambda":1, "units":2,
            "steps":4000,"slice":1000},
        "transfer":{"reserve":"refinement-reserve/1","sources":["pinned"],"steps":[0]}
    });
    // Isolate structural checks. Actual commits also require solver replay.
    let first = snapshot(&payload.to_string())?;
    payload["events"] = json!([{}, {}]);
    payload["transfer"]["steps"] = json!([0, 1]);
    assert!(snapshot(&payload.to_string())?.extends(&first));
    payload["transfer"]["steps"] = json!([1]);
    assert!(snapshot(&payload.to_string()).is_err());
    payload["transfer"]["steps"] = json!([0, 1]);
    payload["transfer"]["reserve"] = json!("refinement-reserve/2");
    assert!(snapshot(&payload.to_string()).is_err());
    payload["transfer"]
        .as_object_mut()
        .unwrap()
        .remove("reserve");
    assert!(!snapshot(&payload.to_string())?.extends(&first));
    payload["transfer"]["override"] = json!(true);
    assert!(snapshot(&payload.to_string()).is_err());
    Ok(())
}
