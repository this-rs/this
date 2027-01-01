//! Localize disjoint intervals without declaring which premise is false.
//! A reference is another calculation of the same model. A measurement
//! is an external reading. Source IDs must resolve in the caller's archive.
use crate::{Receipt, registry::Observable};
use this_inert_generator::resolve::{Answer, Limits, Query, Rule, Theory};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Datum {
    pub source: u64,
    pub revision: u64,
    pub observable: Observable,
    pub value: f64,
    /// Absolute half-width at a caller-declared coverage, not a probability.
    pub radius: f64,
}

impl Datum {
    fn valid(self, observable: Observable) -> bool {
        self.observable == observable
            && self.source != 0
            && self.revision != 0
            && self.value.abs() <= 1e12
            && (0.0..=1e12).contains(&self.radius)
    }
}

/// A separate inquiry with its own explicit limits. Revisions and premise
/// labels are kept with the conflict core and candidate repairs.
pub struct Diagnosis<'a> {
    pub receipt: &'a Receipt,
    pub reference: Datum,
    pub measurement: Datum,
    pub theory: Theory,
    pub answer: Answer,
}

impl Receipt {
    pub fn diagnose(
        &self,
        reference: Datum,
        measurement: Datum,
        limits: Limits,
    ) -> Result<Diagnosis<'_>, String> {
        let p = self.prediction().ok_or("no settled prediction")?;
        if !reference.valid(p.observable)
            || !measurement.valid(p.observable)
            || reference.source == measurement.source
        {
            return Err("invalid or indistinguishable sources, units or intervals".into());
        }
        let mut theory = Theory::new();
        // Keep even equal gap patterns distinct after a revision.
        for (role, d) in [("oracle", reference), ("reading", measurement)] {
            // The native claim name limit is 64 characters.
            for name in [
                format!("{role}_source_{:x}_{:x}", d.source, d.revision),
                format!(
                    "{role}_data_{:x}_{:x}",
                    d.value.to_bits(),
                    d.radius.to_bits()
                ),
            ] {
                let id = theory.claim(&name)?;
                theory.known(id)?;
            }
        }
        let method = theory.claim(&format!("method_{}_{:?}", p.observable.port(), p.law))?;
        theory.known(method)?;
        for (i, key) in self.request().key().split('/').enumerate() {
            let input = theory.claim(&format!("input_{i}_{key}"))?;
            theory.known(input)?;
        }
        let output = theory.claim(&format!(
            "prediction_{:x}_{:x}",
            p.value.to_bits(),
            p.bounds.total().to_bits()
        ))?;
        theory.known(output)?;
        let model = theory.claim("local_model_applies")?;
        let numerical = theory.claim("approximation_within_bounds")?;
        let oracle = theory.claim("reference_within_bounds")?;
        let calibrated = theory.claim("measurement_calibrated")?;
        for premise in [model, numerical, oracle, calibrated] {
            theory.assume(premise, 1)?;
        }
        // Report a conflict only for a strict gap, with a roundoff guard.
        let disjoint = |x: f64, dx: f64, y: f64, dy: f64| {
            let margin = 8. * f64::EPSILON * (x.abs() + y.abs() + dx + dy);
            (x - y).abs() > dx + dy + margin
        };
        if disjoint(p.value, p.bounds.total(), reference.value, reference.radius) {
            theory.rule(Rule::never([numerical, oracle]).named("numerical_reference_gap"))?;
        }
        if disjoint(
            p.value,
            p.bounds.total(),
            measurement.value,
            measurement.radius,
        ) {
            theory.rule(
                Rule::never([numerical, model, calibrated]).named("prediction_measurement_gap"),
            )?;
        }
        if disjoint(
            reference.value,
            reference.radius,
            measurement.value,
            measurement.radius,
        ) {
            theory.rule(
                Rule::never([oracle, model, calibrated]).named("reference_measurement_gap"),
            )?;
        }
        let answer = theory.resolve(
            &Query {
                repairs: 8,
                consequences: false,
                ..Query::default()
            },
            limits,
        );
        Ok(Diagnosis {
            receipt: self,
            reference,
            measurement,
            theory,
            answer,
        })
    }
}
