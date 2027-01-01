//! Two adjacent planar charts and their independently sampled seam.
//! Synthetic integer metrology. See SKIN.md for the oracle and its limits.
use super::{Check, Fixture, Kind, Suite};
use serde::{Deserialize, Serialize};
use serde_json::Value;

type Point = [i32; 3];

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Patch {
    // SW, SE, NE, NW in micrometres. Normal and relief samples run S to N.
    corners: [Point; 4],
    normals: [Point; 17],
    seam: [i16; 17],
    height: [[i16; 8]; 16],
}

fn shape(p: &Patch) -> Result<(i32, i32), String> {
    let [[x, y, z], [r, b, q], ne, nw] = p.corners;
    if p.corners
        .iter()
        .flatten()
        .any(|v| v.unsigned_abs() > 20_000)
        || b != y
        || q != z
        || r <= x
        || nw[1] <= y
        || ne != [r, nw[1], z]
        || nw != [x, nw[1], z]
        || p.normals.iter().any(|v| {
            v.iter().any(|x| x.unsigned_abs() > 1000)
                || v.iter().map(|x| x * x).sum::<i32>() != 1_000_000
        })
        || p.seam
            .iter()
            .chain(p.height.iter().flatten())
            .any(|x| x.unsigned_abs() > 200)
    {
        return Err("unsupported rectangle, relief or normal".into());
    }
    Ok((r - x, nw[1] - y))
}

fn measure(input: &Value, check: usize) -> Result<i64, String> {
    let [a, b]: [Patch; 2] = serde_json::from_value(input.clone()).map_err(|e| e.to_string())?;
    let (w, h) = shape(&a)?;
    if shape(&b)? != (w, h) {
        return Err("incompatible sampling pitches".into());
    }
    // A linear seam attains its maximum coordinate gap at an endpoint.
    let gap = |p: Point, q: Point| p.into_iter().zip(q).map(|(x, y)| i64::from((x - y).abs()));
    match check {
        0 => Ok(gap(a.corners[1], b.corners[0])
            .chain(gap(a.corners[2], b.corners[3]))
            .max()
            .unwrap()),
        1 => Ok(a
            .normals
            .into_iter()
            .zip(b.normals)
            .map(|(p, q)| gap(p, q).map(|d| d * d).sum::<i64>())
            .max()
            .unwrap()),
        2 => Ok(a
            .seam
            .into_iter()
            .zip(b.seam)
            .map(|(x, y)| i64::from((x - y).abs()))
            .max()
            .unwrap()),
        3..=5 => {
            // Join the charts before measuring, including neighbours across the seam.
            let z = |x: usize, y: usize| {
                if x < 8 {
                    a.height[y][x]
                } else {
                    b.height[y][x - 8]
                }
            };
            if check == 5 {
                let mut tv = 0;
                for i in 0..16 {
                    for j in 1..16 {
                        tv += i64::from(
                            (z(i, j) - z(i, j - 1)).abs() + (z(j, i) - z(j - 1, i)).abs(),
                        );
                    }
                }
                return Ok(tv);
            }
            // Strict four-neighbour minima at least 20 µm below their rim.
            let mut pits = Vec::new();
            for y in 1..15 {
                for x in 1..15 {
                    if [z(x - 1, y), z(x + 1, y), z(x, y - 1), z(x, y + 1)]
                        .into_iter()
                        .all(|v| v - z(x, y) >= 20)
                    {
                        pits.push((x, y));
                    }
                }
            }
            let n = pits.len() as i64;
            if check == 3 {
                return Ok(n * 1_000_000_000 / (2 * i64::from(w) * i64::from(h)));
            }
            // Directional autocorrelation of the binary pit mask. A blank
            // mask has zero pairs, and is independently rejected by density.
            let mut peaks = [[0_i64; 16]; 2];
            for &(x, y) in &pits {
                for &(s, t) in &pits {
                    if y == t && s > x {
                        peaks[0][s - x] += 1;
                    }
                    if x == s && t > y {
                        peaks[1][t - y] += 1;
                    }
                }
            }
            Ok(peaks.into_iter().flatten().max().unwrap() * 1000 / n.max(1))
        }
        _ => Err("unknown surface check".into()),
    }
}

