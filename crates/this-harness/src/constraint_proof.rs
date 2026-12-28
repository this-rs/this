//! Native proof boundary: a solver proposal is never a verified verdict.
//! The checker is deterministic, bounded, and independent of callers, tools, and transports.
use crate::{Declaration, Outcome, ToolCall, ToolSpec, Toolbox};
use async_trait::async_trait;
use serde_json::json;
const MAX_VARS: usize = 96;
const MAX_INPUT_CLAUSES: usize = 8_192;
const MAX_PROOF_CLAUSES: usize = 16_384;
const MAX_CONFLICTS: u32 = 100_000;
const VERIFY_CHECKS: u32 = 35_000_000;
/// Widest exclusive-or constraint a parity argument may name: 2^8 assignments to enumerate.
const MAX_PARITY_VARS: usize = 8;

#[derive(Clone, Debug)]
pub struct Cnf {
    pub vars: usize,
    pub clauses: Vec<Vec<i32>>,
}

#[derive(Clone, Debug)]
pub enum Witness {
    Model(Vec<bool>),
    /// Addition-only reverse-unit-propagation steps. Not general DRAT.
    RupAdditionsV1(Vec<Vec<i32>>),
    /// A parity argument. Each group lists input clauses, by index, that together state
    /// exactly one exclusive-or constraint over their variables; the constraints of all the
    /// groups sum to `0 = 1`.
    ParityV1(Vec<Vec<u32>>),
    /// A Hall violation. `items` lists input clauses, by index, over pairwise distinct
    /// variables. `places` splits their literals into fewer groups than there are items,
    /// and an input clause forbids any two literals of a group that come from two items:
    /// one true literal per item cannot fit.
    HallV1 {
        items: Vec<u32>,
        places: Vec<Vec<i32>>,
    },
    Unknown,
}

impl Witness {
    /// What the tool says it checked. Never a verdict.
    fn kind(&self) -> &'static str {
        match self {
            Witness::Model(_) => "assignment",
            Witness::RupAdditionsV1(_) => "addition-only RUP proof",
            Witness::ParityV1(_) => "parity argument",
            Witness::HallV1 { .. } => "Hall violation",
            Witness::Unknown => "nothing",
        }
    }
}

