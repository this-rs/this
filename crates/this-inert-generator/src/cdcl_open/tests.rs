use super::*;
use crate::cdcl_mrv2;

const AMPLE: Budget = Budget {
    conflicts: 2_000_000,
    decisions: 50_000_000,
    propagations: 2_000_000_000,
    steps: 20_000_000_000,
};
const LOGGED: Options = Options {
    seed: 0,
    proof_literals: 20_000_000,
    branching: Branching::Activity,
    vivify: Vivify::Adaptive,
    probe: false,
    detect_xors: false,
};
const RULES: [Branching; 3] = [
    Branching::Activity,
    Branching::Residual,
    Branching::Lookahead { width: 16 },
];

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = mix(self.0);
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn literal(&mut self, vars: usize) -> i32 {
        let v = 1 + self.below(vars as u64) as i32;
        if self.next() & 1 == 0 { v } else { -v }
    }
    fn three_sat(&mut self, vars: usize, clauses: usize) -> Vec<Vec<i32>> {
        (0..clauses)
            .map(|_| {
                let mut c: Vec<i32> = Vec::new();
                while c.len() < 3 {
                    let l = self.literal(vars);
                    if !c.iter().any(|x| var(*x) == var(l)) {
                        c.push(l);
                    }
                }
                c
            })
            .collect()
    }
}

fn pigeons(pigeons: usize, holes: usize) -> (usize, Vec<Vec<i32>>) {
    let v = |p: usize, h: usize| (p * holes + h + 1) as i32;
    let mut cnf: Vec<Vec<i32>> = (0..pigeons)
        .map(|p| (0..holes).map(|h| v(p, h)).collect())
        .collect();
    for h in 0..holes {
        for a in 0..pigeons {
            for b in a + 1..pigeons {
                cnf.push(vec![-v(a, h), -v(b, h)]);
            }
        }
    }
    (pigeons * holes, cnf)
}

fn truth(vars: usize, clauses: &[Vec<i32>]) -> Vec<Vec<bool>> {
    (0..1u32 << vars)
        .map(|x| (0..vars).map(|i| x & (1 << i) != 0).collect::<Vec<bool>>())
        .filter(|m| model_satisfies(clauses, &[], m))
        .collect()
}

fn holds(model: &[bool], l: i32) -> bool {
    model[var(l) - 1] == (l > 0)
}

#[test]
fn small_formulas_and_assumptions_match_exhaustive_truth() {
    let mut rng = Rng(7);
    let (mut models, mut refutations, mut cores) = (0, 0, 0);
    for case in 0..4000u64 {
        let vars = 1 + rng.below(6) as usize;
        let clauses: Vec<Vec<i32>> = (0..rng.below(16))
            .map(|_| (0..rng.below(4)).map(|_| rng.literal(vars)).collect())
            .collect();
        let assumptions: Vec<i32> = (0..rng.below(4)).map(|_| rng.literal(vars)).collect();
        let all = truth(vars, &clauses);
        let expected = all.iter().any(|m| assumptions.iter().all(|&l| holds(m, l)));
        let mut s = Solver::new(Options {
            seed: case % 3,
            branching: RULES[(case / 3 % 3) as usize],
            ..LOGGED
        });
        s.reserve(vars).unwrap();
        for c in &clauses {
            s.add_clause(c).unwrap();
        }
        match s.solve(&assumptions, AMPLE).unwrap().witness {
            Witness::Model(m) => {
                assert!(expected && model_satisfies(&clauses, &assumptions, &m));
                models += 1;
            }
            Witness::Refuted { core, lemmas } => {
                assert!(!expected, "case {case}: a model exists");
                assert!(core.iter().all(|l| assumptions.contains(l)));
                assert!(!all.iter().any(|m| core.iter().all(|&l| holds(m, l))));
                let lemmas = lemmas.expect("the log is on");
                assert_eq!(
                    rup_refutes(vars, &clauses, &core, &lemmas, 10_000_000),
                    Some(true),
                    "case {case}: {clauses:?} under {assumptions:?}, core {core:?}, {lemmas:?}"
                );
                refutations += 1;
                cores += usize::from(!core.is_empty());
            }
            Witness::Unknown => panic!("case {case} exhausted an ample budget"),
        }
    }
    assert!(models > 500 && refutations > 500 && cores > 100);
}

#[test]
fn agrees_with_the_bounded_kernel_and_its_proofs_replay() {
    let kernel = cdcl_mrv2::Limits {
        conflicts: 100_000,
        decisions: 500_000,
        propagations: 2_000_000,
        steps: 500_000_000,
        proof_literals: 1_000_000,
    };
    let mut rng = Rng(96);
    let (mut sat, mut unsat) = (0, 0);
    for case in 0..60 {
        let vars = 40 + rng.below(57) as usize;
        let cnf = rng.three_sat(vars, vars * 43 / 10);
        let reference = cdcl_mrv2::solve(vars, &cnf, kernel).unwrap().witness;
        match solve(vars, &cnf, AMPLE, LOGGED).unwrap().witness {
            Witness::Model(m) => {
                assert!(model_satisfies(&cnf, &[], &m));
                assert!(
                    !matches!(reference, cdcl_mrv2::Witness::Rup(_)),
                    "case {case}"
                );
                sat += 1;
            }
            Witness::Refuted { core, lemmas } => {
                assert!(core.is_empty());
                assert!(
                    !matches!(reference, cdcl_mrv2::Witness::Model(_)),
                    "case {case}"
                );
                let lemmas = lemmas.unwrap();
                assert_eq!(
                    rup_refutes(vars, &cnf, &[], &lemmas, 2_000_000_000),
                    Some(true)
                );
                unsat += 1;
            }
            Witness::Unknown => panic!("case {case} exhausted an ample budget"),
        }
    }
    assert!(
        sat >= 10 && unsat >= 10,
        "{sat} models, {unsat} refutations"
    );
}

#[cfg(feature = "harness")]
#[test]
fn the_harness_verifier_accepts_its_witnesses() {
    use this_harness::constraint_proof::{Checked, Cnf, Witness as Checkable, verify_witness};
    let (vars, clauses) = pigeons(7, 6);
    let cnf = Cnf { vars, clauses };
    let Witness::Refuted { core, lemmas } =
        solve(vars, &cnf.clauses, AMPLE, LOGGED).unwrap().witness
    else {
        panic!("seven pigeons do not fit six holes");
    };
    assert!(core.is_empty());
    assert_eq!(
        verify_witness(&cnf, Checkable::RupAdditionsV1(lemmas.unwrap())),
        Checked::Unsatisfiable
    );
    let (vars, clauses) = pigeons(6, 6);
    let cnf = Cnf { vars, clauses };
    let Witness::Model(m) = solve(vars, &cnf.clauses, AMPLE, LOGGED).unwrap().witness else {
        panic!("six pigeons fit six holes");
    };
    assert_eq!(
        verify_witness(&cnf, Checkable::Model(m)),
        Checked::Satisfiable
    );
}

#[test]
fn pigeonhole_is_refuted_with_a_replayable_proof() {
    let (vars, cnf) = pigeons(8, 7);
    let a = solve(vars, &cnf, AMPLE, LOGGED).unwrap();
    let Witness::Refuted { core, lemmas } = a.witness else {
        panic!("eight pigeons do not fit seven holes");
    };
    let lemmas = lemmas.unwrap();
    assert!(core.is_empty() && a.metrics.conflicts > 100 && a.metrics.restarts > 0);
    assert_eq!(
        rup_refutes(vars, &cnf, &[], &lemmas, 4_000_000_000),
        Some(true)
    );
    // A proof that skips a step, or a checker short of fuel, is not a refutation.
    assert_eq!(
        rup_refutes(vars, &cnf, &[], &[vec![]], 4_000_000_000),
        Some(false)
    );
    assert_eq!(rup_refutes(vars, &cnf, &[], &lemmas, 1_000), None);
    assert_eq!(rup_refutes(vars, &cnf, &[], &[], 1_000), Some(false));
}

#[test]
fn nothing_caps_the_number_of_variables() {
    // 200 000 variables in one implication chain: far past the kernel's 96.
    let n = 200_000usize;
    let mut s = Solver::new(LOGGED);
    s.reserve(n).unwrap();
    // The unit comes last: the chain is not simplified away as it is added.
    let mut cnf: Vec<Vec<i32>> = (1..n as i32).map(|v| vec![-v, v + 1]).collect();
    cnf.push(vec![1]);
    for c in &cnf {
        s.add_clause(c).unwrap();
    }
    let a = s.solve(&[], AMPLE).unwrap();
    assert!(matches!(&a.witness, Witness::Model(m) if m.len() == n && m.iter().all(|x| *x)));
    assert_eq!(a.metrics.propagations, n as u64 - 1);
    let last = -(n as i32);
    let Witness::Refuted { core, lemmas } = s.solve(&[last], AMPLE).unwrap().witness else {
        panic!("the chain forces its last variable");
    };
    assert_eq!(core, vec![last]);
    assert_eq!(
        rup_refutes(n, &cnf, &core, &lemmas.unwrap(), 10_000_000),
        Some(true)
    );
    assert_eq!(
        cdcl_mrv2::solve(
            n,
            &cnf,
            cdcl_mrv2::Limits {
                conflicts: 1,
                decisions: 1,
                propagations: 1,
                steps: 1,
                proof_literals: 1,
            }
        ),
        Err(Error::InvalidInput)
    );

    // 3 000 variables of random 3-SAT below the threshold.
    let mut rng = Rng(2026);
    let cnf = rng.three_sat(3_000, 10_200);
    let a = solve(3_000, &cnf, AMPLE, Options::default()).unwrap();
    assert!(matches!(&a.witness, Witness::Model(m) if model_satisfies(&cnf, &[], m)));
}

