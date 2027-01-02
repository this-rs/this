// Independent interval partitions; no native solver or selector is imported.
use super::*;
use std::collections::HashMap;
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Mode {
    Unknown,
    TP,
    A,
    T,
    P,
}
type Box3 = [(usize, usize); 3];
const FULL: Box3 = [(0, 4); 3];
type State = (Mode, Option<usize>, Box3);
type Score = (usize, usize); // recovered targets first; isolated singletons second
type Obligation = (usize, usize, bool);
type Table = HashMap<(Mode, [Option<usize>; 3]), [Obligation; 3]>;
type StopCache = HashMap<(Mode, Box3), Option<Score>>;
type BestCache = HashMap<(State, usize), Option<Score>>;
type ReachKey = (usize, String, usize, [Option<usize>; 3]);
type Bounds = BTreeMap<(usize, usize), Score>;
fn profiles(mode: Mode) -> &'static [Mode] {
    match mode {
        Mode::Unknown => &[Mode::A, Mode::T, Mode::P],
        Mode::TP => &[Mode::T, Mode::P],
        Mode::A => &[Mode::A],
        Mode::T => &[Mode::T],
        Mode::P => &[Mode::P],
    }
}
fn profile(s: usize) -> Mode {
    [Mode::A, Mode::P, Mode::T][s]
}
fn children(mode: Mode, lost: Option<usize>, box3: Box3) -> Vec<Vec<State>> {
    let mut moves = Vec::new();
    for (axis, (lo, hi)) in box3.iter().copied().enumerate() {
        if axis == 0 && mode == Mode::P {
            continue;
        }
        for cut in lo..hi {
            if axis == 0 && lost == Some(cut) {
                continue;
            }
            let mut next = mode;
            let mut branches = Vec::new();
            if axis == 0 && mode == Mode::Unknown {
                branches.push((Mode::TP, Some(cut), box3));
                next = Mode::A;
            } else if axis == 0 && mode == Mode::TP {
                branches.push((Mode::P, None, box3));
                next = Mode::T;
            }
            for interval in [(lo, cut), (cut + 1, hi)] {
                let mut b = box3;
                b[axis] = interval;
                branches.push((next, lost, b));
            }
            moves.push(branches);
        }
    }
    moves
}
fn stop(mode: Mode, b: Box3, table: &Table, cache: &mut StopCache) -> Result<Option<Score>> {
    if let Some(v) = cache.get(&(mode, b)) {
        return Ok(*v);
    }
    let result = (|| -> Result<Option<Score>> {
        let mut recovered = 0;
        let mut isolated = 0;
        for p in profiles(mode) {
            let brain: Vec<_> = if *p == Mode::P {
                vec![None]
            } else {
                (b[0].0..=b[0].1).map(Some).collect()
            };
            for x in brain {
                for y in b[1].0..=b[1].1 {
                    for z in b[2].0..=b[2].1 {
                        let obligations = table
                            .get(&(*p, [x, Some(y), Some(z)]))
                            .ok_or("missing interval obligation")?;
                        for ((lo, hi), (a, c, target)) in b.into_iter().zip(*obligations) {
                            if lo < a || hi > c {
                                return Ok(None);
                            }
                            if lo == hi {
                                isolated += 1;
                                recovered += usize::from(target);
                            }
                        }
                    }
                }
            }
        }
        Ok(Some((recovered, isolated)))
    })()?;
    cache.insert((mode, b), result);
    Ok(result)
}
fn best(
    state: State,
    left: usize,
    table: &Table,
    stop_cache: &mut StopCache,
    best_cache: &mut BestCache,
) -> Result<Option<Score>> {
    if let Some(v) = best_cache.get(&(state, left)) {
        return Ok(*v);
    }
    let (mode, lost, b) = state;
    let mut result = stop(mode, b, table, stop_cache)?;
    if left > 0 {
        for movement in children(mode, lost, b) {
            let mut recovered = 0;
            let mut isolated = 0;
            let mut valid = true;
            for child in movement {
                match best(child, left - 1, table, stop_cache, best_cache)? {
                    Some((r, i)) => {
                        recovered += r;
                        isolated += i;
                    }
                    None => {
                        valid = false;
                        break;
                    }
                }
            }
            if valid && result.is_none_or(|v| (recovered, isolated) > v) {
                result = Some((recovered, isolated));
            }
        }
    }
    best_cache.insert((state, left), result);
    Ok(result)
}
fn case_identity(v: &Value) -> Result<Case> {
    let a = arr(field(v, "classes")?)?;
    req(a.len() == 3, "class tuple")?;
    let c = Case {
        scenario: index(&SCENARIOS, field(v, "scenario")?)?,
        rotation: num(field(v, "rotation")?)?,
        reverse: boolean(field(v, "reverse")?)?,
        classes: [optnum(&a[0])?, optnum(&a[1])?, optnum(&a[2])?],
    };
    req(
        c.rotation < 3
            && c.classes[1].is_some_and(|x| x < 5)
            && c.classes[2].is_some_and(|x| x < 5)
            && if c.scenario == 1 {
                c.classes[0].is_none()
            } else {
                c.classes[0].is_some_and(|x| x < 5)
            },
        "invalid case domain",
    )?;
    Ok(c)
}
fn interval(v: &Value) -> Result<(usize, usize)> {
    let xs = arr(v)?;
    req(!xs.is_empty(), "empty interval")?;
    let ns: Vec<_> = xs.iter().map(num).collect::<Result<_>>()?;
    let a = ns[0];
    let b = ns[ns.len() - 1];
    req(
        a <= b && b < 5 && ns == (a..=b).collect::<Vec<_>>(),
        "noncontiguous surviving interval",
    )?;
    Ok((a, b))
}
fn maxima(
    references: &[(&Value, &Value)],
    matched: Option<usize>,
) -> Result<BTreeMap<usize, Option<Score>>> {
    let mut table = Table::new();
    for (old, run) in references {
        let c = case_identity(old)?;
        let l = arr(field(field(old, "local")?, "live")?)?;
        let o = if let Some(b) = matched {
            arr(field(
                field(field(run, "local_plus")?, &b.to_string())?,
                "live",
            )?)?
        } else {
            l
        };
        let goal = arr(field(field(old, "learned")?, "live")?)?;
        req(
            l.len() == 3 && o.len() == 3 && goal.len() == 3,
            "obligation axes",
        )?;
        let mut obligations = [(0, 4, false); 3];
        for i in 0..3 {
            let (a, b) = interval(&l[i])?;
            let (c, d) = interval(&o[i])?;
            interval(&goal[i])?;
            obligations[i] = (a.max(c), b.min(d), a < b && arr(&goal[i])?.len() == 1);
        }
        req(
            table
                .insert((profile(c.scenario), c.classes), obligations)
                .is_none(),
            "duplicate obligation",
        )?;
    }
    req(table.len() == 275, "partial interval reference")?;
    let mut answers = BTreeMap::new();
    let mut stop_cache = StopCache::new();
    let mut best_cache = BestCache::new();
    let budgets = if let Some(b) = matched {
        vec![b]
    } else {
        vec![6, 7, 8]
    };
    for b in budgets {
        answers.insert(
            b,
            best(
                (Mode::Unknown, None, FULL),
                b,
                &table,
                &mut stop_cache,
                &mut best_cache,
            )?,
        );
    }
    Ok(answers)
}
pub(super) fn check(root: &Path) -> Result<Value> {
    let reference = read(&root.join("boundary.jsonl"))?;
    let protected = read(&root.join("protected.jsonl"))?;
    // Require the independent finite audit as a prerequisite, including reference pin, public-prefix decisions and all 7 current arms.
    viability::verify(&reference, &protected)?;
    let baseline = jsonl(&reference)?;
    let current = jsonl(&protected)?;
    let reports = decode(&read(&root.join("reserved/preparation.json"))?)?;
    let reports = arr(&reports)?;
    req(reports.len() == 18, "preparation report count")?;
    let mut reach: BTreeMap<ReachKey, &Value> = BTreeMap::new();
    let mut panels: [Vec<(&Value, &Value)>; 6] = std::array::from_fn(|_| Vec::new());
    let mut counts = Bounds::new();
    req(baseline.len() == current.len(), "unpaired panel length")?;
    for (old, row) in baseline.iter().zip(&current) {
        let c = case_identity(row)?;
        req(case_identity(old)? == c, "unpaired panel")?;
        let order = 2 * c.rotation + usize::from(c.reverse);
        panels[order].push((old, row));
        for (arm, prefix, slot) in [
            ("protected", "safe", Some(false)),
            ("matched", "matched", Some(true)),
            ("local_plus", "local", None),
        ] {
            for (b, trial) in obj(field(row, arm)?)? {
                let bnum = b.parse::<usize>()?;
                req(bnum.to_string() == *b, "invalid budget")?;
                req(
                    reach
                        .insert(
                            (order, format!("{prefix}{b}"), c.scenario, c.classes),
                            trial,
                        )
                        .is_none(),
                    "duplicate outcome",
                )?;
                if let Some(matched) = slot {
                    let i = order * 3
                        + if matched {
                            bnum.checked_sub(6).ok_or("matched budget")?
                        } else {
                            0
                        };
                    let score = counts.entry((i, bnum)).or_insert((0, 0));
                    let live = arr(field(trial, "live")?)?;
                    let local = arr(field(field(old, "local")?, "live")?)?;
                    let learned = arr(field(field(old, "learned")?, "live")?)?;
                    req(
                        live.len() == 3 && local.len() == 3 && learned.len() == 3,
                        "invalid axes",
                    )?;
                    for k in 0..3 {
                        if arr(&live[k])?.len() == 1 {
                            score.1 += 1;
                            score.0 += usize::from(
                                arr(&local[k])?.len() > 1 && arr(&learned[k])?.len() == 1,
                            );
                        }
                    }
                }
            }
        }
    }
    req(
        reach.len() == 1650 * 7 && counts.len() == 30,
        "partial panel",
    )?;
    for (&(i, b), &(r, s)) in &counts {
        let row = reports.get(i).ok_or("missing preparation report")?;
        let v = arr(field(row, "best")?)?.get(b).ok_or("missing bound")?;
        req(
            v == &json!({"isolated":s,"recovered":r}),
            &format!("unattained bound {i}/{b}"),
        )?;
    }
    let mut proof = Vec::new();
    for (order, panel) in panels.iter().enumerate() {
        for (slot, matched) in [None, Some(7), Some(8)].into_iter().enumerate() {
            for (b, upper) in maxima(panel, matched)? {
                let actual = counts
                    .get(&(order * 3 + slot, b))
                    .ok_or("missing attained score")?;
                req(
                    upper == Some(*actual),
                    &format!("interval bound differs at {order}/{slot}/{b}"),
                )?;
                proof.push(json!({"order":order,"slot":slot,"budget":b,"upper":{"recovered":actual.0,"isolated":actual.1}}));
            }
        }
    }
    let reserved = read(&root.join("reserved/runs.jsonl"))?;
    let runs = jsonl(&reserved)?;
    req(runs.len() == 1008, "incomplete producer panel")?;
    let mut identities = BTreeSet::new();
    for row in &runs {
        let r = num(field(row, "rotation")?)?;
        req(r < 3, "rotation")?;
        let order = 2 * r + usize::from(boolean(field(row, "reverse")?)?);
        let obs = field(row, "outcomes")?;
        let classes = [
            optnum(field(field(obs, AXES[0])?, "truth")?)?,
            optnum(field(field(obs, AXES[1])?, "truth")?)?,
            optnum(field(field(obs, AXES[2])?, "truth")?)?,
        ];
        let scenario = usize::from(classes[0].is_none());
        let arm = strval(field(row, "arm")?)?;
        let c = num(field(row, "case")?)?;
        req(
            c < 24
                && [
                    "safe6", "safe7", "safe8", "matched7", "matched8", "local7", "local8",
                ]
                .contains(&arm)
                && identities.insert((c, order, arm.to_owned())),
            "missing or duplicate producer identity",
        )?;
        let trial = reach
            .get(&(order, arm.to_owned(), scenario, classes))
            .ok_or("missing producer finite plan")?;
        let live: Vec<_> = AXES
            .iter()
            .map(|d| field(field(obs, d)?, "live").cloned())
            .collect::<Result<_>>()?;
        req(
            field(trial, "plan")? == field(row, "plan")? && field(trial, "live")? == &json!(live),
            "plan outside model",
        )?;
    }
    let journal = decode(&read(&root.join("reserved/safe6-15-0-3d-game-brain.json"))?)?;
    let fourth = field(
        arr(field(&journal, "events")?)?
            .get(3)
            .ok_or("missing case 15 event")?,
        "Acquire",
    )?;
    let pool = arr(field(field(fourth, "alternatives")?, "pool")?)?;
    let mut choices = BTreeMap::new();
    for c in pool {
        req(
            choices
                .insert(
                    num(field(c, "probe")?)?,
                    field(field(c, "allocation")?, "reserve")?,
                )
                .is_none(),
            "duplicate case 15 probe",
        )?;
    }
    let seven = choices.get(&7).ok_or("missing excluded case 15 probe")?;
    let mut admitted = BTreeSet::new();
    for (&k, v) in &choices {
        if boolean(field(v, "admissible")?)? {
            admitted.insert(k);
        }
    }
    req(
        field(seven, "margin")? == &json!(-1)
            && field(seven, "need")? == &json!(4)
            && admitted == BTreeSet::from([6, 8])
            && [6, 8].contains(&num(field(fourth, "probe")?)?),
        "missing case 15 counterexample",
    )?;
    Ok(
        json!({"bounds":proof,"rows":current.len(),"trajectories":reach.len(),"producer_plans":runs.len(),"case15":"verified","reserved_sha256":digest(&reserved)}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn permanent_has_no_brain_cut() {
        assert!(children(Mode::P, None, [(0, 4), (0, 0), (0, 0)]).is_empty());
    }
    #[test]
    fn first_refusal_spends_cut() {
        let child = children(Mode::Unknown, None, [(0, 1), (0, 0), (0, 0)]);
        assert_eq!(
            child,
            vec![vec![
                (Mode::TP, Some(0), [(0, 1), (0, 0), (0, 0)]),
                (Mode::A, None, [(0, 0), (0, 0), (0, 0)]),
                (Mode::A, None, [(1, 1), (0, 0), (0, 0)])
            ]]
        );
        assert!(children(Mode::TP, Some(0), [(0, 1), (0, 0), (0, 0)]).is_empty());
    }
    #[test]
    fn impossible_stop_is_not_zero_score() {
        let mut t = Table::new();
        t.insert(
            (Mode::A, [Some(0), Some(0), Some(0)]),
            [(1, 1, true), (0, 0, false), (0, 0, false)],
        );
        let mut s = StopCache::new();
        assert_eq!(stop(Mode::A, [(0, 0); 3], &t, &mut s).unwrap(), None);
        t.insert(
            (Mode::A, [Some(0), Some(0), Some(0)]),
            [(0, 0, true), (0, 0, false), (0, 0, false)],
        );
        assert_eq!(
            stop(Mode::A, [(0, 0); 3], &t, &mut StopCache::new()).unwrap(),
            Some((1, 3))
        );
    }
}
