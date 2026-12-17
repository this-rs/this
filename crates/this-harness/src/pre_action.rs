//! Simulate an inert, host-selected scenario before action. The CAS journal
//! authorizes one attempt, never an automatic retry, and remembers measured
//! experience separately from predictions. The host supplies identity and
//! the trusted simulator/executor; model text does not authorize either.
use crate::ConversationIdentity;
use crate::durable::{RECOVERY_FORMAT, RecoveryKey, RecoveryStore};
use serde::{Deserialize, Serialize};

fn sha(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Measure {
    pub utility: u64,
    pub completed: u32,
    pub ticks: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Forecast {
    pub scenario: String,
    pub action: String,
    pub measure: Measure,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub action: String,
    pub measure: Measure,
    pub evidence: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Matched,
    Diverged,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Experience {
    pub predicted: Forecast,
    pub observed: Observation,
    pub verdict: Verdict,
}

impl Experience {
    /// Eligible for later inspection, not authorization or policy change.
    pub fn eligible_evidence(&self) -> bool {
        self.verdict == Verdict::Matched
            && self.agreement() == Verdict::Matched
            && sha(&self.observed.evidence)
    }
    fn agreement(&self) -> Verdict {
        if self.predicted.action == self.observed.action
            && self.predicted.measure == self.observed.measure
        {
            Verdict::Matched
        } else {
            Verdict::Diverged
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refusal {
    NoAction,
    InvalidScenario,
}

pub trait Simulator {
    type Scenario;
    type Action;
    /// Pure preflight; no tool/model output is persisted.
    fn simulate(&self, scenario: &Self::Scenario) -> Result<(Self::Action, Forecast), Refusal>;
    /// Runs once after durable admission and measures instead of copying the forecast.
    /// On unknown effect the journal stays armed. It must not be replayed blindly.
    fn apply_and_observe(&mut self, action: Self::Action) -> Option<Observation>;
}

#[derive(Debug)]
pub enum Error<E> {
    Store(E),
    Invalid,
    Corrupt,
    EffectUnknown,
    AlreadyAttempted,
    AuthorityExpired,
}

#[derive(Debug, Eq, PartialEq)]
pub enum Run {
    Rejected(Refusal),
    Lived(Experience),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
enum Record {
    /// This is a forecast and an at-most-once reservation, never lived evidence.
    Armed {
        predicted: Forecast,
    },
    Lived {
        experience: Experience,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    format: u32,
    kind: String,
    key: RecoveryKey,
    revision: u64,
    record: Record,
}

/// Experience is narrower than a chat's general memory scope. The authenticated
/// host must resolve explicit workspace, project and purpose before construction.
#[derive(Clone, Debug)]
pub struct ExperienceScope {
    principal: String,
    workspace: String,
    project: String,
    purpose: String,
    conversation: String,
}

impl ExperienceScope {
    pub fn from_authenticated_host(
        owner: &ConversationIdentity,
        project: &str,
        purpose: &str,
    ) -> Option<Self> {
        let eligible = |id: &str| {
            !id.is_empty()
                && id.len() <= 128
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        };
        if [&owner.entity, &owner.scope, project, purpose]
            .into_iter()
            .any(|id| !eligible(id))
        {
            return None;
        }
        Some(Self {
            principal: owner.entity.clone(),
            workspace: owner.scope.clone(),
            project: project.into(),
            purpose: purpose.into(),
            conversation: owner.conversation.clone(),
        })
    }

    /// Only permits issued for this authenticated conversation can run this tool.
    pub fn owns_wake(&self, permit: &crate::persistent_wake::WakePermit) -> bool {
        let key = permit.key();
        key.principal == self.principal
            && key.scope == self.workspace
            && key.conversation.strip_prefix("wake:") == Some(self.conversation.as_str())
    }

    /// Disjoint namespace for stores or projections. Host authentication is
    /// separate; a hash is not an authorization credential.
    pub fn fingerprint(&self) -> String {
        use sha2::{Digest, Sha256};
        let identity = serde_json::to_vec(&(
            "pre-action-scope-v1",
            &self.principal,
            &self.workspace,
            &self.project,
            &self.purpose,
        ))
        .expect("serializes");
        Sha256::digest(identity)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }
}

pub struct Journal<'a, S: RecoveryStore> {
    store: &'a S,
    scope: &'a ExperienceScope,
}

fn valid_forecast(f: &Forecast) -> bool {
    sha(&f.scenario) && sha(&f.action)
}

impl<'a, S: RecoveryStore> Journal<'a, S> {
    /// Identity must come from the already authenticated host, not tool arguments.
    pub fn from_host(store: &'a S, scope: &'a ExperienceScope) -> Self {
        Self { store, scope }
    }

    fn key(&self, wake: &str) -> Result<RecoveryKey, Error<S::Error>> {
        if !sha(wake) {
            return Err(Error::Invalid);
        }
        Ok(RecoveryKey {
            principal: self.scope.principal.clone(),
            scope: self.scope.fingerprint(),
            conversation: format!("pre-action/{wake}"),
        })
    }

    async fn read(&self, key: &RecoveryKey) -> Result<Option<Record>, Error<S::Error>> {
        let Some(bytes) = self.store.load(key).await.map_err(Error::Store)? else {
            return Ok(None);
        };
        if bytes.len() > 4096 {
            return Err(Error::Corrupt);
        }
        let env: Envelope = serde_json::from_slice(&bytes).map_err(|_| Error::Corrupt)?;
        if env.format != RECOVERY_FORMAT || env.kind != "pre-action-v1" || env.key != *key {
            return Err(Error::Corrupt);
        }
        match &env.record {
            Record::Armed { predicted } if env.revision == 1 && valid_forecast(predicted) => {}
            Record::Lived { experience }
                if env.revision == 2
                    && valid_forecast(&experience.predicted)
                    && sha(&experience.observed.action)
                    && sha(&experience.observed.evidence)
                    && experience.verdict == experience.agreement() => {}
            _ => return Err(Error::Corrupt),
        }
        Ok(Some(env.record))
    }

    async fn store(
        &self,
        key: &RecoveryKey,
        expected: Option<u64>,
        rev: u64,
        record: Record,
    ) -> Result<bool, Error<S::Error>> {
        let env = Envelope {
            format: RECOVERY_FORMAT,
            kind: "pre-action-v1".into(),
            key: key.clone(),
            revision: rev,
            record,
        };
        let bytes = serde_json::to_vec(&env).map_err(|_| Error::Invalid)?;
        self.store
            .compare_and_swap(key, expected, rev, &bytes)
            .await
            .map_err(Error::Store)
    }

    pub async fn recalled(&self, wake: &str) -> Result<Option<Experience>, Error<S::Error>> {
        match self.read(&self.key(wake)?).await? {
            None => Ok(None),
            Some(Record::Armed { .. }) => Err(Error::EffectUnknown),
            Some(Record::Lived { experience }) => Ok(Some(experience)),
        }
    }

    pub async fn run<T: Simulator>(
        &self,
        wake: &str,
        engine: &mut T,
        scenario: &T::Scenario,
    ) -> Result<Run, Error<S::Error>> {
        self.run_guarded(wake, engine, scenario, || true).await
    }

    /// Recheck trusted authority after durable admission and immediately before
    /// the synchronous inert action. A reserved but expired record stays Armed.
    pub async fn run_guarded<T: Simulator>(
        &self,
        wake: &str,
        engine: &mut T,
        scenario: &T::Scenario,
        allowed: impl Fn() -> bool,
    ) -> Result<Run, Error<S::Error>> {
        if !allowed() {
            return Err(Error::AuthorityExpired);
        }
        let key = self.key(wake)?;
        if self.read(&key).await?.is_some() {
            return Err(Error::AlreadyAttempted);
        }
        let (action, predicted) = match engine.simulate(scenario) {
            Ok(x) => x,
            Err(reason) => return Ok(Run::Rejected(reason)),
        };
        if !valid_forecast(&predicted) {
            return Err(Error::Invalid);
        }
        if !allowed() {
            return Err(Error::AuthorityExpired);
        }
        if !self
            .store(
                &key,
                None,
                1,
                Record::Armed {
                    predicted: predicted.clone(),
                },
            )
            .await?
        {
            return Err(Error::AlreadyAttempted);
        }
        if !allowed() {
            return Err(Error::AuthorityExpired);
        }
        let Some(observed) = engine.apply_and_observe(action) else {
            return Err(Error::EffectUnknown);
        };
        if !sha(&observed.action) || !sha(&observed.evidence) {
            return Err(Error::EffectUnknown);
        }
        let mut experience = Experience {
            predicted,
            observed,
            verdict: Verdict::Diverged,
        };
        experience.verdict = experience.agreement();
        if !self
            .store(
                &key,
                Some(1),
                2,
                Record::Lived {
                    experience: experience.clone(),
                },
            )
            .await?
        {
            return Err(Error::EffectUnknown);
        }
        Ok(Run::Lived(experience))
    }
}