#[test]
fn cardinality_matches_counting() {
    for n in 1..=6usize {
        for k in 0..=n + 1 {
            for kind in 0..3 {
                let mut s = Solver::new(Options::default());
                s.reserve(n).unwrap();
                let xs: Vec<i32> = (1..=n as i32).collect();
                match kind {
                    0 => s.add_at_most(&xs, k).unwrap(),
                    1 => s.add_at_least(&xs, k).unwrap(),
                    _ => s.add_exactly(&xs, k).unwrap(),
                }
                // One solver, every assignment of the counted literals as assumptions.
                for bits in 0..1u32 << n {
                    let assumed: Vec<i32> = xs
                        .iter()
                        .map(|&x| if bits & (1 << (x - 1)) != 0 { x } else { -x })
                        .collect();
                    let count = bits.count_ones() as usize;
                    let expected = match kind {
                        0 => count <= k,
                        1 => count >= k,
                        _ => count == k,
                    };
                    let w = s.solve(&assumed, AMPLE).unwrap().witness;
                    assert_eq!(
                        matches!(w, Witness::Model(_)),
                        expected,
                        "kind {kind}: {count} of {n} against {k}"
                    );
                    assert!(!matches!(w, Witness::Unknown));
                }
            }
        }
    }
    // A range, from one count both ways.
    for n in 0..=6usize {
        for min in 0..=n + 1 {
            for max in 0..=n + 1 {
                let mut s = Solver::new(Options::default());
                s.reserve(n).unwrap();
                let xs: Vec<i32> = (1..=n as i32).collect();
                s.add_between(&xs, min, max).unwrap();
                for bits in 0..1u32 << n {
                    let assumed: Vec<i32> = xs
                        .iter()
                        .map(|&x| if bits & (1 << (x - 1)) != 0 { x } else { -x })
                        .collect();
                    let count = bits.count_ones() as usize;
                    assert_eq!(
                        matches!(s.solve(&assumed, AMPLE).unwrap().witness, Witness::Model(_)),
                        (min..=max).contains(&count),
                        "{count} of {n} within {min}..={max}"
                    );
                }
            }
        }
    }
    // Counting by halves takes far fewer variables than counting one by one: exactly 100
    // of 300, for which a counter along the list takes 25 000.
    let mut s = Solver::new(Options::default());
    s.reserve(300).unwrap();
    let xs: Vec<i32> = (1..=300).collect();
    s.add_exactly(&xs, 100).unwrap();
    assert!(s.vars() < 3_000, "{}", s.vars());
    let Witness::Model(m) = s.solve(&[1, 2, 3, -4], AMPLE).unwrap().witness else {
        panic!("100 of 300 is possible");
    };
    assert_eq!(m[..300].iter().filter(|x| **x).count(), 100);
    assert!(m[0] && m[1] && m[2] && !m[3]);
}

#[test]
fn clauses_added_between_solves_enumerate_every_model() {
    let mut rng = Rng(11);
    for case in 0..60 {
        let vars = 8;
        let mut cnf = rng.three_sat(vars, 18);
        let expected = truth(vars, &cnf).len();
        let mut s = Solver::new(Options {
            branching: RULES[case % 3],
            ..LOGGED
        });
        s.reserve(vars).unwrap();
        for c in &cnf {
            s.add_clause(c).unwrap();
        }
        let mut found = 0;
        loop {
            match s.solve(&[], AMPLE).unwrap().witness {
                Witness::Model(m) => {
                    assert!(model_satisfies(&cnf, &[], &m));
                    found += 1;
                    assert!(found <= expected);
                    // Forbid this model: the next solve keeps what was learned.
                    let block: Vec<i32> = (1..=vars as i32)
                        .map(|v| if m[v as usize - 1] { -v } else { v })
                        .collect();
                    s.add_clause(&block).unwrap();
                    cnf.push(block);
                }
                Witness::Refuted { core, lemmas } => {
                    assert!(core.is_empty());
                    assert_eq!(
                        rup_refutes(vars, &cnf, &[], &lemmas.unwrap(), 10_000_000),
                        Some(true)
                    );
                    break;
                }
                Witness::Unknown => panic!("ample budget"),
            }
        }
        assert_eq!(found, expected);
        // Once refuted, the clauses stay refuted.
        assert!(matches!(
            s.solve(&[1], AMPLE).unwrap().witness,
            Witness::Refuted { core, .. } if core.is_empty()
        ));
    }
}

/// An operation that adds a constraint between two solves without letting go of the kept
/// trail is stopped where the constraint comes in, in a debug build: the constraint would
/// be read against assumptions as if they were facts.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "over kept assumptions")]
fn a_constraint_over_kept_assumptions_is_refused() {
    let mut s = Solver::new(Options::default());
    s.keep_assumptions(true);
    s.reserve(3).unwrap();
    assert!(matches!(
        s.solve(&[1, 2], AMPLE).unwrap().witness,
        Witness::Model(_)
    ));
    s.store_over_the_trail(&[-1, -2, 3]);
}

/// Without kept assumptions the same operation finds the trail at the facts: nothing to
/// refuse.
#[test]
fn a_constraint_on_a_trail_at_the_facts_is_taken() {
    let mut s = Solver::new(Options::default());
    s.reserve(3).unwrap();
    assert!(matches!(
        s.solve(&[1, 2], AMPLE).unwrap().witness,
        Witness::Model(_)
    ));
    s.store_over_the_trail(&[-1, -2, 3]);
    let Witness::Model(model) = s.solve(&[1, 2], AMPLE).unwrap().witness else {
        panic!("3 can hold")
    };
    assert!(model[2]);
}

/// Solve after solve under assumptions that share a prefix, the trail is kept up to where
/// they part: every witness is the one a solver started afresh gives, proofs included, and
/// a solve that differs from the last by its last assumption propagates almost nothing.
#[test]
fn a_trail_kept_between_solves_changes_no_witness() {
    let mut rng = Rng(0x7a11_5ee7_0000_0001);
    let (mut models, mut refutations, mut cut, mut kept, mut anew) = (0, 0, 0, 0u64, 0u64);
    for case in 0..300u64 {
        let vars = 6 + rng.below(10) as usize;
        let clauses: Vec<Vec<i32>> = (0..rng.below(4 * vars as u64))
            .map(|_| (1..=1 + rng.below(3)).map(|_| rng.literal(vars)).collect())
            .collect();
        let all = truth(vars, &clauses);
        let options = Options {
            seed: case % 3,
            branching: RULES[(case / 3 % 3) as usize],
            ..LOGGED
        };
        let mut s = Solver::new(options);
        s.keep_assumptions(true);
        s.reserve(vars).unwrap();
        for c in &clauses {
            s.add_clause(c).unwrap();
        }
        // A sequence of assumption lists: the last one with its tail changed, dropped,
        // extended, or turned around, now and then a list of its own.
        let mut assumptions: Vec<i32> = vec![];
        for _ in 0..12 {
            match rng.below(6) {
                0 => assumptions = (0..rng.below(5)).map(|_| rng.literal(vars)).collect(),
                1 => {
                    assumptions.pop();
                }
                2 => assumptions.push(rng.literal(vars)),
                3 if !assumptions.is_empty() => {
                    let last = assumptions.len() - 1;
                    assumptions[last] = -assumptions[last];
                }
                4 if !assumptions.is_empty() => {
                    let at = rng.below(assumptions.len() as u64) as usize;
                    assumptions[at] = rng.literal(vars);
                }
                _ => {}
            }
            // Now and then a solve cut short first, on these assumptions or on others: what
            // it leaves on the trail is not built upon, and what it does say is true.
            if rng.below(3) == 0 {
                let short = Budget {
                    conflicts: rng.below(3),
                    decisions: rng.below(4),
                    propagations: rng.below(12),
                    steps: u64::MAX,
                };
                let mut first = assumptions.clone();
                if rng.below(2) == 0 {
                    first.push(rng.literal(vars));
                }
                let expected = all.iter().any(|m| first.iter().all(|&l| holds(m, l)));
                match s.solve(&first, short).unwrap().witness {
                    Witness::Model(m) => {
                        assert!(expected && model_satisfies(&clauses, &first, &m), "{case}")
                    }
                    Witness::Refuted { .. } => assert!(!expected, "case {case}: a model exists"),
                    Witness::Unknown => cut += 1,
                }
            }
            let attempt = s.solve(&assumptions, AMPLE).unwrap();
            // The same question to a solver that knows nothing of the ones before.
            let mut fresh = Solver::new(options);
            fresh.reserve(vars).unwrap();
            for c in &clauses {
                fresh.add_clause(c).unwrap();
            }
            let alone = fresh.solve(&assumptions, AMPLE).unwrap();
            let expected = all.iter().any(|m| assumptions.iter().all(|&l| holds(m, l)));
            match (&attempt.witness, &alone.witness) {
                (Witness::Model(m), Witness::Model(_)) => {
                    assert!(
                        expected && model_satisfies(&clauses, &assumptions, m),
                        "{case}"
                    );
                    models += 1;
                }
                (Witness::Refuted { core, lemmas }, Witness::Refuted { .. }) => {
                    assert!(!expected, "case {case}: a model exists");
                    assert!(core.iter().all(|l| assumptions.contains(l)));
                    assert!(!all.iter().any(|m| core.iter().all(|&l| holds(m, l))));
                    let lemmas = lemmas.as_ref().expect("the log is on");
                    assert_eq!(
                        rup_refutes(vars, &clauses, core, lemmas, 10_000_000),
                        Some(true),
                        "case {case}: {clauses:?} under {assumptions:?}, core {core:?}"
                    );
                    refutations += 1;
                }
                (kept, alone) => panic!("case {case}: {kept:?} kept, {alone:?} afresh"),
            }
            kept += attempt.metrics.propagations;
            anew += alone.metrics.propagations;
        }
    }
    println!(
        "{models} models and {refutations} refutations, {cut} solves cut short in between; \
         {kept} propagations with the trail kept, {anew} afresh"
    );
    assert!(models > 1_000 && refutations > 1_000 && cut > 150);
    assert!(kept * 10 < anew * 8, "{kept} {anew}");

    // A conflict met with no conflict left to spend is not recorded: the trail that met it
    // is not kept, or the same assumptions would then be given a model.
    let mut s = Solver::new(LOGGED);
    s.keep_assumptions(true);
    s.reserve(3).unwrap();
    for c in [[-1, 2], [-1, -2]] {
        s.add_clause(&c).unwrap();
    }
    let none = Budget {
        conflicts: 0,
        ..AMPLE
    };
    assert_eq!(s.solve(&[3, 1], none).unwrap().witness, Witness::Unknown);
    let Witness::Refuted { core, .. } = s.solve(&[3, 1], AMPLE).unwrap().witness else {
        panic!("1 cannot be")
    };
    assert_eq!(core, vec![1]);

    // What is added or changed between two solves meets the assumptions that were kept: a
    // clause, a sum, a sum brought down, a parity.
    for change in ["clause", "sum", "tighter", "parity"] {
        let mut s = Solver::new(Options::default());
        s.keep_assumptions(true);
        s.reserve(3).unwrap();
        let terms = [
            (1, Term::Literal(1)),
            (1, Term::Literal(2)),
            (1, Term::Literal(3)),
        ];
        let loose = s.add_linear(&terms, 2, None).unwrap();
        assert!(matches!(
            s.solve(&[1, 2], AMPLE).unwrap().witness,
            Witness::Model(_)
        ));
        match change {
            "clause" => s.add_clause(&[-1, -2]).unwrap(),
            "sum" => drop(s.add_linear(&terms, 1, None).unwrap()),
            "tighter" => assert!(s.tighten(loose, 1)),
            _ => drop(s.add_xor(&[1, 2], true).unwrap()),
        }
        assert!(
            matches!(
                s.solve(&[1, 2], AMPLE).unwrap().witness,
                Witness::Refuted { .. }
            ),
            "{change}"
        );
        // And the solver is not left refuted for good by what the assumptions held.
        assert!(
            matches!(s.solve(&[1], AMPLE).unwrap().witness, Witness::Model(_)),
            "{change}"
        );
    }

    // Parities found among the clauses, with assumptions kept: what they implied is implied
    // again, from reasons that still stand.
    let gate = [[1, 2, -3], [1, -2, 3], [-1, 2, 3], [-1, -2, -3]];
    let mut s = Solver::new(Options::default());
    s.keep_assumptions(true);
    s.reserve(3).unwrap();
    for c in gate {
        s.add_clause(&c).unwrap();
    }
    assert!(matches!(
        s.solve(&[1, 2], AMPLE).unwrap().witness,
        Witness::Model(_)
    ));
    assert_eq!(s.detect_xors(), 1);
    let Witness::Refuted { mut core, .. } = s.solve(&[1, 2, 3], AMPLE).unwrap().witness else {
        panic!("an even number of the three hold")
    };
    core.sort_unstable();
    assert_eq!(core, vec![1, 2, 3]);

    // A hundred thousand assumptions, then the same but the last: the second solve costs
    // what the last assumption costs, not what all of them do.
    let n = 100_000usize;
    let mut s = Solver::new(LOGGED);
    s.keep_assumptions(true);
    s.reserve(n + 1).unwrap();
    for v in 1..n as i32 {
        s.add_clause(&[-v, v + 1]).unwrap();
    }
    let selectors: Vec<i32> = (1..=n as i32).collect();
    let first = s.solve(&selectors, AMPLE).unwrap();
    assert!(matches!(first.witness, Witness::Model(_)));
    let mut again = selectors.clone();
    again.push(n as i32 + 1);
    let second = s.solve(&again, AMPLE).unwrap();
    assert!(matches!(second.witness, Witness::Model(_)));
    println!(
        "{} propagations and {} steps for the first solve, {} and {} for the second",
        first.metrics.propagations,
        first.metrics.steps,
        second.metrics.propagations,
        second.metrics.steps
    );
    assert!(second.metrics.propagations * 1_000 < first.metrics.propagations);
    assert!(second.metrics.steps * 100 < first.metrics.steps);
    // Turned around at the first assumption, everything is decided again.
    again[0] = -again[0];
    let third = s.solve(&again, AMPLE).unwrap();
    assert!(matches!(third.witness, Witness::Model(_)));
    assert!(third.metrics.propagations * 2 > first.metrics.propagations);
    // Unless asked for, nothing is kept: a solve leaves the trail at the facts.
    s.keep_assumptions(false);
    let plain = s.solve(&again, AMPLE).unwrap();
    let same = s.solve(&again, AMPLE).unwrap();
    assert_eq!(plain.metrics.propagations, same.metrics.propagations);
    assert!(same.metrics.propagations * 2 > first.metrics.propagations);
}

