//! Exact transformations. A sum is scoped by a dimension; a per-unit
//! rate remains a distinct operand until a compatible count is available.
use super::*;
use num_traits::{Signed, Zero};

#[derive(Default)]
struct Sum {
    entries: Vec<Slot<BigRational>>,
}
impl Sum {
    fn total(&self) -> Option<BigRational> {
        (!self.entries.is_empty()).then(|| self.entries.iter().map(|x| &x.value).sum())
    }
    fn attach(&self, mut idea: Idea, role: &'static str) -> Idea {
        let mut terms = vec![];
        for x in &self.entries {
            if let Some(s) = x.source {
                idea = idea.via(s)
            }
            let sign = if x.value.is_negative() {
                "−"
            } else if terms.is_empty() {
                ""
            } else {
                "+"
            };
            terms.push(format!("{sign}{}", number(&x.value.abs())))
        }
        idea.slot(role, terms.join(" "))
    }
    fn set(&mut self, source: Source, q: BigRational) {
        self.entries = vec![Slot::new(q, source)]
    }
    fn change(&mut self, source: Source, delta: BigRational) {
        self.entries.push(Slot::new(delta, source));
    }
}

#[derive(Default)]
struct Ledger {
    amount: Sum,
    // Projected debits must never be subtracted from the observed balance.
    pending: Sum,
    unresolved: bool,
    overlap: bool,
}

fn euros(rest: &str) -> bool {
    rest.starts_with('€')
        || matches!(
            normal(rest).split_whitespace().next(),
            Some("euros" | "euro")
        )
}

