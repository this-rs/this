//! A requested list and an observed stock can share nouns, but changing
//! either does not silently change the other.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    Buy,
    Pack,
    Stock,
}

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
