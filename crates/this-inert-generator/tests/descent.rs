//! The descent against what can be told without it: every small question is also answered by
//! trying everything, and every thing of a few parts by trying every choice in every part.
use std::collections::BTreeMap;
use this_inert_generator::cdcl_open::Budget;
use this_inert_generator::descent::{Below, Limits, Question, Refusal, Scales, descend};

const AMPLE: Budget = Budget {
    conflicts: 100_000,
    decisions: 1_000_000,
    propagations: 100_000_000,
    steps: 100_000_000,
};

struct Dice(u64);
impl Dice {
    fn bits(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn under(&mut self, n: u64) -> u64 {
        self.bits() % n
    }
}

fn any(d: &mut Dice, n: u64) -> Question {
    let pick = |d: &mut Dice| d.under(n) as u32;
    let some = |d: &mut Dice| (0..1 + d.under(3)).map(|_| d.under(n) as u32).collect();
    Question {
        worth: (0..n).map(|_| d.under(20) as i64).collect(),
        apart: (0..d.under(2 * n))
            .map(|_| [pick(d), pick(d)])
            .filter(|[a, b]| a != b)
            .collect(),
        needs: (0..d.under(4)).map(|_| (pick(d), some(d))).collect(),
        one_of: (0..d.under(4)).map(|_| some(d)).collect(),
    }
}

fn ranks(mask: u32) -> Vec<u32> {
    (0..32).filter(|k| mask >> k & 1 == 1).collect()
}

// Independent of Question::allows, its encoding, the greedy pass and the solver.
// An invalid witness (including a repeated rank) has no score.
fn score(q: &Question, never: &[Vec<u32>], t: &[u32]) -> Option<i64> {
    let has = |r: &u32| t.contains(r);
    if t.windows(2).any(|p| p[0] >= p[1])
        || q.apart.iter().any(|pair| pair.iter().all(has))
        || q.needs.iter().any(|(r, of)| has(r) && !of.iter().any(has))
        || q.one_of.iter().any(|of| !of.iter().any(has))
        || never.iter().any(|set| set.iter().all(has))
    {
        return None;
    }
    t.iter().map(|&r| q.worth.get(r as usize).copied()).sum()
}

/// Everything tried: the most an answer is worth.
fn tried(q: &Question, never: &[Vec<u32>]) -> Option<i64> {
    (0u32..1 << q.worth.len())
        .filter_map(|mask| score(q, never, &ranks(mask)))
        .max()
}

#[test]
fn an_answer_is_the_best_there_is() {
    let mut d = Dice(7);
    let (mut none, mut some) = (0, 0);
    for k in 0..600 {
        let n = 1 + d.under(11);
        let q = any(&mut d, n);
        let never: Vec<Vec<u32>> = (0..d.under(3))
            .map(|_| (0..1 + d.under(2)).map(|_| d.under(n) as u32).collect())
            .collect();
        match (tried(&q, &never), q.choose_but(&never, k, AMPLE)) {
            (Some(best), Ok(c)) => {
                some += 1;
                assert_eq!(score(&q, &never, &c.taken), Some(c.worth));
                assert_eq!((c.worth, c.most, c.proved), (best, best, true), "{q:?}");
            }
            (None, Err(Refusal::Impossible)) => none += 1,
            x => panic!("{q:?} {never:?}: {x:?}"),
        }
    }
    assert!(none > 40 && some > 300, "{none} {some}");
}

#[test]
fn out_of_work_it_says_what_it_has_and_what_nothing_can_pass() {
    let mut d = Dice(11);
    let nothing = Budget {
        conflicts: 0,
        decisions: 0,
        propagations: 0,
        steps: 0,
    };
    let mut open = 0;
    for k in 0..200 {
        let n = 4 + d.under(8);
        let mut q = any(&mut d, n);
        q.one_of.clear();
        let c = q.choose(k, nothing).unwrap();
        let best = tried(&q, &[]).unwrap();
        assert_eq!(score(&q, &[], &c.taken), Some(c.worth));
        assert_eq!(c.steps, 0);
        assert!(c.worth <= best && best <= c.most);
        assert!(!c.proved || c.worth == best);
        open += usize::from(!c.proved);
    }
    assert!(open > 20, "{open}");
}

#[test]
fn what_makes_no_sense_is_refused() {
    let q = |worth: Vec<i64>, apart| Question {
        worth,
        apart,
        ..Question::default()
    };
    for bad in [
        q(vec![-1], vec![]),
        q(vec![1, 1], vec![[0, 2]]),
        q(vec![1, 1], vec![[1, 1]]),
        q(vec![i64::MAX, 1], vec![]),
    ] {
        assert_eq!(bad.choose(0, AMPLE), Err(Refusal::Invalid));
    }
    let asked_of_none = Question {
        worth: vec![1],
        one_of: vec![vec![]],
        ..Question::default()
    };
    assert_eq!(asked_of_none.choose(0, AMPLE), Err(Refusal::Impossible));
    let empty = Question::default().choose(0, AMPLE).unwrap();
    assert!(empty.taken.is_empty() && empty.proved);
}

/// A tree of questions: what is taken in one opens the ones below it.
#[derive(Clone, Default)]
struct Tree {
    asks: BTreeMap<Vec<u32>, Question>,
    /// What is settled, and in which order: `unsettle` has to go back the same way.
    settled: Vec<(Vec<u32>, Vec<u32>)>,
    calls: usize,
}
impl Tree {
    /// (Two choices below each other, each opening a part of its own.)
    fn drawn(d: &mut Dice, deep: usize) -> Self {
        let mut t = Self::default();
        t.grow(d, vec![], deep);
        t
    }
    fn grow(&mut self, d: &mut Dice, at: Vec<u32>, deep: usize) {
        let n = 1 + d.under(4);
        for r in 0..n as u32 {
            if deep > 0 && d.under(3) > 0 {
                self.grow(d, [&at[..], &[r]].concat(), deep - 1);
            }
        }
        self.asks.insert(at, any(d, n));
    }
    fn below(&self, at: &[u32], taken: &[u32]) -> Vec<Vec<u32>> {
        taken
            .iter()
            .map(|r| [at, &[*r]].concat())
            .filter(|p| self.asks.contains_key(p))
            .collect()
    }
    /// Whether this part and all below it have an answer: everything tried.
    fn filled(&self, at: &[u32]) -> Option<i64> {
        let q = &self.asks[at];
        (0u32..1 << q.worth.len())
            .map(ranks)
            .filter_map(|t| {
                let w = score(q, &[], &t)?;
                self.below(at, &t)
                    .iter()
                    .all(|p| self.filled(p).is_some())
                    .then_some(w)
            })
            .max()
    }
}
impl Scales for Tree {
    type Part = Vec<u32>;
    fn question(&mut self, at: &Vec<u32>) -> Question {
        self.calls += 1;
        self.asks[at].clone()
    }
    fn settle(&mut self, at: &Vec<u32>, taken: &[u32]) -> Vec<Below<Vec<u32>>> {
        self.settled.push((at.clone(), taken.to_vec()));
        self.below(at, taken)
            .into_iter()
            .map(|part| Below {
                because: vec![part[part.len() - 1]],
                part,
                left: 1,
            })
            .collect()
    }
    fn unsettle(&mut self, at: &Vec<u32>, taken: &[u32]) {
        assert_eq!(self.settled.pop(), Some((at.clone(), taken.to_vec())));
    }
}

fn top() -> Vec<Below<Vec<u32>>> {
    vec![Below {
        part: vec![],
        left: 1,
        because: vec![],
    }]
}

#[test]
fn a_refusal_comes_back_up_until_a_choice_avoids_it() {
    let mut d = Dice(23);
    let (mut found, mut nowhere, mut returned) = (0, 0, 0);
    for seed in 0..500 {
        let mut t = Tree::drawn(&mut d, 3);
        let limits = Limits {
            seed,
            each: AMPLE,
            ..Limits::default()
        };
        match (t.filled(&[]), descend(&mut t, top(), limits)) {
            (Some(best), Ok(r)) => {
                found += 1;
                returned += r.returned;
                // The top is the best of those that everything below allows.
                assert_eq!(r.scales[0].worth, best);
                // Every part that is there is answered, and none that is not.
                let mut there: Vec<_> = t.settled.iter().map(|s| s.0.clone()).collect();
                let mut open = vec![vec![]];
                let mut wanted = vec![];
                while let Some(at) = open.pop() {
                    let taken = &t.settled.iter().find(|s| s.0 == at).unwrap().1;
                    assert!(score(&t.asks[&at], &[], taken).is_some());
                    open.extend(t.below(&at, taken));
                    wanted.push(at);
                }
                there.sort();
                wanted.sort();
                assert_eq!(there, wanted);
                assert_eq!(r.scales.iter().map(|s| s.parts).sum::<usize>(), there.len());
            }
            (None, Err(Refusal::Impossible | Refusal::Exhausted)) => nowhere += 1,
            x => panic!("{x:?}"),
        }
    }
    assert!(
        found > 150 && nowhere > 60 && returned > 50,
        "{found} {nowhere} {returned}"
    );
}

/// A length cut in three, whose middle is taken and whose ends are cut again.
struct Dust;
impl Scales for Dust {
    type Part = (i64, i64);
    fn question(&mut self, (_, long): &(i64, i64)) -> Question {
        // (The middle, or one of the ends: they touch.)
        Question {
            worth: vec![long / 3, long / 3 + 1, long / 3],
            apart: vec![[0, 1], [1, 2]],
            needs: vec![(0, vec![1]), (2, vec![1])],
            one_of: vec![],
        }
    }
    fn settle(&mut self, (at, long): &(i64, i64), taken: &[u32]) -> Vec<Below<(i64, i64)>> {
        assert_eq!(taken, [1]);
        [*at, at + 2 * long / 3]
            .map(|at| Below {
                part: (at, long / 3),
                left: long / 3,
                because: vec![1],
            })
            .into()
    }
    fn unsettle(&mut self, _: &(i64, i64), _: &[u32]) {
        unreachable!("nothing here is ever refused");
    }
}

#[test]
fn it_goes_down_where_something_is_left_and_says_what_it_left() {
    let whole = 3i64.pow(9);
    let tops = || {
        vec![Below {
            part: (0, whole),
            left: whole,
            because: vec![],
        }]
    };
    let limits = Limits {
        enough: 27,
        ..Limits::default()
    };
    let r = descend(&mut Dust, tops(), limits).unwrap();
    // From 3^9 down to 3^3, twice as many each time; then 3^2, let be.
    let parts: Vec<_> = r.scales.iter().map(|s| s.parts).collect();
    assert_eq!(parts, [1, 2, 4, 8, 16, 32, 64, 0]);
    assert_eq!(
        (r.scales[7].let_be, r.scales[7].let_be_left),
        (128, 128 * 9)
    );
    assert!(
        r.scales[..7]
            .iter()
            .all(|s| s.proved == s.parts && s.cut == 0)
    );

    let short = descend(
        &mut Dust,
        tops(),
        Limits {
            parts: 10,
            ..limits
        },
    )
    .unwrap();
    let parts: Vec<_> = short.scales.iter().map(|s| (s.parts, s.cut)).collect();
    assert_eq!(parts, [(1, 0), (2, 0), (4, 0), (3, 5), (0, 6)]);
    assert_eq!(short.scales[3].cut_left, 5 * whole / 27);
}

#[test]
fn the_same_seed_goes_down_the_same_way() {
    let mut d = Dice(5);
    for seed in 0..40 {
        let t = Tree::drawn(&mut d, 3);
        let limits = Limits {
            seed,
            ..Limits::default()
        };
        let (mut a, mut b) = (t.clone(), t);
        assert_eq!(
            descend(&mut a, top(), limits),
            descend(&mut b, top(), limits)
        );
        assert_eq!((a.settled, a.calls), (b.settled, b.calls));
    }
}

/// A part that nothing fills, which blames a choice that was not made.
struct Blames(Vec<Vec<u32>>);
impl Scales for Blames {
    type Part = bool;
    fn question(&mut self, below: &bool) -> Question {
        Question {
            worth: vec![2, 1],
            apart: vec![[0, 1]],
            one_of: if *below { vec![vec![]] } else { vec![] },
            ..Question::default()
        }
    }
    fn settle(&mut self, _: &bool, taken: &[u32]) -> Vec<Below<bool>> {
        self.0.push(taken.to_vec());
        vec![Below {
            part: true,
            left: 1,
            because: vec![1],
        }]
    }
    fn unsettle(&mut self, _: &bool, taken: &[u32]) {
        assert_eq!(self.0.pop().as_deref(), Some(taken));
    }
}

#[test]
fn a_refusal_that_blames_the_wrong_choice_does_not_go_round_for_ever() {
    let top = Below {
        part: false,
        left: 1,
        because: vec![],
    };
    let mut host = Blames(vec![]);
    assert_eq!(
        descend(&mut host, vec![top], Limits::default()),
        Err(Refusal::Invalid)
    );
    assert!(host.0.is_empty());
}

/// Five pigeons and four holes: nothing fills it, and saying so takes real work.
fn pigeons(birds: u32, holes: u32) -> Question {
    let rank = |b: u32, h: u32| b * holes + h;
    Question {
        worth: vec![0; (birds * holes) as usize],
        one_of: (0..birds)
            .map(|b| (0..holes).map(|h| rank(b, h)).collect())
            .collect(),
        apart: (0..holes)
            .flat_map(|h| {
                (0..birds).flat_map(move |a| (a + 1..birds).map(move |b| [rank(a, h), rank(b, h)]))
            })
            .collect(),
        needs: Vec::new(),
    }
}

/// Twelve doors, one at a time; all but the last open on a part that nothing fills. Answering the
/// top costs nothing — every door is worth the same, so the first one taken is already the best —
/// and all the work is spent behind the doors, refusing.
const DOORS: u32 = 12;
#[derive(Default)]
struct Doors {
    asked: usize,
}
impl Scales for Doors {
    type Part = Option<u32>;
    fn question(&mut self, part: &Option<u32>) -> Question {
        self.asked += 1;
        match part {
            None => Question {
                worth: vec![1; DOORS as usize],
                apart: (0..DOORS)
                    .flat_map(|a| (a + 1..DOORS).map(move |b| [a, b]))
                    .collect(),
                ..Question::default()
            },
            Some(_) => pigeons(5, 4),
        }
    }
    fn settle(&mut self, part: &Option<u32>, taken: &[u32]) -> Vec<Below<Option<u32>>> {
        match (part, taken) {
            // The last door opens on nothing: the descent ends there.
            (None, [r]) if *r + 1 < DOORS => vec![Below {
                part: Some(*r),
                left: 1,
                because: vec![*r],
            }],
            _ => Vec::new(),
        }
    }
    fn unsettle(&mut self, _: &Option<u32>, _: &[u32]) {}
}

fn doors() -> Vec<Below<Option<u32>>> {
    vec![Below {
        part: None,
        left: 1,
        because: vec![],
    }]
}

/// What a part that nothing fills costs is spent all the same: a descent that does not count it
/// says it did no work, and goes on long after what it was allowed.
#[test]
fn what_a_refusal_costs_is_counted() {
    let mut all = Doors::default();
    let whole = descend(
        &mut all,
        doors(),
        Limits {
            each: AMPLE,
            ..Limits::default()
        },
    )
    .unwrap();
    // Eleven doors refused, then the twelfth: every one of them was searched.
    assert_eq!(all.asked, 2 * DOORS as usize - 1);
    assert!(whole.returned == DOORS as usize - 1, "{whole:?}");
    assert!(whole.steps > 0, "refusing eleven parts is reported free");

    // Exactly enough to pay for all eleven refusals. The twelfth door
    // must wait, even though its question would need no search.
    let mut exact = Doors::default();
    let stopped = descend(
        &mut exact,
        doors(),
        Limits {
            each: AMPLE,
            steps: whole.steps,
            ..Limits::default()
        },
    )
    .unwrap();
    assert_eq!(stopped.steps, whole.steps);
    assert_eq!(stopped.returned, whole.returned);
    assert_eq!((stopped.scales[0].cut, exact.asked), (1, all.asked - 1));

    // With one step for all, the first door behind which there is nothing has that step and no
    // more: the work runs out before a refutation, and the descent says so.
    let mut little = Doors::default();
    let stopped = descend(
        &mut little,
        doors(),
        Limits {
            each: AMPLE,
            steps: 1,
            ..Limits::default()
        },
    );
    assert_eq!(stopped, Err(Refusal::Unknown));
    assert!(
        little.asked < all.asked,
        "{} parts asked for one step allowed",
        little.asked
    );
}

/// One part, and one step left of the whole: the question is not given its own allowance in full.
#[derive(Default)]
struct One {
    settled: Vec<Vec<u32>>,
}
impl Scales for One {
    type Part = ();
    fn question(&mut self, _: &()) -> Question {
        one()
    }
    fn settle(&mut self, _: &(), taken: &[u32]) -> Vec<Below<()>> {
        self.settled.push(taken.to_vec());
        Vec::new()
    }
    fn unsettle(&mut self, _: &(), taken: &[u32]) {
        assert_eq!(self.settled.pop().as_deref(), Some(taken));
    }
}
/// The heaviest first is worth 5, the four others together 8.
fn one() -> Question {
    Question {
        worth: vec![5, 2, 2, 2, 2],
        apart: vec![[0, 1], [0, 2], [0, 3], [0, 4]],
        ..Question::default()
    }
}

#[test]
fn the_last_question_has_only_what_is_left() {
    // (The first part of a descent with seed 0 is asked with seed 1.)
    let short = Budget { steps: 1, ..AMPLE };
    let (small, full) = (
        one().choose(1, short).unwrap(),
        one().choose(1, AMPLE).unwrap(),
    );
    assert!(
        full.proved && full.worth == 8 && full.steps > small.steps,
        "{small:?} {full:?}"
    );
    for steps in 0..=full.steps {
        let c = one().choose(1, Budget { steps, ..AMPLE }).unwrap();
        assert!(c.steps <= steps);
        assert_eq!(c.proved, steps == full.steps);
        assert!(c.worth <= 8 && c.most >= 8);
    }
    let mut thing = One::default();
    let out = descend(
        &mut thing,
        vec![Below {
            part: (),
            left: 1,
            because: Vec::new(),
        }],
        Limits {
            each: AMPLE,
            steps: 1,
            parts: 1,
            ..Limits::default()
        },
    )
    .unwrap();
    assert!(out.steps <= 1);
    assert_eq!((out.steps, out.scales[0].worth), (small.steps, small.worth));
    assert_eq!(thing.settled, vec![small.taken]);
}

/// A door, then a part too large for the work allowed: the descent gives up on it.
#[derive(Default)]
struct TooMuch {
    settled: Vec<Option<u32>>,
}
impl Scales for TooMuch {
    type Part = Option<u32>;
    fn question(&mut self, part: &Option<u32>) -> Question {
        match part {
            None => Question {
                worth: vec![1],
                ..Question::default()
            },
            Some(_) => pigeons(8, 7),
        }
    }
    fn settle(&mut self, part: &Option<u32>, _: &[u32]) -> Vec<Below<Option<u32>>> {
        self.settled.push(*part);
        match part {
            None => vec![Below {
                part: Some(0),
                left: 1,
                because: vec![0],
            }],
            Some(_) => Vec::new(),
        }
    }
    fn unsettle(&mut self, part: &Option<u32>, _: &[u32]) {
        assert_eq!(self.settled.pop(), Some(*part), "taken back out of order");
    }
}

/// A descent that gives up takes back what it settled: a host left half-built cannot know how
/// much of it is there.
#[test]
fn a_descent_that_gives_up_takes_back_what_it_settled() {
    let mut thing = TooMuch::default();
    let little = Budget {
        conflicts: 2,
        decisions: 8,
        propagations: 64,
        steps: 64,
    };
    let gave_up = descend(
        &mut thing,
        doors(),
        Limits {
            each: little,
            ..Limits::default()
        },
    );
    assert_eq!(gave_up, Err(Refusal::Unknown));
    assert!(thing.settled.is_empty(), "{:?} left settled", thing.settled);
}

/// The same when every top is refused, and when the one below blames a choice that was not made.
#[test]
fn a_descent_that_fails_takes_back_what_it_settled() {
    let mut d = Dice(23);
    let mut failed = 0;
    for seed in 0..500 {
        let mut t = Tree::drawn(&mut d, 3);
        let limits = Limits {
            seed,
            each: AMPLE,
            ..Limits::default()
        };
        if descend(&mut t, top(), limits).is_err() {
            failed += 1;
            assert!(
                t.settled.is_empty(),
                "{} parts left settled after a refusal",
                t.settled.len()
            );
        }
    }
    assert!(failed > 60, "{failed}");
}

#[test]
fn short_searches_only_claim_what_enumeration_supports() {
    let mut d = Dice(203);
    let mut counts = [0; 4];
    for seed in 0..256 {
        let n = 1 + d.under(8);
        let q = any(&mut d, n);
        let never = vec![vec![d.under(n) as u32, d.under(n) as u32]];
        let optimum = tried(&q, &never);
        for steps in [0, 1, 2, 3, 5, 8, 13, 21, 34, 55, 89, u64::MAX] {
            match q.choose_but(&never, seed, Budget { steps, ..AMPLE }) {
                Ok(c) => {
                    let best = optimum.unwrap();
                    assert!(c.steps <= steps, "seed {seed}, limit {steps}: {c:?}");
                    assert_eq!(score(&q, &never, &c.taken), Some(c.worth));
                    assert!(c.worth <= best && best <= c.most);
                    if c.proved {
                        assert_eq!((c.worth, c.most), (best, best));
                    }
                    counts[usize::from(c.proved)] += 1;
                }
                Err(Refusal::Impossible) => {
                    assert_eq!(optimum, None);
                    counts[2] += 1;
                }
                Err(Refusal::Unknown) => counts[3] += 1,
                x => panic!("seed {seed}, limit {steps}: {x:?}"),
            }
        }
    }
    assert!(counts.into_iter().all(|n| n > 0), "{counts:?}");
}

// One step to find the conflict, two to reproduce it with its justification.
fn forced_empty() -> Question {
    Question {
        worth: vec![1],
        needs: vec![(0, vec![])],
        ..Question::default()
    }
}

#[test]
fn no_proof_from_an_unpaid_justification() {
    let q = forced_empty();
    assert_eq!(tried(&q, &[]), Some(0));
    for steps in 0..=3 {
        let c = q.choose(1, Budget { steps, ..AMPLE }).unwrap();
        assert_eq!(
            (c.worth, c.proved, c.most),
            (0, steps == 3, i64::from(steps < 3))
        );
        assert!(c.steps <= steps);
    }
}

#[test]
fn a_partial_refutation_undoes_the_parent_and_its_other_child() {
    // Two forced, incompatible ranks. Each of the two passes costs two steps.
    let conflict = Question {
        worth: vec![1, 1],
        apart: vec![[0, 1]],
        one_of: vec![vec![0], vec![1]],
        ..Question::default()
    };
    assert_eq!(tried(&conflict, &[]), None);
    for steps in 0..=4 {
        let verdict = if steps == 4 {
            Refusal::Impossible
        } else {
            Refusal::Unknown
        };
        assert_eq!(conflict.choose(1, Budget { steps, ..AMPLE }), Err(verdict));
    }
    let mut tree = Tree::default();
    tree.asks.insert(
        vec![],
        Question {
            worth: vec![1, 1],
            ..Question::default()
        },
    );
    tree.asks.insert(vec![0], Question::default());
    tree.asks.insert(vec![1], conflict);
    let limits = Limits {
        steps: 3,
        ..Limits::default()
    };
    assert_eq!(descend(&mut tree, top(), limits), Err(Refusal::Unknown));
    assert_eq!(tree.calls, 3);
    assert!(tree.settled.is_empty());
    // At exactly four the refusal is paid for. The parent awaits a fresh choice.
    let r = descend(&mut tree, top(), Limits { steps: 4, ..limits }).unwrap();
    assert_eq!((r.steps, r.returned, r.scales[0].cut), (4, 1, 1));
    assert!(tree.settled.is_empty());
}

#[test]
fn three_roots_share_the_balance_including_the_proof_pass() {
    for each in [1, 2, 3, u64::MAX] {
        for steps in 0..=10 {
            let mut t = Tree::default();
            t.asks.insert(vec![], forced_empty());
            let limits = Limits {
                steps,
                each: Budget {
                    steps: each,
                    ..AMPLE
                },
                ..Limits::default()
            };
            let r = descend(&mut t, vec![top().pop().unwrap(); 3], limits).unwrap();
            let cost = each.min(3);
            let asked = steps.div_ceil(cost).min(3) as usize;
            let proved = if each < 3 {
                0
            } else {
                (steps / 3).min(3) as usize
            };
            assert_eq!(r.steps, steps.min(3 * cost));
            assert_eq!((t.calls, t.settled.len()), (asked, asked));
            let s = r.scales[0];
            assert_eq!((s.parts, s.proved, s.cut), (asked, proved, 3 - asked));
        }
    }
}
