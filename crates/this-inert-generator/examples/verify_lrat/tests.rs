use super::lrat;

const TINY: (&str, &str, &str) = (
    include_str!("fixtures/tiny.cnf"),
    "1 0\n0\n",
    include_str!("fixtures/tiny.lrat"),
);
const PIGEONS: (&str, &str, &str) = (
    include_str!("fixtures/pigeons.cnf"),
    "-5 12 9 0\n-3 0\n-8 5 0\n-12 5 0\n-4 12 0\n5 0\n0\n",
    include_str!("fixtures/pigeons.lrat"),
);

#[test]
fn the_two_rup_examples_match_their_stated_additions() {
    // These fixed RUP examples preserve addition order, but the
    // annotated version can permute literals within a clause.
    for (cnf, unlabelled, trace) in [TINY, PIGEONS] {
        let (vars, _) = lrat::dimacs(cnf).unwrap();
        let mut expected = lrat::additions(vars, unlabelled).unwrap();
        lrat::verify(cnf, trace).unwrap();
        lrat::verify_interchange(cnf, trace.as_bytes()).unwrap();
        let mut actual = vec![];
        for line in trace.lines() {
            let mut fields = line.split_whitespace().skip(1).peekable();
            if fields.peek() == Some(&"d") {
                continue;
            }
            actual.push(
                fields
                    .take_while(|s| *s != "0")
                    .map(|s| s.parse::<i32>().unwrap())
                    .collect::<Vec<_>>(),
            );
        }
        for row in expected.iter_mut().chain(&mut actual) {
            row.sort_unstable();
        }
        assert_eq!(expected, actual);
    }
}

#[test]
fn an_omitted_residual_cannot_refute_a_satisfiable_formula() {
    // All three premises are true when both variables are true. For
    // either proposed witness the omitted clause 3 must be checked.
    let cnf = "p cnf 2 3\n1 2 0\n1 0\n2 0\n";
    for trace in ["4 -2 0 -1 2 0\n5 0 3 4 0\n", "4 -2 -2 1 0 0\n5 0 3 4 0\n"] {
        assert_eq!(
            lrat::verify_interchange(cnf, trace.as_bytes()).unwrap_err(),
            "lemma 4, expected block for active clause 3"
        );
    }
}

#[test]
fn a_new_contradiction_is_not_a_core_of_the_original_formula() {
    let original = b"c comment\np cnf 2 3\n1 0\n-1 0\n2 0\n";
    lrat::check_core(original, b"p cnf 2 2\n1 0  -1 0\n").unwrap();
    for invalid in [
        "p cnf 2 2\n2 0\n-2 0\n",
        "p cnf 2 2\n1 0\n1 0\n",
        "p cnf 2 2\n-1 0\n1 0\n",
        "p cnf 3 1\n2 0\n",
        "p cnf 2 2\n1 0\n",
        "p cnf 2 1\n2 2 0\n",
    ] {
        assert!(
            lrat::check_core(original, invalid.as_bytes()).is_err(),
            "{invalid}"
        );
    }
    let repeated = b"p cnf 1 1\n1 1 0\n";
    lrat::check_core(repeated, repeated).unwrap();
    assert!(lrat::check_core(repeated, b"p cnf 1 1\n1 0\n").is_err());
    assert!(lrat::verify_interchange("p cnf 1 1\n1 1 0\n", b"2 0 1 0\n").is_err());
}

#[test]
fn both_profiles_reject_every_tiny_sign_change() {
    let (dimacs, drat, trace) = TINY;
    let (vars, original) = lrat::dimacs(dimacs).unwrap();
    assert!(lrat::additions(vars, drat).is_ok());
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
            let mut changed = String::from("p cnf 2 4\n");
            for row in &rows {
                changed.push_str(&format!("{} {} 0\n", row[0], row[1]));
            }
            assert!(lrat::verify(&changed, trace).is_err());
            assert!(lrat::verify_interchange(&changed, trace.as_bytes()).is_err());
        }
    }
}

#[test]
fn every_proper_byte_prefix_of_a_fixture_is_incomplete() {
    for (cnf, drat, trace) in [TINY, PIGEONS] {
        let (vars, _) = lrat::dimacs(cnf).unwrap();
        for n in 0..cnf.len() {
            assert!(lrat::dimacs(&cnf[..n]).is_err());
        }
        for n in 0..drat.len() {
            assert!(lrat::additions(vars, &drat[..n]).is_err());
        }
        for n in 0..trace.len() {
            assert!(lrat::verify(cnf, &trace[..n]).is_err());
        }
    }
}

