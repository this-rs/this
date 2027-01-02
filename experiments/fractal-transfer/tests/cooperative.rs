//! Consumer tests. The oracles enumerate schedules or solve free fall in
//! integer millimetres. Neither reads the constraints compiled for This.
use serde_json::{Value, json};
use std::collections::BTreeSet;
use this_brain::{compose_semantics, lab_turn};
use this_inert_generator::descent::composition::{
    Composition, Conclusion, Observation, Part, Pick, Port, Problem, Session, Strategy, Variant,
};
use this_inert_generator::resolve::graph::Standing;

const BUDGET: u64 = 6_000_000;
type Oracle = Vec<(Vec<usize>, u64)>;

fn part(id: &str, kind: &str, values: impl IntoIterator<Item = impl ToString>) -> Part {
    Part {
        id: id.into(),
        kind: kind.into(),
        revision: 1,
        scale: 0,
        inputs: Default::default(),
        options: values
            .into_iter()
            .enumerate()
            .map(|(i, v)| Variant {
                tool: format!("{id}_{i}"),
                value: v.to_string(),
                cost: 0,
            })
            .collect(),
    }
}

// A local lens keeps its own coordinate system and sees only complete
// relations. Every bridge in these fixtures belongs to at least one lens.
fn lens(p: &Problem, name: usize, order: &[usize]) -> Problem {
    let local = |i| order.iter().position(|&source| source == i);
    let row = |r: &[Pick]| {
        r.iter()
            .map(|&(i, j)| Some((local(i)?, j)))
            .collect::<Option<Vec<_>>>()
    };
    Problem {
        id: format!("{}_{name}", p.id),
        revision: p.revision,
        target: local(p.target).unwrap_or(0),
        parts: order
            .iter()
            .map(|&i| {
                let mut part = p.parts[i].clone();
                for port in part.inputs.values_mut() {
                    port.part = local(port.part).unwrap();
                }
                part
            })
            .collect(),
        forbidden: p.forbidden.iter().filter_map(|r| row(r)).collect(),
        observations: p
            .observations
            .iter()
            .filter_map(|obs| {
                Some(Observation {
                    rejects: row(&obs.rejects)?,
                    ..obs.clone()
                })
            })
            .collect(),
        ..Problem::default()
    }
}

