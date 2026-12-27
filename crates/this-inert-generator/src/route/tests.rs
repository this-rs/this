use super::*;
use crate::cdcl_mrv2_harness;
use this_harness::constraint_proof::{CnfTrialTool, check_trial};
use this_harness::{ToolCall, Toolbox};

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
    fn flip(&mut self) -> bool {
        self.below(2) == 0
    }
}

fn has_model(cnf: &Cnf) -> bool {
    (0..1u32 << cnf.vars).any(|bits| {
        cnf.clauses.iter().all(|c| {
            c.iter()
                .any(|&l| (bits >> (var(l) - 1) & 1 == 1) == (l > 0))
        })
    })
}

/// `items` objects for `places` places, every object allowed everywhere.
fn pigeons(items: usize, places: usize) -> Cnf {
    let v = |o: usize, p: usize| (o * places + p + 1) as i32;
    let mut clauses: Vec<Vec<i32>> = (0..items)
        .map(|o| (0..places).map(|p| v(o, p)).collect())
        .collect();
    for p in 0..places {
        for a in 0..items {
            for b in a + 1..items {
                clauses.push(vec![-v(a, p), -v(b, p)]);
            }
        }
    }
    Cnf {
        vars: items * places,
        clauses,
    }
}

/// The clauses of `v1 ^ .. ^ vk = odd`.
fn exclusive_or(vars: &[i32], odd: bool) -> Vec<Vec<i32>> {
    (0..1u32 << vars.len())
        .filter(|bits| (bits.count_ones() % 2 == 1) != odd)
        .map(|bits| {
            vars.iter()
                .enumerate()
                .map(|(i, &v)| if bits >> i & 1 == 1 { -v } else { v })
                .collect()
        })
        .collect()
}

/// Two chains that compute the same parity of `x1..xm`, one asked to be odd, the other
/// even (or odd too, when `agree`): the lab's parity family, variables renamed at random.
fn chains(m: usize, agree: bool, rng: &mut Rng) -> Cnf {
    let vars = 3 * m - 2;
    let mut name: Vec<i32> = (1..=vars as i32).collect();
    for i in (1..vars).rev() {
        name.swap(i, rng.below(i as u64 + 1) as usize);
    }
    for l in &mut name {
        if rng.flip() {
            *l = -*l;
        }
    }
    let renamed = |l: i32| {
        if l > 0 {
            name[var(l) - 1]
        } else {
            -name[var(l) - 1]
        }
    };
    let mut clauses = vec![];
    let (mut left, mut right) = (1, 1);
    for i in 2..=m as i32 {
        for side in 0..2 {
            let prior = if side == 0 { left } else { right };
            let out = m as i32 + 2 * (i - 2) + side + 1;
            clauses.extend(exclusive_or(&[prior, i, out], false));
            if side == 0 {
                left = out;
            } else {
                right = out;
            }
        }
    }
    clauses.push(vec![left]);
    clauses.push(vec![if agree { right } else { -right }]);
    for clause in &mut clauses {
        for l in clause.iter_mut() {
            *l = renamed(*l);
        }
    }
    Cnf { vars, clauses }
}

fn three_sat(vars: usize, clauses: usize, rng: &mut Rng) -> Cnf {
    let clauses = (0..clauses)
        .map(|_| {
            let mut c: Vec<i32> = vec![];
            while c.len() < 3 {
                let v = 1 + rng.below(vars as u64) as i32;
                if !c.iter().any(|l| var(*l) == v as usize) {
                    c.push(if rng.flip() { v } else { -v });
                }
            }
            c
        })
        .collect();
    Cnf { vars, clauses }
}

fn said(tool: &impl Toolbox) -> this_harness::Outcome {
    futures::executor::block_on(tool.call(&ToolCall {
        id: "route".into(),
        name: "check_inert_cnf".into(),
        arguments: serde_json::json!({}),
    }))
}

