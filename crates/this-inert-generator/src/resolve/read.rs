//! A request, read into a theory. An error says what to change, in terms of the request.
use super::*;

const FIELDS: [&str; 8] = [
    "choices",
    "known",
    "assumed",
    "rules",
    "what_if",
    "why",
    "repairs",
    "consequences",
];
const RULE_FIELDS: [&str; 11] = [
    "name", "trust", "if", "then", "then_any", "never", "any", "at_most", "at_least", "exactly",
    "of",
];
const LITERAL: &str = "each literal is a string: \"claim\", \"!claim\" or \"choice=value\"";

fn list<'a>(value: &'a Value, at: &str) -> Result<&'a Vec<Value>, String> {
    value
        .as_array()
        .ok_or_else(|| format!("{at}: a list of literals"))
}

impl Theory {
    fn read_lit(&mut self, value: &Value, at: &str) -> Result<Lit, String> {
        let raw = value.as_str().ok_or_else(|| format!("{at}: {LITERAL}"))?;
        self.lit(raw).map_err(|e| format!("{at}: \"{raw}\": {e}"))
    }

    fn read_lits(&mut self, value: &Value, at: &str) -> Result<Vec<Lit>, String> {
        list(value, at)?
            .iter()
            .map(|v| self.read_lit(v, at))
            .collect()
    }

    /// Choices as `{"name": ["value", …]}` or as `[{"name": …, "values": […]}]`.
    fn read_choices(&mut self, choices: &Value) -> Result<(), String> {
        const SHAPE: &str = "\"choices\" lists each choice with its values: \
                             [{\"name\": \"culprit\", \"values\": [\"butler\", \"maid\"]}]";
        let pairs: Vec<(&str, &Value)> = match choices {
            Value::Object(map) => map.iter().map(|(k, v)| (k.as_str(), v)).collect(),
            Value::Array(list) => list
                .iter()
                .map(|c| {
                    let name = c.get("name").and_then(Value::as_str);
                    let values = c.get("values");
                    let exact = c.as_object().is_some_and(|o| o.len() == 2);
                    name.zip(values).filter(|_| exact).ok_or(SHAPE)
                })
                .collect::<Result<_, _>>()?,
            _ => return Err(SHAPE.into()),
        };
        for (name, values) in pairs {
            let values: Vec<&str> = values
                .as_array()
                .and_then(|list| list.iter().map(Value::as_str).collect())
                .ok_or_else(|| format!("choice \"{name}\": its values are a list of names"))?;
            self.choice(name, &values)?;
        }
        Ok(())
    }

    fn read_trust(value: &Value, at: &str) -> Result<u32, String> {
        value
            .as_u64()
            .filter(|n| (1..=u64::from(MAX_TRUST)).contains(n))
            .map(|n| n as u32)
            .ok_or_else(|| format!("{at}: \"trust\" is a whole number from 1 to {MAX_TRUST}"))
    }

    /// An assumption: a literal, or `{"claim": literal, "trust": n}`.
    fn read_assumed(&mut self, value: &Value, i: usize) -> Result<(), String> {
        let at = format!("\"assumed\", entry {}", i + 1);
        let (lit, trust) = match value {
            Value::Object(fields) => {
                if let Some(k) = fields
                    .keys()
                    .find(|k| !["claim", "trust"].contains(&k.as_str()))
                {
                    return Err(format!(
                        "{at}: unknown field \"{k}\"; an assumption is a literal or \
                         {{\"claim\": \"guard_asleep\", \"trust\": 3}}"
                    ));
                }
                let claim = fields
                    .get("claim")
                    .ok_or_else(|| format!("{at}: \"claim\" is the literal assumed"))?;
                let trust = match fields.get("trust") {
                    Some(trust) => Self::read_trust(trust, &at)?,
                    None => 1,
                };
                (self.read_lit(claim, &at)?, trust)
            }
            other => (self.read_lit(other, &at)?, 1),
        };
        self.assume(lit, trust).map_err(|e| format!("{at}: {e}"))?;
        Ok(())
    }

