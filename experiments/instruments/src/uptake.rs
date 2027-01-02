//! External check of the frozen pore instrument on solids only.
//! No simulation result feeds the diagnostic catalogue or its limits.
use super::material;
use this_3d::porous::{Inventory, Patch};

const MG_PER_M3: f64 = 1e9;

fn check_mass(volume_m3: f64, expected_mg: i64) {
    let mass = volume_m3 * MG_PER_M3;
    assert!(
        (mass - expected_mg as f64).abs() <= 1e-12,
        "got {mass} mg, expected {expected_mg} mg"
    );
}

#[test]
fn patch_predicts_pore_uptake_and_exposes_a_conserving_fault() {
    let suite = material::suite();
    let uptake = suite
        .checks
        .iter()
        .position(|c| c.id == "uptake-error")
        .unwrap();
    let mut discrepancies = Vec::new();
    let mut tested = 0;
    for fixture in &suite.fixtures {
        let input = &fixture.input;
        let permeability = match input["material"].as_str().unwrap() {
            "wood" => 1e-12,
            "buoy" => 0.0, // blocked supply, even with geometric voids
            "water" => continue,
            other => panic!("unrecognised coupon {other}"),
        };
        // At one second the backward-Euler front reaches the end of the
        // wooden coupon if supplied. For the buoy it cannot start.
        let patch = Patch::new(12e-6, 1e-3, 0.5, permeability, 1e3, 1e-3).unwrap();
        check_mass(patch.capacity(), 6);
        let deposit = input["deposit_mg"].as_i64().unwrap();
        let observed = input["pores_mg"].as_i64().unwrap();
        let mut inventory = Inventory::new(deposit as f64 / MG_PER_M3, 0.).unwrap();
        let receipt = patch.advance(&mut inventory, 1.).unwrap();
        let residual = (suite.measure)(input, uptake).unwrap();
        assert_eq!(residual, fixture.expected[uptake]);
        check_mass(receipt.transferred, observed - residual);
        check_mass(inventory.absorbed(), observed - residual);
        check_mass(inventory.available() + inventory.absorbed(), deposit);
        check_mass(patch.advance(&mut inventory, 1.).unwrap().transferred, 0);
        if residual != 0 {
            discrepancies.push((fixture.name, residual));
        }
        tested += 1;
    }
    assert_eq!(tested, 7);
    assert_eq!(discrepancies, [("buoy-absorbs", 3)]);
}