#[test]
fn a_variable_created_between_solves_is_decided_like_the_others() {
    let mut rng = Rng(13);
    let (mut models, mut pinned) = (0, 0);
    for case in 0..30 {
        let vars = 8;
        let mut cnf = rng.three_sat(vars, 14);
        for branching in RULES {
            let mut s = Solver::new(Options {
                branching,
                ..LOGGED
            });
            s.reserve(vars).unwrap();
            for c in &cnf {
                s.add_clause(c).unwrap();
            }
            let before = matches!(s.solve(&[], AMPLE).unwrap().witness, Witness::Model(_));
            assert_eq!(before, !truth(vars, &cnf).is_empty(), "case {case}");
            // No clause holds the new variable yet: the rule has nothing to read about it.
            let fresh = s.new_var().unwrap();
            match s.solve(&[], AMPLE).unwrap().witness {
                Witness::Model(m) => {
                    assert!(before && m.len() == vars + 1 && model_satisfies(&cnf, &[], &m));
                    models += 1;
                }
                Witness::Refuted { core, .. } => assert!(!before && core.is_empty()),
                Witness::Unknown => panic!("ample budget"),
            }
            // Then it is tied to the others, and the answer follows the truth table.
            s.add_clause(&[-fresh, 1]).unwrap();
            s.add_clause(&[-fresh, -2]).unwrap();
            let expected = truth(vars, &cnf).iter().any(|m| m[0] && !m[1]);
            match s.solve(&[fresh], AMPLE).unwrap().witness {
                Witness::Model(m) => assert!(expected && m[0] && !m[1] && m[vars]),
                Witness::Refuted { core, .. } => {
                    assert!(!expected && (core.is_empty() || core == vec![fresh]));
                    pinned += usize::from(!core.is_empty());
                }
                Witness::Unknown => panic!("ample budget"),
            }
        }
        cnf.clear();
    }
    assert!(
        models >= 30 && pinned >= 3,
        "{models} models, {pinned} cores"
    );
}

#[test]
fn every_limit_ends_in_unknown_and_the_solver_stays_usable() {
    let (vars, cnf) = pigeons(7, 6);
    for branching in RULES {
        every_limit_holds(vars, &cnf, branching);
    }
    // A proof log that fills up ends the search, as in the kernel.
    let short = Options {
        proof_literals: 40,
        ..Options::default()
    };
    assert_eq!(
        solve(vars, &cnf, AMPLE, short).unwrap().witness,
        Witness::Unknown
    );
}

fn every_limit_holds(vars: usize, cnf: &[Vec<i32>], branching: Branching) {
    let mut s = Solver::new(Options {
        branching,
        ..Options::default()
    });
    s.reserve(vars).unwrap();
    for c in cnf {
        s.add_clause(c).unwrap();
    }
    for budget in [
        Budget {
            conflicts: 5,
            ..AMPLE
        },
        Budget {
            decisions: 3,
            ..AMPLE
        },
        Budget {
            propagations: 10,
            ..AMPLE
        },
        Budget {
            steps: 200,
            ..AMPLE
        },
        Budget {
            conflicts: 0,
            decisions: 0,
            propagations: 0,
            steps: 0,
        },
    ] {
        let a = s.solve(&[], budget).unwrap();
        assert_eq!(a.witness, Witness::Unknown, "{branching:?} {budget:?}");
        assert!(a.metrics.conflicts <= budget.conflicts);
        assert!(a.metrics.decisions <= budget.decisions);
        // These two are checked between units of work: one unit of slack.
        assert!(a.metrics.propagations <= budget.propagations + vars as u64);
        assert!(a.metrics.steps <= budget.steps + 10_000);
    }
    assert!(matches!(
        s.solve(&[], AMPLE).unwrap().witness,
        Witness::Refuted { lemmas: None, .. }
    ));
}

#[test]
fn the_search_is_deterministic_and_a_seed_changes_the_model() {
    let mut rng = Rng(5);
    let cnf = rng.three_sat(200, 400);
    let run = |seed| {
        solve(
            200,
            &cnf,
            AMPLE,
            Options {
                seed,
                ..Options::default()
            },
        )
        .unwrap()
    };
    assert_eq!(run(0), run(0));
    assert_eq!(run(9), run(9));
    for branching in RULES {
        let run = || {
            let options = Options {
                seed: 3,
                branching,
                ..LOGGED
            };
            solve(200, &cnf, AMPLE, options).unwrap()
        };
        let first = run();
        assert!(matches!(&first.witness, Witness::Model(m) if model_satisfies(&cnf, &[], m)));
        assert_eq!(first, run());
        assert_eq!(
            first.metrics.tries > 0,
            matches!(branching, Branching::Lookahead { .. })
        );
    }
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..8 {
        let Witness::Model(m) = run(seed).witness else {
            panic!("an easy formula");
        };
        assert!(model_satisfies(&cnf, &[], &m));
        seen.insert(m);
    }
    assert!(
        seen.len() >= 6,
        "{} distinct models for 8 seeds",
        seen.len()
    );

    // A preference is followed wherever the clauses leave the choice, whatever the rule.
    for branching in RULES {
        let mut s = Solver::new(Options {
            branching,
            ..Options::default()
        });
        s.reserve(6).unwrap();
        s.add_clause(&[1, 2]).unwrap();
        for l in [-1, 2, 3, -4, 5, 6] {
            s.prefer(l).unwrap();
        }
        assert_eq!(
            s.solve(&[], AMPLE).unwrap().witness,
            Witness::Model(vec![false, true, true, false, true, true])
        );
    }
}

#[test]
fn a_rule_that_reads_the_formula_refutes_in_fewer_conflicts_and_hides_none() {
    let mut rng = Rng(4_300);
    // Conflicts spent on the refutations, per rule.
    let mut spent = [0u64; 3];
    let (mut sat, mut unsat) = (0, 0);
    for case in 0..40 {
        let vars = 60 + rng.below(37) as usize;
        let cnf = rng.three_sat(vars, vars * 43 / 10);
        let mut verdicts = vec![];
        for (rule, &branching) in RULES.iter().enumerate() {
            let options = Options {
                branching,
                ..LOGGED
            };
            let a = solve(vars, &cnf, AMPLE, options).unwrap();
            match a.witness {
                Witness::Model(m) => {
                    assert!(model_satisfies(&cnf, &[], &m), "case {case}");
                    verdicts.push(true);
                }
                Witness::Refuted { core, lemmas } => {
                    let lemmas = lemmas.expect("the log is on");
                    assert!(core.is_empty());
                    assert_eq!(
                        rup_refutes(vars, &cnf, &[], &lemmas, 2_000_000_000),
                        Some(true),
                        "case {case}, {branching:?}"
                    );
                    // One lemma per conflict, the empty clause for the last one: a try
                    // that fails is a conflict like any other, counted and replayable.
                    assert_eq!(lemmas.len() as u64, a.metrics.conflicts);
                    spent[rule] += a.metrics.conflicts;
                    verdicts.push(false);
                }
                Witness::Unknown => panic!("case {case} exhausted an ample budget"),
            }
        }
        assert!(verdicts.iter().all(|v| *v == verdicts[0]), "case {case}");
        if verdicts[0] {
            sat += 1;
        } else {
            unsat += 1;
        }
    }
    assert!(sat >= 8 && unsat >= 8, "{sat} models, {unsat} refutations");
    let [activity, residual, lookahead] = spent;
    println!("conflicts on {unsat} refutations: {activity} {residual} {lookahead}");
    assert!(residual * 4 < activity * 3, "{residual} against {activity}");
    assert!(
        lookahead * 4 < residual * 3,
        "{lookahead} against {residual}"
    );
}

