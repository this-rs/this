//! Six paid probes. The availability proof can only come from the callback.
use super::*;
use this_inert_generator::descent::research::Refusal;

const UNITS: u32 = 6;

fn scoped(t: &Trial, w: World, credit: Option<&TransferCredit<'_>>) -> Result<Value, String> {
    let mut j = Journal::new(reference(t))?;
    let mut first_brain = true;
    for _ in 0..UNITS {
        j.step_scoped(credit, |index| {
            let (name, cut) = t.probe(index);
            let source = format!("synthetic/{name}/{cut}");
            match w.answer(name, cut, &mut first_brain) {
                Some(bit) => Ok(Sample {
                    source,
                    value: bit.to_string(),
                }),
                None if w.mode == Availability::Permanent => Err(Refusal::Factor(source)),
                None => Err(Refusal::Probe(source)),
            }
        })?
        .ok_or("short conditional plan")?;
    }
    trace(t, &j, UNITS)
}

pub fn run(root: &Path, learned: &TransferCredit<'_>) -> Result<(), String> {
    campaign(&root.join("conditional.jsonl"), |t| {
        let study = reference(t);
        let credit = learned.with_conditional_reserve(&study, "brain")?;
        batch(t, |w| {
            let local = play(t, w, None, UNITS)?;
            let compact = play(t, w, Some(&credit), UNITS)?;
            let scoped = scoped(t, w, Some(&credit))?;
            Ok(json!({"local":local,"compact":compact,"scoped":scoped}))
        })
    })
}

// For each of the 25 permanent worlds play both admissible receipts. The
// very same reserve is used even when the host can only refuse one probe.
pub fn dual(root: &Path, learned: &TransferCredit<'_>) -> Result<(), String> {
    campaign(&root.join("dual.jsonl"), |t| {
        let study = reference(t);
        let credit = learned.with_dual_reserve(&study, "brain")?;
        batch(t, |w| {
            let local = play(t, w, None, UNITS)?;
            let informed = scoped(t, w, None)?;
            let blind = play(t, w, Some(&credit), UNITS)?;
            let dual = scoped(t, w, Some(&credit))?;
            Ok(json!({"local":local,"informed":informed,"dual":dual,"blind":blind}))
        })
    })
}