impl Ledger {
    fn apply(&mut self, t: &Turn, source: Source) -> bool {
        // A tender or amount alone does not identify a payer. Only
        // first-person clauses can change this personal ledger. In
        // particular a quoted balance query cannot open a new account.
        if source.is_some() && question(t) {
            return false;
        }
        let out = re(
            r"\b(?:j (?:en |ai |ai deja )?|je (?:dois |vais |devrai |prevois de |viens de )?)(?:depense|depenser|paye|paie|payer|debourse|donne|utilise|retire|achete|acheter)\b",
        );
        let incoming =
            re(r"\b(?:j (?:ai |en )?|je (?:vais |dois )?)(?:recois|recu|ajoute|gagne|rajoute)\b");
        let debit = out.is_match(&t.n);
        let credit = incoming.is_match(&t.n);
        let opening=re(r"^(?:j ai (?:encore |exactement |maintenant )?\w+ (?:euros?|en poche)\b|je pars |je dispose de |il me reste )").is_match(&t.n)
            || re(r"(?i)^j['’]ai\s+\d+(?:[,.]\d+)?\s*(?:euros?|€)").is_match(t.text.trim());
        if !opening && !debit && !credit {
            return false;
        }
        let planned = question(t)
            || t.has(&[
                "dois", "faut", "devrai", "prevois", "vais", "reste a", "encore a",
            ]);
        let money = t.has(&["euros", "euro"]) || t.text.contains('€');
        if t.has(&["budget", "plafond"]) || (self.amount.entries.is_empty() && !money) {
            return false;
        };
        if t.has(&[
            "dollars", "livres", "francs", "pas", "jamais", "aucun", "annule", "annuler", "ne plus",
        ]) || t.text.contains(['$', '£', '-']) && t.text.contains(|c: char| c.is_ascii_digit())
        {
            if debit || credit {
                self.unresolved = true
            }
            return false;
        }
        let qs = quantities_in(&t.text);
        if opening && money && !debit && !credit && !question(t) {
            let mut candidates = qs.iter().filter(|(_, r)| euros(r));
            if let Some((q, _)) = candidates.next().filter(|_| candidates.next().is_none()) {
                self.amount.set(source, q.clone());
                self.pending.entries.clear();
                self.unresolved = false;
                self.overlap = false;
                return true;
            }
        }
        if self.amount.entries.is_empty() || (!debit && !credit) {
            return false;
        }
        // With no repeated currency, require an anaphoric transaction.
        if !money && !t.has(&["en", "depense", "debourse", "paie", "paye", "payer"]) {
            return false;
        }
        // A coordinated transfer can introduce a different payer.
        // Never collect all its raw amounts as one personal expense.
        if re(r"\b(?:depense|depensent|payer|paye|paie|paient|donne|achete|gagne|recoit|recois|rajoute|retire|debourse|utilise|rembourse)\b")
            .find_iter(&t.n)
            .nth(1)
            .is_some() || re(r"\b(?:et|puis|mais)\s+\p{Lu}\p{L}+\s+").is_match(&t.text)
        {
            self.unresolved = true;
            return true;
        }
        let mut values = vec![];
        for (q, rest) in qs {
            let bare = rest.trim_matches(['.', ',', '?', '!']).is_empty()
                || matches!(
                    normal(rest).split_whitespace().next(),
                    Some("et" | "pour" | "en" | "chez" | "au" | "a" | "de" | "sur" | "puis")
                );
            if euros(rest) || bare {
                values.push(q)
            } else if q != BigRational::from_integer(1.into()) {
                self.unresolved = true
            }
        }
        if values.is_empty() || debit == credit || t.has(&["chacun", "chaque", "piece", "l unite"])
        {
            if !question(t) {
                self.unresolved = true
            }
            return self.unresolved;
        }
        let sum: BigRational = values.into_iter().sum();
        let delta = if debit { -sum } else { sum };
        // An identical prospective and observed debit may refer to a
        // single payment. Its effect on the present balance is known; its
        // effect on a future estimate still needs a disambiguation.
        if self.pending.entries.iter().any(|e| e.value == delta)
            && !t.has(&["en plus", "autre paiement", "paiement supplementaire"])
        {
            self.overlap = true;
        }
        let bank = if planned {
            &mut self.pending
        } else {
            &mut self.amount
        };
        if t.has(&["correction", "plutot", "en fait"]) && bank.entries.len() > usize::from(!planned)
        {
            bank.entries.pop();
        }
        bank.change(source, delta);
        true
    }
    fn expand(&self, t: &Turn, touched: bool, ideas: &mut Vec<Idea>) {
        let Some(balance) = self.amount.total() else {
            return;
        };
        let personal = t.has(&["me", "mon", "moi", "j ai", "il m en", "ma poche"]);
        let bare=re(r"^(?:et |alors )?(?:il (?:en )?reste combien|combien (?:il )?(?:en )?reste(?: t il)?|quel solde|combien encore)$").is_match(&t.n);
        if !(touched
            || question(t)
                && (personal || bare)
                && t.has(&[
                    "reste",
                    "restera",
                    "resterait",
                    "euros",
                    "euro",
                    "solde",
                    "argent",
                    "encore combien",
                ]))
        {
            return;
        }
        let future = t.has(&["restera", "resterait", "apres", "prevu", "ensuite", "alors"]);
        let mut base = self
            .amount
            .attach(
                Idea::new(
                    "task_balance",
                    Mode::Read,
                    self.amount.entries[0].source,
                    12,
                ),
                "terms",
            )
            .slot("unit", "EUR");
        if self.unresolved {
            base.kind = "task_balance_unknown";
            base.mode = Mode::Ask;
            ideas.push(base);
            return;
        }
        base = base
            .slot("balance", number(&balance.abs()))
            .slot("negative", balance.is_negative());
        base = base.slot(
            "operation",
            if touched {
                if self.amount.entries.len() == 1 {
                    "opening"
                } else {
                    "update"
                }
            } else {
                "read"
            },
        );
        if self.overlap && (touched || future) {
            let mut clarify = self.pending.attach(base, "pending");
            clarify.kind = "task_balance_match";
            clarify.mode = Mode::Ask;
            ideas.push(clarify);
            return;
        }
        ideas.push(base.clone());
        if !(future || self.pending.entries.iter().any(|e| e.source.is_none())) {
            return;
        }
        if let Some(change) = self.pending.total() {
            let estimate = balance + change;
            let mut proposal = self.pending.attach(base, "pending");
            proposal.kind = "task_forecast";
            proposal.mode = Mode::Propose;
            proposal = proposal.slot("operation", if touched { "projection" } else { "read" });
            ideas.push(
                proposal
                    .slot("estimate", number(&estimate.abs()))
                    .slot("short", estimate.is_negative())
                    .signal("projection", if touched || future { 2 } else { 0 })
                    .signal("separate_balances", 1),
            );
        }
    }
}