#[test]
fn the_learned_database_is_reduced_without_changing_answers() {
    let mut rng = Rng(77);
    let (mut refuted, mut reduced) = (0, 0);
    for _ in 0..12 {
        let vars = 110;
        let cnf = rng.three_sat(vars, 520);
        let mut s = Solver::new(LOGGED);
        s.reduce_at = 30;
        s.reserve(vars).unwrap();
        for c in &cnf {
            s.add_clause(c).unwrap();
        }
        let a = s.solve(&[], AMPLE).unwrap();
        reduced += a.metrics.reductions;
        match a.witness {
            Witness::Model(m) => assert!(model_satisfies(&cnf, &[], &m)),
            Witness::Refuted { core, lemmas } => {
                assert!(core.is_empty());
                assert_eq!(
                    rup_refutes(vars, &cnf, &[], &lemmas.unwrap(), 4_000_000_000),
                    Some(true)
                );
                refuted += 1;
            }
            Witness::Unknown => panic!("ample budget"),
        }
    }
    assert!(
        refuted >= 3 && reduced >= 10,
        "{refuted} refuted, {reduced} reductions"
    );

    // The lookahead's index of the given clauses follows the reductions.
    let (mut refuted, mut reduced) = (0, 0);
    for _ in 0..6 {
        let vars = 150;
        let cnf = rng.three_sat(vars, 690);
        let mut s = Solver::new(Options {
            branching: Branching::Lookahead { width: 8 },
            ..LOGGED
        });
        s.reduce_at = 30;
        s.reserve(vars).unwrap();
        for c in &cnf {
            s.add_clause(c).unwrap();
        }
        let a = s.solve(&[], AMPLE).unwrap();
        reduced += a.metrics.reductions;
        match a.witness {
            Witness::Model(m) => assert!(model_satisfies(&cnf, &[], &m)),
            Witness::Refuted { core, lemmas } => {
                assert!(core.is_empty());
                assert_eq!(
                    rup_refutes(vars, &cnf, &[], &lemmas.unwrap(), 4_000_000_000),
                    Some(true)
                );
                refuted += 1;
            }
            Witness::Unknown => panic!("ample budget"),
        }
    }
    println!("lookahead: {refuted} refuted, {reduced} reductions");
    assert!(refuted >= 2 && reduced >= 4);
}

#[test]
fn malformed_input_fails_closed() {
    let mut s = Solver::new(Options::default());
    s.reserve(2).unwrap();
    for l in [0, 3, -3, i32::MIN] {
        assert_eq!(s.add_clause(&[1, l]), Err(Error::InvalidInput));
        assert_eq!(s.solve(&[l], AMPLE), Err(Error::InvalidInput));
        assert_eq!(s.add_at_most(&[1, l], 1), Err(Error::InvalidInput));
        assert_eq!(s.add_xor(&[1, l], true), Err(Error::InvalidInput));
        assert_eq!(s.prefer(l), Err(Error::InvalidInput));
    }
    // Nothing was added by the refused calls.
    assert!(matches!(
        s.solve(&[-1, -2], AMPLE).unwrap().witness,
        Witness::Model(m) if m == vec![false, false]
    ));
    assert_eq!(
        solve(0, &[], AMPLE, Options::default()).unwrap().witness,
        Witness::Model(vec![])
    );
    assert!(matches!(
        solve(0, &[vec![]], AMPLE, LOGGED).unwrap().witness,
        Witness::Refuted { core, lemmas: Some(l) } if core.is_empty() && l == vec![Vec::<i32>::new()]
    ));
    assert_eq!(luby_prefix(), [1, 1, 2, 1, 1, 2, 4, 1, 1, 2, 1, 1, 2, 4, 8]);
}

fn luby_prefix() -> [u64; 15] {
    std::array::from_fn(|i| luby(i as u64))
}

/// Sizes the kernel refuses, timed. Not a pass/fail check of speed:
/// One assumption per clause, as a caller that wants to name the clauses in conflict does:
/// the search must not get lost in them.
#[test]
fn many_assumptions_cost_few_more_conflicts_than_plain_clauses() {
    let mut rng = Rng(5);
    let (mut plain, mut assumed) = (0, 0);
    for _ in 0..3 {
        let vars = 180;
        let cnf = rng.three_sat(vars, vars * 45 / 10);
        plain += solve(vars, &cnf, AMPLE, Options::default())
            .unwrap()
            .metrics
            .conflicts;
        let mut s = Solver::default();
        s.reserve(vars + cnf.len()).unwrap();
        let selectors: Vec<i32> = (0..cnf.len()).map(|i| (vars + i + 1) as i32).collect();
        for (c, &selector) in cnf.iter().zip(&selectors) {
            s.add_clause(&[c.clone(), vec![-selector]].concat())
                .unwrap();
        }
        let a = s.solve(&selectors, AMPLE).unwrap();
        assumed += a.metrics.conflicts;
        match a.witness {
            Witness::Model(m) => assert!(model_satisfies(&cnf, &selectors, &m)),
            Witness::Refuted { core, .. } => {
                let named: Vec<Vec<i32>> = core
                    .iter()
                    .map(|&s| cnf[s as usize - vars - 1].clone())
                    .collect();
                let again = solve(vars, &named, AMPLE, Options::default()).unwrap();
                assert!(matches!(again.witness, Witness::Refuted { .. }));
            }
            Witness::Unknown => panic!("within an ample budget"),
        }
    }
    println!("conflicts: plain {plain}, one assumption per clause {assumed}");
    assert!(assumed < 2 * plain, "{plain} {assumed}");
}

#[test]
fn a_replay_says_what_it_spent() {
    let (vars, cnf) = pigeons(5, 4);
    let a = solve(vars, &cnf, AMPLE, LOGGED).unwrap();
    let Witness::Refuted { lemmas, .. } = a.witness else {
        panic!("five pigeons do not fit")
    };
    let lemmas = lemmas.unwrap();
    let mut checks = 1_000_000;
    assert_eq!(
        rup_replay(vars, &cnf, &[], &lemmas, &mut checks),
        Some(true)
    );
    let spent = 1_000_000 - checks;
    assert!(spent > 0);
    assert_eq!(rup_refutes(vars, &cnf, &[], &lemmas, spent), Some(true));
    assert_eq!(rup_refutes(vars, &cnf, &[], &lemmas, spent - 1), None);
}

/// `cargo test --release -p this-inert-generator scale_probe -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, to run by hand in release"]
fn scale_probe() {
    let bounded = Budget {
        conflicts: 400_000,
        ..AMPLE
    };
    let timed = |name: &str, vars: usize, cnf: &[Vec<i32>], options: Options| {
        let start = std::time::Instant::now();
        let a = solve(vars, cnf, bounded, options).unwrap();
        let ms = start.elapsed().as_millis();
        let verdict = match &a.witness {
            Witness::Model(m) => {
                assert!(model_satisfies(cnf, &[], m));
                "model"
            }
            Witness::Refuted { .. } => "refuted",
            Witness::Unknown => "unknown",
        };
        println!(
            "{name}: {vars} variables, {} clauses: {verdict} in {ms} ms, {:?}",
            cnf.len(),
            a.metrics
        );
        a
    };
    let mut rng = Rng(1);
    for (vars, ratio) in [(100_000, 30), (1_000_000, 30), (300, 42), (300, 46)] {
        let cnf = rng.three_sat(vars, vars * ratio / 10);
        timed("random 3-SAT", vars, &cnf, Options::default());
    }
    for holes in [8, 9] {
        let (vars, cnf) = pigeons(holes + 1, holes);
        let a = timed("pigeonhole", vars, &cnf, LOGGED);
        if let Witness::Refuted { core, lemmas } = a.witness {
            let lemmas = lemmas.unwrap();
            let start = std::time::Instant::now();
            let checked = rup_refutes(vars, &cnf, &core, &lemmas, u64::MAX);
            println!(
                "  proof of {} lemmas replayed: {checked:?} in {} ms",
                lemmas.len(),
                start.elapsed().as_millis()
            );
        }
        let start = std::time::Instant::now();
        let k = cdcl_mrv2::solve(
            vars,
            &cnf,
            cdcl_mrv2::Limits {
                conflicts: 100_000,
                decisions: 500_000,
                propagations: 2_000_000,
                steps: 500_000_000,
                proof_literals: 1_000_000,
            },
        )
        .unwrap();
        println!(
            "  bounded kernel: {} in {} ms, {:?}",
            match k.witness {
                cdcl_mrv2::Witness::Model(_) => "model",
                cdcl_mrv2::Witness::Rup(_) => "refuted",
                cdcl_mrv2::Witness::Unknown => "unknown",
            },
            start.elapsed().as_millis(),
            k.metrics
        );
    }
}

/// Random sums of literals and numbers, some under a guard, against every assignment; the
/// clauses they gave are implied, and the refutation replays from them.
#[test]
fn sums_match_adding_up_and_their_proofs_replay() {
    let mut rng = Rng(77);
    let (mut models, mut refuted, mut given) = (0, 0, 0);
    for round in 0..1_500 {
        let mut s = Solver::new(if round % 2 == 0 {
            LOGGED
        } else {
            Options::default()
        });
        let mut cnf = vec![];
        let flags = 1 + rng.below(4) as usize;
        s.reserve(flags).unwrap();
        let mut numbers = vec![];
        for _ in 0..rng.below(3) {
            let min = rng.below(9) as i64 - 4;
            let n = s.new_number(min, min + rng.below(4) as i64).unwrap();
            for v in n.min + 2..=n.max {
                cnf.push(vec![-n.at_least(v).unwrap(), n.at_least(v - 1).unwrap()]);
            }
            numbers.push(n);
        }
        let mut sums = vec![];
        for _ in 0..1 + rng.below(4) {
            let terms: Vec<(i64, Term)> = (0..1 + rng.below(5))
                .map(|_| {
                    let weight = rng.below(13) as i64 - 6;
                    let term = match numbers.get(rng.below(4) as usize) {
                        Some(&n) => Term::Number(n),
                        None => Term::Literal(rng.literal(flags)),
                    };
                    (weight, term)
                })
                .collect();
            let bound = rng.below(25) as i64 - 14;
            let guard = (rng.below(3) == 0).then(|| rng.literal(flags));
            sums.push((terms, bound, guard));
        }
        let vars = s.vars();
        for _ in 0..rng.below(4) {
            let c: Vec<i32> = (0..1 + rng.below(3)).map(|_| rng.literal(vars)).collect();
            s.add_clause(&c).unwrap();
            cnf.push(c);
        }
        for (terms, bound, guard) in &sums {
            s.add_linear(terms, *bound, *guard).unwrap();
        }
        let holds = |m: &[bool]| {
            sums.iter().all(|(terms, bound, guard)| {
                let total: i64 = terms
                    .iter()
                    .map(|&(w, t)| {
                        w * match t {
                            Term::Literal(l) => i64::from(holds(m, l)),
                            Term::Number(n) => n.read(m),
                        }
                    })
                    .sum();
                guard.is_some_and(|g| !holds(m, g)) || total <= *bound
            })
        };
        let assumptions: Vec<i32> = (0..rng.below(3)).map(|_| rng.literal(vars)).collect();
        let possible = truth(vars, &cnf)
            .iter()
            .any(|m| holds(m) && assumptions.iter().all(|&l| self::holds(m, l)));
        match s.solve(&assumptions, AMPLE).unwrap().witness {
            Witness::Model(m) => {
                assert!(model_satisfies(&cnf, &assumptions, &m) && holds(&m));
                models += 1;
            }
            Witness::Refuted { core, lemmas } => {
                assert!(!possible, "{cnf:?} {sums:?} {assumptions:?}");
                refuted += 1;
                let Some(lemmas) = lemmas else { continue };
                let mut all = cnf.clone();
                for (source, clause) in s.axioms() {
                    let Source::Sum(i) = *source else {
                        panic!("no rule here")
                    };
                    let (terms, bound, guard) = &sums[i];
                    assert!(sum_implies(terms, *bound, *guard, clause), "{clause:?}");
                    given += 1;
                    all.push(clause.clone());
                }
                assert_eq!(
                    rup_refutes(vars, &all, &core, &lemmas, u64::MAX),
                    Some(true),
                    "{cnf:?} {sums:?} {assumptions:?}"
                );
            }
            Witness::Unknown => panic!("an ample budget"),
        }
    }
    assert!(
        models > 300 && refuted > 300 && given > 300,
        "{models} {refuted} {given}"
    );
}

