//! Families of formulas with a size knob and a seed, for measuring the open solver.
//!
//! A formula is drawn from its seed by the generator below and from nothing else: no file,
//! no clock, no floating point. The same name is the same formula on any machine, and
//! [`Formula::fingerprint`] says so in sixteen digits.

/// A formula in conjunctive normal form, variables `1..=vars`.
pub struct Formula {
    pub name: String,
    pub vars: usize,
    pub clauses: Vec<Vec<i32>>,
    /// What the construction guarantees, when it guarantees something.
    pub expected: Option<bool>,
}

impl Formula {
    /// FNV-1a over the variable count and every literal in order, clause ends included.
    pub fn fingerprint(&self) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        let mut eat = |word: u64| {
            for byte in word.to_le_bytes() {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        eat(self.vars as u64);
        for clause in &self.clauses {
            for &literal in clause {
                eat(literal as i64 as u64);
            }
            eat(0);
        }
        hash
    }

    pub fn dimacs(&self) -> String {
        let mut text = format!(
            "c {}\np cnf {} {}\n",
            self.name,
            self.vars,
            self.clauses.len()
        );
        for clause in &self.clauses {
            for literal in clause {
                text.push_str(&literal.to_string());
                text.push(' ');
            }
            text.push_str("0\n");
        }
        text
    }
}

/// SplitMix64: every draw of every family comes from here.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number below `n`, by multiply and shift: the bias is below `n / 2^64`.
    pub fn below(&mut self, n: usize) -> usize {
        ((u128::from(self.next()) * n as u128) >> 64) as usize
    }

    fn shuffled(&mut self, n: usize) -> Vec<usize> {
        let mut order: Vec<usize> = (0..n).collect();
        for i in (1..n).rev() {
            order.swap(i, self.below(i + 1));
        }
        order
    }
}

fn per_thousand(count: usize, per_mille: usize) -> usize {
    (count as u128 * per_mille as u128 / 1000) as usize
}

fn at_most_one(clauses: &mut Vec<Vec<i32>>, literals: &[i32]) {
    for (i, &a) in literals.iter().enumerate() {
        for &b in &literals[i + 1..] {
            clauses.push(vec![-a, -b]);
        }
    }
}

/// Uniform random clauses of three distinct variables, `per_mille` clauses for a thousand
/// variables. Around 4 260 half of them have a model and the search is at its hardest; well
/// below, nearly all have one and it is found almost without a conflict.
pub fn random3(vars: usize, per_mille: usize, seed: u64) -> Formula {
    assert!(vars >= 3);
    let mut rng = Rng::new(seed);
    let clauses = (0..per_thousand(vars, per_mille))
        .map(|_| {
            let mut clause: Vec<i32> = vec![];
            while clause.len() < 3 {
                let v = rng.below(vars) as i32 + 1;
                if clause.iter().all(|l| l.abs() != v) {
                    clause.push(if rng.next() & 1 == 0 { v } else { -v });
                }
            }
            clause
        })
        .collect();
    Formula {
        name: format!("random3-{vars}-{per_mille}-s{seed}"),
        vars,
        clauses,
        expected: None,
    }
}

/// `holes + 1` pigeons, each in a hole, no two in the same one. No model, and no short
/// refutation by resolution: what clause learning alone pays for dearly.
pub fn pigeons(holes: usize) -> Formula {
    let pigeon = |p: usize, h: usize| (p * holes + h + 1) as i32;
    let mut clauses: Vec<Vec<i32>> = (0..=holes)
        .map(|p| (0..holes).map(|h| pigeon(p, h)).collect())
        .collect();
    for h in 0..holes {
        let here: Vec<i32> = (0..=holes).map(|p| pigeon(p, h)).collect();
        at_most_one(&mut clauses, &here);
    }
    Formula {
        name: format!("pigeons-{}-{holes}", holes + 1),
        vars: (holes + 1) * holes,
        clauses,
        expected: Some(false),
    }
}

/// A Latin square of this order with `per_mille` of its cells emptied, to be filled again:
/// every cell holds one value, no value twice in a row or a column. It has a model, the
/// square the holes were cut from. Large and mostly propagation: 1.2 million clauses at
/// order 30.
pub fn latin(order: usize, per_mille: usize, seed: u64) -> Formula {
    let mut rng = Rng::new(seed);
    let (rows, columns, values) = (
        rng.shuffled(order),
        rng.shuffled(order),
        rng.shuffled(order),
    );
    let cell = |r: usize, c: usize, v: usize| ((r * order + c) * order + v + 1) as i32;
    let mut clauses = vec![];
    for r in 0..order {
        for c in 0..order {
            let here: Vec<i32> = (0..order).map(|v| cell(r, c, v)).collect();
            clauses.push(here.clone());
            at_most_one(&mut clauses, &here);
        }
    }
    for a in 0..order {
        for v in 0..order {
            let row: Vec<i32> = (0..order).map(|c| cell(a, c, v)).collect();
            at_most_one(&mut clauses, &row);
            let column: Vec<i32> = (0..order).map(|r| cell(r, a, v)).collect();
            at_most_one(&mut clauses, &column);
        }
    }
    for r in 0..order {
        for c in 0..order {
            if rng.below(1000) >= per_mille {
                clauses.push(vec![cell(r, c, values[(rows[r] + columns[c]) % order])]);
            }
        }
    }
    Formula {
        name: format!("latin-{order}-{per_mille}-s{seed}"),
        vars: order * order * order,
        clauses,
        expected: Some(true),
    }
}

