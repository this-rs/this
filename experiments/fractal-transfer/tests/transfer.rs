//! Two independent hosts, one finite composition engine.
use serde_json::{Value, json};
use this_3d_lattice::{Common, Input, Lattice, Skin, SkinOptions, rope, stable_step};
use this_brain::lab_turn;
use this_inert_generator::descent::composition::{
    Conclusion, Observation, Part, Port, Probe, Problem, Session, Variant,
};
use this_inert_generator::resolve::graph::Standing;

const STEPS: u64 = 30_000_000;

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
                cost: 1,
            })
            .collect(),
    }
}

fn input(p: &mut Problem, from: usize, to: usize) {
    let source = &p.parts[from];
    let name = source.id.clone();
    let port = Port {
        part: from,
        kind: source.kind.clone(),
    };
    p.parts[to].inputs.insert(name, port);
    p.parts[to].scale = 1;
}

// Brain now records a request for brevity as a social episode. This
// fixture has one style request. Bind it to the supplied journal and
// replay its prefix instead of interpreting the text ourselves.
fn brief_request(turn: &Value, digest: &str) -> Option<bool> {
    let records = turn["records"].as_array()?;
    let i = records.iter().position(|r| r["digest"] == digest)?;
    let episode = &records[i]["body"];
    let replay = lab_turn(&json!({
        "records": &records[..i], "text": episode["input"].as_str()?
    }))
    .ok()?;
    let graph = &replay["world"]["social_exchange"];
    if replay["turn_receipt"]["head"] != digest
        || replay["records"].as_array()?.last()? != &records[i]
        || graph["status"] != "composed"
        || graph["authority"] != false
        || !graph["proof"]["why"].as_array()?.iter().all(|reason| {
            reason["proved"] == true
                && reason["level"] == "certain"
                && reason["verdict"] == "follows"
        })
        || graph["proof"]["why"].as_array()?.is_empty()
        || graph["fact_mutation"] != false
        || graph["external_effects"] != false
    {
        return None;
    }
    Some(
        graph["nodes"]
            .as_array()?
            .iter()
            .any(|n| n["kind"] == "brief_replies" && n["actor"] == "interlocutor"),
    )
}

// A finite referent catalogue. A goal names a predicate, never the answer.
// Ask the native graph on separate copies of the same verified prefix.
fn dialogue(turn: &Value, subjects: &[&str], style: &str) -> Option<Problem> {
    let goals = turn["self"]["goals"].as_array()?;
    let revision = turn["graph"]["revision"].as_u64()?;
    let concise = brief_request(turn, style)?;
    let mut answer = part("referent", "subject", subjects);
    // Both surface forms project to one referent. The preference affects
    // realization cost alone, never the truth of a predicate.
    for mut form in answer.options.clone() {
        form.tool.push_str("_detail");
        form.cost = if concise { 2 } else { 0 };
        answer.options.push(form);
    }
    let mut p = Problem {
        id: "dialogue".into(),
        revision,
        parts: vec![answer],
        probes: vec![Probe {
            id: "ask_name".into(),
            cost: 1,
            outcomes: subjects
                .iter()
                .map(|s| (s.to_string(), s.to_string()))
                .collect(),
        }],
        ..Problem::default()
    };
    for goal in goals {
        let predicate = goal.as_str()?.strip_prefix("déterminer qui ")?;
        let i = p.parts.len();
        p.parts
            .push(part(&format!("goal_{i}"), "subject", subjects));
        input(&mut p, i, 0);
        let mut rejects = Vec::new();
        for (j, subject) in subjects.iter().enumerate() {
            let text = format!("{subject} {predicate} ?");
            let query = lab_turn(&json!({"text": text, "records": turn["records"]})).unwrap();
            assert_eq!(query["act"], "query");
            let proof = &query["world"]["proof"];
            let why = &proof["why"][0];
            // This witness requires a fully documented catalogue. Silence,
            // a contradictory prefix or an exhausted query cannot reject an option.
            if proof["known_holds"] != true || why["proved"] != true || why["level"] != "certain" {
                return None;
            }
            match why["verdict"].as_str()? {
                "ruled_out" => rejects.push((i, j)),
                "follows" => {}
                _ => return None,
            }
            for (k, form) in p.parts[0].options.iter().enumerate() {
                if form.value != *subject {
                    p.forbidden.push(vec![(0, k), (i, j)]);
                }
            }
        }
        p.observations.push(Observation {
            id: format!("goal_{i}_{}", turn["graph"]["digest"].as_str()?),
            revision,
            standing: Standing::Known,
            rejects,
        });
    }
    Some(p)
}

