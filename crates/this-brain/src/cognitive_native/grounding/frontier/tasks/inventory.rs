//! A requested list and an observed stock can share nouns, but changing
//! either does not silently change the other.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    Buy,
    Pack,
    Stock,
}

#[derive(Clone)]
struct Inventory {
    purpose: Purpose,
    anchor: Source,
    items: BTreeMap<String, Slot<String>>,
    removed: BTreeMap<String, Slot<String>>,
}

fn labels(s: &str) -> Vec<(String, String)> {
    let mut result = vec![];
    for chunk in re(r"(?i)\s+(?:et|puis|ni)\s+|\s*[,;]\s*").split(tidy(s)) {
        let chunk = chunk.trim();
        if chunk.is_empty() {
            continue;
        }
        let name = re(
            r"(?i)^(?:de la |de l['’]|du |des |d['’]|la |le |les |l['’]|une? |mes |mon |ma |de )",
        )
        .replace(chunk, "");
        let key = normal(&name);
        if key.is_empty() || key.split_whitespace().count()>4
            || re(r"\b(?:sauf|surtout|sans|pas|ou|si|ne|deja|pour|avec|qui|je|tu|il|elle|faut|merci|ajoute|retire|enleve|mais)\b").is_match(&key)
            || chunk.chars().any(|c|!(c.is_alphabetic() || " -'’".contains(c))){
            return vec![]
        }
        result.push((key, chunk.to_owned()));
    }
    result
}

fn start(t: &Turn) -> Option<(Purpose, &str)> {
    let caps=re(r"(?i)\b(acheter|ach[èe]te|ramener|rapporter|emporter|emmener|mettre dans (?:le|mon) sac|liste (?:de|des) courses|il (?:me |nous )?reste|j['’]ai (?:dans (?:mon|le) (?:frigo|placard))?|on a)\s*:?\s+(.+)$").captures(tidy(&t.text))?;
    let tail = caps.get(2)?.as_str();
    let role = match normal(&caps[1]).as_str() {
        "acheter" | "achete" | "ramener" | "rapporter" | "liste de courses"
        | "liste des courses" => Purpose::Buy,
        "emporter" | "emmener" | "mettre dans le sac" | "mettre dans mon sac" => Purpose::Pack,
        _ if labels(tail).len() >= 2
            && re(r"(?i)^(?:du |de |des |un |une |de l['’])").is_match(tail) =>
        {
            Purpose::Stock
        }
        _ => return None,
    };
    Some((role, tail))
}

impl Inventory {
    fn new(purpose: Purpose, anchor: Source) -> Self {
        Self {
            purpose,
            anchor,
            items: BTreeMap::new(),
            removed: BTreeMap::new(),
        }
    }
    fn add(&mut self, source: Source, tail: &str) -> bool {
        let list = labels(tail);
        if list.is_empty() || list.len() + self.items.len() > 12 {
            return false;
        }
        for (k, v) in list {
            self.removed.remove(&k);
            self.items.insert(k, Slot::new(v, source));
        }
        true
    }
    fn update(&mut self, source: Source, t: &Turn) -> bool {
        if question(t) {
            return false;
        }
        let has_enough = t.has(&["deja", "il en reste", "c est bon", "plus besoin", "on en a"]);
        let drop = t.has(&[
            "retire",
            "enleve",
            "sans",
            "evite",
            "en moins",
            "pas de",
            "pas d",
            "sauf",
            "mange pas",
            "allergique",
            "barre",
            "ne prend pas",
            "ne prends pas",
            "ne veux plus",
            "pas besoin",
        ]);
        if (has_enough && self.purpose != Purpose::Stock) || drop {
            let keys = self
                .items
                .keys()
                .filter(|s| contains_term(&t.n, s))
                .cloned()
                .collect::<Vec<_>>();
            if keys.is_empty() {
                return false;
            }
            for k in keys {
                if let Some(item) = self.items.remove(&k) {
                    self.removed.insert(k, Slot::new(item.value, source));
                }
            }
            return true;
        }
        let tail=re(r"(?i)^(?:(?:et |puis |aussi |merci,? )+|(?:et )?(?:ajoute|rajoute|pense [àa] prendre|il (?:me |nous )?faut)(?: aussi)? )(.+?)(?: aussi| en plus)?$").captures(tidy(&t.text));
        if let Some(c) = tail {
            let arg = &c[1];
            if re(r"(?i)^(?:du |de |de l['’]|des |d['’]|le |la |les |mes |mon |ma |une? |l['’])")
                .is_match(arg)
                || t.has(&["ajoute", "rajoute"])
            {
                return self.add(source, arg);
            }
        }
        false
    }
    fn expand(&self, t: &Turn, touched: bool, kitchen: Option<Source>, ideas: &mut Vec<Idea>) {
        let stock = self.purpose == Purpose::Stock;
        let propose = stock
            && kitchen.is_some()
            && (question(t) || t.has(&["comment commencer", "dis moi", "propose"]))
            && t.has(&[
                "commencer",
                "faire",
                "ferais",
                "preparer",
                "cuisiner",
                "cuisine",
                "idee",
                "recette",
            ]);
        if !(touched
            || propose
            || (question(t)
                && (t.has(&["quoi"]) && t.terms.len() <= 2
                    || t.has(&[
                        "liste", "reste", "acheter", "prendre", "prends", "courses", "sac",
                        "emporter", "manque",
                    ]))))
        {
            return;
        }
        let mut idea = Idea::new(
            "task_items",
            if touched { Mode::Revise } else { Mode::Read },
            self.anchor,
            10,
        )
        .slot(
            "purpose",
            match self.purpose {
                Purpose::Buy => "buy",
                Purpose::Pack => "pack",
                Purpose::Stock => "stock",
            },
        );
        for (role, set) in [("included", &self.items), ("excluded", &self.removed)] {
            let mut active = vec![];
            for label in set.values() {
                if let Some(s) = label.source {
                    idea = idea.via(s)
                }
                active.push(label.value.clone());
            }
            idea = idea.slot(role, join(&active, "et"))
        }
        if !self.removed.is_empty() {
            idea = idea.signal("revision", 1)
        }
        ideas.push(idea.clone());
        if propose && !self.items.is_empty() {
            if let Some(Some(k)) = kitchen {
                idea = idea.via(k)
            }
            idea.mode = Mode::Propose;
            idea.kind = "task_meal";
            ideas.push(idea.signal("proposal", 3))
        }
    }
}