#[derive(Default)]
struct Scale {
    count: Sum,
    rate: Option<Slot<BigRational>>,
    item: String,
    excluded: Option<Slot<String>>,
    budget: Option<Slot<(BigRational, bool)>>,
}
impl Scale {
    fn apply(&mut self, t: &Turn, source: Source) -> bool {
        if source.is_some() && question(t) {
            return false;
        }
        let mut changed = false;
        // Only a typed project constraint can supply the cap. A projected
        // budget is not an observed amount in the personal ledger.
        if t.has(&["budget", "plafond"]) && !question(t) {
            self.budget = None;
            let mut budgets = t
                .clauses
                .iter()
                .filter_map(|s| goal_graph::constraint(s))
                .filter(|c| c.kind == "budget")
                .filter_map(|c| c.numeric);
            if let Some(n) = budgets.next().filter(|_| budgets.next().is_none()) {
                if n["currency"] == "EUR" {
                    if let Some((a, b)) = n["numerator"]
                        .as_str()
                        .and_then(goal_graph::decimal)
                        .zip(n["denominator"].as_str().and_then(goal_graph::decimal))
                    {
                        self.budget = Some(Slot::new((a / b, n["mode"] == "strict_cap"), source));
                    }
                }
            }
        }
        let rate = t.has(&[
            "chacun",
            "chacune",
            "par personne",
            "par tete",
            "par enfant",
            "par invite",
            "par participant",
        ]);
        let count = t.has(&[
            "on est",
            "on sera",
            "nous sommes",
            "nous serons",
            "pour",
            "participants",
            "invites",
            "personnes",
            "enfants",
            "amis",
            "convives",
        ]);
        let add = t.has(&["de plus", "s ajoutent", "rejoignent", "en plus"]);
        let sub = t.has(&["de moins", "annulent", "desistent", "ne viennent plus"]);
        if rate || count || add || sub {
            for (q, rest) in quantities_in(&t.text) {
                if !q.is_integer() || q.is_zero() || euros(rest) {
                    continue;
                }
                let unit = normal(rest);
                let first = unit.split_whitespace().next().unwrap_or_default();
                let persons = matches!(
                    first,
                    "participant"
                        | "participants"
                        | "personne"
                        | "personnes"
                        | "invites"
                        | "invite"
                        | "convives"
                        | "amis"
                        | "enfants"
                        | "ami"
                        | "enfant"
                );
                if persons && add != sub && !self.count.entries.is_empty() && !question(t) {
                    self.count.change(source, if add { q } else { -q });
                    changed = true;
                } else if count
                    && !question(t)
                    && (persons
                        || (!rate
                            && matches!(
                                first,
                                "" | "sans" | "avec" | "ce" | "demain" | "aujourd" | "finalement"
                            )))
                {
                    self.count.set(source, q);
                    changed = true;
                } else if rate && !persons && !t.has(&["pas", "jamais"]) {
                    // The unit ends at the distribution marker; the label is
                    // left as uttered and does not become an entity assertion.
                    let noun =
                        re(r"(?i)^(?:seul[e]?\s+)?([\p{L}’-]+)\s+(?:chacun|par\s+)").captures(rest);
                    if let Some(c) = noun {
                        self.item = c[1].to_owned();
                        self.rate = Some(Slot::new(q, source));
                        changed = true;
                    }
                }
            }
        }
        if !self.count.entries.is_empty() && !question(t) {
            if let Some(m) = re(r"(?i)\bsans\s+[^,.;?!]+").find(&t.text) {
                if let Some(c) = goal_graph::constraint(m.as_str()).filter(|x| x.kind == "exclude")
                {
                    self.excluded = Some(Slot::new(c.source, source));
                    changed = true
                }
            }
        }
        changed
    }