/// Sums kept across solves, clauses and restarts: a knapsack brought down to its best value.
#[test]
fn a_knapsack_is_brought_down_to_its_best() {
    let mut rng = Rng(5150);
    for _ in 0..12 {
        let items: Vec<(i64, i64)> = (0..14)
            .map(|_| (5 + rng.below(60) as i64, 5 + rng.below(60) as i64))
            .collect();
        let room = items.iter().map(|i| i.0).sum::<i64>() / 3;
        let best = (0..1u32 << items.len())
            .filter_map(|bits| {
                let taken = || items.iter().enumerate().filter(|(i, _)| bits >> i & 1 == 1);
                (taken().map(|(_, i)| i.0).sum::<i64>() <= room)
                    .then(|| taken().map(|(_, i)| i.1).sum::<i64>())
            })
            .max()
            .unwrap();
        let mut s = Solver::default();
        s.reserve(items.len()).unwrap();
        let of = |pick: fn(&(i64, i64)) -> i64, sign: i64| -> Vec<(i64, Term)> {
            items
                .iter()
                .enumerate()
                .map(|(i, x)| (sign * pick(x), Term::Literal(i as i32 + 1)))
                .collect()
        };
        s.add_linear(&of(|i| i.0, 1), room, None).unwrap();
        let mut found = -1;
        while let Witness::Model(m) = s.solve(&[], AMPLE).unwrap().witness {
            let value: i64 = (0..items.len()).filter(|&i| m[i]).map(|i| items[i].1).sum();
            assert!(value > found);
            found = value;
            s.add_linear(&of(|i| i.1, -1), -found - 1, None).unwrap();
        }
        assert_eq!(found, best);
    }
}

#[test]
fn a_sum_that_makes_no_sense_is_refused() {
    let mut s = Solver::default();
    let x = s.new_var().unwrap();
    for terms in [
        vec![(1, Term::Literal(0))],
        vec![(1, Term::Literal(2))],
        vec![(i64::MIN, Term::Literal(x))],
        vec![(i64::MAX, Term::Literal(x)), (i64::MAX, Term::Literal(-x))],
        vec![(1, Term::Number(Number::over(5, 0, 9)))],
    ] {
        assert_eq!(s.add_linear(&terms, 0, None), Err(Error::InvalidInput));
    }
    assert_eq!(s.add_linear(&[], 0, Some(7)), Err(Error::InvalidInput));
    assert_eq!(s.new_number(3, 2), Err(Error::InvalidInput));
    assert_eq!(s.new_number(i64::MIN, i64::MAX), Err(Error::InvalidInput));
    // Nothing to add: 0 is at most 0, and never at most -1.
    s.add_linear(&[], 0, None).unwrap();
    assert!(matches!(
        s.solve(&[], AMPLE).unwrap().witness,
        Witness::Model(_)
    ));
    s.add_linear(&[], -1, Some(x)).unwrap();
    let Witness::Refuted { core, .. } = s.solve(&[x], AMPLE).unwrap().witness else {
        panic!("the guard cannot hold")
    };
    assert_eq!(core, vec![x]);
}

// ---- two rules in turns ----

/// Whether the answer is a model. Nothing is taken on trust: a model is replayed on the
/// clauses and a refutation step by step.
fn settled(vars: usize, cnf: &[Vec<i32>], attempt: &Attempt) -> bool {
    match &attempt.witness {
        Witness::Model(model) => {
            assert!(model_satisfies(cnf, &[], model));
            true
        }
        Witness::Refuted { core, lemmas } => {
            assert!(core.is_empty());
            let lemmas = lemmas.as_ref().expect("the log was on");
            assert_eq!(rup_refutes(vars, cnf, &[], lemmas, u64::MAX), Some(true));
            false
        }
        Witness::Unknown => panic!("unresolved within an ample budget"),
    }
}

#[test]
fn turns_of_any_length_answer_like_exhaustive_truth() {
    let mut rng = Rng(31);
    let (mut sat, mut unsat, mut read) = (0, 0, 0);
    for case in 0..720usize {
        let vars = 5 + case % 7;
        let cnf = rng.three_sat(vars, vars * 43 / 10 + case % 5);
        // From turns of one step, which change hands at every unit of work, to turns no
        // search of this size reaches the end of.
        let first = [1, 3, 40, 1_500][case % 4];
        let readings = [0, 1, 4][case / 4 % 3];
        let options = Options {
            branching: RULES[case / 12 % 3],
            ..LOGGED
        };
        let attempt = by_turns(vars, &cnf, AMPLE, options, first, readings).unwrap();
        let model = settled(vars, &cnf, &attempt);
        assert_eq!(model, !truth(vars, &cnf).is_empty(), "case {case}");
        assert_eq!(
            by_turns(vars, &cnf, AMPLE, options, first, readings).unwrap(),
            attempt,
            "case {case}: the same call, another answer"
        );
        sat += u32::from(model);
        unsat += u32::from(!model);
        read += u32::from(attempt.metrics.tries > 0);
    }
    assert!(
        sat > 150 && unsat > 150 && read > 150,
        "{sat} {unsat} {read}"
    );
}

#[test]
fn turns_cost_a_small_multiple_of_the_better_rule() {
    let (vars, cnf) = pigeons(8, 7);
    let alone = |branching| {
        let options = Options {
            branching,
            ..LOGGED
        };
        solve(vars, &cnf, AMPLE, options).unwrap().metrics.steps
    };
    let (by_activity, by_lookahead) = (
        alone(Branching::Activity),
        alone(Branching::Lookahead { width: 16 }),
    );
    let turns = solve_by_turns(vars, &cnf, AMPLE, LOGGED).unwrap();
    assert!(!settled(vars, &cnf, &turns) && turns.metrics.tries > 0);
    let spent = turns.metrics.steps;
    // The premise: on pigeons the lookahead is the rule, by far.
    assert!(
        4 * by_lookahead < by_activity,
        "{by_lookahead} {by_activity}"
    );
    // When the lookahead answers, activity has had the same turns and one more: at most
    // twice the steps, and a first turn.
    assert!(
        spent <= 3 * by_lookahead + 2 * FIRST_TURN,
        "{spent} {by_lookahead}"
    );
    assert!(2 * spent < by_activity, "{spent} {by_activity}");
    // Activity goes first: what it settles within its first turn is settled as by `solve`,
    // to the step, on a formula small enough for a lookahead turn to be within means.
    let mut rng = Rng(9);
    let (easy_vars, easy) = (60, rng.three_sat(60, 258));
    assert!(READINGS * (3 * easy.len() + easy_vars) as u64 <= FIRST_TURN);
    let whole = solve(easy_vars, &easy, AMPLE, LOGGED).unwrap();
    assert!(whole.metrics.conflicts > 0 && whole.metrics.steps < FIRST_TURN);
    assert_eq!(
        solve_by_turns(easy_vars, &easy, AMPLE, LOGGED).unwrap(),
        whole
    );
    // The rule that reads the formula is the caller's: `Residual` tries nothing.
    let residual = Options {
        branching: Branching::Residual,
        ..LOGGED
    };
    let turns = solve_by_turns(vars, &cnf, AMPLE, residual).unwrap();
    assert!(!settled(vars, &cnf, &turns) && turns.metrics.tries == 0);
}

#[test]
fn a_search_taken_up_again_is_a_search_from_the_same_solver() {
    let mut rng = Rng(9);
    let cnf = rng.three_sat(120, 500);
    for branching in RULES {
        let options = Options {
            branching,
            ..LOGGED
        };
        let load = || {
            let mut s = Solver::new(options);
            s.reserve(120).unwrap();
            for c in &cnf {
                s.add_clause(c).unwrap();
            }
            s
        };
        // On a solver that has not searched yet there is nothing to keep.
        let whole = load().solve(&[], AMPLE).unwrap();
        assert_eq!(load().resume(&[], AMPLE).unwrap(), whole);
        // Cut into pieces, each twice the one before, the search ends on the same answer,
        // checked like any other. Pieces of one length would not do: a search that starts
        // from nothing each time must once be given the room to finish.
        let mut s = load();
        let mut pieces = 0;
        let answer = loop {
            let budget = Budget {
                steps: 100 << pieces,
                ..AMPLE
            };
            let piece = s.resume(&[], budget).unwrap();
            pieces += 1;
            if piece.witness != Witness::Unknown {
                break piece;
            }
        };
        assert!(pieces > 3, "{branching:?}: {pieces}");
        assert_eq!(settled(120, &cnf, &answer), settled(120, &cnf, &whole));
    }
    // What is kept: the longest trail without a conflict, where the decisions aim. A call
    // given no step shows it: `resume` leaves it as it was, `solve` starts from none.
    let mut s = Solver::new(LOGGED);
    s.reserve(120).unwrap();
    for c in &cnf {
        s.add_clause(c).unwrap();
    }
    let cut = Budget {
        steps: 20_000,
        ..AMPLE
    };
    assert_eq!(s.solve(&[], cut).unwrap().witness, Witness::Unknown);
    let (reached, aim) = (s.target_size, s.target.clone());
    assert!(reached > 0 && aim.iter().filter(|&&t| t != 0).count() == reached);
    let none = Budget { steps: 0, ..AMPLE };
    assert_eq!(s.resume(&[], none).unwrap().witness, Witness::Unknown);
    assert_eq!((s.target_size, &s.target), (reached, &aim));
    assert_eq!(s.solve(&[], none).unwrap().witness, Witness::Unknown);
    assert_eq!(s.target_size, 0);
}