#[test]
fn each_stage_settles_its_family_at_the_tool_boundary() {
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    // More objects than places: no search can refute this within a few conflicts.
    let crowded = pigeons(9, 8);
    let a = solve_verified(&crowded, 1);
    assert_eq!(
        (a.verdict, a.rule),
        (Checked::Unsatisfiable, Some(Rule::Matching))
    );
    assert_eq!(a.metrics, Metrics::default());
    let tool = CnfTrialTool::from_host(crowded.clone(), 1, Route::default());
    assert_eq!(
        said(&tool).text,
        "UNSAT: Hall violation independently checked"
    );
    // The bounded kernel alone needs thousands of conflicts for it.
    assert_eq!(
        cdcl_mrv2_harness::solve_verified(&crowded, 128).verdict,
        Checked::Unknown
    );

    let roomy = pigeons(8, 8);
    let a = solve_verified(&roomy, 1);
    assert_eq!(
        (a.verdict, a.rule),
        (Checked::Satisfiable, Some(Rule::Matching))
    );

    let odd_and_even = chains(32, false, &mut rng);
    assert_eq!(odd_and_even.vars, 94);
    let a = solve_verified(&odd_and_even, 1);
    assert_eq!(
        (a.verdict, a.rule),
        (Checked::Unsatisfiable, Some(Rule::Parity))
    );
    let tool = CnfTrialTool::from_host(odd_and_even, 1, Route::default());
    assert_eq!(
        said(&tool).text,
        "UNSAT: parity argument independently checked"
    );
    // When the two chains agree there is nothing to sum up: the search finds a model.
    let a = solve_verified(&chains(32, true, &mut rng), 128);
    assert_eq!(
        (a.verdict, a.rule),
        (Checked::Satisfiable, Some(Rule::Search))
    );

    let (mut models, mut refutations) = (0, 0);
    for _ in 0..12 {
        let cnf = three_sat(60, 258, &mut rng);
        let a = solve_verified(&cnf, 512);
        assert_eq!(a.rule, Some(Rule::Search));
        assert!(a.metrics.tries > 0, "the boundary searches by lookahead");
        let tool = CnfTrialTool::from_host(cnf, 512, Route::default());
        let text = said(&tool).text;
        match a.verdict {
            Checked::Satisfiable => {
                assert_eq!(text, "SAT: assignment independently checked");
                models += 1;
            }
            Checked::Unsatisfiable => {
                assert_eq!(text, "UNSAT: addition-only RUP proof independently checked");
                refutations += 1;
            }
            other => panic!("{other:?}"),
        }
    }
    assert!(models >= 2 && refutations >= 2);
}

#[test]
fn verdicts_match_every_assignment_on_small_placements_and_parities() {
    let mut rng = Rng(0x0123_4567_89AB_CDEF);
    let mut by = [[0usize; 2]; 3];
    for _ in 0..3_000 {
        // A placement: each object allowed in three places or more out of a few.
        let (objects, spots) = (2 + rng.below(3) as usize, 3 + rng.below(2) as usize);
        let (mut clauses, mut places) = (vec![], vec![vec![]; spots]);
        let mut vars = 0i32;
        for _ in 0..objects {
            let mut clause = vec![];
            let closed = rng.below(spots as u64 + 2) as usize;
            for (p, place) in places.iter_mut().enumerate() {
                if p != closed || spots == 3 {
                    vars += 1;
                    let l = if rng.flip() { vars } else { -vars };
                    clause.push(l);
                    place.push(l);
                }
            }
            // Half of the objects are said to be in one place at most, as is usually written.
            if rng.flip() {
                for a in 0..clause.len() {
                    for b in a + 1..clause.len() {
                        clauses.push(vec![-clause[a], -clause[b]]);
                    }
                }
            }
            clauses.push(clause);
        }
        // Some places are narrower than the encoding says: a few of them merged.
        if rng.below(3) == 0 {
            let moved = places.pop().unwrap_or_default();
            places[0].extend(moved);
        }
        for place in &places {
            for a in 0..place.len() {
                for b in a + 1..place.len() {
                    clauses.push(vec![-place[a], -place[b]]);
                }
            }
        }
        // And now and then the formula is not a placement at all.
        if rng.below(8) == 0 {
            clauses.push(vec![1, -2]);
        }
        let placement = Cnf {
            vars: vars as usize,
            clauses,
        };

        // A parity system over a few variables.
        let vars = 3 + rng.below(6) as usize;
        let mut clauses = vec![];
        for _ in 0..2 + rng.below(8) {
            let width = 1 + rng.below(3) as usize;
            let mut chosen: Vec<i32> = vec![];
            while chosen.len() < width {
                let v = 1 + rng.below(vars as u64) as i32;
                if !chosen.contains(&v) {
                    chosen.push(v);
                }
            }
            clauses.extend(exclusive_or(&chosen, rng.flip()));
        }
        if rng.below(6) == 0 {
            clauses.pop();
        }
        let system = Cnf { vars, clauses };

        for cnf in [placement, system] {
            let a = solve_verified(&cnf, 10_000);
            let expected = if has_model(&cnf) {
                Checked::Satisfiable
            } else {
                Checked::Unsatisfiable
            };
            assert_eq!(a.verdict, expected, "{cnf:?} by {:?}", a.rule);
            // The producer hands the Harnais the same thing through its own door.
            assert_eq!(check_trial(&Route::default(), &cnf, 10_000), expected);
            let rule = a.rule.expect("a settled call names its stage") as usize;
            by[rule][usize::from(expected == Checked::Unsatisfiable)] += 1;
        }
    }
    println!("[models, refutations] by matching, parity, search: {by:?}");
    let [matching, parity, search] = by;
    assert!(matching.iter().chain(&search).all(|&n| n >= 100), "{by:?}");
    // The parity stage only refutes: a system that holds together is left to the search.
    assert!(parity[0] == 0 && parity[1] >= 100, "{by:?}");
}

