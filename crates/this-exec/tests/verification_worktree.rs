#![cfg(not(target_arch = "wasm32"))]

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

use this_exec::verification::{
    CheckEvidence, CheckStatus, Checkout, EvidenceError, Revision, Verification, VerificationPlan,
    WorkspacePlan,
};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("this-exec-git-{}-{nonce}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn invoke(cwd: &Path, args: &[&str]) -> std::process::Output {
    Command::new("git")
        .current_dir(cwd)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .args(args)
        .output()
        .unwrap()
}

fn git(cwd: &Path, args: &[&str]) -> String {
    let output = invoke(cwd, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn revision(cwd: &Path) -> Revision {
    Revision::parse(&git(cwd, &["rev-parse", "--verify", "HEAD^{commit}"])).unwrap()
}

fn observe(plan: &WorkspacePlan, task: &Path) -> Checkout {
    Checkout {
        repository: plan.repository().into(),
        isolation: plan.isolation().into(),
        revision: revision(task),
        clean: git(task, &["status", "--porcelain", "--untracked-files=all"]).is_empty(),
    }
}

#[test]
fn check_runs_on_a_frozen_git_worktree_and_cannot_follow_a_moving_checkout() {
    let fx = Fixture::new();
    let repo = fx.0.join("repo");
    let task = fx.0.join("task");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "--quiet"]);
    fs::write(repo.join("hello.txt"), "base\n").unwrap();
    git(&repo, &["add", "hello.txt"]);
    git(&repo, &["commit", "--quiet", "-m", "base"]);
    let pin = WorkspacePlan::new("fixture-repo", "fixture-lease", revision(&repo)).unwrap();

    // The branch changed before execution, but approval applies to the SHA shown.
    fs::write(repo.join("hello.txt"), "new main\n").unwrap();
    git(&repo, &["commit", "-qam", "move HEAD"]);
    let moving_tip = revision(&repo);
    git(
        &repo,
        &[
            "worktree",
            "add",
            "--detach",
            task.to_str().unwrap(),
            pin.base().as_str(),
        ],
    );
    assert_ne!(moving_tip, revision(&task));
    assert!(pin.matches_initial_checkout(&observe(&pin, &task)));
    fs::write(task.join("hello.txt"), "verified task\n").unwrap();
    git(&task, &["commit", "-qam", "task result"]);
    let plan = VerificationPlan::new(
        pin.clone(),
        revision(&task),
        "attempt-1",
        &["git-diff-check:v1"],
        &[],
    )
    .unwrap();

    let before = observe(&pin, &task);
    let status = if invoke(&task, &["diff", "--check", pin.base().as_str(), "HEAD"])
        .status
        .success()
    {
        CheckStatus::Passed
    } else {
        CheckStatus::Failed
    };
    let mut receipt = CheckEvidence {
        attempt: "attempt-1".into(),
        check: "git-diff-check:v1".into(),
        before,
        after: observe(&pin, &task),
        status,
    };
    assert_eq!(plan.assess(&[receipt.clone()]), Ok(Verification::Passed));
    fs::write(task.join("extra.txt"), "not part of verified commit").unwrap();
    receipt.after = observe(&pin, &task);
    assert_eq!(
        plan.assess(&[receipt]),
        Err(EvidenceError::CheckoutMismatch)
    );
    assert_eq!(moving_tip, revision(&repo));
    assert_eq!(
        fs::read_to_string(repo.join("hello.txt")).unwrap(),
        "new main\n"
    );
}
