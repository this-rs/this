//! Searching: a solution, the best one, others, and proofs of what cannot be.
use super::*;

pub(super) fn by_size(vars: usize, clauses: usize) -> Branching {
    if vars <= LOOKAHEAD_VARS && clauses <= LOOKAHEAD_CLAUSES {
        Branching::Lookahead { width: 16 }
    } else {
        Branching::Activity
    }
}

pub(super) enum Found {
    Model(Assignment),
    Refuted(Vec<usize>),
    Unknown,
}

pub(super) struct Engine<'p> {
    pub(super) problem: &'p Problem,
    pub(super) c: Compiled,
    /// The objective's sorted literals: output `j` is forced true once the cost passes `j`.
    /// One counter serves every bound of a call. Its clauses only define its own variables,
    /// so they need no selector; a proof writes the bound out anew ([`Engine::clauses_of`]).
    pub(super) counter: Vec<Vec<i32>>,
    pub(super) outputs: Vec<i32>,
    pub(super) selectors: Vec<i32>,
    pub(super) group_of: BTreeMap<i32, usize>,
    /// The maps to keep in one piece, each behind the selector of its group.
    pub(super) rules: Vec<Reach>,
    pub(super) solver: Solver,
    pub(super) branching: Branching,
    /// The bound of an objective that is a sum, brought down in place: its group, and the sum
    /// in the solver.
    pub(super) bounding: Option<(usize, usize)>,
    /// The last bound asked for, and its group.
    pub(super) bounded: Option<(i64, usize)>,
    /// What the constraints added up show no solution goes below.
    pub(super) floor: Option<Shown>,
    /// Small enough for lookahead: activity gets a first slice, lookahead the rest.
    pub(super) small: bool,
    pub(super) switched: bool,
    pub(super) left: Budget,
    pub(super) spent: u64,
}

impl<'p> Engine<'p> {
    pub(super) fn new(problem: &'p Problem) -> Self {
        let mut c = Compiled::new(problem);
        let mut selectors = vec![];
        let mut group_of = BTreeMap::new();
        for g in 0..c.groups.len() {
            let s = fresh(&mut c.vars);
            selectors.push(s);
            group_of.insert(s, g);
        }
        for sum in c.groups.iter_mut().flat_map(|g| &mut g.written.sums) {
            if sum.guard.is_some() {
                sum.both = fresh(&mut c.vars);
            }
        }
        let clauses = c.groups.iter().map(|g| g.written.clauses.len()).sum();
        let rules = c
            .groups
            .iter()
            .zip(&selectors)
            .filter_map(|(g, &s)| {
                let rule = g.written.reach.clone()?.when(s).wander(problem.seed);
                let aim = c.wanted(problem, &rule);
                Some(rule.aim(aim))
            })
            .collect();
        let small = by_size(c.vars, clauses) != Branching::Activity;
        let mut engine = Engine {
            problem,
            c,
            counter: vec![],
            outputs: vec![],
            selectors,
            group_of,
            rules,
            solver: Solver::new(Options::default()),
            branching: Branching::Activity,
            bounding: None,
            bounded: None,
            floor: None,
            small,
            switched: false,
            left: BUDGET,
            spent: 0,
        };
        // A solver that refuses its clauses answers nothing: every search below is Unknown.
        if engine.load().is_err() {
            engine.left.conflicts = 0;
        }
        engine
    }

    /// A fresh solver holding every group, each behind its selector.
    pub(super) fn load(&mut self) -> Result<(), cdcl_open::Error> {
        let mut s = Solver::new(Options {
            seed: self.problem.seed,
            proof_literals: 0,
            branching: self.branching,
            vivify: cdcl_open::Vivify::Adaptive,
            probe: false,
            detect_xors: false,
        });
        s.reserve(self.c.vars)?;
        for clause in self.c.meanings.iter().flat_map(|m| &m.clauses) {
            s.add_clause(clause)?;
        }
        for (g, group) in self.c.groups.iter().enumerate() {
            let last = Self::put(&mut s, &group.written, self.selectors[g])?;
            if let Some((bounding, sum)) = &mut self.bounding {
                if *bounding == g {
                    *sum = last.unwrap_or(usize::MAX);
                }
            }
        }
        for clause in &self.counter {
            s.add_clause(clause)?;
        }
        // The seed picks the value each fact and each choice tries first: another seed,
        // another solution wherever the constraints leave room.
        let mut state = self.problem.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for &v in &self.c.facts {
            s.prefer(if next() & 1 == 1 { v } else { -v })?;
        }
        for rule in &self.rules {
            // Reaching starts from somewhere: from the first place that may be in use.
            for root in rule.roots() {
                s.prefer(root)?;
            }
            if rule.grows() {
                for &place in rule.places() {
                    s.prefer(-place)?;
                }
            }
        }
        for n in &self.c.numbers {
            let from = n.min + (next() % (n.max - n.min + 1) as u64) as i64;
            for v in n.min + 1..=n.max {
                if let Some(l) = n.at_least(v) {
                    s.prefer(if v <= from { l } else { -l })?;
                }
            }
        }
        for picks in &self.c.picks {
            let chosen = (next() % picks.len() as u64) as usize;
            for (j, &v) in picks.iter().enumerate() {
                s.prefer(if j == chosen { v } else { -v })?;
            }
        }
        self.solver = s;
        Ok(())
    }

