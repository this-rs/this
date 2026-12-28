use std::io::{self, Write};

use this_inert_generator::cdcl_open::{
    Witness,
    drat::{Certificate, Refusal},
    rup_replay,
};

const TINY: (&str, &str) = (
    include_str!("drat_export/fixtures/tiny.cnf"),
    include_str!("drat_export/fixtures/tiny.drat"),
);
const PIGEONS: (&str, &str) = (
    include_str!("drat_export/fixtures/pigeons.cnf"),
    include_str!("drat_export/fixtures/pigeons.drat"),
);

type Rows = Vec<Vec<i32>>;

// Test fixtures use exactly one zero-terminated row per LF-terminated line.
// This decoder reads bytes only. Proof validity is checked by the replay API.
fn rows(vars: usize, text: &str) -> Option<Rows> {
    text.strip_suffix('\n')?
        .split('\n')
        .map(|line| {
            let mut fields = line.split(' ');
            if fields.next_back()? != "0" {
                return None;
            }
            fields
                .map(|word| {
                    let lit = word.parse::<i32>().ok()?;
                    (lit != 0 && lit != i32::MIN && lit.unsigned_abs() as usize <= vars)
                        .then_some(lit)
                })
                .collect()
        })
        .collect()
}

fn dimacs(text: &str) -> Option<(usize, Rows)> {
    let (header, body) = text.split_once('\n')?;
    let (vars, count) = header.strip_prefix("p cnf ")?.split_once(' ')?;
    let vars = vars.parse().ok()?;
    let clauses = rows(vars, body)?;
    (clauses.len() == count.parse::<usize>().ok()?).then_some((vars, clauses))
}

fn additions(vars: usize, text: &str) -> Option<Rows> {
    let proof = rows(vars, text)?;
    proof.last()?.is_empty().then_some(proof)
}

fn premise() -> Vec<Vec<i32>> {
    vec![vec![1, 2], vec![1, -2], vec![-1, 2], vec![-1, -2]]
}

fn trace() -> Vec<Vec<i32>> {
    vec![vec![1], vec![]]
}

fn log(lemmas: Vec<Vec<i32>>) -> Witness {
    Witness::Refuted {
        core: vec![],
        lemmas: Some(lemmas),
    }
}

#[test]
fn emits_the_exact_pair_and_can_write_it_twice() {
    let mut cnf = premise();
    cnf.push(vec![-2, 1]);
    cnf.push(vec![-2, 1]);
    let witness = log(trace());
    let mut checks = 10_000;
    let cert = Certificate::check(2, &cnf, &witness, &mut checks).unwrap();
    let remaining = checks;
    for _ in 0..2 {
        let (mut dimacs, mut proof) = (Vec::new(), Vec::new());
        cert.write_to(&mut dimacs, &mut proof).unwrap();
        assert_eq!(
            dimacs,
            b"p cnf 2 6\n1 2 0\n1 -2 0\n-1 2 0\n-1 -2 0\n-2 1 0\n-2 1 0\n"
        );
        assert_eq!(proof, b"1 0\n0\n");
    }
    assert_eq!(remaining, checks);
}

#[test]
fn round_trip_and_compare_every_replay_budget_on_both_fixtures() {
    for (input_text, drat) in [TINY, PIGEONS] {
        let (vars, cnf) = dimacs(input_text).unwrap();
        let proof = additions(vars, drat).unwrap();
        let mut left = 10_000;
        let cert = Certificate::check_additions(vars, &cnf, &proof, &mut left).unwrap();
        let used = 10_000 - left;
        assert!(used > 0);
        let (mut input, mut log) = (Vec::new(), Vec::new());
        cert.write_to(&mut input, &mut log).unwrap();
        assert_eq!(input, input_text.as_bytes());
        assert_eq!(log, drat.as_bytes());

        for limit in 0..=used + 1 {
            let (mut direct, mut export) = (limit, limit);
            let verdict = rup_replay(vars, &cnf, &[], &proof, &mut direct);
            let result = Certificate::check_additions(vars, &cnf, &proof, &mut export);
            assert_eq!(direct, export);
            if limit < used {
                assert_eq!(verdict, None);
                assert_eq!(result.unwrap_err(), Refusal::ReplayBudget);
            } else {
                assert_eq!(verdict, Some(true));
                result.unwrap();
            }
        }
    }
}