fn check(session: &mut Session, p: &Problem, views: &[Vec<usize>], oracle: &Oracle) -> Composition {
    let projections: BTreeSet<_> = oracle
        .iter()
        .map(|(x, _)| p.parts[p.target].options[x[p.target]].value.clone())
        .collect();
    let expected = match projections.len() {
        0 => Conclusion::Impossible,
        1 => Conclusion::Certain(projections.into_iter().next().unwrap()),
        _ => Conclusion::Ambiguous {
            values: projections.into_iter().collect(),
            next: None,
        },
    };
    let optimum = oracle.iter().map(|x| x.1).min();
    println!(
        "{} revision={} parts={} tuples={} worlds={} optimum={optimum:?} projection={expected:?}",
        p.id,
        p.revision,
        p.parts.len(),
        p.forbidden.len(),
        oracle.len()
    );
    let greedy = p.greedy(BUDGET / 2).unwrap();
    let cooperative = p.cooperate(BUDGET / 2).unwrap();
    if let Some(price) = greedy.cost {
        assert!(cooperative.cost.is_some_and(|c| c <= price));
    }
    for (name, g) in [("greedy", greedy), ("cooperate", cooperative)] {
        assert!(g.coordination_steps <= g.steps && g.steps <= BUDGET / 2);
        if let Some(picks) = g.selected {
            assert!(oracle.contains(&(picks, g.cost.unwrap())));
        } else {
            assert_eq!(g.cost, None);
        }
        println!(
            "{name} cost={:?} steps={} coordination={}",
            g.cost, g.steps, g.coordination_steps
        );
    }
    // A cold session per policy prevents certified optima crossing over.
    for strategy in [Strategy::Adaptive, Strategy::Exact, Strategy::Cooperative] {
        let r = Session::default().solve_with(p, BUDGET, strategy).unwrap();
        assert_eq!(r.strategy(), strategy);
        assert_eq!(r.conclusion, expected);
        assert_eq!(r.plan.as_ref().map(|x| x.cost), optimum);
        if let Some(plan) = &r.plan {
            assert!(plan.optimal && plan.lower_bound == plan.cost);
            assert!(oracle.contains(&(plan.selected.clone(), plan.cost)));
        }
        let w = &r.work;
        assert!(
            w.coordination_steps <= w.greedy_steps && w.greedy_steps + w.search_steps <= BUDGET / 2
        );
        assert!(w.proof_steps <= BUDGET / 2 && w.checks <= BUDGET);
        assert!(r.verify(p, BUDGET));
        println!(
            "{strategy:?} plan={} coordination={} proof={} checks={} unions={} improvements={}",
            w.search_steps + w.greedy_steps,
            w.coordination_steps,
            w.proof_steps,
            w.checks,
            w.coalitions,
            w.improvements
        );
    }

    // Repeat the sequence of revisions through the actual shared-part API.
    let mut pieces: Vec<_> = views
        .iter()
        .enumerate()
        .map(|(k, v)| lens(p, k, v))
        .collect();
    let joint = session
        .compose(&pieces, BUDGET, Strategy::Cooperative)
        .unwrap();
    let r = joint.report();
    assert_eq!(r.conclusion, expected);
    assert_eq!(r.plan.as_ref().map(|x| x.cost), optimum);
    assert_eq!(r.snapshot().parts.len(), p.parts.len());
    assert!(joint.verify(&pieces, BUDGET));
    let mut picks = vec![None; p.parts.len()];
    for (index, view) in views.iter().enumerate() {
        let local = joint.selected(index);
        assert_eq!(local.is_some(), optimum.is_some());
        if let Some(local) = local {
            for (&source, j) in view.iter().zip(local) {
                assert_eq!(*picks[source].get_or_insert(j), j);
            }
        }
    }
    if let Some(cost) = optimum {
        let selected = picks.into_iter().map(Option::unwrap).collect();
        assert!(oracle.contains(&(selected, cost)));
    }
    pieces.last_mut().unwrap().revision += 1;
    assert!(!joint.verify(&pieces, BUDGET));
    joint
}

const ACTORS: [&str; 3] = ["Aline", "Boris", "Clara"];
const PRICES: [[u32; 3]; 3] = [[2, 5, 4], [6, 4, 1], [1, 2, 7]];

fn say(turn: &mut Value, text: &str, act: &str) {
    *turn = lab_turn(&json!({"text": text, "records": turn["records"]})).unwrap();
    assert_eq!(turn["act"], act, "{text}");
}