fn charts(depth: i16, grid: bool) -> [Patch; 2] {
    let mut patches = [0, 2000].map(|x| Patch {
        corners: [
            [x, 0, 0],
            [x + 2000, 0, 0],
            [x + 2000, 4000, 0],
            [x, 4000, 0],
        ],
        normals: [[0, 0, 1000]; 17],
        seam: std::array::from_fn(|i| (i as i16 % 5) - 2),
        height: [[0; 8]; 16],
    });
    for (i, column) in [5, 13, 9, 3, 11, 7, 2, 12, 6, 10, 4, 8]
        .into_iter()
        .enumerate()
    {
        let (x, y) = if grid {
            (2 + 4 * (i % 4), 2 + 5 * (i / 4))
        } else {
            (column, i + 2)
        };
        patches[x / 8].height[y][x % 8] = -depth;
    }
    patches
}

pub fn suite() -> Suite {
    let check = |id, unit, operator, kind| Check {
        id,
        unit,
        operator,
        kind,
        cost: 1,
        uncertainty: 0,
    };
    let checks = vec![
        check("seam_position", "um", "max coordinate gap", Kind::Measured),
        check(
            "seam_normal",
            "1e-6",
            "max squared normal chord",
            Kind::Measured,
        ),
        check("seam_relief", "um", "max relief gap", Kind::Measured),
        check(
            "pit_density",
            "1e-3/mm2",
            "interior minima per chart area, floor",
            Kind::Measured,
        ),
        check(
            "grid_peak",
            "permille",
            "max axial shift support, floor",
            Kind::Estimated,
        ),
        check(
            "variation",
            "um",
            "sum of absolute first differences",
            Kind::Measured,
        ),
    ];
    let clean = charts(40, false);
    let mut crack = clean.clone();
    for p in &mut crack[1].corners {
        p[0] += 30;
    }
    let mut tilt = clean.clone();
    tilt[1].normals[8] = [600, 0, 800];
    let mut step = clean.clone();
    step[1].seam[6] += 25;
    let mut stretch = clean.clone();
    for patch in &mut stretch {
        for p in &mut patch.corners {
            p[1] *= 2;
        }
    }
    let mut combined = charts(40, true);
    combined[1].normals[5] = [0, 0, -1000];

    // Analytic signatures fixed from the construction, never from measure().
    let case = |name, patches: [Patch; 2], expected: [i64; 6]| Fixture {
        name,
        input: serde_json::to_value(patches).unwrap(),
        expected: expected.to_vec(),
    };
    Suite {
        id: "skin",
        validity: "Two equal axis-aligned planar charts, 17 paired seam samples, 16x16 height field. Axial grid proxy only.",
        checks,
        fixtures: vec![
            case("intact", clean, [0, 0, 0, 750, 0, 1920]),
            case("crack", crack, [30, 0, 0, 750, 0, 1920]),
            case("tilt", tilt, [0, 400000, 0, 750, 0, 1920]),
            case("step", step, [0, 0, 25, 750, 0, 1920]),
            case("stretch", stretch, [0, 0, 0, 375, 0, 1920]),
            case("smoothed", charts(0, false), [0, 0, 0, 0, 0, 0]),
            case("lattice", charts(40, true), [0, 0, 0, 750, 750, 1920]),
            case("rough", charts(80, false), [0, 0, 0, 750, 0, 3840]),
            case(
                "inverted_lattice",
                combined,
                [0, 4000000, 0, 750, 750, 1920],
            ),
        ],
        measure,
    }
}

pub fn limits() -> Vec<(i64, i64)> {
    vec![(0, 4), (0, 2500), (0, 4), (600, 900), (0, 200), (0, 2400)]
}

#[test]
fn smoothing_passes_variation_but_loses_the_pores() {
    let flat = serde_json::to_value(charts(0, false)).unwrap();
    let intact = serde_json::to_value(charts(40, false)).unwrap();
    assert!(measure(&flat, 5).unwrap() < measure(&intact, 5).unwrap());
    assert!(measure(&flat, 3).unwrap() < limits()[3].0);
    let mut bad = charts(40, false);
    bad[0].normals[0] = [0; 3];
    assert!(measure(&serde_json::to_value(bad).unwrap(), 1).is_err());
}
