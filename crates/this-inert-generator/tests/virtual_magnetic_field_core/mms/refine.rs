//! Fit the wave vector on three probes, without receiving the target fields.
//! Each local discrete minimum is checked. No global optimum is assumed.
use super::*;
use this_inert_generator::descent::{Below, Limits, Question, Scales, descend};

pub(super) const DEPTH: usize = 16;
pub(super) const CHECK: [usize; 6] = [0, 1, 2, 4, 8, 16];
const CENTRE: usize = 13;

struct Wave<'a> {
    train: &'a [Site; 3],
    radius: f64,
    transverse: bool,
}

impl Wave<'_> {
    fn loss(&self, k: V3) -> f64 {
        // Sum the three pairwise differences divided by three, equivalent
        // to the scatter about the complex mean after aligning the phases.
        let mut cost = 0.;
        for (i, s) in self.train.iter().enumerate() {
            for p in 0..2 {
                let sign = if p == 0 { 1000. } else { -1000. };
                let predicted = cross(k, s.e[1 - p]).map(|v| sign * v);
                cost += norm2(sub(s.rate[p], predicted));
                if self.transverse {
                    cost += (self.radius * dot(k, s.rate[p])).powi(2);
                }
            }
            for other in &self.train[..i] {
                let (sin, cos) = dot(sub(s.r, other.r), k).sin_cos();
                let [x, y] = other.rate;
                for a in 0..3 {
                    let dr = s.rate[0][a] - (cos * x[a] - sin * y[a]);
                    let di = s.rate[1][a] - (sin * x[a] + cos * y[a]);
                    cost += (dr * dr + di * di) / 3.;
                }
            }
        }
        assert!(cost.is_finite());
        cost
    }
}

// Same native descent for the three coordinates of a wave vector and for
// the three coefficients of a gradient estimator. Each step halves the spacing.
struct Stencil<F> {
    path: Vec<V3>,
    spacing: f64,
    loss: F,
}

impl<F> Stencil<F> {
    fn candidate(&self, level: usize, i: usize) -> V3 {
        let step = self.spacing / (1 << level) as f64;
        std::array::from_fn(|a| self.path[level][a] + step * (((i / [9, 3, 1][a]) % 3) as f64 - 1.))
    }
}

impl<F: Fn(V3) -> f64> Scales for Stencil<F> {
    type Part = usize;
    fn question(&mut self, &level: &usize) -> Question {
        let losses: [f64; 27] = std::array::from_fn(|i| (self.loss)(self.candidate(level, i)));
        assert!(losses.iter().all(|v| v.is_finite()));
        // Ordinal scores preserve the order of finite costs without fitting
        // a quantization scale. An exact tie favours no change.
        let worth = losses
            .iter()
            .enumerate()
            .map(|(i, f)| {
                2 * losses.iter().filter(|&x| x > f).count() as i64 + i64::from(i == CENTRE)
            })
            .collect();
        Question {
            worth,
            apart: (0..27).flat_map(|i| (0..i).map(move |j| [i, j])).collect(),
            one_of: vec![(0..27).collect()],
            ..Question::default()
        }
    }

    fn settle(&mut self, &level: &usize, taken: &[u32]) -> Vec<Below<usize>> {
        assert_eq!(taken.len(), 1);
        let k = self.candidate(level, taken[0] as usize);
        assert!((self.loss)(k) <= (self.loss)(self.path[level]));
        self.path.push(k);
        if level + 1 == DEPTH {
            return vec![];
        }
        vec![Below {
            part: level + 1,
            left: 1 << (DEPTH - level - 1),
            because: taken.to_vec(),
        }]
    }
    fn unsettle(&mut self, &level: &usize, _: &[u32]) {
        self.path.truncate(level + 1);
    }
}

fn fit(train: &[Site; 3], transverse: bool, limits: Limits) -> Option<Vec<V3>> {
    let centre: V3 = std::array::from_fn(|i| train.iter().map(|s| s.r[i]).sum::<f64>() / 3.);
    let radius = (train.iter().map(|s| norm2(sub(s.r, centre))).sum::<f64>() / 3.).sqrt();
    if !radius.is_finite() || radius <= 0. {
        return None;
    }
    let wave = Wave {
        train,
        radius,
        transverse,
    };
    search(wave_number(train)?, 1. / radius, |k| wave.loss(k), limits)
}

pub(super) fn search(
    start: V3,
    spacing: f64,
    loss: impl Fn(V3) -> f64,
    limits: Limits,
) -> Option<Vec<V3>> {
    let mut grid = Stencil {
        path: vec![start],
        spacing,
        loss,
    };
    let root = Below {
        part: 0,
        left: 1 << DEPTH,
        because: vec![],
    };
    let report = descend(&mut grid, vec![root], limits).ok()?;
    (grid.path.len() == DEPTH + 1
        && report.scales.len() == DEPTH
        && report
            .scales
            .iter()
            .all(|s| s.proved == 1 && s.parts == 1 && s.cut == 0 && s.let_be == 0))
    .then_some(grid.path)
}

#[derive(Default)]
pub(super) struct Replay {
    errors: [[f64; CHECK.len()]; 2],
    energy: f64,
    count: usize,
}

impl Replay {
    pub(super) fn add(&mut self, train: &[Site; 3], target: &Site) {
        if self.count == 0 {
            let short = Limits {
                parts: DEPTH - 1,
                ..Limits::default()
            };
            assert!(fit(train, true, short).is_none());
        }
        self.count += 1;
        self.energy += target.rate.map(norm2).iter().sum::<f64>();
        for (variant, errors) in self.errors.iter_mut().enumerate() {
            let path = fit(train, variant == 1, Limits::default()).unwrap();
            for (&level, total) in CHECK.iter().zip(errors) {
                let estimate = transport(train, target.r, path[level]);
                for (observed, predicted) in target.rate.into_iter().zip(estimate) {
                    *total += norm2(sub(observed, predicted));
                }
            }
        }
    }
    pub(super) fn check(&self) {
        assert_eq!(self.count, 984);
        // Independent complex NumPy computation on the same input CSV.
        let reference = [
            [
                0.523238837,
                0.523238981,
                0.523164461,
                0.525629521,
                0.523981950,
                0.523894241,
            ],
            [
                0.523238837,
                0.523239030,
                0.523154581,
                0.524350539,
                0.521573347,
                0.521536925,
            ],
        ];
        for (i, (errors, expected)) in self.errors.into_iter().zip(reference).enumerate() {
            let ratios = errors.map(|s| (s / self.energy).sqrt());
            println!("wave vector levels {CHECK:?} transverse={i} relative errors {ratios:?}");
            for (actual, external) in ratios.into_iter().zip(expected) {
                assert!((actual - external).abs() < 1e-7);
            }
        }
    }
}