    /// The clauses and sums of a group, only when its selector holds. The place of the last
    /// sum in the solver.
    pub(super) fn put(
        s: &mut Solver,
        written: &Written,
        selector: i32,
    ) -> Result<Option<usize>, cdcl_open::Error> {
        let mut last = None;
        for clause in &written.clauses {
            let mut guarded = clause.clone();
            guarded.push(-selector);
            s.add_clause(&guarded)?;
        }
        for sum in &written.sums {
            let guard = match sum.guard {
                None => selector,
                Some(g) => {
                    s.add_clause(&[-g, -selector, sum.both])?;
                    sum.both
                }
            };
            last = Some(s.add_linear(&sum.terms, sum.bound, Some(guard))?);
        }
        Ok(last)
    }

    pub(super) fn add(&mut self, role: Role, written: Written) -> Result<usize, cdcl_open::Error> {
        Ok(self.add_last(role, written)?.0)
    }

    pub(super) fn add_last(
        &mut self,
        role: Role,
        written: Written,
    ) -> Result<(usize, Option<usize>), cdcl_open::Error> {
        let g = self.c.groups.len();
        let s = fresh(&mut self.c.vars);
        self.solver.reserve(self.c.vars)?;
        let last = Self::put(&mut self.solver, &written, s)?;
        self.c.groups.push(Group { role, written });
        self.selectors.push(s);
        self.group_of.insert(s, g);
        Ok((g, last))
    }

    pub(super) fn charge(&mut self, m: &Metrics) {
        let l = &mut self.left;
        l.conflicts = l.conflicts.saturating_sub(m.conflicts);
        l.decisions = l.decisions.saturating_sub(m.decisions);
        l.propagations = l.propagations.saturating_sub(m.propagations);
        l.steps = l.steps.saturating_sub(m.steps);
        self.spent += m.conflicts;
    }

    pub(super) fn exhausted(&self) -> bool {
        let l = &self.left;
        l.conflicts == 0 || l.decisions == 0 || l.propagations == 0 || l.steps == 0
    }

    /// Room left for at least a quarter of the work of a call: what proofs are kept for.
    pub(super) fn roomy(&self) -> bool {
        let (l, b) = (&self.left, &BUDGET);
        l.conflicts > b.conflicts / 4
            && l.decisions > b.decisions / 4
            && l.propagations > b.propagations / 4
            && l.steps > b.steps / 4
    }

    pub(super) fn search(&mut self, active: &[usize]) -> Result<Found, cdcl_open::Error> {
        loop {
            if self.exhausted() {
                return Ok(Found::Unknown);
            }
            let first = self.small && !self.switched;
            let slice = if first { FIRST_SLICE } else { u64::MAX };
            match self.attempt(active, &[], slice)? {
                // The other rule once, with what is left: lookahead and activity each solve
                // quickly what the other may not.
                Found::Unknown
                    if !self.switched && (self.small || self.c.vars <= 4 * LOOKAHEAD_VARS) =>
                {
                    self.switched = true;
                    self.branching = match self.branching {
                        Branching::Activity => Branching::Lookahead { width: 16 },
                        _ => Branching::Activity,
                    };
                    self.load()?;
                }
                found => return Ok(found),
            }
        }
    }

    pub(super) fn read(&self, bits: &[bool]) -> Assignment {
        let on = |v: i32| bits.get(v as usize - 1).copied().unwrap_or(false);
        Assignment {
            facts: self.c.facts.iter().map(|&v| on(v)).collect(),
            picks: self
                .c
                .picks
                .iter()
                .map(|vs| vs.iter().position(|&v| on(v)).unwrap_or(usize::MAX))
                .collect(),
            numbers: self.c.numbers.iter().map(|n| n.read(bits)).collect(),
        }
    }