    fn read_rule(&mut self, value: &Value, i: usize) -> Result<(), String> {
        let at = format!("rule {}", i + 1);
        let fields = value.as_object().ok_or_else(|| {
            format!(
                "{at}: an object such as {{\"name\": \"locked\", \"if\": [\"door_locked\"], \
                 \"then\": [\"!can_enter\"]}}"
            )
        })?;
        if let Some(k) = fields.keys().find(|k| !RULE_FIELDS.contains(&k.as_str())) {
            return Err(format!(
                "{at}: unknown field \"{k}\"; a rule has {}",
                RULE_FIELDS.join(", ")
            ));
        }
        let name = match fields.get("name") {
            None => None,
            Some(n) => Some(
                n.as_str()
                    .ok_or_else(|| format!("{at}: \"name\" is a short text"))?
                    .to_string(),
            ),
        };
        let at = match &name {
            Some(name) => format!("{at} (\"{}\")", name.trim()),
            None => at,
        };
        let has = |key: &str| fields.contains_key(key);
        let kinds: Vec<&str> = ["if", "never", "any", "at_most", "at_least", "exactly"]
            .into_iter()
            .filter(|k| has(k))
            .collect();
        let counting = kinds
            .iter()
            .all(|k| ["at_most", "at_least", "exactly"].contains(k));
        let rule = match kinds[..] {
            [] => {
                return Err(format!(
                    "{at}: give one of \"if\" (with \"then\" or \"then_any\"), \"never\", \
                     \"any\", \"at_most\", \"at_least\", \"exactly\" (with \"of\")"
                ));
            }
            ["if"] => {
                let when = self.read_lits(&fields["if"], &at)?;
                match (fields.get("then"), fields.get("then_any")) {
                    (Some(then), None) => Rule::when(when).then(self.read_lits(then, &at)?),
                    (None, Some(one)) => Rule::when(when).then_any(self.read_lits(one, &at)?),
                    _ => {
                        return Err(format!(
                            "{at}: \"if\" goes with \"then\" (all hold) or \"then_any\" (one \
                             holds), not both"
                        ));
                    }
                }
            }
            ["never"] => Rule::never(self.read_lits(&fields["never"], &at)?),
            ["any"] => Rule::any(self.read_lits(&fields["any"], &at)?),
            _ if counting => {
                let number = |key: &str| -> Result<Option<usize>, String> {
                    match fields.get(key) {
                        None => Ok(None),
                        Some(n) => n
                            .as_u64()
                            .map(|n| Some(n.min(usize::MAX as u64) as usize))
                            .ok_or_else(|| format!("{at}: \"{key}\" is a whole number, 0 or more")),
                    }
                };
                let (least, most, exactly) =
                    (number("at_least")?, number("at_most")?, number("exactly")?);
                if exactly.is_some() && (least.is_some() || most.is_some()) {
                    return Err(format!(
                        "{at}: \"exactly\" goes alone, without \"at_least\" or \"at_most\""
                    ));
                }
                let of = fields
                    .get("of")
                    .ok_or_else(|| format!("{at}: a count needs \"of\", the literals it counts"))?;
                let of = self.read_lits(of, &at)?;
                let (min, max) = match exactly {
                    Some(n) => (n, n),
                    None => (least.unwrap_or(0), most.unwrap_or(usize::MAX)),
                };
                Rule::between(min, max, of)
            }
            _ => {
                return Err(format!(
                    "{at}: one rule states one thing; it has {}",
                    kinds.join(" and ")
                ));
            }
        };
        if (has("then") || has("then_any")) && !has("if") {
            return Err(format!("{at}: \"then\" and \"then_any\" go with \"if\""));
        }
        if has("of") && !counting {
            return Err(format!(
                "{at}: \"of\" goes with \"at_most\", \"at_least\" or \"exactly\""
            ));
        }
        let rule = match name {
            Some(name) => rule.named(name),
            None => rule,
        };
        let rule = match fields.get("trust") {
            Some(trust) => rule.trusted(Self::read_trust(trust, &at)?),
            None => rule,
        };
        self.rule(rule).map_err(|e| format!("{at}: {e}"))?;
        Ok(())
    }