/// Host-supplied, bounded producer. Not an OS, repository or model capability.
pub trait Producer {
    fn propose(&self, cnf: &Cnf, conflicts: u32) -> Witness;
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Checked {
    Satisfiable,
    Unsatisfiable,
    Unknown,
    InvalidRequest,
    InvalidWitness,
}

fn valid_cnf(cnf: &Cnf) -> bool {
    cnf.vars <= MAX_VARS
        && cnf.clauses.len() <= MAX_INPUT_CLAUSES
        && cnf.clauses.iter().all(|c| valid_clause(c, cnf.vars))
}

/// Check a solver proposal against the admitted constraints, without invoking a solver.
pub fn verify_witness(cnf: &Cnf, witness: Witness) -> Checked {
    if !valid_cnf(cnf) {
        return Checked::InvalidRequest;
    }
    verify_admitted_witness(cnf, witness)
}

/// Ask a producer only after validating the instance and its search budget.
pub fn check_trial(p: &impl Producer, cnf: &Cnf, conflicts: u32) -> Checked {
    checked_trial(p, cnf, conflicts).0
}

/// The verdict, and the kind of witness the producer handed in for it.
fn checked_trial(p: &impl Producer, cnf: &Cnf, conflicts: u32) -> (Checked, &'static str) {
    if conflicts > MAX_CONFLICTS || !valid_cnf(cnf) {
        return (Checked::InvalidRequest, "nothing");
    }
    if conflicts == 0 {
        return (Checked::Unknown, "nothing");
    }
    let witness = p.propose(cnf, conflicts);
    let kind = witness.kind();
    (verify_admitted_witness(cnf, witness), kind)
}

fn verify_admitted_witness(cnf: &Cnf, witness: Witness) -> Checked {
    match witness {
        Witness::Unknown => Checked::Unknown,
        Witness::Model(model) => {
            if model.len() == cnf.vars
                && cnf
                    .clauses
                    .iter()
                    .all(|c| c.iter().any(|&l| model[var(l) - 1] == (l > 0)))
            {
                Checked::Satisfiable
            } else {
                Checked::InvalidWitness
            }
        }
        Witness::RupAdditionsV1(proof) => rup(cnf, proof),
        Witness::ParityV1(groups) => parity(cnf, &groups, VERIFY_CHECKS),
        Witness::HallV1 { items, places } => hall(cnf, &items, &places),
    }
}

/// Sum the exclusive-or constraints the groups state. Sound because each group implies its
/// constraint, and constraints over the same variables add up: no variable left and a right
/// side of one is `0 = 1`.
fn parity(cnf: &Cnf, groups: &[Vec<u32>], mut fuel: u32) -> Checked {
    let named: usize = groups.iter().map(Vec::len).sum();
    if groups.is_empty() || named > 2 * MAX_INPUT_CLAUSES {
        return Checked::InvalidWitness;
    }
    let (mut left, mut right) = (0u128, false);
    for group in groups {
        match stated_parity(cnf, group, &mut fuel) {
            None => return Checked::Unknown,
            Some(None) => return Checked::InvalidWitness,
            Some(Some((vars, odd))) => {
                left ^= vars;
                right ^= odd;
            }
        }
    }
    if left == 0 && right {
        Checked::Unsatisfiable
    } else {
        Checked::InvalidWitness
    }
}

/// The variables of a group and whether an odd number of them must be true, when the
/// group's clauses allow exactly the assignments of one parity. `None` when fuel runs out.
fn stated_parity(cnf: &Cnf, group: &[u32], fuel: &mut u32) -> Option<Option<(u128, bool)>> {
    // The existing per-constraint bound cannot exceed this width. Decline
    // impossible lengths before copying indices or collecting references.
    if group.len() > 1 << MAX_PARITY_VARS {
        return Some(None);
    }
    let mut distinct = group.to_vec();
    distinct.sort_unstable();
    distinct.dedup();
    let rows: Option<Vec<&Vec<i32>>> = group.iter().map(|&i| cnf.clauses.get(i as usize)).collect();
    let Some(rows) = rows.filter(|r| !r.is_empty() && distinct.len() == group.len()) else {
        return Some(None);
    };
    let mask = |c: &[i32]| c.iter().fold(0u128, |m, &l| m | 1 << var(l));
    let vars = mask(rows[0]);
    let order: Vec<usize> = (1..=cnf.vars).filter(|v| vars >> v & 1 == 1).collect();
    let k = order.len();
    if k == 0 || k > MAX_PARITY_VARS || rows.len() > 1 << k || rows.iter().any(|c| mask(c) != vars)
    {
        return Some(None);
    }
    let (mut allowed, mut odd) = (0usize, None);
    for bits in 0..1u32 << k {
        let holds = |l: i32| {
            order
                .iter()
                .position(|&v| v == var(l))
                .is_some_and(|at| (bits >> at & 1 == 1) == (l > 0))
        };
        let mut satisfied = true;
        for row in &rows {
            tick(fuel)?;
            if !row.iter().any(|&l| holds(l)) {
                satisfied = false;
                break;
            }
        }
        if satisfied {
            let parity = bits.count_ones() % 2 == 1;
            if odd.is_some_and(|o| o != parity) {
                return Some(None);
            }
            odd = Some(parity);
            allowed += 1;
        }
    }
    // Exactly one parity class: the group is that constraint, no more and no less.
    Some(
        odd.filter(|_| allowed == 1 << (k - 1))
            .map(|odd| (vars, odd)),
    )
}

/// Pigeonhole on the input's own clauses. Sound because the items share no variable, so
/// one true literal per item means as many true literals as items; with fewer places, two
/// of them from two items share a place, and an input clause forbids exactly that.
fn hall(cnf: &Cnf, items: &[u32], places: &[Vec<i32>]) -> Checked {
    let n = cnf.vars;
    if places.is_empty() || places.len() >= items.len() || items.len() > n {
        return Checked::InvalidWitness;
    }
    let side = 2 * (n + 1);
    // The item that holds each literal; no variable twice across the items.
    let mut holder = vec![usize::MAX; side];
    let mut used = vec![false; n + 1];
    let mut held = 0usize;
    for (i, &at) in items.iter().enumerate() {
        let Some(clause) = cnf.clauses.get(at as usize).filter(|c| !c.is_empty()) else {
            return Checked::InvalidWitness;
        };
        for &l in clause {
            if std::mem::replace(&mut used[var(l)], true) {
                return Checked::InvalidWitness;
            }
            holder[idx(l)] = i;
            held += 1;
        }
    }
    // What the input forbids: `x` and `y` both true, for each clause that is `-x -y`.
    let mut forbidden = vec![false; side * side];
    // Hall only reads the normalized row here. Reuse its storage across
    // all premises, including rows that turn out to be tautologies.
    let mut row = Vec::new();
    for clause in &cnf.clauses {
        row.clear();
        row.extend_from_slice(clause);
        if !normalize(&mut row) {
            continue;
        }
        if let [a, b] = row[..] {
            forbidden[idx(-a) * side + idx(-b)] = true;
            forbidden[idx(-b) * side + idx(-a)] = true;
        }
    }
    // The places hold every literal of the items once, and nothing else.
    let mut placed = vec![false; side];
    let mut count = 0usize;
    for place in places {
        for (k, &x) in place.iter().enumerate() {
            if !(1..=n).contains(&var(x))
                || holder[idx(x)] == usize::MAX
                || std::mem::replace(&mut placed[idx(x)], true)
            {
                return Checked::InvalidWitness;
            }
            count += 1;
            for &y in &place[..k] {
                if holder[idx(x)] != holder[idx(y)] && !forbidden[idx(x) * side + idx(y)] {
                    return Checked::InvalidWitness;
                }
            }
        }
    }
    if count == held {
        Checked::Unsatisfiable
    } else {
        Checked::InvalidWitness
    }
}

fn var(l: i32) -> usize {
    l.unsigned_abs() as usize
}

fn valid_clause(c: &[i32], n: usize) -> bool {
    c.len() <= 2 * n && c.iter().all(|&l| (1..=n).contains(&var(l)))
}

/// Sort and deduplicate in place. A tautology is not a usable row.
fn normalize(c: &mut Vec<i32>) -> bool {
    c.sort_unstable();
    c.dedup();
    !c.iter().any(|l| c.binary_search(&-l).is_ok())
}

fn canonical(mut c: Vec<i32>) -> Option<Vec<i32>> {
    normalize(&mut c).then_some(c)
}

fn rup(cnf: &Cnf, proof: Vec<Vec<i32>>) -> Checked {
    rup_with_fuel(cnf, proof, VERIFY_CHECKS)
}

fn rup_with_fuel(cnf: &Cnf, proof: Vec<Vec<i32>>, mut fuel: u32) -> Checked {
    if proof.len() > MAX_PROOF_CLAUSES
        || !proof.last().is_some_and(Vec::is_empty)
        || !proof.iter().all(|c| valid_clause(c, cnf.vars))
    {
        return Checked::InvalidWitness;
    }
    let mut state = VerifyState::new(cnf.vars);
    for c in cnf.clauses.iter().cloned().filter_map(canonical) {
        state.add(c);
    }
    for c in proof {
        // The small CDCL producer emits no tautological learned clauses.
        let Some(c) = canonical(c) else {
            return Checked::InvalidWitness;
        };
        match state.conflict(&c, &mut fuel) {
            Some(true) => state.add(c),
            Some(false) => return Checked::InvalidWitness,
            None => return Checked::Unknown,
        }
    }
    Checked::Unsatisfiable
}

fn idx(x: i32) -> usize {
    2 * var(x) + usize::from(x < 0)
}
fn implied(l: i32, val: &mut [i8], q: &mut Vec<i32>) -> bool {
    let sign = if l > 0 { 1 } else { -1 };
    let slot = &mut val[var(l)];
    if *slot == 0 {
        *slot = sign;
        q.push(l);
    }
    *slot == sign
}
fn tick(fuel: &mut u32) -> Option<()> {
    *fuel = fuel.checked_sub(1)?;
    Some(())
}
struct VerifyState {
    clauses: Vec<Vec<i32>>,
    watches: Vec<Vec<usize>>,
    units: Vec<i32>,
    already_empty: bool,
    values: Vec<i8>,
    trail: Vec<i32>,
}

impl VerifyState {
    fn new(n: usize) -> Self {
        Self {
            clauses: vec![],
            watches: vec![vec![]; 2 * (n + 1)],
            units: vec![],
            already_empty: false,
            values: vec![0; n + 1],
            trail: Vec::new(),
        }
    }