#[test]
fn a_large_easy_formula_is_left_to_activity_alone() {
    let mut rng = Rng(77);
    let (vars, cnf) = (20_000, rng.three_sat(20_000, 40_000));
    let alone = solve(vars, &cnf, AMPLE, Options::default()).unwrap();
    assert!(matches!(alone.witness, Witness::Model(_)));
    assert!((64_000..FIRST_TURN).contains(&alone.metrics.steps));
    // Within the first turn it is the very search of `solve`: the second solver is not
    // even loaded.
    assert_eq!(
        solve_by_turns(vars, &cnf, AMPLE, Options::default()).unwrap(),
        alone
    );
    // Turns of a thousand steps and twice as many each time: six of them end before the
    // search does, and none is long enough for a thousand readings of 140 000 steps each.
    let cut = by_turns(vars, &cnf, AMPLE, Options::default(), 1_000, READINGS).unwrap();
    let Witness::Model(model) = &cut.witness else {
        panic!("a model exists");
    };
    assert!(model_satisfies(&cnf, &[], model));
    assert_eq!(cut.metrics.tries, 0);
    // With a reading for free the lookahead does take its turns.
    let both = by_turns(vars, &cnf, AMPLE, Options::default(), 1_000, 0).unwrap();
    assert!(matches!(both.witness, Witness::Model(_)) && both.metrics.tries > 0);
}

#[test]
fn turns_end_at_every_limit_and_at_a_full_proof_log() {
    let (vars, cnf) = pigeons(7, 6);
    for first in [1, 500, FIRST_TURN] {
        for budget in [
            Budget {
                conflicts: 5,
                ..AMPLE
            },
            Budget {
                decisions: 3,
                ..AMPLE
            },
            Budget {
                propagations: 10,
                ..AMPLE
            },
            Budget {
                steps: 200,
                ..AMPLE
            },
            Budget {
                steps: 3 * first + 1,
                ..AMPLE
            },
            Budget {
                conflicts: 0,
                decisions: 0,
                propagations: 0,
                steps: 0,
            },
        ] {
            let a = by_turns(vars, &cnf, budget, Options::default(), first, 0).unwrap();
            if a.witness != Witness::Unknown {
                // Only a budget of steps as long as the search leaves room for an answer.
                assert!(budget.steps > FIRST_TURN, "{first} {budget:?}");
                continue;
            }
            // The two searches together, as one would be held.
            assert!(
                a.metrics.conflicts <= budget.conflicts,
                "{first} {budget:?}"
            );
            assert!(
                a.metrics.decisions <= budget.decisions,
                "{first} {budget:?}"
            );
            assert!(a.metrics.propagations <= budget.propagations + vars as u64);
            assert!(
                a.metrics.steps <= budget.steps + 10_000,
                "{first} {budget:?}"
            );
        }
        // A log too short for either proof: no turn lifts that limit, and the call ends.
        let short = Options {
            proof_literals: 40,
            ..Options::default()
        };
        assert_eq!(
            by_turns(vars, &cnf, AMPLE, short, first, 0)
                .unwrap()
                .witness,
            Witness::Unknown
        );
    }
    // It ends at once: each solver runs into its full log and is not asked again. What was
    // spent is what the two searches spend, each alone, to get there.
    let short = |branching| Options {
        proof_literals: 40,
        branching,
        ..Options::default()
    };
    let lookahead = Branching::Lookahead { width: 16 };
    let alone = |branching| solve(vars, &cnf, AMPLE, short(branching)).unwrap().metrics;
    let (a, l) = (alone(Branching::Activity), alone(lookahead));
    let both = solve_by_turns(vars, &cnf, AMPLE, short(lookahead)).unwrap();
    assert_eq!(both.witness, Witness::Unknown);
    assert_eq!(
        (
            both.metrics.steps,
            both.metrics.conflicts,
            both.metrics.tries
        ),
        (a.steps + l.steps, a.conflicts + l.conflicts, l.tries)
    );
    // A budget of steps is one budget for the two: on nine pigeons, a million steps of
    // turns that double from one step are a million steps, not as many for each turn.
    let (vars, cnf) = pigeons(8, 7);
    let million = Budget {
        steps: 1_000_000,
        ..AMPLE
    };
    for first in [1, 500] {
        let a = by_turns(vars, &cnf, million, Options::default(), first, 0).unwrap();
        assert_eq!(a.witness, Witness::Unknown);
        assert!(
            (900_000..=1_010_000).contains(&a.metrics.steps),
            "{first}: {}",
            a.metrics.steps
        );
    }
}

/// Parities against counting them by hand, on small formulas with clauses and
/// assumptions, twice on the same solver: models hold them, refutations replay from
/// the clauses and the axioms each parity stands for.
#[test]
fn parities_match_counting_and_their_proofs_replay() {
    let mut rng = Rng(913);
    let (mut models, mut refuted, mut given) = (0, 0, 0);
    for round in 0..1_500 {
        let mut s = Solver::new(if round % 2 == 0 {
            LOGGED
        } else {
            Options::default()
        });
        let vars = 7;
        s.reserve(vars).unwrap();
        let mut cnf = vec![];
        for _ in 0..rng.below(6) {
            let c: Vec<i32> = (0..1 + rng.below(3)).map(|_| rng.literal(vars)).collect();
            s.add_clause(&c).unwrap();
            cnf.push(c);
        }
        let mut parities = vec![];
        for _ in 0..1 + rng.below(4) {
            let lits: Vec<i32> = (0..rng.below(6)).map(|_| rng.literal(vars)).collect();
            let rhs = rng.next() & 1 == 0;
            s.add_xor(&lits, rhs).unwrap();
            parities.push((lits, rhs));
        }
        // A sum over the same variables, so the two native counts share a trail.
        let terms: Vec<(i64, Term)> = (0..rng.below(4))
            .map(|_| (rng.below(5) as i64 - 2, Term::Literal(rng.literal(vars))))
            .collect();
        let bound = rng.below(5) as i64 - 2;
        s.add_linear(&terms, bound, None).unwrap();
        let holds = |m: &[bool]| {
            parities.iter().all(|(lits, rhs)| {
                (lits.iter().filter(|&&l| self::holds(m, l)).count() % 2 == 1) == *rhs
            }) && terms
                .iter()
                .map(|&(w, t)| match t {
                    Term::Literal(l) => w * i64::from(self::holds(m, l)),
                    Term::Number(_) => 0,
                })
                .sum::<i64>()
                <= bound
        };
        for _ in 0..2 {
            let assumptions: Vec<i32> = (0..rng.below(3)).map(|_| rng.literal(vars)).collect();
            let possible = truth(vars, &cnf)
                .iter()
                .any(|m| holds(m) && assumptions.iter().all(|&l| self::holds(m, l)));
            match s.solve(&assumptions, AMPLE).unwrap().witness {
                Witness::Model(m) => {
                    assert!(possible && model_satisfies(&cnf, &assumptions, &m) && holds(&m));
                    models += 1;
                }
                Witness::Refuted { core, lemmas } => {
                    assert!(!possible, "{cnf:?} {parities:?} {assumptions:?}");
                    refuted += 1;
                    let Some(lemmas) = lemmas else { continue };
                    let mut all = cnf.clone();
                    for (source, clause) in s.axioms() {
                        match *source {
                            Source::Xor(i) => {
                                let (lits, rhs) = &s.parities()[i];
                                assert!(xor_implies(lits, *rhs, clause), "{clause:?}");
                            }
                            Source::Sum(0) => {
                                assert!(sum_implies(&terms, bound, None, clause), "{clause:?}");
                            }
                            other => panic!("{other:?}"),
                        }
                        given += 1;
                        all.push(clause.clone());
                    }
                    assert_eq!(
                        rup_refutes(vars, &all, &core, &lemmas, u64::MAX),
                        Some(true),
                        "{cnf:?} {parities:?} {assumptions:?}"
                    );
                }
                Witness::Unknown => panic!("an ample budget"),
            }
        }
    }
    assert!(
        models > 300 && refuted > 300 && given > 300,
        "{models} {refuted} {given}"
    );
}

/// XOR gates spelled out as four clauses each are found and kept as parities, and the
/// answers do not change: same verdicts as the clauses alone and as exhaustive truth,
/// proofs replaying from the clauses as given and the parity axioms.
#[test]
fn detected_parities_keep_the_answers_and_their_proofs_replay() {
    let mut rng = Rng(4242);
    let (mut models, mut refuted) = (0, 0);
    for round in 0..300 {
        // Gates over fresh outputs, then binary clauses tying the circuit together.
        let inputs = 6;
        let gates = 8;
        let vars = inputs + gates;
        let mut cnf = vec![];
        let mut spelled = 0;
        for g in 0..gates {
            let o = (inputs + g + 1) as i32;
            let a = rng.literal(inputs + g);
            let b = rng.literal(inputs + g);
            if var(a) == var(b) {
                continue;
            }
            spelled += 1;
            for (x, y, z) in [(-o, a, b), (-o, -a, -b), (o, -a, b), (o, a, -b)] {
                cnf.push(vec![x, y, z]);
            }
        }
        for _ in 0..rng.below(34) {
            let (a, b) = (rng.literal(vars), rng.literal(vars));
            if var(a) != var(b) {
                cnf.push(vec![a, b]);
            }
        }
        let possible = !truth(vars, &cnf).is_empty();
        let mut s = Solver::new(if round % 2 == 0 {
            LOGGED
        } else {
            Options::default()
        });
        s.reserve(vars).unwrap();
        for c in &cnf {
            s.add_clause(c).unwrap();
        }
        let found = s.detect_xors();
        assert_eq!(found, spelled, "{cnf:?}");
        assert_eq!(s.parities().len(), found);
        match s.solve(&[], AMPLE).unwrap().witness {
            Witness::Model(m) => {
                assert!(possible && model_satisfies(&cnf, &[], &m), "{cnf:?}");
                models += 1;
            }
            Witness::Refuted { core, lemmas } => {
                assert!(!possible, "{cnf:?}");
                refuted += 1;
                let Some(lemmas) = lemmas else { continue };
                let mut all = cnf.clone();
                for (source, clause) in s.axioms() {
                    let Source::Xor(i) = *source else {
                        panic!("no sum or rule here")
                    };
                    let (lits, rhs) = &s.parities()[i];
                    assert!(xor_implies(lits, *rhs, clause), "{clause:?}");
                    all.push(clause.clone());
                }
                assert_eq!(
                    rup_refutes(vars, &all, &core, &lemmas, u64::MAX),
                    Some(true)
                );
            }
            Witness::Unknown => panic!("an ample budget"),
        }
    }
    assert!(models > 50 && refuted > 50, "{models} {refuted}");
}