    /// Read a request into this theory and return what it asks. The fields: `choices`,
    /// `known`, `assumed`, `rules`, `what_if`, `why`, `repairs`, `consequences`. A request
    /// is bounded by what it adds, whatever the size of the theory it is read into. On an
    /// error the theory keeps what was read before it: read into a copy.
    pub fn extend(&mut self, request: &Value) -> Result<Query, String> {
        let (cap, floor) = (self.cap, self.floor);
        self.floor = Sizes {
            claims: self.claims.len(),
            choices: self.choices.len(),
            items: self.items.len(),
            literals: self.counted,
            encoded: self.encoded,
        };
        let within = |host: usize, from: usize, more: usize| host.min(from.saturating_add(more));
        self.cap = Sizes {
            claims: within(cap.claims, self.floor.claims, REQUEST.claims),
            choices: within(cap.choices, self.floor.choices, REQUEST.choices),
            items: within(cap.items, self.floor.items, REQUEST.items),
            literals: within(cap.literals, self.floor.literals, REQUEST.literals),
            encoded: within(cap.encoded, self.floor.encoded, REQUEST.encoded),
        };
        let read = self.read(request);
        (self.cap, self.floor) = (cap, floor);
        read
    }

    fn read(&mut self, request: &Value) -> Result<Query, String> {
        let fields = request
            .as_object()
            .ok_or("the arguments are a JSON object")?;
        if let Some(k) = fields.keys().find(|k| !FIELDS.contains(&k.as_str())) {
            return Err(format!(
                "unknown field \"{k}\"; the fields are {}",
                FIELDS.join(", ")
            ));
        }
        if let Some(choices) = fields.get("choices") {
            self.read_choices(choices)?;
        }
        if let Some(known) = fields.get("known") {
            for lit in self.read_lits(known, "\"known\"")? {
                self.known(lit)?;
            }
        }
        if let Some(assumed) = fields.get("assumed") {
            let entries = assumed
                .as_array()
                .ok_or("\"assumed\" is a list of literals, or of {\"claim\": …, \"trust\": …}")?;
            for (i, entry) in entries.iter().enumerate() {
                self.read_assumed(entry, i)?;
            }
        }
        if let Some(rules) = fields.get("rules") {
            let rules = rules
                .as_array()
                .ok_or("\"rules\" is a list of rule objects")?;
            for (i, rule) in rules.iter().enumerate() {
                self.read_rule(rule, i)?;
            }
        }
        if let Some(supposed) = fields.get("what_if") {
            for lit in self.read_lits(supposed, "\"what_if\"")? {
                self.suppose(lit)?;
            }
        }
        let mut query = Query::default();
        if let Some(why) = fields.get("why") {
            query.why = self.read_lits(why, "\"why\"")?;
            if query.why.len() > MAX_WHY {
                return Err(format!(
                    "\"why\" explains at most {MAX_WHY} literals a call"
                ));
            }
        }
        if let Some(n) = fields.get("repairs") {
            let n = n
                .as_u64()
                .filter(|n| (1..=MAX_REPAIRS as u64).contains(n))
                .ok_or(format!(
                    "\"repairs\" is a whole number from 1 to {MAX_REPAIRS}"
                ))?;
            query.repairs = n as usize;
        }
        if let Some(on) = fields.get("consequences") {
            query.consequences = on.as_bool().ok_or("\"consequences\" is true or false")?;
        }
        Ok(query)
    }
}
