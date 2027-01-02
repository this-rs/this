//! Metered water on a small coupon or into a pool. No pixels or renderer.
//! See MATERIAL.md for the closed apparatus, balances and independent controls.
use super::{Check, Fixture, Kind, Suite};
use serde_json::{Value, json};

const INCIDENT: i64 = 207_025; // lcm(25, 169, 49) equal energy pulses

fn measure(input: &Value, check: usize) -> Result<i64, String> {
    let fields = input.as_object().ok_or("missing bench record")?;
    if fields.len() != 10 {
        return Err("require material, impact, scales and radiometer only".into());
    }
    let read = |key: &str, max| {
        input[key]
            .as_i64()
            .filter(|v| (0..=max).contains(v))
            .ok_or_else(|| format!("invalid {key} reading"))
    };
    let material = input["material"].as_str().ok_or("missing substrate")?;
    let (dry_index, capacity) = match material {
        "wood" => ((3, 2), 6_i64),
        "buoy" => ((8, 5), 0),
        "water" => ((4, 3), 0),
        _ => return Err("uncalibrated substrate".into()),
    };
    let inlet = read("inlet_mg", 12)?;
    let speed = read("speed_mm_s", 1200)?;
    if !matches!((inlet, speed), (0, 0) | (12, 600 | 1200)) {
        return Err("outside calibrated impacts".into());
    }
    // Read each gauge independently. An erroneous balance is a measurement,
    // not a reason to synthesize the missing term from the others.
    let deposit = read("deposit_mg", 24)?;
    let spray = read("spray_mg", 24)?;
    let pores = read("pores_mg", 24)?;
    let film = read("film_mg", 24)?;
    let drain = read("drain_mg", 24)?;
    let pool = read("pool_gain_mg", 24)?;
    let reflected = read("reflected", INCIDENT)?;
    if (material == "water" && film != 0) || (material != "water" && pool != 0) {
        return Err("pool and solid film are mutually exclusive gauges".into());
    }

    Ok(match check {
        0 => deposit,
        1 => pores,
        2 => drain,
        3 => spray,
        // rho=1000 kg/m³, length=1 mm, tension=72 mN/m. Exact on this grid.
        4 => speed * speed / 72_000,
        5 => (reflected * 1_000_000 + INCIDENT / 2) / INCIDENT,
        6 => deposit + spray - inlet,
        7 => film + pores + drain + pool - deposit,
        8 => pores - capacity.min(deposit),
        // A pool has no drain. On solids, excess above pore and film
        // capacity is collected. Do not mask an incorrect pore reading.
        9 => {
            let expected = if material == "water" {
                0
            } else {
                (deposit - pores - 2).max(0)
            };
            drain - expected
        }
        // Calibrated collector at the two imposed speeds, no extrapolation.
        10 => spray - if speed == 1200 { 2 } else { 0 },
        11 => {
            let (n, d): (i64, i64) = if film > 0 { (4, 3) } else { dry_index };
            reflected - INCIDENT * (n - d).pow(2) / (n + d).pow(2)
        }
        _ => return Err("unknown instrument".into()),
    })
}

