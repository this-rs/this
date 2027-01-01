//! Synthetic shared rhizome benchmark: one real Obrain substrate store, one root,
//! independent writer sessions. Not a real physics law, LLM or distributed test.
use obrain_common::types::{NodeId, Value};
use obrain_engine::{ObrainDB, Session};
use serde::Serialize;
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};
use this_inert_generator::resolve::{self, Theory};

type R<T> = Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn digest(s: &str) -> String {
    Sha256::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
#[derive(Clone, Copy, Debug)]
struct Sample {
    x: i64,
    y: i64,
}
#[derive(Clone, Copy, Debug)]
struct Fixture {
    train: [Sample; 2],
    test: [Sample; 2],
}
#[derive(Clone, Copy, Debug)]
struct Law {
    gain: i64,
    bias: i64,
}
fn fixture(id: usize, rev: i64) -> Fixture {
    let gain = 2 + (id % 3) as i64;
    let bias = (id % 7) as i64 + rev - 1;
    let f = |x: i64| Sample {
        x,
        y: gain * x + bias,
    };
    Fixture {
        train: [f(1), f(3)],
        test: [f(5), f(9)],
    }
}
fn fit(f: Fixture) -> R<Law> {
    let dx = f.train[1].x - f.train[0].x;
    let dy = f.train[1].y - f.train[0].y;
    if dx == 0 || dy % dx != 0 {
        return Err("nonintegral calibration".into());
    }
    let gain = dy / dx;
    let bias = f.train[0].y - gain * f.train[0].x;
    Ok(Law { gain, bias })
}
fn make_theory(law: Law, f: Fixture) -> Json {
    let matches = |s: Sample| law.gain * s.x + law.bias == s.y;
    let train = f.train.into_iter().all(matches);
    let test = f.test.into_iter().all(matches);
    json!({"known":[if train{"train"}else{"!train"},if test{"holdout"}else{"!holdout"},"domain","budget"],
 "rules":[{"if":["train","holdout","domain","budget"],"then":["qualified"]},{"if":["!train"],"then":["!qualified"]},{"if":["!holdout"],"then":["!qualified"]}],"why":["qualified"]})
}
fn replay(t: &Json) -> R<(i64, String)> {
    let (theory, query) = Theory::parse(t).map_err(err)?;
    let answer = theory
        .resolve(&query, resolve::Limits::DEFAULT)
        .json(&theory);
    let why = &answer["why"][0];
    if why["proved"] != true || why["level"] != "certain" || answer["known_holds"] != true {
        return Err(format!("unproved: {answer}"));
    }
    let verdict = match why["verdict"].as_str() {
        Some("follows") => 1,
        Some("ruled_out") => -1,
        _ => return Err(format!("unexpected verdict: {answer}")),
    };
    Ok((verdict, serde_json::to_string(&answer).map_err(err)?))
}
#[derive(Clone)]
struct Proof {
    theory: String,
    receipt: String,
    digest: String,
    verdict: i64,
}
fn prove(law: Law, f: Fixture) -> R<Proof> {
    let t = make_theory(law, f);
    let (verdict, receipt) = replay(&t)?;
    let theory = serde_json::to_string(&t).map_err(err)?;
    let checksum = digest(&format!("{theory}\n{receipt}"));
    Ok(Proof {
        theory,
        receipt,
        digest: checksum,
        verdict,
    })
}
fn pc(s: &Session, label: &str, proof: Proof, id: i64, rev: i64) -> NodeId {
    s.create_node_with_props(
        &[label],
        [
            ("id", Value::Int64(id)),
            ("rev", Value::Int64(rev)),
            ("verdict", Value::Int64(proof.verdict)),
            ("theory", Value::from(proof.theory)),
            ("receipt", Value::from(proof.receipt)),
            ("digest", Value::from(proof.digest)),
        ],
    )
}
#[derive(Clone, Copy)]
struct Created {
    lens: NodeId,
    version: NodeId,
    law: Law,
}
fn write_version(
    s: &Session,
    lens: NodeId,
    id: i64,
    rev: i64,
    law: Law,
    f: Fixture,
    proof: Proof,
) -> R<(NodeId, NodeId)> {
    if proof.verdict != 1 {
        return Err("candidate not qualified".into());
    }
    let v = s.create_node_with_props(
        &["LensVersion"],
        [
            ("id", Value::Int64(id)),
            ("rev", Value::Int64(rev)),
            ("active", Value::Int64(1)),
            ("gain", Value::Int64(law.gain)),
            ("bias", Value::Int64(law.bias)),
        ],
    );
    let c = s.create_node_with_props(
        &["Constraint"],
        [
            ("id", Value::Int64(id)),
            ("rev", Value::Int64(rev)),
            ("domain", Value::Int64(1)),
            ("cost", Value::Int64(1)),
            ("max_error", Value::Int64(0)),
        ],
    );
    let e = s.create_node_with_props(
        &["Evidence"],
        [
            ("id", Value::Int64(id)),
            ("rev", Value::Int64(rev)),
            ("train_x0", Value::Int64(f.train[0].x)),
            ("train_y0", Value::Int64(f.train[0].y)),
            ("train_x1", Value::Int64(f.train[1].x)),
            ("train_y1", Value::Int64(f.train[1].y)),
            ("holdout_x0", Value::Int64(f.test[0].x)),
            ("holdout_y0", Value::Int64(f.test[0].y)),
            ("holdout_x1", Value::Int64(f.test[1].x)),
            ("holdout_y1", Value::Int64(f.test[1].y)),
        ],
    );
    let p = pc(s, "Replay", proof, id, rev);
    s.create_edge(lens, v, "HAS_VERSION");
    s.create_edge(v, c, "HAS_CONSTRAINT");
    s.create_edge(c, e, "HAS_EVIDENCE");
    s.create_edge(e, p, "HAS_REPLAY");
    Ok((v, e))
}
fn create(s: &mut Session, root: NodeId, id: usize) -> R<Created> {
    let f = fixture(id, 1);
    let law = fit(f)?;
    let proof = prove(law, f)?;
    s.begin_transaction().map_err(err)?;
    let lens = s.create_node_with_props(&["Lens"], [("id", Value::Int64(id as i64))]);
    s.create_edge(root, lens, "HAS_LENS");
    let (version, _) = write_version(s, lens, id as i64, 1, law, f, proof)?;
    s.commit().map_err(err)?;
    Ok(Created { lens, version, law })
}
fn revise(s: &mut Session, id: usize, prior: Created) -> R<()> {
    let f = fixture(id, 2);
    let law = fit(f)?;
    let success = prove(law, f)?;
    let rejected = prove(prior.law, f)?;
    if rejected.verdict != -1 {
        return Err("old law not refuted by new held-out evidence".into());
    }
    s.begin_transaction().map_err(err)?;
    // Exact old node identity carried from the first committed phase; old receipt retained.
    s.set_node_property(prior.version, "active", Value::Int64(0));
    let (v, e) = write_version(s, prior.lens, id as i64, 2, law, f, success)?;
    let p = pc(s, "Refutation", rejected, id as i64, 2);
    s.create_edge(v, prior.version, "INVALIDATES");
    s.create_edge(v, p, "REJECTS");
    s.create_edge(p, e, "AGAINST");
    s.commit().map_err(err)?;
    Ok(())
}
const PATH_QUERY: &str = "MATCH (r:Rhizome)-[:HAS_LENS]->(l:Lens)-[:HAS_VERSION]->(v:LensVersion)-[:HAS_CONSTRAINT]->(c:Constraint)-[:HAS_EVIDENCE]->(e:Evidence)-[:HAS_REPLAY]->(p:Replay) RETURN r.id,l.id,v.id,v.rev,v.active,v.gain,v.bias,c.id,c.rev,c.domain,c.cost,c.max_error,e.id,e.rev,e.train_x0,e.train_y0,e.train_x1,e.train_y1,e.holdout_x0,e.holdout_y0,e.holdout_x1,e.holdout_y1,p.id,p.rev,p.verdict,p.theory,p.receipt,p.digest";
const REF_QUERY: &str = "MATCH (v:LensVersion)-[:INVALIDATES]->(old:LensVersion) MATCH (v)-[:REJECTS]->(p:Refutation)-[:AGAINST]->(e:Evidence) RETURN v.id,v.rev,old.id,old.rev,e.id,e.rev,p.id,p.rev,p.verdict,p.theory,p.receipt,p.digest";
fn int(x: &Value) -> R<i64> {
    if let Value::Int64(i) = x {
        Ok(*i)
    } else {
        Err(format!("not integer: {x:?}"))
    }
}
fn string(x: &Value) -> R<String> {
    if let Value::String(s) = x {
        Ok(s.to_string())
    } else {
        Err(format!("not string: {x:?}"))
    }
}
fn verify_receipt(row: &[Value], pos: usize, expected: i64, law: Law, f: Fixture) -> R<String> {
    let stored_t = string(&row[pos])?;
    let stored_r = string(&row[pos + 1])?;
    let stored_d = string(&row[pos + 2])?;
    if digest(&format!("{stored_t}\n{stored_r}")) != stored_d {
        return Err("receipt digest mismatch".into());
    }
    let theory: Json = serde_json::from_str(&stored_t).map_err(err)?;
    if theory != make_theory(law, f) {
        return Err("stored theory differs from exact inputs".into());
    }
    let (verdict, receipt) = replay(&theory)?;
    if verdict != expected || receipt != stored_r {
        return Err("replayed native proof differs".into());
    }
    Ok(stored_d)
}
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
struct Inventory {
    rows: Vec<(Vec<i64>, String)>,
    refutations: Vec<(Vec<i64>, String)>,
    node_count: usize,
    edge_count: usize,
}
fn snapshot(db: &ObrainDB, n: usize, revised: bool) -> R<Inventory> {
    let s = db.session();
    let raw = s.execute(PATH_QUERY).map_err(err)?.rows;
    let mut rows = Vec::new();
    for row in raw {
        if row.len() != 28 {
            return Err(format!("version row arity {}", row.len()));
        }
        let nums = row[..25].iter().map(int).collect::<R<Vec<_>>>()?;
        let id = usize::try_from(nums[1]).map_err(err)?;
        let rev = nums[3];
        if id >= n || !(1..=2).contains(&rev) {
            return Err("identity/revision outside fixture".into());
        }
        let law = Law {
            gain: nums[5],
            bias: nums[6],
        };
        let f = Fixture {
            train: [
                Sample {
                    x: nums[14],
                    y: nums[15],
                },
                Sample {
                    x: nums[16],
                    y: nums[17],
                },
            ],
            test: [
                Sample {
                    x: nums[18],
                    y: nums[19],
                },
                Sample {
                    x: nums[20],
                    y: nums[21],
                },
            ],
        };
        let checksum = verify_receipt(&row, 25, 1, law, f)?;
        rows.push((nums, checksum));
    }
    let mut refutations = Vec::new();
    for row in s.execute(REF_QUERY).map_err(err)?.rows {
        if row.len() != 12 {
            return Err(format!("refutation row arity {}", row.len()));
        }
        let nums = row[..9].iter().map(int).collect::<R<Vec<_>>>()?;
        let id = usize::try_from(nums[0]).map_err(err)?;
        if id >= n {
            return Err("refutation outside fixture".into());
        }
        let old = Law {
            gain: 2 + (id % 3) as i64,
            bias: (id % 7) as i64,
        };
        let checksum = verify_receipt(&row, 9, -1, old, fixture(id, 2))?;
        refutations.push((nums, checksum));
    }
    rows.sort();
    refutations.sort();
    // Independent inventory oracle: explicit values, no graph reads, no fit() or writer helper.
    let mut expected = Vec::new();
    let mut expected_ref = Vec::new();
    let mut count = 0usize;
    for id in 0..n as i64 {
        let k = 2 + id % 3;
        let b = id % 7;
        let changed = revised && id % 3 == 0;
        let versions = if changed { 2 } else { 1 };
        for v in 1..=versions {
            let off = b + v - 1;
            let active = i64::from(v == versions);
            expected.push(vec![
                1,
                id,
                id,
                v,
                active,
                k,
                off,
                id,
                v,
                1,
                1,
                0,
                id,
                v,
                1,
                k + off,
                3,
                3 * k + off,
                5,
                5 * k + off,
                9,
                9 * k + off,
                id,
                v,
                1,
            ]);
        }
        if changed {
            count += 1;
            expected_ref.push(vec![id, 2, id, 1, id, 2, id, 2, -1]);
        }
    }
    expected.sort();
    expected_ref.sort();
    if rows.iter().map(|x| x.0.clone()).collect::<Vec<_>>() != expected {
        return Err("version/evidence inventory differs from independent oracle".into());
    }
    if refutations.iter().map(|x| x.0.clone()).collect::<Vec<_>>() != expected_ref {
        return Err("invalidation inventory differs from independent oracle".into());
    }
    let nodes = 1 + n + 4 * (n + count) + count;
    let edges = n + 4 * (n + count) + 3 * count;
    if db.node_count() != nodes || db.edge_count() != edges {
        return Err(format!(
            "node/edge count {} {} expected {nodes} {edges}",
            db.node_count(),
            db.edge_count()
        ));
    }
    Ok(Inventory {
        rows,
        refutations,
        node_count: nodes,
        edge_count: edges,
    })
}
fn parallel_create(
    db: &Arc<ObrainDB>,
    root: NodeId,
    workers: usize,
    n: usize,
) -> R<(Vec<Created>, Duration)> {
    let gate = Barrier::new(workers + 1);
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for w in 0..workers {
            let gate = &gate;
            handles.push(scope.spawn(move || -> R<Vec<(usize, Created)>> {
                gate.wait();
                let mut s = db.session();
                let mut made = Vec::new();
                for id in (w..n).step_by(workers) {
                    made.push((id, create(&mut s, root, id)?));
                }
                Ok(made)
            }));
        }
        let start = Instant::now();
        gate.wait();
        let mut all = Vec::new();
        for h in handles {
            all.extend(h.join().map_err(|_| "writer panic".to_string())??);
        }
        let elapsed = start.elapsed();
        all.sort_by_key(|x| x.0);
        if all.len() != n || all.iter().enumerate().any(|(i, x)| i != x.0) {
            return Err("worker inventory missing/duplicate".into());
        }
        Ok((all.into_iter().map(|x| x.1).collect(), elapsed))
    })
}
fn parallel_revise(db: &Arc<ObrainDB>, workers: usize, prior: &[Created]) -> R<Duration> {
    let jobs: Vec<_> = (0..prior.len()).step_by(3).collect();
    let gate = Barrier::new(workers + 1);
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for w in 0..workers {
            let gate = &gate;
            let jobs = &jobs;
            handles.push(scope.spawn(move || -> R<usize> {
                gate.wait();
                let mut s = db.session();
                let mut done = 0;
                for &id in jobs.iter().skip(w).step_by(workers) {
                    revise(&mut s, id, prior[id])?;
                    done += 1;
                }
                Ok(done)
            }));
        }
        let start = Instant::now();
        gate.wait();
        let mut done = 0;
        for h in handles {
            done += h
                .join()
                .map_err(|_| "revision writer panic".to_string())??;
        }
        if done != jobs.len() {
            return Err("missing revision".into());
        }
        Ok(start.elapsed())
    })
}
fn conflict_guard(db: &ObrainDB) -> R<()> {
    let mut a = db.session();
    let mut b = db.session();
    a.begin_transaction().map_err(err)?;
    a.execute("MATCH (r:Rhizome {id: 1}) SET r.gate = 1")
        .map_err(err)?;
    b.begin_transaction().map_err(err)?;
    let second = b.execute("MATCH (r:Rhizome {id: 1}) SET r.gate = 2");
    if second.is_ok() {
        let _ = b.rollback();
        let _ = a.rollback();
        return Err("expected write-write refusal was not observed".into());
    }
    a.commit().map_err(err)?;
    let _ = b.rollback(); // Error path may already have rolled back; persisted gate below is decisive.
    let rows = db
        .session()
        .execute("MATCH (r:Rhizome {id: 1}) RETURN r.gate")
        .map_err(err)?
        .rows;
    if rows != vec![vec![Value::Int64(1)]] {
        return Err("conflict guard persisted wrong value".into());
    }
    Ok(())
}
#[derive(Serialize)]
struct Report {
    workers: usize,
    jobs: usize,
    revised: usize,
    proofs: usize,
    create_ms: f64,
    revise_ms: f64,
    wal_ms: f64,
    proofs_per_second: f64,
    commits_per_second: f64,
    graph_nodes: usize,
    graph_edges: usize,
    inventory_digest: String,
    conflict_refused: bool,
    reopen_verified: bool,
}
fn run(workers: usize, n: usize) -> R<(Report, Inventory)> {
    if ![1, 2, 4, 8].contains(&workers) || n < 16 || n > 512 {
        return Err("bounded benchmark inputs".into());
    }
    let dir = tempfile::tempdir().map_err(err)?;
    let db = Arc::new(ObrainDB::open_substrate(dir.path()).map_err(err)?);
    let root = db.session().create_node_with_props(
        &["Rhizome"],
        [("id", Value::Int64(1)), ("gate", Value::Int64(0))],
    );
    let (prior, create) = parallel_create(&db, root, workers, n)?;
    let _initial = snapshot(&db, n, false)?;
    let revise = parallel_revise(&db, workers, &prior)?;
    let inv = snapshot(&db, n, true)?;
    conflict_guard(&db)?;
    let start = Instant::now();
    db.flush_wal().map_err(err)?;
    let wal = start.elapsed();
    drop(db);
    for _ in 0..2 {
        let ro = ObrainDB::open_read_only(dir.path()).map_err(err)?;
        let reopened = snapshot(&ro, n, true)?;
        if reopened != inv {
            return Err("WAL reopen changed exact graph inventory or proof".into());
        }
    }
    let changed = n.div_ceil(3);
    let proofs = n + changed * 2;
    let seconds = create.as_secs_f64() + revise.as_secs_f64();
    if seconds == 0.0 {
        return Err("zero wall duration".into());
    }
    let report = Report {
        workers,
        jobs: n,
        revised: changed,
        proofs,
        create_ms: create.as_secs_f64() * 1000.,
        revise_ms: revise.as_secs_f64() * 1000.,
        wal_ms: wal.as_secs_f64() * 1000.,
        proofs_per_second: proofs as f64 / seconds,
        commits_per_second: (n + changed) as f64 / seconds,
        graph_nodes: inv.node_count,
        graph_edges: inv.edge_count,
        inventory_digest: digest(&serde_json::to_string(&inv).map_err(err)?),
        conflict_refused: true,
        reopen_verified: true,
    };
    Ok((report, inv))
}
fn main() -> R<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let jobs = args
        .first()
        .map(|x| x.parse::<usize>())
        .transpose()
        .map_err(err)?
        .unwrap_or(128);
    let repetitions = args
        .get(1)
        .map(|x| x.parse::<usize>())
        .transpose()
        .map_err(err)?
        .unwrap_or(3);
    if args.len() > 2 || !(16..=512).contains(&jobs) || !(1..=3).contains(&repetitions) {
        return Err("usage: benchmark [16..512 jobs] [1..3 repeats]".into());
    }
    let mut baseline: Option<Inventory> = None;
    let mut measurements = std::collections::BTreeMap::<usize, Vec<(f64, f64)>>::new();
    for repeat in 0..repetitions {
        // rotate measured order after first baseline; all runs fresh same synthetic workload.
        let workers = if repeat % 2 == 0 {
            [1, 2, 4, 8]
        } else {
            [8, 4, 2, 1]
        };
        for w in workers {
            let (report, inv) = run(w, jobs)?;
            if let Some(b) = &baseline {
                if &inv != b {
                    return Err("concurrent result differs from sequential baseline".into());
                }
            } else {
                baseline = Some(inv);
            }
            measurements
                .entry(w)
                .or_default()
                .push((report.proofs_per_second, report.commits_per_second));
            let mut line = serde_json::to_value(&report).map_err(err)?;
            line["kind"] = json!("case");
            line["repetition"] = json!(repeat + 1);
            println!("{}", serde_json::to_string(&line).map_err(err)?);
        }
    }
    let median = |mut xs: Vec<f64>| {
        xs.sort_by(f64::total_cmp);
        let m = xs.len() / 2;
        if xs.len() % 2 == 0 {
            (xs[m - 1] + xs[m]) / 2.0
        } else {
            xs[m]
        }
    };
    let baseline = median(measurements[&1].iter().map(|x| x.0).collect());
    for (workers, measure) in measurements {
        let proofs = median(measure.iter().map(|x| x.0).collect());
        let commits = median(measure.iter().map(|x| x.1).collect());
        println!(
            "{}",
            json!({"kind":"summary","workers":workers,"repetitions":measure.len(),"median_proofs_per_second":proofs,"median_commits_per_second":commits,"speedup_proofs_vs_1":proofs/baseline})
        );
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refutes_previous_law_on_revised_evidence() {
        let a = fixture(7, 1);
        let b = fixture(7, 2);
        let law = fit(a).unwrap();
        assert_eq!(prove(law, a).unwrap().verdict, 1);
        assert_eq!(prove(law, b).unwrap().verdict, -1);
        assert_eq!(prove(fit(b).unwrap(), b).unwrap().verdict, 1)
    }
    #[test]
    fn same_graph_all_worker_counts() {
        let (_, baseline) = run(1, 16).unwrap();
        for w in [2, 4, 8] {
            let (_, actual) = run(w, 16).unwrap();
            assert_eq!(actual, baseline)
        }
    }
}