#[test]
fn two_goals_and_a_correction_on_verified_brain_records() {
    let mut turn = json!({"records":[]});
    let mut style = None;
    for (text, act) in [
        ("Aube est rouge.", "observe"),
        ("Si Brume est écarlate, alors Brume est rouge.", "rule"),
        ("Brume est écarlate.", "observe"),
        ("Ciel n'est pas rouge.", "observe"),
        ("Aube peut flotter.", "observe"),
        ("Brume ne peut pas flotter.", "observe"),
        ("Ciel peut flotter.", "observe"),
        ("Réponds de manière concise.", "social_exchange"),
        ("Ton objectif est de déterminer qui est rouge.", "directive"),
        (
            "Ton objectif sera de déterminer qui peut flotter.",
            "directive",
        ),
        ("Que sais-tu faire ?", "self_model"),
    ] {
        turn = lab_turn(&json!({"text":text, "records":turn["records"]})).unwrap();
        assert_eq!(turn["act"], act, "{text}");
        if act == "social_exchange" {
            style = Some(turn["turn_receipt"]["head"].as_str().unwrap().to_owned());
        }
    }
    let style = style.as_deref().unwrap();
    assert_eq!(brief_request(&turn, style), Some(true));
    assert_eq!(brief_request(&turn, "foreign"), None);

    let mut session = Session::default();
    let subjects = ["Ciel", "Brume", "Aube"];
    let p = dialogue(&turn, &subjects, style).unwrap();
    assert_eq!(p.observations.len(), 2);
    for lens in &p.observations {
        let mut single = p.clone();
        single.observations = vec![lens.clone()];
        let r = Session::default().solve(&single, STEPS).unwrap();
        assert!(
            matches!(r.conclusion, Conclusion::Ambiguous { values, next }
            if values.len() == 2 && next.as_deref() == Some("ask_name"))
        );
    }
    let first = session.solve(&p, STEPS).unwrap();
    assert_eq!(first.conclusion, Conclusion::Certain("Aube".into()));
    assert_eq!(first.plan.as_ref().unwrap().selected[0], 2);

    let prefix = turn["records"].as_array().unwrap().clone();
    for text in [
        "Correction : Aube ne peut pas flotter.",
        "Correction : Brume peut flotter.",
    ] {
        turn = lab_turn(&json!({"text":text, "records":turn["records"]})).unwrap();
        assert_eq!(turn["act"], "observe");
    }
    assert!(turn["records"].as_array().unwrap().starts_with(&prefix));
    let revised = dialogue(&turn, &subjects, style).unwrap();
    let second = session.solve(&revised, STEPS).unwrap();
    assert_eq!(second.conclusion, Conclusion::Certain("Brume".into()));
    assert!(revised.revision > p.revision);
    assert!(first.verify(&p, STEPS));
    assert!(!first.verify(&revised, STEPS));
    assert!(second.verify(&revised, STEPS));
    assert!(dialogue(&turn, &["Inconnu"], style).is_none());

    turn["records"][0]["body"]["truth"] = json!(false);
    assert!(lab_turn(&json!({"text":"Que sais-tu faire ?", "records":turn["records"]})).is_err());
}

const ACCELERATION: [i32; 3] = [6, 8, 10];
const RADIUS: [i32; 3] = [2, 4, 6];
const DROP: [i32; 5] = [8, 10, 12, 14, 16];
const WIDTH: [i32; 3] = [4, 8, 12];

