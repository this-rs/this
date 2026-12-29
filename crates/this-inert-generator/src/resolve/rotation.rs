//! From one scenario to its neighbours. A statement is shown to be needed by a scenario that
//! every other statement accepts and it alone refuses; a search finds such a scenario.
//! Change one claim of that statement, or the value of one of its choices: it now accepts
//! the scenario, and if exactly one other statement refuses it, that one is needed too, by
//! the same kind of scenario and without a search. Down a chain of a thousand rules, each
//! needed, one search and a thousand such steps do what took a thousand searches.
//!
//! Every statement a step can touch is read again as written ([`proof::holds`]), the way a
//! scenario found by a search is: what is said to be needed rests on the same check.
use super::*;

/// One claim turned around, or one choice given another of its values.
#[derive(Clone, Copy)]
enum Move {
    Claim(u32),
    Pick { choice: u32, to: u32 },
}

struct Frame {
    item: u32,
    moves: Vec<Move>,
    next: usize,
    /// What brings back the scenario this statement was reached from.
    back: Option<Move>,
}

pub(super) struct Rotation<'t> {
    t: &'t Theory,
    /// The statements and rules looked at, among those of the theory.
    scope: Vec<u32>,
    /// For each claim, then each choice, where its statements begin in `naming`.
    from: Vec<u32>,
    naming: Vec<u32>,
    /// The statements that refuse the scenario at hand; all false between two calls.
    refused: Vec<bool>,
}

impl<'t> Rotation<'t> {
    fn node(&self, atom: Atom) -> usize {
        match atom {
            Atom::Claim(i) => i as usize,
            Atom::Pick(choice, _) => self.t.claims.len() + choice as usize,
        }
    }

    /// The neighbours are looked for among the statements and rules `scope`.
    pub(super) fn over(t: &'t Theory, scope: &[usize]) -> Self {
        let nodes = t.claims.len() + t.choices.len();
        let mut rotation = Rotation {
            t,
            scope: scope.iter().map(|&item| item as u32).collect(),
            from: vec![0; nodes + 1],
            naming: vec![],
            refused: vec![false; t.items.len()],
        };
        // Counted, then laid end to end: one list a claim or a choice.
        for &item in scope {
            for atom in atoms(&t.items[item].what) {
                let node = rotation.node(atom);
                rotation.from[node + 1] += 1;
            }
        }
        for node in 1..rotation.from.len() {
            rotation.from[node] += rotation.from[node - 1];
        }
        let mut next = rotation.from.clone();
        rotation.naming = vec![0; rotation.from[nodes] as usize];
        for &item in scope {
            for atom in atoms(&t.items[item].what) {
                let node = rotation.node(atom);
                rotation.naming[next[node] as usize] = item as u32;
                next[node] += 1;
            }
        }
        rotation
    }

    /// The claims of a statement turned around, and each of its choices given every other
    /// value, on the scenario as it stands.
    fn moves(&self, item: u32, s: &Scenario) -> Vec<Move> {
        let mut nodes: Vec<Atom> = atoms(&self.t.items[item as usize].what)
            .map(|atom| match atom {
                Atom::Pick(choice, _) => Atom::Pick(choice, 0),
                claim => claim,
            })
            .collect();
        nodes.sort_unstable();
        nodes.dedup();
        let mut moves = vec![];
        for atom in nodes {
            match atom {
                Atom::Claim(i) => moves.push(Move::Claim(i)),
                Atom::Pick(choice, _) => {
                    let values = &s.picks[choice as usize];
                    // A choice that does not take exactly one value is left as it is.
                    if values.iter().filter(|on| **on).count() == 1 {
                        moves.extend(
                            (0..values.len() as u32)
                                .filter(|&to| !values[to as usize])
                                .map(|to| Move::Pick { choice, to }),
                        );
                    }
                }
            }
        }
        moves
    }

