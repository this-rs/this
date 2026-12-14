//! Native, opt-in adapter example. No change to a repository, host policy,
//! approvals, or application defaults. Run only on a trusted isolated checkout.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::{
        ffi::OsStr,
        fs,
        path::{Path, PathBuf},
        process::{Command, ExitCode, Output, Stdio},
    };

    use this_exec::verification::{
        CheckEvidence, CheckStatus, Checkout, Revision, Verification, VerificationPlan,
        WorkspacePlan,
    };

    const CHECK: &str = "git-diff-check:v1";

    fn git(cwd: &Path) -> Command {
        let mut command = Command::new("git");
        // Repository selection and diff behavior must not come from inherited
        // Git overrides. The caller still owns the executable and local config.
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("GIT_") {
                command.env_remove(key);
            }
        }
        command
            .current_dir(cwd)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .args(["-c", "core.fsmonitor=false"])
            .stdin(Stdio::null());
        command
    }

    fn queried(cwd: &Path, args: &[&str]) -> Result<String, &'static str> {
        let Output { status, stdout, .. } = git(cwd)
            .args(args)
            .output()
            .map_err(|_| "git unavailable")?;
        if !status.success() {
            return Err("could not observe checkout");
        }
        String::from_utf8(stdout)
            .map(|s| s.trim_end_matches(['\r', '\n']).to_owned())
            .map_err(|_| "checkout metadata is not UTF-8")
    }

    fn identity(checkout: &Path) -> Result<(PathBuf, PathBuf), &'static str> {
        let common = queried(
            checkout,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )?;
        let root = queried(checkout, &["rev-parse", "--show-toplevel"])?;
        let canonical =
            |p: &str| fs::canonicalize(p).map_err(|_| "checkout path cannot be resolved");
        Ok((canonical(&common)?, canonical(&root)?))
    }

    fn observe(dir: &Path, placement: &WorkspacePlan) -> Result<Checkout, &'static str> {
        let head = queried(dir, &["rev-parse", "--verify", "HEAD^{commit}"])?;
        let revision = Revision::parse(&head).ok_or("HEAD is not a full commit ID")?;
        let clean = queried(dir, &["status", "--porcelain", "--untracked-files=all"])?.is_empty();
        Ok(Checkout {
            repository: placement.repository().into(),
            isolation: placement.isolation().into(),
            revision,
            clean,
        })
    }

    fn check_objects(common: &Path, base: &Revision, result: &Revision) -> CheckStatus {
        let Ok(exit) = git(common)
            .arg("--git-dir")
            .arg(common)
            .arg("-c")
            .arg("core.bare=true")
            .arg("-c")
            .arg(if cfg!(windows) {
                "core.attributesFile=NUL"
            } else {
                "core.attributesFile=/dev/null"
            })
            .arg(format!("--attr-source={}", result.as_str()))
            .args([
                "diff",
                "--check",
                "--no-ext-diff",
                "--no-textconv",
                base.as_str(),
                result.as_str(),
                "--",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
        else {
            return CheckStatus::Inconclusive;
        };
        match exit.code() {
            Some(0) => CheckStatus::Passed,
            // Git reports whitespace errors with nonzero status; reserving
            // fatal/unsupported/signal outcomes avoids claiming a test ran.
            Some(2) => CheckStatus::Failed,
            _ => CheckStatus::Inconclusive,
        }
    }

    fn verify(
        repository: &Path,
        checkout: &Path,
        base: Revision,
        result: Revision,
        attempt: &str,
        skip_required: bool,
    ) -> Result<Verification, &'static str> {
        let (common, root) = identity(repository)?;
        let task = identity(checkout)?;
        if task.0 != common
            || task.1 == root
            || task.1.starts_with(&root)
            || root.starts_with(&task.1)
        {
            return Err("not a separate linked worktree of the specified repository");
        }
        let placement = WorkspacePlan::new("local-repository", "linked-worktree", base.clone())
            .map_err(|_| "invalid placement")?;
        let plan = VerificationPlan::new(placement.clone(), result.clone(), attempt, &[CHECK], &[])
            .map_err(|_| "invalid test plan")?;
        // Host establishes actual Git ancestry before reporting the verdict.
        let ancestry = git(&task.1)
            .args([
                "merge-base",
                "--is-ancestor",
                base.as_str(),
                result.as_str(),
            ])
            .output()
            .map_err(|_| "git ancestry is unknown")?;
        if !ancestry.status.success() {
            return Err("result is not a verified descendant of the pinned base");
        }
        let before = observe(&task.1, &placement)?;
        if before.revision != result || !before.clean {
            return Err("checkout does not match the clean result commit");
        }
        let status = if skip_required {
            CheckStatus::Skipped
        } else {
            // Neither a mutable branch name nor working-copy files are passed
            // to the recipe. A host should still retain the isolated lease.
            check_objects(&common, &base, &result)
        };
        if identity(checkout)? != task {
            return Err("checkout location changed while verifying");
        }
        let after = observe(&task.1, &placement)?;
        plan.assess(&[CheckEvidence {
            attempt: attempt.into(),
            check: CHECK.into(),
            before,
            after,
            status,
        }])
        .map_err(|_| "evidence no longer matches the planned checkout")
    }

    pub fn main() -> ExitCode {
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        if !matches!(args.len(), 5 | 6)
            || (args.len() == 6 && args[5] != OsStr::new("--skip-required"))
        {
            eprintln!(
                "usage: verify_git_commit <repository> <worktree> <base> <result> <attempt> [--skip-required]"
            );
            return ExitCode::from(64);
        }
        let revision = |i: usize| args[i].to_str().and_then(Revision::parse);
        let (Some(base), Some(result), Some(attempt)) =
            (revision(2), revision(3), args[4].to_str())
        else {
            eprintln!("invalid revision or attempt");
            return ExitCode::from(64);
        };
        match verify(
            Path::new(&args[0]),
            Path::new(&args[1]),
            base,
            result,
            attempt,
            args.len() == 6,
        ) {
            Ok(Verification::Passed) => {
                println!("passed {CHECK}");
                ExitCode::SUCCESS
            }
            Ok(Verification::Failed { .. }) => {
                println!("failed {CHECK}");
                ExitCode::from(1)
            }
            Ok(Verification::Incomplete { .. }) => {
                println!("incomplete {CHECK}");
                ExitCode::from(2)
            }
            Err(reason) => {
                eprintln!("refused: {reason}");
                ExitCode::from(3)
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    native::main()
}