    /// Drop from a refuted set every group it does not need, while room is left for the
    /// proof. A choice takes one of its values whatever is dropped, so the constraints go
    /// first, each tried against the others and all the choices; then the choices that what
    /// is left does without, "one value only" before "a value": a matching argument needs
    /// only the latter.
    pub(super) fn shrink(
        &mut self,
        mut set: Vec<usize>,
    ) -> Result<(Vec<usize>, bool), cdcl_open::Error> {
        let choices = 2 * self.problem.choices.len();
        let mut order = set.clone();
        order.sort_by_key(|&g| {
            let one = matches!(self.c.groups[g].role, Role::OneValue(_));
            (g < choices, !one, std::cmp::Reverse(g))
        });
        let mut smallest = true;
        for g in order {
            if !set.contains(&g) {
                continue;
            }
            if !self.roomy() {
                smallest = false;
                break;
            }
            let mut trial: Vec<usize> = set.iter().copied().filter(|&h| h != g).collect();
            if g >= choices {
                trial.retain(|&h| h >= choices);
                trial.extend(0..choices);
                trial.sort_unstable();
            }
            match self.search(&trial)? {
                Found::Refuted(core) => set = core,
                Found::Model(_) => {}
                Found::Unknown => smallest = false,
            }
        }
        Ok((set, smallest))
    }

    /// Whether clauses alone say what some groups do.
    pub(super) fn plain(&self, set: &[usize]) -> bool {
        set.iter().all(|&g| {
            let w = &self.c.groups[g].written;
            w.sums.is_empty() && w.reach.is_none()
        })
    }

    /// The clauses of some groups and of what their variables mean, and how many variables
    /// there are in all. A bound on a count of literals is written out for itself.
    pub(super) fn written(&self, set: &[usize]) -> (usize, Vec<Vec<i32>>) {
        let mut clauses = vec![];
        let mut vars = self.c.vars;
        for &g in set {
            let group = &self.c.groups[g];
            match (group.role, self.literal_costs()) {
                (Role::Bound(cost), Some(lits)) => {
                    at_most(&mut vars, &lits, cost as usize, &mut clauses);
                }
                _ => clauses.extend(group.written.clauses.iter().cloned()),
            }
        }
        let mut used: BTreeSet<i32> = clauses.iter().flatten().map(|l| l.abs()).collect();
        for &g in set {
            let written = &self.c.groups[g].written;
            for sum in &written.sums {
                used.extend(sum.guard.map(i32::abs));
                for (_, term) in &sum.terms {
                    match term {
                        Term::Literal(l) => {
                            used.insert(l.abs());
                        }
                        Term::Number(n) => used.extend(n.at_least(n.min + 1)),
                    }
                }
            }
            if let Some(reach) = &written.reach {
                used.extend(reach.literals().map(i32::abs));
            }
        }
        let meanings = self.c.meant(&mut used).into_iter().cloned();
        clauses.extend(meanings);
        (vars, clauses)
    }

    /// The clauses of some groups, their variables numbered from 1 in order of appearance.
    pub(super) fn clauses_of(&self, set: &[usize]) -> Cnf {
        let mut number: BTreeMap<u32, i32> = BTreeMap::new();
        let mut clauses = vec![];
        {
            for clause in &self.written(set).1 {
                let mut renamed = Vec::with_capacity(clause.len());
                for &l in clause {
                    let next = number.len() as i32 + 1;
                    let v = *number.entry(l.unsigned_abs()).or_insert(next);
                    renamed.push(if l > 0 { v } else { -v });
                }
                clauses.push(renamed);
            }
        }
        Cnf {
            vars: number.len(),
            clauses,
        }
    }

    /// The Harnais's verdict on some groups, from the route with a conflict budget; nothing
    /// outside its bounds.
    pub(super) fn route(
        &mut self,
        set: &[usize],
        conflicts: u64,
    ) -> Option<(Checked, Option<Rule>)> {
        if !self.plain(set) {
            return None;
        }
        let cnf = self.clauses_of(set);
        if cnf.vars > HARNAIS_VARS
            || cnf.clauses.len() > HARNAIS_CLAUSES
            || cnf.clauses.iter().any(Vec::is_empty)
            || self.exhausted()
        {
            return None;
        }
        let solved = route::solve_verified(&cnf, conflicts.min(self.left.conflicts) as u32);
        self.charge(&solved.metrics);
        Some((solved.verdict, solved.rule))
    }

    /// The lab's specialists before any search. Choices that must all differ and have too
    /// few values between them (a Hall violation), or parity constraints that sum to
    /// `0 = 1`, are proved contradictory at once, where a search may need exponentially many
    /// conflicts. Each candidate is then shrunk with the same route as its judge.
    pub(super) fn probe(&mut self) -> Option<Settled> {
        self.probe_clauses().or_else(|| self.probe_request())
    }

