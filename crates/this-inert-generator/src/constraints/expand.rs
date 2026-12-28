//! Writing a rule once for many things: sets, maps and `for`.
//!
//! `{"for": {"c": "cave"}, "at_most": 1, "of": ["chest_{c}", "trap_{c}"]}` is one constraint
//! per place of the map `cave`, with `{c}` replaced by the name of the place. Everything here
//! is text put in place of text: what comes out is a request without `for`, and it is that
//! request the solver answers and its solutions are checked against.
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;

/// Ordinary domains and grids keep their limits. Only fixed-shape
/// layout declarations can stream a larger linked map or table.
pub(super) const MAX_RANGE: usize = 65_536;
pub(super) const MAX_PLACES: usize = 16_384;
const MAX_LINKED_PLACES: usize = 262_144;
const MAX_LINKS: usize = 2 * MAX_LINKED_PLACES;

/// What each variable of the enclosing `for`s stands for.
pub(super) type Env = BTreeMap<String, String>;

/// A plain constraint can be read directly from the request. Be conservative:
/// even an unmatched '{' must reach `fill` for its diagnostic, and a nested
/// list can contain a `for` whose `each` has no placeholders at all.
pub(super) fn needs_expansion(value: &Value) -> bool {
    match value {
        Value::String(s) => s.contains('{'),
        Value::Array(a) => a.iter().any(needs_expansion),
        Value::Object(o) => o.contains_key("for") || o.values().any(needs_expansion),
        _ => false,
    }
}

/// Places and the links between them. On a grid the places are named "x,y", from "0,0" at
/// the top left; x grows to the right and y down.
#[derive(Clone, Debug, Default)]
pub(super) struct Plan {
    pub places: Vec<String>,
    pub at: HashMap<String, usize>,
    pub links: Vec<(usize, usize)>,
    near: OnceLock<Vec<BTreeSet<usize>>>,
    /// Width and height of a grid; its first links go right, the next ones down.
    pub grid: Option<(usize, usize)>,
    across: usize,
    down: usize,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Names {
    /// Members, or rows of a table: several names each.
    sets: BTreeMap<String, Vec<Vec<String>>>,
    pub maps: BTreeMap<String, Plan>,
}

fn text(v: &Value) -> Option<String> {
    label(v).map(Cow::into_owned)
}

fn label(v: &Value) -> Option<Cow<'_, str>> {
    match v {
        Value::String(s) => Some(Cow::Borrowed(s.trim())),
        Value::Number(n) => Some(Cow::Owned(n.to_string())),
        _ => None,
    }
}

/// "3..7", both ends included.
fn span(s: &str) -> Option<Vec<String>> {
    let (a, b) = s.split_once("..")?;
    let (a, b) = (a.trim().parse::<i64>().ok()?, b.trim().parse::<i64>().ok()?);
    let count = b.checked_sub(a)?;
    (count < MAX_RANGE as i64).then(|| (a..=b).map(|i| i.to_string()).collect())
}

fn rows(list: Vec<String>) -> Vec<Vec<String>> {
    list.into_iter().map(|x| vec![x]).collect()
}

/// Replace every `{name}` by what it stands for.
fn fill(s: &str, env: &Env, at: &str) -> Result<String, String> {
    let mut out = String::with_capacity(s.len());
    fill_into(
        s,
        at,
        &mut out,
        |name| env.get(name).map(String::as_str),
        || env.keys().map(String::as_str).collect(),
    )?;
    Ok(out)
}

/// A map supplies just `p` or `a, b`. Borrow their names and reuse the output across the map.
pub(super) fn fill_map(
    s: &str,
    bindings: &[(&str, &str)],
    at: &str,
    out: &mut String,
) -> Result<(), String> {
    fill_into(
        s,
        at,
        out,
        |name| bindings.iter().find_map(|&(k, v)| (k == name).then_some(v)),
        || bindings.iter().map(|&(k, _)| k).collect(),
    )
}

