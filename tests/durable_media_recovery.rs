//! Disposable qualification of a deliberately small media admission protocol.
//! Not an Atelier adapter, and not a production ACL or lease implementation.
#![cfg(all(unix, feature = "harness-recovery"))]
use async_trait::async_trait;
use sha2::{Digest, Sha256};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    fs,
    io::Read,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process,
    rc::Rc,
    time::{SystemTime, UNIX_EPOCH},
};
use this::{
    durabilite::{ResultatEcriture, ecrire_durable},
    durable_harness::FileRecoveryStore,
};
use this_harness::{
    Cancel, Code, Delta, Failure, Finish, Harness, ImagePart, ImageSource, Limits, Message,
    Outcome, Reply, Request, Stop, ToolCall, ToolSpec, Toolbox, Transport,
    durable::{Phase, Recovery, RecoveryKey},
};

const PER_IMAGE: usize = 5 * 1024 * 1024;
type Current = Rc<RefCell<BTreeMap<(String, String, String, String), u64>>>;

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn authority_key(k: &RecoveryKey, id: &str) -> (String, String, String, String) {
    (
        k.principal.clone(),
        k.scope.clone(),
        k.conversation.clone(),
        id.into(),
    )
}

/// IDs handed to the Harness are application refs, never a path/capability.
/// The authority and expected revisions come from the trusted host.
struct ExactMedia {
    path: PathBuf,
    key: RecoveryKey,
    current: Current,
    admitted: BTreeMap<String, u64>,
    delivered: Rc<Cell<usize>>,
}

impl ExactMedia {
    fn verify(&self, image: &ImagePart) -> Result<(), ()> {
        let ImageSource::Ref(id) = &image.source else {
            return Err(());
        };
        if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(());
        }
        let rev = self.admitted.get(id).ok_or(())?;
        if self.current.borrow().get(&authority_key(&self.key, id)) != Some(rev) {
            return Err(());
        }
        let path = self.path.join(id);
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path)
            .map_err(|_| ())?;
        let before = file.metadata().map_err(|_| ())?;
        if !before.is_file() || before.len() > PER_IMAGE as u64 {
            return Err(());
        }
        let mut bytes = Vec::new();
        file.take(PER_IMAGE as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| ())?;
        if bytes.len() as u64 != before.len() || digest(&bytes) != *id {
            return Err(());
        }
        // Fingerprint verified, but a revocation during I/O still blocks.
        if self.current.borrow().get(&authority_key(&self.key, id)) != Some(rev) {
            return Err(());
        }
        Ok(())
    }
}

#[async_trait(?Send)]
impl Transport for ExactMedia {
    async fn stream(&self, req: &Request, cancel: &Cancel, _: Delta) -> Result<Reply, Failure> {
        if cancel.is_cancelled() {
            return Err(Failure::new(Code::Aborted, "cancelled"));
        }
        let thread = req.thread();
        let [Message::User { images, .. }] = thread.as_slice() else {
            return Err(Failure::new(Code::Provider, "outside fixture"));
        };
        if images.len() != 2 || images.iter().any(|part| self.verify(part).is_err()) {
            return Err(Failure::new(
                Code::Provider,
                "required media authorization or bytes absent",
            ));
        }
        self.delivered.set(self.delivered.get() + 1);
        Ok(Reply {
            text: "verified both references".into(),
            calls: vec![],
            finish: Finish::Stop,
            served: None,
            usage: None,
        })
    }
}

struct NoTools;
#[async_trait(?Send)]
impl Toolbox for NoTools {
    fn specs(&self) -> Vec<ToolSpec> {
        Vec::new()
    }
    async fn call(&self, _: &ToolCall) -> Outcome {
        panic!("no tool transport")
    }
}

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let p = std::env::temp_dir().join(format!("this-recovery-media-{}-{stamp}", process::id()));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn prepare(
    dir: &Path,
    key: &RecoveryKey,
    current: Current,
    ids: &[String],
    delivered: Rc<Cell<usize>>,
) -> Harness {
    Harness::new(
        "",
        Limits::default(),
        Rc::new(ExactMedia {
            path: dir.into(),
            key: key.clone(),
            current,
            admitted: ids.iter().map(|id| (id.clone(), 1)).collect(),
            delivered,
        }),
        Rc::new(NoTools),
        |_| {},
    )
}