    /// The same two arguments on the request, for what the Harnais's bounds leave out.
    pub(super) fn probe_request(&mut self) -> Option<Settled> {
        // The search keeps most of the work, whatever these cost.
        let share = self.left.steps / 8;
        let mut fuel = share;
        let mut found = None;
        for (i, c) in self.problem.constraints.iter().enumerate() {
            let Kind::AllDifferent(choices) = &c.kind else {
                continue;
            };
            if let Some(set) = self.problem.crowded(choices, &mut fuel) {
                let mut groups: Vec<Role> = set.into_iter().map(Role::HasValue).collect();
                groups.push(Role::Constraint(i));
                found = Some((Checker::Counted, groups, true));
                break;
            }
        }
        if found.is_none() {
            found = self.problem.odd_ones(&mut fuel).map(|(set, smallest)| {
                let groups = set.into_iter().map(Role::Constraint).collect();
                (Checker::Summed, groups, smallest)
            });
        }
        self.left.steps -= share - fuel;
        let (mut checker, groups, smallest) = found?;
        let set: Vec<usize> = (0..self.c.groups.len())
            .filter(|&g| groups.contains(&self.c.groups[g].role))
            .collect();
        if let Some((Checked::Unsatisfiable, Some(rule))) = self.route(&set, 1) {
            checker = Checker::Harnais(rule);
        }
        Some(Settled::Proved {
            checker,
            groups,
            smallest,
        })
    }

    /// Whether a parity or an outright constraint is about the value of a choice.
    pub(super) fn speaks_of_a_choice(&self, g: usize) -> bool {
        let Role::Constraint(i) = self.c.groups[g].role else {
            return false;
        };
        match &self.problem.constraints[i].kind {
            Kind::Any(of) | Kind::All(of) | Kind::Parity { of, .. } => {
                of.iter().any(|l| matches!(l.atom, Atom::Pick(..)))
            }
            _ => false,
        }
    }

    pub(super) fn probe_clauses(&mut self) -> Option<Settled> {
        // Two groups per choice come first, then one per constraint.
        let first = 2 * self.problem.choices.len();
        let at = |role: Role| match role {
            Role::HasValue(c) => Some(2 * c),
            Role::Constraint(i) => Some(first + i),
            _ => None,
        };
        let mut candidates: Vec<Vec<usize>> = vec![];
        for (i, c) in self.problem.constraints.iter().enumerate() {
            if let Kind::AllDifferent(choices) = &c.kind {
                let mut set: Vec<usize> = choices
                    .iter()
                    .filter_map(|&ch| at(Role::HasValue(ch)))
                    .collect();
                set.sort_unstable();
                set.dedup();
                set.extend(at(Role::Constraint(i)));
                candidates.push(set);
            }
        }
        // Parity constraints, with the facts set outright: facts are parities over one.
        let parity: Vec<usize> = (0..self.c.groups.len())
            .filter(|&g| match self.c.groups[g].role {
                Role::Constraint(i) => match &self.problem.constraints[i].kind {
                    Kind::Parity { .. } | Kind::All(_) => true,
                    Kind::Any(of) => of.len() == 1,
                    _ => false,
                },
                _ => false,
            })
            .collect();
        let parities = parity.iter().any(|&g| match self.c.groups[g].role {
            Role::Constraint(i) => matches!(self.problem.constraints[i].kind, Kind::Parity { .. }),
            _ => false,
        });
        if parities {
            candidates.push(parity);
        }
        for mut set in candidates {
            let Some((Checked::Unsatisfiable, Some(mut rule))) = self.route(&set, 1) else {
                continue;
            };
            // These leave aside that a choice takes exactly one value.
            let mut smallest = !set.iter().any(|&g| self.speaks_of_a_choice(g));
            for g in set.clone() {
                let trial: Vec<usize> = set.iter().copied().filter(|&h| h != g).collect();
                match self.route(&trial, 1_000) {
                    Some((Checked::Unsatisfiable, Some(r))) => {
                        set = trial;
                        rule = r;
                    }
                    Some((Checked::Satisfiable, _)) => {}
                    _ => smallest = false,
                }
            }
            return Some(Settled::Proved {
                checker: Checker::Harnais(rule),
                groups: set.iter().map(|&g| self.c.groups[g].role).collect(),
                smallest,
            });
        }
        None
    }

