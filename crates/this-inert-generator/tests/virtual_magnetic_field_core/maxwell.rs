//! Yee leapfrog on a periodic unit cube, epsilon = mu = c = 1.
//! Passive Bloch probes do not contribute to the prescribed free sources.
use super::*;

#[path = "coils/replay.rs"]
mod coils;
#[path = "mms/replay.rs"]
mod mms;

#[derive(Clone, Copy, Default)]
struct Cell {
    e: V3, // edge midpoints at time t
    b: V3, // face centers at t - dt/2
}

type Index = [usize; 3];

struct Mesh {
    n: usize,
    h: f64,
    dt: f64,
    plus: Vec<Index>,
    minus: Vec<Index>,
}

impl Mesh {
    fn new(n: usize, dt: f64) -> Result<Self, Refusal> {
        if !(4..=32).contains(&n) || !dt.is_finite() || dt <= 0. {
            return Err(Refusal::Invalid);
        }
        let h = 1. / n as f64;
        // Exclude the repeated root at the CFL limit: the alternating
        // transverse mode on an even mesh can grow linearly there.
        if dt >= h / 3f64.sqrt() {
            return Err(Refusal::NumericalDomain);
        }
        let neighbors = |shift| {
            (0..n.pow(3))
                .map(|i| {
                    [1, n, n * n].map(|stride| {
                        let j = i / stride % n;
                        i - j * stride + (j + shift) % n * stride
                    })
                })
                .collect()
        };
        Ok(Self {
            n,
            h,
            dt,
            plus: neighbors(1),
            minus: neighbors(n - 1),
        })
    }

    fn position(&self, i: usize) -> V3 {
        [1, self.n, self.n * self.n].map(|s| (i / s % self.n) as f64 * self.h)
    }

    fn step(&self, old: &[Cell], current: &[V3]) -> Result<Vec<Cell>, Refusal> {
        self.step_with_carry(old, current, None)
    }

    fn step_with_carry(
        &self,
        old: &[Cell],
        current: &[V3],
        mut carry: Option<&mut [Cell]>,
    ) -> Result<Vec<Cell>, Refusal> {
        // Kahan accumulation for repeated vacuum updates. The original
        // current-driven stencil retains its own subtraction order.
        fn add(x: f64, increment: f64, carry: Option<&mut f64>) -> f64 {
            let Some(c) = carry else {
                return x + increment;
            };
            let y = increment - *c;
            let sum = x + y;
            *c = (sum - x) - y;
            sum
        }
        if carry
            .as_ref()
            .is_some_and(|c| c.len() != old.len() || current.iter().any(|&v| v != [0.; 3]))
            || old.len() != self.plus.len()
            || current.len() != old.len()
            || old.iter().any(|v| !finite3(v.e) || !finite3(v.b))
            || current.iter().any(|&v| !finite3(v))
        {
            return Err(Refusal::Invalid);
        }
        let mut next = old.to_vec();
        let r = self.dt / self.h;
        // Faraday on primal faces, then Ampere-Maxwell on dual faces.
        for (i, p) in self.plus.iter().enumerate() {
            next[i].b = std::array::from_fn(|a| {
                let (u, v) = ((a + 1) % 3, (a + 2) % 3);
                let du = old[p[u]].e[v] - old[i].e[v];
                let dv = old[p[v]].e[u] - old[i].e[u];
                add(
                    old[i].b[a],
                    -r * (du - dv),
                    carry.as_deref_mut().map(|c| &mut c[i].b[a]),
                )
            });
        }
        for (i, m) in self.minus.iter().enumerate() {
            next[i].e = std::array::from_fn(|a| {
                let (u, v) = ((a + 1) % 3, (a + 2) % 3);
                let du = next[i].b[v] - next[m[u]].b[v];
                let dv = next[i].b[u] - next[m[v]].b[u];
                add(
                    old[i].e[a],
                    r * (du - dv),
                    carry.as_deref_mut().map(|c| &mut c[i].e[a]),
                ) - self.dt * current[i][a]
            });
        }
        if next.iter().any(|v| !finite3(v.e) || !finite3(v.b)) {
            return Err(Refusal::NumericalDomain);
        }
        Ok(next)
    }

    // Collocate the four incident faces per component at a mesh vertex.
    fn magnetic_at_vertex(&self, cells: &[Cell], i: usize) -> V3 {
        std::array::from_fn(|a| {
            let (u, v) = ((a + 1) % 3, (a + 2) % 3);
            let j = self.minus[i][u];
            (cells[i].b[a]
                + cells[j].b[a]
                + cells[self.minus[i][v]].b[a]
                + cells[self.minus[j][v]].b[a])
                / 4.
        })
    }
}

