//! Host-side write-ahead recovery for a harness conversation.
//!
//! The run loop and its best-effort Recorder are unchanged. A host using this
//! port must commit the admission BEFORE starting a run, and must not expose
//! its Harness through a second, unguarded entry point. The event journal still
//! owns observation and cursors; this record owns admission and the Snapshot.

use std::{
    cell::RefCell,
    io,
    rc::{Rc, Weak},
};

use serde::{Deserialize, Serialize};
use this_agent::{Run, Stop};

use crate::{Harness, Snapshot, event::SNAPSHOT_VERSION};

pub const RECOVERY_FORMAT: u32 = 1;
pub const MAX_RECOVERY_BYTES: usize = 8 * 1024 * 1024;

/// Scope set by the authenticated host, never by model output.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecoveryKey {
    pub principal: String,
    pub scope: String,
    pub conversation: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum Phase {
    Idle,
    /// An admitted run may already have caused an external effect. The absence
    /// of an effect receipt is NOT proof it did not occur.
    InFlight {
        run: String,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum RecoveryError<E> {
    Store(E),
    Missing,
    Conflict,
    TooLarge,
    InvalidRecord,
    UnsupportedFormat(u32),
    UnsupportedSnapshot(u32),
    WrongScope,
    Busy,
    Interrupted,
    UnconfirmedEffects,
    WrongAdmission,
    RevisionExhausted,
}

/// Storage implementation supplied by the host. The comparison and update
/// must be one atomic, durable operation (including comparison with absence).
/// Each key is unique; on false or error the caller must not run a tool. An
/// ambiguous write, if possible for the backend, must be reconciled by loading
/// the record; never retry the effect on the strength of the store error.
/// Access control, encryption and retention are host policy.
#[async_trait::async_trait(?Send)]
pub trait RecoveryStore {
    type Error;

    async fn load(&self, key: &RecoveryKey) -> Result<Option<Vec<u8>>, Self::Error>;

    async fn compare_and_swap(
        &self,
        key: &RecoveryKey,
        expected_revision: Option<u64>,
        new_revision: u64,
        record: &[u8],
    ) -> Result<bool, Self::Error>;
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    format: u32,
    key: RecoveryKey,
    revision: u64,
    phase: Phase,
    snapshot: Snapshot,
}

fn identifier(s: &str) -> bool {
    !s.is_empty() && s.len() <= 256 && s.trim() == s && !s.chars().any(char::is_control)
}

impl RecoveryKey {
    fn valid(&self) -> bool {
        [&self.principal, &self.scope, &self.conversation]
            .into_iter()
            .all(|s| identifier(s))
    }
}

/// A live request qualified by the current admission revision. Not evidence of
/// consent: the host must authenticate the human who answers.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LivePermission {
    key: RecoveryKey,
    admission: u64,
    request: u64,
}

/// Terminal observations emitted only by this admitted Harness pump. This
/// token is neither deserializable nor constructible from an arbitrary Run.
/// It does not attest that external effects/host journals were durable.
pub struct TerminalReceipt {
    key: RecoveryKey,
    admission: u64,
    generation: u64,
    owner: Weak<ReceiptRecorder>,
    count: usize,
    clean: bool,
    completed: bool,
}

#[derive(Default)]
pub(crate) struct ReceiptRecorder {
    active: RefCell<Option<TerminalReceipt>>,
}

impl ReceiptRecorder {
    pub(crate) fn observe_goal(
        &self,
        generation: u64,
        run: &Run,
        detached: bool,
        changed_scope: bool,
    ) {
        if let Some(receipt) = self.active.borrow_mut().as_mut()
            && receipt.generation == generation
        {
            receipt.clean &= (receipt.count == 0 || !changed_scope)
                && run.stop == Some(Stop::Done)
                && run.inconnues.is_empty()
                && run
                    .steps
                    .iter()
                    .all(|step| !step.inconnu && step.enfant.is_none())
                && !detached;
            receipt.count = receipt.count.saturating_add(1);
        }
    }

    pub(crate) fn complete(&self, generation: u64, stop: &Stop) {
        if let Some(receipt) = self.active.borrow_mut().as_mut()
            && receipt.generation == generation
        {
            receipt.completed = true;
            receipt.clean &= *stop == Stop::Done;
        }
    }
}

/// One local owner of a recovery record. Opening an InFlight record never
/// grants ownership of that run. Unknown work stays frozen for the host to
/// reconcile using its actual effect journal, not a model's account.
pub struct Recovery<'a, S: RecoveryStore> {
    store: &'a S,
    record: Record,
    admission_here: Option<u64>,
    receipt_armed: bool,
    owner: Option<Weak<ReceiptRecorder>>,
    generation: Option<u64>,
}

