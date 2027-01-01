//! Local derivative comparison on observed MMS fields. A passing test reproduces
//! measured discrepancies; it does not certify the physical model.
use super::*;
use sha2::{Digest, Sha256};

const C_KM_S: f64 = 299_792.458;
const EPSILON: f64 = 8.8541878128e-12;
const MU: f64 = 1.25663706212e-6;
const CHARGE: f64 = 1.602176634e-19;
const CSV_SHA: &str = "1fbe75447203e1b4b8265bb2aa0dee3bd3b695b374d1ff83c93d20d33afc5694";

type Gradient = [V3; 3]; // [direction][component]

fn mean(v: [V3; 4]) -> V3 {
    std::array::from_fn(|a| v.iter().map(|p| p[a]).sum::<f64>() / 4.)
}

// Reciprocal tetrahedron vectors, independent of the Python SVD. No constraint
// on either divergence and no fit to the measured time derivatives.
fn gradient(r: [V3; 4], field: [V3; 4]) -> Gradient {
    let [a, b, c] = [1, 2, 3].map(|i| sub(r[i], r[0]));
    let det = dot(a, cross(b, c));
    assert!(det.abs() > 1., "degenerate geometry in km");
    let faces = [cross(b, c), cross(c, a), cross(a, b)];
    std::array::from_fn(|d| {
        std::array::from_fn(|j| {
            (0..3)
                .map(|k| faces[k][d] * (field[k + 1][j] - field[0][j]))
                .sum::<f64>()
                / det
        })
    })
}

// Evaluate spatial operators with the branch's actual stepper. Use one km per
// cell and one nT per magnetic unit. Only the central stencil is used, so its
// affine patch never sees a periodic seam. Faraday's update to B is spatially
// constant here, leaving curl B unchanged at the next half-step.
fn local_yee(mesh: &Mesh, ge: Gradient, gb: Gradient) -> (V3, V3, f64, f64) {
    let e_unit = C_KM_S * 1e-3; // c * 1 nT in mV/m
    let j_unit = 1e-3 / MU; // 1 nT/km divided by mu0, in nA/m^2
    let cells: Vec<_> = (0..64)
        .map(|i| {
            let q = mesh.position(i).map(|x| x / mesh.h - 1.);
            let at = |g: Gradient, a: usize, edge: bool| {
                (0..3)
                    .map(|d| {
                        let offset = if (a == d) == edge { 0.5 } else { 0. };
                        (q[d] + offset) * g[d][a]
                    })
                    .sum::<f64>()
            };
            Cell {
                e: std::array::from_fn(|a| at(ge, a, true) / e_unit),
                b: std::array::from_fn(|a| at(gb, a, false)),
            }
        })
        .collect();
    // Read the field contribution alone, then compare to separate FPI
    // moments plus displacement. This does not assume zero plasma current.
    let next = mesh.step(&cells, &[[0.; 3]; 64]).unwrap();
    let i = 1 + 4 + 16;
    let r = mesh.dt / mesh.h;
    let db = sub(next[i].b, cells[i].b).map(|v| v * C_KM_S / r);
    let jc = sub(next[i].e, cells[i].e).map(|v| v * j_unit / r);
    let div_b = (0..3)
        .map(|a| cells[mesh.plus[i][a]].b[a] - cells[i].b[a])
        .sum();
    let div_e = (0..3)
        .map(|a| cells[i].e[a] - cells[mesh.minus[i][a]].e[a])
        .sum::<f64>()
        * e_unit;
    (db, jc, div_b, div_e)
}