#[test]
fn positive_hints_must_end_in_a_real_conflict_on_active_clauses() {
    let (cnf, _, proof) = TINY;
    let changed = cnf.replace("-1 -2 0", "-1 2 0");
    assert_eq!(
        lrat::verify(&changed, proof).unwrap_err(),
        "lemma 7, hint 4 already satisfied"
    );
    for (before, after) in [
        ("5 1 0", "4 1 0"),         // reuses a premise id
        ("1 2 0", "1 5 0"),         // self reference
        ("1 2 0", "1 -2 0"),        // block does not cover the pivot
        ("5 3 4 0", "1 3 4 0"),     // deleted clause
        ("5 3 4 0", "3 5 4 0"),     // first hint not unit
        ("5 3 4 0", "5 3 0"),       // no closing conflict
        ("5 3 4 0", "5 3 4 3 0"),   // ignored suffix
        ("5 d 1 2", "5 d 1 1"),     // repeated deletion
        ("7 0", "7 -2147483648 0"), // nonportable literal
    ] {
        let mutant = proof.replacen(before, after, 1);
        assert_ne!(mutant, proof);
        assert!(lrat::verify(cnf, &mutant).is_err(), "{mutant}");
        assert!(
            lrat::verify_interchange(cnf, mutant.as_bytes()).is_err(),
            "{mutant}"
        );
    }
    assert!(lrat::verify(cnf, &format!("{proof}7 d 3 0\n")).is_err());
}

#[test]
fn repeated_hints_are_local_and_never_justify_a_conflict_by_themselves() {
    let (cnf, _, proof) = TINY;
    let repeated = proof.replace("5 3 4 0", "5 3 5 4 0");
    assert!(lrat::verify(cnf, &repeated).is_err());
    lrat::verify_interchange(cnf, repeated.as_bytes()).unwrap();
    // Same unit again, with no contradictory last hint. Also try a reference
    // consumed in an earlier lemma, but removed before this one.
    for hints in ["5 3 5 0", "5 3 1 4 0", "5 5 3 3 0", "5 3 4 5 0"] {
        let changed = proof.replace("5 3 4 0", hints);
        assert!(lrat::verify_interchange(cnf, changed.as_bytes()).is_err());
    }
}

#[test]
fn only_checked_deletions_may_follow_a_closed_interchange_trace() {
    let (cnf, _, proof) = TINY;
    lrat::verify_interchange(cnf, format!("{proof}7 d 3 4 0\n").as_bytes()).unwrap();
    for suffix in [
        "7 d 1 0\n",
        "7 d 3 3 0\n",
        "7 d 3\n",
        "7 d 99 0\n",
        "8 0 7 0\n",
        "7 d 3 0\n8 0 7 0\n",
    ] {
        assert!(lrat::verify_interchange(cnf, format!("{proof}{suffix}").as_bytes()).is_err());
    }
}

#[test]
fn binary_and_ascii_traces_from_lrat_trim_agree() {
    // The two outputs of LRAT-TRIM for the tiny fixture.
    let binary = [
        97, 10, 2, 0, 2, 4, 0, 100, 4, 2, 0, 97, 12, 0, 10, 6, 8, 0, 100, 10, 8, 6, 0,
    ];
    let text = "5 1 0 1 2 0\n5 d 2 1 0\n6 0 5 3 4 0\n6 d 5 4 3 0\n";
    let (cnf, _, _) = TINY;
    assert_eq!(lrat::binary_to_ascii(cnf, &binary).unwrap(), text);
    lrat::verify_interchange(cnf, text.as_bytes()).unwrap();
    lrat::verify_interchange(cnf, &binary).unwrap();
    // The prefix ending at byte 18 is itself a complete proof before cleanup.
    for i in 0..binary.len() {
        assert_eq!(lrat::verify_interchange(cnf, &binary[..i]).is_ok(), i == 18);
    }
    let altered = cnf.replace("-1 -2 0", "-1 2 0");
    assert!(lrat::verify_interchange(&altered, &binary).is_err());
}

