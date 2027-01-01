//! Exhaustive differential tests, plus a reproducible comparative run:
//! cargo test --release -p this-inert-generator --features composition --test composition_oracle -- --ignored --nocapture --test-threads=1
//!
//! Counters are totals per row. "best" counts actual optima, "certified"
//! counts globally proved optima. Gap = paid minus optimum on returned
//! plans, slack = optimum minus lower bound when one was supplied. Local
//! questions include retries. Component counts include cache hits.
#![cfg(feature = "composition")]

use std::collections::BTreeSet;
use std::time::Instant;
use this_inert_generator::descent::composition::{
    Conclusion, Observation, Part, Pick, Port, Problem, Report, Session, Variant,
};
use this_inert_generator::descent::{Below, Limits, Question, Scales, descend};
use this_inert_generator::resolve::graph::Standing;
use this_inert_generator::resolve::{Level, Verdict};

const STEPS: u64 = 2_000_000;

// Evaluate the source relations on a complete assignment. No solver call,
// clause translation, component partition, prefix check or bound is shared.
fn cost(p: &Problem, assignment: &[usize]) -> Option<u64> {
    let chosen: BTreeSet<_> = assignment.iter().copied().enumerate().collect();
    if chosen.len() != p.parts.len()
        || p.forbidden
            .iter()
            .any(|tuple| tuple.iter().all(|pick| chosen.contains(pick)))
    {
        return None;
    }
    let mut total = 0u64;
    for (i, v) in chosen {
        total += u64::from(p.parts[i].options.get(v)?.cost);
        for o in p
            .observations
            .iter()
            .filter(|o| o.rejects.contains(&(i, v)))
        {
            match o.standing {
                Standing::Known => return None,
                Standing::Assumed(weight) => total += u64::from(weight),
            }
        }
    }
    Some(total)
}

struct Truth {
    optimum: Option<u64>,
    projection: Conclusion,
}

fn enumerate(p: &Problem) -> Truth {
    let mut optimum = None;
    let mut values = BTreeSet::new();
    let size: usize = p.parts.iter().map(|d| d.options.len()).product();
    for mut rank in 0..size {
        let assignment: Vec<_> = p
            .parts
            .iter()
            .map(|d| {
                let v = rank % d.options.len();
                rank /= d.options.len();
                v
            })
            .collect();
        if let Some(c) = cost(p, &assignment) {
            optimum = Some(c.min(optimum.unwrap_or(c)));
            values.insert(
                p.parts[p.target].options[assignment[p.target]]
                    .value
                    .clone(),
            );
        }
    }
    let projection = match values.len() {
        0 => Conclusion::Impossible,
        1 => Conclusion::Certain(values.pop_first().unwrap()),
        _ => Conclusion::Ambiguous {
            values: values.into_iter().collect(),
            next: None,
        },
    };
    Truth {
        optimum,
        projection,
    }
}

fn part(i: usize, options: impl IntoIterator<Item = (usize, u32)>) -> Part {
    Part {
        id: format!("part_{i}"),
        revision: 1,
        scale: i as u32,
        kind: "symbol".into(),
        inputs: Default::default(),
        options: options
            .into_iter()
            .enumerate()
            .map(|(j, (v, cost))| Variant {
                tool: format!("tool_{i}_{j}"),
                value: format!("v{v}"),
                cost,
            })
            .collect(),
    }
}

