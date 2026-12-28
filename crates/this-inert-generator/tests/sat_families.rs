//! The formulas of the `sat_families` example are what its tables say they are: a name is
//! one formula on every machine, and the answers the constructions guarantee are the ones
//! every rule gives.
#[path = "../examples/sat_families/families.rs"]
mod families;

use this_inert_generator::cdcl_open::{
    Branching, Budget, Options, Vivify, Witness, model_satisfies, rup_refutes, solve,
    solve_by_turns,
};

const AMPLE: Budget = Budget {
    conflicts: 2_000_000,
    decisions: 50_000_000,
    propagations: 2_000_000_000,
    steps: 20_000_000_000,
};

/// The smoke suite as first generated. A change here is a change of every published table.
const SMOKE: [(&str, u64); 9] = [
    ("random3-60-4260-s1", 0xc85c_0d18_5bbf_a816),
    ("random3-60-4260-s2", 0x4888_cbb3_d9d7_35b2),
    ("random3-60-4260-s3", 0x33f9_4401_e081_61de),
    ("pigeons-6-5", 0xb024_d634_1c9c_49d5),
    ("pigeons-7-6", 0xb1c2_cf4d_d0bd_0284),
    ("latin-8-420-s1", 0x9766_cbfe_692d_e99b),
    ("colouring-40-2300-s1", 0xcb56_e33d_975e_bcee),
    ("colouring-40-2300-s2", 0x70d0_705a_151c_4294),
    ("random3-2000-2000-s1", 0x25de_da0a_6c36_96f1),
];

#[test]
fn a_name_is_one_formula() {
    let smoke = families::suite("smoke").unwrap();
    assert_eq!(smoke.len(), SMOKE.len());
    for (formula, (name, fingerprint)) in smoke.iter().zip(SMOKE) {
        assert_eq!(formula.name, name);
        assert_eq!(formula.fingerprint(), fingerprint, "{name}");
        let again = families::named(name).unwrap();
        assert_eq!(
            (again.vars, &again.clauses),
            (formula.vars, &formula.clauses)
        );
        assert_eq!(again.expected, formula.expected);
    }
    for formula in families::suite("quick").unwrap() {
        let again = families::named(&formula.name).expect(&formula.name);
        assert_eq!(
            again.fingerprint(),
            formula.fingerprint(),
            "{}",
            formula.name
        );
    }
    // Another seed, another size: another formula.
    let prints: std::collections::BTreeSet<u64> = (1..=50)
        .flat_map(|seed| {
            [
                families::random3(60, 4260, seed),
                families::latin(6, 420, seed),
                families::colouring(40, 2300, seed),
            ]
        })
        .map(|formula| formula.fingerprint())
        .collect();
    assert_eq!(prints.len(), 150);
    // A name that is not exactly the one of a formula names nothing.
    for name in [
        "",
        "pigeons-9",
        "pigeons-9-9",
        "pigeons-0-18446744073709551615",
        "random3-2-4260-s1",
        "random3-060-4260-s1",
        "random3-60-4260-s1x",
        "random3-60-4260-ss1",
        "random3-60-4260-1",
        "latin-8-420",
        "colouring-3-2300-s1",
        "sudoku-9-420-s1",
    ] {
        assert!(families::named(name).is_none(), "{name:?}");
    }
    assert!(families::suite("pigeons-6-5,nothing").is_none());
    assert_eq!(
        families::suite("pigeons-6-5,latin-8-420-s1").unwrap().len(),
        2
    );
}

#[test]
fn a_formula_is_well_formed_and_its_file_reads_back() {
    for formula in families::suite("smoke").unwrap() {
        for clause in &formula.clauses {
            assert!(!clause.is_empty(), "{}", formula.name);
            let mut seen: Vec<usize> = clause.iter().map(|l| l.unsigned_abs() as usize).collect();
            assert!(seen.iter().all(|v| (1..=formula.vars).contains(v)));
            seen.sort_unstable();
            seen.dedup();
            assert_eq!(seen.len(), clause.len(), "{}", formula.name);
        }
        let text = formula.dimacs();
        let mut lines = text.lines();
        assert_eq!(lines.next(), Some(format!("c {}", formula.name).as_str()));
        let header = format!("p cnf {} {}", formula.vars, formula.clauses.len());
        assert_eq!(lines.next(), Some(header.as_str()));
        let read: Vec<Vec<i32>> = lines
            .map(|line| {
                let mut clause: Vec<i32> = line
                    .split_whitespace()
                    .map(|word| word.parse().unwrap())
                    .collect();
                assert_eq!(clause.pop(), Some(0));
                clause
            })
            .collect();
        assert_eq!(read, formula.clauses, "{}", formula.name);
    }
}

#[test]
fn every_rule_gives_the_answer_the_construction_guarantees() {
    let (mut sat, mut unsat) = (0, 0);
    for formula in families::suite("smoke").unwrap() {
        let (vars, clauses) = (formula.vars, &formula.clauses);
        let options = |branching| Options {
            seed: 0,
            proof_literals: 20_000_000,
            branching,
            vivify: Vivify::Adaptive,
            probe: false,
            detect_xors: false,
        };
        let lookahead = Branching::Lookahead { width: 16 };
        let attempts = [
            solve(vars, clauses, AMPLE, options(Branching::Activity)),
            solve(vars, clauses, AMPLE, options(Branching::Residual)),
            solve(vars, clauses, AMPLE, options(lookahead)),
            solve_by_turns(vars, clauses, AMPLE, options(lookahead)),
        ];
        let mut answer = formula.expected;
        for attempt in attempts {
            let found = match attempt.unwrap().witness {
                Witness::Model(model) => {
                    assert!(model_satisfies(clauses, &[], &model), "{}", formula.name);
                    true
                }
                Witness::Refuted { core, lemmas } => {
                    assert!(core.is_empty());
                    let replay = rup_refutes(vars, clauses, &[], &lemmas.unwrap(), u64::MAX);
                    assert_eq!(replay, Some(true), "{}", formula.name);
                    false
                }
                Witness::Unknown => panic!("{}: unresolved", formula.name),
            };
            assert_eq!(*answer.get_or_insert(found), found, "{}", formula.name);
        }
        sat += u32::from(answer == Some(true));
        unsat += u32::from(answer == Some(false));
    }
    // Both answers are met, so neither check above is vacuous.
    assert!(sat >= 3 && unsat >= 3, "{sat} {unsat}");
}