#[test]
fn binary_records_use_canonical_signed_integers_and_complete_lists() {
    let enc = [97, 128, 1, 129, 1, 0, 254, 255, 255, 255, 15, 0];
    assert_eq!(
        lrat::binary_to_ascii(TINY.0, &enc).unwrap(),
        "64 -64 0 2147483647 0\n"
    );
    for bytes in [
        &[97, 10, 2, 0, 2, 4][..],
        &[97, 128],
        &[97, 1, 0, 0],
        &[97, 130, 0, 0, 0],
        &[97, 128, 128, 128, 128, 16, 0, 0],
        &[97, 128, 128, 128, 128, 128, 0, 0, 0],
        &[100, 2],
        &[0],
    ] {
        assert!(lrat::binary_to_ascii(TINY.0, bytes).is_err());
    }
}

#[test]
fn signed_blocks_must_cover_every_active_residual_in_order() {
    let (cnf, _, proof) = TINY;
    let check = |line: &str| {
        let trace = proof.replace("5 1 0 1 2 0", line);
        assert!(lrat::verify(cnf, &trace).is_err());
        lrat::verify_interchange(cnf, trace.as_bytes())
    };
    check("5 1 0 -3 1 -4 2 0").unwrap();
    // LPR: overwrite both variables. Only row 4 is endangered and
    // its entire residual is empty, so the two hints must conflict.
    check("5 1 1 2 0 -4 1 2 0").unwrap();
    for line in [
        "5 1 0 -3 1 0",
        "5 1 0 -4 2 -3 1 0",
        "5 1 0 -3 1 -3 1 -4 2 0",
        "5 1 0 -3 1 -4 1 0",
        "5 1 0 -3 1 -4 2 -5 1 0",
        "5 1 0 -3 1 -4 2 1 0",
        "5 1 0 -2147483648 0",
        "5 1 1 2 0 -4 1 0",
        "5 1 1 -1 0 -4 1 2 0",
        "5 1 1 2 0 0",
        "5 1 0 -4 1 2 0",
        "5 1 0 1 2 -3 0",
    ] {
        assert!(check(line).is_err(), "{line}");
    }
}

#[test]
fn binary_rat_uses_signed_hints_and_never_justifies_an_empty_clause_by_a_pivot() {
    let binary = [
        97, 10, 2, 0, 7, 2, 9, 4, 0, 100, 2, 4, 0, 97, 14, 0, 10, 6, 8, 0,
    ];
    lrat::verify_interchange(TINY.0, &binary).unwrap();
    for pos in [4, 6] {
        let mut changed = binary;
        changed[pos] -= 1;
        assert!(lrat::verify_interchange(TINY.0, &changed).is_err());
    }
    assert!(lrat::verify_interchange("p cnf 0 0\n", b"1 0 0\n").is_err());
    assert!(lrat::verify_interchange("p cnf 1 1\n1 0\n", b"2 0 -1 0\n").is_err());
    lrat::verify_interchange("p cnf 0 1\n0\n", b"").unwrap();
    assert!(lrat::verify("p cnf 0 1\n0\n", "").is_err());
    assert!(lrat::verify_interchange("p cnf 0 1\n0\n", b"1 d 9 0\n").is_err());
}

#[test]
fn flexible_layout_and_gaps_do_not_renumber_the_premises() {
    let cnf = "c header\r\np  cnf 2\t4\r\n 1 2 0  1\n-2 0\nc other\n-1 2 0\n-1 -2 0";
    let trace = "c test\n 5  1\t0 1 2 0\r\n6 d 1 2 0\n7 0 5 3 4 0";
    lrat::verify_interchange(cnf, trace.as_bytes()).unwrap();
    assert!(lrat::verify(cnf, trace).is_err());
    for bad in [
        trace.replace("6 d", "99 d"),
        trace.replace("6 d", "4 d"),
        trace.replace("5 3 4", "5 3 2"),
        format!("{trace}\ncorrupt"),
    ] {
        assert!(lrat::verify_interchange(cnf, bad.as_bytes()).is_err());
    }
    for bad in [
        cnf.replace("2\t4", "2\t3"),
        cnf.replace("1 2 0", "1 3 0"),
        cnf.replace("-1 -2 0", "-1 -2"),
    ] {
        assert!(lrat::verify_interchange(&bad, trace.as_bytes()).is_err());
    }
}