    /// Check that the groups' clauses alone have no model, by a checker that shares no code
    /// with the search.
    pub(super) fn certify(&mut self, set: &[usize]) -> Result<Option<Checker>, cdcl_open::Error> {
        if !self.plain(set) {
            return self.certify_sums(set);
        }
        let cnf = self.clauses_of(set);
        if cnf.clauses.iter().any(Vec::is_empty) {
            return Ok(Some(Checker::Evident));
        }
        if cnf.vars <= HARNAIS_VARS && cnf.clauses.len() <= HARNAIS_CLAUSES && !self.exhausted() {
            let conflicts = self.left.conflicts.min(100_000) as u32;
            let solved = route::solve_verified(&cnf, conflicts);
            self.charge(&solved.metrics);
            match (solved.verdict, solved.rule) {
                (Checked::Unsatisfiable, Some(rule)) => return Ok(Some(Checker::Harnais(rule))),
                // The groups were refuted by the search: a model here would be a fault, and
                // nothing is claimed.
                (Checked::Satisfiable, _) => return Ok(None),
                _ => {}
            }
        }
        if self.exhausted() {
            return Ok(None);
        }
        let Cnf { vars, clauses } = cnf;
        let options = Options {
            seed: 0,
            proof_literals: PROOF_LITERALS,
            branching: by_size(vars, clauses.len()),
            vivify: cdcl_open::Vivify::Adaptive,
            probe: false,
            detect_xors: false,
        };
        let attempt = cdcl_open::solve(vars, &clauses, self.left, options)?;
        self.charge(&attempt.metrics);
        let Witness::Refuted {
            lemmas: Some(lemmas),
            ..
        } = attempt.witness
        else {
            return Ok(None);
        };
        // A check of the replay costs about what a step of the search does.
        let steps = &mut self.left.steps;
        let replayed = cdcl_open::rup_replay(vars, &clauses, &[], &lemmas, steps);
        Ok((replayed == Some(true)).then_some(Checker::Replay))
    }

    /// [`Engine::certify`] for groups with sums or a map: refute them again with a log, check
    /// that each clause a sum or a map gave does follow from it, and replay the refutation
    /// from the clauses and these.
    pub(super) fn certify_sums(
        &mut self,
        set: &[usize],
    ) -> Result<Option<Checker>, cdcl_open::Error> {
        if self.exhausted() {
            return Ok(None);
        }
        let (vars, mut clauses) = self.written(set);
        let groups: Vec<&Written> = set.iter().map(|&g| &self.c.groups[g].written).collect();
        let sums: Vec<&Sum> = groups.iter().flat_map(|w| &w.sums).collect();
        let mut maps: Vec<Reach> = groups.iter().filter_map(|w| w.reach.clone()).collect();
        let mut s = Solver::new(Options {
            seed: 0,
            proof_literals: PROOF_LITERALS,
            branching: Branching::Activity,
            vivify: cdcl_open::Vivify::Adaptive,
            probe: false,
            detect_xors: false,
        });
        s.reserve(vars)?;
        for c in &clauses {
            s.add_clause(c)?;
        }
        for sum in &sums {
            s.add_linear(&sum.terms, sum.bound, sum.guard)?;
        }
        let mut rules: Vec<&mut dyn OpenRule> = vec![];
        for map in &mut maps {
            rules.push(map);
        }
        let attempt = s.solve_with(&mut rules, &[], self.left)?;
        let Witness::Refuted {
            lemmas: Some(lemmas),
            ..
        } = attempt.witness
        else {
            self.charge(&attempt.metrics);
            return Ok(None);
        };
        for (source, clause) in s.axioms() {
            let follows = match *source {
                Source::Sum(i) => sum_implies(&sums[i].terms, sums[i].bound, sums[i].guard, clause),
                // No parity is asked for here, so none can be cited.
                Source::Xor(_) => false,
                Source::Rule(i) => maps[i].implies(clause),
            };
            if !follows {
                return Ok(None);
            }
            clauses.push(clause.clone());
        }
        self.charge(&attempt.metrics);
        let steps = &mut self.left.steps;
        let replayed = cdcl_open::rup_replay(vars, &clauses, &[], &lemmas, steps);
        Ok((replayed == Some(true)).then_some(Checker::Derived))
    }

    pub(super) fn settle(&mut self, core: Vec<usize>) -> Result<Settled, cdcl_open::Error> {
        // The proof first: what is left then goes to naming fewer constraints, never the
        // other way round.
        let first = self.certify(&core)?;
        let (mut set, mut smallest) = self.shrink(core.clone())?;
        let mut proof = match first {
            // Shrinking can restore a choice group in place of a constraint.
            // Reuse a proof only for the exact groups it certified.
            Some(_) if set == core => first,
            _ => self.certify(&set)?,
        };
        if proof.is_none() && first.is_some() {
            (set, smallest, proof) = (core, false, first);
        }
        let groups = set.iter().map(|&g| self.c.groups[g].role).collect();
        Ok(match proof {
            Some(checker) => Settled::Proved {
                checker,
                groups,
                smallest,
            },
            None => Settled::Unchecked { groups },
        })
    }

