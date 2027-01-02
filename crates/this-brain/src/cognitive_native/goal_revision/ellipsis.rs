//! Resolve a missing dimension against the selected project's *current*
//! specifications. Interpretation and replay share the same witness. No
//! price, unit, person count or disposition comes from a generated answer.
use super::*;
use num_rational::BigRational;

pub(super) struct Edit {
    source: String,
    count: BigRational,
    previous: Option<BigRational>,
    field: Option<&'static str>,
    unit: Option<&'static str>,
    pub direction: i8,
    pub hypothetical: bool,
    cap: bool,
}

pub(super) enum Result {
    Ask(String, Value),
    Decline(String, Value),
    Bound(Op, Value),
}

fn unit(s: &str) -> Option<(&'static str, &'static str)> {
    Some(match normal(s).as_str() {
        "euros" | "euro" => ("budget", "EUR"),
        "" if s == "€" => ("budget", "EUR"),
        "dollars" | "dollar" => ("budget", "USD"),
        "personnes" | "personne" | "gens" => ("quantity", "personne"),
        "participants" | "participant" => ("quantity", "participant"),
        "places" | "place" => ("quantity", "place"),
        "exemplaires" | "exemplaire" => ("quantity", "exemplaire"),
        "heures" | "heure" | "h" => ("duration", "heure"),
        "min" | "minute" | "minutes" => ("duration", "minute"),
        "jour" | "jours" => ("duration", "jour"),
        "semaine" | "semaines" => ("duration", "semaine"),
        "mois" => ("duration", "mois"),
        _ => return None,
    })
}

pub(super) fn parse(text: &str, hypothetical: bool) -> Option<Edit> {
    // Closed expressions only. Bare numbers can answer a price invitation
    // elsewhere; they are never sufficient evidence for a revision.
    let c=re(concat!(
        r"(?i)^(?:(finalement|en fait|plut[ôo]t|correction|rectification|non|d[ée]sormais|au final),?\s+)?",
        r"(?:(on (?:est|sera|serait|[ée]tait|passe [àa])|nous (?:sommes|serons|serions|[ée]tions)|il y (?:aura|aurait)|",
        r"(?:mon |le |notre )?(?:budget|plafond|d[ée]lai|dur[ée]e)(?: passe| est| sera| serait| fix[ée]e?)?(?: de| [àa])?|",
        r"(?:fixe|mets|porte|passe|ram[èe]ne|limite) (?:le|la) (?:budget|plafond|d[ée]lai|dur[ée]e) [àa]|",
        r"(?:ajoute|retire|enl[èe]ve|rajoute)|pour|seulement|j['’]ai)\s*:?\s+)?",
        r"(?:finalement |seulement )?([0-9]+(?:[.,][0-9]+)?|[\p{L}-]+)",
        r"(?:\s*(euros?|€|dollars?|personnes?|participants?|places?|exemplaires?|h|heures?|min|minutes?|jours?|semaines?|mois))?",
        r"(?:\s+(de plus|de moins|max(?:imum)?|au maximum|au total|de budget|pour tout le monde))?",
        r"(?:\s+au lieu de\s+([0-9]+(?:[.,][0-9]+)?|[\p{L}-]+)(?:\s*(euros?|€|dollars?|personnes?|participants?|places?|heures?|jours?))?)?$"
    )).captures(text)?;
    let count = goal_graph::decimal(&c[3])?;
    if count <= BigRational::from_integer(0.into()) {
        return None;
    }
    let cue = normal(c.get(2).map_or("", |m| m.as_str()));
    let tail = normal(c.get(5).map_or("", |m| m.as_str()));
    if !hypothetical
        && (cue.contains("serait")
            || cue.contains("serions")
            || cue.contains("etait")
            || cue.contains("etions")
            || cue.contains("aurait"))
    {
        return None;
    }
    let previous = if let Some(v) = c.get(6) {
        Some(goal_graph::decimal(v.as_str())?)
    } else {
        None
    };
    let correction = c.get(1).is_some() || previous.is_some();
    let direction = match (cue.as_str(), tail.as_str()) {
        ("ajoute" | "rajoute", "") | ("", "de plus") => 1,
        ("retire" | "enleve", "") | ("", "de moins") => -1,
        ("ajoute" | "retire" | "enleve" | "rajoute", _) | (_, "de plus" | "de moins") => {
            return None;
        }
        _ => 0,
    };
    let mut field = if cue.contains("budget") || cue.contains("plafond") || tail == "de budget" {
        Some("budget")
    } else if cue.contains("duree") || cue.contains("delai") {
        Some("duration")
    } else if cue.starts_with("nous ")
        || cue.starts_with("il y ")
        || cue.starts_with("on ") && !cue.contains("passe")
    {
        Some("quantity")
    } else {
        None
    };
    let mut label = None;
    for i in [4, 7] {
        if let Some(u) = c.get(i) {
            let (kind, code) = unit(u.as_str())?;
            if field.is_some_and(|k| k != kind) || label.is_some_and(|k| k != code) {
                return None;
            }
            field = Some(kind);
            label = Some(code);
        }
    }
    if !correction && direction == 0 {
        if cue.is_empty() && (label.is_none() || !hypothetical && tail.is_empty()) {
            return None;
        }
        if cue == "j ai" && tail != "de budget" {
            return None;
        }
        if cue == "pour"
            || cue == "on passe a"
            || (cue.contains("budget")
                || cue.contains("plafond")
                || cue.contains("duree")
                || cue.contains("delai"))
                && goal_graph::constraint(text).is_some()
        {
            return None;
        }
    }
    if field == Some("quantity") && !count.is_integer() {
        return None;
    }
    let cap = tail.contains("max") || cue.contains("plafond") || cue.starts_with("limite ");
    Some(Edit {
        source: text.into(),
        count,
        previous,
        field,
        unit: label,
        direction,
        hypothetical,
        cap,
    })
}

