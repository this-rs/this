//! Offline producer. Requires the adjacent This-3D checkout in PAIRED_PROTOCOL.md.
use serde_json::{Value, json};
use this_3d_monitor::{Input, Stamp, capture};

// Independent positive root in nL. The engine advances in metres by bisection.
// If B is the absorbed volume and V the uptake, V(V+B)=A²DΔt.
fn reference(p: Input) -> i64 {
    let phi = f64::from(p.porosity_permille) / 1000.;
    let area = f64::from(p.area_mm2) * phi;
    let absorbed = f64::from(p.absorbed_nl);
    let capacity = area * f64::from(p.thickness_um);
    let target = area
        * area
        * f64::from(p.permeability_nm2)
        * f64::from(p.suction_pa)
        * f64::from(p.duration_ms)
        / (1000. * phi * f64::from(p.viscosity_upas));
    let half = absorbed / 2.;
    let free = (half * half + target).sqrt() - half;
    free.min(f64::from(p.available_nl))
        .min(capacity - absorbed)
        .round() as i64
}

fn main() -> Result<(), String> {
    for (lot, line) in include_str!("../../paired-inputs.jsonl")
        .lines()
        .enumerate()
    {
        let mut stimulus: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
        let reserves = stimulus
            .as_object_mut()
            .unwrap()
            .remove("reserves_nl")
            .unwrap();
        let mut order = [0, 1, 2, 3];
        order.rotate_right(lot);
        for (i, variant) in order.into_iter().enumerate() {
            let mut fields = stimulus.clone();
            fields["available_nl"] = reserves[variant % 2].clone();
            match variant {
                2 => fields["permeability_nm2"] = json!(0),
                3 => fields["suction_pa"] = json!(0),
                _ => {}
            }
            let input: Input = serde_json::from_value(fields).map_err(|e| e.to_string())?;
            let n = 4 * lot + i + 1;
            let name = format!("3d/reserve-{n:02}");
            let stamp = Stamp {
                object: &name,
                version: 1,
                context: "horizontal coupon / paired supply / v1",
                stream: &name,
                epoch: 1,
                capture: n as u64,
                tick: u64::from(input.duration_ms),
                hz: 1000,
            };
            let mut record = capture(stamp, input).map_err(|e| format!("{name}: {e:?}"))?;
            record["oracle"] = json!({"transferred":reference(input)});
            println!("{record}");
        }
    }
    Ok(())
}