impl<'a, S: RecoveryStore> Recovery<'a, S> {
    /// Register the first idle snapshot. Fails if another owner initialized it.
    pub async fn initialize(
        store: &'a S,
        key: RecoveryKey,
        harness: &Harness,
    ) -> Result<Self, RecoveryError<S::Error>> {
        if !key.valid() {
            return Err(RecoveryError::InvalidRecord);
        }
        if harness.handle().busy() {
            return Err(RecoveryError::Busy);
        }
        let record = Record {
            format: RECOVERY_FORMAT,
            key,
            revision: 1,
            phase: Phase::Idle,
            snapshot: harness.snapshot(),
        };
        Self::commit(store, None, &record).await?;
        Ok(Self {
            store,
            record,
            admission_here: None,
            receipt_armed: false,
            owner: None,
            generation: None,
        })
    }

    pub async fn open(store: &'a S, key: &RecoveryKey) -> Result<Self, RecoveryError<S::Error>> {
        if !key.valid() {
            return Err(RecoveryError::InvalidRecord);
        }
        let bytes = store
            .load(key)
            .await
            .map_err(RecoveryError::Store)?
            .ok_or(RecoveryError::Missing)?;
        if bytes.len() > MAX_RECOVERY_BYTES {
            return Err(RecoveryError::TooLarge);
        }
        // Read the envelope version first: a newer phase or schema is not
        // generic corruption, and must not be reinterpreted as Idle.
        #[derive(Deserialize)]
        struct Header {
            format: u32,
        }
        let header: Header =
            serde_json::from_slice(&bytes).map_err(|_| RecoveryError::InvalidRecord)?;
        if header.format != RECOVERY_FORMAT {
            return Err(RecoveryError::UnsupportedFormat(header.format));
        }
        let record: Record =
            serde_json::from_slice(&bytes).map_err(|_| RecoveryError::InvalidRecord)?;
        if record.key != *key {
            return Err(RecoveryError::WrongScope);
        }
        if record.snapshot.version != SNAPSHOT_VERSION {
            return Err(RecoveryError::UnsupportedSnapshot(record.snapshot.version));
        }
        if record.revision == 0
            || matches!(&record.phase, Phase::InFlight { run } if !identifier(run))
        {
            return Err(RecoveryError::InvalidRecord);
        }
        Ok(Self {
            store,
            record,
            admission_here: None,
            receipt_armed: false,
            owner: None,
            generation: None,
        })
    }

    pub fn phase(&self) -> &Phase {
        &self.record.phase
    }

    pub fn revision(&self) -> u64 {
        self.record.revision
    }

    /// The durable queue, for recovery UI even if running is blocked. Do not
    /// expose it to another principal or use it to restart a blocked run.
    pub fn pending(&self) -> &[crate::Pending] {
        &self.record.snapshot.pending
    }

    /// Restore only idle checkpoints, conservatively: no grants, permission
    /// answers, or provenance trust are manufactured from the record.
    /// This does not claim ownership; admission with CAS is still mandatory.
    pub fn restore(&self, harness: &Harness) -> Result<(), RecoveryError<S::Error>> {
        if self.record.phase != Phase::Idle {
            return Err(RecoveryError::Interrupted);
        }
        if harness.handle().busy() {
            return Err(RecoveryError::Busy);
        }
        harness.restore(self.record.snapshot.clone());
        Ok(())
    }