    /// A model the constraints as written accept, or nothing: never a solution on the
    /// search's word.
    pub(super) fn checked(&self, a: Assignment) -> Option<Assignment> {
        self.problem.satisfied(&a).then_some(a)
    }

    /// The literals that each cost one, when the objective only counts literals, few enough
    /// for the count to be written.
    pub(super) fn literal_costs(&self) -> Option<Vec<i32>> {
        let (sense, of) = self.problem.objective.as_ref()?;
        if halves_weight(of.len(), of.len()) > MAX_COUNT {
            return None;
        }
        let sign = match sense {
            Sense::Minimize => 1,
            Sense::Maximize => -1,
        };
        of.iter()
            .map(|t| match t {
                (1, Item::Lit(l)) => Some(sign * self.c.lit(l)),
                _ => None,
            })
            .collect()
    }

    /// What makes the objective cheaper: each literal false, each number at its better end.
    pub(super) fn cheap(&self) -> Vec<i32> {
        let Some((sense, of)) = &self.problem.objective else {
            return vec![];
        };
        let sign = match sense {
            Sense::Minimize => 1,
            Sense::Maximize => -1,
        };
        let mut out = vec![];
        for (weight, term) in self.c.terms(of, sign) {
            let down = if weight > 0 { -1 } else { 1 };
            match term {
                Term::Literal(l) => out.push(down * l),
                Term::Number(n) => {
                    out.extend((n.min + 1..=n.max).filter_map(|v| Some(down * n.at_least(v)?)))
                }
            }
        }
        out
    }

    /// The objective costs at most `cost`. The first bound asked for is the loosest.
    pub(super) fn bound(&mut self, cost: i64) -> Result<usize, cdcl_open::Error> {
        // The search left the last solution's values as its first choices: from there it would
        // give up one literal per bound. Start from the cheap value of each instead.
        for l in self.cheap() {
            self.solver.prefer(l)?;
        }
        if let Some((_, g)) = self.bounded.filter(|(c, _)| *c == cost) {
            return Ok(g);
        }
        let mut written = Written::default();
        if let Some(lits) = self.literal_costs() {
            let cost = cost as usize;
            if cost < lits.len() {
                if self.outputs.len() <= cost {
                    let mut clauses = vec![];
                    self.outputs =
                        count(&mut self.c.vars, &lits, cost + 1, true, false, &mut clauses);
                    self.solver.reserve(self.c.vars)?;
                    for clause in &clauses {
                        self.solver.add_clause(clause)?;
                    }
                    self.counter.extend(clauses);
                }
                written.clauses.push(vec![-self.outputs[cost]]);
            }
        } else if let Some((sense, of)) = &self.problem.objective {
            // cost = value - ideal, or ideal - value.
            let ideal = self.problem.ideal;
            let (sign, bound) = match sense {
                Sense::Minimize => (1, ideal + cost),
                Sense::Maximize => (-1, cost - ideal),
            };
            if let Some((g, sum)) = self.bounding {
                if self.solver.tighten(sum, bound) {
                    let group = &mut self.c.groups[g];
                    group.role = Role::Bound(cost);
                    group.written.sums[0].bound = bound;
                    self.bounded = Some((cost, g));
                    return Ok(g);
                }
            }
            written.sums.push(Sum {
                terms: self.c.terms(of, sign),
                bound,
                guard: None,
                both: 0,
            });
        }
        let sums = !written.sums.is_empty();
        let (g, last) = self.add_last(Role::Bound(cost), written)?;
        if sums {
            self.bounding = last.map(|sum| (g, sum));
        }
        self.bounded = Some((cost, g));
        Ok(g)
    }