// Audit a pair of snapshots, separately from the stepper. Explicit Cartesian
// curls use the oriented edge differences, including across all periodic seams.
fn curl([dx, dy, dz]: [V3; 3]) -> V3 {
    [dy[2] - dz[1], dz[0] - dx[2], dx[1] - dy[0]]
}

fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}

const TOL: f64 = 2e-12;

#[derive(Debug, Default)]
struct Residuals {
    gauss_e: f64,
    gauss_b: f64,
    faraday: f64,
    ampere: f64,
    continuity: f64,
}

fn track(peak: &mut f64, value: f64) {
    // f64::max silently skips NaN.
    assert!(value.is_finite());
    *peak = peak.max(value.abs());
}

impl Residuals {
    fn check_step(
        &mut self,
        mesh: &Mesh,
        before: &[Cell],
        after: &[Cell],
        current: &[V3],
        charge: impl Fn(usize) -> [f64; 2],
    ) {
        let (h, dt) = (mesh.h, mesh.dt);
        for i in 0..mesh.plus.len() {
            let (p, m) = (mesh.plus[i], mesh.minus[i]);
            let [rho, rho_next] = charge(i);
            let div_e = |s: &[Cell]| (0..3).map(|a| s[i].e[a] - s[m[a]].e[a]).sum::<f64>() / h;
            let div_b = |s: &[Cell]| (0..3).map(|a| s[p[a]].b[a] - s[i].b[a]).sum::<f64>() / h;
            track(&mut self.gauss_e, div_e(before) - rho);
            track(&mut self.gauss_e, div_e(after) - rho_next);
            track(&mut self.gauss_b, div_b(before));
            track(&mut self.gauss_b, div_b(after));
            let div_j = (0..3)
                .map(|a| current[i][a] - current[m[a]][a])
                .sum::<f64>()
                / h;
            track(&mut self.continuity, (rho_next - rho) / dt + div_j);
            let rot_e = curl(p.map(|j| sub(before[j].e, before[i].e)));
            let rot_b = curl(m.map(|j| sub(after[i].b, after[j].b)));
            for a in 0..3 {
                let de = (after[i].e[a] - before[i].e[a]) / dt;
                let db = (after[i].b[a] - before[i].b[a]) / dt;
                track(&mut self.faraday, db + rot_e[a] / h);
                track(&mut self.ampere, de + current[i][a] - rot_b[a] / h);
            }
        }
    }

    fn passed(&self) -> bool {
        [
            self.gauss_e,
            self.gauss_b,
            self.faraday,
            self.ampere,
            self.continuity,
        ]
        .into_iter()
        .all(|v| v < TOL)
    }
}

// Oblique wave k = 2*pi*(1,-1,1). Equal absolute wave numbers make both
// transverse polarizations divergence-free even on the staggered mesh.
const K: V3 = [1., -1., 1.];

fn magnetic_axis() -> V3 {
    [5., 4., -1.].map(|x| x / 42f64.sqrt())
}

fn plane_wave(mesh: &Mesh, i: usize, t: f64) -> Cell {
    let electric = [1., -2., -3.].map(|x| x / 14f64.sqrt());
    let magnetic = magnetic_axis();
    let phase = dot(K, mesh.position(i));
    let speed = 3f64.sqrt();
    let half = mesh.h / 2.;
    Cell {
        e: std::array::from_fn(|a| {
            let at_edge = phase + half * K[a];
            electric[a] * (TAU * (at_edge - speed * t)).cos()
        }),
        b: std::array::from_fn(|a| {
            let at_face = phase + half * (1. - K[a]);
            magnetic[a] * (TAU * (at_face - speed * (t - mesh.dt / 2.))).cos()
        }),
    }
}

// Periodic discrete Poynting balance. Pair E on consecutive integer levels
// with B on their shared half-level. The naive same-index sum is not conserved.
fn energy(before: &[Cell], after: &[Cell]) -> f64 {
    let sum: f64 = before
        .iter()
        .zip(after)
        .map(|(a, b)| dot(a.e, b.e) + norm2(b.b))
        .sum();
    sum / (2. * before.len() as f64)
}

struct Observations {
    samples: Vec<Cell>,
    image: Vec<C>,
}

