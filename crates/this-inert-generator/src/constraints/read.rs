//! Reading a request: names, literals and constraints, with errors that say what to change.
use super::*;
use std::borrow::Cow;

/// A whole number, or a string that is one.
pub(super) fn whole(v: &Value) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

pub(super) fn name_of(raw: &str) -> Result<&str, &'static str> {
    let name = raw.trim();
    if name.is_empty() {
        return Err("a name cannot be empty");
    }
    if name.chars().count() > MAX_NAME {
        return Err("a name has at most 64 characters");
    }
    if name.contains(['=', '!']) || name.chars().any(char::is_control) {
        return Err("a name cannot contain '=', '!' or control characters");
    }
    Ok(name)
}

fn guard_weight(when: &[Lit]) -> usize {
    if when.len() > 1 { when.len() + 1 } else { 0 }
}

/// A map template keeps the same top-level keys across rows. When its
/// name is fixed, the diagnostic prefix is identical too. Values, nested
/// lists and all literal checks still belong to the individual row.
struct RowHeader {
    name: String,
    named: bool,
    at: String,
    kinds: Vec<&'static str>,
    counting: Vec<&'static str>,
}

impl RowHeader {
    const KINDS: [&str; 11] = [
        "any",
        "all",
        "if",
        "at_most",
        "at_least",
        "exactly",
        "all_different",
        "odd",
        "even",
        "apart",
        "allowed",
    ];

    fn read(i: usize, fields: &serde_json::Map<String, Value>) -> Result<Self, String> {
        let (name, named, at) = Problem::named(i, fields)?;
        let kinds: Vec<&str> = Self::KINDS
            .into_iter()
            .filter(|k| fields.contains_key(*k))
            .collect();
        // Counting may have a condition, and both ends at once.
        let counts = ["at_most", "at_least", "exactly"];
        let counting = if kinds.iter().all(|k| *k == "if" || counts.contains(k)) {
            kinds
                .iter()
                .copied()
                .filter(|k| counts.contains(k))
                .collect()
        } else {
            vec![]
        };
        Ok(Self {
            name,
            named,
            at,
            kinds,
            counting,
        })
    }
}

impl Problem {
    /// Read a request. The error says what to change, in terms of the request.
    pub fn parse(request: &Value) -> Result<Self, String> {
        let fields = request
            .as_object()
            .ok_or("the arguments are a JSON object")?;
        if let Some(k) = fields.keys().find(|k| !FIELDS.contains(&k.as_str())) {
            return Err(format!(
                "unknown field \"{k}\"; the fields are {}",
                FIELDS.join(", ")
            ));
        }
        let names = Names::read(fields.get("sets"), fields.get("maps"))?;
        let mut p = Problem {
            source: Arc::new(()),
            largest_map: names.maps.values().map(|plan| plan.places.len()).max(),
            facts: vec![],
            fact_at: HashMap::new(),
            choices: vec![],
            choice_at: BTreeMap::new(),
            numbers: vec![],
            number_at: HashMap::new(),
            constraints: vec![],
            local: populate::LocalRules::default(),
            objective: None,
            ideal: 0,
            solutions: 1,
            differ: 1,
            draw: None,
            show: vec![],
            seed: 0,
            counted: 0,
        };
        if p.placement_only()
            && (names.maps.len() != 1
                || !fields.contains_key("numbers")
                || fields.contains_key("choices")
                || fields.contains_key("minimize")
                || fields.contains_key("maximize")
                || fields
                    .get("solutions")
                    .is_some_and(|v| v.as_u64() != Some(1)))
        {
            return Err("a large linked map requires one direct area layout with numbers, without choices or an objective".into());
        }
        if let Some(choices) = fields.get("choices") {
            p.read_choices(&names, choices)?;
        }
        if let Some(numbers) = fields.get("numbers") {
            p.read_numbers(&names, numbers)?;
        }
        if p.placement_only() && p.numbers.is_empty() {
            return Err("a large linked map requires at least one declared number".into());
        }
        let none = vec![];
        let constraints = match fields.get("constraints") {
            None => &none,
            Some(c) => c
                .as_array()
                .ok_or("\"constraints\" is a list of constraint objects")?,
        };
        for (i, c) in constraints.iter().enumerate() {
            p.read_constraint(&names, i, c)?;
        }
        p.objective = match (fields.get("minimize"), fields.get("maximize")) {
            (Some(_), Some(_)) => return Err("give \"minimize\" or \"maximize\", not both".into()),
            (Some(v), None) => Some((Sense::Minimize, p.terms(&names, v, "\"minimize\"")?)),
            (None, Some(v)) => Some((Sense::Maximize, p.terms(&names, v, "\"maximize\"")?)),
            (None, None) => None,
        };
        if let Some((sense, of)) = &p.objective {
            p.ideal = p.checked_ideal(*sense, of)?;
        }
        if let Some(n) = fields.get("solutions") {
            let n = n
                .as_u64()
                .filter(|n| (1..=MAX_SOLUTIONS as u64).contains(n))
                .ok_or_else(|| {
                    format!("\"solutions\" is a whole number from 1 to {MAX_SOLUTIONS}")
                })?;
            p.solutions = n as usize;
        }
        if let Some(seed) = fields.get("seed") {
            p.seed = seed
                .as_u64()
                .ok_or("\"seed\" is a whole number, 0 or more")?;
        }
        if let Some(n) = fields.get("differ") {
            p.differ = n
                .as_u64()
                .filter(|n| (1..=MAX_FACTS as u64).contains(n))
                .ok_or_else(|| format!("\"differ\" is a whole number from 1 to {MAX_FACTS}"))?
                as usize;
        }
        if let Some(show) = fields.get("show") {
            p.show = show
                .as_array()
                .and_then(|a| a.iter().map(|s| Some(s.as_str()?.trim().to_string())).collect())
                .ok_or("\"show\" lists the names to write out; \"chest_*\" stands for all that begin so")?;
        }
        if let Some(draw) = fields.get("draw") {
            p.read_drawing(&names, draw)?;
        }
        // Name lookup ends with the drawing. Keep the original display order
        // in facts and numbers, without retaining their parsing indexes.
        drop(names);
        if p.placement_only() {
            // A linked map cannot be drawn. Its indexes own the only copies
            // of the names until here. Move them back in declaration order.
            p.facts.resize_with(p.fact_at.len(), String::new);
            for (name, i) in std::mem::take(&mut p.fact_at) {
                p.facts[i] = name;
            }
            for (name, i) in std::mem::take(&mut p.number_at) {
                p.numbers[i].name = name;
            }
        } else {
            p.fact_at = HashMap::new();
            p.number_at = HashMap::new();
        }
        // The encoded-size check applies to requests that can reach the
        // compiler. Large maps only use the bounded rows and literals above.
        if !p.placement_only() {
            p.fits()?;
        }
        Ok(p)
    }

