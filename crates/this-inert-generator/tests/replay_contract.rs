//! Replay has two public results: the verdict and the budget left for the caller.
use this_inert_generator::cdcl_open::{rup_refutes, rup_replay};

#[test]
fn replay_charges_every_step_of_the_tiny_fixture() {
    // tests/drat_export/fixtures/tiny. Four rows cost 12. Trying and then
    // admitting the unit each cost 2 + 6. The final empty clause costs 1.
    let clauses = [vec![1, 2], vec![1, -2], vec![-1, 2], vec![-1, -2]];
    let proof = [vec![1], vec![]];
    let remaining = [
        0, 1, 2, 0, 1, 2, 0, 1, 2, 0, 1, 2, 0, 1, 0, 0, 1, 0, 0, 1, 0, 1, 0, 0, 1, 0, 0, 1, 0,
    ];
    for (budget, expected) in remaining.into_iter().enumerate() {
        let mut left = budget as u64;
        assert_eq!(rup_replay(2, &clauses, &[], &proof, &mut left), None);
        assert_eq!(left, expected, "initial allowance {budget}");
    }
    for budget in [29, 30, u64::MAX] {
        let mut left = budget;
        assert_eq!(rup_replay(2, &clauses, &[], &proof, &mut left), Some(true));
        assert_eq!(left, budget - 29);
    }
    // A conclusion reached earlier does not make the suffix free.
    let suffix = [vec![1], vec![], vec![-2, -2], vec![1, -1], vec![]];
    assert_eq!(rup_refutes(2, &clauses, &[], &suffix, 34), None);
    assert_eq!(rup_refutes(2, &clauses, &[], &suffix, 35), Some(true));
}

#[test]
fn malformed_replay_inputs_are_declined_before_debit() {
    for (vars, core) in [
        (1, vec![i32::MIN]),
        (1, vec![0]),
        (1, vec![-2]),
        (usize::MAX, vec![]),
        (
            isize::MAX as usize / std::mem::size_of::<Vec<usize>>() / 2,
            vec![],
        ),
    ] {
        let mut left = 19;
        assert_eq!(
            rup_replay(vars, &[vec![]], &core, &[vec![]], &mut left),
            Some(false)
        );
        assert_eq!(left, 19);
    }
}

#[test]
fn old_rows_survive_growth_and_repeated_literals_keep_their_meaning() {
    // The first row must remain reachable through both watches even after
    // many rows of varying length. None of the filler rows mention 1 or 2.
    let mut clauses = vec![vec![2, 1, 1]];
    for n in 3..=128 {
        clauses.push((3..=n).chain([129]).collect());
    }
    for proof in [[vec![1, 1, 2]], [vec![2, 1, 1]]] {
        assert_eq!(
            rup_refutes(129, &clauses, &[-2, -1, -2], &proof, u64::MAX),
            Some(true)
        );
        assert_eq!(
            rup_refutes(129, &clauses[1..], &[-2, -1, -2], &proof, u64::MAX),
            Some(false)
        );
    }
}

#[test]
fn short_rows_preserve_duplicate_and_tautology_charges() {
    // The duplicate costs one literal. The tautology still costs two.
    let proof = [vec![]];
    let rows = [vec![2, -2], vec![1, 1], vec![-1]];
    let mut left = 8;
    assert_eq!(rup_replay(2, &rows, &[], &proof, &mut left), Some(true));
    assert_eq!(left, 0);
    let mut left = 7;
    assert_eq!(rup_replay(2, &rows, &[], &proof, &mut left), None);
    assert_eq!(left, 0);
    let mut left = 6;
    assert_eq!(
        rup_replay(2, &rows[..2], &[], &proof, &mut left),
        Some(false)
    );
    assert_eq!(left, 0);
}
