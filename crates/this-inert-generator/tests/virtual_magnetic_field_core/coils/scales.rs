//! Nested inverse grids for the axial B scan. A failed coarse sample never
//! eliminates a neighbourhood. Only a disjoint field interval may do that.
use super::*;
use this_inert_generator::descent::{Below, Limits, Question, Scales, descend};

const LEVELS: usize = 5;
const LAST: usize = 1 << (LEVELS - 1);
const STEP: f64 = 0.5 / LAST as f64; // mm
const K: f64 = 0.5 * MU * 448. * 1e6; // mm -> mT at 1 A
type Triple = [usize; 3];

// The lattice is partitioned in index space, including both endpoints once.
#[derive(Clone, Copy, Debug)]
struct Block {
    first: Triple,
    last: Triple,
}

const ROOT: Block = Block {
    first: [0; 3],
    last: [50 * LAST, 50 * LAST, 20 * LAST],
};

fn parameters([i, j, k]: Triple) -> V3 {
    [
        249.8 + STEP * i as f64,
        249.8 + STEP * j as f64,
        STEP * k as f64 - 5.,
    ]
}

fn filament(r: f64, z: f64) -> f64 {
    let a = r * r + z * z;
    K * r * r / (a * a.sqrt())
}

fn field([r, d, c]: V3, x: f64) -> f64 {
    filament(r, x - c - d / 2.) + filament(r, x - c + d / 2.)
}

impl Block {
    fn size(self) -> usize {
        (0..3).map(|k| self.last[k] + 1 - self.first[k]).product()
    }

    fn children(self) -> [Self; 8] {
        assert!((0..3).all(|i| self.first[i] < self.last[i]));
        let middle: Triple = std::array::from_fn(|i| self.first[i].midpoint(self.last[i]));
        std::array::from_fn(|id| {
            let mut child = self;
            for (k, &m) in middle.iter().enumerate() {
                if id & (1 << k) == 0 {
                    child.last[k] = m;
                } else {
                    child.first[k] = m + 1;
                }
            }
            child
        })
    }

    // For z >= 0 the field decreases in z. Its only stationary radius
    // sqrt(2)*z is a maximum. Summing separate ranges for both filaments
    // sacrifices tightness, but does not assume independent coil parameters.
    fn range(self, x: f64) -> [f64; 2] {
        let [a, d0, c0] = parameters(self.first);
        let [b, d1, c1] = parameters(self.last);
        let mut low = 0.;
        let mut high = 0.;
        for (u, v) in [
            (x - c1 - d1 / 2., x - c0 - d0 / 2.),
            (x - c1 + d0 / 2., x - c0 + d1 / 2.),
        ] {
            let far = u.abs().max(v.abs());
            let near = 0_f64.clamp(u, v).abs();
            let top = (std::f64::consts::SQRT_2 * near).clamp(a, b);
            low += filament(a, far).min(filament(b, far));
            high += filament(top, near);
        }
        // Outward guard in mT for floating arithmetic on the stated domain.
        [low - 1e-10, high + 1e-10]
    }
}

struct Scan<'a> {
    train: &'a [(f64, f64)],
    leaves: Vec<Block>,
    undo: Vec<usize>,
}

impl Scales for Scan<'_> {
    type Part = Block;

    fn question(&mut self, part: &Block) -> Question {
        // Maximise the number of retained octants. A child contradicted
        // by any training measurement cannot be selected.
        let mut q = Question {
            worth: vec![1; 8],
            ..Question::default()
        };
        for (i, b) in part.children().into_iter().enumerate() {
            if self.train.iter().any(|&(x, y)| {
                let [lo, hi] = b.range(x);
                y + inverse::PIXEL_MT < lo || y - inverse::PIXEL_MT > hi
            }) {
                q.needs.push((i as u32, vec![]));
            }
        }
        q
    }

    fn settle(&mut self, part: &Block, taken: &[u32]) -> Vec<Below<Block>> {
        self.undo.push(self.leaves.len());
        let children = part.children();
        let mut below = Vec::new();
        for &rank in taken {
            let b = children[rank as usize];
            if b.size() <= 1024 {
                self.leaves.push(b);
            } else {
                below.push(Below {
                    part: b,
                    left: b.size() as i64,
                    because: vec![rank],
                });
            }
        }
        below
    }

    fn unsettle(&mut self, _: &Block, _: &[u32]) {
        self.leaves.truncate(self.undo.pop().unwrap());
    }
}

fn search(train: &[(f64, f64)], limits: Limits) -> Option<Vec<Triple>> {
    let mut scan = Scan {
        train,
        leaves: vec![],
        undo: vec![],
    };
    let top = Below {
        part: ROOT,
        left: ROOT.size() as i64,
        because: vec![],
    };
    let report = descend(&mut scan, vec![top], limits).ok()?;
    if report
        .scales
        .iter()
        .any(|s| s.cut != 0 || s.let_be != 0 || s.parts != s.proved)
    {
        return None;
    }
    let mut found = vec![];
    let mut visited = 0;
    for b in scan.leaves {
        visited += b.size();
        let [a, d, c] = b.first;
        let [x, y, z] = b.last;
        for i in a..=x {
            for j in d..=y {
                for k in c..=z {
                    let p = parameters([i, j, k]);
                    if train
                        .iter()
                        .all(|&(x, y)| (field(p, x) - y).abs() <= inverse::PIXEL_MT)
                    {
                        found.push([i, j, k]);
                    }
                }
            }
        }
    }
    println!(
        "octree: {} questions, {} levels, {} steps, {visited} evaluated, {} feasible",
        scan.undo.len(),
        report.scales.len(),
        report.steps,
        found.len()
    );
    (!found.is_empty()).then_some(found)
}

