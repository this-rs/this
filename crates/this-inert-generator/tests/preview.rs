use this_inert_generator::{
    Job, Preview, Refusal, Spec, generate_compact, preview_eight, tick_observe,
};

fn check(spec: &Spec) -> Result<Preview, Refusal> {
    let expected = generate_compact(spec).map(|plan| Preview {
        total: plan.len(),
        candidates: plan.iter().take(8).collect(),
    });
    let actual = preview_eight(spec);
    assert_eq!(actual, expected, "input: {spec:?}");
    if let (Ok(preview), Ok(reference)) = (&actual, &expected) {
        assert_eq!(
            serde_json::to_vec(preview).unwrap(),
            serde_json::to_vec(reference).unwrap()
        );
        for candidate in &preview.candidates {
            assert_eq!(
                candidate.prediction,
                tick_observe(spec, &candidate.actions).unwrap()
            );
        }
    }
    actual
}

fn label(kind: char, index: u16, long: bool) -> String {
    if long {
        let name = format!(r#"{kind}{index}"\{}"#, "é".repeat(30));
        assert_eq!(name.len(), 64);
        name
    } else {
        format!("{kind}{index}")
    }
}

fn four(long: bool) -> Spec {
    Spec {
        revision: 0,
        horizon: 16,
        capacities: (0..4).map(|p| (label('p', p, long), 1)).collect(),
        jobs: (0..4)
            .map(|j| Job {
                id: label('j', j, long),
                port: label('p', j, long),
                arrival: 0,
                duration: 1,
                reward: j + 1,
            })
            .collect(),
    }
}

fn boundary(over: bool) -> Spec {
    let (a, ports, capacity) = if over {
        ([15, 8, 7, 12, 4, 1], ["p", "p", "p", "q", "q", "q"], 3)
    } else {
        ([11, 9, 15, 3, 6, 3], ["p", "p", "q", "q", "q", "r"], 1)
    };
    Spec {
        revision: 3,
        horizon: 16,
        capacities: [("p".into(), capacity), ("q".into(), 3), ("r".into(), 1)].into(),
        jobs: a
            .into_iter()
            .zip(ports)
            .enumerate()
            .map(|(i, (arrival, port))| Job {
                id: i.to_string(),
                port: port.to_owned(),
                arrival,
                duration: 1,
                reward: 1,
            })
            .collect(),
    }
}

fn tiny() -> Vec<Spec> {
    let mut cases = Vec::new();
    for n in 0..=4 {
        for reward in [0, 1] {
            let mut s = four(false);
            s.jobs.truncate(n);
            s.horizon = 1;
            for j in &mut s.jobs {
                j.reward = reward;
            }
            cases.push(s);
        }
    }
    cases
}

fn small_random() -> Vec<Spec> {
    let mut state = 27_122_026u64;
    let mut sample = |n: u8| {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        ((state >> 32) % u64::from(n)) as u8
    };
    (0..384)
        .map(|i| {
            let horizon = 1 + sample(5);
            let mut jobs: Vec<_> = (0..sample(6))
                .map(|j| Job {
                    id: ["é", "a", "b\"", "\\", "β"][usize::from(j)].into(),
                    port: if sample(2) == 0 { "p" } else { "q" }.into(),
                    arrival: sample(horizon + 1),
                    duration: 1 + sample(3),
                    reward: if i % 7 == 0 { 0 } else { u16::from(sample(5)) },
                })
                .collect();
            if i % 2 == 0 {
                jobs.reverse();
            }
            Spec {
                revision: i,
                horizon,
                jobs,
                capacities: [("p".into(), 1 + sample(3)), ("q".into(), 1 + sample(3))].into(),
            }
        })
        .collect()
}

#[test]
fn first_eight_of_83521_with_short_and_maximum_length_ids() {
    for long in [false, true] {
        let preview = check(&four(long)).unwrap();
        assert_eq!(preview.total, 83_521);
        assert_eq!(preview.candidates.len(), 8);
    }
}

#[test]
fn full_traversal_at_200000_visits_and_refusal_at_200001() {
    // Number of visits at each depth, including the root.
    // 1 + 6 + 43 + 86 + 1_204 + 13_244 + 185_416 = 200_000
    let preview = check(&boundary(false)).unwrap();
    assert_eq!(preview.total, 185_416);
    assert_eq!(preview.candidates.len(), 8);
    // 1 + 2 + 18 + 180 + 900 + 11_700 + 187_200 = 200_001
    assert_eq!(check(&boundary(true)), Err(Refusal::BudgetExceeded));
}

#[test]
fn invalid_inputs_return_the_same_refusal() {
    let mut duplicate = four(false);
    duplicate.jobs[0].id = duplicate.jobs[1].id.clone();
    assert_eq!(check(&duplicate), Err(Refusal::InvalidSpec));

    let mut too_long = four(true);
    too_long.jobs[0].id.push('x');
    assert_eq!(check(&too_long), Err(Refusal::InvalidSpec));
}

fn check_batch(cases: Vec<Spec>, expected: (usize, usize, usize, usize, usize)) {
    let mut total = 0;
    let mut shown = 0;
    let mut abstentions = 0;
    let mut zero_scores = 0;
    for spec in &cases {
        let preview = check(spec).unwrap();
        total += preview.total;
        shown += preview.candidates.len();
        for candidate in preview.candidates {
            abstentions += usize::from(candidate.actions.is_empty());
            zero_scores += usize::from(candidate.prediction.score == 0);
        }
    }
    assert_eq!(
        (cases.len(), total, shown, abstentions, zero_scores),
        expected
    );
}

#[test]
fn short_pages_and_ties_include_abstentions_and_zero_scores() {
    check_batch(tiny(), (10, 62, 46, 8, 27));
}

#[test]
fn varied_small_inputs_match_the_full_ranking() {
    check_batch(small_random(), (384, 3477, 1381, 306, 547));
}