// A mission consumes one person for the whole interval. Brain queries
// establish capabilities only with respect to the declared journal.
fn missions(turn: &Value) -> (Problem, Value) {
    let goals = turn["self"]["goals"].as_array().unwrap();
    assert_eq!(goals.len(), PRICES.len());
    let mut p = Problem {
        id: "missions".into(),
        revision: turn["graph"]["revision"].as_u64().unwrap(),
        target: goals.len() - 1,
        ..Problem::default()
    };
    let mut known = Vec::new();
    let mut choices = Vec::new();
    for (i, goal) in goals.iter().enumerate() {
        let predicate = goal
            .as_str()
            .unwrap()
            .strip_prefix("déterminer qui ")
            .unwrap();
        let name = format!("mission{i}");
        choices.push(json!({"name": name, "values":ACTORS}));
        let mut task = part(&name, "actor", ACTORS);
        let mut rejects = Vec::new();
        for (j, actor) in ACTORS.iter().enumerate() {
            task.options[j].cost = PRICES[i][j];
            let query = lab_turn(&json!({
                "text": format!("{actor} {predicate} ?"), "records":turn["records"]
            }))
            .unwrap();
            assert_eq!(query["act"], "query");
            let proof = &query["world"]["proof"];
            let reason = &proof["why"][0];
            assert_eq!(proof["known_holds"], true);
            assert_eq!(reason["proved"], true);
            assert_eq!(reason["level"], "certain");
            match reason["verdict"].as_str() {
                Some("ruled_out") => {
                    rejects.push((i, j));
                    known.push(format!("!{name}={actor}"));
                }
                Some("follows") => {}
                _ => panic!("missing evidence for {actor} {predicate}"),
            }
            for other in 0..i {
                p.forbidden.push(vec![(other, j), (i, j)]);
            }
        }
        p.parts.push(task);
        p.observations.push(Observation {
            id: format!("{name}_{}", turn["graph"]["digest"].as_str().unwrap()),
            revision: p.revision,
            standing: Standing::Known,
            rejects,
        });
    }
    // A separate native consumer checks the proposed sentence with cardinality
    // rules. The selected assignment is never added to its known statements.
    let rules: Vec<_> = ACTORS
        .iter()
        .map(|actor| {
            let slots: Vec<_> = (0..goals.len())
                .map(|i| format!("mission{i}={actor}"))
                .collect();
            json!({"at_most":1,"of":slots})
        })
        .collect();
    (p, json!({"choices":choices,"known":known,"rules":rules}))
}

// Enumerate permutations of people directly. Two are always qualified.
// The third person's qualified tasks are supplied independently of the parser.
fn schedules(third: &[usize]) -> Oracle {
    let mut assignments = vec![];
    for a in 0..3 {
        for b in 0..3 {
            if a == b {
                continue;
            }
            let picks = vec![a, b, 3 - a - b];
            if third.iter().any(|&i| picks[i] == 2) {
                let cost = picks
                    .iter()
                    .enumerate()
                    .map(|(i, &j)| u64::from(PRICES[i][j]))
                    .sum();
                assignments.push((picks, cost));
            }
        }
    }
    assignments
}

#[test]
fn brain_rechecks_a_cooperative_assignment_before_formulating_it() {
    let mut turn = json!({"records":[]});
    for skill in ["dessiner", "peindre", "chanter"] {
        for actor in ["Aline", "Boris"] {
            say(&mut turn, &format!("{actor} peut {skill}."), "observe");
        }
        say(&mut turn, &format!("Clara ne peut pas {skill}."), "observe");
        say(
            &mut turn,
            &format!("Ton objectif est de déterminer qui peut {skill}."),
            "directive",
        );
    }
    let mut session = Session::default();
    let mut previous: Option<Composition> = None;
    for (update, qualified) in [
        ("", &[][..]),
        ("chanter", &[2][..]),
        ("peindre", &[1, 2][..]),
    ] {
        if !update.is_empty() {
            say(
                &mut turn,
                &format!("Correction : Clara peut {update}."),
                "observe",
            );
        }
        let (p, mut theory) = missions(&turn);
        let pairs = [vec![2, 0], vec![1, 2], vec![0, 1]];
        if let Some(earlier) = previous.as_ref() {
            assert!(earlier.report().snapshot().revision < p.revision);
            assert!(earlier.verify(earlier.sources(), BUDGET));
        } else {
            // Every pair can be staffed, yet the three missions compete
            // for just two people. A pairwise admission would be unsound.
            for (i, pair) in pairs.iter().enumerate() {
                let local = lens(&p, i, pair);
                let r = Session::default().solve(&local, BUDGET).unwrap();
                assert!(matches!(
                    r.conclusion,
                    Conclusion::Ambiguous { values, .. } if values == ACTORS[..2]
                ));
            }
        }
        let joint = check(&mut session, &p, &pairs, &schedules(qualified));
        if let Some(earlier) = previous.as_ref() {
            assert!(!earlier.verify(joint.sources(), BUDGET));
        }
        let r = joint.report();
        let j = r
            .plan
            .as_ref()
            .map_or(0, |v| v.selected[r.snapshot().target]);
        let literal = format!("mission{}={}", p.target, ACTORS[j]);
        theory["why"] = json!([literal]);
        let text = format!(
            "La dernière mission revient nécessairement à {}.",
            ACTORS[j]
        );
        let answer = compose_semantics(&json!({
            "theory": theory, "forms":[{"literal":literal,"text":text}]
        }));
        match r.conclusion {
            Conclusion::Impossible => assert_eq!(answer.unwrap_err(), "aucun verdict"),
            Conclusion::Certain(_) => {
                let answer = answer.unwrap();
                assert_eq!(answer["kind"], "proved");
                assert_eq!(answer["text"], text);
            }
            Conclusion::Ambiguous { .. } => assert_eq!(answer.unwrap()["kind"], "unknown"),
            Conclusion::Unknown => panic!("missing verdict"),
        }
        previous = Some(joint);
    }
}

