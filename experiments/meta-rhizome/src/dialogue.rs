//! Offline situated dialogue. Inputs are controlled French over a 1-D scene.
//! Ground truth consists of annotations of the intended events (indices into
//! the original scene and offsets), never the output of a candidate reader.
//! A destination is a prediction, with no tool call or change of authority.
use super::{Bench, Case, Factor, Scope};

#[derive(Debug)]
struct Cube {
    id: u8,
    owner: &'static str,
    color: &'static str,
    x: i16,
}

#[derive(Debug)]
struct Scene {
    // At turn time, in speaker/addressee order. No persistent user identity.
    roles: [&'static str; 2],
    cubes: &'static [Cube],
}

const PAIR: &[Cube] = &[
    Cube {
        id: 8,
        owner: "Mina",
        color: "rouge",
        x: 4,
    },
    Cube {
        id: 3,
        owner: "Noé",
        color: "bleu",
        x: -2,
    },
];
const A: Scene = Scene {
    roles: ["Mina", "Noé"],
    cubes: PAIR,
};
const B: Scene = Scene {
    roles: ["Noé", "Mina"],
    cubes: PAIR,
};

// Held out together: new people and ids, another order, signed positions,
// a third-party distractor and previously unused word combinations.
const TRIO: &[Cube] = &[
    Cube {
        id: 41,
        owner: "Éva",
        color: "vert",
        x: -7,
    },
    Cube {
        id: 23,
        owner: "Cam",
        color: "bleu",
        x: 0,
    },
    Cube {
        id: 15,
        owner: "Léo",
        color: "rouge",
        x: 13,
    },
];
const C: Scene = Scene {
    roles: ["Léo", "Éva"],
    cubes: TRIO,
};
const D: Scene = Scene {
    roles: ["Éva", "Léo"],
    cubes: TRIO,
};

enum Event {
    Actor(usize),
    Focus(usize),
    Move(usize, i16),
    NeedReference,
    Absent,
}

impl Event {
    fn oracle(self, scene: &Scene) -> String {
        match self {
            Self::Actor(i) => format!("actor/{}", scene.roles[i]),
            Self::Focus(i) => format!("focus/{}", scene.cubes[i].id),
            Self::Move(i, dx) => {
                let item = &scene.cubes[i];
                format!("move/{}/{}", item.id, item.x + dx)
            }
            Self::NeedReference => "clarify".into(),
            Self::Absent => "absent".into(),
        }
    }
}

// A closed product of independently switchable interpretation hypotheses.
// The lexicon and the space of mechanisms are supplied; their joint
// setting must be discovered. No condition mentions a sentence or scene id.
struct Reader {
    swap: bool,
    require_unique: bool,
    revise: bool,
    mirror: bool,
}

impl Reader {
    fn from_bits(bits: u8) -> Self {
        Self {
            swap: bits & 1 != 0,
            require_unique: bits & 2 != 0,
            revise: bits & 4 != 0,
            mirror: bits & 8 != 0,
        }
    }

    fn name(&self) -> String {
        [
            if self.swap { "reversed" } else { "direct" },
            if self.require_unique {
                "unique"
            } else {
                "first"
            },
            if self.revise { "latest" } else { "original" },
            if self.mirror {
                "mirrored"
            } else {
                "positive-right"
            },
        ]
        .join("/")
    }

