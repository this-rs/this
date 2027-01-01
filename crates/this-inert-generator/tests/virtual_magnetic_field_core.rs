//! Test-only virtual magnetic-field mathematics in normalized units.
//! No clinical data, RF instructions or scanner interface. The optional MMS
//! comparison converts spacecraft data to and from the normalized test units.
//! Material response parameters in these tests are SYNTHETIC, not NIST measurements.
use std::collections::BTreeSet;
use std::f64::consts::TAU;

#[path = "virtual_magnetic_field_core/maxwell.rs"]
mod maxwell;
#[path = "virtual_magnetic_field_core/static_inverse.rs"]
mod static_inverse;

type V3 = [f64; 3];
type M4 = [[f64; 4]; 4];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refusal {
    Invalid,
    NumericalDomain,
    Singular,
    Incomplete,
}
#[derive(Clone, Copy, Debug)]
enum Relaxation {
    None,
    // Abstract time constants and equilibrium along +z, all unitless.
    To { t1: f64, t2: f64, equilibrium: f64 },
}
fn finite3(v: V3) -> bool {
    v.into_iter().all(f64::is_finite)
}
fn norm2(v: V3) -> f64 {
    v.into_iter().map(|x| x * x).sum()
}
fn valid_state(m: V3) -> bool {
    finite3(m) && norm2(m) <= 1.0 + 1e-12
}
fn dot(a: V3, b: V3) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn identity() -> M4 {
    std::array::from_fn(|i| std::array::from_fn(|j| if i == j { 1.0 } else { 0.0 }))
}
fn mul(a: &M4, b: &M4) -> M4 {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..4).map(|k| a[i][k] * b[k][j]).sum()))
}
fn finite4(a: &M4) -> bool {
    a.iter().flatten().all(|v| v.is_finite())
}

// Bounded reference exponential: infinity norm of scaled matrix <= 0.5,
// 24 Taylor terms, followed by at most 20 squarings. Explicitly refuse
// outside this numerical domain instead of changing the interval or clipping.
fn exp4(mut a: M4) -> Result<M4, Refusal> {
    if !finite4(&a) {
        return Err(Refusal::NumericalDomain);
    }
    let mut norm = a
        .iter()
        .map(|r| r.iter().map(|v| v.abs()).sum::<f64>())
        .fold(0.0, f64::max);
    if !norm.is_finite() {
        return Err(Refusal::NumericalDomain);
    }
    let mut scales = 0;
    while norm > 0.5 {
        if scales == 20 {
            return Err(Refusal::NumericalDomain);
        }
        for row in &mut a {
            for v in row {
                *v *= 0.5;
            }
        }
        norm *= 0.5;
        scales += 1;
    }
    let mut term = identity();
    let mut sum = identity();
    for k in 1..=24 {
        term = mul(&term, &a);
        for i in 0..4 {
            for j in 0..4 {
                term[i][j] /= f64::from(k);
                sum[i][j] += term[i][j];
            }
        }
    }
    for _ in 0..scales {
        sum = mul(&sum, &sum);
        if !finite4(&sum) {
            return Err(Refusal::NumericalDomain);
        }
    }
    if !finite4(&sum) {
        return Err(Refusal::NumericalDomain);
    }
    Ok(sum)
}