async fn reopen_and_try(
    dir: &Path,
    key: &RecoveryKey,
    ids: &[String],
    current: Current,
    expected: bool,
) {
    let store = FileRecoveryStore::open(dir).unwrap();
    let no_delivery = Rc::new(Cell::new(0));
    let h = prepare(dir, key, current, ids, no_delivery.clone());
    let mut recovery = Recovery::open(&store, key).await.unwrap();
    let restored = recovery.pending();
    assert_eq!(restored[0].images.len(), 2);
    assert_eq!(
        restored[0]
            .images
            .iter()
            .map(|img| img.source.clone())
            .collect::<Vec<_>>(),
        ids.iter()
            .map(|id| ImageSource::Ref(id.clone()))
            .collect::<Vec<_>>(),
    );
    recovery.restore(&h).unwrap();
    recovery.admit("new-turn".into(), &h).await.unwrap();
    let stop = h.resume().await.unwrap();
    if expected {
        assert_eq!(stop, Stop::Done);
        assert_eq!(no_delivery.get(), 1);
    } else {
        assert!(matches!(stop, Stop::Failed(_)), "{stop:?}");
        assert_eq!(no_delivery.get(), 0);
    }
    // A media-resolution proof alone is not a terminal publication or
    // external-effect receipt. In both paths retain the original checkpoint.
    let reopened = Recovery::open(&store, key).await.unwrap();
    assert!(matches!(reopened.phase(), Phase::InFlight { .. }));
    assert_eq!(reopened.pending()[0].images.len(), 2);
}

fn key() -> RecoveryKey {
    RecoveryKey {
        principal: "owner".into(),
        scope: "workspace".into(),
        conversation: "one".into(),
    }
}

#[tokio::test]
async fn publish_media_child() {
    let Some(dir) = std::env::var_os("THIS_MEDIA_RECOVERY_FIXTURE").map(PathBuf::from) else {
        return;
    };
    let key = key();
    let mut ids = Vec::new();
    for byte in [17, 93] {
        let bytes = vec![byte; 4 * 1024 * 1024];
        let id = digest(&bytes);
        assert_eq!(
            ecrire_durable(&dir.join(&id), &bytes),
            ResultatEcriture::PublicationDurable
        );
        ids.push(id);
    }
    let old_harness = prepare(&dir, &key, Rc::default(), &ids, Rc::default());
    let refs = ids
        .iter()
        .map(|id| ImagePart::new("image/png", ImageSource::Ref(id.clone())))
        .collect();
    old_harness.handle().enqueue_with_images("two media", refs);
    let store = FileRecoveryStore::open(&dir).unwrap();
    let recovery = Recovery::initialize(&store, key, &old_harness)
        .await
        .unwrap();
    assert_eq!(recovery.pending().len(), 1);
    // Exit without destructors or a shutdown flush. The parent obtains the
    // IDs from the actual persisted queue, not a side-channel fixture file.
    process::exit(89);
}

#[tokio::test]
async fn two_referenced_media_survive_reopen_and_must_pass_current_scope_and_integrity() {
    assert!(2 * (4usize * 1024 * 1024).div_ceil(3) * 4 > 8 * 1024 * 1024);
    for case in [
        "valid",
        "missing",
        "inaccessible",
        "corrupt",
        "revoked",
        "foreign",
    ] {
        let temp = Temp::new();
        let dir = &temp.0;
        let key = key();
        let child = process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "publish_media_child"])
            .env("THIS_MEDIA_RECOVERY_FIXTURE", dir)
            .status()
            .unwrap();
        assert_eq!(child.code(), Some(89));
        let store = FileRecoveryStore::open(dir).unwrap();
        let reopened = Recovery::open(&store, &key).await.unwrap();
        let ids = reopened.pending()[0]
            .images
            .iter()
            .map(|p| match &p.source {
                ImageSource::Ref(id) => id.clone(),
                _ => panic!("must be a persisted opaque reference"),
            })
            .collect::<Vec<_>>();
        let current: Current = Rc::default();
        for id in &ids {
            // Application authority simulated independently from checkpoint
            // pointers, which cannot themselves grant access to raw bytes.
            current.borrow_mut().insert(authority_key(&key, id), 1);
        }
        let net = fs::read_dir(dir.join("harness-recovery-v1"))
            .unwrap()
            .map(|e| e.unwrap())
            .filter(|e| e.path().extension().is_some_and(|s| s == "json"))
            .map(|e| e.metadata().unwrap().len())
            .sum::<u64>();
        eprintln!("{case}: checkpoint {net} bytes");
        assert!(
            net < 2048,
            "one opaque reference checkpoint was {net} bytes"
        );
        match case {
            "missing" => fs::remove_file(dir.join(&ids[0])).unwrap(),
            "inaccessible" => {
                fs::remove_file(dir.join(&ids[0])).unwrap();
                std::os::unix::fs::symlink(dir.join(&ids[1]), dir.join(&ids[0])).unwrap();
            }
            "corrupt" => fs::write(dir.join(&ids[0]), vec![40; 4 * 1024 * 1024]).unwrap(),
            "revoked" => {
                current.borrow_mut().insert(authority_key(&key, &ids[0]), 2);
            }
            "foreign" => {
                current.borrow_mut().remove(&authority_key(&key, &ids[0]));
                let mut other = key.clone();
                other.scope = "second".into();
                current
                    .borrow_mut()
                    .insert(authority_key(&other, &ids[0]), 1);
            }
            _ => {}
        }
        reopen_and_try(dir, &key, &ids, current, case == "valid").await;
    }
}