// The plane wave and the homogeneous stencil are invariant on x-y+z = const.
// Each phase class has exactly the same six neighbours up to that equivalence.
// Only this check uses the quotient. Mesh::new keeps its ordinary 3-D limits.
fn phase_mesh(n: usize) -> Mesh {
    assert!(n.is_power_of_two() && (8..=1024).contains(&n));
    let up = |i| (i + 1) % n;
    let down = |i| (i + n - 1) % n;
    Mesh {
        n,
        h: 1. / n as f64,
        dt: 0.5 / n as f64,
        plus: (0..n).map(|i| [up(i), down(i), up(i)]).collect(),
        minus: (0..n).map(|i| [down(i), up(i), down(i)]).collect(),
    }
}

fn propagate(mesh: Mesh) -> ([f64; 3], Observations) {
    let n = mesh.n;
    assert!(n.is_multiple_of(8));
    let mut samples = Vec::new();
    let mut carry = (mesh.plus.len() == n).then(|| vec![Cell::default(); n]);
    let mut cells: Vec<_> = (0..mesh.plus.len())
        .map(|i| plane_wave(&mesh, i, 0.))
        .collect();
    let current = vec![[0.; 3]; cells.len()];
    let mut residuals = Residuals::default();
    let mut initial_energy = None;
    let mut drift = 0.;
    let probes = Grid::new([4; 3]).unwrap();
    let initial = [0.5, 0., 0.];
    let mut spins = vec![initial; probes.n];
    let mut errors = [0.; 3];
    for step in 1..=n {
        let next = mesh
            .step_with_carry(&cells, &current, carry.as_deref_mut())
            .unwrap();
        residuals.check_step(&mesh, &cells, &next, &current, |_| [0.; 2]);
        let u = energy(&cells, &next);
        assert!(u > 0.4);
        track(&mut drift, u - *initial_energy.get_or_insert(u));
        // Midpoint B drives the existing affine flow on a fixed set of
        // physical locations, independent of the electrodynamics resolution.
        for (i, m) in spins.iter_mut().enumerate() {
            let [x, y, z] = probes.at(i);
            let vertex = if mesh.plus.len() == n {
                ((x + 4 - y + z) % 4) * (n / 4)
            } else {
                (x + n * (y + n * z)) * (n / 4)
            };
            let b = mesh.magnetic_at_vertex(&next, vertex);
            if (step - 1) % (n / 8) == 0 {
                // Both fields at the same vertex and integer time. Spatial
                // edge averages for E and two centred half-levels for B.
                let old_b = mesh.magnetic_at_vertex(&cells, vertex);
                samples.push(Cell {
                    e: std::array::from_fn(|a| {
                        0.5 * (cells[vertex].e[a] + cells[mesh.minus[vertex][a]].e[a])
                    }),
                    b: std::array::from_fn(|a| 0.5 * (old_b[a] + b[a])),
                });
            }
            *m = advance(*m, b, Relaxation::None, mesh.dt).unwrap();
        }
        let t = step as f64 * mesh.dt;
        for (i, cell) in next.iter().enumerate() {
            let exact = plane_wave(&mesh, i, t);
            for a in 0..3 {
                track(&mut errors[0], cell.e[a] - exact.e[a]);
                track(&mut errors[1], cell.b[a] - exact.b[a]);
            }
        }
        cells = next;
    }
    assert!(residuals.passed(), "{residuals:?}");
    assert!(drift < TOL, "energy drift {drift}");

    // B has a fixed axis. Its time integral gives the exact rotation angle
    // without marching either Maxwell or the spin equation.
    let image = transverse(&spins).unwrap();
    let mask: Vec<_> = (0..probes.n).collect();
    let sensitivity = vec![C::new(1., 0.); probes.n];
    let data = observe(probes, &image, &sensitivity, &mask).unwrap();
    let recovered = reconstruct_complete(probes, &[(&sensitivity, &data)]).unwrap();
    let omega = TAU * 3f64.sqrt();
    for (i, &z) in recovered.iter().enumerate() {
        let r = probes.at(i).map(|x| x as f64 / 4.);
        let phase = TAU * dot(K, r);
        let angle = (phase.sin() - (phase - 0.5 * omega).sin()) / omega;
        let m = tests::rotate(initial, magnetic_axis(), angle);
        track(&mut errors[2], err(z, C::new(m[0], m[1])));
    }
    println!("n={n} max errors [E, B, image]={errors:?} drift={drift:e} {residuals:?}");
    (
        errors,
        Observations {
            samples,
            image: recovered,
        },
    )
}