    fn expand(&self, t: &Turn, touched: bool, ideas: &mut Vec<Idea>) {
        if !(touched
            || question(t)
                && t.has(&[
                    "total",
                    "combien",
                    "quantite",
                    "chacun",
                    "personnes",
                    "invites",
                    "eviter",
                ]))
        {
            return;
        }
        let mut base = Idea::new(
            "task_people",
            Mode::Read,
            self.count.entries.first().and_then(|x| x.source),
            9,
        );
        if let Some(x) = &self.excluded {
            base = x.attach(base, "constraint", &x.value)
        }
        let count = self.count.total().filter(|n| n.is_positive());
        if let Some(x) = &count {
            base = self
                .count
                .attach(base, "people_terms")
                .slot("count", number(x));
            ideas.push(base.clone());
        }
        if let Some((budget, size)) = self.budget.as_ref().zip(count.as_ref()) {
            if t.has(&[
                "par personne",
                "par participant",
                "chacun",
                "par tete",
                "par invite",
                "par enfant",
                "partager",
                "repartir",
            ]) {
                let mut split = budget.attach(base.clone(), "budget", number(&budget.value.0));
                split.kind = "task_allocation";
                split.mode = Mode::Propose;
                ideas.push(
                    split
                        .slot("unit", "EUR")
                        .slot("share", number(&(&budget.value.0 / size)))
                        .slot("strict", budget.value.1)
                        .signal("per_person", 3)
                        .signal("cap", 3),
                );
            }
        }
        if let Some(rate) = &self.rate {
            let mut recipe = rate
                .attach(base, "rate", number(&rate.value))
                .slot("unit", &self.item);
            if let Some(q) = count {
                recipe.kind = "task_product";
                if question(t) && rate.source.is_none() {
                    recipe.mode = Mode::Propose;
                }
                ideas.push(
                    recipe
                        .slot("total", number(&(q * &rate.value)))
                        .signal("compatible_units", 3)
                        .signal("per_person", 2),
                );
            } else {
                recipe.kind = "task_count_needed";
                recipe.mode = Mode::Ask;
                ideas.push(recipe.signal("rate", 1));
            }
        }
    }
}

pub(super) fn expand(now: &Turn, history: &History<'_>, ideas: &mut Vec<Idea>) {
    let (mut ledger, mut scale) = (Ledger::default(), Scale::default());
    let mut cash = false;
    let mut changed = false;
    for &(source, t) in history {
        cash = ledger.apply(t, source);
        changed = scale.apply(t, source);
    }
    ledger.expand(now, cash, ideas);
    scale.expand(now, changed, ideas)
}