// Sign convention: m' = omega cross m - diag(r2,r2,r1)*m + (0,0,r1*rho).
// Affine flow on [mx,my,mz,1], constant on the supplied virtual interval.
// The state lies in the unit ball. r2 >= r1/2 is required for this illustrative
// relaxation law to preserve that ball for all allowed equilibrium values.
fn advance(m: V3, omega: V3, relaxation: Relaxation, dt: f64) -> Result<V3, Refusal> {
    if !valid_state(m) || !finite3(omega) || !dt.is_finite() || dt < 0.0 {
        return Err(Refusal::Invalid);
    }
    let (r1, r2, rho) = match relaxation {
        Relaxation::None => (0.0, 0.0, 0.0),
        Relaxation::To {
            t1,
            t2,
            equilibrium,
        } => {
            if !t1.is_finite()
                || !t2.is_finite()
                || t1 <= 0.0
                || t2 <= 0.0
                || t2 / t1 > 2.0
                || !(0.0..=1.0).contains(&equilibrium)
            {
                return Err(Refusal::Invalid);
            }
            (t1.recip(), t2.recip(), equilibrium)
        }
    };
    if !r1.is_finite() || !r2.is_finite() {
        return Err(Refusal::NumericalDomain);
    }
    if dt == 0.0 {
        return Ok(m);
    }
    let [x, y, z] = omega;
    let mut a = [
        [-r2, -z, y, 0.0],
        [z, -r2, -x, 0.0],
        [-y, x, -r1, r1 * rho],
        [0.0; 4],
    ];
    for row in &mut a {
        for v in row {
            *v *= dt;
        }
    }
    let flow = exp4(a)?;
    let v = [m[0], m[1], m[2], 1.0];
    let out = std::array::from_fn(|i| (0..4).map(|j| flow[i][j] * v[j]).sum());
    if !valid_state(out) {
        return Err(Refusal::NumericalDomain);
    }
    Ok(out)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct C {
    re: f64,
    im: f64,
}
impl C {
    fn new(re: f64, im: f64) -> Self {
        Self { re, im }
    }
    fn add(self, b: Self) -> Self {
        Self::new(self.re + b.re, self.im + b.im)
    }
    fn mul(self, b: Self) -> Self {
        Self::new(
            self.re * b.re - self.im * b.im,
            self.re * b.im + self.im * b.re,
        )
    }
    fn scale(self, v: f64) -> Self {
        Self::new(self.re * v, self.im * v)
    }
    fn conj(self) -> Self {
        Self::new(self.re, -self.im)
    }
    fn abs2(self) -> f64 {
        self.re * self.re + self.im * self.im
    }
    fn finite(self) -> bool {
        self.re.is_finite() && self.im.is_finite()
    }
    fn phase(t: f64) -> Self {
        let (s, c) = t.sin_cos();
        Self::new(c, s)
    }
}
fn err(a: C, b: C) -> f64 {
    (a.re - b.re).hypot(a.im - b.im)
}

#[derive(Clone, Copy, Debug)]
struct Grid {
    dims: [usize; 3],
    n: usize,
}
impl Grid {
    fn new(dims: [usize; 3]) -> Result<Self, Refusal> {
        if dims.iter().any(|d| !(1..=16).contains(d)) {
            return Err(Refusal::Invalid);
        }
        let n = dims
            .into_iter()
            .try_fold(1usize, usize::checked_mul)
            .ok_or(Refusal::Invalid)?;
        Ok(Self { dims, n })
    }
    // x fastest, unshifted frequency index; explicit regular unitless grid.
    fn at(self, i: usize) -> [usize; 3] {
        let [nx, ny, _] = self.dims;
        [i % nx, (i / nx) % ny, i / (nx * ny)]
    }
    fn angle(self, k: usize, i: usize) -> f64 {
        let k = self.at(k);
        let r = self.at(i);
        TAU * (0..3)
            .map(|d| (k[d] * r[d]) as f64 / self.dims[d] as f64)
            .sum::<f64>()
    }
    fn validate_mask(self, mask: &[usize]) -> Result<(), Refusal> {
        if mask.is_empty()
            || mask.iter().any(|&i| i >= self.n)
            || mask.iter().copied().collect::<BTreeSet<_>>().len() != mask.len()
        {
            return Err(Refusal::Invalid);
        }
        Ok(())
    }
}
#[derive(Clone, Debug)]
struct Samples {
    mask: Vec<usize>,
    values: Vec<C>,
}
fn transverse(states: &[V3]) -> Result<Vec<C>, Refusal> {
    if states.iter().any(|&m| !valid_state(m)) {
        return Err(Refusal::Invalid);
    }
    Ok(states.iter().map(|m| C::new(m[0], m[1])).collect())
}
fn valid_sensitivity(grid: Grid, c: &[C]) -> bool {
    c.len() == grid.n && c.iter().all(|s| s.finite() && s.abs2() <= 1.0 + 1e-12)
}

// Measurement convention F_k = (1/N) sum_r sensitivity_r * signal_r *
// exp(-i*2pi*sum_d k_d*r_d/n_d). Mask order is retained. The sensitivity is
// an abstract complex multiplier, not a radio-frequency or scanner component.
fn observe(grid: Grid, image: &[C], sensitivity: &[C], mask: &[usize]) -> Result<Samples, Refusal> {
    grid.validate_mask(mask)?;
    if image.len() != grid.n
        || image.iter().any(|s| !s.finite() || s.abs2() > 1.0 + 1e-12)
        || !valid_sensitivity(grid, sensitivity)
    {
        return Err(Refusal::Invalid);
    }
    let values = mask
        .iter()
        .map(|&k| {
            (0..grid.n)
                .fold(C::default(), |sum, i| {
                    sum.add(
                        image[i]
                            .mul(sensitivity[i])
                            .mul(C::phase(-grid.angle(k, i))),
                    )
                })
                .scale(1.0 / grid.n as f64)
        })
        .collect();
    Ok(Samples {
        mask: mask.to_vec(),
        values,
    })
}
fn validate_samples(grid: Grid, s: &Samples) -> Result<(), Refusal> {
    grid.validate_mask(&s.mask)?;
    if s.mask.len() != s.values.len() || s.values.iter().any(|v| !v.finite()) {
        return Err(Refusal::Invalid);
    }
    Ok(())
}
// Adjoint-shaped sum with no 1/N (since forward is normalized). For a partial
// mask this is a DIFFERENT zero-filled field, not evidence of unique recovery.
fn zero_filled(grid: Grid, s: &Samples) -> Result<Vec<C>, Refusal> {
    validate_samples(grid, s)?;
    let values: Vec<_> = (0..grid.n)
        .map(|i| {
            s.mask
                .iter()
                .zip(&s.values)
                .fold(C::default(), |sum, (&k, &v)| {
                    sum.add(v.mul(C::phase(grid.angle(k, i))))
                })
        })
        .collect();
    if values.iter().any(|v| !v.finite()) {
        return Err(Refusal::NumericalDomain);
    }
    Ok(values)
}
// Only for a complete mask per independent virtual receiver. After inverse
// DFT, divide pointwise by sum |c|^2; refuse unsupported points. No inference
// of missing Fourier samples, no physical receive-array interpretation.
fn reconstruct_complete(grid: Grid, receivers: &[(&[C], &Samples)]) -> Result<Vec<C>, Refusal> {
    if receivers.is_empty() || receivers.len() > 8 {
        return Err(Refusal::Invalid);
    }
    let mut num = vec![C::default(); grid.n];
    let mut den = vec![0.0; grid.n];
    for &(sensitivity, samples) in receivers {
        if !valid_sensitivity(grid, sensitivity) {
            return Err(Refusal::Invalid);
        }
        validate_samples(grid, samples)?;
        if samples.mask.len() != grid.n {
            return Err(Refusal::Incomplete);
        }
        let received = zero_filled(grid, samples)?;
        for i in 0..grid.n {
            num[i] = num[i].add(sensitivity[i].conj().mul(received[i]));
            den[i] += sensitivity[i].abs2();
        }
    }
    if den.iter().any(|d| *d <= 1e-12) {
        return Err(Refusal::Singular);
    }
    let image: Vec<_> = num
        .into_iter()
        .zip(den)
        .map(|(z, d)| z.scale(d.recip()))
        .collect();
    if image.iter().any(|z| !z.finite()) {
        return Err(Refusal::NumericalDomain);
    }
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn difference(a: V3, b: V3) -> f64 {
        (0..3).map(|i| (a[i] - b[i]).abs()).fold(0.0, f64::max)
    }
    fn close(a: V3, b: V3, tol: f64) {
        assert!(
            difference(a, b) < tol,
            "{a:?} vs {b:?}: {}",
            difference(a, b)
        );
    }
    // Independent Rodrigues rotation and direct scalar-axis relaxation.
    pub(super) fn rotate(m: V3, w: V3, dt: f64) -> V3 {
        let speed = norm2(w).sqrt();
        let k = w.map(|x| x / speed);
        let (s, c) = (speed * dt).sin_cos();
        let v = cross(k, m);
        let p = dot(k, m);
        std::array::from_fn(|i| m[i] * c + v[i] * s + k[i] * p * (1.0 - c))
    }
    fn axis_z(m: V3, z: f64, t1: f64, t2: f64, rho: f64, dt: f64) -> V3 {
        let (s, c) = (z * dt).sin_cos();
        let e = (-dt / t2).exp();
        [
            (m[0] * c - m[1] * s) * e,
            (m[0] * s + m[1] * c) * e,
            rho + (m[2] - rho) * (-dt / t1).exp(),
        ]
    }
    // Independent explicit integration of component equations: no matrices,
    // no exponential/splitting, enough tiny steps for the normalized fixture.
    fn rk4(mut m: V3, w: V3, t1: f64, t2: f64, rho: f64, dt: f64) -> V3 {
        let rhs = |p: V3| {
            [
                w[1] * p[2] - w[2] * p[1] - p[0] / t2,
                w[2] * p[0] - w[0] * p[2] - p[1] / t2,
                w[0] * p[1] - w[1] * p[0] + (rho - p[2]) / t1,
            ]
        };
        let add = |p: V3, k: V3, h: f64| std::array::from_fn(|i| p[i] + h * k[i]);
        let steps = 4096;
        let h = dt / f64::from(steps);
        for _ in 0..steps {
            let a = rhs(m);
            let b = rhs(add(m, a, h / 2.0));
            let c = rhs(add(m, b, h / 2.0));
            let d = rhs(add(m, c, h));
            m = std::array::from_fn(|i| m[i] + h * (a[i] + 2.0 * b[i] + 2.0 * c[i] + d[i]) / 6.0);
        }
        m
    }
    #[test]
    fn accepted_rotations_can_be_observed_and_advanced_again() {
        // Repeated squaring at high phase can move a boundary state outside
        // the input ball. Refuse that step instead of passing on a bad state.
        for phase in [1.0, 3_000.0, 30_000.0, 300_000.0] {
            match advance([1., 0., 0.], [0., 0., phase], Relaxation::None, 1.) {
                Ok(m) => {
                    transverse(&[m]).unwrap();
                    assert_eq!(advance(m, [0.; 3], Relaxation::None, 0.), Ok(m));
                }
                Err(Refusal::NumericalDomain) if phase > 1.0 => {}
                other => panic!("unexpected result at phase {phase}: {other:?}"),
            }
        }
    }
    #[test]
    fn virtual_rotation_conserves_length_and_matches_rodrigues() {
        let m = [0.35, -0.2, 0.6];
        let w = [0.7, -0.45, 1.3];
        let mut maximum = 0.0f64;
        for dt in [0.0, 0.01, 0.18, 1.0, 3.3, 17.0] {
            let got = advance(m, w, Relaxation::None, dt).unwrap();
            let want = rotate(m, w, dt);
            maximum = maximum.max(difference(got, want));
            close(got, want, 2e-12);
            assert!((norm2(got) - norm2(m)).abs() < 2e-12);
            assert!((dot(w, got) - dot(w, m)).abs() < 2e-12);
        }
        println!("virtual rotation max abs component error={maximum:.6e}");
    }
    #[test]
    fn virtual_relaxation_matches_exact_z_and_converges() {
        let m = [0.4, -0.1, 0.7];
        let (t1, t2, rho) = (1.8, 0.7, 0.84);
        let r = Relaxation::To {
            t1,
            t2,
            equilibrium: rho,
        };
        let mut maximum = 0.0f64;
        for dt in [0.0, 0.01, 0.3, 1.4, 5.0, 22.0] {
            let got = advance(m, [0.0, 0.0, -0.9], r, dt).unwrap();
            let want = axis_z(m, -0.9, t1, t2, rho, dt);
            maximum = maximum.max(difference(got, want));
            close(got, want, 2e-12);
        }
        let stiff = Relaxation::To {
            t1: 0.01,
            t2: 0.005,
            equilibrium: 0.95,
        };
        close(
            advance(m, [0.0, 0.0, 1.0], stiff, 3.0).unwrap(),
            [0.0, 0.0, 0.95],
            2e-12,
        );
        println!("virtual axis-z max abs component error={maximum:.6e}");
    }
    #[test]
    fn virtual_arbitrary_field_affine_flow_matches_rk4_and_composes() {
        let mut maximum = 0.0f64;
        let mut composition = 0.0f64;
        for k in 0..24 {
            let a = f64::from(k + 1);
            let m = [0.33 * (a * 0.9).sin(), 0.45 * (a * 0.34).cos(), 0.3];
            let w = [
                0.8 * (a * 0.35).cos(),
                0.9 * (a * 0.55).sin(),
                -0.7 + 0.07 * a,
            ];
            let (t1, t2, rho, dt) = (0.7 + 0.03 * a, 0.35 + 0.01 * a, 0.8, 0.6 + 0.02 * a);
            let rel = Relaxation::To {
                t1,
                t2,
                equilibrium: rho,
            };
            let got = advance(m, w, rel, dt).unwrap();
            let want = rk4(m, w, t1, t2, rho, dt);
            maximum = maximum.max(difference(got, want));
            close(got, want, 2e-9);
            let half = advance(m, w, rel, dt * 0.43).unwrap();
            let both = advance(half, w, rel, dt * 0.57).unwrap();
            composition = composition.max(difference(got, both));
            close(got, both, 2e-12);
            assert!(norm2(got) <= 1.0 + 1e-12);
        }
        println!(
            "virtual arbitrary field RK4 error={maximum:.6e} composition error={composition:.6e}"
        );
    }
    #[test]
    fn virtual_fourier_convention_impulse_and_constant() {
        let g = Grid::new([4, 3, 2]).unwrap();
        let ones = vec![C::new(1.0, 0.0); g.n];
        let mask: Vec<_> = (0..g.n).collect();
        let mut image = vec![C::default(); g.n];
        image[1 + 4 * 2] = C::new(0.3, -0.2);
        let data = observe(g, &image, &ones, &mask).unwrap();
        for (k, v) in data.values.iter().enumerate() {
            let kx = k % 4;
            let ky = (k / 4) % 3;
            let phase = -TAU * (kx as f64 / 4.0 + 2.0 * ky as f64 / 3.0);
            let expected = C::new(0.3, -0.2)
                .mul(C::new(phase.cos(), phase.sin()))
                .scale(1.0 / 24.0);
            assert!(err(*v, expected) < 1e-14);
        }
        let image = vec![C::new(0.25, 0.3); g.n];
        let data = observe(g, &image, &ones, &mask).unwrap();
        assert!(err(data.values[0], image[0]) < 1e-14);
        assert!(data.values[1..].iter().all(|v| v.abs2() < 1e-27));
    }
    #[test]
    fn virtual_3d_complete_complex_recovery_and_sensitivity_order() {
        let g = Grid::new([4, 3, 2]).unwrap();
        let states: Vec<_> = (0..g.n)
            .map(|i| {
                let x = i as f64;
                [0.4 * (x * 0.2).sin(), 0.35 * (x * 0.17).cos(), 0.2]
            })
            .collect();
        let image = transverse(&states).unwrap();
        let a: Vec<_> = (0..g.n)
            .map(|i| C::phase(i as f64 * 0.19).scale(0.45 + 0.01 * (i % 4) as f64))
            .collect();
        let b: Vec<_> = (0..g.n)
            .map(|i| C::new(0.2, 0.3 + 0.02 * (i % 3) as f64))
            .collect();
        let mask: Vec<_> = (0..g.n).collect();
        let rev: Vec<_> = (0..g.n).rev().collect();
        let x = observe(g, &image, &a, &mask).unwrap();
        let y = observe(g, &image, &b, &rev).unwrap();
        let got = reconstruct_complete(g, &[(&a, &x), (&b, &y)]).unwrap();
        let maximum = got
            .iter()
            .zip(image)
            .map(|(&a, b)| err(a, b))
            .fold(0.0, f64::max);
        assert!(maximum < 2e-12);
        println!("virtual complete 3D two-sensitivity reconstruction error={maximum:.6e}");
    }
    #[test]
    fn virtual_partial_mask_never_certifies_unique_reconstruction() {
        let g = Grid::new([4, 4, 4]).unwrap();
        let ones = vec![C::new(1.0, 0.0); g.n];
        let a = vec![C::new(0.3, 0.0); g.n];
        let b: Vec<_> = (0..g.n)
            .map(|i| {
                let [x, y, z] = g.at(i);
                C::new(0.3 + if (x + y + z) % 2 == 0 { 0.12 } else { -0.12 }, 0.0)
            })
            .collect();
        let mask = vec![0, 1, 4, 16, 5, 21];
        let p = observe(g, &a, &ones, &mask).unwrap();
        let q = observe(g, &b, &ones, &mask).unwrap();
        assert!(
            p.values
                .iter()
                .zip(&q.values)
                .all(|(&x, &y)| err(x, y) < 1e-13)
        );
        assert!(a.iter().zip(&b).all(|(&x, &y)| err(x, y) > 0.11));
        assert!(matches!(
            reconstruct_complete(g, &[(&ones, &p)]),
            Err(Refusal::Incomplete)
        ));
        let pa = zero_filled(g, &p).unwrap();
        let pb = zero_filled(g, &q).unwrap();
        assert!(pa.iter().zip(pb).all(|(&x, y)| err(x, y) < 1e-12));
        let nyquist = 2 + 4 * (2 + 4 * 2);
        let a1 = observe(g, &a, &ones, &[nyquist]).unwrap();
        let b1 = observe(g, &b, &ones, &[nyquist]).unwrap();
        assert!((err(a1.values[0], b1.values[0]) - 0.12).abs() < 1e-12);
        println!(
            "virtual partial-mask ambiguity retained; omitted alternating frequency distinguishes"
        );
    }
    #[test]
    fn invalid_virtual_inputs_are_refused() {
        let m = [0.3, 0.2, 0.1];
        let w = [0.0, 0.0, 1.0];
        assert_eq!(advance(m, w, Relaxation::None, -0.1), Err(Refusal::Invalid));
        assert_eq!(
            advance(m, [f64::NAN, 0.0, 0.0], Relaxation::None, 1.0),
            Err(Refusal::Invalid)
        );
        assert_eq!(
            advance([2.0, 0.0, 0.0], w, Relaxation::None, 1.0),
            Err(Refusal::Invalid)
        );
        for r in [
            Relaxation::To {
                t1: 0.0,
                t2: 1.0,
                equilibrium: 0.4,
            },
            Relaxation::To {
                t1: 1.0,
                t2: 2.1,
                equilibrium: 0.4,
            },
            Relaxation::To {
                t1: 1.0,
                t2: 1.0,
                equilibrium: f64::NAN,
            },
        ] {
            assert_eq!(advance(m, w, r, 1.0), Err(Refusal::Invalid));
        }
        assert_eq!(
            advance(m, [1e20, 0.0, 0.0], Relaxation::None, 1.0),
            Err(Refusal::NumericalDomain)
        );
        assert!(matches!(Grid::new([0, 2, 2]), Err(Refusal::Invalid)));
        assert!(matches!(Grid::new([17, 2, 2]), Err(Refusal::Invalid)));
        let g = Grid::new([2, 2, 2]).unwrap();
        let image = vec![C::new(0.2, 0.0); g.n];
        let ones = vec![C::new(1.0, 0.0); g.n];
        assert!(matches!(
            observe(g, &image, &ones, &[0, 0]),
            Err(Refusal::Invalid)
        ));
        assert!(matches!(
            observe(g, &image, &ones, &[g.n]),
            Err(Refusal::Invalid)
        ));
        let mut wrong = image.clone();
        wrong[0].re = f64::NAN;
        assert!(matches!(
            observe(g, &wrong, &ones, &[0]),
            Err(Refusal::Invalid)
        ));
        let zeros = vec![C::default(); g.n];
        let full_mask: Vec<_> = (0..g.n).collect();
        let empty = observe(g, &image, &zeros, &full_mask).unwrap();
        assert!(matches!(
            reconstruct_complete(g, &[(&zeros, &empty)]),
            Err(Refusal::Singular)
        ));
        let malformed = Samples {
            mask: vec![0],
            values: vec![],
        };
        assert!(matches!(zero_filled(g, &malformed), Err(Refusal::Invalid)));
    }
}