#[test]
fn conditional_or_incomplete_witnesses_are_not_global_proofs() {
    let cnf = [vec![1]];
    let proof = vec![vec![1]];
    let mut checks = 10_000;
    assert_eq!(rup_replay(1, &cnf, &[-1], &proof, &mut checks), Some(true));
    let before = checks;
    for (witness, error) in [
        (Witness::Model(vec![true]), Refusal::NotRefuted),
        (Witness::Unknown, Refusal::NotRefuted),
        (
            Witness::Refuted {
                core: vec![-1],
                lemmas: Some(proof),
            },
            Refusal::UnderAssumptions,
        ),
        (
            Witness::Refuted {
                core: vec![],
                lemmas: None,
            },
            Refusal::NoProofLog,
        ),
        (log(vec![]), Refusal::InvalidProof),
        (log(vec![vec![1]]), Refusal::InvalidProof),
    ] {
        assert_eq!(
            Certificate::check(1, &cnf, &witness, &mut checks).unwrap_err(),
            error
        );
        assert_eq!(checks, before);
    }
}

#[test]
fn nonportable_literals_and_sizes_fail_before_replay() {
    let cnf = premise();
    let proof = trace();
    let mut checks = 10_000;
    for row in [
        vec![0],
        vec![i32::MIN],
        vec![3],
        vec![-3],
        vec![2, 2],
        vec![2, -2],
    ] {
        let mut bad = cnf.clone();
        bad.push(row.clone());
        assert_eq!(
            Certificate::check_additions(2, &bad, &proof, &mut checks).unwrap_err(),
            Refusal::NonPortableClause
        );
        let bad = vec![row, vec![]];
        assert_eq!(
            Certificate::check_additions(2, &cnf, &bad, &mut checks).unwrap_err(),
            Refusal::NonPortableClause
        );
        assert_eq!(checks, 10_000);
    }
    assert_eq!(
        Certificate::check_additions(usize::MAX, &cnf, &proof, &mut checks).unwrap_err(),
        Refusal::SizeOutOfRange
    );
    assert_eq!(checks, 10_000);
}

#[test]
fn missing_premise_and_unjustified_steps_fail_closed() {
    let cnf = premise();
    let mut checks = 10_000;
    let mut changed = cnf.clone();
    changed[3][1] = 2;
    for (input, proof) in [
        (&cnf[..3], trace()),
        (&changed[..], trace()),
        (&cnf[..], vec![vec![]]),
        (&cnf[..], vec![vec![], vec![1], vec![]]),
    ] {
        let mut direct = checks;
        assert_eq!(rup_replay(2, input, &[], &proof, &mut direct), Some(false));
        assert_eq!(
            Certificate::check_additions(2, input, &proof, &mut checks).unwrap_err(),
            Refusal::InvalidProof
        );
        assert_eq!(checks, direct);
    }
}

#[test]
fn a_valid_suffix_cannot_hide_an_unjustified_addition() {
    let proof = [vec![3], vec![1], vec![]];
    let cnf = premise();
    let mut checks = 10_000;
    Certificate::check_additions(3, &cnf, &proof[1..], &mut checks).unwrap();
    assert_eq!(
        Certificate::check_additions(3, &cnf, &proof, &mut checks).unwrap_err(),
        Refusal::InvalidProof
    );
}

struct FlushFails;
impl Write for FlushFails {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Err(io::ErrorKind::BrokenPipe.into())
    }
}

#[test]
fn io_errors_propagate_on_both_streams() {
    let cnf = premise();
    let proof = trace();
    let cert = Certificate::check_additions(2, &cnf, &proof, &mut 10_000).unwrap();
    let mut untouched = Vec::new();
    assert_eq!(
        cert.write_to(FlushFails, &mut untouched)
            .unwrap_err()
            .kind(),
        io::ErrorKind::BrokenPipe
    );
    assert!(untouched.is_empty());
    assert_eq!(
        cert.write_to(io::sink(), FlushFails).unwrap_err().kind(),
        io::ErrorKind::BrokenPipe
    );
    let mut short = [0; 1];
    assert_eq!(
        cert.write_to(&mut short[..], &mut untouched)
            .unwrap_err()
            .kind(),
        io::ErrorKind::WriteZero
    );
    assert!(untouched.is_empty());
    assert_eq!(
        cert.write_to(io::sink(), &mut short[..])
            .unwrap_err()
            .kind(),
        io::ErrorKind::WriteZero
    );
}