/// Three colours for a random graph of `vertices` vertices and `per_mille` edges for a
/// thousand vertices. Around 2 300, for a few hundred vertices, half of the graphs can be
/// coloured.
pub fn colouring(vertices: usize, per_mille: usize, seed: u64) -> Formula {
    assert!(vertices >= 4);
    let mut rng = Rng::new(seed);
    let colour = |v: usize, c: usize| (3 * v + c + 1) as i32;
    let mut clauses = vec![];
    for v in 0..vertices {
        let here: Vec<i32> = (0..3).map(|c| colour(v, c)).collect();
        clauses.push(here.clone());
        at_most_one(&mut clauses, &here);
    }
    let wanted = per_thousand(vertices, per_mille).min(vertices * (vertices - 1) / 2);
    let mut edges = std::collections::BTreeSet::new();
    while edges.len() < wanted {
        let (a, b) = (rng.below(vertices), rng.below(vertices));
        if a != b && edges.insert((a.min(b), a.max(b))) {
            for c in 0..3 {
                clauses.push(vec![-colour(a, c), -colour(b, c)]);
            }
        }
    }
    Formula {
        name: format!("colouring-{vertices}-{per_mille}-s{seed}"),
        vars: 3 * vertices,
        clauses,
        expected: None,
    }
}

/// The formula a name stands for: a name holds every parameter of its formula.
pub fn named(name: &str) -> Option<Formula> {
    let mut parts = name.split('-');
    let family = parts.next()?;
    let numbers: Vec<usize> = parts
        .map(|part| part.trim_start_matches('s').parse().ok())
        .collect::<Option<_>>()?;
    let formula = match (family, &numbers[..]) {
        ("random3", &[vars, per_mille, seed]) if vars >= 3 => random3(vars, per_mille, seed as u64),
        ("pigeons", &[count, holes]) if holes.checked_add(1) == Some(count) => pigeons(holes),
        ("latin", &[order, per_mille, seed]) => latin(order, per_mille, seed as u64),
        ("colouring", &[vertices, per_mille, seed]) if vertices >= 4 => {
            colouring(vertices, per_mille, seed as u64)
        }
        _ => return None,
    };
    (formula.name == name).then_some(formula)
}

/// The formulas of a suite, by name: `smoke` runs in a test, `quick` in seconds, `full` is
/// the table of the documentation. Anything else is a list of formula names, commas between.
pub fn suite(name: &str) -> Option<Vec<Formula>> {
    let mut all = vec![];
    match name {
        "smoke" => {
            all.extend((1..=3).map(|s| random3(60, 4260, s)));
            all.extend([pigeons(5), pigeons(6)]);
            all.push(latin(8, 420, 1));
            all.extend((1..=2).map(|s| colouring(40, 2300, s)));
            all.push(random3(2_000, 2000, 1));
        }
        "quick" => {
            all.extend((1..=4).map(|s| random3(150, 4260, s)));
            all.extend((1..=4).map(|s| random3(200, 4260, s)));
            all.extend([pigeons(7), pigeons(8), pigeons(9)]);
            all.extend((1..=2).map(|s| latin(20, 420, s)));
            all.extend((1..=4).map(|s| colouring(200, 2300, s)));
            all.push(random3(50_000, 2000, 1));
        }
        "full" => {
            all.extend((1..=6).map(|s| random3(200, 4260, s)));
            all.extend((1..=6).map(|s| random3(250, 4260, s)));
            all.extend((1..=6).map(|s| random3(300, 4260, s)));
            all.extend([pigeons(8), pigeons(9), pigeons(10), pigeons(11)]);
            all.extend((1..=2).map(|s| latin(30, 420, s)));
            all.extend((1..=2).map(|s| latin(35, 420, s)));
            all.extend((1..=6).map(|s| colouring(300, 2300, s)));
            all.extend((1..=6).map(|s| colouring(400, 2300, s)));
            all.extend((1..=2).map(|s| random3(200_000, 2000, s)));
        }
        names => return names.split(',').map(named).collect(),
    }
    Some(all)
}
