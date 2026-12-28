//! Interchange for existing unconditional, addition-only RUP witnesses.
//!
//! The DIMACS premises and ASCII DRAT additions are borrowed together. No search,
//! assumption discharge, clause deletion, RAT generation or proof repair is performed.
//! Keep the exact original premises, including the clauses for auxiliary
//! variables. [`Solver::add_clause`](super::Solver::add_clause) can normalize
//! repeated literals and ignore tautologies. Export instead rejects both to
//! avoid silently changing the rows to which a certificate refers. Identical
//! rows in different positions are allowed and retain their multiplicity.
//!
//! The proof stream is ASCII DRAT in its addition-only RUP subset. A checker
//! requiring clause IDs and hints needs a separate conversion step.
//! See <https://github.com/marijnheule/drat-trim#clause-syntax-restrictions>.
use super::{Witness, rup_replay};
use std::fmt;
use std::io::{self, Write};

/// Why an export was declined. No file is written during verification.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refusal {
    NotRefuted,
    UnderAssumptions,
    NoProofLog,
    SizeOutOfRange,
    NonPortableClause,
    InvalidProof,
    ReplayBudget,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotRefuted => "no refutation witness",
            Self::UnderAssumptions => "refutation depends on assumptions",
            Self::NoProofLog => "no logged proof",
            Self::SizeOutOfRange => "DIMACS dimensions cannot be represented",
            Self::NonPortableClause => "invalid literal, duplicate literal or tautology",
            Self::InvalidProof => "invalid or incomplete RUP proof",
            Self::ReplayBudget => "RUP replay budget exhausted",
        })
    }
}
impl std::error::Error for Refusal {}

/// A borrowed formula and its checked refutation. Only the constructors below
/// can form this pair. Repeated writes of the same pair need no extra replay.
#[derive(Debug)]
pub struct Certificate<'a> {
    vars: usize,
    clauses: &'a [Vec<i32>],
    proof: &'a [Vec<i32>],
}

impl<'a> Certificate<'a> {
    /// Supply the original clauses, including incremental additions and any
    /// auxiliary definitions. An assumption core is not a proof of these alone.
    /// Enable [`Options::proof_literals`](super::Options::proof_literals) to
    /// retain a proof log. As in [`Self::check_additions`], the host must bound
    /// the size of the input independently of the replay allowance.
    pub fn check(
        vars: usize,
        clauses: &'a [Vec<i32>],
        witness: &'a Witness,
        checks: &mut u64,
    ) -> Result<Self, Refusal> {
        let Witness::Refuted { core, lemmas } = witness else {
            return Err(Refusal::NotRefuted);
        };
        if !core.is_empty() {
            return Err(Refusal::UnderAssumptions);
        }
        let proof = lemmas.as_deref().ok_or(Refusal::NoProofLog)?;
        Self::check_additions(vars, clauses, proof, checks)
    }

    /// Check a raw RUP sequence (e.g. Harnais RupAdditionsV1). No verdict is
    /// imported. This cannot issue a Harnais verdict or change its own limits.
    /// The budget is the caller's remaining replay allowance, consumed in place
    /// by exactly one call to [`rup_replay`]. Format checks and I/O are separate.
    /// Invalid format consumes no checks. A failed replay can consume checks
    /// and may leave an insufficient, nonzero balance. Callers must bound
    /// memory for `vars` as for [`rup_replay`].
    pub fn check_additions(
        vars: usize,
        clauses: &'a [Vec<i32>],
        proof: &'a [Vec<i32>],
        checks: &mut u64,
    ) -> Result<Self, Refusal> {
        // The replay keeps two watch lists per variable, including index zero.
        let max_slots = isize::MAX as usize / std::mem::size_of::<Vec<usize>>();
        if vars >= i32::MAX as usize || vars >= max_slots / 2 || clauses.len() > i32::MAX as usize {
            return Err(Refusal::SizeOutOfRange);
        }
        if !proof.last().is_some_and(Vec::is_empty) {
            return Err(Refusal::InvalidProof);
        }
        // Stricter than replay: preserve input rows and their order exactly.
        // Equal absolute indices in one row mean duplicates or opposite signs.
        // Keep the u32 magnitude of each i32 literal, even on 64-bit hosts.
        let mut ids = Vec::new();
        for row in clauses.iter().chain(proof) {
            // A portable row has at most one literal per declared variable.
            // Reject overlong rows before copying any of their indices.
            if row.len() > vars {
                return Err(Refusal::NonPortableClause);
            }
            ids.clear();
            for &lit in row {
                let v = lit.unsigned_abs();
                if v == 0 || v as usize > vars {
                    return Err(Refusal::NonPortableClause);
                }
                ids.push(v);
            }
            ids.sort_unstable();
            if ids.windows(2).any(|p| p[0] == p[1]) {
                return Err(Refusal::NonPortableClause);
            }
        }
        drop(ids);
        match rup_replay(vars, clauses, &[], proof, checks) {
            Some(true) => Ok(Self {
                vars,
                clauses,
                proof,
            }),
            Some(false) => Err(Refusal::InvalidProof),
            None => Err(Refusal::ReplayBudget),
        }
    }

    /// Write to two separate fresh streams. Pass buffered writers for files.
    /// Both are flushed on success. On any I/O failure discard the entire pair:
    /// bytes may already have reached either stream.
    pub fn write_to(&self, mut dimacs: impl Write, mut drat: impl Write) -> io::Result<()> {
        writeln!(dimacs, "p cnf {} {}", self.vars, self.clauses.len())?;
        write_rows(&mut dimacs, self.clauses)?;
        dimacs.flush()?;
        write_rows(&mut drat, self.proof)?;
        drat.flush()
    }
}

fn write_rows(out: &mut impl Write, rows: &[Vec<i32>]) -> io::Result<()> {
    for row in rows {
        for literal in row {
            write!(out, "{literal} ")?;
        }
        writeln!(out, "0")?;
    }
    Ok(())
}