#[test]
fn the_complete_log_is_charged_and_preserved_after_a_first_conclusion() {
    let cnf = premise();
    let proof = [vec![1], vec![], vec![-2], vec![]];
    let mut prefix = 1000;
    assert_eq!(
        rup_replay(2, &cnf, &[], &proof[..2], &mut prefix),
        Some(true)
    );
    let mut short = 1000 - prefix;
    assert_eq!(
        Certificate::check_additions(2, &cnf, &proof, &mut short).unwrap_err(),
        Refusal::ReplayBudget
    );
    let (mut direct, mut export) = (1000, 1000);
    assert_eq!(rup_replay(2, &cnf, &[], &proof, &mut direct), Some(true));
    let cert = Certificate::check_additions(2, &cnf, &proof, &mut export).unwrap();
    assert_eq!(direct, export);
    let mut log = Vec::new();
    cert.write_to(io::sink(), &mut log).unwrap();
    assert_eq!(log, b"1 0\n0\n-2 0\n0\n");
    let before = export;
    let bad = [vec![1], vec![], vec![0], vec![]];
    assert_eq!(
        Certificate::check_additions(2, &cnf, &bad, &mut export).unwrap_err(),
        Refusal::NonPortableClause
    );
    assert_eq!(
        Certificate::check_additions(2, &cnf, &proof[..3], &mut export).unwrap_err(),
        Refusal::InvalidProof
    );
    assert_eq!(export, before);
}

#[test]
fn an_empty_premise_does_not_truncate_dimacs() {
    let cnf = [vec![1], vec![], vec![-1]];
    let proof = [vec![]];
    let cert = Certificate::check_additions(1, &cnf, &proof, &mut 1000).unwrap();
    let (mut dimacs, mut log) = (Vec::new(), Vec::new());
    cert.write_to(&mut dimacs, &mut log).unwrap();
    assert_eq!(dimacs, b"p cnf 1 3\n1 0\n0\n-1 0\n");
    assert_eq!(log, b"0\n");
}

#[test]
fn every_single_sign_change_in_tiny_has_a_countermodel_and_invalidates_export() {
    let (input_text, drat) = TINY;
    let (vars, original) = dimacs(input_text).unwrap();
    let proof = additions(vars, drat).unwrap();
    for i in 0..4 {
        for j in 0..2 {
            let mut rows = original.clone();
            rows[i][j] *= -1;
            // Each original row excludes exactly one of these four explicit models.
            let model = [[false, false], [false, true], [true, false], [true, true]][i];
            assert!(rows.iter().all(|row| {
                row.iter()
                    .any(|&lit| model[lit.unsigned_abs() as usize - 1] == (lit > 0))
            }));
            assert_eq!(
                Certificate::check_additions(vars, &rows, &proof, &mut 10_000).unwrap_err(),
                Refusal::InvalidProof
            );
            #[cfg(feature = "harness")]
            {
                use this_harness::constraint_proof::{
                    Checked, Cnf, Witness as HarnaisWitness, verify_witness,
                };
                assert_eq!(
                    verify_witness(
                        &Cnf {
                            vars,
                            clauses: rows
                        },
                        HarnaisWitness::RupAdditionsV1(proof.clone())
                    ),
                    Checked::InvalidWitness
                );
            }
        }
    }
}

#[test]
fn every_proper_byte_prefix_of_a_fixture_is_incomplete() {
    for (cnf, drat) in [TINY, PIGEONS] {
        let (vars, _) = dimacs(cnf).unwrap();
        for n in 0..cnf.len() {
            assert!(dimacs(&cnf[..n]).is_none());
        }
        for n in 0..drat.len() {
            assert!(additions(vars, &drat[..n]).is_none());
        }
    }
}

