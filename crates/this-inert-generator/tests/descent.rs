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

/// Everything tried: the most an answer is worth.
fn tried(q: &Question, never: &[Vec<u32>]) -> Option<i64> {
    (0u32..1 << q.worth.len())
        .map(ranks)
        .filter(|t| q.allows(t) && !never.iter().any(|n| n.iter().all(|r| t.contains(r))))
        .map(|t| t.iter().map(|r| q.worth[*r as usize]).sum())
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
                assert!(q.allows(&c.taken), "{q:?} {c:?}");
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
        assert!(q.allows(&c.taken) && c.worth <= best && best <= c.most);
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
            .filter(|t| q.allows(t) && self.below(at, t).iter().all(|p| self.filled(p).is_some()))
            .map(|t| t.iter().map(|r| q.worth[*r as usize]).sum())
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
                    assert!(t.asks[&at].allows(taken));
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
struct Blames;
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
    fn settle(&mut self, _: &bool, _: &[u32]) -> Vec<Below<bool>> {
        vec![Below {
            part: true,
            left: 1,
            because: vec![1],
        }]
    }
    fn unsettle(&mut self, _: &bool, _: &[u32]) {}
}

#[test]
fn a_refusal_that_blames_the_wrong_choice_does_not_go_round_for_ever() {
    let top = Below {
        part: false,
        left: 1,
        because: vec![],
    };
    assert_eq!(
        descend(&mut Blames, vec![top], Limits::default()),
        Err(Refusal::Invalid)
    );
}