// Small, replayable domains with non-injective outputs, random higher-arity
// relations and overlapping firm and empirical observations.
fn instance(seed: u64) -> Problem {
    let mut state = seed;
    let mut draw = |n: usize| {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        (state >> 32) as usize % n
    };
    let n = 2 + draw(5);
    let mut p = Problem {
        id: format!("sample_{seed}"),
        revision: 1,
        target: draw(n),
        ..Problem::default()
    };
    for i in 0..n {
        let mut d = part(i, (0..1 + draw(3)).map(|_| (draw(3), draw(10) as u32)));
        if i > 0 && draw(2) == 1 {
            d.inputs.insert(
                "arg".into(),
                Port {
                    part: draw(i),
                    kind: "symbol".into(),
                },
            );
        }
        p.parts.push(d);
    }
    for _ in 0..draw(3 * n) {
        let mut indices: Vec<_> = (0..n).collect();
        let mut tuple = Vec::new();
        for _ in 0..2 + draw(n - 1) {
            let i = indices.swap_remove(draw(indices.len()));
            tuple.push((i, draw(p.parts[i].options.len())));
        }
        tuple.sort_unstable();
        if !p.forbidden.contains(&tuple) {
            p.forbidden.push(tuple);
        }
    }
    for i in 0..draw(5) {
        let standing = if draw(3) == 0 {
            Standing::Known
        } else {
            Standing::Assumed(1 + draw(10) as u32)
        };
        let mut rejects = Vec::new();
        for _ in 0..1 + draw(3) {
            let j = draw(n);
            let pick = (j, draw(p.parts[j].options.len()));
            if !rejects.contains(&pick) {
                rejects.push(pick);
            }
        }
        p.observations.push(Observation {
            id: format!("measure_{i}"),
            revision: 1,
            standing,
            rejects,
        });
    }
    p
}

fn verify(p: &Problem, truth: &Truth, report: &Report, steps: u64) {
    let work = &report.work;
    assert!(work.search_steps <= steps / 2);
    assert!(work.proof_steps <= steps - steps / 2);
    assert!(work.checks <= steps);
    assert!(work.reused <= work.components);
    if let Some(plan) = &report.plan {
        let actual = truth.optimum.unwrap();
        assert_eq!(cost(p, &plan.selected), Some(plan.cost), "{}", p.id);
        assert!(
            plan.lower_bound <= actual && actual <= plan.cost,
            "{}",
            p.id
        );
        if plan.optimal {
            assert_eq!(plan.lower_bound, actual, "{}", p.id);
            assert_eq!(plan.cost, actual, "{}", p.id);
        }
    }
    if report.conclusion != Conclusion::Unknown {
        assert_eq!(report.conclusion, truth.projection, "{}", p.id);
    }
    match &report.conclusion {
        Conclusion::Certain(_) => {
            let proof = report.proof.as_ref().unwrap();
            assert!(proof.known_holds());
            assert!(proof.reasons().iter().any(|r| r.verdict == Verdict::Follows
                && r.level == Some(Level::Certain)
                && r.proof.is_some()));
        }
        Conclusion::Ambiguous { values, .. } => {
            let proof = report.proof.as_ref().unwrap();
            let open = proof
                .reasons()
                .iter()
                .filter(|r| r.verdict == Verdict::Open);
            assert_eq!(open.count(), values.len());
        }
        Conclusion::Impossible => {
            let proof = report.proof.as_ref().unwrap();
            assert!(proof.conflict().is_some_and(|c| c.proof.is_some()));
        }
        Conclusion::Unknown => {}
    }
}

#[test]
fn exhaustive_cost_bounds_and_all_values_even_for_short_searches() {
    let mut classes = [0; 3];
    for seed in 0..256 {
        let p = instance(seed);
        let truth = enumerate(&p);
        for steps in [0, 7, 101, STEPS] {
            let report = Session::default().solve(&p, steps).unwrap();
            verify(&p, &truth, &report, steps);
            if steps == STEPS {
                assert!(report.verify(&p, STEPS));
                assert_eq!(report.conclusion, truth.projection, "{}", p.id);
                assert_eq!(
                    report.plan.as_ref().map(|x| (x.cost, x.optimal)),
                    truth.optimum.map(|c| (c, true)),
                    "{}",
                    p.id
                );
            }
            if steps == 0 {
                assert!(report.plan.is_none());
                assert_eq!(report.conclusion, Conclusion::Unknown);
            }
        }
        classes[match truth.projection {
            Conclusion::Impossible => 0,
            Conclusion::Certain(_) => 1,
            Conclusion::Ambiguous { .. } => 2,
            Conclusion::Unknown => unreachable!(),
        }] += 1;
    }
    assert!(classes.iter().all(|&n| n >= 20), "{classes:?}");
    println!("exhaustive seeds=0..256 impossible/certain/ambiguous={classes:?}");
}

