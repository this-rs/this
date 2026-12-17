//! POSIX local-disk CAS for Harness recovery. Uses the same durable publication
//! primitive as Atelier's shell journal, without coupling the two namespaces.
//!
//! The application supplies its trusted, per-installation data directory and
//! authenticated RecoveryKey. Do not mount this on a network filesystem or
//! give another program write access. Never remove lock files or roll back
//! revisions while another owner may have a live admission.

use std::{
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, ErrorKind, Read},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

use async_trait::async_trait;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use this_harness::durable::{MAX_RECOVERY_BYTES, RECOVERY_FORMAT, RecoveryKey, RecoveryStore};
use this_harness::persistent_goal::{GOAL_FORMAT, GOAL_KIND};

use crate::durabilite::{ResultatEcriture, ecrire_durable};

/// Use an actual application-owned, local POSIX directory. The dedicated
/// child directory is private (0700), and its entry is made durable before a
/// checkpoint can be accepted. Windows needs a different qualified backend.
pub struct FileRecoveryStore {
    dir: PathBuf,
    namespace: Namespace,
}

#[derive(Clone, Copy)]
enum Namespace {
    Recovery,
    Goals,
}

impl FileRecoveryStore {
    pub fn open(app_data: &Path) -> io::Result<Self> {
        Self::open_namespace(app_data, Namespace::Recovery)
    }

    /// Stockage des objectifs durable, distinct du journal de reprise.
    pub fn open_goals(app_data: &Path) -> io::Result<Self> {
        Self::open_namespace(app_data, Namespace::Goals)
    }

    fn open_namespace(app_data: &Path, namespace: Namespace) -> io::Result<Self> {
        let parent = fs::metadata(app_data)?;
        if !parent.is_dir() || parent.permissions().mode() & 0o022 != 0 {
            return Err(invalid("trusted application data directory required"));
        }
        let dir = app_data.join(match namespace {
            Namespace::Recovery => "harness-recovery-v1",
            Namespace::Goals => "harness-goals-v1",
        });
        match DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
        let metadata = fs::symlink_metadata(&dir)?;
        if !metadata.is_dir() || metadata.permissions().mode() & 0o077 != 0 {
            return Err(invalid("private run recovery directory required"));
        }
        File::open(app_data)?.sync_all()?;
        Ok(Self {
            dir: dir.canonicalize()?,
            namespace,
        })
    }

    fn location(&self, key: &RecoveryKey, extension: &str) -> io::Result<PathBuf> {
        if [&key.principal, &key.scope, &key.conversation]
            .into_iter()
            .any(|value| {
                value.is_empty()
                    || value.len() > 256
                    || value.trim() != value
                    || value.chars().any(char::is_control)
            })
        {
            return Err(invalid("invalid run recovery key"));
        }
        let identity = serde_json::to_vec(key).map_err(invalid)?;
        let digest = Sha256::digest(identity);
        let stem: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        Ok(self.dir.join(format!("{stem}.{extension}")))
    }
}

#[derive(Deserialize)]
struct Header {
    format: u32,
    key: RecoveryKey,
    revision: u64,
    #[serde(default)]
    kind: Option<String>,
}

fn invalid(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, error)
}

fn header(bytes: &[u8], key: &RecoveryKey, namespace: Namespace) -> io::Result<Header> {
    let h: Header = serde_json::from_slice(bytes).map_err(invalid)?;
    let valid_kind = match namespace {
        // Shared CAS is also used by evaluation and wake ledgers. Only
        // reject our new goal format here; preserve other typed payloads.
        Namespace::Recovery => h.format == RECOVERY_FORMAT && h.kind.as_deref() != Some(GOAL_KIND),
        Namespace::Goals => h.format == GOAL_FORMAT && h.kind.as_deref() == Some(GOAL_KIND),
    };
    if !valid_kind || h.key != *key || h.revision == 0 {
        return Err(invalid("version, scope or revision of run recovery record"));
    }
    Ok(h)
}

fn read_record(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if !meta.is_file() || meta.len() > MAX_RECOVERY_BYTES as u64 => {
            return Err(invalid("invalid run recovery record"));
        }
        Ok(_) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    }
    let mut bytes = Vec::new();
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?
        .take(MAX_RECOVERY_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_RECOVERY_BYTES {
        return Err(invalid("run recovery record too large"));
    }
    Ok(Some(bytes))
}

