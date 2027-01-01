//! Reproducible, human-readable receipt. All inputs except CNGS are synthetic.
use this_physics::{
    Request, Session, State,
    field::Mode,
    material::Material,
    opera::{Campaign, problem},
    quantum::{Axis, Spin},
    relativity::Separation,
};
const STEPS: u64 = 1_000_000;
fn main() -> Result<(), String> {
    let mut session = Session::default();
    let spin = Spin {
        bloch: [0.6, 0., 0.8],
        axis: Axis::Z,
        angle: 2.,
    };
    for state in [
        State::Spin(spin),
        State::Spin(Spin {
            axis: Axis::Y,
            ..spin
        }),
        State::Clock(Separation { ct: 5., x: 3. }),
        State::Orbit { compactness: 0.1 },
        State::Optics(Material {
            source: 71,
            revision: 1,
            density_per_m3: [3e25, 3e25],
            alpha_over_epsilon0_m3: [1e-27, 1e-27],
            band_nm: [450., 650.],
            wavelength_nm: 500.,
            transparent_isotropic: true,
        }),
        State::Field(Mode::Scalar { k: 1, mass: 2. }),
        State::Field(Mode::Tensor {
            k: 1,
            occupation: 1,
        }),
    ] {
        let r = Request {
            state,
            tolerance: 1e-4,
            max_cost: 4096,
        };
        let receipt = r.solve(&mut session, STEPS)?;
        assert!(receipt.verify(r, STEPS));
        let p = receipt.prediction().ok_or("missing numerical prediction")?;
        println!(
            "{r:?}\n{p:?}\n{:?} {:?}\n",
            receipt.report().conclusion,
            receipt.report().work
        );
    }
    for campaign in [Campaign::Initial, Campaign::Revised] {
        let input = problem(campaign);
        let report = session.solve(&input, STEPS)?;
        assert!(report.verify(&input, STEPS));
        let plan = report.plan.as_ref().ok_or("missing local hypothesis")?;
        println!(
            "{campaign:?} {:?}\n{:?}\npreferred {:?} cost {} optimal {}\n{:?}\n",
            input.observations,
            report.conclusion,
            plan.selected,
            plan.cost,
            plan.optimal,
            report.work
        );
    }
    Ok(())
}
