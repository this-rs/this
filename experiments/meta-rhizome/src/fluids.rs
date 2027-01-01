//! Synthetic, isothermal specimens. Constants are inputs, not measured data or
//! claims about a commercial oil, honey or polymer. Each experiment isolates
//! one mechanism. "Universal" is relative to the incompressible control volume.
//! Only the nine instrument settings below are qualified. Exact integer units,
//! no interpolation, turbulence, free-surface dynamics or extrapolation.

use super::{Bench, Case, Factor, Scope};

struct Fluid {
    name: &'static str,
    rho: i64,   // kg/m³
    sigma: i64, // mN/m
    eta: i64,   // apparent viscosity in mPa s at 1/s
    polymer: bool,
}

const SPECIMENS: [Fluid; 5] = [
    Fluid {
        name: "water",
        rho: 1000,
        sigma: 72,
        eta: 1,
        polymer: false,
    },
    Fluid {
        name: "oil",
        rho: 900,
        sigma: 32,
        eta: 90,
        polymer: false,
    },
    Fluid {
        name: "honey",
        rho: 1400,
        sigma: 56,
        eta: 7000,
        polymer: false,
    },
    Fluid {
        name: "gum",
        rho: 1200,
        sigma: 40,
        eta: 120,
        polymer: true,
    },
    // Entirely reserved, including its material constants.
    Fluid {
        name: "polymer-emulsion",
        rho: 1100,
        sigma: 48,
        eta: 330,
        polymer: true,
    },
];

fn exact(n: i64, d: i64) -> i64 {
    assert_eq!(n % d, 0, "instrument resolution");
    n / d
}

fn factor(id: &str, scope: Scope, models: &[&str]) -> Factor {
    Factor {
        id: id.into(),
        scope,
        models: models.iter().map(|m| (*m).into()).collect(),
    }
}

pub fn bench() -> Bench {
    let factors = vec![
        factor(
            "inventory",
            Scope::Universal,
            &["steady", "volume-balance", "reverse-storage"],
        ),
        factor(
            "continuity",
            Scope::Universal,
            &["constant-speed", "area-ratio", "inverse-area"],
        ),
        factor(
            "density",
            Scope::Parameter,
            &["water-head", "rho-head", "oil-head"],
        ),
        factor(
            "tension",
            Scope::Parameter,
            &["cylinder", "soap-film", "drop", "water-drop"],
        ),
        factor(
            "viscosity",
            Scope::Parameter,
            &[
                "water",
                "kinematic-at-water-density",
                "dynamic",
                "unit-area",
            ],
        ),
        factor(
            "shear-law",
            Scope::Regime,
            &["linear", "square-root", "polymer-branch", "constant-stress"],
        ),
    ];
    let mut train = Vec::new();
    let mut held = Vec::new();
    for (index, specimen) in SPECIMENS.iter().enumerate() {
        let i = index as i64 + 1;
        if i <= 4 {
            measure(specimen, i, &mut train);
        }
        measure(specimen, i + 4, &mut held);
    }
    Bench {
        name: "fluids".into(),
        factors,
        train,
        held,
    }
}

// The oracle generates instrument readings from independently imposed flows,
// forces and loads. Candidate laws see the resulting inputs, never the hidden
// flow or load. All predictions within one case use the indicated output unit.
fn measure(f: &Fluid, i: i64, cases: &mut Vec<Case>) {
    assert!((1..=9).contains(&i));
    let Fluid {
        name,
        rho,
        sigma,
        eta,
        polymer,
    } = *f;
    let mut record = |factor, context, predictions: &[i64], observed: i64, source| {
        cases.push(Case {
            factor,
            context: format!("{name} {context}"),
            predictions: predictions.iter().map(i64::to_string).collect(),
            observed: observed.to_string(),
            source: format!("analytic/v1/{source}"),
        });
    };

    // Uniform tank, no leaks. Read volume after 1 s with metered outlet.
    let inlet = 12 + i % 2;
    let outlet = 10 + i;
    let end = 50 + inlet - outlet;
    let stored = end - 50;
    record(
        0,
        format!("in={inlet}mL/s volume=50->{end}mL dt=1s out[mL/s]"),
        &[inlet, inlet - stored, inlet + stored],
        outlet,
        "metered-outflow",
    );

    // Steady, section-averaged speed. Independent meters see one imposed Q.
    let (a, b) = (1 + i % 3, 1 + i % 2);
    let q = 36 * i;
    let u = exact(q, a);
    record(
        1,
        format!("sections={a},{b}cm2 upstream={u}cm/s downstream[cm/s]"),
        &[u, exact(u * b, a), exact(u * a, b)],
        exact(q, b),
        "common-flux",
    );

    // Static gauge pressure from the weight on a 1 cm² base, g=10 m/s².
    let h = 10 * i;
    let mass_mg = rho * h; // 1 cm² × h cm
    let weight_micro_n = 10 * mass_mg;
    record(
        2,
        format!("rho={rho}kg/m3 h={h}cm g=10m/s2 gauge[Pa]"),
        &[100 * h, exact(rho * h, 10), 90 * h],
        exact(weight_micro_n, 100),
        "column-weight",
    );

    // Static sphere at zero gravity. Balance tension on the equator
    // against pressure on the disk, cancelling pi from both sides.
    let r = 1 << ((i + i / 5) % 4);
    let rim_force = (r + r) * sigma;
    record(
        3,
        format!("sigma={sigma}mN/m R={r}mm single-interface sphere g=0 excess[Pa]"),
        &[
            exact(sigma, r),
            exact(4 * sigma, r),
            exact(2 * sigma, r),
            exact(144, r),
        ],
        exact(rim_force, r * r),
        "hemisphere-balance",
    );

    // Plane Couette, no slip. Tile i plates of 1000 mm² at unit shear.
    // The kinematic shortcut converts using water's density in every fluid.
    let area = 1000 * i;
    let force: i64 = (0..i).map(|_| eta).sum();
    record(
        4,
        format!("eta1={eta}mPa.s rho={rho}kg/m3 rate=1/s A={area}mm2 drag[uN]"),
        &[i, exact(eta * area, rho), exact(eta * area, 1000), eta],
        force,
        "tiled-couette",
    );

    // Stress-controlled rheometer. Generate the rate by the inverse law,
    // with stresses normalized by the stress at 1/s. Rates are perfect
    // squares from 1 to 81/s. The models predict stress from rate.
    let load = if polymer { i } else { i * i };
    let rate = if polymer { load * load } else { load };
    let linear = eta * rate;
    let root = eta * rate.isqrt();
    record(
        5,
        format!("eta1={eta}mPa.s polymer={polymer} rate={rate}/s stress[mPa]"),
        &[linear, root, if polymer { root } else { linear }, eta],
        load * eta,
        "inverse-rheometer",
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_rate_cannot_certify_a_law() {
        let b = bench();
        let shear = |c: &&Case| c.factor == 5;
        let mut probes = b.train.iter().filter(shear);
        let unit = probes.next().unwrap();
        assert!(unit.predictions.iter().all(|p| p == &unit.observed));
        let gum = probes.find(|c| c.context.starts_with("gum ")).unwrap();
        assert_eq!(gum.observed, "480");
        assert_eq!(gum.predictions[0], "1920");
        assert!(
            b.held
                .iter()
                .all(|h| b.train.iter().all(|t| t.context != h.context))
        );
        assert!(
            !b.train
                .iter()
                .any(|c| c.context.starts_with("polymer-emulsion "))
        );
    }
}