const GRAVITY: [i32; 3] = [4, 6, 8];
const HEIGHT: [i32; 6] = [170, 180, 210, 220, 250, 260];
const THICKNESS: [i32; 2] = [10, 30];
const REFERENCE: [i32; 2] = [0, 10];

// Position the sheet, advance the physical state, and read the highest
// vertex of the resulting SceneV2 mesh in each frame.
fn render(side: usize, frames: &[(i32, i32)], g: i32, h: i32, t: i32, reference: i32) -> Vec<i32> {
    use this_3d_lattice::{
        Common, Input, Lattice, Plane, Skin, SkinOptions, sheet, sheet_faces, stable_step,
    };
    let material = Common {
        gravity: [0., -f64::from(g), 0.],
        dt: 0.001,
        spacing: 0.2 / (side - 1) as f64,
        ..Common::default()
    };
    let plane = Plane {
        rows: side,
        origin: [0., f64::from(h) / 1000., 0.],
        columns: side,
        ..Plane::default()
    };
    let spec = sheet(&material, &plane, 10., None).unwrap();
    assert!(material.dt < stable_step(&spec));
    let mut lattice = Lattice::new(spec);
    lattice
        .rebase([0., f64::from(reference) / 1000., 0.])
        .unwrap();
    let opts = SkinOptions {
        faces: Some(sheet_faces(side, side).unwrap()),
        thickness: Some(f64::from(t) / 1000.),
        ..Default::default()
    };
    let mut skin = Skin::new(lattice.spec(), &opts).unwrap();
    frames
        .iter()
        .map(|&(tick, _)| {
            while lattice.tick() < tick as u32 {
                lattice.step(&Input::default()).unwrap();
            }
            assert_eq!(lattice.tick(), tick as u32);
            skin.follow(&lattice).unwrap();
            let node: Value =
                serde_json::from_str(&skin.surface().scene_node("cloth", None)).unwrap();
            let xyz = node["mesh"]["positions"].as_array().unwrap();
            assert!(xyz.len() >= 3 * side * side);
            let (vertices, leftover) = xyz.as_chunks::<3>();
            assert!(leftover.is_empty());
            let top = vertices
                .iter()
                .map(|p| p[1].as_f64().unwrap())
                .fold(f64::NEG_INFINITY, f64::max);
            (top * 1000.).round() as i32
        })
        .collect()
}