// One local decision at each scale. Both baselines see every relation as
// soon as its last argument becomes available. Only descend can backtrack.
struct Prefix<'a> {
    p: &'a Problem,
    closing: Vec<Vec<&'a [Pick]>>,
    selected: Vec<usize>,
    choices: Vec<(usize, u64)>,
    questions: usize,
}

impl<'a> Prefix<'a> {
    fn new(p: &'a Problem) -> Self {
        let mut closing = vec![vec![]; p.parts.len()];
        for tuple in &p.forbidden {
            let last = tuple.iter().map(|pick| pick.0).max().unwrap();
            closing[last].push(tuple.as_slice());
        }
        Self {
            p,
            closing,
            selected: vec![],
            choices: vec![],
            questions: 0,
        }
    }

    fn alternatives(&mut self, i: usize) {
        self.questions += 1;
        self.choices.clear();
        'option: for (v, option) in self.p.parts[i].options.iter().enumerate() {
            let mut weight = u64::from(option.cost);
            for o in &self.p.observations {
                if o.rejects.contains(&(i, v)) {
                    match o.standing {
                        Standing::Known => continue 'option,
                        Standing::Assumed(w) => weight += u64::from(w),
                    }
                }
            }
            if !self.closing[i].iter().any(|t| {
                t.iter().all(|&(j, u)| {
                    if j == i {
                        v == u
                    } else {
                        self.selected[j] == u
                    }
                })
            }) {
                self.choices.push((v, weight));
            }
        }
    }

    fn greedy(&mut self) {
        for i in 0..self.p.parts.len() {
            self.alternatives(i);
            let Some(&(v, _)) = self.choices.iter().min_by_key(|&&(_, cost)| cost) else {
                break;
            };
            self.selected.push(v);
        }
    }
}

impl Scales for Prefix<'_> {
    type Part = usize;
    fn question(&mut self, &i: &usize) -> Question {
        self.alternatives(i);
        let n = self.choices.len() as u32;
        let max = self.choices.iter().map(|x| x.1).max().unwrap_or_default();
        Question {
            worth: self.choices.iter().map(|x| (max - x.1) as i64).collect(),
            apart: (0..n).flat_map(|x| (0..x).map(move |y| [x, y])).collect(),
            one_of: vec![(0..n).collect()],
            needs: Vec::new(),
        }
    }

    fn settle(&mut self, &i: &usize, taken: &[u32]) -> Vec<Below<usize>> {
        self.selected.push(self.choices[taken[0] as usize].0);
        if i + 1 == self.p.parts.len() {
            vec![]
        } else {
            vec![Below {
                part: i + 1,
                left: 1,
                because: taken.to_vec(),
            }]
        }
    }

    fn unsettle(&mut self, _: &usize, _: &[u32]) {
        self.selected.pop();
    }
}