#[test]
fn affine_probe_geometry_preserves_physical_units_and_orientation() {
    // Translation, non-orthogonal baselines and an odd permutation of probes.
    let sites = [[7., 8., 10.], [9., 7., 13.], [8., 9., 10.], [5., 8., 14.]];
    let mesh = Mesh::new(4, 0.125).unwrap();
    for r in [sites, [sites[0], sites[2], sites[1], sites[3]]] {
        // E=(x,2x,0) mV/m and B=(0,3y,4y) nT with x,y in km.
        let ge = gradient(r, r.map(|[x, _, _]| [x, 2. * x, 0.]));
        let gb = gradient(r, r.map(|[_, y, _]| [0., 3. * y, 4. * y]));
        let (db, jc, div_b, div_e) = local_yee(&mesh, ge, gb);
        assert!(norm2(sub(db, [0., 0., -2000.])) < 1e-18);
        assert!(norm2(sub(jc, [4e-3 / MU, 0., 0.])) < 1e-18);
        assert!((div_b - 3.).abs() < 1e-12 && (div_e - 1.).abs() < 1e-12);
    }
}

#[test]
#[ignore = "requires MMS_681_CSV prepared offline from the 20 versioned NASA MMS CDFs"]
fn reproduce_measured_discrepancies_on_mms_tetrahedra() {
    let csv = std::fs::read_to_string(std::env::var("MMS_681_CSV").unwrap()).unwrap();
    assert_eq!(
        Sha256::digest(csv.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>(),
        CSV_SHA
    );
    let rows: Vec<_> = csv
        .lines()
        .skip(1)
        .map(|line| line.split(',').collect::<Vec<_>>())
        .collect();
    assert_eq!(rows.len(), 400 * 4);
    let mesh = Mesh::new(4, 0.125).unwrap();
    let (mut fields, mut full) = (0usize, 0usize);
    let (mut b_div, mut b_grad, mut faraday, mut b_rate) = (0., 0., 0., 0.);
    let (mut ampere, mut current, mut n_electric, mut n_particles) = (0., 0., 0., 0.);
    for (k, group) in rows.as_chunks::<4>().0.iter().enumerate() {
        for (i, row) in group.iter().enumerate() {
            assert_eq!(row.len(), 30);
            assert_eq!(row[0].parse::<usize>().unwrap(), k);
            assert_eq!(row[2].parse::<usize>().unwrap(), i + 1);
        }
        if group.iter().any(|r| r[3] != "1") {
            continue;
        }
        let number = |i: usize, j: usize| group[i][j].parse::<f64>().unwrap();
        let vector = |j: usize| -> [V3; 4] {
            std::array::from_fn(|i| std::array::from_fn(|a| number(i, j + a)))
        };
        let r = vector(5);
        let ge = gradient(r, vector(11));
        let gb = gradient(r, vector(14));
        let (db, jc, div_b, div_e) = local_yee(&mesh, ge, gb);
        let observed = mean(vector(20));
        fields += 1;
        b_div += div_b * div_b;
        b_grad += gb.map(norm2).iter().sum::<f64>();
        faraday += norm2(sub(db, observed));
        b_rate += norm2(observed);
        if group.iter().any(|r| r[4] != "1") {
            continue;
        }
        full += 1;
        let displacement = mean(vector(17)).map(|v| v * EPSILON * 1e6);
        ampere += norm2(sub(sub(jc, mean(vector(23))), displacement));
        current += norm2(jc);
        n_electric += (div_e * 1e-12 * EPSILON / CHARGE).powi(2);
        n_particles += ((0..4).map(|i| number(i, 26) - number(i, 27)).sum::<f64>() / 4.).powi(2);
    }
    assert_eq!((fields, full), (313, 254));
    // External double-precision reference from the original CDFs. The tolerance
    // below covers CSV rounding only. It is not a physical acceptance limit.
    let results = [
        ("div B / grad B", (b_div / b_grad).sqrt(), 0.09156204),
        (
            "Faraday / measured rate",
            (faraday / b_rate).sqrt(),
            23.084495,
        ),
        (
            "Ampere / field current",
            (ampere / current).sqrt(),
            0.47035583,
        ),
        (
            "Gauss E equivalent cm^-3",
            (n_electric / full as f64).sqrt(),
            7.738657e-6,
        ),
        (
            "FPI net cm^-3",
            (n_particles / full as f64).sqrt(),
            0.9327225,
        ),
    ];
    for (label, got, reference) in results {
        println!("{label} = {got:.8e}");
        assert!((got / reference - 1.).abs() < 1e-5, "{label}: {got}");
    }
}
