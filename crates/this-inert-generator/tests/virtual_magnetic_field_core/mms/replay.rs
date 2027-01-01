//! Local derivative comparison on observed MMS fields. A passing test reproduces
//! measured discrepancies; it does not certify the physical model.
use super::*;
use sha2::{Digest, Sha256};

const C_KM_S: f64 = 299_792.458;
const EPSILON: f64 = 8.8541878128e-12;
const MU: f64 = 1.25663706212e-6;
const CHARGE: f64 = 1.602176634e-19;
const OCTOBER: &str = "1fbe75447203e1b4b8265bb2aa0dee3bd3b695b374d1ff83c93d20d33afc5694";

const NOVEMBER: &str = "98eab22c49f737068b2425b99a477721f60d78c2434b2e922a79ca5c9c5385e6";
const JULY: &str = "5e99f7c7012eeed6246c4af98af3998266a1940885a80357e3c295e236def452";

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

// A triangle determines only the normal component of curl. Extend the
// in-plane interpolant with a constant value along the normal. Its normal
// curl is invariant to that choice. Python instead integrates around edges.
fn projected_curls(mesh: &Mesh, mut r: [V3; 4], mut e: [V3; 4], mut b: [V3; 4]) -> (V3, f64, f64) {
    let area = cross(sub(r[1], r[0]), sub(r[2], r[0]));
    let length = norm2(area).sqrt();
    assert!(length > 1.);
    let normal = area.map(|x| x / length);
    r[3] = std::array::from_fn(|i| r[0][i] + normal[i]);
    e[3] = e[0];
    b[3] = b[0];
    let (db, j, _, _) = local_yee(mesh, gradient(r, e), gradient(r, b));
    (normal, dot(db, normal), dot(j, normal))
}

#[test]
#[ignore = "requires MMS_681_CSV prepared offline from a versioned NASA MMS event"]
fn reproduce_measured_discrepancies_on_mms_tetrahedra() {
    let csv = std::fs::read_to_string(std::env::var("MMS_681_CSV").unwrap()).unwrap();
    let sha = Sha256::digest(csv.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    // Pin counts and Python results for each file, including unavailable comparisons.
    let (windows, counts, tri_counts, tri_ref) = match sha.as_str() {
        OCTOBER => (400, (313, 254), (324, 265), (22.92939709, 0.53308164)),
        NOVEMBER => (360, (258, 0), (290, 181), (2.50681848, 0.77457554)),
        JULY => (400, (0, 0), (315, 123), (28.46405333, 0.43788757)),
        _ => panic!("Unknown MMS input {sha}"),
    };
    let rows: Vec<_> = csv
        .lines()
        .skip(1)
        .map(|line| line.split(',').collect::<Vec<_>>())
        .collect();
    assert_eq!(rows.len(), windows * 4);
    let (mut tri_fields, mut tri_full) = (0, 0);
    let (mut tri_faraday, mut tri_db, mut tri_ampere, mut tri_j) = (0., 0., 0., 0.);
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
        let number = |i: usize, j: usize| group[i][j].parse::<f64>().unwrap();
        let vector = |j: usize, count: usize| -> [V3; 4] {
            std::array::from_fn(|i| {
                if i < count {
                    std::array::from_fn(|a| number(i, j + a))
                } else {
                    [0.; 3]
                }
            })
        };
        // Same three probes in all events. Never read a rejected fourth field.
        if group[..3].iter().all(|r| r[3] == "1") {
            let (n, db, j) = projected_curls(&mesh, vector(5, 3), vector(11, 3), vector(14, 3));
            let projection = |column| {
                vector(column, 3)[..3]
                    .iter()
                    .map(|&v| dot(v, n))
                    .sum::<f64>()
                    / 3.
            };
            let observed = projection(20);
            tri_fields += 1;
            tri_faraday += (db - observed).powi(2);
            tri_db += observed.powi(2);
            if group[..3].iter().all(|r| r[4] == "1") {
                tri_full += 1;
                tri_ampere += (j - projection(23) - EPSILON * 1e6 * projection(17)).powi(2);
                tri_j += j * j;
            }
        }
        if group.iter().any(|r| r[3] != "1") {
            continue;
        }
        let vector = |j| vector(j, 4);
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
    assert_eq!((fields, full), counts);
    assert_eq!((tri_fields, tri_full), tri_counts);
    let check = |label: &str, got: f64, reference: f64| {
        println!("{label} = {got:.8e}");
        assert!((got / reference - 1.).abs() < 1e-5, "{label}: {got}");
    };
    check("123 Faraday", (tri_faraday / tri_db).sqrt(), tri_ref.0);
    check("123 Ampere", (tri_ampere / tri_j).sqrt(), tri_ref.1);
    if fields == 0 {
        return;
    }
    let (div_ref, faraday_ref) = if sha == NOVEMBER {
        (0.133908198, 5.27316506)
    } else {
        (0.09156204, 23.084495)
    };
    check("div B / grad B", (b_div / b_grad).sqrt(), div_ref);
    check(
        "Faraday / measured rate",
        (faraday / b_rate).sqrt(),
        faraday_ref,
    );
    if full == 0 {
        return;
    }
    // External double-precision reference from the original CDFs. The tolerance
    // below covers CSV rounding only. It is not a physical acceptance limit.
    let results = [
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
        check(label, got, reference);
    }
}

#[path = "peaks.rs"]
mod peaks;

#[path = "current.rs"]
mod current;
#[path = "spatial.rs"]
mod spatial;