// Each disjoint triple needs at least one upgrade, costing 1, 3 or 7.
// Upgrading every first entry also satisfies all links in a connected
// chain, so its optimum remains n/3. Both target values remain possible.
fn family(n: usize, name: &str) -> (Problem, Truth) {
    let mut p = Problem {
        id: format!("scale_{n}_{name}"),
        revision: 1,
        parts: (0..n)
            .map(|i| part(i, [(0, 0), (1, [1, 3, 7][i % 3])]))
            .collect(),
        ..Problem::default()
    };
    if name != "free" {
        p.forbidden = (0..n)
            .step_by(3)
            .map(|i| vec![(i, 0), (i + 1, 0), (i + 2, 0)])
            .collect();
    }
    if name == "chain" {
        p.forbidden
            .extend((3..n).step_by(3).map(|i| vec![(i - 1, 0), (i, 0)]));
    }
    let truth = Truth {
        optimum: Some(if name == "free" { 0 } else { (n / 3) as u64 }),
        projection: Conclusion::Ambiguous {
            values: vec!["v0".into(), "v1".into()],
            next: None,
        },
    };
    (p, truth)
}

#[test]
fn check_closed_form_and_both_reference_policies() {
    for name in ["free", "triples", "chain"] {
        let (p, truth) = family(9, name);
        let enumerated = enumerate(&p);
        assert_eq!(truth.optimum, enumerated.optimum);
        assert_eq!(truth.projection, enumerated.projection);
        for method in ["greedy", "descend", "joint", "repeat"] {
            let mut m = Measurements::default();
            m.run(method, &p, &truth, STEPS);
            assert_eq!(m.feasible, 1);
            if matches!(method, "joint" | "repeat") {
                assert_eq!((m.best, m.certified, m.decided), (1, 1, 1));
            } else {
                assert_eq!(m.gap, if name == "free" { 0 } else { 18 });
            }
        }
    }
}

#[test]
fn tied_minima_still_replay_when_tuple_order_changes() {
    let mut p = Problem {
        id: "equal_cost".into(),
        parts: (0..3).map(|i| part(i, [(0, 0), (1, 0)])).collect(),
        forbidden: vec![
            vec![(0, 1), (1, 1)],
            vec![(0, 1), (2, 1)],
            vec![(1, 0), (2, 0)],
        ],
        ..Problem::default()
    };
    let mut session = Session::default();
    let before = session.solve(&p, STEPS).unwrap();
    p.forbidden.swap(0, 1);
    let after = session.solve(&p, STEPS).unwrap();
    verify(&p, &enumerate(&p), &after, STEPS);
    assert!(before.verify(before.snapshot(), STEPS));
    assert!(after.verify(&p, STEPS));
}

#[derive(Default)]
struct Measurements {
    nanos: Vec<u128>,
    feasible: usize,
    invalid: usize,
    best: usize,
    certified: usize,
    decided: usize,
    checked_reasons: usize,
    minimal: usize,
    questions: usize,
    reused: usize,
    search: u64,
    proof: u64,
    checks: u64,
    gap: u64,
    slack: Option<u64>,
}

impl Measurements {
    fn run(&mut self, method: &str, p: &Problem, truth: &Truth, steps: u64) {
        // Same ceiling on CDCL work for plan optimization. Like descend,
        // greedy construction and replay have separate costs. Only the joint
        // planner attempts a proof over all projected values, with the rest.
        let budget = steps / 2;
        let selected = match method {
            "greedy" | "descend" => {
                let start = Instant::now();
                let mut host = Prefix::new(p);
                if method == "greedy" {
                    host.greedy();
                } else {
                    let result = descend(
                        &mut host,
                        vec![Below {
                            part: 0,
                            left: 1,
                            because: vec![],
                        }],
                        Limits {
                            steps: budget,
                            ..Limits::default()
                        },
                    )
                    .unwrap();
                    assert!(result.steps <= budget);
                    self.search += result.steps;
                }
                self.nanos.push(start.elapsed().as_nanos());
                self.questions += host.questions;
                host.selected
            }
            "joint" | "repeat" => {
                let mut session = Session::default();
                if method == "repeat" {
                    session.solve(p, steps).unwrap();
                }
                let start = Instant::now();
                let report = session.solve(p, steps).unwrap();
                self.nanos.push(start.elapsed().as_nanos());
                verify(p, truth, &report, steps);
                self.decided += usize::from(report.conclusion != Conclusion::Unknown);
                if let Some(answer) = &report.proof {
                    for reason in answer.reasons().iter().filter(|r| r.proof.is_some()) {
                        self.checked_reasons += 1;
                        self.minimal += usize::from(reason.smallest);
                    }
                }
                self.questions += report.work.components;
                self.reused += report.work.reused;
                self.search += report.work.search_steps;
                self.proof += report.work.proof_steps;
                self.checks += report.work.checks;
                let Some(plan) = report.plan else { return };
                self.certified += usize::from(plan.optimal);
                *self.slack.get_or_insert(0) += truth.optimum.unwrap() - plan.lower_bound;
                plan.selected
            }
            _ => unreachable!(),
        };
        if selected.len() == p.parts.len() {
            if let Some(c) = cost(p, &selected) {
                self.feasible += 1;
                self.best += usize::from(Some(c) == truth.optimum);
                self.gap += c - truth.optimum.unwrap();
            } else {
                self.invalid += 1;
            }
        }
    }
}