#[cfg(feature = "harness")]
#[test]
fn harness_checks_the_exported_bytes_against_their_exact_premises() {
    use this_harness::constraint_proof::{Checked, Cnf, Witness as HarnaisWitness, verify_witness};
    for (input_text, drat) in [TINY, PIGEONS] {
        let (vars, clauses) = dimacs(input_text).unwrap();
        let proof = additions(vars, drat).unwrap();
        let cert = Certificate::check_additions(vars, &clauses, &proof, &mut 10_000).unwrap();
        let (mut input, mut written) = (Vec::new(), Vec::new());
        cert.write_to(&mut input, &mut written).unwrap();
        let (vars, clauses) = dimacs(std::str::from_utf8(&input).unwrap()).unwrap();
        let proof = additions(vars, std::str::from_utf8(&written).unwrap()).unwrap();
        let mut decoded = Cnf { vars, clauses };
        let log = HarnaisWitness::RupAdditionsV1(proof);
        assert_eq!(
            verify_witness(&decoded, log.clone()),
            Checked::Unsatisfiable
        );
        decoded.clauses.pop();
        assert_eq!(verify_witness(&decoded, log), Checked::InvalidWitness);
    }
}

#[test]
fn refusal_messages_distinguish_incomplete_evidence_from_exhaustion() {
    // Hosts that report errors through std::error::Error must be able to
    // distinguish a retryable budget limit from a malformed certificate.
    let cases = [
        (Refusal::NotRefuted, "no refutation witness"),
        (
            Refusal::UnderAssumptions,
            "refutation depends on assumptions",
        ),
        (Refusal::NoProofLog, "no logged proof"),
        (
            Refusal::SizeOutOfRange,
            "DIMACS dimensions cannot be represented",
        ),
        (
            Refusal::NonPortableClause,
            "invalid literal, duplicate literal or tautology",
        ),
        (Refusal::InvalidProof, "invalid or incomplete RUP proof"),
        (Refusal::ReplayBudget, "RUP replay budget exhausted"),
    ];
    let mut messages = std::collections::BTreeSet::new();
    for (reason, expected) in cases {
        let diagnostic: &dyn std::error::Error = &reason;
        assert_eq!(diagnostic.to_string(), expected);
        assert!(messages.insert(expected));
    }
}

#[test]
fn short_writes_and_failures_inside_long_rows_preserve_the_stream_contract() {
    struct Short {
        bytes: Vec<u8>,
        limit: usize,
        interrupted: bool,
        flushed: bool,
    }

    impl Short {
        fn new(limit: usize) -> Self {
            Self {
                bytes: Vec::new(),
                limit,
                interrupted: false,
                flushed: false,
            }
        }
    }

    impl Write for Short {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            if !self.interrupted {
                self.interrupted = true;
                return Err(io::ErrorKind::Interrupted.into());
            }
            if self.bytes.len() == self.limit {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            let n = data.len().min(7).min(self.limit - self.bytes.len());
            self.bytes.extend_from_slice(&data[..n]);
            Ok(n)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.flushed = true;
            Ok(())
        }
    }

    let row: Vec<i32> = (1..=2048)
        .map(|v| if v % 2 == 0 { v } else { -v })
        .collect();
    let cnf = [vec![], row.clone()];
    let proof = [row.clone(), vec![]];
    let cert = Certificate::check_additions(2048, &cnf, &proof, &mut 1_000_000).unwrap();
    let mut line = Vec::new();
    for value in row {
        write!(line, "{value} ").unwrap();
    }
    line.extend_from_slice(b"0\n");
    let formula = [b"p cnf 2048 2\n0\n".as_slice(), &line].concat();
    let trace = [line.as_slice(), b"0\n"].concat();
    let mut a = Short::new(usize::MAX);
    let mut b = Short::new(usize::MAX);
    cert.write_to(&mut a, &mut b).unwrap();
    assert!(a.flushed && b.flushed);
    assert_eq!(a.bytes, formula);
    assert_eq!(b.bytes, trace);

    for limit in [1, 1023, 1024, 1025, 8193, trace.len() - 1] {
        let mut a = Short::new(limit);
        let mut b = Short::new(usize::MAX);
        assert_eq!(
            cert.write_to(&mut a, &mut b).unwrap_err().kind(),
            io::ErrorKind::BrokenPipe
        );
        assert_eq!(a.bytes, formula[..limit]);
        assert!(!a.flushed && !b.interrupted && !b.flushed);

        let mut a = Short::new(usize::MAX);
        let mut b = Short::new(limit);
        assert_eq!(
            cert.write_to(&mut a, &mut b).unwrap_err().kind(),
            io::ErrorKind::BrokenPipe
        );
        assert_eq!(a.bytes, formula);
        assert_eq!(b.bytes, trace[..limit]);
        assert!(a.flushed && !b.flushed);
    }
}
