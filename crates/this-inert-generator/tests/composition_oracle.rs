//! Exhaustive differential tests, plus a reproducible comparative run:
//! cargo test --release -p this-inert-generator --features composition --test composition_oracle -- --ignored --nocapture --test-threads=1
//!
//! Counters are totals per row. "best" counts actual optima, "certified"
//! counts globally proved optima. Gap = paid minus optimum on returned
//! plans, slack = optimum minus lower bound when one was supplied. Local
//! questions include retries. Component counts include cache hits.
//! Greedy work and CDCL steps are charged to the same allowance and
//! reported separately. Descent refusals carry no step count.
#![cfg(feature = "composition")]

use std::collections::BTreeSet;
use std::time::Instant;
use this_inert_generator::descent::composition::{
    Conclusion, Greedy, Observation, Part, Pick, Port, Problem, Report, Session, Variant,
};
use this_inert_generator::descent::{Below, Limits, Question, Refusal, Scales, descend};
use this_inert_generator::resolve::graph::Standing;
use this_inert_generator::resolve::{Level, Verdict};

const STEPS: u64 = 2_000_000;
const HELD_OUT: std::ops::Range<u64> = 10_000..11_024;
const DENSE_STRESS: std::ops::Range<u64> = 30_000..30_128;
const DENSE_VALIDATION: std::ops::Range<u64> = 40_000..40_128;
const METHODS: [&str; 5] = ["greedy", "descend", "joint", "repeat", "greedy_plus"];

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

fn generator(mut state: u64) -> impl FnMut(usize) -> usize {
    move |n| {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        (state >> 32) as usize % n
    }
}

// Small, replayable domains with non-injective outputs, random higher-arity
// relations and overlapping firm and empirical observations.
fn instance(seed: u64) -> Problem {
    let mut draw = generator(seed);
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

// Three options per part. Forbid one combination per pair, a second
// distinct combination on alternate pairs, and one per triple.
fn dense(seed: u64) -> Problem {
    let mut draw = generator(seed);
    let mut p = Problem {
        id: format!("dense_{seed}"),
        revision: 1,
        parts: (0..8)
            .map(|i| part(i, (0..3).map(|v| (v, draw(16) as u32))))
            .collect(),
        ..Problem::default()
    };
    let mut twice = false;
    for i in 0..8 {
        for j in i + 1..8 {
            let a = draw(9);
            p.forbidden.push(vec![(i, a / 3), (j, a % 3)]);
            if twice {
                let b = (a + 1 + draw(8)) % 9;
                p.forbidden.push(vec![(i, b / 3), (j, b % 3)]);
            }
            twice = !twice;
            for k in j + 1..8 {
                p.forbidden
                    .push(vec![(i, draw(3)), (j, draw(3)), (k, draw(3))]);
            }
        }
    }
    p
}

fn verify(p: &Problem, truth: &Truth, report: &Report, steps: u64) {
    let work = &report.work;
    assert!(work.greedy_steps <= steps / 16);
    assert!(work.greedy_steps + work.search_steps <= steps / 2);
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
            let proof = report.proof().unwrap();
            assert!(proof.known_holds());
            assert!(proof.reasons().iter().any(|r| r.verdict == Verdict::Follows
                && r.level == Some(Level::Certain)
                && r.proof.is_some()));
        }
        Conclusion::Ambiguous { values, .. } => {
            let proof = report.proof().unwrap();
            let open = proof
                .reasons()
                .iter()
                .filter(|r| r.verdict == Verdict::Open);
            assert_eq!(open.count(), values.len());
        }
        Conclusion::Impossible => {
            let proof = report.proof().unwrap();
            assert!(proof.conflict().is_some_and(|c| c.proof.is_some()));
        }
        Conclusion::Unknown => {}
    }
}

fn check_greedy(p: &Problem, result: &Greedy, limit: u64) {
    assert!(result.steps <= limit);
    assert_eq!(result.widest == 0, result.repairs == 0, "{}", p.id);
    assert!(result.widest <= p.parts.len(), "{}", p.id);
    if result.widest > 2 {
        assert!(result.wide_trials > 0, "{}", p.id);
    }
    let paid = result
        .selected
        .as_ref()
        .map(|x| cost(p, x).unwrap_or_else(|| panic!("invalid greedy plan {}", p.id)));
    assert_eq!(paid, result.cost, "{}", p.id);
}

