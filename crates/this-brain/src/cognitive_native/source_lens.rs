#![forbid(unsafe_code)]
//! Local pure comparison of explicitly admitted, typed, attributed propositions.
//! Source content never grants permission. Omission is not negation.
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Relation {
    Material,
    Colour,
    State,
    Member,
}
impl Relation {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "material" => Some(Self::Material),
            "colour" => Some(Self::Colour),
            "state" => Some(Self::State),
            "member" => Some(Self::Member),
            _ => None,
        }
    }
    fn functional(self) -> bool {
        self != Self::Member
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Atom {
    pub subject: String,
    pub relation: Relation,
    pub value: String,
    pub positive: bool,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Claim {
    pub atom: Atom,
    pub anchor: String,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Version {
    pub scope: String,
    pub source: String,
    pub seq: u32,
    pub digest: String,
    pub claims: Vec<Claim>,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ResultKind {
    Common,
    Opposition,
    LeftOnly,
    RightOnly,
    Independent,
    Unknown,
    Ambiguous,
    OutOfScope,
    Unverified,
}
impl ResultKind {
    fn name(&self) -> &'static str {
        match self {
            Self::Common => "common",
            Self::Opposition => "opposition",
            Self::LeftOnly => "left_only",
            Self::RightOnly => "right_only",
            Self::Independent => "independent",
            Self::Unknown => "unknown",
            Self::Ambiguous => "ambiguous",
            Self::OutOfScope => "out_of_scope",
            Self::Unverified => "unverified",
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Finding {
    pub kind: ResultKind,
    pub left_version: Option<String>,
    pub right_version: Option<String>,
    pub left_refs: Vec<String>,
    pub right_refs: Vec<String>,
    pub common_pairs: Vec<(String, String)>,
    pub opposition_pairs: Vec<(String, String)>,
}
fn valid_id(x: &str) -> bool {
    !x.is_empty()
        && x.len() <= 160
        && x.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._/-:".contains(&c))
}
fn hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit())
}
fn choose<'a>(
    versions: &'a [Version],
    scope: &str,
    source: &str,
    at: u32,
) -> Result<Option<&'a Version>, ResultKind> {
    let mut best = None::<&Version>;
    for v in versions
        .iter()
        .filter(|v| v.source == source && v.seq <= at)
    {
        if v.scope != scope {
            return Err(ResultKind::OutOfScope);
        }
        if !hex(&v.digest)
            || !v
                .claims
                .iter()
                .all(|c| hex(&c.anchor) && valid_id(&c.atom.subject) && valid_id(&c.atom.value))
        {
            return Err(ResultKind::Unverified);
        }
        if let Some(b) = best {
            if b.seq == v.seq && b != v {
                return Err(ResultKind::Ambiguous);
            }
            if b.seq >= v.seq {
                continue;
            }
        }
        best = Some(v)
    }
    Ok(best)
}
fn self_conflict(cs: &[&Claim], r: Relation) -> bool {
    let yes: BTreeSet<_> = cs
        .iter()
        .filter(|c| c.atom.positive)
        .map(|c| c.atom.value.as_str())
        .collect();
    let no: BTreeSet<_> = cs
        .iter()
        .filter(|c| !c.atom.positive)
        .map(|c| c.atom.value.as_str())
        .collect();
    !yes.is_disjoint(&no) || r.functional() && yes.len() > 1
}
fn opp(a: &Claim, b: &Claim, r: Relation) -> bool {
    a.atom.value == b.atom.value && a.atom.positive != b.atom.positive
        || r.functional() && a.atom.positive && b.atom.positive && a.atom.value != b.atom.value
}
fn refs(cs: &[&Claim]) -> Vec<String> {
    cs.iter()
        .map(|x| x.anchor.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}
/// Precondition: each version originates in a verified local source-receipt graph and
/// each anchor was matched to the exact version bytes by the trusted caller.
/// Sequence is retrieval version, never a real-world date or source truth.
pub fn compare(
    versions: &[Version],
    scope: &str,
    left: &str,
    right: &str,
    at: u32,
    subject: &str,
    relation: Relation,
) -> Finding {
    let mut f = Finding {
        kind: ResultKind::Unknown,
        left_version: None,
        right_version: None,
        left_refs: vec![],
        right_refs: vec![],
        common_pairs: vec![],
        opposition_pairs: vec![],
    };
    if !valid_id(scope)
        || !valid_id(left)
        || !valid_id(right)
        || !valid_id(subject)
        || left == right
    {
        f.kind = ResultKind::Unverified;
        return f;
    }
    let (a, b) = match (
        choose(versions, scope, left, at),
        choose(versions, scope, right, at),
    ) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => {
            f.kind = e;
            return f;
        }
    };
    f.left_version = a.map(|x| x.digest.clone());
    f.right_version = b.map(|x| x.digest.clone());
    let l: Vec<_> = a
        .into_iter()
        .flat_map(|x| &x.claims)
        .filter(|c| c.atom.subject == subject && c.atom.relation == relation)
        .collect();
    let r: Vec<_> = b
        .into_iter()
        .flat_map(|x| &x.claims)
        .filter(|c| c.atom.subject == subject && c.atom.relation == relation)
        .collect();
    f.left_refs = refs(&l);
    f.right_refs = refs(&r);
    if !self_conflict(&l, relation) && !self_conflict(&r, relation) {
        for a in &l {
            for b in &r {
                if a.atom == b.atom {
                    f.common_pairs.push((a.anchor.clone(), b.anchor.clone()))
                } else if opp(a, b, relation) {
                    f.opposition_pairs
                        .push((a.anchor.clone(), b.anchor.clone()))
                }
            }
        }
        f.common_pairs.sort();
        f.common_pairs.dedup();
        f.opposition_pairs.sort();
        f.opposition_pairs.dedup();
    }
    f.kind = if self_conflict(&l, relation) || self_conflict(&r, relation) {
        ResultKind::Ambiguous
    } else if l.is_empty() && r.is_empty() {
        ResultKind::Unknown
    } else if r.is_empty() {
        ResultKind::LeftOnly
    } else if l.is_empty() {
        ResultKind::RightOnly
    } else if l.iter().any(|a| r.iter().any(|b| opp(a, b, relation))) {
        ResultKind::Opposition
    } else if l.iter().any(|a| r.iter().any(|b| a.atom == b.atom)) {
        ResultKind::Common
    } else {
        ResultKind::Independent
    };
    f
}
#[cfg(test)]
mod tests {
    use super::*;
    fn version(
        scope: &str,
        src: &str,
        seq: u32,
        d: char,
        clauses: &[(&str, Relation, &str, bool)],
    ) -> Version {
        Version {
            scope: scope.into(),
            source: src.into(),
            seq,
            digest: d.to_string().repeat(64),
            claims: clauses
                .iter()
                .enumerate()
                .map(|(i, (s, r, v, p))| Claim {
                    atom: Atom {
                        subject: (*s).into(),
                        relation: *r,
                        value: (*v).into(),
                        positive: *p,
                    },
                    anchor: format!("{i:064x}"),
                })
                .collect(),
        }
    }
    fn q(v: &[Version], at: u32, r: Relation) -> Finding {
        compare(v, "s", "a", "b", at, "object", r)
    }
    #[test]
    fn version_and_omission() {
        let v = vec![
            version(
                "s",
                "a",
                1,
                'a',
                &[("object", Relation::Colour, "red", true)],
            ),
            version(
                "s",
                "b",
                2,
                'b',
                &[("object", Relation::Colour, "blue", true)],
            ),
            version(
                "s",
                "b",
                3,
                'c',
                &[("object", Relation::Colour, "red", true)],
            ),
        ];
        assert_eq!(q(&v, 1, Relation::Colour).kind, ResultKind::LeftOnly);
        assert_eq!(q(&v, 2, Relation::Colour).kind, ResultKind::Opposition);
        assert_eq!(q(&v, 3, Relation::Colour).kind, ResultKind::Common);
        assert_eq!(q(&v, 0, Relation::Colour).kind, ResultKind::Unknown);
    }
    #[test]
    fn membership_and_contradiction() {
        let v = [
            version(
                "s",
                "a",
                1,
                'a',
                &[("object", Relation::Member, "clay", true)],
            ),
            version(
                "s",
                "b",
                1,
                'b',
                &[("object", Relation::Member, "wood", true)],
            ),
        ];
        assert_eq!(q(&v, 1, Relation::Member).kind, ResultKind::Independent);
        let v = [
            version(
                "s",
                "a",
                1,
                'a',
                &[("object", Relation::Member, "clay", true)],
            ),
            version(
                "s",
                "b",
                1,
                'b',
                &[("object", Relation::Member, "clay", false)],
            ),
        ];
        assert_eq!(q(&v, 1, Relation::Member).kind, ResultKind::Opposition);
    }
    #[test]
    fn internal_inconsistency_scope_invalid_version() {
        let mut v = vec![
            version(
                "s",
                "a",
                1,
                'a',
                &[
                    ("object", Relation::Colour, "red", true),
                    ("object", Relation::Colour, "blue", true),
                ],
            ),
            version(
                "s",
                "b",
                1,
                'b',
                &[("object", Relation::Colour, "red", true)],
            ),
        ];
        assert_eq!(q(&v, 1, Relation::Colour).kind, ResultKind::Ambiguous);
        v[0].scope = "foreign".into();
        assert_eq!(q(&v, 1, Relation::Colour).kind, ResultKind::OutOfScope);
        v[0].scope = "s".into();
        v[0].digest = "bad".into();
        assert_eq!(q(&v, 1, Relation::Colour).kind, ResultKind::Unverified);
    }
}
