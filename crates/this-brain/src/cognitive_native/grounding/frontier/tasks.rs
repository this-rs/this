//! A task reading is a projection of user observations, never a new fact.
//! Replay edits in chronological order. Each reading owns the dependencies
//! needed to reconstruct it, including earlier operands of a running sum.
use super::*;
use num_rational::BigRational;
pub(super) mod agenda;
pub(super) use agenda::events;
mod amounts;
mod inventory;

type Source = Option<usize>;
#[derive(Clone, Debug)]
struct Slot<T> {
    value: T,
    source: Source,
}
impl<T> Slot<T> {
    fn new(value: T, source: Source) -> Self {
        Self { value, source }
    }
    fn attach(&self, mut i: Idea, name: &'static str, value: impl ToString) -> Idea {
        if let Some(s) = self.source {
            i = i.via(s)
        }
        i.slot(name, value)
    }
}

type History<'a> = Vec<(Source, &'a Turn)>;

// Keep punctuation within amounts and hyphenated number names. Share the
// goal graph's number domain, limits and exact rational representation.
fn quantities_in(s: &str) -> Vec<(BigRational, &str)> {
    re(r"(?iu)\b(?:\d+(?:[.,]\d+)?|\p{L}+(?:-\p{L}+)*)\b")
        .find_iter(s)
        .filter_map(|m| goal_graph::decimal(m.as_str()).map(|n| (n, s[m.end()..].trim_start())))
        .collect()
}

fn question(t: &Turn) -> bool {
    t.question
        || t.has(&[
            "combien",
            "rappelle moi",
            "redis moi",
            "qui reste",
            "quelle heure",
        ])
}

// A previously admitted project retains its own revision protocol.
fn readings(t: &Turn, prior: &[Turn], ideas: &mut Vec<Idea>, extend: bool) {
    if project_dialogue::start_preview(&t.text).is_some()
        || (t.has(&["objectif", "projet", "budget", "plafond"])
            && !t.has(&["par personne", "par participant", "par invite", "chacun"]))
        || t.has(&["peux tu", "montre", "commande", "envoie"]) && !question(t)
    {
        return;
    }
    // Discard unsupported hypotheticals once, before projecting any axis.
    let history: History<'_> = prior
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, t)| {
            !t.has(&[
                "si",
                "imagine",
                "suppose",
                "aurait",
                "peut etre",
                "selon",
                "parait",
                "pourrait",
                "semble",
                "dirait",
                "serait",
                "probablement",
                "hypothese",
                "imaginons",
                "ferait",
            ])
        })
        .map(|(k, t)| (Some(k), t))
        .chain(std::iter::once((None, t)))
        .collect();
    let project = prior
        .iter()
        .any(|p| p.act.starts_with("project_") || p.act.contains("goal_"));
    if extend {
        if !project {
            agenda::extend(t, &history, ideas);
        }
        inventory::extend(t, &history, ideas);
        return;
    }
    if !project {
        agenda::expand(t, &history, ideas);
    }
    if !project || t.has(&["par personne", "par participant", "par invite", "chacun"]) {
        amounts::expand(t, &history, ideas);
    }
    // Even when a project initialized the list, explicit item edits
    // belong to the list; its original project remains intact.
    inventory::expand(t, &history, ideas);
}

pub(super) fn guard(t: &Turn, prior: &[Turn]) -> bool {
    if prior.is_empty() || t.has(&["sujet", "somme", "difference", "produit", "calcule"]) {
        return false;
    }
    let mut pending = Vec::new();
    readings(t, prior, &mut pending, false);
    pending.iter().any(|i| !i.support.is_empty())
}