// Four links in a synthetic scene. Read both dimensions from the mesh.
fn cord() -> Problem {
    let mut p = Problem {
        id: "cord".into(),
        revision: 1,
        parts: vec![
            part("acceleration", "m_s2", ACCELERATION),
            part("radius", "mm", RADIUS),
            part("drop", "mm", DROP),
            part("width", "mm", WIDTH),
        ],
        ..Problem::default()
    };
    input(&mut p, 0, 2);
    input(&mut p, 1, 2);
    input(&mut p, 1, 3);
    for (i, g) in ACCELERATION.into_iter().enumerate() {
        let common = Common {
            gravity: [0., -f64::from(g), 0.],
            pinned: vec![0],
            stiffness: 500.,
            mass: 0.05,
            damping: 4.,
            dt: 0.001,
            ..Common::default()
        };
        let spec = rope(&common, 4, [0.; 3], [0., -1., 0.]).unwrap();
        assert!(common.dt < stable_step(&spec));
        let mut lattice = Lattice::new(spec);
        for _ in 0..8000 {
            lattice.step(&Input::default()).unwrap();
        }
        for (j, radius) in RADIUS.into_iter().enumerate() {
            let opts = SkinOptions {
                radius: Some(f64::from(radius) / 1000.),
                ..SkinOptions::default()
            };
            let mut skin = Skin::new(lattice.spec(), &opts).unwrap();
            skin.follow(&lattice).unwrap();
            let mesh = skin.surface();
            assert!(!mesh.indices.is_empty());
            let drop = (-1000. * mesh.low[1] - 400.).round() as i32;
            let width = (1000. * (mesh.high[0] - mesh.low[0])).round() as i32;
            // Independent static check: sum of loads is (1+2+3+4)mg.
            // Dividing by k gives g millimetres of stretch for this fixture.
            assert_eq!((drop, width), (g + radius, 2 * radius));
            for (k, d) in DROP.into_iter().enumerate() {
                if d != drop {
                    p.forbidden.push(vec![(0, i), (1, j), (2, k)]);
                }
            }
            if i == 0 {
                for (k, w) in WIDTH.into_iter().enumerate() {
                    if w != width {
                        p.forbidden.push(vec![(1, j), (3, k)]);
                    }
                }
            }
        }
    }
    p
}

#[test]
fn this_3d_mesh_constraints_and_motion_share_one_radius() {
    let mut p = cord();
    let mut session = Session::default();
    for (j, radius) in RADIUS.into_iter().enumerate() {
        let noisy = (j + 1) % WIDTH.len();
        p.revision += 1;
        p.observations = vec![
            Observation {
                id: "tip".into(),
                revision: 1,
                standing: Standing::Known,
                rejects: (0..DROP.len())
                    .filter(|&k| DROP[k] != 12)
                    .map(|k| (2, k))
                    .collect(),
            },
            Observation {
                id: "estimated_span".into(),
                revision: p.revision,
                standing: Standing::Assumed(10),
                rejects: (0..WIDTH.len())
                    .filter(|&k| k != noisy)
                    .map(|k| (3, k))
                    .collect(),
            },
        ];
        let weak = session.solve(&p, STEPS).unwrap();
        assert!(
            matches!(&weak.conclusion, Conclusion::Ambiguous { values, .. } if values.len() == 3)
        );
        assert_eq!(weak.plan.as_ref().unwrap().selected[1], noisy);
        // The separate, exact design requirement contradicts the estimate.
        p.revision += 1;
        p.observations.push(Observation {
            id: "required_span".into(),
            revision: p.revision,
            standing: Standing::Known,
            rejects: (0..WIDTH.len())
                .filter(|&k| WIDTH[k] != 2 * radius)
                .map(|k| (3, k))
                .collect(),
        });
        let exact = session.solve(&p, STEPS).unwrap();
        assert_eq!(
            exact.conclusion,
            Conclusion::Certain((12 - radius).to_string())
        );
        assert!(exact.verify(&p, STEPS));
        assert!(!weak.verify(&p, STEPS));
        assert_eq!(exact.plan.unwrap().selected[1], j);
        p.observations.remove(0);
        p.revision += 1;
        let span_only = session.solve(&p, STEPS).unwrap();
        assert!(
            matches!(span_only.conclusion, Conclusion::Ambiguous { values, .. } if values.len() == 3)
        );
    }
}