pub(super) fn expand(now: &Turn, history: &History<'_>, ideas: &mut Vec<Idea>) {
    let mut lists: Vec<Inventory> = vec![];
    let kitchen = history
        .iter()
        .rev()
        .find(|(_, t)| {
            t.has(&[
                "manger",
                "repas",
                "frigo",
                "cuisiner",
                "cuisine",
                "recette",
                "ingredients",
                "diner",
                "dejeuner",
                "gouter",
            ])
        })
        .map(|(s, _)| *s);
    let mut changed = None;
    for &(source, t) in history {
        changed = None;
        if question(t) {
            continue;
        }
        if let Some((purpose, tail)) =
            start(t).filter(|_| !t.has(&["pas", "jamais", "plus besoin", "sans", "ne veux plus"]))
        {
            let mut list = Inventory::new(purpose, source);
            if list.add(source, tail) {
                lists.retain(|l| l.purpose != purpose);
                changed = Some(lists.len());
                lists.push(list);
                continue;
            }
        }
        for (k, list) in lists.iter_mut().enumerate().rev() {
            if list.update(source, t) {
                changed = Some(k);
                break;
            }
        }
    }
    for (k, list) in lists.iter().enumerate() {
        let before = ideas.len();
        list.expand(now, Some(k) == changed, kitchen, ideas);
        let explicit = match list.purpose {
            Purpose::Buy => now.has(&["courses", "acheter"]),
            Purpose::Pack => now.has(&["sac", "emporter", "emmener"]),
            Purpose::Stock => now.has(&["cuisiner", "ingredients", "stock", "frigo"]),
        };
        for i in &mut ideas[before..] {
            if explicit {
                i.signals.push(("matching_purpose", 2))
            }
            if k + 1 == lists.len() {
                i.signals.push(("current", 1))
            }
        }
    }
}

pub(super) fn render(i: &Idea) -> Option<String> {
    if i.kind == "task_list_open" {
        return Some("Qu’est-ce que tu veux mettre sur la liste ?".into());
    }
    if i.kind == "task_edit_check" {
        return Some(format!(
            "Je ne retrouve pas « {} » sur la liste. Quel élément veux-tu modifier ?",
            i.get("missing")?
        ));
    }
    let items = i.get("included")?;
    let excluded = i.get("excluded")?;
    let suffix = if excluded.is_empty() {
        String::new()
    } else {
        format!(" Je laisse de côté {excluded}.")
    };
    Some(match i.kind {
        "task_items" => {
            let title = match i.get("purpose")? {
                "buy" => "À acheter",
                "pack" => "À emporter",
                _ => "Dans ta liste",
            };
            let items = if items.is_empty() { "plus rien" } else { items };
            format!("{title} : {items}.{suffix}")
        }
        "task_meal" => format!(
            "Je commencerais par préparer séparément {items} pour les réunir dans une assiette.{suffix}"
        ),
        _ => return None,
    })
}

/// An intent to maintain a list does not supply an item. Require a
/// nominal complement, an enumeration or an explicit edit operator.
fn enumeration(s: &str) -> bool {
    let l = labels(s);
    !l.is_empty() && (l.len()>1 || re(r"(?i)^(?:du |de la |de l['’]|des |un |une |le |la |les |mes |mon |ma |l['’])").is_match(s))
        && !re(r"(?i)\b(?:est|sont|puis|mais|en fait|ici|dedans|seulement|il|elle|qui|je|ai|était|dois|veux|retire|enlève|ajoute|jamais)\b").is_match(s)
}