fn fill_into<'a>(
    s: &str,
    at: &str,
    out: &mut String,
    lookup: impl Fn(&str) -> Option<&'a str>,
    keys: impl Fn() -> Vec<&'a str>,
) -> Result<(), String> {
    out.clear();
    let mut rest = s;
    while let Some(open) = rest.find('{') {
        let close = rest[open..]
            .find('}')
            .ok_or_else(|| format!("{at}: \"{s}\" has a \"{{\" without its \"}}\""))?;
        let name = rest[open + 1..open + close].trim();
        let value = lookup(name).ok_or_else(|| {
            let known = keys();
            format!(
                "{at}: \"{s}\" uses {{{name}}}, which no \"for\" gives (given here: {})",
                if known.is_empty() {
                    "none".into()
                } else {
                    known.join(", ")
                }
            )
        })?;
        out.push_str(&rest[..open]);
        out.push_str(value);
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    Ok(())
}

// A nested "for" can change the length of a list. Only reuse a JSON
// object when its keys and all array lengths are invariant across rows.
fn fixed_shape(v: &Value) -> bool {
    match v {
        Value::Array(a) => a.iter().all(fixed_shape),
        Value::Object(o) => !o.contains_key("for") && o.values().all(fixed_shape),
        _ => true,
    }
}

fn refill(original: &Value, row: &mut Value, env: &Env, at: &str) -> Result<(), String> {
    match (original, row) {
        (Value::String(s), Value::String(out)) if s.contains('{') => {
            fill_into(
                s,
                at,
                out,
                |k| env.get(k).map(String::as_str),
                || env.keys().map(String::as_str).collect(),
            )?;
        }
        (Value::Array(a), Value::Array(b)) => {
            for (v, w) in a.iter().zip(b) {
                refill(v, w, env, at)?;
            }
        }
        (Value::Object(a), Value::Object(b)) => {
            for (v, w) in a.values().zip(b.values_mut()) {
                refill(v, w, env, at)?;
            }
        }
        _ => {}
    }
    Ok(())
}

impl Names {
    pub fn read(sets: Option<&Value>, maps: Option<&Value>) -> Result<Self, String> {
        let mut names = Names::default();
        // An oversized table must be backed by one real map with at
        // least as many places. Read that map first, once, before copying
        // any rows. Keep the usual diagnostic order for ordinary requests.
        let wide_table = sets.and_then(Value::as_object).is_some_and(|o| {
            o.values()
                .any(|v| v.as_array().is_some_and(|a| a.len() > MAX_RANGE))
        });
        let mut table_limit = MAX_RANGE;
        if wide_table {
            names.read_maps(maps)?;
            if names.maps.len() == 1 {
                if let Some(plan) = names.maps.values().next() {
                    table_limit = table_limit.max(plan.places.len());
                }
            }
        }
        if let Some(sets) = sets {
            const SHAPE: &str = "\"sets\" names lists: {\"room\": [\"crypt\", \"tower\"], \"floor\": \"1..3\"}, \
                 or tables, whose rows have the same length: {\"job\": [[\"saw\", 4], [\"drill\", 6]]}";
            for (name, list) in sets.as_object().ok_or(SHAPE)? {
                if list.as_array().is_some_and(|a| a.len() > table_limit) {
                    return Err(format!("set \"{name}\": at most {table_limit} members"));
                }
                let list = match list {
                    Value::String(s) => span(s).map(rows),
                    Value::Array(a) => a
                        .iter()
                        .map(|x| match x {
                            Value::Array(row) => row.iter().map(text).collect(),
                            x => text(x).map(|x| vec![x]),
                        })
                        .collect::<Option<Vec<Vec<String>>>>()
                        .filter(|l| {
                            l.windows(2).all(|w| w[0].len() == w[1].len())
                                && l.first().is_none_or(|r| !r.is_empty())
                        }),
                    _ => None,
                }
                .ok_or_else(|| format!("set \"{name}\": {SHAPE}"))?;
                names.fresh(name)?;
                names.sets.insert(name.trim().to_string(), list);
            }
        }
        if !wide_table {
            names.read_maps(maps)?;
        }
        Ok(names)
    }

    fn read_maps(&mut self, maps: Option<&Value>) -> Result<(), String> {
        if let Some(maps) = maps {
            const SHAPE: &str = "\"maps\" names maps: {\"cave\": {\"grid\": [12, 8]}, \
                                 \"castle\": {\"links\": [[\"hall\", \"crypt\"], [\"hall\", \"tower\"]]}}";
            for (name, map) in maps.as_object().ok_or(SHAPE)? {
                self.fresh(name)?;
                let plan = Plan::read(map).map_err(|e| format!("map \"{name}\": {e}"))?;
                self.maps.insert(name.trim().to_string(), plan);
            }
        }
        Ok(())
    }

    fn fresh(&self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.contains([' ', '{', '}', ',']) || name.contains("..") {
            return Err(format!(
                "\"{name}\": the name of a set or map is one word, without commas or braces"
            ));
        }
        if self.sets.contains_key(name) || self.maps.contains_key(name) {
            return Err(format!("\"{name}\" names two sets or maps"));
        }
        Ok(())
    }

    pub fn map(&self, name: &str, at: &str) -> Result<&Plan, String> {
        self.maps.get(name.trim()).ok_or_else(|| {
            let known: Vec<&str> = self.maps.keys().map(String::as_str).collect();
            format!(
                "{at}: \"{name}\" is not a map (declared in \"maps\": {})",
                if known.is_empty() {
                    "none".into()
                } else {
                    known.join(", ")
                }
            )
        })
    }

    /// The members of what a string names, for `width` variables at once.
    fn members(&self, spec: &str, width: usize, at: &str) -> Result<Vec<Vec<String>>, String> {
        self.member_rows(spec, width, at).map(Cow::into_owned)
    }

    /// Keep a full-width table borrowed until the consumer needs to own its rows.
    fn member_rows(
        &self,
        spec: &str,
        width: usize,
        at: &str,
    ) -> Result<Cow<'_, [Vec<String>]>, String> {
        let words: Vec<&str> = spec.split_whitespace().collect();
        let plain = |name: &str| -> Option<Vec<String>> {
            span(name)
                .or_else(|| {
                    let rows = self.sets.get(name)?;
                    Some(rows.iter().map(|r| r[0].clone()).collect())
                })
                .or_else(|| self.maps.get(name).map(|m| m.places.clone()))
        };
        let found = match (&words[..], width) {
            ([map], 2) if self.maps.contains_key(*map) => {
                let plan = &self.maps[*map];
                if plan.links.len() > MAX_RANGE {
                    return Err(format!("{at}: \"for\" has more than {MAX_RANGE} cases"));
                }
                Some(plan.pairs(0, usize::MAX))
            }
            ([map, "both", "ways"], 2) => {
                let plan = self.map(map, at)?;
                if plan.links.len() > MAX_RANGE / 2 {
                    return Err(format!("{at}: \"for\" has more than {MAX_RANGE} cases"));
                }
                let there = plan.pairs(0, usize::MAX);
                let back = there.iter().map(|p| vec![p[1].clone(), p[0].clone()]);
                Some(back.chain(there.iter().cloned()).collect())
            }
            ([map, way @ ("right" | "down")], 2) => {
                let plan = self.map(map, at)?;
                if plan.grid.is_none() {
                    return Err(format!(
                        "{at}: \"{spec}\": only a grid has a right and a down"
                    ));
                }
                Some(if *way == "right" {
                    plan.pairs(0, plan.across)
                } else {
                    plan.pairs(plan.across, plan.across + plan.down)
                })
            }
            (["pairs", "of", name], 2) => {
                let list = plain(name).ok_or_else(|| self.unknown(name, at))?;
                if list.len().saturating_mul(list.len().saturating_sub(1)) / 2 > MAX_RANGE {
                    return Err(format!("{at}: \"{spec}\": more than {MAX_RANGE} pairs"));
                }
                let mut pairs = vec![];
                for (i, a) in list.iter().enumerate() {
                    pairs.extend(list[i + 1..].iter().map(|b| vec![a.clone(), b.clone()]));
                }
                Some(pairs)
            }
            ([map, "near", place @ ..], 1) if !place.is_empty() => {
                let plan = self.map(map, at)?;
                let place = place.join(" ");
                let p = *plan.at.get(&place).ok_or_else(|| {
                    format!("{at}: \"{place}\" is not a place of the map \"{map}\"")
                })?;
                let near = plan.neighbors(p).iter();
                Some(near.map(|&q| vec![plan.places[q].clone()]).collect())
            }
            (["border", "of", map], 1) => {
                let plan = self.map(map, at)?;
                let (w, h) = plan
                    .grid
                    .ok_or_else(|| format!("{at}: \"{spec}\": only a grid has a border"))?;
                let edge = |i: &usize| {
                    let (x, y) = (i % w, i / w);
                    x == 0 || y == 0 || x + 1 == w || y + 1 == h
                };
                Some(
                    (0..plan.places.len())
                        .filter(edge)
                        .map(|i| vec![plan.places[i].clone()])
                        .collect(),
                )
            }
            // The first columns of a table.
            ([name], _) if self.sets.contains_key(*name) => {
                let table = &self.sets[*name];
                if table.first().is_some_and(|r| r.len() < width) {
                    return Err(format!(
                        "{at}: a row of \"{name}\" has {} names, for {width} variables",
                        table[0].len()
                    ));
                }
                // All rows have the same width, as checked by Names::read.
                if table.first().is_none_or(|r| r.len() == width) {
                    return Ok(Cow::Borrowed(table));
                }
                Some(table.iter().map(|r| r[..width].to_vec()).collect())
            }
            ([name], 1) => plain(name).map(rows),
            _ => None,
        };
        found.map(Cow::Owned).ok_or_else(|| self.unknown(spec, at))
    }

    fn unknown(&self, spec: &str, at: &str) -> String {
        let known: Vec<&str> = self
            .sets
            .keys()
            .chain(self.maps.keys())
            .map(String::as_str)
            .collect();
        format!(
            "{at}: \"{spec}\" is not something \"for\" ranges over. One variable: a list, \
             \"1..8\", a set, a map (its places), \"MAP near PLACE\", \"border of MAP\". Two, as \
             in {{\"a,b\": …}}: a list of pairs, a map (its links), \"MAP right\", \"MAP down\", \
             \"MAP both ways\", \"pairs of SET\". Two or more: a set whose members are lists. \
             Declared: {}",
            if known.is_empty() {
                "no set and no map".into()
            } else {
                known.join(", ")
            }
        )
    }

    /// Visit the bindings of a `for` in expansion order. Validate the entire
    /// domain and any filters before visiting the first case.
    fn for_each_way(
        &self,
        given: &Value,
        only: Option<&Value>,
        env: &Env,
        at: &str,
        stream_large: bool,
        mut visit: impl FnMut(&Env) -> Result<(), String>,
    ) -> Result<(), String> {
        const SHAPE: &str = "\"for\" says what each variable ranges over: {\"r\": \"room\"}, \
                             {\"a,b\": \"cave\"}";
        let given = given.as_object().ok_or_else(|| format!("{at}: {SHAPE}"))?;
        let mut left: Vec<(Vec<String>, &Value)> = given
            .iter()
            .map(|(k, v)| (k.split(',').map(|k| k.trim().to_string()).collect(), v))
            .collect();
        for name in left.iter().flat_map(|(names, _)| names) {
            if name.is_empty() || name.contains(['{', '}']) {
                return Err(format!("{at}: \"{name}\" is not a variable name; {SHAPE}"));
            }
        }
        let mut ways = vec![env.clone()];
        while !left.is_empty() {
            // One that needs nothing still to be given: `near {c}` waits for `c`.
            let ready = left.iter().position(|(_, spec)| {
                let waits = |s: &str| {
                    s.contains('{')
                        && left
                            .iter()
                            .flat_map(|(names, _)| names)
                            .any(|v| s.contains(&format!("{{{v}}}")))
                };
                !spec.as_str().is_some_and(waits)
            });
            let Some(ready) = ready else {
                return Err(format!(
                    "{at}: the variables of \"for\" depend on each other"
                ));
            };
            let (names, spec) = left.remove(ready);
            let direct = left.is_empty() && ways.len() == 1 && only.is_none();
            let mut next = vec![];
            for way in ways {
                let members = match spec {
                    Value::String(s) => {
                        let spec = fill(s, &way, at)?;
                        let key = spec.trim();
                        // Match member_rows' split_whitespace grammar. Older
                        // names can contain tabs or non-breaking spaces, but
                        // a multi-word expression must retain its meaning.
                        let single = !key.contains(char::is_whitespace);
                        // Stream a wide domain only in a single unfiltered
                        // fixed-shape declaration. Check before cloning rows,
                        // even for the first factor of a product.
                        if single && !(direct && stream_large && given.len() == 1) {
                            let rows = self.sets.get(key).map(Vec::len).or_else(|| {
                                self.maps.get(key).map(|plan| match names.len() {
                                    1 => plan.places.len(),
                                    2 => plan.links.len(),
                                    _ => 0,
                                })
                            });
                            if rows.is_some_and(|n| n > MAX_RANGE) {
                                return Err(format!(
                                    "{at}: \"for\" has more than {MAX_RANGE} cases"
                                ));
                            }
                        }
                        if single && direct {
                            if let ([name], Some(plan)) = (names.as_slice(), self.maps.get(key)) {
                                let mut scope = way;
                                scope.insert(name.clone(), String::new());
                                for place in &plan.places {
                                    scope.get_mut(name).expect("bound above").clone_from(place);
                                    visit(&scope)?;
                                }
                                return Ok(());
                            }
                            // Visit links by index. Keep their declaration order and
                            // the last binding when two columns have the same name.
                            if let ([a, b], Some(plan)) = (names.as_slice(), self.maps.get(key)) {
                                let mut scope = way;
                                for name in &names {
                                    scope.insert(name.clone(), String::new());
                                }
                                for &(i, j) in &plan.links {
                                    scope
                                        .get_mut(a)
                                        .expect("bound above")
                                        .clone_from(&plan.places[i]);
                                    scope
                                        .get_mut(b)
                                        .expect("bound above")
                                        .clone_from(&plan.places[j]);
                                    visit(&scope)?;
                                }
                                return Ok(());
                            }
                            if let Some(table) = self.sets.get(key) {
                                if table.first().is_none_or(|row| row.len() >= names.len()) {
                                    return visit_rows(way, &names, Cow::Borrowed(table), visit);
                                }
                            }
                        }
                        self.member_rows(&spec, names.len(), at)?
                    }
                    Value::Array(list) => list
                        .iter()
                        .map(|x| match x {
                            Value::Array(t) if names.len() > 1 => t.iter().map(text).collect(),
                            x if names.len() == 1 => text(x).map(|x| vec![x]),
                            _ => None,
                        })
                        .collect::<Option<Vec<Vec<String>>>>()
                        .filter(|l| l.iter().all(|t| t.len() == names.len()))
                        .map(Cow::Owned)
                        .ok_or_else(|| {
                            format!(
                                "{at}: \"{}\" ranges over a list of {}",
                                names.join(","),
                                if names.len() == 1 {
                                    "names".to_string()
                                } else {
                                    format!("lists of {} names", names.len())
                                }
                            )
                        })?,
                    _ => return Err(format!("{at}: {SHAPE}")),
                };
                if next.len() + members.len() > MAX_RANGE {
                    return Err(format!("{at}: \"for\" has more than {MAX_RANGE} cases"));
                }
                // Visit only once the entire domain has been checked.
                if direct {
                    return visit_rows(way, &names, members, visit);
                }
                for member in members.into_owned() {
                    let mut env = way.clone();
                    env.extend(names.iter().cloned().zip(member));
                    next.push(env);
                }
            }
            ways = next;
        }
        let Some(only) = only else {
            return ways.into_iter().try_for_each(|way| visit(&way));
        };
        let tests: Vec<&str> = match only {
            Value::String(s) => vec![s],
            Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
            _ => vec![],
        };
        if tests.is_empty() || only.as_array().is_some_and(|a| a.len() != tests.len()) {
            return Err(format!(
                "{at}: \"where\" is a comparison such as \"{{a}} != {{b}}\", or a list of them"
            ));
        }
        let mut kept = vec![];
        for way in ways {
            let mut all = true;
            for test in &tests {
                all &= compare(test, &way, at)?;
            }
            if all {
                kept.push(way);
            }
        }
        kept.into_iter().try_for_each(|way| visit(&way))
    }

    /// Keep a single expanded row live. Expansion errors in a later row
    /// still take precedence over a malformed earlier rule.
    pub fn visit_cases(
        &self,
        value: &Value,
        at: &str,
        stream_large: bool,
        mut consume: impl FnMut(&Value, &str) -> Result<(), String>,
    ) -> Result<(), String> {
        let Some(given) = value.get("for") else {
            return consume(&self.put(value, &Env::new(), at)?, "");
        };
        let mut bare = value.clone();
        if let Some(o) = bare.as_object_mut() {
            o.remove("for");
            o.remove("where");
        }
        let mut row = fixed_shape(&bare).then(|| bare.clone());
        let mut result = Ok(());
        let mut which = String::new();
        self.for_each_way(
            given,
            value.get("where"),
            &Env::new(),
            at,
            stream_large && row.is_some(),
            |env| {
                let expanded;
                let case = if let Some(target) = &mut row {
                    refill(&bare, target, env, at)?;
                    &*target
                } else {
                    expanded = self.put(&bare, env, at)?;
                    &expanded
                };
                if result.is_ok() {
                    which.clear();
                    for (k, v) in env {
                        if !which.is_empty() {
                            which.push(' ');
                        }
                        which.push_str(k);
                        which.push('=');
                        which.push_str(v);
                    }
                    if stream_large {
                        // This format has no legacy validation order. Stop at
                        // its resource limit instead of expanding unused rows.
                        consume(case, &which)?;
                    } else {
                        result = consume(case, &which);
                    }
                }
                Ok(())
            },
        )?;
        result
    }

    /// A value with its variables replaced, and every `{"for": …, "each": …}` in a list
    /// replaced by its cases.
    pub fn put(&self, value: &Value, env: &Env, at: &str) -> Result<Value, String> {
        Ok(match value {
            Value::String(s) => Value::String(fill(s, env, at)?),
            Value::Array(list) => {
                let mut out = vec![];
                let mut expanded = false;
                for x in list {
                    let Some(given) = x.get("for") else {
                        if expanded && out.len() >= MAX_RANGE {
                            return Err(format!("{at}: a list of more than {MAX_RANGE}"));
                        }
                        out.push(self.put(x, env, at)?);
                        continue;
                    };
                    expanded = true;
                    let fields = x.as_object().map_or(0, Map::len);
                    let each = x
                        .get("each")
                        .filter(|_| fields == 2 + usize::from(x.get("where").is_some()))
                        .ok_or_else(|| {
                            format!(
                                "{at}: in a list, \"for\" goes with \"each\" (and \"where\"): \
                                 {{\"for\": {{\"r\": \"room\"}}, \"each\": \"chest_{{r}}\"}}"
                            )
                        })?;
                    self.for_each_way(given, x.get("where"), env, at, false, |way| {
                        match self.put(each, way, at)? {
                            Value::Array(many) => out.extend(many),
                            one => out.push(one),
                        }
                        if out.len() > MAX_RANGE {
                            return Err(format!("{at}: a list of more than {MAX_RANGE}"));
                        }
                        Ok(())
                    })?;
                }
                Value::Array(out)
            }
            Value::Object(o) => Value::Object(
                o.iter()
                    .map(|(k, v)| Ok((k.clone(), self.put(v, env, at)?)))
                    .collect::<Result<_, String>>()?,
            ),
            other => other.clone(),
        })
    }

    /// The values of a choice: a list, or what a string names.
    pub fn values<'a>(&self, value: &'a Value, at: &str) -> Result<Cow<'a, Value>, String> {
        match value {
            Value::String(s) => {
                let members = self.members(s, 1, at)?;
                Ok(Cow::Owned(
                    members.into_iter().flatten().map(Value::String).collect(),
                ))
            }
            other => Ok(Cow::Borrowed(other)),
        }
    }
}