fn estimate(points: &[Triple], x: f64) -> [f64; 2] {
    let mut b: Vec<_> = points.iter().map(|&q| field(parameters(q), x)).collect();
    let n = b.len();
    let (a, &mut m, c) = b.select_nth_unstable_by(n / 2, f64::total_cmp);
    let lo = a.iter().copied().fold(m, f64::min);
    let hi = c.iter().copied().fold(m, f64::max);
    let mid = lo.midpoint(hi);
    let median = if n.is_multiple_of(2) {
        m.midpoint(a.iter().copied().fold(lo, f64::max))
    } else {
        m
    };
    [mid, median]
}

#[test]
fn incomplete_or_incompatible_refinement_has_no_prediction() {
    // All parts must have been visited and their optima checked.
    let train = [(0., field(parameters([0, 0, 0]), 0.))];
    for limits in [
        Limits {
            parts: 1,
            ..Limits::default()
        },
        Limits {
            enough: i64::MAX,
            ..Limits::default()
        },
    ] {
        assert_eq!(search(&train, limits), None);
    }
    assert_eq!(search(&[(0., -1.)], Limits::default()), None);
    // Compare each coarse lattice point with its enclosing interval.
    let children = ROOT.children();
    assert_eq!(
        children.iter().map(|b| b.size()).sum::<usize>(),
        ROOT.size()
    );
    for x in [-150., 0., 120.] {
        for b in children {
            let [lo, hi] = b.range(x);
            let steps = |i: usize| (b.first[i]..=b.last[i]).step_by(LAST);
            for r in steps(0) {
                for d in steps(1) {
                    for c in steps(2) {
                        assert!((lo..=hi).contains(&field(parameters([r, d, c]), x)));
                    }
                }
            }
        }
    }
}

#[test]
fn nested_coil_predictions() {
    // Independent enumeration with an anchor prefilter. Rows are ordered
    // by partitions, then held-out blocks. Columns halve the step in mm.
    let counts = [
        [79, 615, 4845, 38447, 306066],
        [23, 180, 1425, 11383, 91154],
        [39, 322, 2523, 20237, 161955],
        [23, 180, 1425, 11393, 91240],
        [233, 1847, 14719, 117504, 939095],
        [105, 806, 6379, 50638, 403977],
        [53, 417, 3267, 26212, 209786],
        [360, 2827, 22362, 177933, 1418908],
    ];
    let mut counts = counts.into_iter();
    let data: Vec<_> = measurements()
        .into_iter()
        .map(|(x, y)| (x * 1e3, y))
        .collect();
    let energy: f64 = data.iter().map(|&(_, y)| y * y).sum();
    for edges in [&[0, 6, 12, 19, 25, 31][..], &[0, 10, 21, 31][..]] {
        let mut sq = [[0.; 2]; LEVELS];
        let mut peak = [[0_f64; 2]; LEVELS];
        for w in edges.windows(2) {
            let held = w[0]..w[1];
            let training: Vec<_> = data
                .iter()
                .enumerate()
                .filter(|(i, _)| !held.contains(i))
                .map(|(_, v)| *v)
                .collect();
            let all = search(&training, Limits::default()).unwrap();
            let expected = counts.next().unwrap();
            for level in 0..LEVELS {
                let stride = LAST >> level;
                let points: Vec<_> = all
                    .iter()
                    .copied()
                    .filter(|t| t.iter().all(|i| i % stride == 0))
                    .collect();
                assert_eq!(points.len(), expected[level]);
                for &(x, y) in &data[held.clone()] {
                    for (m, p) in estimate(&points, x).into_iter().enumerate() {
                        sq[level][m] += (p - y).powi(2);
                        peak[level][m] = peak[level][m].max((p - y).abs());
                    }
                }
            }
        }
        let expected = if edges.len() == 6 {
            [
                [0.0025026881, 0.0025346628],
                [0.0025546064, 0.0025712106],
                [0.0025808110, 0.0025687352],
                [0.0026058478, 0.0025712357],
                [0.0026107165, 0.0025728817],
            ]
        } else {
            [
                [0.0043589691, 0.0032921637],
                [0.0049441578, 0.0032665892],
                [0.0049454136, 0.0033073359],
                [0.0051258448, 0.0033176966],
                [0.0051673246, 0.0033255330],
            ]
        };
        for l in 0..LEVELS {
            let rms = sq[l].map(|s: f64| (s / energy).sqrt());
            for (s, r) in rms.into_iter().zip(expected[l]) {
                assert!((s - r).abs() < 1e-8);
            }
            println!(
                "blocks {} step {} mm mid/median {rms:?} max uT {:?}",
                edges.len() - 1,
                STEP * (LAST >> l) as f64,
                peak[l].map(|v| v * 1e3)
            );
        }
    }
    assert!(counts.next().is_none());
}
