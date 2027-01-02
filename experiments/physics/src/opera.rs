//! Historical CNGS replay. Positive Δt = TOF(c) − TOF(ν) denotes an apparent advance.
//! Zero approximates relativistic flight at this resolution. The second template
//! reuses the initial point estimate to ask if an effect of that size repeats.
//! It is fitted to the first sample, so matching that sample is no validation.

use this_inert_generator::{
    descent::composition::{Observation, Part, Port, Probe, Problem, Variant},
    resolve::graph::Standing,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Campaign {
    Initial,
    Revised,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    Opera2011,
    Opera2012,
    Lvd2012,
    LvdRecalibrated,
}

impl Reading {
    /// Source, signed advance, statistical and systematic uncertainties in ns.
    /// Both LVD entries describe the same 48 events with opposite sign convention
    /// to OPERA. The last row uses the revised CERN delay.
    fn data(self) -> (&'static str, f64, f64, f64) {
        match self {
            Self::Opera2011 => ("1109.4897v1 conclusions", 60.7, 6.9, 7.4),
            Self::Opera2012 => ("1212.1276v2 eq.5.2", 0.6, 0.4, 3.0),
            Self::Lvd2012 => ("1208.1392v2 eq.6", -0.9, 0.6, 3.2),
            Self::LvdRecalibrated => ("1208.1392v2 note added in proof", -(-0.3), 0.6, 3.2),
        }
    }

    pub fn advance_ns(self) -> f64 {
        self.data().1
    }

    /// Signed diagnostic with uncorrelated contributions within this reading.
    /// No assumption of independence across experiments, no joint significance.
    pub fn residual_to_zero(self) -> f64 {
        self.residual(0.)
    }

    fn residual(self, prediction_ns: f64) -> f64 {
        let (_, advance, stat, syst) = self.data();
        (advance - prediction_ns) / stat.hypot(syst)
    }

    fn observation(self) -> Observation {
        let (source, advance, stat, syst) = self.data();
        let part = usize::from(self != Self::Opera2011);
        Observation {
            id: format!("{source} advance={advance} stat={stat} syst={syst} ns"),
            revision: 1,
            standing: Standing::Assumed(1),
            rejects: predictions()
                .into_iter()
                .enumerate()
                .filter(|&(_, ns)| self.residual(ns).abs() > 3.0)
                .map(|(index, _)| (part, index))
                .collect(),
        }
    }
}

fn predictions() -> [f64; 2] {
    [0.0, Reading::Opera2011.advance_ns()]
}

fn variant(tool: &str, value: String) -> Variant {
    Variant {
        tool: tool.into(),
        value,
        cost: 1,
    }
}

/// The hard constraints only define three local explanatory patterns.
/// A discrepancy beyond three combined uncertainty units adds one ranking
/// penalty by convention. Even an optimal plan cannot establish a cause.
/// The archived LVD estimate is superseded, never counted a second time.
pub fn problem(campaign: Campaign) -> Problem {
    use Reading::*;

    let kind = "advance_ns";
    let mut parts: Vec<_> = ["original", "repeat"]
        .into_iter()
        .map(|id| Part {
            id: id.into(),
            revision: 1,
            scale: 0,
            kind: kind.into(),
            inputs: Default::default(),
            options: predictions()
                .map(|ns| variant("predict", ns.to_string()))
                .into(),
        })
        .collect();
    let target = parts.len();
    let patterns = [
        ("near_zero", [0, 0]),
        ("persistent_advance", [1, 1]),
        ("initial_timing_offset", [1, 0]),
    ];
    let mut forbidden = Vec::new();
    for (index, (_, expected)) in patterns.iter().enumerate() {
        for (part, &pick) in expected.iter().enumerate() {
            forbidden.push(vec![(target, index), (part, 1 - pick)]);
        }
    }
    parts.push(Part {
        id: "cngs".into(),
        revision: 1,
        scale: 1,
        kind: "local_hypothesis".into(),
        inputs: parts
            .iter()
            .enumerate()
            .map(|(part, p)| {
                (
                    p.id.clone(),
                    Port {
                        part,
                        kind: p.kind.clone(),
                    },
                )
            })
            .collect(),
        options: patterns
            .map(|(label, _)| variant("explain", label.into()))
            .into(),
    });

    let mut observations = vec![Opera2011.observation()];
    let mut probes = vec![];
    match campaign {
        Campaign::Initial => {
            for (id, cost, audit) in [
                ("repeat_with_another_detector", 1, false),
                ("audit_clock_and_repeat_with_another_detector", 2, true),
            ] {
                probes.push(Probe {
                    id: id.into(),
                    cost,
                    outcomes: patterns
                        .map(|(label, [original, repeat])| {
                            let mut outcome = format!("repeat_ns={}", predictions()[repeat]);
                            if audit {
                                outcome.push_str(if original != repeat {
                                    " offset"
                                } else {
                                    " nominal"
                                });
                            }
                            (label.into(), outcome)
                        })
                        .into(),
                });
            }
        }
        Campaign::Revised => {
            observations.extend([Opera2012.observation(), LvdRecalibrated.observation()])
        }
    }
    Problem {
        id: "opera".into(),
        revision: if campaign == Campaign::Initial { 1 } else { 2 },
        parts,
        forbidden,
        observations,
        target,
        probes,
    }
}
