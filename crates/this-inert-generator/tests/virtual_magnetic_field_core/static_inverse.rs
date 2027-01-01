//! Static normalized vacuum in a source-free patch. The virtual probes are passive.
use super::*;
use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, PI};
use this_inert_generator::resolve::{Limits, Query, Status, Theory, Verdict};

const TOL: f64 = 1e-12;

// Coefficients of x in Bz, z in Bx, and z in Bz, respectively.
// The last two fields agree with the first everywhere on the observed plane.
const FIELDS: [V3; 4] = [[1., 1., 0.], [-1., -1., 0.], [1., 0., 0.], [1., 1., 1.]];

fn field([a, b, c]: V3, [x, _, z]: V3) -> V3 {
    [FRAC_PI_2 * b * z, 0., PI + FRAC_PI_2 * (a * x + c * z)]
}

// E = 0, rho = 0, J = 0 and no time dependence satisfy electric Gauss and
// Faraday identically. Check magnetic Gauss and Ampere in the entire patch.
// For these affine fields the centered derivatives are spatially constant.
fn residuals(coefficients: V3) -> (f64, V3) {
    let [dx, dy, dz] = std::array::from_fn::<V3, 3, _>(|axis| {
        let mut offset = [0.; 3];
        offset[axis] = 0.5;
        let plus = field(coefficients, offset);
        let minus = field(coefficients, offset.map(|x| -x));
        std::array::from_fn(|i| plus[i] - minus[i])
    });
    (
        dx[0] + dy[1] + dz[2],
        [dy[2] - dz[1], dz[0] - dx[2], dx[1] - dy[0]],
    )
}

fn predict(grid: Grid, coefficients: V3, mask: &[usize]) -> Samples {
    let states = (0..grid.n)
        .map(|i| {
            let [x, y, _] = grid.at(i);
            let b = field(coefficients, [x as f64 - 1.5, y as f64 - 1., 0.]);
            advance([0.5, 0., 0.], b, Relaxation::None, 1.).unwrap()
        })
        .collect::<Vec<_>>();
    let image = transverse(&states).unwrap();
    let ones = vec![C::new(1., 0.); grid.n];
    let samples = observe(grid, &image, &ones, mask).unwrap();
    assert_eq!(samples.mask, mask);
    assert!(matches!(
        reconstruct_complete(grid, &[(&ones, &samples)]),
        Err(Refusal::Incomplete)
    ));
    samples
}

#[test]
fn static_maxwell_constraints_and_spatial_data_are_both_needed() {
    use Verdict::{Follows, Open, RuledOut};
    let grid = Grid::new([4, 3, 1]).unwrap();
    let residual = FIELDS.map(residuals);
    let physical = residual.map(|(div, curl)| div.abs() < TOL && norm2(curl) < TOL * TOL);
    assert_eq!(physical, [true, true, false, false]);
    assert!(residual[2].0.abs() < TOL && (residual[2].1[1] + FRAC_PI_2).abs() < TOL);
    assert!((residual[3].0 - FRAC_PI_2).abs() < TOL && norm2(residual[3].1) < TOL * TOL);

    // Independent exact data. At column j the positive gradient rotates the
    // transverse probe to exp(i*pi/4) i^j / 2. The four roots sum to zero.
    // Only kx=1 carries signal, whereas the negative gradient occupies kx=3.
    let mode = 0.5 * FRAC_1_SQRT_2;
    let data = [C::default(), C::new(mode, mode)];
    for n in 1..=2 {
        let mask = &[0, 1][..n];
        let fits = FIELDS.map(|coefficients| {
            let samples = predict(grid, coefficients, mask);
            assert_eq!(samples.values.len(), n);
            if coefficients[0] < 0. {
                assert!(samples.values.iter().all(|v| v.abs2() < TOL * TOL));
            }
            samples
                .values
                .iter()
                .zip(&data)
                .all(|(&x, &y)| err(x, y) < TOL)
        });
        assert_eq!(fits, [true, n == 1, true, true]);

        // The resolver certifies implications only in this finite catalogue.
        let mut theory = Theory::new();
        let names = ["positive", "negative", "truncated", "divergent"];
        theory.choice("gradient", &names).unwrap();
        let literals = names.map(|name| theory.pick("gradient", name).unwrap());
        for (i, &literal) in literals.iter().enumerate() {
            if !physical[i] || !fits[i] {
                theory.known(!literal).unwrap();
            }
        }
        let answer = theory.resolve(
            &Query {
                why: literals.to_vec(),
                repairs: 1,
                consequences: false,
            },
            Limits::DEFAULT,
        );
        assert_eq!(answer.status(), Status::Consistent);
        let expected = if n == 1 {
            [Open, Open, RuledOut, RuledOut]
        } else {
            [Follows, RuledOut, RuledOut, RuledOut]
        };
        assert_eq!(answer.reasons().len(), expected.len());
        for (i, reason) in answer.reasons().iter().enumerate() {
            assert_eq!(reason.lit, literals[i]);
            assert_eq!(reason.verdict, expected[i]);
            assert_eq!(reason.proof.is_some(), expected[i] != Open);
        }
    }
}