/// A parity over many literals is one constraint, not the clauses that spell it out:
/// two of them, opposed, refute with a replayable proof.
#[test]
fn a_long_parity_is_one_constraint() {
    let vars = 12;
    let lits: Vec<i32> = (1..=vars as i32).collect();
    let mut s = Solver::new(LOGGED);
    s.reserve(vars).unwrap();
    s.add_xor(&lits, true).unwrap();
    match s.solve(&[], AMPLE).unwrap().witness {
        Witness::Model(m) => assert_eq!(m.iter().filter(|&&b| b).count() % 2, 1),
        other => panic!("{other:?}"),
    }
    s.add_xor(&lits, false).unwrap();
    let Witness::Refuted {
        core,
        lemmas: Some(lemmas),
    } = s.solve(&[], AMPLE).unwrap().witness
    else {
        panic!("opposed parities refute");
    };
    assert!(core.is_empty());
    let mut all = vec![];
    for (source, clause) in s.axioms() {
        let Source::Xor(i) = *source else {
            panic!("no sum or rule here")
        };
        let (lits, rhs) = &s.parities()[i];
        assert!(xor_implies(lits, *rhs, clause), "{clause:?}");
        all.push(clause.clone());
    }
    assert_eq!(
        rup_refutes(vars, &all, &core, &lemmas, u64::MAX),
        Some(true)
    );
}

#[test]
fn strict_refutations_pay_for_every_step_and_discard_interrupted_state() {
    // Paid and unpaid binary propagation, then a refusal with learning and reductions.
    for (vars, cnf) in [(2, vec![vec![-1, -2], vec![1], vec![2]]), pigeons(7, 6)] {
        let fresh = || {
            let mut s = Solver::new(LOGGED);
            s.reserve(vars).unwrap();
            for c in &cnf {
                s.add_clause(c).unwrap();
            }
            s
        };
        let full = fresh().solve(&[], AMPLE).unwrap();
        let cost = full.metrics.steps;
        let Witness::Refuted {
            core,
            lemmas: Some(lemmas),
        } = &full.witness
        else {
            panic!("no proof")
        };
        assert_eq!(
            rup_refutes(vars, &cnf, core, lemmas, 100_000_000),
            Some(true)
        );
        if vars == 2 {
            assert_eq!(cost, 2);
        } else {
            assert!(full.metrics.reductions > 0);
        }
        for steps in [0, 1, cost / 2, cost - 1, cost, cost + 1, u64::MAX] {
            let mut solver = Some(fresh());
            let a = Solver::solve_for_descent(&mut solver, Budget { steps, ..AMPLE }).unwrap();
            assert_eq!(a.metrics.steps, steps.min(cost));
            if steps < cost {
                assert_eq!(a.witness, Witness::Unknown);
                assert!(solver.is_none());
            } else {
                assert_eq!(a, full);
                assert!(solver.is_some());
            }
        }
    }
}

#[test]
fn vivification_proves_a_prefix_and_nothing_past_it() {
    // Against (1 or 2), the clause (1 or 2 or 3) vivifies to (1 or 2): assuming
    // not-1 forces 2. It must not drop 2 and keep (1 or 3), which nothing implies.
    let mut s = Solver::new(Options::default());
    s.budget = AMPLE;
    s.reserve(3).unwrap();
    s.add_clause(&[1, 2]).unwrap();
    let candidate = [inner(1), inner(2), inner(3)];
    assert_eq!(s.vivify_clause(&candidate), Some(vec![inner(1), inner(2)]));
    // A conflict at the second negation proves the clause up to it: not-1 forces 4,
    // and not-2 forces not-4.
    let mut s = Solver::new(Options::default());
    s.budget = AMPLE;
    s.reserve(4).unwrap();
    s.add_clause(&[1, 4]).unwrap();
    s.add_clause(&[2, -4]).unwrap();
    assert_eq!(s.vivify_clause(&candidate), Some(vec![inner(1), inner(2)]));
    // Nothing to prove: the clause comes back whole.
    let mut s = Solver::new(Options::default());
    s.budget = AMPLE;
    s.reserve(3).unwrap();
    s.add_clause(&[-1, 2]).unwrap();
    assert_eq!(s.vivify_clause(&candidate), Some(candidate.to_vec()));
}

/// Pigeons that do not fit, padded with a satisfiable chain on fresh variables
/// until the formula is large enough for vivification rounds to run.
fn padded_pigeons() -> (usize, Vec<Vec<i32>>) {
    let (vars, mut cnf) = pigeons(8, 7);
    let mut next = vars as i32;
    while cnf.len() < VIVIFY_MIN_GIVEN {
        next += 1;
        cnf.push(vec![-next, next + 1]);
        cnf.push(vec![next, next + 1]);
    }
    (next as usize + 1, cnf)
}

#[test]
fn vivification_shortens_learned_clauses_and_its_proofs_replay() {
    let (vars, cnf) = padded_pigeons();
    assert!(cnf.len() >= VIVIFY_MIN_GIVEN);
    let attempt = solve(vars, &cnf, AMPLE, LOGGED).unwrap();
    assert!(attempt.metrics.vivified > 0, "no clause was shortened");
    assert!(attempt.metrics.vivify_tested >= attempt.metrics.vivified);
    assert!(attempt.metrics.vivify_removed >= attempt.metrics.vivified);
    assert!(attempt.metrics.vivify_steps <= attempt.metrics.steps);
    assert!(attempt.metrics.vivify_rounds > 0);
    let Witness::Refuted { core, lemmas } = attempt.witness else {
        panic!("pigeons that do not fit were not refuted");
    };
    assert!(core.is_empty());
    let lemmas = lemmas.expect("the log is on");
    assert_eq!(
        rup_refutes(vars, &cnf, &core, &lemmas, 4_000_000_000),
        Some(true),
        "a vivified clause does not replay"
    );
    // The same formula with vivification off, and under an assumption and a sum,
    // where no round runs: the answer does not change.
    for options in [
        Options {
            vivify: Vivify::Off,
            ..LOGGED
        },
        LOGGED,
    ] {
        let mut s = Solver::new(options);
        s.reserve(vars).unwrap();
        for c in &cnf {
            s.add_clause(c).unwrap();
        }
        if options.vivify != Vivify::Off {
            s.add_linear(&[(1, Term::Literal(1))], 1, None).unwrap();
            let attempt = s.solve(&[1], AMPLE).unwrap();
            assert!(matches!(attempt.witness, Witness::Refuted { .. }));
            assert_eq!(attempt.metrics.vivified, 0);
        } else {
            let attempt = s.solve(&[], AMPLE).unwrap();
            assert!(matches!(attempt.witness, Witness::Refuted { .. }));
        }
    }
}

#[test]
fn vivification_spends_the_budget_and_the_solver_stays_usable() {
    let (vars, cnf) = padded_pigeons();
    let mut s = Solver::new(LOGGED);
    s.reserve(vars).unwrap();
    for c in &cnf {
        s.add_clause(c).unwrap();
    }
    let short = Budget {
        steps: 3_000_000,
        ..AMPLE
    };
    assert_eq!(s.solve(&[], short).unwrap().witness, Witness::Unknown);
    let attempt = s.solve(&[], AMPLE).unwrap();
    assert!(matches!(attempt.witness, Witness::Refuted { .. }));
    // Same search twice, same counters: rounds are counted work, not a clock.
    let again = solve(vars, &cnf, AMPLE, LOGGED).unwrap();
    let once = solve(vars, &cnf, AMPLE, LOGGED).unwrap();
    assert_eq!(again.metrics, once.metrics);
    assert_eq!(again.witness, once.witness);
}

#[test]
fn adaptive_vivification_throttles_what_does_not_pay() {
    let mut s = Solver::new(Options {
        vivify: Vivify::Adaptive,
        probe: false,
        ..Options::default()
    });
    s.reserve(4).unwrap();
    for _ in 0..40_000 {
        s.add_clause(&[1, 2]).unwrap();
    }
    let base = s.vivify_base_wait();
    assert!(base > VIVIFY_UNIT, "the first wait grows with the formula");
    // A round that removed nothing for its steps: half the share, twice the wait.
    let (share, wait) = (s.vivify_share, s.vivify_wait);
    s.round_tested = 10;
    s.round_removed = 0;
    s.round_start = 0;
    s.m.steps = 100_000;
    s.vivify_later();
    assert_eq!(s.vivify_share, share * 2);
    assert_eq!(s.vivify_wait, wait * 2);
    // A round that removed a literal per thousand steps pays the share back.
    s.round_removed = 100;
    s.round_start = s.m.steps;
    s.m.steps += 100_000;
    s.vivify_later();
    assert_eq!(s.vivify_share, share);
    assert_eq!(s.vivify_wait, base);
    // Between the two, the wait grows by the base and the share holds.
    s.round_removed = 50;
    s.round_start = s.m.steps;
    s.m.steps += 100_000;
    s.vivify_later();
    assert_eq!(s.vivify_share, share);
    assert_eq!(s.vivify_wait, base * 2);
    // Nothing to test: only the wait grows, and the share never passes its floor.
    s.round_tested = 0;
    s.vivify_later();
    assert_eq!(s.vivify_wait, base * 4);
    for _ in 0..10 {
        s.round_tested = 10;
        s.round_removed = u64::MAX / 2_000;
        s.round_start = s.m.steps;
        s.m.steps += 1;
        s.vivify_later();
    }
    assert_eq!(s.vivify_share, VIVIFY_SHARE);
}

/// A satisfiable chain on fresh variables, until the formula is large enough
/// for inprocessing rounds to run.
fn padded(vars: usize, mut cnf: Vec<Vec<i32>>) -> (usize, Vec<Vec<i32>>) {
    let mut next = vars as i32;
    while cnf.len() < PROBE_MIN_GIVEN {
        next += 1;
        cnf.push(vec![-next, next + 1]);
        cnf.push(vec![next, next + 1]);
    }
    (next as usize + 1, cnf)
}

