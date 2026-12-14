//! Shared verification contract for a developer task.
//!
//! The trusted host constructs the plan before execution, and records the
//! observed checkout and each check's outcome. This module never opens a
//! repository, starts a program, grants permission, or verifies a signature.

use std::collections::{BTreeMap, BTreeSet};

/// A full, lowercase Git object ID resolved by the host. A branch, abbreviated
/// SHA, and Git's all-zero sentinel are not object IDs. The host must still
/// check object type and ancestry; lexical validation does not prove either.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Revision(String);

impl Revision {
    pub fn parse(hex: &str) -> Option<Self> {
        (matches!(hex.len(), 40 | 64)
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            && hex.bytes().any(|b| b != b'0'))
        .then(|| Self(hex.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Opaque host-issued labels, never interpreted as paths, refs or commands.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkspacePlan {
    repository: String,
    isolation: String,
    base: Revision,
}

impl WorkspacePlan {
    pub fn new(repository: &str, isolation: &str, base: Revision) -> Result<Self, PlanError> {
        if !label(repository) || !label(isolation) {
            return Err(PlanError::InvalidLabel);
        }
        Ok(Self {
            repository: repository.into(),
            isolation: isolation.into(),
            base,
        })
    }

    pub fn repository(&self) -> &str {
        &self.repository
    }

    pub fn isolation(&self) -> &str {
        &self.isolation
    }

    pub fn base(&self) -> &Revision {
        &self.base
    }

    /// Check that the isolated checkout was created at the originally resolved
    /// base; never resolve the branch again after the host's approval.
    pub fn matches_initial_checkout(&self, observed: &Checkout) -> bool {
        self.matches(observed, &self.base)
    }

    fn matches(&self, observed: &Checkout, expected: &Revision) -> bool {
        observed.clean
            && observed.repository == self.repository
            && observed.isolation == self.isolation
            && observed.revision == *expected
    }
}

/// A host observation of a checkout. `clean` must cover tracked and untracked
/// inputs to the recipe. A host should use an immutable or exclusive view
/// during the check: two observations cannot detect an intervening edit/revert.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Checkout {
    pub repository: String,
    pub isolation: String,
    pub revision: Revision,
    pub clean: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PlanError {
    InvalidLabel,
    AlgorithmMismatch,
    /// No mandatory check, or more than 64 declarations.
    CheckCount,
    DuplicateCheck(String),
}

/// Distinguish an observed success from lack of evidence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CheckStatus {
    Passed,
    Failed,
    Skipped,
    Inconclusive,
}

/// Outcome of an attempt with observations taken around the actual check.
/// Only the trusted host may supply this, not a model or a tool's prose.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CheckEvidence {
    pub attempt: String,
    pub check: String,
    pub before: Checkout,
    pub after: Checkout,
    pub status: CheckStatus,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Verification {
    Passed,
    Failed { checks: Vec<String> },
    Incomplete { checks: Vec<String> },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EvidenceError {
    TooManyReceipts,
    WrongAttempt,
    UnknownCheck,
    DuplicateCheck,
    CheckoutMismatch,
}

/// Verification is for one result commit, not for the moving worktree HEAD.
/// The attempt label must be unique; check labels identify versioned recipes.
/// For example, `rust-test:v1` is distinct from `rust-test:v2`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerificationPlan {
    workspace: WorkspacePlan,
    result: Revision,
    attempt: String,
    required: BTreeSet<String>,
    optional: BTreeSet<String>,
}

impl VerificationPlan {
    pub fn new(
        workspace: WorkspacePlan,
        result: Revision,
        attempt: &str,
        required: &[&str],
        optional: &[&str],
    ) -> Result<Self, PlanError> {
        if !label(attempt) {
            return Err(PlanError::InvalidLabel);
        }
        if workspace.base.0.len() != result.0.len() {
            return Err(PlanError::AlgorithmMismatch);
        }
        if required.is_empty() || required.len().saturating_add(optional.len()) > 64 {
            return Err(PlanError::CheckCount);
        }
        let mut seen = BTreeSet::new();
        let mut collect = |names: &[&str]| -> Result<BTreeSet<String>, PlanError> {
            names
                .iter()
                .map(|&name| {
                    if !label(name) {
                        return Err(PlanError::InvalidLabel);
                    }
                    if !seen.insert(name.to_owned()) {
                        return Err(PlanError::DuplicateCheck(name.into()));
                    }
                    Ok(name.into())
                })
                .collect()
        };
        let required = collect(required)?;
        let optional = collect(optional)?;
        Ok(Self {
            workspace,
            result,
            attempt: attempt.into(),
            required,
            optional,
        })
    }

    /// No check is repeated or executed here. A skipped/inconclusive mandatory
    /// check is incomplete; any observed failure remains a failure, even for
    /// an optional check. Unknown or recycled evidence is rejected.
    pub fn assess(&self, evidence: &[CheckEvidence]) -> Result<Verification, EvidenceError> {
        if evidence.len() > self.required.len() + self.optional.len() {
            return Err(EvidenceError::TooManyReceipts);
        }
        let mut observed = BTreeMap::new();
        for receipt in evidence {
            if receipt.attempt != self.attempt {
                return Err(EvidenceError::WrongAttempt);
            }
            if !self.required.contains(&receipt.check) && !self.optional.contains(&receipt.check) {
                return Err(EvidenceError::UnknownCheck);
            }
            if !self.workspace.matches(&receipt.before, &self.result)
                || !self.workspace.matches(&receipt.after, &self.result)
            {
                return Err(EvidenceError::CheckoutMismatch);
            }
            if observed.insert(&receipt.check, receipt.status).is_some() {
                return Err(EvidenceError::DuplicateCheck);
            }
        }
        let failed: Vec<_> = observed
            .iter()
            .filter(|&(_, status)| *status == CheckStatus::Failed)
            .map(|(&name, _)| name.clone())
            .collect();
        if !failed.is_empty() {
            return Ok(Verification::Failed { checks: failed });
        }
        let missing: Vec<_> = self
            .required
            .iter()
            .filter(|name| observed.get(name) != Some(&CheckStatus::Passed))
            .cloned()
            .collect();
        Ok(if missing.is_empty() {
            Verification::Passed
        } else {
            Verification::Incomplete { checks: missing }
        })
    }
}

fn label(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oid(c: char) -> Revision {
        Revision::parse(&c.to_string().repeat(40)).unwrap()
    }

    fn workspace() -> WorkspacePlan {
        WorkspacePlan::new("repo", "isolated-7", oid('a')).unwrap()
    }

    fn plan() -> VerificationPlan {
        VerificationPlan::new(
            workspace(),
            oid('b'),
            "attempt-8",
            &["test:v1"],
            &["lint:v2"],
        )
        .unwrap()
    }

    fn checkout(revision: Revision) -> Checkout {
        Checkout {
            repository: "repo".into(),
            isolation: "isolated-7".into(),
            revision,
            clean: true,
        }
    }

    fn receipt(check: &str, status: CheckStatus) -> CheckEvidence {
        CheckEvidence {
            attempt: "attempt-8".into(),
            check: check.into(),
            before: checkout(oid('b')),
            after: checkout(oid('b')),
            status,
        }
    }

    #[test]
    fn only_a_full_object_id_and_matching_base_pin_are_admitted() {
        for bad in [
            "origin/main",
            "abc",
            &"0".repeat(40),
            &"A".repeat(40),
            &"g".repeat(40),
        ] {
            assert!(Revision::parse(bad).is_none());
        }
        assert!(Revision::parse(&"1".repeat(64)).is_some());
        assert_eq!(workspace().base().as_str(), "a".repeat(40));
        assert!(workspace().matches_initial_checkout(&checkout(oid('a'))));
        assert!(!workspace().matches_initial_checkout(&checkout(oid('b'))));
        let mut not_exclusive = checkout(oid('a'));
        not_exclusive.isolation = "isolated-9".into();
        assert!(!workspace().matches_initial_checkout(&not_exclusive));
        assert!(WorkspacePlan::new("../repo", "isolation", oid('a')).is_err());
    }

    #[test]
    fn missing_skipped_or_inconclusive_mandatory_checks_do_not_pass() {
        let expected = Ok(Verification::Incomplete {
            checks: vec!["test:v1".into()],
        });
        assert_eq!(plan().assess(&[]), expected);
        for status in [CheckStatus::Skipped, CheckStatus::Inconclusive] {
            assert_eq!(plan().assess(&[receipt("test:v1", status)]), expected);
        }
        assert_eq!(
            plan().assess(&[receipt("test:v1", CheckStatus::Passed)]),
            Ok(Verification::Passed)
        );
        assert_eq!(
            plan().assess(&[
                receipt("test:v1", CheckStatus::Passed),
                receipt("lint:v2", CheckStatus::Failed)
            ]),
            Ok(Verification::Failed {
                checks: vec!["lint:v2".into()]
            })
        );
    }

    #[test]
    fn do_not_relabel_checks_from_other_attempts_or_dirty_checkouts() {
        let valid = receipt("test:v1", CheckStatus::Passed);
        assert_eq!(
            plan().assess(&[valid.clone(), valid.clone()]),
            Err(EvidenceError::DuplicateCheck)
        );
        let mut edited = valid.clone();
        edited.after.revision = oid('c');
        assert_eq!(
            plan().assess(&[edited]),
            Err(EvidenceError::CheckoutMismatch)
        );
        let mut dirty = valid.clone();
        dirty.before.clean = false;
        assert_eq!(
            plan().assess(&[dirty]),
            Err(EvidenceError::CheckoutMismatch)
        );
        let mut wrong_repo = valid.clone();
        wrong_repo.after.repository = "other".into();
        assert_eq!(
            plan().assess(&[wrong_repo]),
            Err(EvidenceError::CheckoutMismatch)
        );
        let mut recycled = valid.clone();
        recycled.attempt = "attempt-9".into();
        assert_eq!(plan().assess(&[recycled]), Err(EvidenceError::WrongAttempt));
        let mut recipe = valid;
        recipe.check = "test:v0".into();
        assert_eq!(plan().assess(&[recipe]), Err(EvidenceError::UnknownCheck));
    }

    #[test]
    fn configuration_requires_unambiguous_and_nonempty_mandatory_checks() {
        assert_eq!(
            VerificationPlan::new(workspace(), oid('b'), "a", &["x"], &["x"]),
            Err(PlanError::DuplicateCheck("x".into()))
        );
        assert_eq!(
            VerificationPlan::new(workspace(), oid('b'), "a", &[], &["x"]),
            Err(PlanError::CheckCount)
        );
        let long = Revision::parse(&"1".repeat(64)).unwrap();
        assert_eq!(
            VerificationPlan::new(workspace(), long, "a", &["x"], &[]),
            Err(PlanError::AlgorithmMismatch)
        );
    }
}