    /// Bring the objective down from a first solution: a short search of the whole problem,
    /// then around the best solution found, then the whole again with what is left, to do
    /// better or show that nothing can. Nothing when a solution fails its check.
    pub(super) fn improve(
        &mut self,
        mut best: Assignment,
        active: &[usize],
    ) -> Result<Option<(Assignment, Settled)>, cdcl_open::Error> {
        let mut sums = Tally::new(self.problem);
        let cost = self.problem.objective_cost(&best)?;
        self.climb(&mut sums, cost, 60);
        let mut whole = false;
        loop {
            let cost = self.problem.objective_cost(&best)?;
            if let Some(shown) = self.reached(cost) {
                return Ok(Some((best, shown)));
            }
            let g = self.bound(cost - 1)?;
            let trial: Vec<usize> = active.iter().copied().chain([g]).collect();
            let found = if whole {
                self.search(&trial)?
            } else {
                self.attempt(&trial, &[], WHOLE_SLICE)?
            };
            match found {
                Found::Model(a) => match self.checked(a) {
                    Some(a) => best = a,
                    None => return Ok(None),
                },
                Found::Refuted(core) => {
                    let settled = self.settle(core)?;
                    return Ok(Some((best, settled)));
                }
                Found::Unknown if !whole => {
                    let mut around = Around::new(self);
                    match around.improve(self, best, active)? {
                        Some(a) => best = a,
                        None => return Ok(None),
                    }
                    let cost = self.problem.objective_cost(&best)?;
                    self.climb(&mut sums, cost, 300);
                    whole = true;
                }
                Found::Unknown => return Ok(Some((best, Settled::Open))),
            }
        }
    }

    /// Nothing costs less than this, as far as was shown: the best there is.
    pub(super) fn reached(&self, cost: i64) -> Option<Settled> {
        let (checker, groups) = match &self.floor {
            _ if cost == 0 => (Checker::Evident, vec![]),
            Some(floor) if floor.cost >= cost => (Checker::Added, floor.by.clone()),
            _ => return None,
        };
        Some(Settled::Proved {
            checker,
            smallest: groups.is_empty(),
            groups,
        })
    }

    /// Look for a higher floor under the cost, with a share of the work left.
    pub(super) fn climb(&mut self, sums: &mut Tally, wanted: i64, rounds: usize) {
        let share = self.left.steps / 8;
        let mut steps = share;
        let shown = sums.climb(wanted, rounds, &mut steps);
        self.left.steps -= share - steps;
        let floor = self.floor.as_ref().map_or(0, |f| f.cost);
        self.floor = shown.filter(|s| s.cost > floor).or(self.floor.take());
    }

    /// Counts and sums that contradict each other once added up, however many facts they
    /// speak of: a search would have to count its way through them.
    pub(super) fn probe_sums(&mut self) -> Result<Option<Settled>, cdcl_open::Error> {
        let adds = |c: &Constraint| {
            matches!(
                c.kind,
                Kind::Count { .. } | Kind::Sum { .. } | Kind::AllDifferent(_)
            )
        };
        if !self.problem.constraints.iter().any(adds) {
            return Ok(None);
        }
        let contradiction = |engine: &mut Self, among: Option<&[Role]>| {
            let mut sums = Tally::new(engine.problem).free();
            if let Some(among) = among {
                sums.only(among);
            }
            let share = engine.left.steps / 16;
            let mut steps = share;
            let shown = sums.climb(1, 60, &mut steps);
            engine.left.steps -= share - steps;
            shown.map(|s| s.by)
        };
        let Some(mut groups) = contradiction(self, None) else {
            return Ok(None);
        };
        // As in `shrink`: a choice takes one value whatever is dropped.
        let place: Vec<Role> = self.c.groups.iter().map(|g| g.role).collect();
        let choices = &place[..2 * self.problem.choices.len()];
        let mut smallest = groups.len() <= 64;
        for role in groups.clone() {
            if groups.len() > 64 || !groups.contains(&role) {
                continue;
            }
            let mut others: Vec<Role> = groups.iter().copied().filter(|r| *r != role).collect();
            if matches!(role, Role::Constraint(_)) {
                others.retain(|r| matches!(r, Role::Constraint(_)));
                others.extend(choices);
            }
            if let Some(fewer) = contradiction(self, Some(&others)) {
                groups = fewer;
                continue;
            }
            let trial: Vec<usize> = (0..place.len())
                .filter(|&g| others.contains(&place[g]))
                .collect();
            match self.attempt(&trial, &[], FIRST_SLICE)? {
                Found::Model(_) => {}
                Found::Unknown => smallest = false,
                // Fewer contradict each other, though not by adding them up.
                Found::Refuted(core) => match self.settle(core)? {
                    Settled::Proved {
                        smallest: true,
                        checker,
                        groups,
                    } => {
                        return Ok(Some(Settled::Proved {
                            smallest: true,
                            checker,
                            groups,
                        }));
                    }
                    _ => smallest = false,
                },
            }
        }
        let evident = self
            .c
            .groups
            .iter()
            .any(|g| groups == [g.role] && g.written.clauses.iter().any(Vec::is_empty));
        Ok(Some(Settled::Proved {
            checker: if evident {
                Checker::Evident
            } else {
                Checker::Added
            },
            groups,
            smallest,
        }))
    }

