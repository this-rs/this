//! Supplementary 3-4-5 clock control outside the frozen comparison.
//! One metre of discrepancy can come from approximation or a persistent
//! sensor offset. Repeat at tighter tolerance with the same sensor.
//! Discrete signatures are conditional on this rig, never universal causes.
use super::{
    Check, Kind, Monitor, Policy, Reference, SLICE, Session, State, Suite, key, request, stamp,
};
use serde_json::json;
use this_inert_generator::descent::instrument::{Inquiry, Test};
use this_inert_generator::resolve::Status;
use this_physics::{Limits, Request, diagnosis::Datum, registry::Law, relativity::Separation};

// Positive integer root of ct² - x². Independent of the boost implementation.
const ORACLE_MM: i64 = (5_000_i64.pow(2) - 3_000_i64.pow(2)).isqrt();

fn witness(m: &mut Monitor, coarse: bool, sensor_offset: bool) -> Result<(), String> {
    let sensor = Datum {
        source: 2,
        revision: 1,
        observable: this_physics::registry::Observable::ProperLengthMetres,
        value: if sensor_offset { 5. } else { 4. },
        radius: 0.,
    };
    let reference = Datum {
        source: 1,
        value: ORACLE_MM as f64 / 1000.,
        ..sensor
    };
    // Two external producers, each with a separate cold audit and QUICK
    // consistency inquiry. A large certified error need not be a conflict.
    let predict = |law, tolerance, bound_mm: u32| -> Result<i64, String> {
        let q = Request {
            state: State::Clock(Separation { ct: 5., x: 3. }),
            tolerance,
            max_cost: 4,
        };
        let r = q.solve(&mut Session::default(), SLICE)?;
        let p = r.prediction().ok_or("unsettled clock")?;
        let d = r.diagnose(reference, sensor, Limits::QUICK)?;
        let expected = if sensor_offset {
            Status::Conflict
        } else {
            Status::Consistent
        };
        if !d.verify(q, reference, sensor, SLICE, Limits::QUICK)
            || d.answer.status() != expected
            || p.law != law
            || p.bounds.total() * 1000. + 0.5 > f64::from(bound_mm)
        {
            return Err("unverified clock or invalid uncertainty".into());
        }
        Ok((p.value * 1000.).round() as i64)
    };
    // Exact real bounds: beta² ct + 5e-12 m and 5e-12 m. Enclose
    // rounding to the millimetre in both reported widths.
    let loose = predict(Law::Galilean, 2., 1801)?;
    let tight = predict(Law::Lorentz, 1e-10, 1)?;
    let bias = (sensor.value * 1000.).round() as i64 - ORACLE_MM;
    let initial = if coarse { loose } else { tight };
    let input = json!([loose, tight, initial + bias, tight + bias]);
    let suite = Suite {
        id: "clock",
        validity: "ct=5 m, x=3 m, paired trials, same offset of 0 or +1 m",
        checks: [
            ("galilean", 1801),
            ("lorentz", 1),
            ("initial-code", 0),
            ("refined-code", 0),
        ]
        .into_iter()
        .map(|(id, uncertainty)| Check {
            id,
            uncertainty,
            unit: "mm",
            operator: id,
            cost: 1,
            kind: if uncertainty == 0 {
                Kind::Measured
            } else {
                Kind::Estimated
            },
        })
        .collect(),
        fixtures: vec![],
        measure: |input, i| input[i].as_i64().ok_or_else(|| "missing code".into()),
    };
    suite.bind(m)?;
    let obj = key("paired-clock");
    m.publish(stamp(obj.clone(), 100), suite.id.into(), input)?;
    for i in 0..2 {
        let spec = suite.spec(i);
        let q = request(spec.key);
        let rid = m.observe(&obj, q.clone())?;
        let reference = Reference {
            source: key("pythagorean"),
            origin: m.origin(&obj.id).unwrap().clone(),
            request: q,
            output: spec.output,
            interval: [ORACLE_MM; 2],
        };
        if !m.verify(rid, 1) || !m.challenge(rid, reference)? {
            return Err("clock outside certified interval".into());
        }
    }

    // Signatures concern the displayed integer codes. No interval of
    // underlying proper length is promoted to an exact measurement.
    let test = |i, predictions| Test {
        request: request(suite.spec(i).key),
        predictions,
    };
    let id = m.diagnose(
        &obj,
        Inquiry {
            objective: key("clock-offset"),
            causes: ["tight", "coarse", "tight+offset", "coarse+offset"]
                .map(String::from)
                .into(),
            tests: vec![
                test(2, vec![4000, 5000, 5000, 6000]),
                test(3, vec![4000, 4000, 5000, 5000]),
            ],
            policy: Policy::Adaptive,
            lambda: 1,
            units: 2,
            slice: SLICE,
            steps: 4 * SLICE,
        },
    )?;
    let j = m.replay(id)?;
    if j.live(0) != Some([usize::from(coarse) + 2 * usize::from(sensor_offset)].as_slice()) {
        return Err("paired evidence unresolved".into());
    }
    Ok(())
}

pub fn run(m: &mut Monitor) -> Result<(), String> {
    witness(m, true, false)
}

#[test]
fn the_same_initial_code_can_hide_a_sensor_offset() -> Result<(), String> {
    for (coarse, bias) in [(true, false), (false, true)] {
        let mut m = Monitor::new(vec![], 6, 6 * SLICE)?;
        witness(&mut m, coarse, bias)?;
        assert_eq!(m.remaining(), (2, 2 * SLICE));
        assert_eq!(m.replay(0)?.rounds().count(), 2);
        assert!((0..4).all(|i| m.verify(i, 1)));
    }
    Ok(())
}
