//! Declared dimensions and referenced indices need not coincide.
use this_inert_generator::cdcl_open::{drat::Certificate, rup_replay};

#[test]
fn an_unused_tail_keeps_the_header_and_every_replay_charge() {
    let rows = [vec![-1], vec![1]];
    let proof = [vec![]];
    for budget in 0..=6 {
        let replay = |vars| {
            let mut left = budget;
            (rup_replay(vars, &rows, &[], &proof, &mut left), left)
        };
        assert_eq!(replay(1), replay(100_000));
    }
    let mut left = 5;
    let certificate = Certificate::check_additions(100_000, &rows, &proof, &mut left).unwrap();
    let (mut input, mut log) = (Vec::new(), Vec::new());
    certificate.write_to(&mut input, &mut log).unwrap();
    assert_eq!(input, b"p cnf 100000 2\n-1 0\n1 0\n");
    assert_eq!(log, b"0\n");
    assert_eq!(left, 0);
    let mut left = 2;
    assert_eq!(rup_replay(0, &[vec![]], &[], &proof, &mut left), Some(true));
    assert_eq!(left, 0);
}

#[test]
fn the_proof_can_reference_an_index_absent_from_the_premises() {
    let rows = [vec![1]];
    let proof = [vec![-257, 1]];
    let mut left = 8;
    assert_eq!(
        rup_replay(257, &rows, &[257, -1], &proof, &mut left),
        Some(true)
    );
    assert_eq!(left, 0);
    // An unproved step must be rejected even when its index is in range.
    let mut left = 4;
    assert_eq!(
        rup_replay(257, &rows, &[], &[vec![-257], vec![]], &mut left),
        Some(false)
    );
    assert_eq!(left, 0);
    // Validate all later lines even if a contradiction was already reached.
    let mut left = 9;
    assert_eq!(
        rup_replay(256, &[vec![]], &[], &[vec![-257], vec![]], &mut left),
        Some(false)
    );
    assert_eq!(left, 9);
}