    fn predict(&self, scene: &Scene, text: &str) -> String {
        let role = |i: usize| scene.roles[i ^ usize::from(self.swap)];
        let mut candidates: Vec<_> = scene.cubes.iter().collect();
        let mut delta = 0;
        // A slash marks a follow-up before acting. A clarification narrows
        // the current referent, a correction replaces the reference only.
        for turn in text.split('/') {
            let words = turn
                .split(|c: char| !c.is_alphabetic() && c != '-')
                .filter(|s| !s.is_empty());
            for word in words {
                match word {
                    "suis-je" | "es-tu" => {
                        return format!("actor/{}", role(usize::from(word == "es-tu")));
                    }
                    "mon" | "ton" => {
                        candidates.retain(|c| c.owner == role(usize::from(word == "ton")));
                    }
                    "rouge" | "bleu" | "vert" | "jaune" => candidates.retain(|c| c.color == word),
                    "non" if self.revise => candidates = scene.cubes.iter().collect(),
                    "non" => break,
                    "gauche" | "droite" => {
                        delta = if (word == "droite") ^ self.mirror {
                            1
                        } else {
                            -1
                        };
                    }
                    _ => {}
                }
            }
        }
        match candidates.as_slice() {
            [] => "absent".into(),
            [_, _, ..] if self.require_unique => "clarify".into(),
            [c, ..] if delta == 0 => format!("focus/{}", c.id),
            [c, ..] => format!("move/{}/{}", c.id, c.x + delta),
        }
    }
}

fn probe(scene: &Scene, phrase: &str, intent: Event) -> Case {
    Case {
        factor: 0,
        context: format!("{scene:?} | {phrase}"),
        predictions: (0..16)
            .map(|bits| Reader::from_bits(bits).predict(scene, phrase))
            .collect(),
        observed: intent.oracle(scene),
        source: "scene/annotated-events-v1".into(),
    }
}

pub fn bench() -> Bench {
    use Event::*;
    Bench {
        name: "dialogue".into(),
        factors: vec![Factor {
            id: "situated-reader".into(),
            scope: Scope::Regime,
            models: (0..16).map(|bits| Reader::from_bits(bits).name()).collect(),
        }],
        train: vec![
            probe(&A, "qui suis-je ?", Actor(0)),
            probe(&B, "montre le cube", NeedReference),
            probe(&A, "déplace le cube bleu à droite", Move(1, 1)),
            probe(&B, "montre le rouge / non le bleu", Focus(1)),
            probe(&A, "montre ton cube", Focus(1)),
            probe(&B, "déplace mon cube à gauche", Move(1, -1)),
            probe(&A, "montre le cube / le rouge", Focus(0)),
            probe(&B, "qui es-tu ?", Actor(1)),
            probe(&A, "déplace le cube à gauche", NeedReference),
            probe(&B, "déplace le bleu à droite / non le rouge", Move(0, 1)),
            probe(&A, "montre le bleu / non le rouge", Focus(0)),
            probe(&B, "montre mon cube", Focus(1)),
            probe(&A, "déplace ton cube à droite", Move(1, 1)),
            probe(&B, "montre le cube / le bleu", Focus(1)),
            probe(&A, "montre le cube", NeedReference),
            probe(&B, "déplace le rouge à gauche", Move(0, -1)),
            probe(&A, "déplace le rouge à gauche / non le bleu", Move(1, -1)),
            probe(&B, "déplace le cube à droite", NeedReference),
            probe(&A, "déplace le cube à gauche / le bleu", Move(1, -1)),
            probe(&B, "montre ton cube", Focus(0)),
        ],
        held: vec![
            probe(&C, "alors qui suis-je ici ?", Actor(0)),
            probe(&D, "et toi qui es-tu ?", Actor(1)),
            probe(&C, "ici montre mon cube", Focus(2)),
            probe(&D, "montre ton cube rouge", Focus(2)),
            probe(&C, "à droite déplace le cube", NeedReference),
            probe(&C, "à droite déplace le cube / le vert", Move(0, 1)),
            probe(&D, "déplace à gauche ton cube / non le vert", Move(0, -1)),
            probe(&C, "déplace mon cube à droite / non ton cube", Move(0, 1)),
            probe(&D, "montre le vert / non ton cube", Focus(2)),
            probe(&C, "montre le cube jaune", Absent),
            probe(&D, "à gauche déplace le cube bleu", Move(1, -1)),
            probe(&C, "déplace à gauche le rouge / non mon cube", Move(2, -1)),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_reader_transfers_but_two_examples_never_identify_it() {
        let b = bench();
        let fits = |c: &Case, i: usize| c.predictions[i] == c.observed;
        let models = || 0..b.factors[0].models.len();
        let survivors: Vec<_> = models()
            .filter(|&i| b.train.iter().all(|c| fits(c, i)))
            .collect();
        assert_eq!(survivors.len(), 1);
        for a in &b.train {
            for c in &b.train {
                assert!(models().filter(|&i| fits(a, i) && fits(c, i)).count() > 1);
            }
        }
        for c in &b.held {
            let words = c.context.split_once(" | ").unwrap().1;
            assert!(
                b.train
                    .iter()
                    .all(|t| t.context.split_once(" | ").unwrap().1 != words)
            );
            assert!(fits(c, survivors[0]), "{}", c.context);
        }
    }
}