impl Edit {
    // The question about a missing budget belongs to one admitted project
    // episode. A bare answer cannot serve as a later revision or a price.
    pub fn invited_budget(body: &str, records: &[Record]) -> Option<(Self, String)> {
        let c = re(r"(?i)^([0-9]+(?:[.,][0-9]+)?|[\p{L}-]+)(?:\s*(euros?|€|dollars?))?$")
            .captures(body)?;
        let count = goal_graph::decimal(&c[1])?;
        if count <= BigRational::from_integer(0.into()) {
            return None;
        }
        let (r, prefix) = prior_turn(records)?;
        if !matches!(&r.body,Event::Episode {act,..} if act=="composite_goal") {
            return None;
        }
        let roots = goal_graph::admitted_roots(&records[..=prefix.len()])?;
        let root = roots.first()?;
        let source = prefix.iter().find(|r| r.digest == root["digest"])?;
        let Event::Directive { directive } = &source.body else {
            return None;
        };
        let cs = root["constraints"].as_array()?;
        if !project_dialogue::start_preview(&directive.source)?.contextual
            || cs.iter().any(|s| s["specification"]["kind"] == "budget")
            || !cs.iter().any(|s| s["specification"]["kind"] == "quantity")
        {
            return None;
        }
        let unit = c
            .get(2)
            .and_then(|u| unit(u.as_str()))
            .map(|(_, code)| code);
        Some((
            Self {
                source: body.into(),
                count,
                previous: None,
                field: Some("budget"),
                unit,
                direction: 0,
                hypothetical: false,
                cap: false,
            },
            r.digest.clone(),
        ))
    }