    /// Make the move on the scenario, read again every statement it can touch, and return
    /// the move that undoes it. `count` follows how many statements refuse the scenario.
    fn make(&mut self, m: Move, s: &mut Scenario, count: &mut usize, fuel: &mut u64) -> Move {
        let (node, back) = match m {
            Move::Claim(i) => {
                s.claims[i as usize] = !s.claims[i as usize];
                (i as usize, m)
            }
            Move::Pick { choice, to } => {
                let values = &mut s.picks[choice as usize];
                let was = values.iter().position(|on| *on).unwrap_or(to as usize);
                values[was] = false;
                values[to as usize] = true;
                let back = Move::Pick {
                    choice,
                    to: was as u32,
                };
                (self.t.claims.len() + choice as usize, back)
            }
        };
        for at in self.from[node] as usize..self.from[node + 1] as usize {
            let item = self.naming[at] as usize;
            *fuel = fuel.saturating_sub(1);
            let refuses = !proof::holds(self.t, item, s);
            if refuses != self.refused[item] {
                self.refused[item] = refuses;
                if refuses {
                    *count += 1;
                } else {
                    *count -= 1;
                }
            }
        }
        back
    }

    /// The one statement that refuses the scenario, after a move on `node` from a scenario
    /// that `item` alone refused.
    fn alone(&self, node: usize, item: u32) -> u32 {
        self.naming[self.from[node] as usize..self.from[node + 1] as usize]
            .iter()
            .copied()
            .find(|&other| self.refused[other as usize])
            .unwrap_or(item)
    }

    /// `s` is a scenario that every statement of the scope accepts but `item`, one of them. Mark in
    /// `needed` every other statement of the scope that some scenario reached from it, one
    /// move at a time, shows to be refused alone, `keep` holding all along. Returns how many
    /// were marked. Out of `fuel`, it stops: what is marked by then is marked rightly.
    pub(super) fn around(
        &mut self,
        s: &Scenario,
        item: usize,
        keep: Option<Lit>,
        needed: &mut [bool],
        fuel: &mut u64,
    ) -> usize {
        debug_assert!(self.scope.contains(&(item as u32)));
        // A scenario the statement accepts shows nothing of it.
        if proof::holds(self.t, item, s) {
            return 0;
        }
        let mut s = s.clone();
        let mut found = 0;
        let mut count = 1usize;
        self.refused[item] = true;
        needed[item] = true;
        let mut touched = vec![item as u32];
        let mut stack = vec![Frame {
            item: item as u32,
            moves: self.moves(item as u32, &s),
            next: 0,
            back: None,
        }];
        while let Some(frame) = stack.last_mut() {
            if *fuel == 0 {
                break;
            }
            let Some(&m) = frame.moves.get(frame.next) else {
                // Every neighbour of this one was looked at: back to where it came from.
                let back = frame.back;
                stack.pop();
                if let Some(back) = back {
                    self.make(back, &mut s, &mut count, fuel);
                }
                continue;
            };
            frame.next += 1;
            let here = frame.item;
            let node = match m {
                Move::Claim(i) => i as usize,
                Move::Pick { choice, .. } => self.t.claims.len() + choice as usize,
            };
            let back = self.make(m, &mut s, &mut count, fuel);
            let other = self.alone(node, here);
            let kept = keep.is_none_or(|l| s.holds(l));
            if count == 1 && kept && other != here && !needed[other as usize] {
                debug_assert!(self.refuses_alone(&s, other as usize));
                needed[other as usize] = true;
                found += 1;
                touched.push(other);
                stack.push(Frame {
                    item: other,
                    moves: self.moves(other, &s),
                    next: 0,
                    back: Some(back),
                });
            } else {
                self.make(back, &mut s, &mut count, fuel);
            }
        }
        // Whatever the scenario was left as, nothing is refused between two calls.
        for at in 0..self.naming.len() {
            self.refused[self.naming[at] as usize] = false;
        }
        for item in touched {
            self.refused[item as usize] = false;
        }
        found
    }

