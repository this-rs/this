//! Bounded physics host for This. The native solver chooses a method.
//! The numerical prediction is conditional on that method and its domain.
//! No empirical observation becomes a theorem of physics.
#![forbid(unsafe_code)]
pub mod diagnosis;
pub mod field;
pub mod material;
pub mod opera;
pub mod path;
pub mod quantum;
pub mod registry;
pub mod relativity;
pub mod transfer;

use registry::{Bounds, Contract, Law, Observable, VERSION, catalogue};
pub use this_inert_generator::descent::composition::{Conclusion, Session};
use this_inert_generator::descent::composition::{Part, Port, Problem, Report, Variant};
pub use this_inert_generator::resolve::Limits;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Spin(quantum::Spin),
    Clock(relativity::Separation),
    Orbit { compactness: f64 },
    Optics(material::Material),
    Field(field::Mode),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Request {
    pub state: State,
    /// Absolute, in the unit of Contract::observable.
    pub tolerance: f64,
    /// Work units for the kernel, distinct from solver steps.
    pub max_cost: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Block {
    Domain,
    InputUncertainty,
    Approximation,
    Cost,
}

#[derive(Clone, Debug)]
pub struct Candidate {
    pub contract: Contract,
    pub admissible: Result<Bounds, Block>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prediction {
    pub law: Law,
    pub value: f64,
    pub observable: Observable,
    pub bounds: Bounds,
}

/// Snapshot owned by the caller. Reuse a Session for incremental solves.
pub struct Receipt {
    request: Request,
    report: Report,
    candidates: Vec<Candidate>,
    prediction: Option<Prediction>,
}

impl Receipt {
    pub fn request(&self) -> Request {
        self.request
    }
    pub fn report(&self) -> &Report {
        &self.report
    }
    pub fn candidates(&self) -> &[Candidate] {
        &self.candidates
    }
    pub fn prediction(&self) -> Option<Prediction> {
        self.prediction
    }

    /// Separate, explicitly budgeted cold audit. Reconstruct the entire
    /// request (including material source), native proof and numerical value.
    pub fn verify(&self, request: Request, steps: u64) -> bool {
        let Ok((problem, candidates)) = request.compile() else {
            return false;
        };
        self.report.verify(&problem, steps)
            && execute(request, &candidates, &self.report).is_ok_and(|p| p == self.prediction)
    }
}

impl Request {
    fn assess(self, c: Contract) -> Candidate {
        let admissible = match c.law.bounds(self.state) {
            None => Err(Block::Domain),
            Some(b) if b.input > self.tolerance => Err(Block::InputUncertainty),
            Some(b) if b.total() > self.tolerance => Err(Block::Approximation),
            Some(_) if c.cost > self.max_cost => Err(Block::Cost),
            Some(b) => Ok(b),
        };
        Candidate {
            contract: c,
            admissible,
        }
    }

    /// Bitwise input identity, not a rounded display label. Bounded by
    /// construction (at most seven sample floats and two source IDs).
    fn key(self) -> String {
        let mut key = format!("{:x}/{}", self.tolerance.to_bits(), self.max_cost);
        let values = match self.state {
            State::Spin(s) => {
                key.push_str(&format!("/{:?}", s.axis));
                let [x, y, z] = s.bloch;
                vec![x, y, z, s.angle]
            }
            State::Clock(s) => vec![s.ct, s.x],
            State::Orbit { compactness } => vec![compactness],
            State::Optics(m) => {
                key.push_str(&format!(
                    "/{}/{}/{}",
                    m.source, m.revision, m.transparent_isotropic
                ));
                let [a, b] = m.alpha_over_epsilon0_m3;
                let [p, q] = m.density_per_m3;
                let [l, h] = m.band_nm;
                vec![a, b, p, q, l, h, m.wavelength_nm]
            }
            State::Field(field::Mode::Scalar { k, mass }) => vec![k.into(), mass],
            State::Field(field::Mode::Tensor { k, occupation }) => {
                vec![k.into(), occupation.into()]
            }
        };
        for v in values {
            key.push_str(&format!("/{:x}", v.to_bits()));
        }
        key
    }

    fn compile(self) -> Result<(Problem, Vec<Candidate>), String> {
        if !self.tolerance.is_finite() || self.tolerance < 0. {
            return Err("invalid absolute tolerance".into());
        }
        let candidates: Vec<_> = catalogue()
            .filter(|c| c.law.applies(self.state))
            .map(|c| self.assess(c))
            .collect();
        let c = candidates.first().ok_or("no registered law")?.contract;
        let mut problem = Problem {
            id: "physics".into(),
            revision: VERSION,
            target: 1,
            ..Problem::default()
        };
        let mut variants = Vec::new();
        for (i, candidate) in candidates.iter().enumerate() {
            let spec = candidate.contract;
            if (spec.input, spec.intermediate, spec.observable)
                != (c.input, c.intermediate, c.observable)
            {
                return Err("incompatible law ports".into());
            }
            if candidate.admissible.is_err() {
                problem.forbidden.push(vec![(1, i)]);
            }
            let label = format!("{:?}", spec.law);
            variants.push(Variant {
                tool: label.clone(),
                value: label,
                cost: spec.cost,
            });
        }
        let source = Part {
            id: "given".into(),
            revision: match self.state {
                State::Optics(m) => m.revision,
                _ => VERSION,
            },
            scale: 0,
            kind: c.input.into(),
            inputs: Default::default(),
            options: vec![Variant {
                tool: "given".into(),
                value: self.key(),
                cost: 0,
            }],
        };
        let transform = Part {
            id: "model".into(),
            revision: VERSION,
            scale: 1,
            kind: c.intermediate.into(),
            inputs: [(
                "state".into(),
                Port {
                    part: 0,
                    kind: c.input.into(),
                },
            )]
            .into(),
            options: variants,
        };
        let readout = Part {
            id: "readout".into(),
            revision: VERSION,
            scale: 2,
            kind: c.observable.port().into(),
            inputs: [(
                "result".into(),
                Port {
                    part: 1,
                    kind: c.intermediate.into(),
                },
            )]
            .into(),
            options: vec![Variant {
                tool: c.observable.port().into(),
                value: c.observable.port().into(),
                cost: 0,
            }],
        };
        problem.parts = vec![source, transform, readout];
        Ok((problem, candidates))
    }

    /// A single native budget covers selection and projection. Only a
    /// certified optimum with a settled projection may run the kernel.
    pub fn solve(self, session: &mut Session, steps: u64) -> Result<Receipt, String> {
        let (problem, candidates) = self.compile()?;
        let report = session.solve(&problem, steps)?;
        let prediction = execute(self, &candidates, &report)?;
        Ok(Receipt {
            request: self,
            report,
            candidates,
            prediction,
        })
    }
}

fn execute(
    request: Request,
    candidates: &[Candidate],
    report: &Report,
) -> Result<Option<Prediction>, String> {
    let Some(plan) = &report.plan else {
        return Ok(None);
    };
    if !plan.optimal
        || matches!(
            report.conclusion,
            Conclusion::Impossible | Conclusion::Unknown
        )
    {
        return Ok(None);
    }
    let choice = &candidates[plan.selected[1]];
    let bounds = choice.admissible.map_err(|_| "ineligible method")?;
    let law = choice.contract.law;
    let value = law
        .predict(request.state)
        .filter(|v| v.is_finite())
        .ok_or("numerical invariant failed")?;
    Ok(Some(Prediction {
        law,
        value,
        observable: choice.contract.observable,
        bounds,
    }))
}