    /// One search within a number of conflicts, some literals fixed besides the groups.
    pub(super) fn attempt(
        &mut self,
        active: &[usize],
        fixed: &[i32],
        conflicts: u64,
    ) -> Result<Found, cdcl_open::Error> {
        if self.exhausted() {
            return Ok(Found::Unknown);
        }
        let mut assumptions: Vec<i32> = active.iter().map(|&g| self.selectors[g]).collect();
        assumptions.extend(fixed);
        let mut budget = self.left;
        budget.conflicts = budget.conflicts.min(conflicts);
        let mut rules: Vec<&mut dyn OpenRule> = vec![];
        for rule in &mut self.rules {
            rules.push(rule);
        }
        let attempt = self.solver.solve_with(&mut rules, &assumptions, budget)?;
        self.charge(&attempt.metrics);
        Ok(match attempt.witness {
            Witness::Model(bits) => Found::Model(self.read(&bits)),
            Witness::Refuted { core, .. } => {
                let mut groups: Vec<usize> = core
                    .iter()
                    .filter_map(|s| self.group_of.get(s).copied())
                    .collect();
                groups.sort_unstable();
                groups.dedup();
                // Every clause is behind a selector: only assumptions can be refuted.
                if groups.is_empty() && fixed.is_empty() {
                    Found::Unknown
                } else {
                    Found::Refuted(groups)
                }
            }
            Witness::Unknown => Found::Unknown,
        })
    }

    /// Another solution than this one: at least `differ` facts, choices and numbers differ.
    pub(super) fn blocking(&mut self, a: &Assignment) -> Vec<Vec<i32>> {
        let facts = self.c.facts.iter().zip(&a.facts);
        let mut other: Vec<i32> = facts.map(|(&v, &on)| if on { -v } else { v }).collect();
        other.extend(self.c.picks.iter().zip(&a.picks).map(|(vs, &j)| -vs[j]));
        let differ = self.problem.differ;
        let mut clauses = vec![];
        for (n, &v) in self.c.numbers.iter().zip(&a.numbers) {
            let ways = [n.at_least(v).map(|l| -l), n.at_least(v + 1)];
            let ways: Vec<i32> = ways.into_iter().flatten().collect();
            if differ == 1 {
                other.extend(ways);
            } else {
                let differs = fresh(&mut self.c.vars);
                clauses.push([vec![-differs], ways].concat());
                other.push(differs);
            }
        }
        within(&mut self.c.vars, &other, differ, other.len(), &mut clauses);
        clauses
    }

    pub(super) fn answer(&mut self) -> Result<Answer, cdcl_open::Error> {
        let mut answer = Answer::unknown(self.problem, 0);
        let proved = match self.probe() {
            None => self.probe_sums()?,
            proved => proved,
        };
        if let Some(proved) = proved {
            answer.status = Status::Impossible(proved);
            answer.conflicts = self.spent;
            return Ok(answer);
        }
        let mut active: Vec<usize> = (0..self.c.groups.len()).collect();
        let mut best = match self.search(&active)? {
            Found::Unknown => return Ok(Answer::unknown(self.problem, self.spent)),
            Found::Refuted(core) => {
                answer.status = Status::Impossible(self.settle(core)?);
                answer.conflicts = self.spent;
                return Ok(answer);
            }
            Found::Model(a) => match self.checked(a) {
                Some(a) => a,
                None => return Ok(Answer::unknown(self.problem, self.spent)),
            },
        };
        if self.problem.objective.is_some() {
            let Some((found, settled)) = self.improve(best, &active)? else {
                return Ok(Answer::unknown(self.problem, self.spent));
            };
            best = found;
            answer.floor = self.floor.as_ref().map(|f| f.cost);
            let cost = self.problem.objective_cost(&best)?;
            answer.best = Some((cost, settled));
            // Further solutions are as good as the best one found.
            let g = self.bound(cost)?;
            active.push(g);
        }
        answer.status = Status::Solved;
        answer.solutions.push(best);
        while answer.solutions.len() < self.problem.solutions {
            let clauses = match answer.solutions.last() {
                Some(last) => self.blocking(last),
                None => break,
            };
            let written = Written {
                clauses,
                ..Default::default()
            };
            let g = self.add(Role::Block, written)?;
            active.push(g);
            match self.search(&active)? {
                Found::Model(a) => match self.checked(a) {
                    Some(a) => answer.solutions.push(a),
                    None => break,
                },
                Found::Refuted(core) => {
                    answer.others = Some(self.settle(core)?);
                    break;
                }
                Found::Unknown => {
                    answer.others = Some(Settled::Open);
                    break;
                }
            }
        }
        answer.conflicts = self.spent;
        Ok(answer)
    }
}