    /// Read from nothing: every statement of the scope accepts the scenario but this one.
    #[cfg(debug_assertions)]
    fn refuses_alone(&self, s: &Scenario, item: usize) -> bool {
        self.scope
            .iter()
            .all(|&other| proof::holds(self.t, other as usize, s) != (other as usize == item))
    }

    #[cfg(not(debug_assertions))]
    fn refuses_alone(&self, _: &Scenario, _: usize) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A choice of three values, a claim beside it, and what is said of them.
    fn colours() -> (Theory, [Lit; 5]) {
        let mut t = Theory::new();
        t.choice("colour", &["red", "green", "blue"]).unwrap();
        let blue = t.pick("colour", "blue").unwrap();
        let (wet, dry) = (t.claim("wet").unwrap(), t.claim("dry").unwrap());
        // 1: blue or dry. 2: not blue and wet together. 3: wet. 4: not dry.
        t.rule(Rule::any([blue, dry])).unwrap();
        t.rule(Rule::never([blue, wet])).unwrap();
        t.known(wet).unwrap();
        t.known(!dry).unwrap();
        let red = t.pick("colour", "red").unwrap();
        let green = t.pick("colour", "green").unwrap();
        (t, [red, green, blue, wet, dry])
    }

    /// A choice moves from one value to another: it takes exactly one before, exactly one
    /// after, and the move back gives the scenario it started from.
    #[test]
    fn a_choice_moved_takes_one_value_and_comes_back() {
        let (t, _) = colours();
        let scope: Vec<usize> = (0..t.items.len()).collect();
        let mut rotation = Rotation::over(&t, &scope);
        let start = Scenario {
            claims: vec![true, false],
            picks: vec![vec![true, false, false]],
        };
        // What refuses the scenario to begin with: "blue or dry", alone.
        let mut count = 0usize;
        for &item in &scope {
            rotation.refused[item] = !proof::holds(&t, item, &start);
            count += usize::from(rotation.refused[item]);
        }
        assert_eq!(count, 1);
        for to in [1u32, 2] {
            let mut s = start.clone();
            let mut fuel = 1_000u64;
            let back = rotation.make(Move::Pick { choice: 0, to }, &mut s, &mut count, &mut fuel);
            let expected: Vec<bool> = (0..3).map(|value| value == to).collect();
            assert_eq!(s.picks[0], expected, "moved to {to}");
            // Green changes nothing; blue satisfies one statement and breaks another.
            assert_eq!(count, 1, "moved to {to}");
            assert_eq!(rotation.refused[1], to == 1, "moved to {to}");
            assert_eq!(rotation.refused[2], to == 2, "moved to {to}");
            rotation.make(back, &mut s, &mut count, &mut fuel);
            assert_eq!((&s, count), (&start, 1), "back from {to}");
            assert!(fuel < 1_000);
        }
    }

    /// The statement that only blue satisfies is reached through the third value of the
    /// choice, and from it the two that are known: every statement but the choice itself is
    /// shown to be needed from one scenario.
    #[test]
    fn every_value_of_a_choice_is_tried() {
        let (t, [_, _, _, wet, _]) = colours();
        // The choice's own statement is item 0; the four others are looked at.
        let scope = [1usize, 2, 3, 4];
        let mut rotation = Rotation::over(&t, &scope);
        // Red, wet, not dry: "blue or dry" alone refuses it.
        let start = Scenario {
            claims: vec![true, false],
            picks: vec![vec![true, false, false]],
        };
        let mut needed = vec![false; t.items.len()];
        let mut fuel = 10_000;
        let found = rotation.around(&start, 1, None, &mut needed, &mut fuel);
        assert_eq!((found, needed), (3, vec![false, true, true, true, true]));
        // With "wet" to be kept, the statement that says so is not reached.
        let mut needed = vec![false; t.items.len()];
        rotation.around(&start, 1, Some(wet), &mut needed, &mut fuel);
        assert_eq!(needed, vec![false, true, true, false, true]);
    }
}
