//! Single-writer checkpoint adapter for the native research journal.
//! Validation of the research evidence belongs to the solver on restore.
use obrain_common::types::{NodeId, Value};
use obrain_engine::ObrainDB;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

use std::path::{Path, PathBuf};
use this_inert_generator::descent::research::{Journal, Study};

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
}

fn snapshot(payload: &str) -> Result<Snapshot, String> {
    serde_json::from_str(payload).map_err(err)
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
    for (revision, record) in by_revision {
        let parent = records.last();
        if usize::try_from(revision).map_err(err)? != records.len() + 1
            || previous.remove(&record.node) != parent.map(|p| p.node)
            || record.digest != digest(parent.map_or("", |p| &p.digest), &record.payload)
        {
            return Err("broken checkpoint chain".into());
        }
        records.push(record);
    }
    Ok(records)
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

    /// Replay the tip against the independently supplied study, returning
    /// the expected revision for the next append and the live solver.
    pub fn resume(&self, study: Study) -> Result<(usize, Journal), String> {
        let checkpoints = history(&self.read()?)?;
        let tip = checkpoints.last().ok_or("empty archive")?;
        Ok((
            checkpoints.len(),
            Journal::restore(study, tip.payload.as_bytes())?,
        ))
    }

    /// The caller must supply the exact previous revision, or zero at creation.
    pub fn append(&mut self, expected: usize, bytes: &[u8]) -> Result<(), String> {
        let payload = std::str::from_utf8(bytes).map_err(err)?;
        let next = snapshot(payload)?;
        Journal::restore(next.study.clone(), bytes)?;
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
            if old.schema != next.schema
                || old.study != next.study
                || next.events.len() <= old.events.len()
                || !next.events.starts_with(&old.events)
            {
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