// Combine only collocated observables, never snapshots with different
// staggering. No correction is fed back to the Yee or Bloch evolution.
fn richardson(coarse: &Observations, fine: &Observations, power: i32) -> Observations {
    assert_eq!(coarse.samples.len(), fine.samples.len());
    assert_eq!(coarse.image.len(), fine.image.len());
    let divisor = 2_f64.powi(power) - 1.;
    let combine = |a: f64, b: f64| b + (b - a) / divisor;
    let samples = coarse
        .samples
        .iter()
        .zip(&fine.samples)
        .map(|(a, b)| Cell {
            e: std::array::from_fn(|i| combine(a.e[i], b.e[i])),
            b: std::array::from_fn(|i| combine(a.b[i], b.b[i])),
        })
        .collect();
    let image = coarse
        .image
        .iter()
        .zip(&fine.image)
        .map(|(a, b)| C::new(combine(a.re, b.re), combine(a.im, b.im)))
        .collect();
    Observations { samples, image }
}

fn probe_errors(run: &Observations) -> [f64; 3] {
    let probes = Grid::new([4; 3]).unwrap();
    let mut errors = [0.; 3];
    let electric = [1., -2., -3.].map(|v| v / 14f64.sqrt());
    let omega = TAU * 3f64.sqrt();
    assert_eq!(run.samples.len(), 8 * probes.n);
    assert_eq!(run.image.len(), probes.n);
    for i in 0..probes.n {
        let r = probes.at(i).map(|p| p as f64 / 4.);
        let phase = TAU * dot(K, r);
        for j in 0..8 {
            let at = i + j * probes.n;
            let sample = run.samples[at];
            let amplitude = (phase - omega * j as f64 / 16.).cos();
            for d in 0..3 {
                track(&mut errors[0], sample.e[d] - electric[d] * amplitude);
                track(&mut errors[1], sample.b[d] - magnetic_axis()[d] * amplitude);
            }
        }
        let angle = (phase.sin() - (phase - 0.5 * omega).sin()) / omega;
        let m = tests::rotate([0.5, 0., 0.], magnetic_axis(), angle);
        track(&mut errors[2], err(run.image[i], C::new(m[0], m[1])));
    }
    errors
}

fn replay_symmetry(full: &Observations, reduced: &Observations) {
    assert_eq!(full.samples.len(), reduced.samples.len());
    assert_eq!(full.image.len(), reduced.image.len());
    for (a, b) in full.samples.iter().zip(&reduced.samples) {
        assert!(norm2(sub(a.e, b.e)) < 1e-25 && norm2(sub(a.b, b.b)) < 1e-25);
    }
    for (&a, &b) in full.image.iter().zip(&reduced.image) {
        assert!(err(a, b) < 1e-13);
    }
}

#[test]
fn periodic_wave_and_reconstructed_probes_converge_at_second_order() {
    let runs = [8, 16, 32].map(|n| propagate(Mesh::new(n, 0.5 / n as f64).unwrap()));
    let errors = runs.each_ref().map(|r| r.0);
    let mut previous = [f64::INFINITY; 3];
    for two in runs.windows(2) {
        let ordinary = probe_errors(&two[1].1);
        let refined = probe_errors(&richardson(&two[0].1, &two[1].1, 2));
        println!("probe errors {ordinary:?} after Richardson {refined:?}");
        for ((new, old), last) in refined.into_iter().zip(ordinary).zip(previous) {
            assert!(10. * new < old && 8. * new < last);
        }
        previous = refined;
    }
    assert!(previous[0] < 4e-5 && previous[1] < 2.5e-4 && previous[2] < 3e-7);
    for pair in errors.windows(2) {
        for a in 0..3 {
            let ratio = pair[0][a] / pair[1][a];
            assert!((3.3..4.7).contains(&ratio), "component {a}, ratio={ratio}");
        }
    }
    assert!(errors[2][0] < 0.002 && errors[2][1] < 0.002 && errors[2][2] < 0.00005);
    // Richardson tableau. The sampled half-step initial B allows odd as well
    // as even powers, so successively cancel h^2, h^3, h^4, ... .
    let mut last = vec![];
    for (level, n) in [8, 16, 32, 64, 128, 256, 512, 1024].into_iter().enumerate() {
        let (_, fine) = propagate(phase_mesh(n));
        if let Some((_, full)) = runs.get(level) {
            replay_symmetry(full, &fine);
        }
        let mut row = vec![fine];
        for (j, coarse) in last.iter().enumerate() {
            row.push(richardson(coarse, &row[j], 2 + j as i32));
        }
        let best = probe_errors(row.last().unwrap());
        println!(
            "phase n={n}, ordinary {:?}, diagonal {best:?}",
            probe_errors(&row[0])
        );
        // The last two extrapolations approach roundoff. In particular,
        // improvement of the spin image at every step is not guaranteed.
        if n >= 256 {
            let limits = match n {
                256 => [5e-12, 3e-11, 1e-13],
                512 => [1e-13, 2e-13, 1e-13],
                _ => [5e-14, 5e-14, 1e-13],
            };
            for (error, limit) in best.into_iter().zip(limits) {
                assert!(error < limit, "n={n}: {best:?}");
            }
        }
        last = row;
    }
}

