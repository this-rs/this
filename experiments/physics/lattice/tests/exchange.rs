//! One stationary packet and a thermostat's heat ledger, both in joules.
use sha2::{Digest, Sha256};
use std::{any::Any, fmt::Write, rc::Rc};
use this_3d_json::Value;
use this_3d_lattice::{
    Banks, Config, Error, Figures, Law, LinkSpec, Network, Quantity, Scheme, Side, SideState, View,
};
use this_physics::{
    path::{Contact, PathReceipt, Power, ThermalPath},
    transfer::{Bank, Budget},
};

const DT: f64 = 0.25;
const ENERGY: &str = "energy";
struct Account(&'static str, f64);
struct DropCredit;

fn joules(state: &SideState) -> f64 {
    *state.downcast_ref::<f64>().unwrap()
}

fn figures(j: f64) -> Figures {
    vec![(ENERGY.into(), vec![j])]
}

impl Side for Account {
    fn id(&self) -> &str {
        self.0
    }
    fn observes(&self) -> &str {
        ENERGY
    }
    fn period(&self) -> f64 {
        DT
    }
    fn exchanges(&self) -> Vec<(String, usize)> {
        vec![(ENERGY.into(), 1)]
    }
    fn resolution(&self) -> Vec<(String, f64)> {
        vec![]
    }
    fn identity(&self) -> String {
        format!("account/1/{:x}", self.1.to_bits())
    }
    fn initial(&mut self) -> SideState {
        Rc::new(self.1)
    }
    fn view(&mut self, state: &SideState, _: Option<&dyn Any>) -> View {
        state.clone()
    }
    fn advance(
        &mut self,
        state: &SideState,
        received: &Banks,
        given: Option<&dyn Any>,
    ) -> Result<SideState, Error> {
        if given.is_some_and(|x| x.is::<DropCredit>()) {
            return Ok(state.clone());
        }
        Ok(Rc::new(joules(state) + received.get(ENERGY)[0]))
    }
    fn amounts(&mut self, state: &SideState) -> Option<(Figures, Figures)> {
        Some((figures(joules(state)), figures(0.)))
    }
    fn encode(&mut self, state: &SideState) -> Value {
        Value::Number(joules(state))
    }
    fn decode(&mut self, saved: &Value) -> Result<SideState, Error> {
        match saved {
            Value::Number(j) if j.is_finite() && *j >= 0. => Ok(Rc::new(*j)),
            _ => Err(Error("invalid energy".into())),
        }
    }
}

struct Heat {
    joules: f64,
    identity: String,
}

impl Heat {
    // Network signatures include the law ID (at most 96 characters).
    // Bind the ordered read set even when a revision preserves the flow.
    fn verified(path: &ThermalPath, receipt: &PathReceipt, steps: u64) -> Self {
        assert!(receipt.verify(path, steps));
        assert_eq!(path.seconds, DT);
        let joules = receipt.heat_j();
        let mut key = Sha256::new();
        for x in [
            joules,
            path.seconds,
            path.tolerance_w,
            path.inlet.watts,
            path.inlet.radius_w,
        ] {
            key.update(x.to_le_bytes());
        }
        for contact in &path.stages {
            key.update(contact.id.to_le_bytes());
            key.update(contact.revision.to_le_bytes());
            key.update(contact.density.to_le_bytes());
            for x in contact.ntu {
                key.update(x.to_le_bytes());
            }
        }
        let mut identity = String::from("heat/2/");
        for byte in key.finalize() {
            write!(&mut identity, "{byte:02x}").unwrap();
        }
        Self { joules, identity }
    }
}

impl Law for Heat {
    fn id(&self) -> String {
        self.identity.clone()
    }
    fn reads(&self) -> [String; 2] {
        [ENERGY.into(), ENERGY.into()]
    }
    fn exchange(
        &self,
        packet: &View,
        _: &View,
        dt: f64,
        source: &mut Banks,
        bath: &mut Banks,
        time: f64,
    ) -> Result<Figures, Error> {
        if time != 0. || dt != DT || !(0.0..=joules(packet)).contains(&self.joules) {
            return Err(Error("receipt outside its window or energy range".into()));
        }
        // The path already integrated power over this window.
        source.bank(ENERGY)[0] -= self.joules;
        bath.bank(ENERGY)[0] += self.joules;
        Ok(figures(self.joules))
    }
}

fn network(path: &ThermalPath, receipt: &PathReceipt, steps: u64) -> Network {
    let heat = Heat::verified(path, receipt, steps);
    let input = path.inlet.watts * path.seconds;
    Network::new(Config {
        dt: DT,
        scheme: Scheme::Explicit,
        quantities: vec![Quantity {
            name: ENERGY.into(),
            unit: "J".into(),
            components: 1,
        }],
        sides: vec![
            Box::new(Account("packet", input)),
            Box::new(Account("bath", 0.)),
        ],
        links: vec![LinkSpec {
            between: ["packet".into(), "bath".into()],
            quantities: vec![ENERGY.into()],
            law: Box::new(heat),
            after: None,
        }],
    })
    .unwrap()
}

#[test]
fn publish_one_verified_heat_exchange_or_neither_account() {
    let stage = |id, density, u| Contact {
        id,
        revision: 1,
        density,
        ntu: [u; 2],
    };
    let path = ThermalPath {
        stages: vec![stage(1, 4, 0.01), stage(2, 8, 0.02)],
        inlet: Power {
            watts: 1.,
            radius_w: 0.,
        },
        seconds: DT,
        tolerance_w: 1e-8,
    };
    let budget = Budget {
        total: 2_000_000,
        kernels: 40,
    };
    let r = path.advance(&mut Bank::default(), budget).unwrap();
    assert!(r.verify(&path, budget.total));
    let heat = r.heat_j();
    let input = path.inlet.watts * path.seconds;
    assert!(r.error_j() <= path.tolerance_w * DT);
    assert!((heat - input * (1. - (-0.2_f64).exp())).abs() <= r.error_j());
    let mut net = network(&path, &r, budget.total);

    // Both sides stage a step, but the bath loses its credit. The network
    // must detect the local imbalance and leave even the clock unchanged.
    let before = net.checkpoint("exchange/1");
    let err = net.advance(0., &[("bath", &DropCredit)], 1).unwrap_err();
    assert!(err.0.contains("account of bath does not close"));
    assert_eq!(net.checkpoint("exchange/1"), before);

    let receipt = net.advance(0., &[], 1).unwrap();
    assert_eq!(net.time(), DT);
    assert_eq!(receipt.passed, vec![figures(heat)]);
    assert_eq!(receipt.residual.len(), 2);
    for row in &receipt.residual {
        assert!(row.as_ref().unwrap()[0].1[0].abs() < 1e-15);
    }
    let packet = joules(&net.peek("packet").unwrap());
    let bath = joules(&net.peek("bath").unwrap());
    assert!(packet < input && bath > 0.);
    assert_eq!(packet, input - heat);
    assert_eq!(bath, heat);
    assert!((packet + bath - input).abs() < 1e-15);
    assert!((packet - r.outlet().watts * DT).abs() < 1e-15);

    let after = net.checkpoint("exchange/1");
    assert!(
        net.advance(0., &[], 1)
            .unwrap_err()
            .0
            .contains("stale tick")
    );
    assert!(net.advance(1., &[], 1).is_err());
    assert_eq!(net.checkpoint("exchange/1"), after);
    // A revision can preserve the measured joules without authorizing
    // a checkpoint produced against the earlier inputs.
    let mut revised = path.clone();
    revised.stages[0].revision += 1;
    let next = revised.advance(&mut Bank::default(), budget).unwrap();
    assert_eq!(next.heat_j(), heat);
    let mut other = network(&revised, &next, budget.total);
    let unchanged = other.checkpoint("exchange/1");
    assert!(other.restore(&after, "exchange/1").is_err());
    assert_eq!(other.checkpoint("exchange/1"), unchanged);

    net.restore(&before, "exchange/1").unwrap();
    assert_eq!(net.advance(0., &[], 1).unwrap(), receipt);
    assert_eq!(net.checkpoint("exchange/1"), after);
}