pub(super) fn expand(v: &View<'_>, ideas: &mut Vec<Idea>) {
    readings(&v.now, &v.prior, ideas, false)
}
pub(super) fn extend(v: &View<'_>, ideas: &mut Vec<Idea>) {
    readings(&v.now, &v.prior, ideas, true)
}
pub(super) fn render(_v: &View<'_>, i: &Idea) -> Option<String> {
    agenda::render(i)
        .or_else(|| amounts::render(i))
        .or_else(|| inventory::render(i))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn solve(lines: &[&str]) -> (Idea, String, Value) {
        let (now, history) = lines.split_last().unwrap();
        let memory = Memory::default();
        let v = View {
            now: Turn::new(now, "", ""),
            prior: history
                .iter()
                .rev()
                .enumerate()
                .map(|(k, text)| Turn::new(text, &k.to_string(), "grounding_v4_listen"))
                .collect(),
            formal: false,
            memory: &memory,
        };
        let mut ideas = vec![];
        expand(&v, &mut ideas);
        let (choice, trace) = choose::solve(&v, ideas).expect("a proved reading");
        let text = render(&v, &choice).unwrap();
        (choice, text, trace)
    }
    #[test]
    fn compares_clock_trials_with_shared_deadline() {
        let mut lines = vec![
            "Je dois être au cours à 14 h 10.",
            "Le trajet dure 22 minutes.",
            "À 13 h 55, ça passe ?",
        ];
        let (late, _, trace) = solve(&lines);
        assert_eq!(late.get("feasible"), Some("false"));
        assert_eq!(late.get("delta"), Some("7"));
        assert!(trace["readings"].as_array().unwrap().len() > 1);
        lines.push("Et à 13h40 ?");
        assert_eq!(solve(&lines).0.get("delta"), Some("8"));
        lines.push("Lequel choisir ?");
        let (best, _, _) = solve(&lines);
        assert_eq!(best.get("start"), Some("13 h 40"));
        assert_eq!(best.support.len(), 3);
    }
    #[test]
    fn day_and_hour_bind_separately() {
        let mut lines = vec!["J’ai rendez-vous mardi.", "Je t’ai donné l’heure ?"];
        assert_eq!(solve(&lines).0.mode, Mode::Abstain);
        lines.extend([
            "C’est à midi et demi.",
            "Finalement vendredi.",
            "Quelle heure ?",
        ]);
        let (result, _, _) = solve(&lines);
        assert_eq!(result.get("day"), Some("vendredi"));
        assert_eq!(result.get("deadline"), Some("12 h 30"));
        assert!(!result.support.contains(&3));
    }
    #[test]
    fn rate_revision_keeps_group_and_constraint() {
        let lines = [
            "On prépare un repas pour huit, sans sel.",
            "Trois amis de plus.",
            "Deux galettes par personne.",
            "Finalement une galette par personne.",
            "Rappelle-moi la quantité.",
        ];
        let (result, _, _) = solve(&lines);
        assert_eq!(result.get("total"), Some("11"));
        assert_eq!(result.get("constraint"), Some("sans sel"));
        assert!(!result.support.contains(&1));
    }
    #[test]
    fn list_revision_is_item_scoped() {
        let (result, _, _) = solve(&[
            "Je dois emporter mes bottes et ma veste.",
            "Et mon bonnet.",
            "Retire les bottes.",
            "Je prends quoi ?",
        ]);
        assert_eq!(result.get("excluded"), Some("mes bottes"));
        assert_eq!(result.get("included"), Some("mon bonnet et ma veste"));
    }
    #[test]
    fn projected_debits_do_not_rewrite_the_balance() {
        let (result, _, _) = solve(&[
            "J’ai 20,50 euros.",
            "Je dépense cinq au marché et trois en fruits.",
            "Je dois payer encore 2 €.",
            "Combien me restera-t-il ?",
        ]);
        assert_eq!(result.get("balance"), Some("12,5"));
        assert_eq!(result.get("estimate"), Some("10,5"));
        assert_eq!(result.support.len(), 3);
    }
}

#[cfg(test)]
mod contract {
    use super::*;

    fn run(lines: &[&str]) -> Value {
        let mut r = turn(&json!({"op":"inspect","records":[]})).unwrap();
        for line in lines {
            let request = json!({"text":line,"records":r["records"],"require_graph":true,"actual_graph":r["graph"]});
            r = turn(&request).unwrap();
            eprintln!("{line} => {} {}", r["act"], r["text"]);
        }
        r
    }

    #[test]
    fn native_replays_tasks() {
        let mut issues = vec![];
        for (case, expected) in [
            (
                &[
                    "J’ai 20,50 euros.",
                    "Je dépense cinq au marché et trois en fruits.",
                    "Je dois payer encore 2 €.",
                    "Combien me restera-t-il ?",
                ][..],
                "10,5",
            ),
            (
                &[
                    "On prépare un repas pour huit, sans sel.",
                    "Trois amis de plus.",
                    "Deux galettes par personne.",
                    "Finalement une galette par personne.",
                    "Rappelle-moi la quantité.",
                ],
                "11",
            ),
            (
                &[
                    "Je dois emporter mes bottes et ma veste.",
                    "Et mon bonnet.",
                    "Retire les bottes.",
                    "Je prends quoi ?",
                ],
                "bonnet",
            ),
            (
                &[
                    "J’ai rendez-vous mardi.",
                    "Je t’ai donné l’heure ?",
                    "C’est à midi et demi.",
                    "Finalement vendredi.",
                    "Quelle heure ?",
                ],
                "12 h 30",
            ),
            (
                &[
                    "Je dois être au cours à 14 h 10.",
                    "Le trajet dure 22 minutes.",
                    "À 13 h 55, ça passe ?",
                    "Et à 13h40 ?",
                    "Lequel choisir ?",
                ],
                "13 h 40",
            ),
        ] {
            let r = run(case);
            if !r["text"].as_str().unwrap().contains(expected) {
                issues.push(expected)
            }
        }
        assert!(issues.is_empty(), "{issues:?}");
    }
}