#[test]
fn exhaustive_cost_bounds_and_all_values_even_for_short_searches() {
    let mut classes = [0; 3];
    for seed in 0..256 {
        let p = instance(seed);
        let truth = enumerate(&p);
        for steps in [0, 7, 101, STEPS] {
            let greedy = p.greedy(steps / 2).unwrap();
            check_greedy(&p, &greedy, steps / 2);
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
                assert!(greedy.selected.is_none());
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

fn paired(name: &str, seeds: std::ops::Range<u64>, generate: fn(u64) -> Problem) {
    let (mut possible, mut feasible, mut recovered, mut cheaper, mut best) = (0, 0, 0, 0, 0);
    let (mut old_best, mut gap) = (0, 0);
    let (mut certified, mut projections) = (0, 0);
    for seed in seeds.clone() {
        let p = generate(seed);
        let truth = enumerate(&p);
        let report = Session::default().solve(&p, STEPS).unwrap();
        verify(&p, &truth, &report, STEPS);
        certified += usize::from(report.plan.is_some_and(|x| x.optimal));
        projections += usize::from(report.conclusion != Conclusion::Unknown);
        let mut baseline = Prefix::new(&p);
        baseline.greedy();
        let before = cost(&p, &baseline.selected);
        let result = p.greedy(STEPS / 2).unwrap();
        check_greedy(&p, &result, STEPS / 2);
        let after = result.cost;
        possible += usize::from(truth.optimum.is_some());
        feasible += usize::from(after.is_some());
        if let Some(old) = before {
            let new = after.unwrap_or_else(|| panic!("lost plan on {}", p.id));
            assert!(new <= old, "increased cost on {}", p.id);
            cheaper += usize::from(new < old);
        } else {
            recovered += usize::from(after.is_some());
        }
        old_best += usize::from(before.is_some() && before == truth.optimum);
        if let Some(new) = after {
            let optimum = truth.optimum.unwrap();
            best += usize::from(new == optimum);
            gap += new - optimum;
        }
    }
    println!(
        "{name} seeds={seeds:?} possible={possible} feasible={feasible} recovered={recovered} \
         cheaper={cheaper} old_best={old_best} best={best} gap={gap} \
         joint_certified={certified} joint_projections={projections}"
    );
    assert!(recovered + cheaper > 0);
    assert!(best > old_best);
    assert_eq!(certified, possible);
    assert_eq!(projections as u64, seeds.end - seeds.start);
}

#[test]
fn greedy_plus_never_loses_feasibility_or_increases_cost_on_held_out_cases() {
    paired("held_out", HELD_OUT, instance);
    paired("dense", 20_000..20_064, dense);
    paired("dense_stress", DENSE_STRESS, dense);
    paired("dense_validation", DENSE_VALIDATION, dense);
    let (large, _) = family(24, "triples");
    let short = large.greedy(1).unwrap();
    assert!(short.exhausted && short.steps <= 1 && short.selected.is_none());
}

fn weighted(seed: u64) -> Problem {
    let mut draw = generator(seed);
    let mut p = Problem {
        id: format!("weighted_{seed}"),
        parts: (0..8)
            .map(|i| part(i, [(0, 0), (1, (1 + draw(13)) as u32)]))
            .collect(),
        ..Problem::default()
    };
    for i in 0..8 {
        for j in i + 1..8 {
            if draw(3) == 0 {
                p.forbidden.push(vec![(i, 0), (j, 0)]);
            }
        }
    }
    p
}

#[test]
fn weighted_graphs_need_no_second_probe_but_still_need_proofs() {
    let mut improved = 0;
    let (mut wide_trials, mut repairs, mut interrupted) = (0, 0, 0);
    let mut widths = [0usize; 9];
    for seed in 70_000..70_256 {
        let p = weighted(seed);
        let truth = enumerate(&p);
        let greedy = p.greedy(STEPS / 2).unwrap();
        check_greedy(&p, &greedy, STEPS / 2);
        // Oracle equality is a regression target for this fixed corpus.
        assert_eq!(greedy.cost, truth.optimum, "{}", p.id);
        let short = p.greedy(512).unwrap();
        check_greedy(&p, &short, 512);
        assert_eq!(short.cost, truth.optimum, "{}", p.id);
        wide_trials += greedy.wide_trials;
        repairs += greedy.repairs;
        widths[greedy.widest] += 1;
        assert_eq!(greedy.probes, 0);
        let mut baseline = Prefix::new(&p);
        baseline.greedy();
        let before = cost(&p, &baseline.selected).unwrap();
        let after = greedy.cost.unwrap();
        assert!(after <= before);
        improved += usize::from(after < before);
        if greedy.widest > 2 {
            // Interrupt before, during and after candidate validation.
            // Every completed prefix must survive even a partial exchange.
            let prefix = 2 * (p.parts.len() + p.forbidden.len()) as u64;
            for budget in prefix..greedy.steps.min(2048) {
                let short = p.greedy(budget).unwrap();
                check_greedy(&p, &short, budget);
                assert!(short.cost.is_some_and(|c| c <= before), "{}", p.id);
                interrupted += usize::from(
                    short.exhausted && short.wide_trials > 0 && short.widest < greedy.widest,
                );
            }
        }
        let report = Session::default().solve(&p, STEPS).unwrap();
        verify(&p, &truth, &report, STEPS);
        assert!(report.plan.as_ref().unwrap().optimal);
        assert_eq!(report.conclusion, truth.projection);
    }
    assert!(improved > 0);
    let widest = widths.iter().rposition(|&n| n != 0).unwrap();
    let best = widths.iter().sum::<usize>();
    assert_eq!(best, 256);
    assert!(widest >= 4 && wide_trials > 0 && repairs > 0 && interrupted > 0);
    println!(
        "weighted seeds=70000..70256 best={best} repairs={repairs} wide_trials={wide_trials} \
         widest={widest} width_counts={widths:?} interrupted_wide_trials={interrupted}"
    );
}

#[test]
fn weighted_shared_compensations_charge_each_vertex_once() {
    // K(2,k). Removing even one right vertex requires both left vertices.
    // Only the combined savings of all k removals cover that expense.
    for k in 2..=4 {
        let mut p = Problem {
            id: format!("shared_{k}"),
            parts: (0..k + 2)
                .map(|i| {
                    let weight = if i < 2 { 2 * k - i } else { 4 };
                    part(i, [(0, 0), (1, weight as u32)])
                })
                .collect(),
            forbidden: (0..2)
                .flat_map(|i| (2..k + 2).map(move |j| vec![(i, 0), (j, 0)]))
                .collect(),
            ..Problem::default()
        };
        let right = 4 * k as u64;
        let mut prefix = Prefix::new(&p);
        prefix.greedy();
        assert_eq!(cost(&p, &prefix.selected), Some(right));
        let check = |p: &Problem, optimum| {
            let truth = enumerate(p);
            assert_eq!(truth.optimum, Some(optimum));
            let g = p.greedy(STEPS / 2).unwrap();
            check_greedy(p, &g, STEPS / 2);
            assert_eq!(g.cost, truth.optimum, "{}", p.id);
            let report = Session::default().solve(p, STEPS).unwrap();
            verify(p, &truth, &report, STEPS);
            assert_eq!(report.conclusion, truth.projection);
            report.conclusion
        };
        let original = check(&p, right - 1);
        // A price update reverses the preferred cover but leaves the
        // feasible set unchanged. A hard ternary guard can block it too.
        p.observations.push(Observation {
            id: "surcharge".into(),
            revision: 1,
            standing: Standing::Assumed(2),
            rejects: vec![(0, 1)],
        });
        assert_eq!(check(&p, right), original);
        p.observations.clear();
        p.forbidden.push(vec![(0, 1), (1, 1), (2, 0)]);
        check(&p, right);
    }
}

fn weighted_cover() -> Problem {
    Problem {
        id: "cover".into(),
        parts: [1, 2, 3, 4, 5, 1]
            .into_iter()
            .enumerate()
            .map(|(i, weight)| part(i, [(0, 0), (1, weight)]))
            .collect(),
        forbidden: [(0, 2), (0, 5), (1, 5), (2, 3), (2, 4), (3, 4)]
            .into_iter()
            .map(|(a, b)| vec![(a, 0), (b, 0)])
            .collect(),
        ..Problem::default()
    }
}

#[test]
fn weighted_cover_improves_from_nine_to_eight_by_exchanging_two_choices() {
    let p = weighted_cover();
    // The prefix buys {2,4,5}. No single change can improve it.
    let mut before = Prefix::new(&p);
    before.greedy();
    assert_eq!(cost(&p, &before.selected), Some(9));
    for i in 0..p.parts.len() {
        let mut single = before.selected.clone();
        single[i] ^= 1;
        assert!(cost(&p, &single).is_none_or(|c| c >= 9));
    }
    let truth = enumerate(&p);
    assert_eq!(truth.optimum, Some(8));
    // The full prefix costs 12 option scans and 12 tuple literals.
    // Stopping partway through an exchange must preserve a complete cover.
    for steps in [24, 32, 63, 128, 256, 511, 1024] {
        let short = p.greedy(steps).unwrap();
        check_greedy(&p, &short, steps);
        assert!(matches!(short.cost, Some(8 | 9)));
    }
    let g = p.greedy(STEPS / 2).unwrap();
    check_greedy(&p, &g, STEPS / 2);
    assert!(!g.exhausted);
    assert_eq!(g.cost, truth.optimum);
    assert!(g.trials > 0 && g.repairs > 0);
    // Each vertex has a safe option, so probing cannot shrink a domain.
    assert_eq!(g.probes, 0);
    assert_eq!(p.greedy(256).unwrap().cost, truth.optimum);
    assert_eq!(g.selected.unwrap(), [0, 0, 1, 1, 0, 1]);
    let r = Session::default().solve(&p, STEPS).unwrap();
    verify(&p, &truth, &r, STEPS);
    let plan = r.plan.as_ref().unwrap();
    assert!(plan.optimal && plan.cost == 8);
    assert!(r.verify(&p, STEPS));
    println!(
        "cover greedy={:?} steps={} trials={} probes={} repairs={} certified={} optimum=8",
        g.cost, g.steps, g.trials, g.probes, g.repairs, plan.cost
    );
}

#[test]
fn weighted_cover_under_all_vertex_permutations_and_relabelled_options() {
    let source = weighted_cover();
    // Enumerate the 6! bijections. Reverse the option order at odd
    // positions, reverse the edges, and change the scale and cost origin.
    for mut rank in 0..720 {
        let mut position = [0, 1, 2, 3, 4, 5];
        for n in (2..=position.len()).rev() {
            position.swap(n - 1, rank % n);
            rank /= n;
        }
        let mut p = source.clone();
        p.target = position[source.target];
        for (old, &new) in position.iter().enumerate() {
            let mut vertex = source.parts[old].clone();
            if new % 2 == 1 {
                vertex.options.reverse();
            }
            for option in &mut vertex.options {
                option.cost = 2 * option.cost + 1;
                option.value = format!("state_{}", option.cost);
            }
            p.parts[new] = vertex;
        }
        for row in &mut p.forbidden {
            row.reverse();
            for (i, j) in row {
                *i = position[*i];
                *j ^= *i % 2;
            }
        }
        let g = p.greedy(STEPS / 2).unwrap();
        check_greedy(&p, &g, STEPS / 2);
        assert_eq!(g.cost, enumerate(&p).optimum, "positions {position:?}");
    }
}

#[test]
fn weighted_cover_rechecks_ternary_exclusions_and_empirical_costs() {
    let mut p = weighted_cover();
    p.target = 3;
    p.parts[3].options.push(Variant {
        tool: "alternate".into(),
        value: "v2".into(),
        cost: 3,
    });
    let check = |p: &Problem, expected| {
        let truth = enumerate(p);
        assert_eq!(truth.optimum, Some(expected));
        let g = p.greedy(STEPS / 2).unwrap();
        check_greedy(p, &g, STEPS / 2);
        assert_eq!(g.cost, truth.optimum);
        let report = Session::default().solve(p, STEPS).unwrap();
        verify(p, &truth, &report, STEPS);
        assert_eq!(report.conclusion, truth.projection);
        truth.projection
    };
    check(&p, 7);
    // The cheaper substitute conflicts with the other two choices together.
    p.forbidden.push(vec![(3, 2), (4, 0), (5, 1)]);
    let before = check(&p, 8);
    p.observations.push(Observation {
        id: "price".into(),
        revision: 1,
        standing: Standing::Assumed(2),
        rejects: vec![(3, 1)],
    });
    assert_eq!(check(&p, 9), before);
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
fn check_closed_form_and_reference_policies() {
    for name in ["free", "triples", "chain"] {
        let (p, truth) = family(9, name);
        let enumerated = enumerate(&p);
        assert_eq!(truth.optimum, enumerated.optimum);
        assert_eq!(truth.projection, enumerated.projection);
        for method in METHODS {
            let mut m = Measurements::default();
            m.run(method, &p, &truth, STEPS);
            assert_eq!(m.feasible, 1);
            if matches!(method, "joint" | "repeat") {
                assert_eq!((m.best, m.certified, m.decided), (1, 1, 1));
            } else if method == "greedy_plus" {
                assert_eq!((m.certified, m.decided, m.search), (0, 0, 0));
                assert_eq!(m.gap, 0);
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
    refusals: usize,
    greedy_steps: u64,
    decisions: usize,
    trials: usize,
    probes: usize,
    repairs: usize,
    wide_trials: usize,
    widest: usize,
    exhausted: usize,
    proof: u64,
    checks: u64,
    gap: u64,
    slack: Option<u64>,
}

impl Measurements {
    fn run(&mut self, method: &str, p: &Problem, truth: &Truth, steps: u64) {
        // Same plan allowance for CDCL and the metered greedy pass. The
        // original reference greedy and descend's initial fill are unmetered.
        // Only the joint planner attempts the separate projection proof.
        let budget = steps / 2;
        let selected = match method {
            "greedy_plus" => {
                let start = Instant::now();
                let result = p.greedy(budget).unwrap();
                self.nanos.push(start.elapsed().as_nanos());
                check_greedy(p, &result, budget);
                self.greedy_steps += result.steps;
                self.decisions += result.decisions;
                self.trials += result.trials;
                self.probes += result.probes;
                self.repairs += result.repairs;
                self.wide_trials += result.wide_trials;
                self.widest = self.widest.max(result.widest);
                self.exhausted += usize::from(result.exhausted);
                let Some(selected) = result.selected else {
                    return;
                };
                selected
            }
            "greedy" | "descend" => {
                let start = Instant::now();
                let mut host = Prefix::new(p);
                if method == "greedy" {
                    host.greedy();
                } else {
                    match descend(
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
                    ) {
                        Ok(result) => {
                            assert!(result.steps <= budget);
                            self.search += result.steps;
                        }
                        Err(Refusal::Invalid) => panic!("invalid descent question {}", p.id),
                        Err(_) => {
                            assert!(host.selected.is_empty());
                            self.refusals += 1;
                        }
                    }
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
                if let Some(answer) = report.proof() {
                    for reason in answer.reasons().iter().filter(|r| r.proof.is_some()) {
                        self.checked_reasons += 1;
                        self.minimal += usize::from(reason.smallest);
                    }
                }
                self.questions += report.work.components;
                self.reused += report.work.reused;
                self.search += report.work.search_steps;
                self.greedy_steps += report.work.greedy_steps;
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
    rows.extend([
        ("held_out", 0, STEPS),
        ("impossible", 0, STEPS),
        ("dense_stress", 0, STEPS),
        ("dense_stress", 0, 20_000),
        ("dense_validation", 0, STEPS),
        ("dense_validation", 0, 20_000),
        ("triples", 24, 2),
    ]);
    let Ok(index) = std::env::var("THIS_COMPOSITION_ROW") else {
        println!();
        for i in 0..rows.len() * METHODS.len() {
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
    let (name, n, steps) = rows[i / METHODS.len()];
    let method = METHODS[i % METHODS.len()];
    let mut m = Measurements::default();
    if n == 0 {
        let (seeds, generate): (_, fn(u64) -> Problem) = match name {
            "random" => (0..256, instance),
            "dense_stress" => (DENSE_STRESS, dense),
            "dense_validation" => (DENSE_VALIDATION, dense),
            _ => (HELD_OUT, instance),
        };
        for seed in seeds {
            let p = generate(seed);
            let truth = enumerate(&p);
            if truth.optimum.is_none() == (name == "impossible") {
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
        "row {name} n={n} steps={steps} {method} runs={count} feasible={} invalid={} \
         best={} certified={} projection={} checked_reasons={} minimal={} gap={} slack={} \
         questions_or_components={} reused={} search={} proof={} checks={} \
         p50_ns={} p95_ns={} process_peak_KiB={} descent_refusals={} \
         greedy_steps={} greedy_decisions={} greedy_exhausted={} \
         greedy_trials={} greedy_probes={} greedy_repairs={} greedy_wide_trials={} greedy_widest={}",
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
        if m.refusals == 0 {
            m.search.to_string()
        } else {
            "-".into()
        },
        m.proof,
        m.checks,
        m.nanos[count / 2],
        m.nanos[(95 * count).div_ceil(100) - 1],
        process_peak_kib().map_or_else(|| "-".into(), |x| x.to_string()),
        m.refusals,
        m.greedy_steps,
        m.decisions,
        m.exhausted,
        m.trials,
        m.probes,
        m.repairs,
        m.wide_trials,
        m.widest,
    );
    assert_eq!(m.invalid, 0);
}

// This family has two labels per part and positive vertex weights.
// Enumerate the masks without sharing cost, relation or ranking logic.
#[test]
fn connected_coalitions_match_the_frozen_weighted_product() {
    let mut misses = 0;
    let mut gap = 0;
    let mut short_best = 0;
    for seed in 200_000..204_096 {
        let p = weighted(seed);
        let edges: Vec<u16> = p
            .forbidden
            .iter()
            .map(|row| {
                assert!(row.iter().all(|&(_, j)| j == 0));
                row.iter().fold(0, |mask, &(i, _)| mask | (1 << i))
            })
            .collect();
        let best = (0..1u16 << p.parts.len())
            .filter(|m| edges.iter().all(|edge| m & edge != 0))
            .map(|m| {
                p.parts
                    .iter()
                    .enumerate()
                    .map(|(i, part)| u64::from(part.options[usize::from(m & (1 << i) != 0)].cost))
                    .sum::<u64>()
            })
            .min()
            .unwrap();
        for limit in [512, STEPS / 2] {
            let g = p.greedy(limit).unwrap();
            let c = p.cooperate(limit).unwrap();
            check_greedy(&p, &c, limit);
            assert!(c.coordination_steps <= c.steps);
            assert_eq!(g.steps + c.coordination_steps, c.steps);
            let before = g.cost.unwrap();
            let after = c.cost.unwrap();
            assert!(best <= after && after <= before, "{}", p.id);
            if limit == 512 {
                short_best += usize::from(after == best);
            } else {
                misses += usize::from(before > best);
                gap += before - best;
                assert_eq!(after, best, "{}", p.id);
            }
        }
    }
    assert_eq!((misses, gap), (49, 146));
    println!(
        "weighted 200000..204096 initial_misses={misses} gap={gap} short_best={short_best} full_best=4096"
    );
}

#[test]
fn cooperation_does_not_change_logical_evidence_or_spend_the_proof_budget() {
    use this_inert_generator::descent::composition::Strategy;
    let mut packed = 0;
    for p in (0..64)
        .map(instance)
        .chain((200_000..200_128).map(weighted))
    {
        let truth = enumerate(&p);
        for steps in [0, 7, 101, 1024, STEPS] {
            let mut session = Session::default();
            let exact = session.solve_with(&p, steps, Strategy::Exact).unwrap();
            let joint = Session::default()
                .solve_with(&p, steps, Strategy::Cooperative)
                .unwrap();
            assert_eq!(exact.work.greedy_steps, 0);
            assert_eq!(exact.proof(), joint.proof());
            assert_eq!(exact.conclusion, joint.conclusion);
            assert_eq!(exact.work.proof_decisions, joint.work.proof_decisions);
            for r in [&exact, &joint] {
                verify(&p, &truth, r, steps);
                assert!(r.work.bound_checks <= r.work.checks);
                assert!(r.work.coordination_steps <= r.work.greedy_steps);
                assert!(r.verify(&p, steps), "{}, {steps}, {:?}", p.id, r.strategy());
                if let Some(plan) = &r.plan {
                    if let Some(proof) = &plan.packing {
                        assert!(proof.proves(&p, plan.lower_bound));
                        let mut forged = r.clone();
                        forged
                            .plan
                            .as_mut()
                            .unwrap()
                            .packing
                            .as_mut()
                            .unwrap()
                            .minimum += 1;
                        assert!(!forged.verify(&p, steps));
                        packed += 1;
                    }
                }
            }
        }
    }
    assert!(packed > 0);
}