#[test]
fn extensions_do_not_expand_the_dimacs_premises() {
    let (cnf, _, proof) = TINY;
    let extra = proof.replace("7 0", "6 3 0 0\n7 0");
    lrat::verify_interchange(cnf, extra.as_bytes()).unwrap();
    assert!(lrat::verify(cnf, &extra).is_err());
    for changed in [
        extra.replace("6 3", "6 1"),
        extra.replace("6 3", "6 2"),
        extra.replace("6 3 0 0", "6 3 0 5 0"),
    ] {
        assert!(lrat::verify_interchange(cnf, changed.as_bytes()).is_err());
    }
}

#[test]
fn text_integers_keep_their_canonical_spelling() {
    let (cnf, _, proof) = TINY;
    // The integer parser is shared by headers, clauses, record IDs and hints.
    for field in [
        "+2",
        "02",
        "-0",
        "00",
        "2_0",
        "",
        "2x",
        "2147483648",
        "-2147483649",
    ] {
        let header = cnf.replacen("cnf 2", &format!("cnf {field}"), 1);
        assert!(lrat::verify(&header, proof).is_err());
        assert!(lrat::verify_interchange(&header, proof.as_bytes()).is_err());
    }
    for (from, to) in [
        ("5 1 0", "05 1 0"),
        ("1 2 0", "1 +2 0"),
        ("5 1 0", "5 1 -0"),
        ("7 0", "2147483648 0"),
        ("5 3 4 0", "5 3 4 00"),
    ] {
        let changed = proof.replacen(from, to, 1);
        assert_ne!(changed, proof);
        assert!(lrat::verify(cnf, &changed).is_err());
        assert!(lrat::verify_interchange(cnf, changed.as_bytes()).is_err());
    }
    let largest = proof.replacen("7 0", "2147483647 0", 1);
    lrat::verify(cnf, &largest).unwrap();
    lrat::verify_interchange(cnf, largest.as_bytes()).unwrap();
}

#[test]
fn direct_binary_replay_matches_the_text_oracle_for_every_one_byte_edit() {
    // Includes a multi-literal LPR witness, a signed block and cleanup
    // after the empty clause. Only the test oracle renders the whole trace.
    let bytes = [
        97, 10, 2, 2, 4, 0, 9, 2, 4, 0, 100, 2, 4, 0, 97, 14, 0, 10, 6, 8, 0, 100, 10, 8, 6, 0,
    ];
    let (cnf, _, _) = TINY;
    assert_eq!(
        lrat::binary_to_ascii(cnf, &bytes).unwrap(),
        "5 1 1 2 0 -4 1 2 0\n5 d 1 2 0\n7 0 5 3 4 0\n7 d 5 4 3 0\n"
    );
    lrat::verify_interchange(cnf, &bytes).unwrap();
    for i in 0..bytes.len() {
        for byte in 0..=u8::MAX {
            let mut mutated = bytes;
            mutated[i] = byte;
            let expected = lrat::binary_to_ascii(cnf, &mutated)
                .and_then(|text| lrat::verify_interchange(cnf, text.as_bytes()));
            assert_eq!(
                lrat::verify_interchange(cnf, &mutated).is_ok(),
                expected.is_ok(),
                "offset {i}, replacement {byte}"
            );
        }
    }
}

#[test]
fn implicit_deletions_never_recycle_an_id_or_reopen_a_conclusion() {
    let (cnf, _, _) = TINY;
    // Id 64 is a multi-byte integer. Its deletion does not free the id.
    let mut trace = vec![97, 128, 1, 2, 0, 2, 4, 0, 100, 128, 1, 0];
    let mut reused = trace.clone();
    reused.extend([97, 128, 1, 2, 0, 2, 4, 0, 97, 132, 1, 0, 128, 1, 6, 8, 0]);
    assert!(lrat::verify_interchange(cnf, &reused).is_err());
    trace.extend([97, 130, 1, 2, 0, 2, 4, 0, 97, 132, 1, 0, 130, 1, 6, 8, 0]);
    lrat::verify_interchange(cnf, &trace).unwrap();
    trace.extend([100, 132, 1, 0]);
    lrat::verify_interchange(cnf, &trace).unwrap();
    trace.extend([97, 134, 1, 0, 130, 1, 6, 8, 0]);
    assert!(lrat::verify_interchange(cnf, &trace).is_err());
}