fn edit(list: &mut Inventory, source: Source, turn: &Turn) -> Result<bool> {
    let s =
        re(r"(?i)[ ,]+(?:s['’]il (?:te|vous) pla[iî]t|stp|merci)$").replace(tidy(&turn.text), "");
    let ops = re(
        r"(?i)(?:^|(?:[,;]\s*|\s+(?:et|puis)\s+))(?:(?:et|puis|merci|finalement) *[, ]+)?(retire|enlève|supprime|barre|ôte|remets|ajoute|rajoute|remplace)\s+",
    );
    let verbs = ops.captures_iter(&s).collect::<Vec<_>>();
    if verbs.is_empty() || verbs[0].get(0).unwrap().start() != 0 {
        return Ok(false);
    }
    // Apply coordinated changes atomically. An unknown target cannot
    // cause a partial change to an otherwise unambiguous list.
    let mut next = list.clone();
    for (j, m) in verbs.iter().enumerate() {
        let end = verbs
            .get(j + 1)
            .map_or(s.len(), |q| q.get(0).unwrap().start());
        let target = s[m.get(0).unwrap().end()..end].trim();
        if target.is_empty() {
            return Ok(false);
        }
        let action = normal(&m[1]);
        let (target, replacement) = if action == "remplace" {
            let Some((a, b)) = target.split_once(" par ") else {
                return Ok(false);
            };
            (a, Some(b))
        } else {
            (target, None)
        };
        let rows = labels(target);
        if rows.is_empty() {
            return Ok(false);
        }
        if matches!(action.as_str(), "ajoute" | "rajoute") {
            if !next.add(source, target) {
                return Ok(false);
            }
            continue;
        }
        for (k, name) in rows {
            if action == "remets" {
                let old = next.removed.remove(&k).ok_or_else(|| name.clone())?;
                next.items.insert(k, Slot::new(old.value, source));
            } else {
                let old = next.items.remove(&k).ok_or(name)?;
                next.removed.insert(k, Slot::new(old.value, source));
            }
        }
        if let Some(value) = replacement {
            if !next.add(source, value) {
                return Ok(false);
            }
        }
    }
    *list = next;
    Ok(true)
}

pub(super) fn extend(now: &Turn, history: &History<'_>, ideas: &mut Vec<Idea>) {
    if !history.iter().any(|(_, t)| {
        t.has(&[
            "liste de courses",
            "liste des courses",
            "liste d achats",
            "liste a emporter",
        ])
    }) {
        return;
    }
    let mut state = None;
    let mut parents = vec![];
    let mut waiting = false;
    for &(source, t) in history {
        let current = source.is_none();
        if !current && !t.parent.is_empty() && !t.parent.starts_with("task_") {
            continue;
        }
        let topic = t.has(&[
            "liste de courses",
            "liste des courses",
            "liste d achats",
            "liste a emporter",
        ]);
        let read = t.has(&[
            "liste", "courses", "relis", "rappelle", "redis", "acheter", "emporter", "relire",
            "ajoute", "retire", "remets",
        ]);
        let mut changed = false;
        if topic && (state.is_none() || t.has(&["nouvelle", "recommence", "autre liste"])) {
            let purpose = if t.has(&["emporter"]) {
                Purpose::Pack
            } else {
                Purpose::Buy
            };
            let mut list = Inventory::new(purpose, source);
            let tail = start(t)
                .map(|(_, tail)| tail)
                .or_else(|| t.text.split_once(':').map(|(_, b)| b.trim()));
            let explicit = t.text.contains(':');
            let valid = tail
                .filter(|s| !t.question && (enumeration(s) || explicit && !labels(s).is_empty()));
            waiting = !valid.is_some_and(|s| list.add(source, s));
            parents.clear();
            state = Some(list);
            changed = true;
        }
        let Some(list) = state.as_mut() else { continue };
        if !changed && !question(t) && !blocked(t) {
            match edit(list, source, t) {
                Ok(true) => {
                    changed = true;
                    waiting = false;
                }
                Err(missing) if current => {
                    let mut i = Idea::new("task_edit_check", Mode::Ask, list.anchor, 21)
                        .slot("missing", missing);
                    for &p in &parents {
                        i = i.via(p)
                    }
                    ideas.push(i);
                    return;
                }
                Ok(false)
                    if waiting
                        && enumeration(tidy(&t.text))
                        && (labels(&t.text).len() > 1 || t.n.split_whitespace().count() <= 3) =>
                {
                    changed = list.add(source, tidy(&t.text));
                    waiting = !changed;
                }
                _ => {}
            }
        }
        if let Some(k) = source {
            if changed {
                parents.push(k)
            }
            continue;
        }
        if !(changed
            || read
                && (question(t)
                    || t.has(&[
                        "relis",
                        "remontre",
                        "redonne",
                        "rappelle",
                        "redis",
                        "recapitule",
                    ])))
        {
            return;
        }
        let mut rows = vec![];
        if waiting {
            rows.push(Idea::new("task_list_open", Mode::Ask, list.anchor, 15))
        } else {
            list.expand(now, true, None, &mut rows);
        }
        for mut i in rows {
            if !changed && i.kind == "task_items" {
                i.mode = Mode::Read
            }
            for &k in &parents {
                i = i.via(k)
            }
            ideas.push(i.signal("list_context", 8))
        }
    }
}