pub(super) fn render(i: &Idea) -> Option<String> {
    let constraint = i
        .get("constraint")
        .map(|x| format!(", {x}"))
        .unwrap_or_default();
    let balance = || {
        Some(if i.get("negative")? == "true" {
            format!("Il te manque {} €", i.get("balance")?)
        } else {
            format!("Il te reste {} €", i.get("balance")?)
        })
    };
    Some(match i.kind {
        "task_people" => format!("Je compte {} personnes{constraint}.", i.get("count")?),
        "task_product" => {
            let mut unit = i.get("unit")?.to_owned();
            if i.get("total")? != "1" && !unit.ends_with(['s', 'x', 'z']) {
                unit.push('s')
            }
            let qualifier = if i.mode == Mode::Propose {
                "Avec cette hypothèse, il faudrait "
            } else {
                ""
            };
            format!(
                "{qualifier}{} × {} = {} {unit} au total{constraint}.",
                i.get("count")?,
                i.get("rate")?,
                i.get("total")?
            )
        }
        "task_count_needed" => format!(
            "À raison de {} {} par personne, pour combien de personnes ?",
            i.get("rate")?,
            i.get("unit")?
        ),
        "task_allocation" => {
            let limit = if i.get("strict")? == "true" {
                "moins de "
            } else {
                ""
            };
            format!(
                "En répartissant le budget à parts égales, cela donne {limit}{} € par personne ({} € ÷ {}).",
                i.get("share")?,
                i.get("budget")?,
                i.get("count")?
            )
        }
        "task_balance" => match i.get("operation")? {
            "opening" => format!("Tu pars avec {} €.", i.get("balance")?),
            "update" => format!("{} ({} €).", balance()?, i.get("terms")?),
            _ => format!("{}.", balance()?),
        },
        "task_balance_match" => format!(
            "{} pour le moment. S’agit-il du paiement prévu ou d’un autre du même montant ?",
            balance()?
        ),
        "task_balance_unknown" => {
            "Quel montant en euros faut-il ajouter ou retirer du solde ?".into()
        }
        "task_forecast" => {
            let verb = if i.get("short")? == "true" {
                "manquerait"
            } else {
                "resterait"
            };
            if i.get("operation")? == "read" {
                format!(
                    "Il te {verb} {} € après cette opération.",
                    i.get("estimate")?
                )
            } else {
                format!(
                    "{} pour le moment. Ensuite, il te {verb} {} €.",
                    balance()?,
                    i.get("estimate")?
                )
            }
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn readings(lines: &[&str]) -> Vec<Idea> {
        let turns = lines
            .iter()
            .map(|s| Turn::new(s, "", ""))
            .collect::<Vec<_>>();
        let mut ideas = vec![];
        let history = turns
            .iter()
            .rev()
            .enumerate()
            .rev()
            .map(|(i, t)| (i.checked_sub(1), t))
            .collect();
        expand(turns.last().unwrap(), &history, &mut ideas);
        ideas
    }
    #[test]
    fn only_observed_personal_debits_change_the_balance() {
        let ideas = readings(&[
            "J’ai 20 euros.",
            "Nora dépense 7 euros.",
            "Je paie 4 euros ?",
            "Il me reste combien ?",
        ]);
        assert_eq!(ideas[0].get("balance"), Some("20"));
        assert_eq!(ideas[0].support, vec![2]);
        let ideas = readings(&[
            "J’ai 20 euros.",
            "Je dois payer 5 euros.",
            "J’ai payé 5 euros.",
        ]);
        assert_eq!(ideas[0].get("balance"), Some("15"));
        assert_eq!(ideas[0].mode, Mode::Ask);
        assert!(!ideas.iter().any(|i| i.kind == "task_forecast"));
        let repeated = readings(&[
            "J’ai 20 euros.",
            "Je dois payer 5 euros.",
            "Je paie 5 euros ?",
        ]);
        assert_eq!(repeated[0].get("balance"), Some("20"));
        assert_eq!(repeated[0].mode, Mode::Ask);
    }
    #[test]
    fn mixed_payers_leave_the_personal_debit_unresolved() {
        let ideas = readings(&[
            "J’ai 20 euros.",
            "Je paie 3 euros et Nora paie 4 euros.",
            "Il me reste combien ?",
        ]);
        assert_eq!(ideas[0].mode, Mode::Ask);
        assert!(ideas[0].get("balance").is_none());
    }
    #[test]
    fn a_queried_rate_is_local_to_the_question() {
        let mut lines = vec!["Nous sommes cinq.", "Deux biscuits par personne ?"];
        let ideas = readings(&lines);
        assert!(
            ideas
                .iter()
                .any(|i| i.get("total") == Some("10") && i.mode == Mode::Propose)
        );
        lines.push("Combien au total ?");
        assert!(!readings(&lines).iter().any(|i| i.kind == "task_product"));
    }
}
