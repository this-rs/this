//! Exhaustive post-campaign stress test of the same Journal, not a sensor.
//! Only the observation callback sees the availability regime or hidden labels.
use super::*;

#[derive(Clone, Copy, PartialEq)]
enum Availability {
    Available,
    Permanent,
    Transient,
}

#[derive(Clone, Copy)]
struct World {
    mode: Availability,
    classes: [Option<usize>; 3],
}

fn worlds() -> impl Iterator<Item = World> {
    use Availability::*;
    [Available, Permanent, Transient]
        .into_iter()
        .flat_map(|mode| {
            let count = if mode == Permanent { 25 } else { 125 };
            (0..count).map(move |i| World {
                mode,
                classes: [
                    (mode != Permanent).then_some(i / 25),
                    Some(i / 5 % 5),
                    Some(i % 5),
                ],
            })
        })
}

fn axis(name: &str) -> usize {
    NAMES.iter().position(|&n| n == name).unwrap()
}

impl World {
    fn answer(self, name: &str, cut: usize, first_brain: &mut bool) -> Option<u8> {
        if name == "brain" && std::mem::take(first_brain) && self.mode == Availability::Transient {
            return None;
        }
        self.classes[axis(name)].map(|k| u8::from(k > cut))
    }
}

fn play(t: &Trial, w: World, credit: Option<&TransferCredit<'_>>) -> Result<Value, String> {
    let study = t.design(format!("boundary/1/{}", t.slug()), |d, k| {
        format!("cut/{d}/{k}")
    });
    let mut j = Journal::new(study)?;
    let mut first_brain = true;
    for _ in 0..6 {
        j.step_observed(credit, |index| {
            let (name, cut) = t.probe(index);
            let source = format!("synthetic/{name}/{cut}");
            match w.answer(name, cut, &mut first_brain) {
                Some(bit) => Ok(Sample {
                    source,
                    value: bit.to_string(),
                }),
                None => Err(source),
            }
        })?
        .ok_or("short plan")?;
    }
    if j.remaining() != (0, 0) || j.purchases().count() != 6 {
        return Err("unbalanced finite plan".into());
    }
    let mut plan = vec![];
    let mut answers = vec![];
    let (mut steps, mut checks) = (0, 0);
    for purchase in j.purchases() {
        let (name, cut) = t.probe(purchase.probe);
        plan.push(format!("{name}/{cut}"));
        answers.push(
            purchase
                .value
                .map(str::parse::<u8>)
                .transpose()
                .map_err(err)?,
        );
        steps += purchase.steps;
        checks += purchase.checks;
    }
    let live = NAMES.map(|d| {
        let f = t.domains.iter().position(|&name| name == d).unwrap();
        j.live(f).unwrap()
    });
    Ok(json!({"plan":plan,"answers":answers,"live":live,
        "steps":steps,"checks":checks,"journal":hash(&j.checkpoint()?)}))
}

// A worker owns one order, with fresh journals for every arm and world.
// Joining in catalog order makes the proof digest independent of scheduling.
pub fn run(
    root: &Path,
    allocation: &TransferCredit<'_>,
    learned: &TransferCredit<'_>,
) -> Result<(), String> {
    let rows = std::thread::scope(|scope| {
        let workers = (0..6)
            .map(|id| {
                scope.spawn(move || -> Result<String, String> {
                    let rotation = id / 2;
                    let reverse = id % 2 == 1;
                    let t = Trial::target("adaptive", rotation, reverse);
                    let mut lines = String::new();
                    for w in worlds() {
                        let scenario = match w.mode {
                            Availability::Available => "available",
                            Availability::Permanent => "permanent",
                            Availability::Transient => "transient",
                        };
                        let local = play(&t, w, None)?;
                        let allocated = play(&t, w, Some(allocation))?;
                        let full = play(&t, w, Some(learned))?;
                        let row = json!({"scenario":scenario,"rotation":rotation,
                        "reverse":reverse,"classes":w.classes,
                        "local":local,"allocation":allocated,"learned":full});
                        lines.push_str(&row.to_string());
                        lines.push('\n');
                    }
                    Ok(lines)
                })
            })
            .collect::<Vec<_>>();
        let mut rows = String::new();
        for worker in workers {
            rows.push_str(&worker.join().map_err(|_| "finite worker failed")??);
        }
        Ok::<_, String>(rows)
    })?;
    fs::write(root.join("boundary.jsonl"), rows).map_err(err)
}

#[test]
fn refusal_consumes_only_the_first_brain_attempt() {
    let w = World {
        mode: Availability::Transient,
        classes: [Some(2), Some(4), Some(0)],
    };
    let mut first = true;
    assert_eq!(w.answer("3d", 3, &mut first), Some(1));
    assert_eq!(w.answer("brain", 1, &mut first), None);
    assert_eq!(w.answer("brain", 2, &mut first), Some(0));
    assert_eq!(w.answer("brain", 0, &mut first), Some(1));
    let unavailable = worlds()
        .find(|w| w.mode == Availability::Permanent)
        .unwrap();
    let mut first = true;
    assert_eq!(unavailable.answer("brain", 1, &mut first), None);
    assert_eq!(unavailable.answer("brain", 2, &mut first), None);
}

// Cross the existing instrument panel with all six orders. The shorter
// witness pass buys its readings from the drivers and never opens these logs.
pub fn orders(
    root: &Path,
    bank: &Bank,
    allocation: &TransferCredit<'_>,
    learned: &TransferCredit<'_>,
    witness: bool,
) -> Result<(), String> {
    if witness != std::env::var_os("THIS_HOLDOUT_DRIVERS").is_some() {
        return Err("only the witness pass requires the three live drivers".into());
    }
    let dir = root.join(if witness { "witness" } else { "orders" });
    fs::create_dir(&dir).map_err(err)?;
    let mut lines = String::new();
    for case in 0..24 {
        for rotation in 0..3 {
            for reverse in [false, true] {
                if witness && (reverse || !matches!((case, rotation), (6 | 15, 0) | (15, 1))) {
                    continue;
                }
                for (arm, credit) in [
                    ("local", None),
                    ("allocation", Some(allocation)),
                    ("learned", Some(learned)),
                ] {
                    let t = Trial::rotated(arm, case, rotation, reverse);
                    let study = t.study(bank);
                    let mut j = Journal::new(study)?;
                    t.search(bank, &mut j, credit, 6)?;
                    let mut row = t.finish(bank, &mut j)?;
                    row["rotation"] = json!(rotation);
                    fs::write(dir.join(t.slug() + ".json"), j.checkpoint()?).map_err(err)?;
                    lines.push_str(&format!("{row}\n"));
                }
            }
        }
    }
    fs::write(dir.join("runs.jsonl"), lines).map_err(err)
}
