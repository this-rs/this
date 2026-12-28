//! Export has stricter row syntax than the raw RUP verifier.
use this_inert_generator::cdcl_open::{
    drat::{Certificate, Refusal},
    rup_replay,
};

#[test]
fn overwide_rows_in_either_stream_are_declined_before_debit() {
    let repeated = vec![vec![1; 65_536], vec![-1]];
    let wide_proof = [vec![-1; 65_536], vec![]];
    let closing = [vec![]];
    for mut checks in [0, 5, u64::MAX] {
        let before = checks;
        for (premises, proof) in [
            (&repeated[..], &closing[..]),
            (&repeated[1..], &wide_proof[..]),
        ] {
            assert_eq!(
                Certificate::check_additions(1, premises, proof, &mut checks).unwrap_err(),
                Refusal::NonPortableClause
            );
            assert_eq!(checks, before);
        }
        // An incomplete proof still has priority over the format of a row.
        assert_eq!(
            Certificate::check_additions(1, &repeated, &wide_proof[..1], &mut checks).unwrap_err(),
            Refusal::InvalidProof
        );
        assert_eq!(checks, before);
    }
    // Repeated literals remain valid in the raw checker and are charged once.
    let mut checks = 5;
    assert_eq!(
        rup_replay(1, &repeated, &[], &closing, &mut checks),
        Some(true)
    );
    assert_eq!(checks, 0);
}

#[test]
fn the_full_declared_width_is_portable() {
    let n = 65_536_i32;
    let mut rows = [(1..=n).rev().collect::<Vec<_>>(), vec![n], vec![-n]];
    let proof = [vec![]];
    let mut checks = n as u64 + 6;
    Certificate::check_additions(n as usize, &rows, &proof, &mut checks).unwrap();
    assert_eq!(checks, 0);
    rows[0].push(-n);
    let mut checks = 7;
    assert_eq!(
        Certificate::check_additions(n as usize, &rows, &proof, &mut checks).unwrap_err(),
        Refusal::NonPortableClause
    );
    assert_eq!(checks, 7);
}