#[test]
fn probing_proves_failed_and_implied_facts() {
    // 1 is forced both ways on 2; -3 is a failed literal against 4.
    let (vars, cnf) = padded(4, vec![vec![1, 2], vec![1, -2], vec![-3, 4], vec![-3, -4]]);
    let mut s = Solver::new(Options {
        probe: true,
        vivify: Vivify::Off,
        ..Options::default()
    });
    s.reserve(vars).unwrap();
    for c in &cnf {
        s.add_clause(c).unwrap();
    }
    s.budget = AMPLE;
    // The chain variables outweigh 1 and 3 and their tries cascade: put the
    // variables of the example first, as activity would after conflicts on them.
    for v in 1..=4 {
        s.activity[v] = 100.0;
    }
    assert_eq!(s.probe_round(), Vivified::Done);
    assert!(s.m.probe_facts >= 2, "facts: {}", s.m.probe_facts);
    assert_eq!(s.value(inner(1)), 1);
    assert_eq!(s.value(inner(-3)), 1);
    assert!(s.m.probe_steps <= s.m.steps);
    let attempt = s.solve(&[], AMPLE).unwrap();
    let Witness::Model(model) = attempt.witness else {
        panic!("a satisfiable formula was not solved");
    };
    assert!(model_satisfies(&cnf, &[], &model));
    assert!(model[0] && !model[2]);
}

#[test]
fn probing_matches_brute_force_and_its_proofs_replay() {
    let mut rng = Rng(2718);
    let (mut models, mut refuted) = (0, 0);
    for _ in 0..200 {
        let vars = 9;
        let small = rng.three_sat(vars, 45);
        let (all_vars, cnf) = padded(vars, small.clone());
        let mut s = Solver::new(Options {
            probe: true,
            vivify: Vivify::Off,
            ..LOGGED
        });
        s.reserve(all_vars).unwrap();
        for c in &cnf {
            s.add_clause(c).unwrap();
        }
        // Probe from the first quiet moment: a small formula never reaches the
        // conflict count a round normally waits for.
        s.probe_rounds = 1;
        s.probe_at = 0;
        let attempt = s.solve(&[], AMPLE).unwrap();
        assert!(attempt.metrics.probe_rounds > 0, "no probing round ran");
        assert!(attempt.metrics.probe_steps <= attempt.metrics.steps);
        let brute_sat = (0..1u32 << vars).any(|bits| {
            let model: Vec<bool> = (0..vars).map(|v| bits >> v & 1 == 1).collect();
            model_satisfies(&small, &[], &model)
        });
        match attempt.witness {
            Witness::Model(model) => {
                models += 1;
                assert!(brute_sat, "a model for an unsatisfiable formula");
                assert!(model_satisfies(&cnf, &[], &model));
            }
            Witness::Refuted { core, lemmas } => {
                refuted += 1;
                assert!(!brute_sat, "a refutation of a satisfiable formula");
                assert!(core.is_empty());
                let lemmas = lemmas.expect("the log is on");
                assert_eq!(
                    rup_refutes(all_vars, &cnf, &core, &lemmas, 4_000_000_000),
                    Some(true),
                    "a probing fact does not replay"
                );
            }
            Witness::Unknown => panic!("ample budget, no answer"),
        }
    }
    assert!(
        models > 0 && refuted > 0,
        "{models} models, {refuted} refuted"
    );
}

#[test]
fn probing_spends_the_budget_and_stays_off_under_assumptions() {
    let (vars, cnf) = padded_pigeons();
    let options = Options {
        probe: true,
        ..LOGGED
    };
    let mut s = Solver::new(options);
    s.reserve(vars).unwrap();
    for c in &cnf {
        s.add_clause(c).unwrap();
    }
    s.probe_rounds = 1;
    s.probe_at = 0;
    let short = Budget {
        steps: 3_000_000,
        ..AMPLE
    };
    assert_eq!(s.solve(&[], short).unwrap().witness, Witness::Unknown);
    let attempt = s.solve(&[], AMPLE).unwrap();
    assert!(matches!(attempt.witness, Witness::Refuted { .. }));
    // Under an assumption and a sum, no round runs: a fact proved there would
    // not hold everywhere it is kept.
    let mut s = Solver::new(options);
    s.reserve(vars).unwrap();
    for c in &cnf {
        s.add_clause(c).unwrap();
    }
    s.probe_rounds = 1;
    s.probe_at = 0;
    s.add_linear(&[(1, Term::Literal(1))], 1, None).unwrap();
    let attempt = s.solve(&[1], AMPLE).unwrap();
    assert!(matches!(attempt.witness, Witness::Refuted { .. }));
    assert_eq!(attempt.metrics.probe_rounds, 0);
}

#[test]
fn vivification_and_parities_together_keep_their_proofs() {
    // Against 1 xor 2 xor 3 = 0, assuming not-1 and not-2 forces not-3, so the
    // candidate (1 or 2 or not-3 or 4) vivifies to its first three literals.
    let mut s = Solver::new(Options::default());
    s.budget = AMPLE;
    s.reserve(4).unwrap();
    s.add_xor(&[1, 2, 3], false).unwrap();
    let candidate = [inner(1), inner(2), inner(-3), inner(4)];
    assert_eq!(
        s.vivify_clause(&candidate),
        Some(vec![inner(1), inner(2), inner(-3)])
    );

    // Pigeons padded past the vivification threshold, with XOR gates spelled
    // out over their variables: detected, vivified, and the refutation replays
    // from the clauses as given and the parity axioms.
    let (vars, mut cnf) = padded_pigeons();
    let gates = 8;
    for g in 0..gates {
        let o = (vars + g + 1) as i32;
        let (a, b) = (2 * g as i32 + 1, 2 * g as i32 + 2);
        for (x, y, z) in [(-o, a, b), (-o, -a, -b), (o, -a, b), (o, a, -b)] {
            cnf.push(vec![x, y, z]);
        }
    }
    let vars = vars + gates;
    let mut s = Solver::new(LOGGED);
    s.reserve(vars).unwrap();
    for c in &cnf {
        s.add_clause(c).unwrap();
    }
    assert_eq!(s.detect_xors(), gates);
    let attempt = s.solve(&[], AMPLE).unwrap();
    assert!(attempt.metrics.vivified > 0, "no clause was shortened");
    assert!(attempt.metrics.vivify_tested >= attempt.metrics.vivified);
    assert!(attempt.metrics.vivify_removed >= attempt.metrics.vivified);
    assert!(attempt.metrics.vivify_steps <= attempt.metrics.steps);
    assert!(attempt.metrics.vivify_rounds > 0);
    let Witness::Refuted { core, lemmas } = attempt.witness else {
        panic!("pigeons that do not fit were not refuted");
    };
    let mut all = cnf.clone();
    for (source, clause) in s.axioms() {
        let Source::Xor(i) = *source else {
            panic!("no sum or rule here")
        };
        let (lits, rhs) = &s.parities()[i];
        assert!(xor_implies(lits, *rhs, clause), "{clause:?}");
        all.push(clause.clone());
    }
    assert_eq!(
        rup_refutes(vars, &all, &core, &lemmas.expect("the log is on"), u64::MAX),
        Some(true),
        "a clause vivified over detected parities does not replay"
    );

    // The same rounds over a parity that was added, not found: they run with
    // the log off, and stay off with it on.
    let (vars, cnf) = padded_pigeons();
    for options in [LOGGED, Options::default()] {
        let mut s = Solver::new(options);
        s.reserve(vars + 3).unwrap();
        for c in &cnf {
            s.add_clause(c).unwrap();
        }
        let fresh = vars as i32;
        s.add_xor(&[fresh + 1, fresh + 2, fresh + 3], true).unwrap();
        let attempt = s.solve(&[], AMPLE).unwrap();
        assert!(matches!(attempt.witness, Witness::Refuted { .. }));
        assert_eq!(
            attempt.metrics.vivified > 0,
            options.proof_literals == 0,
            "vivified {} with proof_literals {}",
            attempt.metrics.vivified,
            options.proof_literals
        );
    }

    // `Options::detect_xors` looks before a solve, and again once clauses
    // have been added since the last one.
    let gate = |o: i32, a: i32, b: i32| {
        [
            vec![-o, a, b],
            vec![-o, -a, -b],
            vec![o, -a, b],
            vec![o, a, -b],
        ]
    };
    let mut s = Solver::new(Options {
        detect_xors: true,
        ..Options::default()
    });
    s.reserve(6).unwrap();
    for c in gate(3, 1, 2) {
        s.add_clause(&c).unwrap();
    }
    assert!(matches!(
        s.solve(&[], AMPLE).unwrap().witness,
        Witness::Model(_)
    ));
    assert_eq!(s.parities().len(), 1);
    for c in gate(6, 4, 5) {
        s.add_clause(&c).unwrap();
    }
    assert!(matches!(
        s.solve(&[], AMPLE).unwrap().witness,
        Witness::Model(_)
    ));
    assert_eq!(s.parities().len(), 2);
}

#[test]
fn automatic_xor_scan_does_not_run_on_strict_descent() {
    let gate = [
        vec![-3, 1, 2],
        vec![-3, -1, -2],
        vec![3, -1, 2],
        vec![3, 1, -2],
    ];
    let fresh = || {
        let mut s = Solver::new(Options {
            detect_xors: true,
            ..Options::default()
        });
        s.reserve(3).unwrap();
        for c in &gate {
            s.add_clause(c).unwrap();
        }
        s
    };
    let mut slot = Some(fresh());
    let strict = Solver::solve_for_descent(&mut slot, AMPLE).unwrap();
    let Witness::Model(model) = strict.witness else {
        panic!("strict search did not return a model");
    };
    assert!(model_satisfies(&gate, &[], &model));
    let mut s = slot.unwrap();
    assert!(s.parities().is_empty());
    assert!(s.detect_pending);
    assert!(matches!(
        s.solve(&[], AMPLE).unwrap().witness,
        Witness::Model(_)
    ));
    assert_eq!(s.parities().len(), 1);
}

#[test]
fn strict_descent_does_not_run_inprocessing_rounds() {
    let (vars, cnf) = padded(2, vec![vec![1, 2], vec![1, -2]]);
    let fresh = || {
        let mut s = Solver::new(Options {
            probe: true,
            vivify: Vivify::Adaptive,
            ..Options::default()
        });
        s.reserve(vars).unwrap();
        for c in &cnf {
            s.add_clause(c).unwrap();
        }
        // Both rounds are due at the first quiet moment.
        s.probe_rounds = 1;
        s.probe_at = 0;
        s.vivify_rounds = 1;
        s.vivify_at = 0;
        s
    };
    let ordinary = fresh().solve(&[], AMPLE).unwrap();
    assert!(ordinary.metrics.probe_rounds > 0);
    assert!(ordinary.metrics.vivify_rounds > 0);
    let mut slot = Some(fresh());
    let strict = Solver::solve_for_descent(&mut slot, AMPLE).unwrap();
    let Witness::Model(model) = strict.witness else {
        panic!("strict search did not return a model");
    };
    assert!(model_satisfies(&cnf, &[], &model));
    assert_eq!(strict.metrics.probe_rounds, 0);
    assert_eq!(strict.metrics.vivify_rounds, 0);
}