    pub fn clarify(&mut self, text: &str) -> Option<()> {
        if text.ends_with('?') {
            return None;
        }
        let n = normal(text);
        let (field, label) = match key(&n).as_str() {
            "budget" | "plafond" | "montant" => ("budget", None),
            "nombre de personnes" | "nombre de participants" | "effectif" => ("quantity", None),
            "duree" | "delai" => ("duration", None),
            _ => {
                let (field, label) = unit(n.strip_prefix("en ").unwrap_or(&n))?;
                (field, Some(label))
            }
        };
        if self.field.is_some_and(|k| k != field) || self.unit.is_some() {
            return None;
        }
        if self.field.is_some() && label.is_none() {
            return None;
        }
        self.field = Some(field);
        self.unit = label;
        Some(())
    }
    pub fn resolve(&self, root: &Value) -> Option<Result> {
        let specs = root["constraints"].as_array()?;
        let topic = root["topic"].as_str()?;
        let mut eligible = vec![];
        let mut incompatible = false;
        for (i, s) in specs.iter().enumerate() {
            let spec = &s["specification"];
            let q = &spec["numeric"];
            if !q.is_object() || self.field.is_some_and(|kind| spec["kind"] != kind) {
                continue;
            }
            let code = q["currency"].as_str().or_else(|| q["unit"].as_str())?;
            if self.unit.is_some_and(|u| u != code) {
                incompatible = true;
                continue;
            }
            if self
                .previous
                .as_ref()
                .is_some_and(|old| goal_reasoning::rational(q).as_ref() != Some(old))
            {
                continue;
            }
            eligible.push(i);
        }
        let (forced, proof) = binding::forced(specs, &eligible)?;
        let mut receipt = json!({"field":self.field,"unit":self.unit,"source":self.source,"direction":self.direction,
            "version":root["version"],"root":root["digest"],"hypothetical":self.hypothetical,
            "eligible":eligible.iter().map(|i|&specs[*i]["digest"]).collect::<Vec<_>>(),"proof":proof});
        if !eligible.is_empty() && forced.len() != 1 {
            let labels = eligible
                .iter()
                .filter_map(|i| description(&specs[*i]))
                .collect::<Vec<_>>()
                .join(" ou ");
            return Some(Result::Ask(
                format!("Pour {topic}, quel chiffre veux-tu revoir, « {labels} » ?"),
                receipt,
            ));
        }
        let base = forced.first().and_then(|i| specs.get(*i as usize));
        if base.is_none() && (self.previous.is_some() || incompatible || self.direction != 0) {
            return Some(Result::Decline(
                format!(
                    "Pour {topic}, je ne retrouve pas de valeur de départ correspondant à « {} ». Je laisse les critères inchangés.",
                    self.source
                ),
                receipt,
            ));
        }
        let q = base.map(|s| &s["specification"]["numeric"]);
        let inherited = q.and_then(|v| v["currency"].as_str().or_else(|| v["unit"].as_str()));
        let code = self
            .unit
            .or(inherited)
            .or_else(|| (self.field == Some("quantity")).then_some("personne"));
        let Some(code) = code else {
            let question = match self.field {
                Some("budget") => "Dans quelle devise exprimes-tu ce budget ?",
                Some("duration") => "Quelle est l’unité de cette durée ?",
                _ => "À quoi correspond cette quantité ?",
            };
            return Some(Result::Ask(
                format!("Pour {topic}, tu indiques « {} ». {question}", self.source),
                receipt,
            ));
        };
        let mut amount = self.count.clone();
        if let Some(base) = base {
            let prior = goal_reasoning::rational(q?)?;
            receipt["prior"] = base["digest"].clone();
            if self.direction != 0 {
                amount = if self.direction > 0 {
                    prior + amount
                } else {
                    prior - amount
                };
            } else if amount == prior && !self.cap {
                return Some(Result::Decline(
                    format!(
                        "Pour {topic}, cela correspond déjà à « {} ».",
                        description(base)?
                    ),
                    receipt,
                ));
            }
        }
        if amount <= BigRational::from_integer(0.into()) {
            return Some(Result::Decline(
                format!(
                    "Pour {topic}, cette modification ne laisserait aucune quantité positive. Je garde la version actuelle."
                ),
                receipt,
            ));
        }
        let value = continuation::decimal_display(&amount);
        let mode = if self.cap {
            "cap"
        } else {
            q.and_then(|v| v["mode"].as_str()).unwrap_or("stated")
        };
        let marker = match mode {
            "cap" => "maximum ",
            "strict_cap" => "moins de ",
            _ => "",
        };
        let canonical = match code {
            "EUR" => format!("budget {marker}{value} euros"),
            "USD" => format!("budget {marker}{value} dollars"),
            u => {
                let suffix = if u == "mois" || amount == BigRational::from_integer(1.into()) {
                    ""
                } else {
                    "s"
                };
                let prefix = if matches!(u, "minute" | "heure" | "jour" | "semaine" | "mois") {
                    "en"
                } else {
                    "pour"
                };
                format!("{prefix} {marker}{value} {u}{suffix}")
            }
        };
        let mut candidate = goal_graph::constraint(&canonical)?;
        if goal_reasoning::rational(candidate.numeric.as_ref()?)? != amount {
            return None;
        }
        candidate.source = self.source.clone();
        receipt["resolved"] = json!(candidate);
        let op = if base.is_some() {
            Op::Replace(candidate)
        } else {
            Op::Add(candidate)
        };
        Some(Result::Bound(op, receipt))
    }
}
