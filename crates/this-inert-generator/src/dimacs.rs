//! DIMACS CNF input: the standard interchange format, read strictly.
//!
//! Grammar accepted (the SAT-competition dialect):
//! - comment lines start with `c`, a `%` line ends the input;
//! - exactly one header `p cnf <vars> <clauses>` before any clause;
//! - clauses are signed literals terminated by `0`, free to span lines
//!   and to share a line.
//!
//! Anything else is an error naming its line (and column, for a bad
//! literal): a malformed file must be refused, never guessed at.
//! Literals are plain signed decimals — no `+` sign, no `-0`, no leading
//! zeros. Declared counts are checked against the body, and every
//! literal must name a declared variable.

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

/// A plain unsigned decimal: digits only, no sign, no leading zero
/// unless the number is zero itself.
fn parse_count(token: &str) -> Option<usize> {
    if token.is_empty()
        || !token.bytes().all(|b| b.is_ascii_digit())
        || (token.len() > 1 && token.starts_with('0'))
    {
        return None;
    }
    token.parse().ok()
}

/// A plain signed decimal literal: optional `-`, then digits with no
/// leading zero. `+1`, `-0` and `01` are refused, never reinterpreted.
fn parse_literal(token: &str) -> Option<i64> {
    let digits = token.strip_prefix('-').unwrap_or(token);
    if digits.is_empty()
        || !digits.bytes().all(|b| b.is_ascii_digit())
        || (digits.len() > 1 && digits.starts_with('0'))
        || token == "-0"
    {
        return None;
    }
    token.parse().ok()
}

/// Parse a DIMACS CNF text. Strict: see the module docs.
pub fn parse(text: &str) -> Result<Dimacs, DimacsError> {
    let mut header: Option<(usize, usize)> = None;
    let mut clauses: Vec<Vec<i32>> = Vec::new();
    let mut current: Vec<i32> = Vec::new();
    let mut current_line = 0usize;
    let mut header_line = 0usize;
    let mut last_line = 0usize;

    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('c') {
            continue;
        }
        if trimmed == "%" {
            break;
        }
        last_line = line;
        if header.is_none() {
            let fields: Vec<&str> = trimmed.split_whitespace().collect();
            if fields.len() != 4 || fields[0] != "p" || fields[1] != "cnf" {
                return Err(err(
                    line,
                    format!("expected header `p cnf <vars> <clauses>`, got `{trimmed}`"),
                ));
            }
            let vars: usize = parse_count(fields[2])
                .ok_or_else(|| err(line, format!("bad variable count `{}`", fields[2])))?;
            let count: usize = parse_count(fields[3])
                .ok_or_else(|| err(line, format!("bad clause count `{}`", fields[3])))?;
            if vars > i32::MAX as usize {
                return Err(err(line, "variable count out of range"));
            }
            header = Some((vars, count));
            header_line = line;
            continue;
        }
        let (vars, declared) = header.unwrap();
        if trimmed.split_whitespace().next() == Some("p") {
            return Err(err(
                line,
                format!("duplicate header `p cnf ...` (first header on line {header_line})"),
            ));
        }
        let mut offset = 0usize;
        for token in trimmed.split_whitespace() {
            let at = trimmed[offset..].find(token).unwrap() + offset;
            offset = at + token.len();
            // Column in the raw line, 1-based, counting characters.
            let column = raw[..raw.len() - raw.trim_start().len() + at]
                .chars()
                .count()
                + 1;
            let literal = parse_literal(token).ok_or_else(|| {
                err(
                    line,
                    format!(
                        "expected a literal at column {column}, got `{token}` \
                         (plain signed decimal, no `+` sign, no `-0`)"
                    ),
                )
            })?;
            if literal == 0 {
                clauses.push(std::mem::take(&mut current));
                if clauses.len() > declared {
                    return Err(err(
                        line,
                        format!(
                            "header on line {header_line} declares {declared} clauses, \
                             body already holds {}",
                            clauses.len()
                        ),
                    ));
                }
                continue;
            }
            if literal.unsigned_abs() > vars as u64 {
                return Err(err(
                    line,
                    format!(
                        "literal {literal} at column {column} names a variable \
                         past the declared {vars}"
                    ),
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
            last_line.max(header_line),
            format!(
                "header on line {header_line} declares {declared} clauses, \
                 body holds {}",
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
    fn tautologies_and_repeated_literals_parse_as_written() {
        let d = parse("p cnf 2 2\n1 -1 0\n2 2 0\n").unwrap();
        assert_eq!(d.clauses, vec![vec![1, -1], vec![2, 2]]);
        let d = parse("p cnf 0 0\n").unwrap();
        assert_eq!(d.vars, 0);
        assert!(d.clauses.is_empty());
    }

    #[test]
    fn count_mismatch_names_a_line() {
        // Too many: the line where the body overruns the header.
        let e = parse("p cnf 2 1\n1 0\n-2 0\n").unwrap_err();
        assert_eq!(e.line, 3, "{e}");
        assert!(e.message.contains("header on line 1"), "{e}");
        // Too few: the last line read, header named too.
        let e = parse("c x\np cnf 2 2\n1 0\n").unwrap_err();
        assert_eq!(e.line, 3, "{e}");
        assert!(e.message.contains("header on line 2"), "{e}");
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
            ("p cnf 2 1\n+1 0\n", "column 1"),
            ("p cnf 2 1\n1 -0\n", "column 3"),
            ("p cnf 2 1\n01 0\n", "expected a literal"),
            ("p cnf 2 1\np cnf 2 1\n1 0\n", "duplicate header"),
            ("p cnf +2 1\n1 0\n", "bad variable count"),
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