// Keep the Linux process high-water mark independent between rows. This
// includes the test harness and inputs. It is not a heap allocation count.
fn process_peak_kib() -> Option<u64> {
    std::fs::read_to_string("/proc/self/status")
        .ok()?
        .lines()
        .find_map(|line| {
            line.strip_prefix("VmHWM:")?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        })
}

#[test]
#[ignore = "release measurements, one process per row"]
fn comparison() {
    let mut rows = vec![("random", 0, STEPS)];
    for n in [3, 24, 96, 240] {
        rows.extend([("free", n, STEPS), ("triples", n, STEPS)]);
    }
    rows.push(("triples", 24, 512));
    for n in [6, 12, 24, 48] {
        rows.push(("chain", n, 20_000));
    }
    let methods = ["greedy", "descend", "joint", "repeat"];
    let Ok(index) = std::env::var("THIS_COMPOSITION_ROW") else {
        println!();
        for i in 0..rows.len() * methods.len() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--ignored", "--exact", "comparison", "--nocapture"])
                .env("THIS_COMPOSITION_ROW", i.to_string())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "row {i}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            let log = String::from_utf8(output.stdout).unwrap();
            println!(
                "row {}",
                log.split_once("row ").unwrap().1.lines().next().unwrap()
            );
        }
        return;
    };
    let i: usize = index.parse().unwrap();
    let (name, n, steps) = rows[i / methods.len()];
    let method = methods[i % methods.len()];
    let mut m = Measurements::default();
    if name == "random" {
        for seed in 0..256 {
            let p = instance(seed);
            let truth = enumerate(&p);
            // Compare plan quality only where a plan exists. Impossible
            // instances are checked in the differential test above.
            if truth.optimum.is_some() {
                m.run(method, &p, &truth, steps);
            }
        }
    } else {
        let (p, truth) = family(n, name);
        for _ in 0..21 {
            m.run(method, &p, &truth, steps);
        }
    }
    m.nanos.sort_unstable();
    let count = m.nanos.len();
    println!(
        "row {name} n={n} steps={steps} {method} runs={count} feasible={} invalid={} best={} certified={} projection={} checked_reasons={} minimal={} gap={} slack={} questions_or_components={} reused={} search={} proof={} checks={} p50_ns={} p95_ns={} process_peak_KiB={}",
        m.feasible,
        m.invalid,
        m.best,
        m.certified,
        m.decided,
        m.checked_reasons,
        m.minimal,
        m.gap,
        m.slack.map_or_else(|| "-".into(), |x| x.to_string()),
        m.questions,
        m.reused,
        m.search,
        m.proof,
        m.checks,
        m.nanos[count / 2],
        m.nanos[(95 * count).div_ceil(100) - 1],
        process_peak_kib().map_or_else(|| "-".into(), |x| x.to_string()),
    );
    assert_eq!(m.invalid, 0);
}
