//! Durable-context host adapter over this-harness's existing authenticated
//! RecoveryKey / RecoveryStore atomic CAS. No new store or external actions.
//! The caller owns an authenticated RecoveryKey and an Obrain worker which
//! persists the immutable archive projection, then rereads the selector.
use super::context_archive::{self, DurableSession, Head, Resume, StagedDelta};
use super::*;
use this_harness::durable::{RecoveryKey, RecoveryStore};
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Envelope {
    format: u32,
    key: RecoveryKey,
    revision: u64,
    head: Head,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContextError {
    Invalid(String),
    Conflict,
    UnknownCommit,
    Store,
}
type CResult<T> = std::result::Result<T, ContextError>;
fn bad(e: String) -> ContextError {
    ContextError::Invalid(e)
}
fn scope(key: &RecoveryKey) -> CResult<String> {
    // Scope identity includes principal, scope AND conversation rather than
    // trusting a raw persona string supplied by the page/model.
    if [&key.principal, &key.scope, &key.conversation]
        .iter()
        .any(|s| {
            s.is_empty()
                || s.len() > 256
                || s.trim() != s.as_str()
                || s.chars().any(char::is_control)
        })
    {
        return Err(bad("RecoveryKey invalide".into()));
    }
    hash(&("elun-context-scope/v1", key)).map_err(bad)
}
fn head_key(key: &RecoveryKey) -> CResult<RecoveryKey> {
    Ok(RecoveryKey {
        principal: key.principal.clone(),
        scope: key.scope.clone(),
        conversation: format!("context-head/{}", scope(key)?),
    })
}
fn decode(bytes: &[u8], key: &RecoveryKey, scope: &str) -> CResult<Envelope> {
    if bytes.len() > 8192 {
        return Err(bad("head hors budget".into()));
    }
    let env: Envelope = serde_json::from_slice(bytes).map_err(|e| bad(e.to_string()))?;
    if env.format != 1
        || &env.key != key
        || env.head.scope != scope
        || env.head.schema != "elun-resume-v1"
    {
        return Err(bad("head hors scope/version".into()));
    }
    Ok(env)
}
async fn load<S: RecoveryStore>(
    store: &S,
    key: &RecoveryKey,
    scope: &str,
) -> CResult<Option<Envelope>> {
    store
        .load(key)
        .await
        .map_err(|_| ContextError::Store)?
        .map(|b| decode(&b, key, scope))
        .transpose()
}
/// A host may only report success for exactly this candidate revision.
async fn cas<S: RecoveryStore>(
    store: &S,
    key: &RecoveryKey,
    expected: Option<&Envelope>,
    candidate: &Envelope,
) -> CResult<()> {
    let observed = load(store, key, &candidate.head.scope).await?;
    if observed.as_ref() == Some(candidate) {
        return Ok(());
    }
    if observed.as_ref() != expected {
        return Err(ContextError::Conflict);
    }
    let bytes = serde_json::to_vec(candidate).map_err(|e| bad(e.to_string()))?;
    let result = store
        .compare_and_swap(
            key,
            expected.map(|e| e.revision),
            candidate.revision,
            &bytes,
        )
        .await;
    // Even successful CAS is reread. Ambiguous writes are reconciled, not
    // retried. A different head requires reopen, not local rollback.
    let actual = load(store, key, &candidate.head.scope)
        .await
        .map_err(|_| ContextError::UnknownCommit)?;
    if actual.as_ref() == Some(candidate) {
        return Ok(());
    }
    match result {
        Ok(false) => Err(ContextError::Conflict),
        _ => Err(ContextError::UnknownCommit),
    }
}
/// Host-owned session. No API accepts a user-supplied "authorized" flag or
/// a raw trusted head; the expected head is read from existing RecoveryStore.
pub struct ContextSession {
    session: DurableSession,
    key: RecoveryKey,
    identity_scope: String,
    published: Option<Envelope>,
    pending: Option<StagedDelta>,
}
impl ContextSession {
    /// Verifies old journal with original cap and semantics. Caller retains
    /// legacy data unchanged until migration projection is published.
    pub fn migrate_old(
        legacy: &Value,
        authenticated_key: RecoveryKey,
        epoch: u64,
    ) -> CResult<Self> {
        let identity_scope = scope(&authenticated_key)?;
        let key = head_key(&authenticated_key)?;
        let records: Vec<Record> =
            serde_json::from_value(legacy.clone()).map_err(|e| bad(e.to_string()))?;
        let session = DurableSession::migrate(&records, &identity_scope, epoch).map_err(bad)?;
        Ok(Self {
            session,
            key,
            identity_scope,
            published: None,
            pending: None,
        })
    }
    /// Actual current head is loaded from authenticated existing store; a
    /// fresh process supplies immutable Obrain archive records, not a local
    ///Storage cache pretending to be the durable head.
    pub async fn reopen<S: RecoveryStore>(
        store: &S,
        authenticated_key: RecoveryKey,
        archive: &Value,
    ) -> CResult<Self> {
        let identity_scope = scope(&authenticated_key)?;
        let key = head_key(&authenticated_key)?;
        let published = load(store, &key, &identity_scope)
            .await?
            .ok_or_else(|| bad("aucun head durable".into()))?;
        let records: Vec<Record> =
            serde_json::from_value(archive.clone()).map_err(|e| bad(e.to_string()))?;
        let session = DurableSession::reopen(&records, &published.head).map_err(bad)?;
        Ok(Self {
            session,
            key,
            identity_scope,
            published: Some(published),
            pending: None,
        })
    }
    pub fn head(&self) -> Value {
        json!(self.session.head())
    }
    pub fn migration_projection(&self) -> CResult<Value> {
        if self.published.is_some() {
            return Err(bad("migration déjà publiée".into()));
        }
        Ok(self.session.projection())
    }
    pub fn selector(&self, subject: &str) -> CResult<Value> {
        Ok(json!(self.session.capsule(subject).map_err(bad)?))
    }
    /// After Obrain persisted the archive and read it back through its actual
    /// scoped graph, authenticate the head by CAS from absence exactly once.
    pub async fn publish_migration<S: RecoveryStore>(
        &mut self,
        store: &S,
        actual_projection: &Value,
        actual_readback: &Value,
    ) -> CResult<Value> {
        if self.published.is_some() {
            return Err(bad("migration déjà publiée".into()));
        }
        // One-time migration requires full Obrain archive readback. Later
        // turns revalidate only the staged delta and sealed relevant capsule.
        if actual_projection != &self.session.projection() {
            return Err(bad("migration Obrain incomplète".into()));
        }
        let readback: Resume =
            serde_json::from_value(actual_readback.clone()).map_err(|e| bad(e.to_string()))?;
        context_archive::admit(self.session.head(), &readback).map_err(bad)?;
        // A full migration readback is verified above, plus the scoped capsule.
        // Host must already have received the durable archive acknowledgment.
        let candidate = Envelope {
            format: 1,
            key: self.key.clone(),
            revision: 0,
            head: self.session.head().clone(),
        };
        cas(store, &self.key, None, &candidate).await?;
        self.published = Some(candidate);
        Ok(json!({"head":self.session.head(),"revision":0,"status":"committed"}))
    }
    /// Pure native proposal; does not mutate published head or call a tool.
    pub fn stage(&mut self, text: &str, actual_readback: &Value) -> CResult<Value> {
        if self.published.is_none() || self.pending.is_some() {
            return Err(bad("head non publié ou transaction en attente".into()));
        }
        let capsule: Resume =
            serde_json::from_value(actual_readback.clone()).map_err(|e| bad(e.to_string()))?;
        let delta = self.session.stage_turn(text, &capsule).map_err(bad)?;
        let value = json!(delta);
        self.pending = Some(delta);
        Ok(value)
    }

    /// The canonical head must still be the one this host session published
    /// or reopened. No capsule can supply its own trusted head.
    async fn current_read_head<S: RecoveryStore>(&self, store: &S) -> CResult<Envelope> {
        if self.pending.is_some() {
            return Err(bad("transaction conversationnelle en attente".into()));
        }
        let expected = self
            .published
            .as_ref()
            .ok_or_else(|| bad("head non publié".into()))?;
        if &expected.head != self.session.head() {
            return Err(ContextError::Conflict);
        }
        let observed = load(store, &self.key, &self.identity_scope).await?;
        if observed.as_ref() != Some(expected) {
            return Err(ContextError::Conflict);
        }
        Ok(expected.clone())
    }

    /// Prepare a bounded read-only source proof for the explicit multi-goal
    /// producer. The derived read index is not a new published archive head.
    /// No tool grant or conversation mutation follows from this operation.
    pub async fn prepare_act_read<S: RecoveryStore>(
        &self,
        store: &S,
        raw: &str,
    ) -> CResult<Vec<u8>> {
        let expected = self.current_read_head(store).await?;
        let bytes = self
            .session
            .prepare_act_read(&expected.head, raw)
            .map_err(bad)?;
        if self.current_read_head(store).await? != expected {
            return Err(ContextError::Conflict);
        }
        Ok(bytes)
    }

    /// Validate persisted proof bytes against the current host-authenticated
    /// CAS head, not a head supplied by the proof. This returns a qualified
    /// producer proposal only, not a selected global dialogue or an Accord.
    pub async fn qualify_act_read<S: RecoveryStore>(
        &self,
        store: &S,
        raw: &str,
        bytes: &[u8],
    ) -> CResult<Value> {
        let expected = self.current_read_head(store).await?;
        let receipt = self
            .session
            .qualify_act_read(&expected.head, raw, bytes)
            .map_err(bad)?;
        if self.current_read_head(store).await? != expected {
            return Err(ContextError::Conflict);
        }
        Ok(
            json!({"status":"read_only_qualified","source_head":expected.head,
            "source_revision":expected.revision,"receipt":receipt,"authority":false}),
        )
    }
    /// Native returns committed text only after real archive re-read validates
    /// all staged records and the existing CAS port publishes exact next head.
    pub async fn publish_staged<S: RecoveryStore>(
        &mut self,
        store: &S,
        actual_readback: &Value,
    ) -> CResult<Value> {
        let pending = self
            .pending
            .as_ref()
            .ok_or_else(|| bad("aucune transaction".into()))?;
        let previous = self
            .published
            .as_ref()
            .ok_or_else(|| bad("head absent".into()))?;
        if pending.expected != previous.head
            || pending.next.scope != self.identity_scope
            || pending.next.context_epoch != previous.head.context_epoch
        {
            return Err(bad("delta hors scope/head".into()));
        }
        let readback: Resume =
            serde_json::from_value(actual_readback.clone()).map_err(|e| bad(e.to_string()))?;
        let selected = context_archive::admit(&pending.next, &readback).map_err(bad)?;
        if pending
            .records
            .iter()
            .any(|r| !selected.iter().any(|x| x == r))
        {
            return Err(bad("relecture incomplète du delta".into()));
        }
        let revision = previous
            .revision
            .checked_add(1)
            .ok_or_else(|| bad("révision saturée".into()))?;
        let candidate = Envelope {
            format: 1,
            key: self.key.clone(),
            revision,
            head: pending.next.clone(),
        };
        cas(store, &self.key, Some(previous), &candidate).await?;
        let ack = self
            .session
            .acknowledge(&pending.token, &readback, &candidate.head)
            .map_err(bad)?;
        let receipt = pending.receipt.clone();
        self.published = Some(candidate);
        self.pending = None;
        Ok(json!({"commit":ack,"revision":revision,"receipt":receipt,"status":"committed"}))
    }
    /// Cancel only if a fresh authenticated store read proves that the previous
    /// head is still canonical. Unknown/advanced durable state must be reopened.
    pub async fn cancel_if_unpublished<S: RecoveryStore>(&mut self, store: &S) -> CResult<()> {
        let pending = self
            .pending
            .as_ref()
            .ok_or_else(|| bad("aucune transaction".into()))?;
        let actual = load(store, &self.key, &self.identity_scope)
            .await
            .map_err(|_| ContextError::UnknownCommit)?;
        if actual.as_ref() != self.published.as_ref() {
            return Err(ContextError::Conflict);
        }
        self.session.rollback(&pending.token).map_err(bad)?;
        self.pending = None;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::{Cell, RefCell},
        collections::BTreeMap,
        future::Future,
        task::{Context, Poll, Waker},
    };
    // Test double implements exactly the existing RecoveryStore port, not a
    // production store. The actual Obrain durable journal is qualified separately.
    #[derive(Default)]
    struct Store {
        values: RefCell<BTreeMap<String, (u64, Vec<u8>)>>,
        ambiguous: Cell<bool>,
        fail_before: Cell<bool>,
    }
    #[async_trait::async_trait(?Send)]
    impl RecoveryStore for Store {
        type Error = ();
        async fn load(&self, k: &RecoveryKey) -> std::result::Result<Option<Vec<u8>>, ()> {
            Ok(self
                .values
                .borrow()
                .get(&serde_json::to_string(k).unwrap())
                .map(|x| x.1.clone()))
        }
        async fn compare_and_swap(
            &self,
            k: &RecoveryKey,
            expected: Option<u64>,
            revision: u64,
            record: &[u8],
        ) -> std::result::Result<bool, ()> {
            if self.fail_before.get() {
                return Err(());
            }
            let k = serde_json::to_string(k).unwrap();
            let mut map = self.values.borrow_mut();
            if map.get(&k).map(|x| x.0) != expected {
                return Ok(false);
            }
            map.insert(k, (revision, record.to_vec()));
            if self.ambiguous.get() {
                Err(())
            } else {
                Ok(true)
            }
        }
    }
    fn immediate<F: Future>(f: F) -> F::Output {
        let mut f = std::pin::pin!(f);
        let mut cx = Context::from_waker(Waker::noop());
        match f.as_mut().poll(&mut cx) {
            Poll::Ready(v) => v,
            Poll::Pending => panic!("test API should be immediate"),
        }
    }
    fn key(p: &str) -> RecoveryKey {
        RecoveryKey {
            principal: p.into(),
            scope: "workspace".into(),
            conversation: "thread".into(),
        }
    }
    fn legacy() -> Value {
        turn(&json!({"text":"Le capteur ancien est rouge.","records":[]})).unwrap()["records"]
            .clone()
    }
    #[test]
    fn exact_publication_cas_reconciliation_and_rollback() {
        let store = Store::default();
        let mut s = ContextSession::migrate_old(&legacy(), key("synthetic-A"), 3).unwrap();
        let mut competing = ContextSession::migrate_old(&legacy(), key("synthetic-A"), 3).unwrap();
        let c = s.selector("le capteur ancien").unwrap();
        let projection = s.migration_projection().unwrap();
        let mut incomplete = projection.clone();
        incomplete["records"].as_array_mut().unwrap().pop();
        assert!(immediate(s.publish_migration(&store, &incomplete, &c)).is_err());
        immediate(s.publish_migration(&store, &projection, &c)).unwrap();
        // Same exact candidate is idempotent; competing head is not.
        let c2 = competing.selector("le capteur ancien").unwrap();
        let projection = competing.migration_projection().unwrap();
        immediate(competing.publish_migration(&store, &projection, &c2)).unwrap();
        let proposal = s.stage("Le capteur ancien est rouge ?", &c).unwrap();
        let rival = competing
            .stage("Non, le capteur ancien est bleu.", &c2)
            .unwrap();
        let mut altered = proposal["readback_selector"].clone();
        altered["entries"].as_array_mut().unwrap().pop();
        assert!(matches!(
            immediate(s.publish_staged(&store, &altered)),
            Err(ContextError::Invalid(_))
        ));
        store.ambiguous.set(true);
        let r = immediate(s.publish_staged(&store, &proposal["readback_selector"])).unwrap();
        assert_eq!(r["revision"], 1);
        store.ambiguous.set(false);
        assert_eq!(
            immediate(competing.publish_staged(&store, &rival["readback_selector"])),
            Err(ContextError::Conflict)
        );
        assert_eq!(
            immediate(competing.cancel_if_unpublished(&store)),
            Err(ContextError::Conflict)
        );
        let c = s.selector("le capteur ancien").unwrap();
        let proposal = s.stage("Non, le capteur ancien est vert.", &c).unwrap();
        store.fail_before.set(true);
        assert_eq!(
            immediate(s.publish_staged(&store, &proposal["readback_selector"])),
            Err(ContextError::UnknownCommit)
        );
        store.fail_before.set(false);
        immediate(s.cancel_if_unpublished(&store)).unwrap();
        assert_eq!(s.head(), r["commit"]["head"]);
        let archive = s.session.projection()["records"].clone();
        assert!(immediate(ContextSession::reopen(&store, key("synthetic-B"), &archive)).is_err());
        let reopened =
            immediate(ContextSession::reopen(&store, key("synthetic-A"), &archive)).unwrap();
        assert_eq!(reopened.head(), s.head());
    }
    #[test]
    fn readset_bridge_checks_current_host_cas_head_and_never_writes() {
        let store = Store::default();
        let raw = "Je veux construire un casier. Je veux apprendre les proportions.";
        let mut session = ContextSession::migrate_old(&legacy(), key("synthetic-A"), 3).unwrap();
        assert!(immediate(session.prepare_act_read(&store, raw)).is_err());
        let c = session.selector("le capteur ancien").unwrap();
        let projection = session.migration_projection().unwrap();
        immediate(session.publish_migration(&store, &projection, &c)).unwrap();
        let head = session.head();
        let before_store = store.values.borrow().clone();
        let restricted =
            "On m’a dit : Je veux construire un casier. Je veux apprendre les proportions.";
        assert!(immediate(session.prepare_act_read(&store, restricted)).is_err());
        let bytes = immediate(session.prepare_act_read(&store, raw)).unwrap();
        let proof = immediate(session.qualify_act_read(&store, raw, &bytes)).unwrap();
        let full: Vec<Record> = serde_json::from_value(projection["records"].clone()).unwrap();
        assert_eq!(
            proof["receipt"],
            act_dispatch::producer_read_receipt(raw, &full).unwrap()
        );
        assert_eq!(proof["source_head"], head);
        assert_eq!(proof["source_revision"], 0);
        assert_eq!(proof["authority"], false);
        assert_eq!(session.head(), head);
        assert_eq!(*store.values.borrow(), before_store);
        assert!(
            immediate(session.qualify_act_read(&store, raw, &bytes[..bytes.len() - 1])).is_err()
        );
        assert!(immediate(session.qualify_act_read(&store, "Autre message", &bytes)).is_err());

        let reopened = immediate(ContextSession::reopen(
            &store,
            key("synthetic-A"),
            &projection["records"],
        ))
        .unwrap();
        assert_eq!(
            immediate(reopened.qualify_act_read(&store, raw, &bytes)).unwrap(),
            proof
        );
        // A second host-owned scope with identical records cannot reuse bytes.
        let mut other = ContextSession::migrate_old(&legacy(), key("synthetic-B"), 3).unwrap();
        let c = other.selector("le capteur ancien").unwrap();
        let p = other.migration_projection().unwrap();
        immediate(other.publish_migration(&store, &p, &c)).unwrap();
        assert!(immediate(other.qualify_act_read(&store, raw, &bytes)).is_err());

        let c = session.selector("le capteur ancien").unwrap();
        let staged = session.stage("Le capteur ancien est rouge ?", &c).unwrap();
        assert!(immediate(session.prepare_act_read(&store, raw)).is_err());
        assert!(immediate(session.qualify_act_read(&store, raw, &bytes)).is_err());
        immediate(session.publish_staged(&store, &staged["readback_selector"])).unwrap();
        assert!(immediate(session.qualify_act_read(&store, raw, &bytes)).is_err());
        assert_eq!(
            immediate(reopened.qualify_act_read(&store, raw, &bytes)),
            Err(ContextError::Conflict)
        );
    }
}