#[test]
fn residuals_span_premises_and_sparse_additions_in_order() {
    // Duplicate the third premise as a checked addition at a sparse ID.
    // Delete the original. Pivot 1 still needs blocks for 4 and 2147483645.
    let prefix = "2147483645 -1 2 0 3 0\n2147483645 d 3 0\n";
    let tail = "2147483647 0 2147483646 2147483645 4 0\n";
    let check = |blocks: &str| {
        let trace = format!("{prefix}2147483646 1 0 {blocks} 0\n{tail}");
        lrat::verify_interchange(TINY.0, trace.as_bytes())
    };
    check("-4 2 -2147483645 1").unwrap();
    for invalid in ["-4 2", "-2147483645 1", "-2147483645 1 -4 2", "-3 1 -4 2"] {
        assert!(check(invalid).is_err(), "{invalid}");
    }
    let trace =
        format!("{prefix}2147483646 1 0 -4 2 -2147483645 1 0\n2147483646 d 2147483645 0\n{tail}");
    assert!(lrat::verify_interchange(TINY.0, trace.as_bytes()).is_err());
}

#[test]
fn blocked_residuals_undo_local_facts_but_keep_the_prefix() {
    // Residual 3 assigns -v before discovering that 3 is already true.
    // Residuals 4 and 6 need opposite signs of v in their own branches.
    for v in [2, i32::MAX] {
        let cnf = format!(
            "p cnf 2147483647 6\n1 {v} 0\n1 -{v} 0\n-1 {v} 3 0\n-1 -{v} 0\n3 0\n-1 {v} 0\n"
        );
        let proof = "7 1 0 5 -3 -4 2 -6 1 0\n8 0 7 6 4 0\n";
        lrat::verify_interchange(&cnf, proof.as_bytes()).unwrap();
        for bad in [proof.replace("5 -3", "-3"), proof.replace("-4 2", "-4")] {
            assert!(lrat::verify_interchange(&cnf, bad.as_bytes()).is_err());
        }
    }
}

#[test]
fn holes_and_deletions_are_inactive_on_both_sides_of_the_dense_gap() {
    for id in [20, 21, i32::MAX - 1] {
        let proof = format!("{id} 1 0 1 2 0\n{} 0 {id} 3 4 0\n", id + 1);
        for trace in [
            proof.clone(),
            proof.replace("1 2 0\n", &format!("1 2 0\n{id} d 1 2 0\n")),
        ] {
            lrat::verify(TINY.0, &trace).unwrap();
            lrat::verify_interchange(TINY.0, trace.as_bytes()).unwrap();
        }
        for bad in [
            proof.replace(&format!("0 {id} 3"), "0 5 3"),
            proof.replace("1 2 0\n", &format!("1 2 0\n{id} d {id} 0\n")),
            proof.replace("1 2 0\n", &format!("1 2 0\n{id} d 5 0\n")),
        ] {
            assert!(lrat::verify(TINY.0, &bad).is_err());
            assert!(lrat::verify_interchange(TINY.0, bad.as_bytes()).is_err());
        }
    }
}

#[test]
fn long_rows_and_decimal_boundaries_preserve_the_admission_rules() {
    let row = "1 2 3 4 5 6 7 8 9 10 11 12";
    let cnf = format!("p cnf 2147483647 3\n{row} 2147483647 0\n1 0\n-1 0\n");
    let proof = "4 0 2 3 0\n";
    lrat::verify(&cnf, proof).unwrap();
    let wrapped = cnf.replace("5 6", "5\r\n c comment\r\n\t6");
    lrat::verify_interchange(&wrapped, proof.as_bytes()).unwrap();
    for token in [
        "-3",
        "12",
        "-2147483648",
        "2147483648",
        "2147483649",
        "42949672960",
        "01",
        "0x1",
        "3c",
    ] {
        let bad = cnf.replace("2147483647 0", &format!("{token} 0"));
        assert!(lrat::verify(&bad, proof).is_err());
        assert!(lrat::verify_interchange(&bad, proof.as_bytes()).is_err());
        let bad = format!("4 {row} {token} 0 2 0\n5 0 2 3 0\n");
        assert!(lrat::verify_interchange(&cnf, bad.as_bytes()).is_err());
    }
    for bad in ["3 d1 0\n", "3 d+1 0\n", "3 d 01 0\n", "3 d -0 0\n"] {
        assert!(lrat::verify_interchange(&cnf, format!("{bad}{proof}").as_bytes()).is_err());
    }
}