/// A single unfiltered domain needs just one private copy of the enclosing
/// scope. Reuse its keys across rows, including when a name shadows an outer
/// binding. A repeated column name keeps the last value, as in Env::extend.
fn visit_rows(
    mut scope: Env,
    names: &[String],
    rows: Cow<'_, [Vec<String>]>,
    mut visit: impl FnMut(&Env) -> Result<(), String>,
) -> Result<(), String> {
    for name in names {
        scope.insert(name.clone(), String::new());
    }
    match rows {
        Cow::Borrowed(table) => {
            for row in table {
                for (name, value) in names.iter().zip(row) {
                    scope.get_mut(name).expect("bound above").clone_from(value);
                }
                visit(&scope)?;
            }
        }
        Cow::Owned(rows) => {
            for row in rows {
                for (name, value) in names.iter().zip(row) {
                    *scope.get_mut(name).expect("bound above") = value;
                }
                visit(&scope)?;
            }
        }
    }
    Ok(())
}

fn compare(test: &str, env: &Env, at: &str) -> Result<bool, String> {
    for op in ["!=", "<=", ">=", "==", "=", "<", ">"] {
        let Some((a, b)) = test.split_once(op) else {
            continue;
        };
        let (a, b) = (fill(a.trim(), env, at)?, fill(b.trim(), env, at)?);
        let order = match (a.parse::<i64>(), b.parse::<i64>()) {
            (Ok(x), Ok(y)) => x.cmp(&y),
            _ if op.contains(['<', '>']) => {
                return Err(format!(
                    "{at}: \"where\": \"{test}\" compares \"{a}\" and \"{b}\", which are not \
                     both whole numbers"
                ));
            }
            _ => a.cmp(&b),
        };
        return Ok(match op {
            "!=" => order.is_ne(),
            "<=" => order.is_le(),
            ">=" => order.is_ge(),
            "<" => order.is_lt(),
            ">" => order.is_gt(),
            _ => order.is_eq(),
        });
    }
    Err(format!(
        "{at}: \"where\": \"{test}\" is not a comparison (!=, =, <, <=, >, >=)"
    ))
}

