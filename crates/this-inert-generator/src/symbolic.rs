//! Exact, bounded synthesis. A certificate proves only its declared predicate.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndpointSpec {
    pub start: i32,
    pub end: i32,
    pub start_velocity: i32,
    pub end_velocity: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cubic {
    /// Coefficients in ascending powers of t.
    pub coefficients: [i64; 4],
}

/// Eliminate the value and derivative constraints at t=0, then solve the
/// remaining two-by-two linear system at t=1 over the integers.
pub fn synthesize_cubic(spec: EndpointSpec) -> Cubic {
    let a = i64::from(spec.start);
    let b = i64::from(spec.start_velocity);
    let delta = i64::from(spec.end) - a - b;
    let rate = i64::from(spec.end_velocity) - b;
    Cubic {
        coefficients: [a, b, 3 * delta - rate, rate - 2 * delta],
    }
}

pub fn verify_cubic(spec: EndpointSpec, candidate: Cubic) -> bool {
    let [a, b, c, d] = candidate.coefficients.map(i128::from);
    [a, a + b + c + d, b, b + 2 * c + 3 * d]
        == [
            i128::from(spec.start),
            i128::from(spec.end),
            i128::from(spec.start_velocity),
            i128::from(spec.end_velocity),
        ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymmetryCounterexample {
    /// Q(z)=z^4+quadratic*z^2+constant, z=4(s-1/2).
    pub quadratic: i64,
    pub constant: i64,
    /// Exact Gaussian-integer root in the z coordinate.
    pub root: [i32; 2],
}

/// Bounded enumeration of paired factors (z²-r²)(z²-conj(r)²).
/// This tests the implication from symmetry alone, NOT a property of xi or zeta.
pub fn search_symmetry_counterexample() -> Option<SymmetryCounterexample> {
    (1..=4)
        .flat_map(|x| (1..=4).map(move |y| [x, y]))
        .find_map(|root| {
            let [x, y] = root.map(i64::from);
            let candidate = SymmetryCounterexample {
                quadratic: -2 * (x * x - y * y),
                constant: (x * x + y * y).pow(2),
                root,
            };
            verify_symmetry_counterexample(candidate).then_some(candidate)
        })
}

pub fn verify_symmetry_counterexample(c: SymmetryCounterexample) -> bool {
    let [x, y] = c.root.map(i128::from);
    // Strict critical strip in s, off the center line, nonreal.
    if x == 0 || x.abs() >= 2 || y == 0 {
        return false;
    }
    // Real coefficients and even powers prove the two symmetries; evaluate
    // directly by complex integer arithmetic, independently of construction.
    let re = x * x - y * y;
    let im = 2 * x * y;
    let b = i128::from(c.quadratic);
    re * re - im * im + b * re + i128::from(c.constant) == 0 && 2 * re * im + b * im == 0
}

/// Deliberately separate proof of an equality from a refutation of an implication.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "claim", rename_all = "snake_case", deny_unknown_fields)]
pub enum Claim {
    CubicEndpoints { spec: EndpointSpec },
    SymmetryAloneForcesCriticalLine,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Certificate {
    ExactEndpointEqualities { cubic: Cubic },
    ExactCounterexample { polynomial: SymmetryCounterexample },
}

/// Checked on generation and on re-read. The version pins the semantics,
/// not permissions or an identity; binding storage to an owner is a host job.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MathReceipt {
    pub version: u8,
    pub claim: Claim,
    pub certificate: Certificate,
}

impl MathReceipt {
    pub fn generate(claim: Claim) -> Option<Self> {
        let certificate = match claim {
            Claim::CubicEndpoints { spec } => Certificate::ExactEndpointEqualities {
                cubic: synthesize_cubic(spec),
            },
            Claim::SymmetryAloneForcesCriticalLine => Certificate::ExactCounterexample {
                polynomial: search_symmetry_counterexample()?,
            },
        };
        let receipt = Self {
            version: 1,
            claim,
            certificate,
        };
        receipt.verify().then_some(receipt)
    }

    pub fn verify(&self) -> bool {
        self.version == 1
            && match (self.claim, self.certificate) {
                (
                    Claim::CubicEndpoints { spec },
                    Certificate::ExactEndpointEqualities { cubic },
                ) => verify_cubic(spec, cubic),
                (
                    Claim::SymmetryAloneForcesCriticalLine,
                    Certificate::ExactCounterexample { polynomial },
                ) => verify_symmetry_counterexample(polynomial),
                _ => false,
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replay_serialized_receipt_rejects_relabel_and_version_change() {
        let receipt = MathReceipt::generate(Claim::SymmetryAloneForcesCriticalLine).unwrap();
        let data = serde_json::to_vec(&receipt).unwrap();
        let replay: MathReceipt = serde_json::from_slice(&data).unwrap();
        assert_eq!(receipt, replay);
        assert!(replay.verify());
        let changed_version = MathReceipt {
            version: 2,
            ..replay
        };
        assert!(!changed_version.verify());
        let spec = EndpointSpec {
            start: 0,
            end: 1,
            start_velocity: 0,
            end_velocity: 0,
        };
        let mislabelled = MathReceipt {
            claim: Claim::CubicEndpoints { spec },
            ..replay
        };
        assert!(!mislabelled.verify());
        let cubic = MathReceipt::generate(Claim::CubicEndpoints { spec }).unwrap();
        assert!(cubic.verify());
        assert!(serde_json::from_str::<Claim>(r#"{"claim":"riemann_hypothesis"}"#).is_err());
    }

    #[test]
    fn solves_endpoints_and_refuses_mutations() {
        for s in [
            EndpointSpec {
                start: 0,
                end: 1,
                start_velocity: 0,
                end_velocity: 0,
            },
            EndpointSpec {
                start: -5,
                end: 8,
                start_velocity: 9,
                end_velocity: -11,
            },
            EndpointSpec {
                start: i32::MIN,
                end: i32::MAX,
                start_velocity: i32::MAX,
                end_velocity: i32::MIN,
            },
        ] {
            let p = synthesize_cubic(s);
            assert!(verify_cubic(s, p));
            for i in 0..4 {
                let mut mutant = p;
                mutant.coefficients[i] += 1;
                assert!(!verify_cubic(s, mutant));
            }
        }
        let s = EndpointSpec {
            start: 0,
            end: 1,
            start_velocity: 0,
            end_velocity: 0,
        };
        assert_eq!(synthesize_cubic(s).coefficients, [0, 0, 3, -2]);
        assert!(!verify_cubic(
            s,
            Cubic {
                coefficients: [i64::MAX; 4]
            }
        ));
    }

    #[test]
    fn finds_off_line_root_and_refuses_false_certificates() {
        let c = search_symmetry_counterexample().unwrap();
        assert_eq!(
            c,
            SymmetryCounterexample {
                quadratic: 0,
                constant: 4,
                root: [1, 1]
            }
        );
        assert!(verify_symmetry_counterexample(c));
        assert!(verify_symmetry_counterexample(SymmetryCounterexample {
            root: [-1, 1],
            ..c
        }));
        assert!(!verify_symmetry_counterexample(SymmetryCounterexample {
            constant: 5,
            ..c
        }));
        assert!(!verify_symmetry_counterexample(SymmetryCounterexample {
            root: [0, 1],
            ..c
        }));
        assert!(!verify_symmetry_counterexample(SymmetryCounterexample {
            root: [2, 1],
            ..c
        }));
    }
}