fn lock_record(path: &Path) -> io::Result<File> {
    match fs::symlink_metadata(path) {
        Ok(meta) if !meta.is_file() => return Err(invalid("invalid run recovery lock")),
        Ok(_) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    lock.lock()?;
    Ok(lock)
}

#[async_trait(?Send)]
impl RecoveryStore for FileRecoveryStore {
    type Error = io::Error;

    async fn load(&self, key: &RecoveryKey) -> io::Result<Option<Vec<u8>>> {
        let path = self.location(key, "json")?;
        tokio::task::spawn_blocking(move || read_record(&path))
            .await
            .map_err(io::Error::other)?
    }

    async fn compare_and_swap(
        &self,
        key: &RecoveryKey,
        expected: Option<u64>,
        new_revision: u64,
        record: &[u8],
    ) -> io::Result<bool> {
        if record.len() > MAX_RECOVERY_BYTES
            || new_revision != expected.unwrap_or(0).checked_add(1).unwrap_or(0)
            || header(record, key, self.namespace)?.revision != new_revision
        {
            return Err(invalid("invalid next run recovery revision"));
        }
        let path = self.location(key, "json")?;
        let lock = self.location(key, "lock")?;
        let bytes = record.to_owned();
        let key = key.clone();
        let namespace = self.namespace;
        tokio::task::spawn_blocking(move || {
            let _guard = lock_record(&lock)?;
            let previous = read_record(&path)?;
            let revision = previous
                .as_deref()
                .map(|record| header(record, &key, namespace).map(|h| h.revision))
                .transpose()?;
            if revision != expected {
                return Ok(false);
            }
            match ecrire_durable(&path, &bytes) {
                ResultatEcriture::PublicationDurable => Ok(true),
                issue => Err(io::Error::other(format!(
                    "run recovery checkpoint not confirmed: {issue:?}"
                ))),
            }
        })
        .await
        .map_err(io::Error::other)?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        process::{self, Command},
        thread,
        time::{Duration, Instant},
    };

    use serde_json::json;

    fn recovery_fixture() -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix("this-native-recovery-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .expect("unique native recovery fixture directory")
    }

    #[test]
    fn recovery_fixture_directories_are_unique_and_private() {
        let start = std::sync::Barrier::new(8);
        let fixtures = thread::scope(|scope| {
            let workers: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        start.wait();
                        (0..8).map(|_| recovery_fixture()).collect::<Vec<_>>()
                    })
                })
                .collect();
            workers
                .into_iter()
                .flat_map(|worker| worker.join().unwrap())
                .collect::<Vec<_>>()
        });
        let paths: std::collections::BTreeSet<_> = fixtures.iter().map(|dir| dir.path()).collect();
        assert_eq!(paths.len(), 64);
        for path in paths {
            assert_eq!(fs::metadata(path).unwrap().permissions().mode() & 0o077, 0);
        }
    }

    fn key() -> RecoveryKey {
        RecoveryKey {
            principal: "owner".into(),
            scope: "../not-a-path".into(),
            conversation: "one".into(),
        }
    }

    fn record(key: &RecoveryKey, revision: u64, run: Option<&str>) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "format": RECOVERY_FORMAT,
            "key": key,
            "revision": revision,
            "phase": run.map_or_else(|| json!({"state": "idle"}), |run| json!({"state": "in_flight", "run": run})),
            "snapshot": {"version":1,"transcript":[],"pending":[]}
        })).unwrap()
    }

    async fn initialize(dir: &Path, key: &RecoveryKey) -> FileRecoveryStore {
        let store = FileRecoveryStore::open(dir).unwrap();
        assert!(
            store
                .compare_and_swap(key, None, 1, &record(key, 1, None))
                .await
                .unwrap()
        );
        store
    }

    fn wait_for_file(path: &Path) {
        let end = Instant::now() + Duration::from_secs(8);
        while !path.exists() {
            assert!(Instant::now() < end, "fixture start signal");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[tokio::test]
    async fn native_recovery_child() {
        let Some(dir) = std::env::var_os("THIS_NATIVE_RECOVERY_FIXTURE").map(PathBuf::from) else {
            return;
        };
        let role = std::env::var("THIS_NATIVE_RECOVERY_ROLE").unwrap();
        let store = FileRecoveryStore::open(&dir).unwrap();
        let key = key();
        if role == "stale" {
            let lock = store.location(&key, "lock").unwrap();
            let _guard = lock_record(&lock).unwrap();
            fs::write(dir.join("locked"), []).unwrap();
            wait_for_file(&dir.join("exit"));
            process::exit(86); // the kernel releases the lock, not Drop
        }
        fs::write(dir.join(&role), []).unwrap();
        wait_for_file(&dir.join("start"));
        let won = store
            .compare_and_swap(&key, Some(1), 2, &record(&key, 2, Some(&role)))
            .await
            .unwrap();
        if won {
            process::exit(87); // checkpoint persisted, host did not report an outcome
        }
    }

    fn child(dir: &Path, role: &str) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["native_recovery_child", "--test-threads=1"])
            .env("THIS_NATIVE_RECOVERY_FIXTURE", dir)
            .env("THIS_NATIVE_RECOVERY_ROLE", role);
        command
    }

    #[tokio::test]
    async fn competing_processes_and_actual_checkpoint_survive_no_drop() {
        let tmp = recovery_fixture();
        let key = key();
        initialize(tmp.path(), &key).await;
        let mut a = child(tmp.path(), "a").spawn().unwrap();
        let mut b = child(tmp.path(), "b").spawn().unwrap();
        wait_for_file(&tmp.path().join("a"));
        wait_for_file(&tmp.path().join("b"));
        fs::write(tmp.path().join("start"), []).unwrap();
        let mut codes = [
            a.wait().unwrap().code().unwrap(),
            b.wait().unwrap().code().unwrap(),
        ];
        codes.sort();
        assert_eq!(codes, [0, 87]);
        let store = FileRecoveryStore::open(tmp.path()).unwrap();
        let checkpoint = this_harness::durable::Recovery::open(&store, &key)
            .await
            .unwrap();
        assert_eq!(checkpoint.revision(), 2);
        assert!(
            matches!(checkpoint.phase(), this_harness::durable::Phase::InFlight { run } if ["a", "b"].contains(&run.as_str()))
        );
    }

    #[tokio::test]
    async fn owner_exit_releases_the_kernel_lock_without_resetting_revision() {
        let tmp = recovery_fixture();
        let key = key();
        let store = initialize(tmp.path(), &key).await;
        let mut previous = child(tmp.path(), "stale").spawn().unwrap();
        wait_for_file(&tmp.path().join("locked"));
        fs::write(tmp.path().join("exit"), []).unwrap();
        assert_eq!(previous.wait().unwrap().code(), Some(86));
        assert!(
            store
                .compare_and_swap(&key, Some(1), 2, &record(&key, 2, Some("next")))
                .await
                .unwrap()
        );
        assert!(
            !store
                .compare_and_swap(&key, Some(1), 2, &record(&key, 2, Some("again")))
                .await
                .unwrap()
        );
    }

    #[tokio::test]
    async fn validates_scope_revision_and_privacy_before_write() {
        let tmp = recovery_fixture();
        let key = key();
        let store = initialize(tmp.path(), &key).await;
        let mut foreign = key.clone();
        foreign.principal = "other".into();
        assert!(store.load(&foreign).await.unwrap().is_none());
        assert!(
            store
                .compare_and_swap(&foreign, None, 1, &record(&key, 1, None))
                .await
                .is_err()
        );
        assert!(
            store
                .compare_and_swap(&key, Some(1), 3, &record(&key, 3, None))
                .await
                .is_err()
        );
        let published = store.location(&key, "json").unwrap();
        fs::write(&published, b"not-json").unwrap();
        assert!(
            store
                .compare_and_swap(&key, Some(1), 2, &record(&key, 2, None))
                .await
                .is_err()
        );
        assert_eq!(fs::read(&published).unwrap(), b"not-json");
        OpenOptions::new()
            .write(true)
            .open(&published)
            .unwrap()
            .set_len(MAX_RECOVERY_BYTES as u64 + 1)
            .unwrap();
        assert!(store.load(&key).await.is_err());
        let victim = tmp.path().join("victim");
        fs::write(&victim, b"still owned by the host").unwrap();
        fs::remove_file(&published).unwrap();
        std::os::unix::fs::symlink(&victim, &published).unwrap();
        assert!(store.load(&key).await.is_err());
        assert!(
            store
                .compare_and_swap(&key, None, 1, &record(&key, 1, None))
                .await
                .is_err()
        );
        let lock = store.location(&key, "lock").unwrap();
        fs::remove_file(&lock).unwrap();
        std::os::unix::fs::symlink(&victim, &lock).unwrap();
        assert!(
            store
                .compare_and_swap(&key, None, 1, &record(&key, 1, None))
                .await
                .is_err()
        );
        assert_eq!(fs::read(victim).unwrap(), b"still owned by the host");
        fs::set_permissions(&store.dir, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(FileRecoveryStore::open(tmp.path()).is_err());
    }
}
