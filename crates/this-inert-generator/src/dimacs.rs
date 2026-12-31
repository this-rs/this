//! DIMACS CNF input: the standard interchange format, read strictly.
//!
//! Grammar accepted (the SAT-competition dialect):
//! - comment lines start with `c`, a `%` line ends the input;
//! - exactly one header `p cnf <vars> <clauses>` before any clause;
//! - clauses are signed literals terminated by `0`, free to span lines
//!   and to share a line.
//!
//! Anything else is an error naming its line: a malformed file must be
//! refused, never guessed at. Declared counts are checked against the
//! body, and every literal must name a declared variable.

use std::fmt;

/// A parsed DIMACS CNF instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dimacs {
    pub vars: usize,
    pub clauses: Vec<Vec<i32>>,
}

/// Why a DIMACS text was refused, and where (1-based line, 0 = whole file).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DimacsError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for DimacsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            write!(f, "dimacs: {}", self.message)
        } else {
            write!(f, "dimacs line {}: {}", self.line, self.message)
        }
    }
}

impl std::error::Error for DimacsError {}

fn err(line: usize, message: impl Into<String>) -> DimacsError {
    DimacsError {
        line,
        message: message.into(),
    }
}

/// Parse a DIMACS CNF text. Strict: see the module docs.
pub fn parse(text: &str) -> Result<Dimacs, DimacsError> {
    let mut header: Option<(usize, usize)> = None;
    let mut clauses: Vec<Vec<i32>> = Vec::new();
    let mut current: Vec<i32> = Vec::new();
    let mut current_line = 0usize;

    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('c') {
            continue;
        }
        if trimmed == "%" {
            break;
        }
        if header.is_none() {
            let fields: Vec<&str> = trimmed.split_whitespace().collect();
            if fields.len() != 4 || fields[0] != "p" || fields[1] != "cnf" {
                return Err(err(
                    line,
                    format!("expected header `p cnf <vars> <clauses>`, got `{trimmed}`"),
                ));
            }
            let vars: usize = fields[2]
                .parse()
                .map_err(|_| err(line, format!("bad variable count `{}`", fields[2])))?;
            let count: usize = fields[3]
                .parse()
                .map_err(|_| err(line, format!("bad clause count `{}`", fields[3])))?;
            if vars > i32::MAX as usize {
                return Err(err(line, "variable count out of range"));
            }
            header = Some((vars, count));
            continue;
        }
        let (vars, _) = header.unwrap();
        for token in trimmed.split_whitespace() {
            let literal: i64 = token
                .parse()
                .map_err(|_| err(line, format!("expected a literal, got `{token}`")))?;
            if literal == 0 {
                clauses.push(std::mem::take(&mut current));
                continue;
            }
            if literal.unsigned_abs() > vars as u64 {
                return Err(err(
                    line,
                    format!("literal {literal} names a variable past the declared {vars}"),
                ));
            }
            if current.is_empty() {
                current_line = line;
            }
            current.push(literal as i32);
        }
    }

    let (vars, declared) =
        header.ok_or_else(|| err(0, "missing header `p cnf <vars> <clauses>`"))?;
    if !current.is_empty() {
        return Err(err(
            current_line,
            "clause not terminated by 0 before end of file",
        ));
    }
    if clauses.len() != declared {
        return Err(err(
            0,
            format!(
                "header declares {declared} clauses, body holds {}",
                clauses.len()
            ),
        ));
    }
    Ok(Dimacs { vars, clauses })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_instance() {
        let d = parse("c a comment\np cnf 3 2\n1 -2 0\n3 0\n").unwrap();
        assert_eq!(d.vars, 3);
        assert_eq!(d.clauses, vec![vec![1, -2], vec![3]]);
    }

    #[test]
    fn clauses_span_and_share_lines() {
        let d = parse("p cnf 3 3\n1\n-2 0 3 0\n-1 -3 0\n%\n0\n").unwrap();
        assert_eq!(d.clauses, vec![vec![1, -2], vec![3], vec![-1, -3]]);
    }

    #[test]
    fn empty_clause_and_unused_tail() {
        let d = parse("p cnf 5 1\n0\n").unwrap();
        assert_eq!(d.vars, 5);
        assert_eq!(d.clauses, vec![Vec::<i32>::new()]);
    }

    #[test]
    fn refuses_malformed_files() {
        for (text, needle) in [
            ("1 0\n", "expected header"),
            ("p cnf x 1\n1 0\n", "bad variable count"),
            ("p cnf 2 1\n1 0\n-2 0\n", "declares 1 clauses"),
            ("p cnf 2 1\n3 0\n", "past the declared"),
            ("p cnf 2 1\n1 -2\n", "not terminated"),
            ("p cnf 2 1\n1 a 0\n", "expected a literal"),
            ("", "missing header"),
        ] {
            let e = parse(text).unwrap_err();
            assert!(
                e.message.contains(needle),
                "{text:?}: {} lacks {needle:?}",
                e.message
            );
        }
    }
}