    fn add(&mut self, c: Vec<i32>) {
        match c.len() {
            0 => self.already_empty = true,
            1 => self.units.push(c[0]),
            _ => {
                let key = self.clauses.len();
                self.watches[idx(c[0])].push(key);
                self.watches[idx(c[1])].push(key);
                self.clauses.push(c);
            }
        }
    }

    /// Independent checker: negate only the proposed clause. Retain the
    /// watcher positions, not assignments or any decisions, between steps.
    fn conflict(&mut self, lemma: &[i32], fuel: &mut u32) -> Option<bool> {
        tick(fuel)?;
        if self.already_empty {
            return Some(true);
        }
        // Reset on entry so even an early conflict or exhausted budget cannot
        // carry an assignment into another check. Only the storage is reused.
        let val = &mut self.values;
        let trail = &mut self.trail;
        val.fill(0);
        trail.clear();
        for l in self.units.iter().copied().chain(lemma.iter().map(|l| -*l)) {
            tick(fuel)?;
            if !implied(l, val, trail) {
                return Some(true);
            }
        }
        let eval = |lit: i32, values: &[i8]| values[var(lit)] * if lit > 0 { 1 } else { -1 };
        let mut head = 0;
        while head < trail.len() {
            let false_lit = -trail[head];
            head += 1;
            tick(fuel)?;
            let watch = idx(false_lit);
            let mut k = 0;
            while k < self.watches[watch].len() {
                tick(fuel)?;
                let clause_id = self.watches[watch][k];
                let c = &mut self.clauses[clause_id];
                if c[0] == false_lit {
                    c.swap(0, 1);
                }
                debug_assert_eq!(c[1], false_lit);
                let other = c[0];
                if eval(other, val) == 1 {
                    k += 1;
                    continue;
                }

                let mut new = None;
                for (i, &l) in c.iter().enumerate().skip(2) {
                    tick(fuel)?;
                    if eval(l, val) >= 0 {
                        new = Some(i);
                        break;
                    }
                }
                if let Some(i) = new {
                    let replacement = idx(c[i]);
                    c.swap(1, i);
                    self.watches[watch].swap_remove(k);
                    self.watches[replacement].push(clause_id);
                } else {
                    if !implied(other, val, trail) {
                        return Some(true);
                    }
                    k += 1;
                }
            }
        }
        Some(false)
    }
}

/// Host-bound read-only adapter for this capability. Not registered automatically.
/// The real CDCL producer must be supplied by a trusted caller.
pub struct CnfTrialTool<P> {
    cnf: Cnf,
    conflicts: u32,
    producer: P,
}

impl<P: Producer> CnfTrialTool<P> {
    pub fn from_host(cnf: Cnf, conflicts: u32, producer: P) -> Self {
        Self {
            cnf,
            conflicts,
            producer,
        }
    }
}

#[async_trait(?Send)]
impl<P: Producer> Toolbox for CnfTrialTool<P> {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "check_inert_cnf".into(),
            description: "Check the host-selected virtual CNF with independent witness validation"
                .into(),
            parameters: json!({"type":"object","additionalProperties":false}),
            parallel_safe: false,
        }]
    }

    fn declarations(&self) -> Vec<Declaration> {
        vec![Declaration::reads("check_inert_cnf")]
    }

    async fn call(&self, call: &ToolCall) -> Outcome {
        if call.name != "check_inert_cnf" || call.arguments != json!({}) {
            return Outcome::refused("Outside the host's CNF binding", "invalid_cnf_call");
        }
        match checked_trial(&self.producer, &self.cnf, self.conflicts) {
            (Checked::Satisfiable, _) => Outcome::ok("SAT: assignment independently checked"),
            (Checked::Unsatisfiable, kind) => {
                Outcome::ok(format!("UNSAT: {kind} independently checked"))
            }
            (Checked::Unknown, _) => {
                Outcome::refused("Unknown: no proof within limits", "cnf_abstention")
            }
            (Checked::InvalidRequest, _) => {
                Outcome::refused("Invalid or oversized CNF request", "invalid_cnf_request")
            }
            (Checked::InvalidWitness, _) => {
                Outcome::refused("Witness failed verification", "invalid_cnf_witness")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct Mock(Witness, Cell<u32>);
    impl Producer for Mock {
        fn propose(&self, _: &Cnf, conflicts: u32) -> Witness {
            self.1.set(conflicts);
            self.0.clone()
        }
    }

    fn witness(x: Witness) -> Mock {
        Mock(x, Cell::new(0))
    }

    fn impossible() -> Cnf {
        Cnf {
            vars: 2,
            clauses: vec![vec![1, 2], vec![1, -2], vec![-1, 2], vec![-1, -2]],
        }
    }

    #[test]
    fn rup_must_replay_against_exact_premises() {
        let c = impossible();
        let p = witness(Witness::RupAdditionsV1(vec![vec![1], vec![]]));
        assert_eq!(check_trial(&p, &c, 100), Checked::Unsatisfiable);
        let mut changed = c.clone();
        changed.clauses.pop();
        assert_eq!(check_trial(&p, &changed, 100), Checked::InvalidWitness);
    }

    #[test]
    fn bogus_empty_clause_and_missing_conclusion_refused() {
        let c = impossible();
        for proof in [vec![vec![]], vec![vec![1]], vec![]] {
            assert_eq!(
                check_trial(&witness(Witness::RupAdditionsV1(proof)), &c, 100),
                Checked::InvalidWitness
            );
        }
    }

    #[test]
    fn sat_assignment_checked_and_bound() {
        let mut c = impossible();
        let m = witness(Witness::Model(vec![true, true]));
        assert_eq!(check_trial(&m, &c, 100), Checked::InvalidWitness);
        c.clauses.pop();
        assert_eq!(check_trial(&m, &c, 100), Checked::Satisfiable);
        assert_eq!(
            check_trial(&witness(Witness::Model(vec![true])), &c, 100),
            Checked::InvalidWitness
        );
    }

    #[test]
    fn zero_or_invalid_budget_does_not_invoke_producer() {
        let c = impossible();
        let p = witness(Witness::Unknown);
        assert_eq!(check_trial(&p, &c, 0), Checked::Unknown);
        assert_eq!(
            check_trial(&p, &c, MAX_CONFLICTS + 1),
            Checked::InvalidRequest
        );
        assert_eq!(p.1.get(), 0);
        assert_eq!(check_trial(&p, &c, 11), Checked::Unknown);
        assert_eq!(p.1.get(), 11);
    }

    #[test]
    fn malformed_literals_rejected_before_backend() {
        let p = witness(Witness::Unknown);
        for l in [0, 3, i32::MIN] {
            assert_eq!(
                check_trial(
                    &p,
                    &Cnf {
                        vars: 2,
                        clauses: vec![vec![l]]
                    },
                    10
                ),
                Checked::InvalidRequest
            );
        }
        assert_eq!(p.1.get(), 0);
    }

    #[test]
    fn replay_resets_assignments_and_pending_literals_on_every_exit() {
        let mut state = VerifyState::new(2);
        state.add(vec![1, 2]);
        // A conflict leaves both assignments live and one literal pending.
        // An exhausted check can leave a partly processed trail as well.
        for (row, budget, expected) in [
            (&[1, 2][..], 5, Some(true)),
            (&[-1], 3, Some(false)),
            (&[2], 2, None),
            (&[-2], 3, Some(false)),
            (&[], 1, Some(false)),
            (&[2, 1], 5, Some(true)),
        ] {
            let mut left = budget;
            assert_eq!(state.conflict(row, &mut left), expected, "{row:?}");
            assert_eq!(left, 0, "{row:?}");
        }
    }

    #[test]
    fn verifier_fuel_is_bounded_and_expires_as_unknown() {
        assert_eq!(VerifyState::new(1).conflict(&[], &mut 0), None);
        let c = Cnf {
            vars: 2,
            clauses: vec![vec![1, 2]; 8_192],
        };
        // Redundant duplicate additions are valid, but the verifier has finite fuel.
        let mut c = c;
        c.clauses[8_191] = vec![1];
        let mut p = vec![vec![1]; 8_000];
        p.push(vec![]);
        assert_eq!(rup_with_fuel(&c, p, 5_000_000), Checked::Unknown);
    }
}

#[cfg(test)]
mod certificate_tests {
    use super::*;

    /// Three objects, two places: object `o` in place `p` is variable `2 * o + p + 1`.
    fn crowded() -> Cnf {
        let mut clauses = vec![vec![1, 2], vec![3, 4], vec![5, 6]];
        for place in [[1, 3, 5], [2, 4, 6]] {
            for a in 0..3 {
                for b in a + 1..3 {
                    clauses.push(vec![-place[a], -place[b]]);
                }
            }
        }
        Cnf { vars: 6, clauses }
    }
    fn hall(items: &[u32], places: &[&[i32]]) -> Witness {
        Witness::HallV1 {
            items: items.to_vec(),
            places: places.iter().map(|p| p.to_vec()).collect(),
        }
    }
    fn models(cnf: &Cnf) -> usize {
        (0..1u32 << cnf.vars)
            .filter(|bits| {
                cnf.clauses.iter().all(|c| {
                    c.iter()
                        .any(|&l| (bits >> (var(l) - 1) & 1 == 1) == (l > 0))
                })
            })
            .count()
    }
    struct Rng(u64);
    impl Rng {
        fn below(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % n
        }
    }

    #[test]
    fn hall_normalizes_each_row_in_isolation() {
        let mut cnf = crowded();
        let witness = hall(&[0, 1, 2], &[&[1, 3, 5], &[2, 4, 6]]);
        let mut exclusion = cnf.clauses.remove(3);
        cnf.clauses.push(vec![1, -1, 2, 2, 3, -3]);
        cnf.clauses.push(vec![-1]);
        assert_eq!(
            verify_witness(&cnf, witness.clone()),
            Checked::InvalidWitness
        );
        exclusion.reverse();
        exclusion.push(exclusion[0]);
        cnf.clauses.push(exclusion);
        let before = cnf.clauses.clone();
        assert_eq!(verify_witness(&cnf, witness), Checked::Unsatisfiable);
        assert_eq!(cnf.clauses, before);
    }

    #[test]
    fn parity_accepts_exactly_256_indices_but_not_one_more() {
        let vars: Vec<_> = (1..=8).collect();
        let mut clauses = exclusive_or(&vars, true);
        // Repeat the odd rows at distinct indices. The extra row changes
        // only the length of the group, not the constraint it expresses.
        clauses.extend_from_within(..);
        clauses.push(clauses[0].clone());
        clauses.extend(exclusive_or(&vars, false));
        let cnf = Cnf { vars: 8, clauses };
        let check = |end| {
            let groups = vec![(0..end).collect(), (257..385).collect()];
            verify_witness(&cnf, Witness::ParityV1(groups))
        };
        assert_eq!(check(256), Checked::Unsatisfiable);
        assert_eq!(check(257), Checked::InvalidWitness);
    }

    #[test]
    fn parity_rejects_an_oversized_group_before_spending_fuel() {
        let cnf = Cnf {
            vars: 1,
            clauses: vec![vec![1]; MAX_INPUT_CLAUSES],
        };
        let group: Vec<_> = (0..MAX_INPUT_CLAUSES as u32).collect();
        let mut fuel = 3;
        assert_eq!(stated_parity(&cnf, &group, &mut fuel), Some(None));
        assert_eq!(fuel, 3);
        assert_eq!(
            verify_witness(&cnf, Witness::ParityV1(vec![group])),
            Checked::InvalidWitness
        );
    }

    #[test]
    fn a_hall_violation_is_checked_against_the_input() {
        let c = crowded();
        assert_eq!(models(&c), 0);
        let fits: &[&[i32]] = &[&[1, 3, 5], &[2, 4, 6]];
        assert_eq!(
            verify_witness(&c, hall(&[0, 1, 2], fits)),
            Checked::Unsatisfiable
        );
        // Two objects fit: nothing to certify, whatever the witness claims.
        assert_eq!(
            verify_witness(&c, hall(&[0, 1], fits)),
            Checked::InvalidWitness
        );
        for (items, places) in [
            (vec![0, 1, 2], vec![vec![1, 3, 5], vec![2, 4], vec![6]]),
            (vec![0, 1, 2], vec![vec![1, 3, 5, 2, 4, 6]]),
            (vec![0, 1, 2], vec![vec![1, 3, 5], vec![2, 4]]),
            (vec![0, 1, 2], vec![vec![1, 3, 5], vec![2, 4, 6, 6]]),
            (vec![0, 1, 2], vec![vec![1, 3, 5], vec![2, 4, 6, -1]]),
            (vec![0, 1, 2], vec![vec![1, 3, 5], vec![2, 4, 6, 7]]),
            (vec![0, 1, 2], vec![vec![1, 3, 5], vec![2, 4, 6, 0]]),
            (vec![0, 1, 2], vec![vec![1, 3, 5], vec![2, 4, 6, i32::MIN]]),
            (vec![0, 1, 1], vec![vec![1, 3], vec![2, 4]]),
            (vec![0, 1, 99], vec![vec![1, 3], vec![2, 4]]),
            (vec![0, 1, 3], vec![vec![1, 3], vec![2, 4]]),
            (vec![0, 1, 2], vec![]),
        ] {
            let places: Vec<&[i32]> = places.iter().map(Vec::as_slice).collect();
            assert_eq!(
                verify_witness(&c, hall(&items, &places)),
                Checked::InvalidWitness,
                "{items:?} {places:?}"
            );
        }
        // One exclusion less and the objects fit: the same witness no longer passes.
        for dropped in 3..c.clauses.len() {
            let mut open = c.clone();
            open.clauses.remove(dropped);
            assert!(models(&open) > 0);
            assert_eq!(
                verify_witness(&open, hall(&[0, 1, 2], fits)),
                Checked::InvalidWitness
            );
        }
    }

    /// The clauses of `v1 ^ .. ^ vk = odd`: one per assignment of the other parity.
    fn exclusive_or(vars: &[i32], odd: bool) -> Vec<Vec<i32>> {
        (0..1u32 << vars.len())
            .filter(|bits| (bits.count_ones() % 2 == 1) != odd)
            .map(|bits| {
                vars.iter()
                    .enumerate()
                    .map(|(i, &v)| if bits >> i & 1 == 1 { -v } else { v })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn a_parity_argument_is_checked_against_the_input() {
        // x1 ^ x2 = 1, x2 ^ x3 = 1, x1 ^ x3 = 1: the sum is 0 = 1.
        let mut clauses = vec![];
        for (pair, odd) in [([1, 2], true), ([2, 3], true), ([1, 3], true)] {
            clauses.extend(exclusive_or(&pair, odd));
        }
        let c = Cnf { vars: 3, clauses };
        assert_eq!(models(&c), 0);
        let whole = vec![vec![0, 1], vec![2, 3], vec![4, 5]];
        assert_eq!(
            verify_witness(&c, Witness::ParityV1(whole.clone())),
            Checked::Unsatisfiable
        );
        for groups in [
            vec![],
            vec![vec![0, 1], vec![2, 3]],
            vec![vec![0, 1], vec![2, 3], vec![4]],
            vec![vec![0, 1], vec![2, 3], vec![4, 4]],
            vec![vec![0, 1], vec![2, 3], vec![4, 5, 0]],
            vec![vec![0, 1], vec![2, 3], vec![4, 6]],
            vec![vec![0, 1], vec![2, 3], vec![4, 5], vec![4, 5]],
            vec![vec![0, 1], vec![2, 3], vec![]],
            vec![vec![0, 2], vec![1, 3], vec![4, 5]],
        ] {
            assert_eq!(
                verify_witness(&c, Witness::ParityV1(groups.clone())),
                Checked::InvalidWitness,
                "{groups:?}"
            );
        }
        // An even sum is no contradiction: x1 ^ x3 = 0 instead.
        let mut even = c.clone();
        even.clauses.truncate(4);
        even.clauses.extend(exclusive_or(&[1, 3], false));
        assert!(models(&even) > 0);
        assert_eq!(
            verify_witness(&even, Witness::ParityV1(whole)),
            Checked::InvalidWitness
        );
        // Facts are constraints over one variable; wider constraints are refused, not guessed.
        let facts = Cnf {
            vars: 9,
            clauses: vec![vec![4], vec![-4]],
        };
        assert_eq!(
            verify_witness(&facts, Witness::ParityV1(vec![vec![0], vec![1]])),
            Checked::Unsatisfiable
        );
        let nine: Vec<i32> = (1..=9).collect();
        let mut wide = exclusive_or(&nine, true);
        let half = wide.len() as u32;
        wide.extend(exclusive_or(&nine, false));
        let wide = Cnf {
            vars: 9,
            clauses: wide,
        };
        let groups = vec![(0..half).collect(), (half..2 * half).collect()];
        assert_eq!(
            verify_witness(&wide, Witness::ParityV1(groups)),
            Checked::InvalidWitness
        );
        // Fuel is finite here too.
        assert_eq!(
            parity(&c, &[vec![0, 1], vec![2, 3], vec![4, 5]], 3),
            Checked::Unknown
        );
    }

    /// Whatever passes the checker is truly without a model: witnesses built at random around
    /// damaged matching and parity encodings, each verdict compared with every assignment.
    #[test]
    fn no_accepted_certificate_has_a_model() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let (mut accepted, mut refused) = ([0usize; 2], [0usize; 2]);
        for _ in 0..6_000 {
            // A placement: `items` objects, each allowed in some of `spots` places.
            let (items, spots) = (2 + rng.below(3) as usize, 1 + rng.below(3) as usize);
            let (mut clauses, mut places) = (vec![], vec![vec![]; spots]);
            let mut vars = 0i32;
            for _ in 0..items {
                let mut clause = vec![];
                for place in places.iter_mut() {
                    if rng.below(4) > 0 {
                        vars += 1;
                        let l = if rng.below(2) == 0 { vars } else { -vars };
                        clause.push(l);
                        place.push(l);
                    }
                }
                if clause.is_empty() {
                    vars += 1;
                    clause.push(vars);
                    places[0].push(vars);
                }
                clauses.push(clause);
            }
            for place in &places {
                for a in 0..place.len() {
                    for b in a + 1..place.len() {
                        // Now and then an exclusion is missing or reversed.
                        match rng.below(12) {
                            0 => {}
                            1 => clauses.push(vec![place[a], -place[b]]),
                            _ => clauses.push(vec![-place[a], -place[b]]),
                        }
                    }
                }
            }
            let cnf = Cnf {
                vars: vars as usize,
                clauses,
            };
            // The witness too is damaged now and then.
            let mut named: Vec<u32> = (0..items as u32).collect();
            let mut split: Vec<Vec<i32>> = places.into_iter().filter(|p| !p.is_empty()).collect();
            match rng.below(8) {
                0 => named.push(rng.below(cnf.clauses.len() as u64) as u32),
                1 => {
                    named.pop();
                }
                2 if split.len() > 1 => {
                    let moved = split.pop().unwrap_or_default();
                    split[0].extend(moved);
                }
                3 => {
                    if let Some(l) = split.last_mut().and_then(Vec::pop) {
                        split[0].push(-l);
                    }
                }
                _ => {}
            }
            let witness = Witness::HallV1 {
                items: named,
                places: split,
            };
            match verify_witness(&cnf, witness) {
                Checked::Unsatisfiable => {
                    assert_eq!(models(&cnf), 0, "{cnf:?}");
                    accepted[0] += 1;
                }
                Checked::InvalidWitness => refused[0] += 1,
                other => panic!("{other:?}"),
            }

            // A parity system over a few variables, some of its clauses damaged.
            let vars = 3 + rng.below(4) as usize;
            let (mut clauses, mut groups) = (vec![], vec![]);
            for _ in 0..2 + rng.below(5) {
                let width = 1 + rng.below(3) as usize;
                let mut chosen: Vec<i32> = vec![];
                while chosen.len() < width {
                    let v = 1 + rng.below(vars as u64) as i32;
                    if !chosen.contains(&v) {
                        chosen.push(v);
                    }
                }
                let mut rows = exclusive_or(&chosen, rng.below(2) == 0);
                match rng.below(10) {
                    0 => {
                        rows.pop();
                    }
                    1 => rows[0][0] = -rows[0][0],
                    _ => {}
                }
                let first = clauses.len() as u32;
                groups.push((first..first + rows.len() as u32).collect::<Vec<u32>>());
                clauses.extend(rows);
            }
            let cnf = Cnf { vars, clauses };
            // Every way of picking groups is a claim that they sum to 0 = 1.
            for picked in 1u32..1 << groups.len() {
                let claim: Vec<Vec<u32>> = groups
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| picked >> i & 1 == 1)
                    .map(|(_, g)| g.clone())
                    .collect();
                match verify_witness(&cnf, Witness::ParityV1(claim)) {
                    Checked::Unsatisfiable => {
                        assert_eq!(models(&cnf), 0, "{cnf:?}");
                        accepted[1] += 1;
                    }
                    Checked::InvalidWitness => refused[1] += 1,
                    other => panic!("{other:?}"),
                }
            }
        }
        println!("accepted {accepted:?}, refused {refused:?}");
        assert!(accepted.iter().all(|&n| n > 200) && refused.iter().all(|&n| n > 200));
    }

    #[test]
    fn the_tool_names_what_was_checked() {
        struct Fixed(Witness);
        impl Producer for Fixed {
            fn propose(&self, _: &Cnf, _: u32) -> Witness {
                self.0.clone()
            }
        }
        let c = crowded();
        let fits: &[&[i32]] = &[&[1, 3, 5], &[2, 4, 6]];
        assert_eq!(
            checked_trial(&Fixed(hall(&[0, 1, 2], fits)), &c, 1),
            (Checked::Unsatisfiable, "Hall violation")
        );
        assert_eq!(
            checked_trial(&Fixed(Witness::ParityV1(vec![vec![0]])), &c, 1),
            (Checked::InvalidWitness, "parity argument")
        );
        // The producer is not asked when the request itself is refused.
        assert_eq!(
            checked_trial(&Fixed(hall(&[0, 1, 2], fits)), &c, 0),
            (Checked::Unknown, "nothing")
        );
    }
}

#[cfg(test)]
mod direct_tests {
    use super::*;
    #[test]
    fn checks_without_an_adapter_or_producer() {
        let c = Cnf {
            vars: 2,
            clauses: vec![vec![1, 2], vec![-1]],
        };
        assert_eq!(
            verify_witness(&c, Witness::Model(vec![false, true])),
            Checked::Satisfiable
        );
        assert_eq!(
            verify_witness(&c, Witness::Model(vec![true, false])),
            Checked::InvalidWitness
        );
        assert_eq!(
            verify_witness(&c, Witness::RupAdditionsV1(vec![vec![]])),
            Checked::InvalidWitness
        );
        let mut d = c;
        d.clauses.push(vec![-2]);
        assert_eq!(
            verify_witness(&d, Witness::RupAdditionsV1(vec![vec![]])),
            Checked::Unsatisfiable
        );
        assert_eq!(verify_witness(&d, Witness::Unknown), Checked::Unknown);
        d.clauses.push(vec![i32::MIN]);
        assert_eq!(
            verify_witness(&d, Witness::Unknown),
            Checked::InvalidRequest
        );
    }
}