    /// Persist a provisional queue snapshot. The host must not acknowledge
    /// or let the pump consume a new entry before this succeeds. In flight,
    /// that requires a host-controlled staging/dispatch barrier: mutating a
    /// freely advancing Harness and then calling this asynchronously is not
    /// sufficient. On error the prior durable record is left as the reference;
    /// do not proceed with the provisional queue. An inherited InFlight is
    /// read-only even for this operation.
    pub async fn save_queue(&mut self, harness: &Harness) -> Result<(), RecoveryError<S::Error>> {
        if self.record.phase != Phase::Idle {
            self.current_admission(harness)?;
        }
        if self.record.phase == Phase::Idle && harness.handle().busy() {
            return Err(RecoveryError::Busy);
        }
        self.replace(self.record.phase.clone(), harness.snapshot())
            .await
    }

    /// Persist an InFlight guard before the first tool or provider call. The
    /// host supplies an opaque run id to correlate its own durable journal.
    pub async fn admit(
        &mut self,
        run: String,
        harness: &Harness,
    ) -> Result<(), RecoveryError<S::Error>> {
        if !identifier(&run) {
            return Err(RecoveryError::InvalidRecord);
        }
        if self.record.phase != Phase::Idle {
            return Err(RecoveryError::Interrupted);
        }
        if harness.handle().busy() {
            return Err(RecoveryError::Busy);
        }
        let owner = Rc::downgrade(&harness.durable_receipts);
        let generation = harness
            .handle()
            .generation()
            .checked_add(1)
            .ok_or(RecoveryError::RevisionExhausted)?;
        self.replace(Phase::InFlight { run }, harness.snapshot())
            .await?;
        self.admission_here = Some(self.record.revision);
        self.owner = Some(owner);
        self.generation = Some(generation);
        self.receipt_armed = false;
        Ok(())
    }

    /// Bind a current Harness request number to this live admission. A new
    /// process may reuse request numbers, but cannot reuse this admission.
    pub fn permission_ticket(&self, harness: &Harness, request: u64) -> Option<LivePermission> {
        let admission = self.current_admission(harness).ok()?;
        if !harness
            .pending_permissions()
            .iter()
            .any(|(id, _)| *id == request)
        {
            return None;
        }
        Some(LivePermission {
            key: self.record.key.clone(),
            admission,
            request,
        })
    }

    /// Apply the authenticated user's response to a live, scoped ticket only.
    /// Hosts must not offer a parallel route based on a bare Harness request id.
    pub fn answer_permission(
        &self,
        harness: &Harness,
        ticket: &LivePermission,
        granted: bool,
    ) -> bool {
        self.current_admission(harness).ok() == Some(ticket.admission)
            && self.record.key == ticket.key
            && harness.answer_permission(ticket.request, granted)
    }

    fn current_admission(&self, harness: &Harness) -> Result<u64, RecoveryError<S::Error>> {
        let admission = self.admission_here.ok_or(RecoveryError::Interrupted)?;
        let owner = Rc::downgrade(&harness.durable_receipts);
        if !self
            .owner
            .as_ref()
            .is_some_and(|expected| expected.ptr_eq(&owner))
        {
            return Err(RecoveryError::WrongAdmission);
        }
        Ok(admission)
    }

    /// Arm the private observer of the same Harness instance once, before
    /// starting its next generation. There is no public receipt collector
    /// that another instance or manually called Recorder hook could populate.
    pub fn arm_receipts(&mut self, harness: &Harness) -> Result<(), RecoveryError<S::Error>> {
        let admission = self.current_admission(harness)?;
        let generation = self.generation.ok_or(RecoveryError::Interrupted)?;
        let mut active = harness.durable_receipts.active.borrow_mut();
        if self.receipt_armed
            || active.is_some()
            || harness.handle().generation().checked_add(1) != Some(generation)
        {
            return Err(RecoveryError::WrongAdmission);
        }
        *active = Some(TerminalReceipt {
            key: self.record.key.clone(),
            admission,
            generation,
            owner: Rc::downgrade(&harness.durable_receipts),
            count: 0,
            clean: true,
            completed: false,
        });
        self.receipt_armed = true;
        Ok(())
    }