pub fn suite() -> Suite {
    use Kind::{Estimated, Measured};
    let checks = [
        ("deposit", "mg", "impact-scale", Measured),
        ("absorption", "mg", "pore-scale", Measured),
        ("runoff", "mg", "drain-scale", Measured),
        ("splash", "mg", "spray-scale", Measured),
        ("weber", "1", "impact-ratio", Estimated),
        ("reflectance", "ppm", "normal-radiometer", Measured),
        ("impact-balance", "mg", "impact-ledger", Measured),
        ("storage-balance", "mg", "storage-ledger", Measured),
        ("uptake-error", "mg", "pore-capacity", Estimated),
        ("drain-error", "mg", "overflow", Estimated),
        ("spray-error", "mg", "impact-calibration", Estimated),
        ("fresnel-error", "pulses", "normal-interface", Estimated),
    ]
    .into_iter()
    .map(|(id, unit, operator, kind)| Check {
        id,
        unit,
        operator,
        kind,
        cost: 1,
        uncertainty: 0,
    })
    .collect();

    // Independent integer reference table. Instrument inputs never carry an
    // expected response, fault flag, diagnostic label or acceptance threshold.
    let case = |name, material: &str, readings: [i64; 9], expected: [i64; 12]| {
        let [
            inlet,
            speed,
            deposit,
            spray,
            pores,
            film,
            drain,
            pool,
            reflected,
        ] = readings;
        Fixture {
            name,
            input: json!({"material":material, "inlet_mg":inlet, "speed_mm_s":speed,
                "deposit_mg":deposit, "spray_mg":spray, "pores_mg":pores,
                "film_mg":film, "drain_mg":drain, "pool_gain_mg":pool, "reflected":reflected}),
            expected: expected.to_vec(),
        }
    };
    let fixtures = vec![
        case(
            "dry-wood",
            "wood",
            [0, 0, 0, 0, 0, 0, 0, 0, 8281],
            [0, 0, 0, 0, 0, 40000, 0, 0, 0, 0, 0, 0],
        ),
        case(
            "wet-wood",
            "wood",
            [12, 600, 12, 0, 6, 2, 4, 0, 4225],
            [12, 6, 4, 0, 5, 20408, 0, 0, 0, 0, 0, 0],
        ),
        case(
            "dry-buoy",
            "buoy",
            [0, 0, 0, 0, 0, 0, 0, 0, 11025],
            [0, 0, 0, 0, 0, 53254, 0, 0, 0, 0, 0, 0],
        ),
        case(
            "wet-buoy",
            "buoy",
            [12, 600, 12, 0, 0, 2, 10, 0, 4225],
            [12, 0, 10, 0, 5, 20408, 0, 0, 0, 0, 0, 0],
        ),
        case(
            "still-water",
            "water",
            [0, 0, 0, 0, 0, 0, 0, 0, 4225],
            [0, 0, 0, 0, 0, 20408, 0, 0, 0, 0, 0, 0],
        ),
        case(
            "water-splash",
            "water",
            [12, 1200, 10, 2, 0, 0, 0, 10, 4225],
            [10, 0, 0, 2, 20, 20408, 0, 0, 0, 0, 0, 0],
        ),
        case(
            "buoy-absorbs",
            "buoy",
            [12, 600, 12, 0, 3, 2, 7, 0, 4225],
            [12, 3, 7, 0, 5, 20408, 0, 0, 3, 0, 0, 0],
        ),
        case(
            "wood-leak",
            "wood",
            [12, 600, 12, 0, 6, 1, 4, 0, 4225],
            [12, 6, 4, 0, 5, 20408, 0, -1, 0, 0, 0, 0],
        ),
        case(
            "missing-spray",
            "water",
            [12, 1200, 12, 0, 0, 0, 0, 12, 4225],
            [12, 0, 0, 0, 20, 20408, 0, 0, 0, 0, -2, 0],
        ),
        case(
            "dry-optics-on-wet-wood",
            "wood",
            [12, 600, 12, 0, 6, 2, 4, 0, 8281],
            [12, 6, 4, 0, 5, 40000, 0, 0, 0, 0, 0, 4056],
        ),
    ];
    Suite {
        id: "material",
        validity: "Synthetic isothermal 12 mg water pulse or rest, 1 mm scale, single interface at normal incidence. No image, dynamics or real material calibration.",
        checks,
        fixtures,
        measure,
    }
}

pub fn limits() -> Vec<(i64, i64)> {
    vec![
        (0, 12),
        (0, 6),
        (0, 10),
        (0, 2),
        (0, 20),
        (0, 1_000_000),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_defects_can_cancel_in_the_total_mass() {
        let mut input = suite().fixtures[1].input.clone();
        input["deposit_mg"] = json!(11);
        assert_eq!(measure(&input, 6), Ok(-1));
        assert_eq!(measure(&input, 7), Ok(1));
        assert_eq!(measure(&input, 9), Ok(1));
    }

    #[test]
    fn no_visual_or_uncalibrated_substitute_for_a_gauge() {
        assert!(measure(&json!({"width":3840,"height":2160,"shader":"wet"}), 5).is_err());
        let mut input = suite().fixtures[1].input.clone();
        input["speed_mm_s"] = json!(601);
        assert!(measure(&input, 4).is_err());
        input["speed_mm_s"] = json!(600);
        input["pores_mg"] = Value::Null;
        assert!(measure(&input, 1).is_err());
    }
}