impl Plan {
    /// Only a `near` range needs the reverse index. Keep neighbors in place order.
    fn neighbors(&self, p: usize) -> &BTreeSet<usize> {
        let near = self.near.get_or_init(|| {
            let mut near = vec![BTreeSet::new(); self.places.len()];
            for &(a, b) in &self.links {
                near[a].insert(b);
                near[b].insert(a);
            }
            near
        });
        &near[p]
    }

    fn read(map: &Value) -> Result<Self, String> {
        const SHAPE: &str = "give \"grid\": [width, height] (and \"diagonal\": true to link \
                             corners), or \"links\": [[\"a\", \"b\"], …] (and \"places\" for \
                             those without a link)";
        let fields = map.as_object().ok_or(SHAPE)?;
        let known = |keys: &[&str]| fields.keys().all(|k| keys.contains(&k.as_str()));
        let mut plan = Plan::default();
        if let Some(grid) = fields.get("grid") {
            let [w, h] = grid.as_array().ok_or(SHAPE)?.as_slice() else {
                return Err(SHAPE.into());
            };
            let side = |v: &Value| {
                v.as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or(SHAPE)
            };
            let (w, h) = (side(w)?, side(h)?);
            if w == 0 || h == 0 || w.saturating_mul(h) > MAX_PLACES {
                return Err(format!("a grid of 1 to {MAX_PLACES} places"));
            }
            let diagonal = match fields.get("diagonal") {
                None => false,
                Some(d) => d.as_bool().ok_or(SHAPE)?,
            };
            if !known(&["grid", "diagonal"]) {
                return Err(SHAPE.into());
            }
            // Grid coordinates are unique by construction, unlike named places.
            plan.places.reserve(w * h);
            for y in 0..h {
                for x in 0..w {
                    let name = format!("{x},{y}");
                    plan.at.insert(name.clone(), plan.places.len());
                    plan.places.push(name);
                }
            }
            let mut ways = vec![(1i64, 0i64), (0, 1)];
            if diagonal {
                ways.extend([(1, 1), (-1, 1)]);
            }
            for (i, (dx, dy)) in ways.into_iter().enumerate() {
                for y in 0..h as i64 {
                    for x in 0..w as i64 {
                        let (nx, ny) = (x + dx, y + dy);
                        if nx >= 0 && nx < w as i64 && ny < h as i64 {
                            let place = |x: i64, y: i64| (y * w as i64 + x) as usize;
                            plan.links.push((place(x, y), place(nx, ny)));
                        }
                    }
                }
                match i {
                    0 => plan.across = plan.links.len(),
                    1 => plan.down = plan.links.len() - plan.across,
                    _ => {}
                }
            }
            plan.grid = Some((w, h));
            return Ok(plan);
        }
        if !known(&["links", "places"]) || fields.is_empty() {
            return Err(SHAPE.into());
        }
        for p in fields
            .get("places")
            .map_or(Some(&vec![]), Value::as_array)
            .ok_or(SHAPE)?
        {
            plan.place(&label(p).ok_or(SHAPE)?);
            if plan.places.len() > MAX_LINKED_PLACES {
                return Err(format!(
                    "at most {MAX_LINKED_PLACES} places on a linked map"
                ));
            }
        }
        let links = fields
            .get("links")
            .map_or(Some(&[][..]), |v| v.as_array().map(Vec::as_slice))
            .ok_or(SHAPE)?;
        if links.len() > MAX_LINKS {
            return Err(format!("at most {MAX_LINKS} links on a linked map"));
        }
        let mut seen = HashSet::with_capacity(links.len());
        plan.links.reserve(links.len());
        for l in links {
            let [a, b] = l.as_array().ok_or(SHAPE)?.as_slice() else {
                return Err(SHAPE.into());
            };
            let (a, b) = (label(a).ok_or(SHAPE)?, label(b).ok_or(SHAPE)?);
            let (i, j) = (plan.place(&a), plan.place(&b));
            if plan.places.len() > MAX_LINKED_PLACES {
                return Err(format!(
                    "at most {MAX_LINKED_PLACES} places on a linked map"
                ));
            }
            if i == j {
                return Err(format!("\"{a}\" is linked to itself"));
            }
            if !seen.insert((i.min(j), i.max(j))) {
                return Err(format!("\"{a}\" and \"{b}\" are linked twice"));
            }
            plan.links.push((i, j));
        }
        if plan.places.len() <= MAX_PLACES && plan.links.len() > MAX_RANGE {
            return Err(format!("at most {MAX_PLACES} places and {MAX_RANGE} links"));
        }
        let limit = 2 * plan.places.len().max(MAX_RANGE);
        if plan.links.len() > limit {
            return Err(format!("at most {limit} links on a linked map"));
        }
        Ok(plan)
    }

    fn place(&mut self, name: &str) -> usize {
        if let Some(&i) = self.at.get(name) {
            return i;
        }
        self.at.insert(name.to_string(), self.places.len());
        self.places.push(name.to_string());
        self.places.len() - 1
    }

    fn pairs(&self, from: usize, to: usize) -> Vec<Vec<String>> {
        self.links[from..to.min(self.links.len())]
            .iter()
            .map(|&(a, b)| vec![self.places[a].clone(), self.places[b].clone()])
            .collect()
    }
}