fn sheet_problem(side: usize, frames: &[(i32, i32)]) -> Problem {
    let mut p = Problem {
        id: "sheet".into(),
        revision: side as u64,
        parts: vec![
            part("acceleration", "m_s2", GRAVITY),
            part("translation", "mm", HEIGHT),
            part("thickness", "mm", THICKNESS),
            part("reference", "mm", REFERENCE),
        ],
        ..Problem::default()
    };
    // Synthetic design cost: one point per millimetre of initial
    // elevation and one per millimetre of material.
    for (option, h) in p.parts[1].options.iter_mut().zip(HEIGHT) {
        option.cost = h as u32;
    }
    for (option, t) in p.parts[2].options.iter_mut().zip(THICKNESS) {
        option.cost = t as u32;
    }
    for &(tick, height) in frames {
        // A hard design target on a simulated mesh, not a sensor reading.
        let mut frame = part(&format!("frame_{tick}"), "match", ["no", "yes"]);
        frame.scale = side as u32;
        frame.revision = p.revision;
        for (i, input) in p.parts[..4].iter().enumerate() {
            frame.inputs.insert(
                input.id.clone(),
                Port {
                    part: i,
                    kind: input.kind.clone(),
                },
            );
        }
        p.observations.push(Observation {
            id: format!("required_{tick}_{height}"),
            revision: p.revision,
            standing: Standing::Known,
            rejects: vec![(p.parts.len(), 0)],
        });
        p.parts.push(frame);
    }
    for (i, g) in GRAVITY.into_iter().enumerate() {
        for (k, t) in THICKNESS.into_iter().enumerate() {
            let at_zero = render(side, frames, g, 0, t, 0);
            for (f, mm) in at_zero.into_iter().enumerate() {
                let required = frames[f].1;
                for (j, h) in HEIGHT.into_iter().enumerate() {
                    for (l, reference) in REFERENCE.into_iter().enumerate() {
                        let wrong = usize::from(h + mm - reference != required);
                        p.forbidden
                            .push(vec![(0, i), (1, j), (2, k), (3, l), (4 + f, wrong)]);
                    }
                }
            }
        }
    }
    p
}

fn free_fall(frames: &[(i32, i32)]) -> Oracle {
    let mut answers = vec![];
    for (i, g) in GRAVITY.into_iter().enumerate() {
        for (j, h) in HEIGHT.into_iter().enumerate() {
            for (k, t) in THICKNESS.into_iter().enumerate() {
                for (l, reference) in REFERENCE.into_iter().enumerate() {
                    if frames
                        .iter()
                        .all(|&(ms, y)| (2 * (h - y - reference) + t) * 1000 == g * ms * ms)
                    {
                        let mut picks = vec![i, j, k, l];
                        picks.resize(4 + frames.len(), 1);
                        answers.push((picks, (h + t) as u64));
                    }
                }
            }
        }
    }
    answers
}

#[test]
fn this_3d_temporal_constraints_survive_retessellation() {
    let mut session = Session::default();
    let mut previous: Option<Composition> = None;
    for (side, frames) in [
        (2, &[(100, 195)][..]),
        (2, &[(200, 105)][..]),
        (2, &[(100, 195), (200, 105)][..]),
        (4, &[(100, 195), (200, 105)][..]),
        (4, &[(100, 195), (200, 105), (300, -45), (400, -255)][..]),
        (4, &[(200, 115)][..]),
        (4, &[(100, 195), (200, 115)][..]),
    ] {
        let oracle = free_fall(frames);
        let p = sheet_problem(side, frames);
        let views: Vec<_> = (4..p.parts.len()).map(|i| vec![i, 2, 0, 1, 3]).collect();
        let joint = check(&mut session, &p, &views, &oracle);
        let r = joint.report();
        if let Some(old) = &previous {
            assert!(!old.verify(joint.sources(), BUDGET));
        }
        if let Some(local) = joint.selected(0) {
            // Validate the global design in This-3D with its real origin.
            // Each view numbers [match, thickness, acceleration, translation, reference].
            let actual = render(
                side,
                frames,
                GRAVITY[local[2]],
                HEIGHT[local[3]],
                THICKNESS[local[1]],
                REFERENCE[local[4]],
            );
            assert!(
                actual
                    .iter()
                    .zip(frames)
                    .all(|(&y, &(_, required))| y == required)
            );
        }
        if frames.len() == 1 {
            assert!(
                matches!(&r.conclusion, Conclusion::Ambiguous { values, .. } if values.len() == 3)
            );
        } else if frames[1].1 == 105 {
            assert_eq!(oracle.len(), 3);
            assert_eq!(r.conclusion, Conclusion::Certain("6".into()));
        } else {
            assert_eq!(r.conclusion, Conclusion::Impossible);
        }
        previous = Some(joint);
    }
}