// Exact driven solution. E_x=(1/4+t)cos(2*pi*x), B_z=sin(2*pi*x).
// Use the exact cell average of rho and dual-face average of J_y; J_x
// is constant across its dual face. Sources come from the continuum solution.
#[test]
fn prescribed_charge_current_and_work_satisfy_discrete_balances() {
    let mesh = Mesh::new(12, 1. / 32.).unwrap();
    let scale = 2. * (TAU * mesh.h / 2.).sin() / mesh.h;
    let phase = |i| TAU * mesh.position(i)[0];
    let edge = |i| phase(i) + TAU * mesh.h / 2.;
    let charge = |i, t: f64| -scale * (0.25 + t) * phase(i).sin();
    let exact = |i, t: f64| Cell {
        e: [(0.25 + t) * edge(i).cos(), 0., 0.],
        b: [0., 0., edge(i).sin()],
    };
    let count = mesh.plus.len();
    let current: Vec<_> = (0..count)
        .map(|i| [-edge(i).cos(), -scale * phase(i).cos(), 0.])
        .collect();
    let mut cells: Vec<_> = (0..count).map(|i| exact(i, 0.)).collect();
    let mut residuals = Residuals::default();
    let mut previous = None;
    let mut work_error = 0.;
    for step in 0..32 {
        let t = f64::from(step) * mesh.dt;
        let next = mesh.step(&cells, &current).unwrap();
        residuals.check_step(&mesh, &cells, &next, &current, |i| {
            [charge(i, t), charge(i, t + mesh.dt)]
        });
        let u = energy(&cells, &next);
        if let Some(last) = previous {
            let power = cells
                .iter()
                .zip(&current)
                .map(|(v, &j)| dot(v.e, j))
                .sum::<f64>()
                / count as f64;
            assert!(power < -0.1);
            track(&mut work_error, u - last + mesh.dt * power);
        }
        previous = Some(u);
        for (i, cell) in next.iter().enumerate() {
            let want = exact(i, t + mesh.dt);
            assert!(norm2(sub(cell.e, want.e)) < TOL * TOL);
            assert!(norm2(sub(cell.b, want.b)) < TOL * TOL);
        }
        cells = next;
    }
    assert!(residuals.passed(), "{residuals:?}");
    assert!(work_error < TOL);
    println!("driven work error={work_error:e} {residuals:?}");
}

// Check every column of the linear update on 4^3 cells. Scatter oriented
// contributions from a source to its two incident sites instead of reading
// neighbors from the stepper's tables. All arithmetic here is exactly dyadic.
#[test]
fn all_576_basis_inputs_match_independent_periodic_circulations() {
    fn scatter(field: &[V3; 64], shift: usize) -> [V3; 64] {
        let mut out = [[0.; 3]; 64];
        for (i, &v) in field.iter().enumerate() {
            for axis in 0..3 {
                let mut direction = [0.; 3];
                direction[axis] = 0.5; // dt / h
                let mut p = [i % 4, (i / 4) % 4, i / 16];
                p[axis] = (p[axis] + shift) % 4;
                let j = p[0] + 4 * p[1] + 16 * p[2];
                for (a, delta) in cross(direction, v).into_iter().enumerate() {
                    out[i][a] += delta;
                    out[j][a] -= delta;
                }
            }
        }
        out
    }
    let mesh = Mesh::new(4, 0.125).unwrap();
    for column in 0..576 {
        let mut input = [[[0.; 3]; 64]; 3];
        input[column / 192][column / 3 % 64][column % 3] = 1.;
        let [e, b, j] = input;
        let old: [Cell; 64] = std::array::from_fn(|i| Cell { e: e[i], b: b[i] });
        let actual = mesh.step(&old, &j).unwrap();
        let db = scatter(&e, 3); // -1 modulo 4
        let half = std::array::from_fn(|i| std::array::from_fn(|a| b[i][a] + db[i][a]));
        let de = scatter(&half, 1);
        for i in 0..64 {
            let want = std::array::from_fn(|a| e[i][a] + de[i][a] - 0.125 * j[i][a]);
            assert_eq!(actual[i].b, half[i], "B, column {column}, cell {i}");
            assert_eq!(actual[i].e, want, "E, column {column}, cell {i}");
        }
    }
}