#[test]
fn dense_storage_limits_do_not_limit_valid_proof_ids() {
    use std::fmt::Write;
    let mut trace = String::new();
    let last = 4 + 65_537;
    for id in 5..=last {
        writeln!(&mut trace, "{id} 1 0 1 2 0").unwrap();
    }
    let final_step = format!("{} 0 {last} 3 4 0\n", last + 1);
    let valid = format!("{trace}{final_step}");
    lrat::verify_interchange(TINY.0, valid.as_bytes()).unwrap();
    writeln!(&mut trace, "{last} d {last} 0").unwrap();
    trace.push_str(&final_step);
    assert!(lrat::verify_interchange(TINY.0, trace.as_bytes()).is_err());
}

#[test]
fn an_empty_premise_does_not_close_an_explicit_trace() {
    let cnf = "p cnf 1 1\n0\n";
    for proof in ["2 0 1 0\n", "2 1 0 1 0\n3 0 1 0\n"] {
        lrat::verify(cnf, proof).unwrap();
        lrat::verify_interchange(cnf, proof.as_bytes()).unwrap();
    }
    lrat::verify_interchange(cnf, b"a\x04\x00\x02\x00").unwrap();
    lrat::verify_interchange(cnf, b"2 0 1 0\n2 d 1 0\n").unwrap();
    // Rust accepts the original empty premise for deletion-only traces.
    lrat::verify_interchange(cnf, b"1 d 1 0\n").unwrap();
    for proof in [
        "1 d 1 0\n2 0 1 0\n",
        "2 1 0 1 0\n",
        "2 0 0\n",
        "2 0 2 0\n",
        "2 0 1 1 0\n",
        "2 0 1 0\n3 0 2 0\n",
    ] {
        assert!(
            lrat::verify_interchange(cnf, proof.as_bytes()).is_err(),
            "{proof}"
        );
    }
    for proof in [b"a\x04\x00\x00".as_slice(), b"a\x04\x00\x02"] {
        assert!(lrat::verify_interchange(cnf, proof).is_err());
    }
}

#[test]
fn repeated_hint_requires_the_same_id_in_this_chain() {
    // IDs 1 and 2 have identical clauses. Only ID 1 was used.
    let cnf = "p cnf 2 4\n1 0\n1 0\n-1 2 0\n-2 0\n";
    for hints in ["1 1 3 3 1 4", "1 3 1 1 3 4"] {
        let trace = format!("5 0 {hints} 0\n");
        assert!(lrat::verify(cnf, &trace).is_err());
        lrat::verify_interchange(cnf, trace.as_bytes()).unwrap();
    }
    let long = format!("5 0 1 3 {}4 0\n", "1 3 ".repeat(8192));
    lrat::verify_interchange(cnf, long.as_bytes()).unwrap();
    for hints in ["1 2 3 4", "1 1 3 2 4", "1 3 4 1"] {
        let trace = format!("5 0 {hints} 0\n");
        assert!(lrat::verify_interchange(cnf, trace.as_bytes()).is_err());
    }
    // A previous chain's lazy index contains 2. That must not carry over.
    let trace = b"5 2 0 2 2 3 0\n6 0 1 2 3 4 0\n";
    assert!(lrat::verify_interchange(cnf, trace).is_err());
}

#[test]
fn short_reference_fast_path_checks_both_digits_and_separator() {
    for id in [999, 1000, 9999, 10000, 99999, 100000] {
        let proof = format!("{id} 1 0 1 2 0\n{} 0 {id} 3 4 0\n", id + 1);
        lrat::verify(TINY.0, &proof).unwrap();
        lrat::verify_interchange(TINY.0, proof.as_bytes()).unwrap();
        let marker = format!("{id} 3 4");
        for sep in ["\t", "  ", "\x0c"] {
            let text = proof.replace(&marker, &format!("{id}{sep}3 4"));
            lrat::verify_interchange(TINY.0, text.as_bytes()).unwrap();
        }
        for token in [
            format!("0{id}"),
            format!("{id}x"),
            format!("+{id}"),
            format!("{id}0"),
        ] {
            let text = proof.replace(&marker, &format!("{token} 3 4"));
            assert!(lrat::verify_interchange(TINY.0, text.as_bytes()).is_err());
        }
    }
}