#[test]
fn the_route_refuses_what_the_harnais_refuses() {
    let wide = Cnf {
        vars: 97,
        clauses: vec![vec![1, 2, 3]],
    };
    let small = pigeons(3, 2);
    for (cnf, conflicts, verdict) in [
        (&wide, 10, Checked::InvalidRequest),
        (&small, 100_001, Checked::InvalidRequest),
        (&small, 0, Checked::Unknown),
    ] {
        let a = solve_verified(cnf, conflicts);
        assert_eq!((a.verdict, a.rule), (verdict, None));
        // Asked directly, the producer does no work on such a request.
        assert!(matches!(
            Route::default().propose(cnf, conflicts),
            Witness::Unknown
        ));
    }
    // Two objects per place are too few literals for an item: the search answers instead.
    let a = solve_verified(&small, 64);
    assert_eq!(
        (a.verdict, a.rule),
        (Checked::Unsatisfiable, Some(Rule::Search))
    );
    // A budget too small for the search is an abstention, never a guess.
    let mut rng = Rng(77);
    let hard = three_sat(90, 400, &mut rng);
    let a = solve_verified(&hard, 2);
    assert_eq!((a.verdict, a.rule), (Checked::Unknown, None));
    assert!(a.metrics.conflicts <= 2);
}

#[test]
fn the_route_decides_at_least_what_the_bounded_kernel_decides() {
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    let (mut both, mut only_route, mut only_kernel) = (0, 0, 0);
    for _ in 0..40 {
        let cnf = three_sat(92, 396, &mut rng);
        let route = solve_verified(&cnf, 128).verdict;
        let kernel = cdcl_mrv2_harness::solve_verified(&cnf, 128).verdict;
        match (settled(route), settled(kernel)) {
            (true, true) => {
                assert_eq!(route, kernel);
                both += 1;
            }
            (true, false) => only_route += 1,
            (false, true) => only_kernel += 1,
            (false, false) => {}
        }
    }
    println!("in 128 conflicts: both {both}, route only {only_route}, kernel only {only_kernel}");
    assert!(only_route >= 15 && only_kernel * 5 <= only_route);
}

#[test]
fn objects_said_to_be_in_one_place_at_most_are_still_a_placement() {
    for places in [7, 8, 9] {
        let mut cnf = pigeons(places + 1, places);
        let rows: Vec<Vec<i32>> = cnf
            .clauses
            .iter()
            .filter(|c| c.len() > 2)
            .cloned()
            .collect();
        assert_eq!(rows.len(), places + 1);
        for row in rows {
            for a in 0..row.len() {
                for b in a + 1..row.len() {
                    cnf.clauses.push(vec![-row[a], -row[b]]);
                }
            }
        }
        let a = solve_verified(&cnf, 1);
        assert_eq!(a.verdict, Checked::Unsatisfiable);
        assert_eq!(a.rule, Some(Rule::Matching));
    }
}
