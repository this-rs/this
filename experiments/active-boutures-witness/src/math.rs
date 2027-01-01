//! Finite synthetic, local-only geometry. No physical interpretation or external actions.
use std::collections::BTreeMap;

pub type Point = (i64, i64);
pub type Model = (i64, i64, i64);
pub type Observation = (Point, i64);
pub fn models() -> Vec<Model> {
    (1..=4)
        .flat_map(|a| (1..=4).flat_map(move |b| (-1..=1).map(move |c| (a, b, c))))
        .collect()
}
pub fn probes() -> Vec<Point> {
    (1..=8)
        .flat_map(|i| [(i, 0), (0, i)])
        .chain([
            (1, 1),
            (1, 2),
            (1, 3),
            (2, 1),
            (3, 1),
            (2, 3),
            (3, 2),
            (1, 4),
            (4, 1),
        ])
        .collect()
}
pub fn holdout() -> Vec<Point> {
    (0..48)
        .map(|i| {
            (
                (if i % 2 == 0 { -1 } else { 1 }) * (i % 7 + 11),
                (if i % 4 < 2 { 1 } else { -1 }) * ((i * 17) % 19 + 23),
            )
        })
        .collect()
}
/// Reusable typed planar metric primitive. Input domain is deliberately bounded.
/// All coordinates are integer mm; output is mm². Cross term is an explicit
/// candidate operator, not arbitrary synthesized executable code.
pub fn value((a, b, c): Model, (x, y): Point) -> Option<i64> {
    if !(1..=4).contains(&a)
        || !(1..=4).contains(&b)
        || !(-1..=1).contains(&c)
        || !(-1000..=1000).contains(&x)
        || !(-1000..=1000).contains(&y)
    {
        return None;
    }
    let norm2 = (a * x) * (a * x) + (b * y) * (b * y);
    Some(norm2 + c * x * y)
}
pub fn fit(ms: &[Model], observations: &[Observation]) -> Vec<Model> {
    ms.iter()
        .copied()
        .filter(|&m| observations.iter().all(|&(p, v)| value(m, p) == Some(v)))
        .collect()
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Score(pub usize, pub usize, pub i64, pub usize);
pub fn ranks(ms: &[Model], probes: &[Point]) -> Vec<Score> {
    assert!(!ms.is_empty());
    probes
        .iter()
        .enumerate()
        .map(|(i, &p)| {
            let mut h = BTreeMap::<i64, usize>::new();
            for &m in ms {
                *h.entry(value(m, p).expect("fixture bounds")).or_default() += 1;
            }
            Score(
                *h.values().max().expect("nonempty"),
                h.values().map(|n| n * n).sum(),
                p.0.abs() + p.1.abs(),
                i,
            )
        })
        .collect()
}
/// Independent score oracle, enumerates pairs instead of constructing histogram.
pub fn oracle_rank(ms: &[Model], p: Point, i: usize) -> Score {
    let v: Vec<_> = ms
        .iter()
        .map(|&(a, b, c)| a * a * p.0 * p.0 + b * b * p.1 * p.1 + c * p.0 * p.1)
        .collect();
    let counts: Vec<_> = v
        .iter()
        .map(|a| v.iter().filter(|b| *b == a).count())
        .collect();
    Score(
        *counts.iter().max().unwrap(),
        counts.iter().sum(),
        p.0.abs() + p.1.abs(),
        i,
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn domain_and_independent_partitions() {
        let m = models();
        let p = probes();
        assert_eq!(m.len(), 48);
        assert_eq!(p.len(), 25);
        assert!(value((1, 1, 0), (1001, 0)).is_none());
        assert!(value((0, 1, 0), (0, 0)).is_none());
        for sub in [m.clone(), m[..9].to_vec(), m[9..].to_vec()] {
            let r = ranks(&sub, &p);
            for (i, &q) in p.iter().enumerate() {
                assert_eq!(r[i], oracle_rank(&sub, q, i));
            }
        }
    }
    #[test]
    fn fixed_two_axes_do_not_identify_cross_term() {
        let m = models();
        let s = fit(&m, &[((1, 0), 1), ((0, 1), 1)]);
        assert_eq!(s.len(), 3);
        assert_eq!(fit(&s, &[((1, 1), 2)]), vec![(1, 1, 0)]);
    }
}