    /// Retrieve the completed immutable receipt. The host can keep it on a
    /// failed checkpoint CAS for diagnosis: finish_clean borrows it.
    pub fn take_receipt(
        &self,
        harness: &Harness,
    ) -> Result<TerminalReceipt, RecoveryError<S::Error>> {
        let admission = self.current_admission(harness)?;
        let mut active = harness.durable_receipts.active.borrow_mut();
        if !active
            .as_ref()
            .is_some_and(|r| r.admission == admission && r.completed)
        {
            return Err(RecoveryError::UnconfirmedEffects);
        }
        active.take().ok_or(RecoveryError::UnconfirmedEffects)
    }

    /// Publish an idle checkpoint only for this process's admitted run, after
    /// the host has verified and durably recorded every terminal outcome for
    /// that admission (including any children). V1 only accepts clean Done
    /// attempts. An error/timeout/cancel or any unknown effect leaves the
    /// already-durable marker in place, even if the run stopped locally.
    ///
    /// The caller attests completeness of receipts; this port cannot observe
    /// effects outside its host or establish exactly-once execution.
    pub async fn finish_clean(
        &mut self,
        harness: &Harness,
        receipt: &TerminalReceipt,
    ) -> Result<(), RecoveryError<S::Error>> {
        let admission = self.current_admission(harness)?;
        let owner = Rc::downgrade(&harness.durable_receipts);
        if receipt.key != self.record.key
            || receipt.admission != admission
            || Some(receipt.generation) != self.generation
            || receipt.generation != harness.handle().generation()
            || !receipt.owner.ptr_eq(&owner)
        {
            return Err(RecoveryError::WrongAdmission);
        }
        if harness.handle().busy() {
            return Err(RecoveryError::Busy);
        }
        if !receipt.completed || receipt.count == 0 || !receipt.clean {
            return Err(RecoveryError::UnconfirmedEffects);
        }
        self.replace(Phase::Idle, harness.snapshot()).await?;
        self.admission_here = None;
        self.owner = None;
        self.generation = None;
        Ok(())
    }

    async fn replace(
        &mut self,
        phase: Phase,
        snapshot: Snapshot,
    ) -> Result<(), RecoveryError<S::Error>> {
        let next = Record {
            format: RECOVERY_FORMAT,
            key: self.record.key.clone(),
            revision: self
                .record
                .revision
                .checked_add(1)
                .ok_or(RecoveryError::RevisionExhausted)?,
            phase,
            snapshot,
        };
        Self::commit(self.store, Some(self.record.revision), &next).await?;
        self.record = next;
        Ok(())
    }

    async fn commit(
        store: &S,
        expected_revision: Option<u64>,
        record: &Record,
    ) -> Result<(), RecoveryError<S::Error>> {
        let mut bytes = LimitedJson::default();
        if serde_json::to_writer(&mut bytes, record).is_err() {
            return Err(if bytes.exceeded {
                RecoveryError::TooLarge
            } else {
                RecoveryError::InvalidRecord
            });
        }
        if !store
            .compare_and_swap(&record.key, expected_revision, record.revision, &bytes.data)
            .await
            .map_err(RecoveryError::Store)?
        {
            return Err(RecoveryError::Conflict);
        }
        Ok(())
    }
}

#[derive(Default)]
struct LimitedJson {
    data: Vec<u8>,
    exceeded: bool,
}

impl io::Write for LimitedJson {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let left = MAX_RECOVERY_BYTES - self.data.len();
        if bytes.len() > left {
            self.exceeded = true;
            return Err(io::Error::other(
                "run recovery checkpoint exceeds byte budget",
            ));
        }
        let required = self.data.len() + bytes.len();
        if required > self.data.capacity() {
            let allocation = required.next_power_of_two().min(MAX_RECOVERY_BYTES);
            self.data
                .try_reserve_exact(allocation - self.data.len())
                .map_err(io::Error::other)?;
        }
        self.data.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