// Check that a trivial or sign-broken audit cannot pass on roundoff alone.
#[test]
fn residuals_detect_independent_violations_including_periodic_seams() {
    let mesh = Mesh::new(4, 0.125).unwrap();
    let zero = vec![Cell::default(); 64];
    let j = vec![[0.; 3]; 64];
    let audit = |before: &[Cell], after: &[Cell], source: &[V3]| {
        let mut r = Residuals::default();
        r.check_step(&mesh, before, after, source, |_| [0.; 2]);
        assert!(!r.passed(), "{r:?}");
        r
    };
    for a in 0..3 {
        // Static longitudinal modes: no curl, but a jump in normal flux.
        let mut e = zero.clone();
        let mut b = zero.clone();
        for i in 0..zero.len() {
            if mesh.position(i)[a] == 0. {
                e[i].e[a] = mesh.h;
                b[i].b[a] = mesh.h;
            }
        }
        let re = audit(&e, &e, &j);
        let rb = audit(&b, &b, &j);
        assert_eq!((re.gauss_e, re.faraday), (1., 0.));
        assert_eq!((rb.gauss_b, rb.ampere), (1., 0.));

        // Uniform jumps in time violate one evolution law each.
        for cell in &mut e {
            cell.e[a] = mesh.dt;
        }
        for cell in &mut b {
            cell.b[a] = mesh.dt;
        }
        assert_eq!(audit(&zero, &e, &j).ampere, 1.);
        assert_eq!(audit(&zero, &b, &j).faraday, 1.);

        // Solving both curls cannot repair an inconsistent charge history.
        let mut bad = j.clone();
        bad[0][a] = mesh.h;
        let next = mesh.step(&zero, &bad).unwrap();
        let r = audit(&zero, &next, &bad);
        assert_eq!((r.ampere, r.faraday, r.continuity), (0., 0., 1.));
        assert_eq!(r.gauss_e, mesh.dt);
    }
}

#[test]
fn invalid_mesh_sources_and_overflow_are_refused() {
    for (n, dt) in [(0, 0.1), (33, 0.001), (4, 0.), (4, -0.1), (4, f64::NAN)] {
        assert!(matches!(Mesh::new(n, dt), Err(Refusal::Invalid)));
    }
    for dt in [0.25 / 3f64.sqrt(), 0.15] {
        assert!(matches!(Mesh::new(4, dt), Err(Refusal::NumericalDomain)));
    }
    let mesh = Mesh::new(4, 0.125).unwrap();
    let mut cells = vec![Cell::default(); 64];
    let mut j = vec![[0.; 3]; 64];
    assert!(matches!(mesh.step(&cells[..63], &j), Err(Refusal::Invalid)));
    assert!(matches!(mesh.step(&cells, &j[1..]), Err(Refusal::Invalid)));
    let mut carry = vec![Cell::default(); 64];
    assert!(matches!(
        mesh.step_with_carry(&cells, &j, Some(&mut carry[..63])),
        Err(Refusal::Invalid)
    ));
    j[7][2] = 1.;
    assert!(matches!(
        mesh.step_with_carry(&cells, &j, Some(&mut carry)),
        Err(Refusal::Invalid)
    ));
    j[7][2] = f64::INFINITY;
    assert!(matches!(mesh.step(&cells, &j), Err(Refusal::Invalid)));
    j[7][2] = 0.;
    cells[3].b[0] = f64::NAN;
    assert!(matches!(mesh.step(&cells, &j), Err(Refusal::Invalid)));
    cells[3].b[0] = 0.;
    cells[0].e[1] = f64::MAX;
    cells[1].e[1] = -f64::MAX;
    assert!(matches!(
        mesh.step(&cells, &j),
        Err(Refusal::NumericalDomain)
    ));
}