    /// Every possible value, its negation and its offset from the free optimum
    /// must fit. Checking only the optimum misses an overflowing opposite end.
    fn checked_ideal(&self, sense: Sense, of: &[(i64, Item)]) -> Result<i64, String> {
        let (mut low, mut high) = (0i128, 0i128);
        for &(weight, item) in of {
            let (min, max) = match item {
                Item::Lit(_) => (0, 1),
                Item::Number(n) => (self.numbers[n].min, self.numbers[n].max),
            };
            let [a, b] = [min, max].map(|v| i128::from(weight) * i128::from(v));
            low += a.min(b);
            high += a.max(b);
        }
        let limit = i128::from(i64::MAX);
        if low < -limit || high > limit || high - low > limit {
            return Err("objective range too large: use smaller units or weights".into());
        }
        Ok(match sense {
            Sense::Minimize => low as i64,
            Sense::Maximize => high as i64,
        })
    }

    /// Refuse a request whose clauses would not fit in memory, naming what weighs most.
    pub(super) fn fits(&self) -> Result<(), String> {
        // Keep the first heaviest entry, but format its label only on refusal.
        enum Entry {
            Constraint(usize),
            Objective(&'static str),
        }
        let constraints = self
            .constraints
            .iter()
            .enumerate()
            .map(|(i, c)| (Entry::Constraint(i), self.weight(&c.kind)));
        let objective = self.objective.iter().map(|(sense, of)| {
            let name = match sense {
                Sense::Minimize => "\"minimize\"",
                Sense::Maximize => "\"maximize\"",
            };
            let plain = of.iter().all(|t| matches!(t, (1, Item::Lit(_))));
            let weight = if plain {
                halves_weight(of.len(), of.len()).min(MAX_COUNT)
            } else {
                self.span_of(of)
            };
            (Entry::Objective(name), weight)
        });
        let (mut total, mut heaviest) = (0usize, (Entry::Constraint(0), 0));
        for (entry, weight) in constraints.chain(objective) {
            total = total.saturating_add(weight);
            if weight > heaviest.1 {
                heaviest = (entry, weight);
            }
        }
        if total <= MAX_ENCODED {
            return Ok(());
        }
        let name = match heaviest.0 {
            Entry::Objective(name) => name.to_owned(),
            Entry::Constraint(i) => {
                let c = &self.constraints[i];
                if c.named {
                    format!("constraint {} (\"{}\")", i + 1, c.name)
                } else {
                    format!("constraint {}", i + 1)
                }
            }
        };
        Err(format!(
            "the request is too large once written out; {name} weighs most: list fewer literals \
             in it, or split it"
        ))
    }

    /// Literals of the clauses a constraint compiles to, estimated from above.
    pub(super) fn weight(&self, kind: &Kind) -> usize {
        match kind {
            Kind::Any(of) | Kind::All(of) => of.len(),
            Kind::If { when, then, any } => {
                if *any {
                    when.len() + then.len()
                } else {
                    then.len().saturating_mul(when.len() + 1)
                }
            }
            Kind::Count { when, min, max, of } => {
                let n = of.len();
                let written = count_weight(n, *min, *max);
                if written > MAX_COUNT {
                    // A sum uses a single guard defined by Compiled::both.
                    return (2 * n).saturating_add(guard_weight(when));
                }
                if *min > n {
                    // The single empty clause becomes the negated guard.
                    return when.len();
                }
                // Every emitted clause carries a copy of every condition.
                // For a nontrivial upper bound each clause has at least one
                // literal before the guard is added, so its literal budget
                // also bounds the number of copies.
                let lower = match *min {
                    0 => 0,
                    1 => 1,
                    m => at_most_weight(n, n - m),
                };
                let copies = lower.saturating_add(at_most_weight(n, *max));
                written.saturating_add(when.len().saturating_mul(copies))
            }
            // For each value, at most one of the choices listed: pairwise up to PAIRWISE.
            Kind::AllDifferent(choices) => choices
                .iter()
                .map(|&c| self.choices[c].values.len() * PAIRWISE)
                .fold(0, usize::saturating_add),
            Kind::Parity { of, .. } => of.len() * 12,
            Kind::Sum { when, of, .. } => self
                .span_of(of)
                .saturating_mul(2)
                .saturating_add(guard_weight(when)),
            Kind::Connected { places, links, .. } => 8 * (places.len() + links.len()),
            Kind::Apart { blocks, .. } => {
                // Each pair: one sum per axis and side, over what each block's place spans.
                let each: Vec<usize> = blocks
                    .iter()
                    .map(|b| {
                        let of = |m: Measure| match m {
                            Measure::Fixed(_) => 0,
                            Measure::Number(n) => self.width(n),
                        };
                        b.axes
                            .iter()
                            .map(|&(at, size)| 4 + 2 * of(at) + of(size))
                            .sum()
                    })
                    .collect();
                each.iter()
                    .fold(0usize, |a, &b| a.saturating_add(b))
                    .saturating_mul(blocks.len())
            }
            Kind::Allowed { choices, rows } => {
                let values: usize = choices.iter().map(|&c| self.choices[c].values.len()).sum();
                2 * values + 4 * rows.len() * choices.len()
            }
        }
    }

    /// How many values a number can take, less one: the variables it takes.
    pub(super) fn width(&self, n: usize) -> usize {
        (self.numbers[n].max - self.numbers[n].min) as usize
    }

    pub(super) fn span_of(&self, of: &[(i64, Item)]) -> usize {
        of.iter()
            .map(|(_, item)| match item {
                Item::Lit(_) => 1,
                Item::Number(n) => self.width(*n),
            })
            .fold(0, usize::saturating_add)
    }

    /// Choices as `{"name": ["value", …]}` or as `[{"name": …, "values": […]}]`, each entry
    /// of a list possibly one per case of a `for`.
    pub(super) fn read_choices(&mut self, names: &Names, choices: &Value) -> Result<(), String> {
        const SHAPE: &str = "\"choices\" lists each choice with its values: \
                             [{\"name\": \"boss_room\", \"values\": [\"crypt\", \"tower\"]}]";
        let pairs: Vec<(Cow<'_, str>, Cow<'_, Value>)> = match choices {
            Value::Object(map) => map
                .iter()
                .map(|(k, v)| (Cow::Borrowed(k.as_str()), Cow::Borrowed(v)))
                .collect(),
            Value::Array(list) => {
                let mut pairs = vec![];
                for (i, c) in list.iter().enumerate() {
                    names.visit_cases(c, &format!("choice {}", i + 1), false, |c, _| {
                        let name = c.get("name").and_then(Value::as_str);
                        let exact = c.as_object().is_some_and(|o| o.len() == 2);
                        let (name, values) =
                            name.zip(c.get("values")).filter(|_| exact).ok_or(SHAPE)?;
                        if pairs.len() <= MAX_CHOICES {
                            pairs.push((Cow::Owned(name.to_string()), Cow::Owned(values.clone())));
                        }
                        Ok(())
                    })?;
                    if pairs.len() > MAX_CHOICES {
                        break;
                    }
                }
                pairs
            }
            _ => return Err(SHAPE.into()),
        };
        if pairs.len() > MAX_CHOICES {
            return Err(format!("at most {MAX_CHOICES} choices"));
        }
        for (raw, values) in &pairs {
            let name = name_of(raw).map_err(|e| format!("choice \"{raw}\": {e}"))?;
            if self.choice_at.contains_key(name) {
                return Err(format!("the choice \"{name}\" is declared twice"));
            }
            let values = names.values(values, &format!("choice \"{name}\""))?;
            let values = values
                .as_array()
                .filter(|v| !v.is_empty() && v.len() <= MAX_VALUES)
                .ok_or_else(|| {
                    format!("choice \"{name}\": its values are a list of 1 to {MAX_VALUES} names")
                })?;
            let mut list: Vec<String> = Vec::with_capacity(values.len());
            let mut at = BTreeMap::new();
            for v in values {
                let v = match v {
                    Value::String(v) => Cow::Borrowed(v.as_str()),
                    Value::Number(v) => Cow::Owned(v.to_string()),
                    _ => return Err(format!("choice \"{name}\": each value is a string")),
                };
                let v =
                    name_of(&v).map_err(|e| format!("choice \"{name}\", value \"{v}\": {e}"))?;
                if at.insert(v.to_owned(), list.len()).is_some() {
                    return Err(format!(
                        "choice \"{name}\": the value \"{v}\" is listed twice"
                    ));
                }
                list.push(v.to_owned());
            }
            self.counted += list.len();
            self.choice_at.insert(name.to_owned(), self.choices.len());
            self.choices.push(Choice {
                name: name.to_owned(),
                values: list,
                at,
            });
        }
        if self.counted > MAX_LITERALS {
            return Err(format!("at most {MAX_LITERALS} values and literals in all"));
        }
        Ok(())
    }

    /// `[{"name": "hp", "min": 10, "max": 200}]`, each entry possibly one per case of a `for`.
    pub(super) fn read_numbers(&mut self, names: &Names, numbers: &Value) -> Result<(), String> {
        const SHAPE: &str = "\"numbers\" lists whole numbers with their range: \
                             [{\"name\": \"hp\", \"min\": 10, \"max\": 200}]";
        let mut all = 0usize;
        let wide = self.wide_map();
        let limit = wide.map_or(MAX_NUMBERS, |n| MAX_NUMBERS.max(4 * n));
        for (i, n) in numbers.as_array().ok_or(SHAPE)?.iter().enumerate() {
            names.visit_cases(n, &format!("number {}", i + 1), wide.is_some(), |n, _| {
                let fields = n.as_object().filter(|o| o.len() == 3).ok_or(SHAPE)?;
                let bound = |k: &str| fields.get(k).and_then(whole);
                let raw = fields.get("name").and_then(Value::as_str).ok_or(SHAPE)?;
                let (min, max) = bound("min").zip(bound("max")).ok_or(SHAPE)?;
                let name = name_of(raw).map_err(|e| format!("number \"{raw}\": {e}"))?;
                if self.number_at.contains_key(name) || self.choice_at.contains_key(name) {
                    return Err(format!("\"{name}\" is declared twice"));
                }
                if min > max || min < -MAX_WEIGHT || max > MAX_WEIGHT || max - min > MAX_NUMBER {
                    return Err(format!(
                        "number \"{name}\": \"min\" is at most \"max\", and no more than \
                         {MAX_NUMBER} below it; both must lie between -{MAX_WEIGHT} and {MAX_WEIGHT}; count in larger units otherwise"
                    ));
                }
                all = all.saturating_add((max - min) as usize);
                if self.placement_only() && self.numbers.len() >= MAX_NUMBERS {
                    return Err(format!("at most {MAX_NUMBERS} numbers on a large linked map"));
                }
                if all > limit {
                    return Err(format!(
                        "the numbers take more than {limit} values in all: narrow their \
                         ranges or count in larger units"
                    ));
                }
                self.number_at.insert(name.to_owned(), self.numbers.len());
                self.numbers.push(Range {
                    name: if self.placement_only() { String::new() } else { name.to_owned() },
                    min,
                    max,
                });
                Ok(())
            })?;
        }
        Ok(())
    }

    /// `{"map": "cave", "as": [["#", "wall_{p}"], ["K", "key={p}"]], "else": "."}`.
    pub(super) fn read_drawing(&mut self, names: &Names, draw: &Value) -> Result<(), String> {
        const SHAPE: &str = "\"draw\" shows a grid with each solution: {\"map\": \"cave\", \
                             \"as\": [[\"#\", \"wall_{p}\"], [\"K\", \"key={p}\"]], \"else\": \".\"}; \
                             {p} is the place, and the first that holds is shown";
        let fields = draw.as_object().ok_or(SHAPE)?;
        if fields
            .keys()
            .any(|k| !["map", "as", "else"].contains(&k.as_str()))
        {
            return Err(SHAPE.into());
        }
        let one = |v: &Value| -> Option<char> {
            let mut c = v.as_str()?.chars();
            c.next().filter(|x| c.next().is_none() && !x.is_control())
        };
        let map = fields.get("map").and_then(Value::as_str).ok_or(SHAPE)?;
        let plan = names.map(map, "\"draw\"")?;
        let (width, _) = plan
            .grid
            .ok_or("\"draw\" shows a grid, and this map is not one")?;
        let other = fields.get("else").map_or(Some('.'), one).ok_or(SHAPE)?;
        let mut marks = vec![];
        for m in fields.get("as").and_then(Value::as_array).ok_or(SHAPE)? {
            let [symbol, literal] = &m.as_array().ok_or(SHAPE)?[..] else {
                return Err(SHAPE.into());
            };
            marks.push((one(symbol).ok_or(SHAPE)?, literal.as_str().ok_or(SHAPE)?));
        }
        let mut cells = Vec::with_capacity(plan.places.len());
        let facts = self.facts.len();
        let mut filled = String::new();
        for p in &plan.places {
            let mut cell = vec![];
            for &(symbol, literal) in &marks {
                expand::fill_map(literal, &[("p", p)], "\"draw\"", &mut filled)?;
                // A place that is not one of the choice's values just never shows it.
                match self.literal_str(&filled, "\"draw\"") {
                    Ok(l) => cell.push((symbol, l)),
                    Err(e) if !e.contains("is not a value of") => return Err(e),
                    Err(_) => {}
                }
            }
            cells.push(cell);
        }
        if self.facts.len() > facts {
            return Err(format!(
                "\"draw\": no constraint speaks of \"{}\"",
                self.facts[facts]
            ));
        }
        self.draw = Some(Drawing {
            width,
            cells,
            other,
        });
        Ok(())
    }

    /// "hp>=30" and the like, when what comes first is a declared number.
    pub(super) fn comparison(&self, body: &str, at: &str) -> Result<Option<Lit>, String> {
        for op in [">=", "<=", "=", ">", "<"] {
            let Some((name, value)) = body.split_once(op) else {
                continue;
            };
            let (name, value) = (name.trim(), value.trim());
            let Some(&n) = self.number_at.get(name) else {
                // "=" may still be a choice's; the others compare numbers only.
                if op != "=" && value.parse::<i64>().is_ok() {
                    return Err(format!(
                        "{at}: \"{name}\" in \"{body}\" is not a declared number: declare it in \
                         \"numbers\" with its range"
                    ));
                }
                return Ok(None);
            };
            let v = value.parse::<i64>().map_err(|_| {
                format!(
                    "{at}: \"{body}\" compares a number to a whole number; to compare two \
                         numbers, use at_least / at_most with \"of\": [\"a\", \"-b\"]"
                )
            })?;
            let Range { min, max, .. } = self.numbers[n];
            let from = |v: i64, holds: bool| {
                if v <= min || v > max {
                    Lit {
                        atom: Atom::Always,
                        holds: (v <= min) == holds,
                    }
                } else {
                    Lit {
                        atom: Atom::AtLeast(n, v),
                        holds,
                    }
                }
            };
            return Ok(Some(match op {
                ">=" => from(v, true),
                ">" => from(v.saturating_add(1), true),
                "<" => from(v, false),
                "<=" => from(v.saturating_add(1), false),
                _ if v < min || v > max => Lit {
                    atom: Atom::Always,
                    holds: false,
                },
                _ if min == max => Lit {
                    atom: Atom::Always,
                    holds: true,
                },
                _ if v == min => from(v + 1, false),
                _ if v == max => from(v, true),
                _ => Lit {
                    atom: Atom::Equal(n, v),
                    holds: true,
                },
            }));
        }
        Ok(None)
    }

    /// "3*chest", "-hp", "hp" or a literal: what a sum counts, and how much for.
    pub(super) fn term(&mut self, value: &Value, at: &str) -> Result<(i64, Item), String> {
        let raw = value.as_str().unwrap_or_default().trim();
        let (mut weight, mut body) = (1i64, raw);
        if let Some((n, rest)) = raw.split_once('*') {
            if let Ok(n) = n.trim().parse::<i64>() {
                if !(-MAX_WEIGHT..=MAX_WEIGHT).contains(&n) {
                    return Err(format!("{at}: \"{raw}\": a weight is at most {MAX_WEIGHT}"));
                }
                (weight, body) = (n, rest.trim());
            }
        } else if let Some(rest) = raw.strip_prefix('-') {
            if self.number_at.contains_key(rest.trim()) {
                (weight, body) = (-1, rest.trim());
            }
        }
        if let Some(&n) = self.number_at.get(body) {
            self.counted += 1;
            if self.placement_only() && self.counted > self.literal_limit() {
                return Err(format!(
                    "at most {} values and literals in all",
                    self.literal_limit()
                ));
            }
            return Ok((weight, Item::Number(n)));
        }
        if body.len() == raw.len() {
            return Ok((1, Item::Lit(self.literal(value, at)?)));
        }
        Ok((
            weight,
            Item::Lit(self.literal(&Value::String(body.into()), at)?),
        ))
    }

    pub(super) fn terms(
        &mut self,
        names: &Names,
        value: &Value,
        at: &str,
    ) -> Result<Vec<(i64, Item)>, String> {
        let list = names.put(value, &BTreeMap::new(), at)?;
        let list = list
            .as_array()
            .ok_or_else(|| format!("{at}: a list of literals or weighted terms"))?;
        list.iter().map(|v| self.term(v, at)).collect()
    }

    pub(super) fn declared(&self) -> String {
        if self.choices.is_empty() {
            "no choice is declared: declare it in \"choices\"".into()
        } else {
            let names: Vec<&str> = self.choices.iter().map(|c| c.name.as_str()).collect();
            format!("declared choices: {}", some_of(&names))
        }
    }

    pub(super) fn literal(&mut self, value: &Value, at: &str) -> Result<Lit, String> {
        let raw = value.as_str().ok_or_else(|| {
            format!("{at}: each literal is a string: \"lit\", \"!lit\" or \"choice=value\"")
        })?;
        self.literal_str(raw, at)
    }

    fn literal_str(&mut self, raw: &str, at: &str) -> Result<Lit, String> {
        self.counted += 1;
        if self.counted > self.literal_limit() {
            return Err(format!(
                "at most {} values and literals in all",
                self.literal_limit()
            ));
        }
        let (holds, body) = match raw.trim_start().strip_prefix('!') {
            Some(rest) => (false, rest),
            None => (true, raw),
        };
        if let Some(l) = self.comparison(body, at)? {
            return Ok(Lit {
                holds: l.holds == holds,
                ..l
            });
        }
        if let Some((choice, value)) = body.split_once('=') {
            let (choice, value) = (choice.trim(), value.trim());
            let Some(&c) = self.choice_at.get(choice) else {
                return Err(format!(
                    "{at}: \"{choice}\" in \"{raw}\" is not a declared choice ({})",
                    self.declared()
                ));
            };
            let Some(&j) = self.choices[c].at.get(value) else {
                return Err(format!(
                    "{at}: \"{value}\" is not a value of \"{choice}\" (its values: {})",
                    some_of(&self.choices[c].values)
                ));
            };
            return Ok(Lit {
                atom: Atom::Pick(c, j),
                holds,
            });
        }
        let name = name_of(body).map_err(|e| format!("{at}: \"{raw}\": {e}"))?;
        if self.choice_at.contains_key(name) {
            return Err(format!(
                "{at}: \"{name}\" is a choice: write \"{name}=<one of its values>\""
            ));
        }
        if self.number_at.contains_key(name) {
            return Err(format!(
                "{at}: \"{name}\" is a number: compare it, as in \"{name}>=3\"; it stands alone \
                 only in \"of\", \"minimize\" and \"maximize\""
            ));
        }
        let i = match self.fact_at.get(name) {
            Some(&i) => i,
            None => {
                let limit = if self.placement_only() {
                    2 * self.wide_map().unwrap_or(MAX_FACTS)
                } else {
                    MAX_FACTS
                };
                let i = self.fact_at.len();
                if i >= limit {
                    return Err(format!("at most {limit} facts"));
                }
                self.fact_at.insert(name.to_owned(), i);
                if !self.placement_only() {
                    self.facts.push(name.to_owned());
                }
                i
            }
        };
        Ok(Lit {
            atom: Atom::Fact(i),
            holds,
        })
    }

    pub(super) fn literals(&mut self, value: &Value, at: &str) -> Result<Vec<Lit>, String> {
        let list = value
            .as_array()
            .ok_or_else(|| format!("{at}: a list of literals"))?;
        let mut result = Vec::with_capacity(list.len().min(64));
        for v in list {
            result.push(self.literal(v, at)?);
        }
        Ok(result)
    }

    fn keep_constraint(&mut self, mut c: Constraint, which: &str) {
        if self.placement_only() && self.local.store(&c.kind) {
            return;
        }
        if !which.is_empty() {
            c.name.reserve_exact(which.len() + 3);
            c.name.push_str(" [");
            c.name.push_str(which);
            c.name.push(']');
            c.case_len = which.len();
        }
        self.constraints.push(c);
    }

    /// One entry of `constraints`: a constraint, or one per case of its `for`.
    pub(super) fn read_constraint(
        &mut self,
        names: &Names,
        i: usize,
        value: &Value,
    ) -> Result<(), String> {
        let large = self.placement_only();
        let limit = if large {
            4 * self.wide_map().unwrap_or(MAX_CONSTRAINTS)
        } else {
            MAX_CONSTRAINTS
        };
        if large
            && (value.get("connected").is_some()
                || !["all", "at_least", "at_most", "exactly", "if"]
                    .iter()
                    .any(|k| value.get(k).is_some()))
        {
            return Err(format!(
                "constraint {}: a large linked map accepts only local bounds, quotas, exclusions and protection rules",
                i + 1
            ));
        }
        let check_room = |n: usize| {
            if n >= limit {
                Err(format!("at most {limit} constraints"))
            } else {
                Ok(())
            }
        };
        // A map is named in the constraint, and its places and links are filled in here.
        if value.get("connected").is_some() {
            if value.get("for").is_some() {
                return Err(format!(
                    "constraint {}: \"connected\" already speaks of a whole map: no \"for\"",
                    i + 1
                ));
            }
            check_room(self.constraints.len() + self.local.len())?;
            let c = self.connected(names, i, value)?;
            self.keep_constraint(c, "");
            return Ok(());
        }
        if !expand::needs_expansion(value) {
            check_room(self.constraints.len() + self.local.len())?;
            let c = self.constraint(i, value, None)?;
            self.keep_constraint(c, "");
            return Ok(());
        }
        // An empty domain must not validate the row, and expansion
        // errors take precedence. Leave invalid or varying labels to the
        // regular reader, which reports the precise case on failure.
        let header = value
            .as_object()
            .filter(|o| self.largest_map.is_some() && o.contains_key("for"))
            .filter(|o| !o.get("name").is_some_and(expand::needs_expansion))
            .and_then(|o| RowHeader::read(i, o).ok());
        names.visit_cases(
            value,
            &format!("constraint {}", i + 1),
            large,
            |case, which| {
                check_room(self.constraints.len() + self.local.len())?;
                let c = self.constraint(i, case, header.as_ref()).map_err(|e| {
                    if which.is_empty() {
                        e
                    } else {
                        format!("{e} [{which}]")
                    }
                })?;
                self.keep_constraint(c, which);
                Ok(())
            },
        )
    }

    /// The name of a constraint, and how an error speaks of it.
    pub(super) fn named(
        i: usize,
        fields: &serde_json::Map<String, Value>,
    ) -> Result<(String, bool, String), String> {
        let at = format!("constraint {}", i + 1);
        let named = fields.contains_key("name");
        let name = match fields.get("name") {
            None => format!("#{}", i + 1),
            Some(n) => n
                .as_str()
                .map(str::trim)
                .filter(|n| !n.is_empty() && n.chars().count() <= 80)
                .ok_or_else(|| format!("{at}: \"name\" is a short text"))?
                .to_string(),
        };
        let at = if named {
            format!("{at} (\"{name}\")")
        } else {
            at
        };
        Ok((name, named, at))
    }

    /// `{"connected": "cave", "places": "floor_{p}", "links": "door_{a}_{b}", "from": "0,0"}`.
    pub(super) fn connected(
        &mut self,
        names: &Names,
        i: usize,
        value: &Value,
    ) -> Result<Constraint, String> {
        const SHAPE: &str = "\"connected\" names a map, with \"places\": the literal that says \
                             place {p} is in use, such as \"floor_{p}\"; \"links\", if passing \
                             from {a} to {b} takes one, such as \"door_{a}_{b}\"; \"from\", the \
                             place all the others are reached from";
        let fields = value.as_object().ok_or(SHAPE)?;
        let (name, named, at) = Self::named(i, fields)?;
        let allowed = ["name", "connected", "places", "links", "from"];
        if let Some(k) = fields.keys().find(|k| !allowed.contains(&k.as_str())) {
            return Err(format!(
                "{at}: \"{k}\" does not go with \"connected\". {SHAPE}"
            ));
        }
        let word = |k: &str| match fields.get(k) {
            None => Ok(None),
            Some(v) => v
                .as_str()
                .map(Some)
                .ok_or_else(|| format!("{at}: \"{k}\" is a string. {SHAPE}")),
        };
        let map = word("connected")?.unwrap_or_default().trim();
        let plan = names.map(map, &at)?;
        let template = word("places")?.ok_or_else(|| format!("{at}: {SHAPE}"))?;
        let mut places = Vec::with_capacity(plan.places.len());
        let mut filled = String::new();
        for p in &plan.places {
            expand::fill_map(template, &[("p", p)], &at, &mut filled)?;
            places.push(self.literal_str(&filled, &at)?);
        }
        let template = word("links")?;
        let mut links = Vec::with_capacity(plan.links.len());
        for &(a, b) in &plan.links {
            let open = match template {
                None => None,
                Some(t) => {
                    let ends = [
                        ("a", plan.places[a].as_str()),
                        ("b", plan.places[b].as_str()),
                    ];
                    expand::fill_map(t, &ends, &at, &mut filled)?;
                    Some(self.literal_str(&filled, &at)?)
                }
            };
            links.push((a, b, open));
        }
        let from = match word("from")? {
            None => None,
            Some(p) => Some(*plan.at.get(p.trim()).ok_or_else(|| {
                format!("{at}: \"from\": \"{p}\" is not a place of the map \"{map}\"")
            })?),
        };
        Ok(Constraint {
            input: i,
            name,
            named,
            case_len: 0,
            kind: Kind::Connected {
                places,
                links,
                from,
            },
        })
    }

    pub(super) fn measure(
        &self,
        v: Option<&Value>,
        what: &str,
        at: &str,
    ) -> Result<Measure, String> {
        let v = v.ok_or_else(|| format!("{at}: each block has its \"{what}\""))?;
        if let Some(n) = whole(v).filter(|n| (-MAX_WEIGHT..=MAX_WEIGHT).contains(n)) {
            return Ok(Measure::Fixed(n));
        }
        v.as_str()
            .and_then(|s| self.number_at.get(s.trim()))
            .map(|&n| Measure::Number(n))
            .ok_or_else(|| {
                format!(
                    "{at}: \"{what}\" is a whole number or the name of a declared number, not {v}"
                )
            })
    }

    fn constraint(
        &mut self,
        i: usize,
        value: &Value,
        cached: Option<&RowHeader>,
    ) -> Result<Constraint, String> {
        let fields = value.as_object().ok_or_else(|| {
            format!("constraint {}: an object such as {{\"name\": \"few traps\", \"at_most\": 2, \"of\": [\"a\", \"b\", \"c\"]}}", i + 1)
        })?;
        let (name, named, kind) = match cached {
            Some(h) => (h.name.clone(), h.named, self.row_kind(fields, h)?),
            None => {
                let h = RowHeader::read(i, fields)?;
                let kind = self.row_kind(fields, &h)?;
                (h.name, h.named, kind)
            }
        };
        Ok(Constraint {
            input: i,
            name,
            named,
            case_len: 0,
            kind,
        })
    }

    fn row_kind(
        &mut self,
        fields: &serde_json::Map<String, Value>,
        header: &RowHeader,
    ) -> Result<Kind, String> {
        let RowHeader {
            kinds,
            counting,
            at,
            ..
        } = header;
        if !counting.is_empty() {
            return self.counting(fields, counting, at);
        }
        let [kind] = kinds[..] else {
            let found = if kinds.is_empty() {
                "none".to_string()
            } else {
                kinds.join(", ")
            };
            return Err(format!(
                "{at}: give exactly one of {}, connected (found: {found})",
                RowHeader::KINDS.join(", ")
            ));
        };
        let allowed: &[&str] = match kind {
            "if" => &["name", "if", "then", "then_any"],
            "apart" => &["name", "apart", "gap"],
            "allowed" => &["name", "allowed", "of"],
            _ => &["name", kind],
        };
        if let Some(k) = fields.keys().find(|k| !allowed.contains(&k.as_str())) {
            return Err(format!(
                "{at}: \"{k}\" does not go with \"{kind}\" (its fields: {})",
                allowed.join(", ")
            ));
        }
        let kind = match kind {
            "any" => Kind::Any(self.literals(&fields["any"], at)?),
            "all" => Kind::All(self.literals(&fields["all"], at)?),
            "if" => {
                let when = self.literals(&fields["if"], at)?;
                let (then, any) = match (fields.get("then"), fields.get("then_any")) {
                    (Some(t), None) => (self.literals(t, at)?, false),
                    (None, Some(t)) => (self.literals(t, at)?, true),
                    _ => {
                        return Err(format!(
                            "{at}: \"if\" goes with \"then\" (all of them hold) or \
                             \"then_any\" (at least one holds), one of the two"
                        ));
                    }
                };
                Kind::If { when, then, any }
            }
            "apart" => {
                const SHAPE: &str = "\"apart\" lists blocks that do not overlap: \
                                     {\"x\": \"room1_x\", \"y\": \"room1_y\", \"w\": 8, \"h\": 6}, or \
                                     {\"x\": \"start\", \"w\": 3} along one axis; \"if\": a literal, \
                                     when a block may be left out";
                let mut blocks = vec![];
                let list = fields["apart"]
                    .as_array()
                    .ok_or_else(|| format!("{at}: {SHAPE}"))?;
                for b in list {
                    let o = b.as_object().ok_or_else(|| format!("{at}: {SHAPE}"))?;
                    let keys = ["x", "y", "w", "h", "if"];
                    if o.keys().any(|k| !keys.contains(&k.as_str())) {
                        return Err(format!("{at}: {SHAPE}"));
                    }
                    let mut axes = vec![(
                        self.measure(o.get("x"), "x", at)?,
                        self.measure(o.get("w"), "w", at)?,
                    )];
                    if o.contains_key("y") || o.contains_key("h") {
                        axes.push((
                            self.measure(o.get("y"), "y", at)?,
                            self.measure(o.get("h"), "h", at)?,
                        ));
                    }
                    let present = o.get("if").map(|l| self.literal(l, at)).transpose()?;
                    blocks.push(Block { axes, present });
                    self.counted += 4;
                }
                if blocks
                    .windows(2)
                    .any(|w| w[0].axes.len() != w[1].axes.len())
                {
                    return Err(format!("{at}: either every block has a \"y\" or none does"));
                }
                let gap = fields.get("gap").map_or(Some(0), whole);
                let gap = gap
                    .filter(|g| (0..=MAX_WEIGHT).contains(g))
                    .ok_or_else(|| format!("{at}: \"gap\" is a whole number, 0 or more"))?;
                Kind::Apart { blocks, gap }
            }
            "allowed" => {
                const SHAPE: &str = "\"allowed\" lists the rows of values the choices of \"of\" \
                                     may take together: {\"of\": [\"a\", \"b\"], \"allowed\": \
                                     [[\"sand\", \"water\"], [\"sand\", \"grass\"]]}";
                let choices: Vec<usize> = fields
                    .get("of")
                    .and_then(Value::as_array)
                    .ok_or_else(|| format!("{at}: {SHAPE}"))?
                    .iter()
                    .map(|c| self.choice(c, at))
                    .collect::<Result<_, _>>()?;
                let list = fields["allowed"]
                    .as_array()
                    .ok_or_else(|| format!("{at}: {SHAPE}"))?;
                let mut rows = vec![];
                for row in list {
                    let row = row
                        .as_array()
                        .filter(|r| r.len() == choices.len())
                        .ok_or_else(|| {
                            format!("{at}: each row has {} values. {SHAPE}", choices.len())
                        })?;
                    let mut values = vec![];
                    for (v, &c) in row.iter().zip(&choices) {
                        let v = v.as_str().unwrap_or_default().trim();
                        let choice = &self.choices[c];
                        values.push(*choice.at.get(v).ok_or_else(|| {
                            format!(
                                "{at}: \"{v}\" is not a value of \"{}\" (its values: {})",
                                choice.name,
                                some_of(&choice.values)
                            )
                        })?);
                    }
                    self.counted += values.len();
                    rows.push(values);
                }
                Kind::Allowed { choices, rows }
            }
            "all_different" => {
                let names = fields["all_different"]
                    .as_array()
                    .ok_or_else(|| format!("{at}: \"all_different\" lists choices"))?;
                let choices: Vec<usize> = names
                    .iter()
                    .map(|c| self.choice(c, at))
                    .collect::<Result<_, _>>()?;
                if self.counted > MAX_LITERALS {
                    return Err(format!("at most {MAX_LITERALS} values and literals in all"));
                }
                Kind::AllDifferent(choices)
            }
            parity => Kind::Parity {
                odd: parity == "odd",
                of: self.literals(&fields[parity], at)?,
            },
        };
        Ok(kind)
    }

    pub(super) fn choice(&mut self, name: &Value, at: &str) -> Result<usize, String> {
        self.counted += 1;
        let name = name
            .as_str()
            .map(str::trim)
            .ok_or_else(|| format!("{at}: a list of choice names"))?;
        self.choice_at.get(name).copied().ok_or_else(|| {
            format!(
                "{at}: \"{name}\" is not a declared choice ({})",
                self.declared()
            )
        })
    }

    /// `at_most`, `at_least`, `exactly`, with `of`, and `if` for a condition.
    pub(super) fn counting(
        &mut self,
        fields: &serde_json::Map<String, Value>,
        given: &[&str],
        at: &str,
    ) -> Result<Kind, String> {
        let alone = given.len() == 1 || given == ["at_most", "at_least"];
        let known =
            |k: &String| ["name", "if", "of"].contains(&k.as_str()) || given.contains(&k.as_str());
        if let Some(k) = fields.keys().find(|k| !known(k)) {
            return Err(format!(
                "{at}: \"{k}\" does not go with \"{}\" (its fields: name, if, {}, of)",
                given[0],
                given.join(", ")
            ));
        }
        if !alone {
            return Err(format!(
                "{at}: give one of at_most, at_least, exactly, or at_least with at_most"
            ));
        }
        let when = match fields.get("if") {
            None => vec![],
            Some(w) => self.literals(w, at)?,
        };
        let of = fields.get("of").ok_or_else(|| {
            format!(
                "{at}: \"{}\" counts the literals listed in \"of\"",
                given[0]
            )
        })?;
        let of = of
            .as_array()
            .ok_or_else(|| format!("{at}: a list of literals"))?;
        let weighted = of
            .iter()
            .any(|t| t.as_str().is_some_and(|t| t.contains('*')));
        let mut terms = Vec::with_capacity(of.len().min(64));
        for v in of {
            terms.push(self.term(v, at)?);
        }
        let of = terms;
        let (mut min, mut max) = (None, None);
        for &kind in given {
            let k = whole(&fields[kind])
                .filter(|k| (-MAX_WEIGHT * 1_000..=MAX_WEIGHT * 1_000).contains(k))
                .ok_or_else(|| format!("{at}: \"{kind}\" is a whole number"))?;
            if kind != "at_least" {
                max = Some(k);
            }
            if kind != "at_most" {
                min = Some(k);
            }
        }
        // One for each literal that holds: a plain count.
        let mut literals = Vec::with_capacity(of.len().min(64));
        for &(weight, item) in &of {
            let (1, Item::Lit(l)) = (weight, item) else {
                break;
            };
            literals.push(l);
        }
        let plain = (literals.len() == of.len()).then_some(literals);
        let negative = min.into_iter().chain(max).find(|k| *k < 0);
        Ok(match plain {
            Some(_) if negative.is_some() && !weighted => {
                return Err(format!(
                    "{at}: a count is a whole number, not {}",
                    negative.unwrap_or(0)
                ));
            }
            Some(of) if negative.is_none() => Kind::Count {
                when,
                // Even on 32-bit hosts, a bound above any possible count must
                // stay above it, including when it exceeds usize::MAX.
                min: usize::try_from(min.unwrap_or(0)).unwrap_or(usize::MAX),
                max: max
                    .and_then(|k| usize::try_from(k).ok())
                    .unwrap_or(usize::MAX),
                of,
            },
            _ => Kind::Sum { when, min, max, of },
        })
    }

    /// Solve, within the work allowed to one call. Keep this problem or
    /// a clone of it to render the answer. Parsing again creates a fresh
    /// source even if the request has the same spelling.
    pub fn solve(&self) -> Answer {
        if let Some(layout) = self.populate_map() {
            let mut answer = Answer::unknown(self, 0);
            answer.status = Status::Solved;
            answer.solutions.push(layout);
            return answer;
        }
        // The large format has no compiled representation. A missed layout
        // is not an impossibility proof and must never enter the fallback.
        if self.placement_only() {
            return Answer::unknown(self, 0);
        }
        let mut engine = Engine::new(self);
        match engine.answer() {
            Ok(answer) => answer,
            // The solver refuses only malformed input, which compiling never builds.
            Err(_) => Answer::unknown(self, engine.spent),
        }
    }
}
