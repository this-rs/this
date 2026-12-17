//! Objectif durable : un objectif versionné, ses critères et son prochain pas, qui survivent à
//! la fermeture de la discussion et ne se lisent que dans le périmètre de leur propriétaire.
//!
//! Ce module n'ajoute **aucun stockage**. Il réutilise les ports natifs du harnais :
//!
//! - l'écriture passe par [`RecoveryStore`] (lecture + compare-and-swap durable), le même port
//!   que la reprise d'un run. La clé est une [`RecoveryKey`] dont la discussion vaut
//!   `goal:<empreinte de l’identifiant>` ; l’hôte doit lui fournir un espace de noms distinct de la reprise.
//!   Un enregistrement de l'autre espèce est refusé (`InvalidRecord`), jamais réinterprété ;
//! - la provenance d'un changement est une [`BeliefOrigin`] (personne, observation prouvée par le
//!   harnais, affirmation du modèle), comme une révision de croyance ;
//! - l'issue d'un geste est un [`RevisionOutcome`] (`Applied`, `Refused`, `Replayed`) ;
//! - le retour humain est un [`MemoryFeedbackKind`] attribué à une [`ConversationMessageSource`] ;
//! - le rappel du contexte passe par [`ConversationMemory`], borné au même périmètre.
//!
//! ## Ce que le module garantit
//!
//! - **Cloisonnement par identité.** La clé est dérivée de `entity` et `scope` de la
//!   [`ConversationIdentity`] fournie par l'hôte authentifié ; une autre identité ne lit rien
//!   (`Missing`) et un enregistrement rendu sous une autre clé est refusé (`WrongScope`). Tout
//!   geste porte son identité et il est refusé si elle n'est pas celle de l'objectif.
//! - **Le contrat ne change qu'avec l'accord du propriétaire.** Le texte et les critères ne
//!   changent que par [`GoalChange::Revise`], qui exige un [`Accord`] du propriétaire, lié à la
//!   version qu'il a vue. Un retour humain, quel qu'il soit, ne réécrit jamais le contrat.
//! - **Versions immuables.** Une révision ajoute une version ; elle n'en réécrit aucune.
//! - **Le modèle n'atteste rien.** Il peut proposer le prochain pas (attribué comme tel) ; il ne
//!   peut ni réviser l'objectif ni déclarer un critère atteint.
//! - **Rejeu sûr.** Chaque geste porte un identifiant stable : rejoué à l'identique, il rend
//!   `Replayed` sans second effet ; réutilisé pour un autre geste, il est refusé.
//! - **Concurrence.** Un geste est appliqué sur une copie puis écrit par CAS ; en cas de conflit
//!   l'état en mémoire reste l'ancien et l'appelant rouvre l'objectif.
//!
//! Ce port est réservé à l’hôte : il authentifie les identités, les paroles et les
//! observations avant de construire les requêtes. Les structs sérialisables de ce
//! module ne constituent pas une preuve d’autorité et ne sont pas un outil du modèle.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::durable::{MAX_RECOVERY_BYTES, RecoveryError, RecoveryKey, RecoveryStore};
use super::{
    BeliefOrigin, ConversationIdentity, ConversationMemory, ConversationMessageSource, Goal,
    MemoryAssertion, MemoryExchange, MemoryFeedbackKind, MemoryQuery, RevisionOutcome,
};

/// Version du format d'enregistrement.
pub const GOAL_FORMAT: u32 = 1;
/// Marqueur d'espèce : distingue un objectif d'un enregistrement de reprise.
pub const GOAL_KIND: &str = "persistent_goal";
/// Préfixe de la discussion dans la [`RecoveryKey`].
pub const GOAL_KEY_PREFIX: &str = "goal:";
pub const MAX_GOAL_VERSIONS: usize = 64;
pub const MAX_GOAL_CRITERIA: usize = 32;
pub const MAX_GOAL_FEEDBACK: usize = 256;
pub const MAX_GOAL_JOURNAL: usize = 1_024;
pub const MAX_GOAL_TEXT_CHARS: usize = 4_000;

/// Un critère d'achèvement, identifié de façon stable d'une version à l'autre.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoalCriterion {
    pub id: String,
    pub text: String,
}

/// Une version du contrat. Immuable une fois écrite.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoalVersion {
    pub version: u32,
    pub text: String,
    pub criteria: Vec<GoalCriterion>,
    /// Toujours une parole du propriétaire (création ou accord).
    pub source: ConversationMessageSource,
    /// Horloge de l'hôte, jamais celle du modèle.
    pub at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<u32>,
}

/// Un critère déclaré atteint, pour une version donnée.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CriterionMet {
    pub criterion: String,
    pub version: u32,
    pub origin: BeliefOrigin,
    pub at_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NextStepStatus {
    /// Le pas à reprendre à la réouverture.
    Active,
    /// Rejeté par le propriétaire : il faut en proposer un autre.
    Rejected,
    /// Statut inconnu de ce lecteur ; jamais traité comme actif.
    #[serde(other)]
    Unknown,
}

/// Le prochain pas durable, attribué à son auteur.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NextStep {
    pub text: String,
    /// Version du contrat pour laquelle ce pas a été posé.
    pub version: u32,
    pub origin: BeliefOrigin,
    pub at_ms: u64,
    pub status: NextStepStatus,
}

/// Cible d'un retour humain.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "snake_case", deny_unknown_fields)]
pub enum FeedbackTarget {
    Goal,
    NextStep,
    Criterion { id: String },
}

/// Retour humain sur l'objectif. Il est journalisé et attribué ; il ne modifie JAMAIS le
/// texte ni les critères. Seul un rejet du prochain pas par le propriétaire a un effet : le pas
/// passe à `Rejected`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoalFeedback {
    /// Identifiant stable du geste, pour le rejeu.
    pub id: String,
    pub identity: ConversationIdentity,
    pub source: ConversationMessageSource,
    pub target: FeedbackTarget,
    pub kind: MemoryFeedbackKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    pub at_ms: u64,
}

/// Retour enregistré, avec la version qu'il visait.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeedbackRecord {
    pub feedback: GoalFeedback,
    pub version: u32,
    /// Vrai si l'auteur est le propriétaire de l'objectif.
    pub from_owner: bool,
}

/// Accord explicite du propriétaire, lié à la version qu'il a vue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Accord {
    pub source: ConversationMessageSource,
    pub base_version: u32,
}

/// Changement demandé par l'hôte. Les origines sont prouvées par le harnais avant l'appel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "snake_case", deny_unknown_fields)]
pub enum GoalChange {
    /// Nouveau contrat. Exige l'accord du propriétaire sur la version courante.
    Revise {
        text: String,
        criteria: Vec<GoalCriterion>,
        accord: Accord,
    },
    /// Pose ou remplace le prochain pas. Toute origine du périmètre, attribuée.
    SetNextStep { text: String, origin: BeliefOrigin },
    /// Marque un critère atteint (`met = true`) ou le rouvre. Jamais sur la seule parole du modèle.
    MarkCriterion {
        criterion: String,
        met: bool,
        origin: BeliefOrigin,
    },
}

/// Un geste présenté au module : identité de l'appelant, identifiant stable, changement.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoalRequest {
    pub id: String,
    pub identity: ConversationIdentity,
    pub change: GoalChange,
    pub at_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct JournalEntry {
    id: String,
    digest: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GoalRecord {
    format: u32,
    kind: String,
    key: RecoveryKey,
    revision: u64,
    owner: String,
    versions: Vec<GoalVersion>,
    met: Vec<CriterionMet>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next_step: Option<NextStep>,
    feedback: Vec<FeedbackRecord>,
    journal: Vec<JournalEntry>,
}

/// Ce que la mémoire existante rappelle pour reprendre l'objectif.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GoalRecall {
    pub exchanges: Vec<MemoryExchange>,
    pub assertions: Vec<MemoryAssertion>,
}

/// Dérive la clé de stockage d'un objectif : propriétaire et périmètre viennent de l'hôte.
pub fn goal_key(identity: &ConversationIdentity, goal: &str) -> RecoveryKey {
    RecoveryKey {
        principal: identity.entity.clone(),
        scope: identity.scope.clone(),
        conversation: format!(
            "{GOAL_KEY_PREFIX}{}",
            digest(&goal).expect("a string is serializable")
        ),
    }
}

fn identifier(s: &str) -> bool {
    !s.is_empty() && s.len() <= 256 && s.trim() == s && !s.chars().any(char::is_control)
}

fn text_ok(s: &str) -> bool {
    !s.trim().is_empty() && s.chars().count() <= MAX_GOAL_TEXT_CHARS
}

fn criteria_ok(criteria: &[GoalCriterion]) -> bool {
    criteria.len() <= MAX_GOAL_CRITERIA
        && criteria
            .iter()
            .all(|c| identifier(&c.id) && text_ok(&c.text))
        && criteria
            .iter()
            .enumerate()
            .all(|(i, c)| criteria[..i].iter().all(|d| d.id != c.id))
}

fn same_owner_scope(identity: &ConversationIdentity, key: &RecoveryKey) -> bool {
    identity.entity == key.principal && identity.scope == key.scope
}

fn refused(reason: &str) -> RevisionOutcome {
    RevisionOutcome::Refused {
        reason: reason.into(),
    }
}

fn digest<T: Serialize>(value: &T) -> Option<String> {
    let bytes = serde_json::to_vec(value).ok()?;
    Some(
        Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    )
}

/// Un objectif durable ouvert. Une instance par propriétaire local ; un autre écrivain qui
/// avance l'enregistrement fait échouer le prochain geste en `Conflict`.
pub struct PersistentGoal<'a, S: RecoveryStore> {
    store: &'a S,
    record: GoalRecord,
}

impl<'a, S: RecoveryStore> PersistentGoal<'a, S> {
    /// Crée la version 1. Échoue en `Conflict` si l'objectif existe déjà. `source` est la parole
    /// du propriétaire ; son auteur devient le propriétaire de l'objectif.
    pub async fn create(
        store: &'a S,
        identity: &ConversationIdentity,
        goal: &str,
        text: &str,
        criteria: Vec<GoalCriterion>,
        source: ConversationMessageSource,
        at_ms: u64,
    ) -> Result<Self, RecoveryError<S::Error>> {
        let key = goal_key(identity, goal);
        if !identifier(goal)
            || !identifier(&key.principal)
            || !identifier(&key.scope)
            || !identifier(&source.author)
            || !identifier(&source.id)
            || !text_ok(text)
            || !criteria_ok(&criteria)
        {
            return Err(RecoveryError::InvalidRecord);
        }
        let record = GoalRecord {
            format: GOAL_FORMAT,
            kind: GOAL_KIND.into(),
            key,
            revision: 1,
            owner: source.author.clone(),
            versions: vec![GoalVersion {
                version: 1,
                text: text.into(),
                criteria,
                source,
                at_ms,
                replaces: None,
            }],
            met: Vec::new(),
            next_step: None,
            feedback: Vec::new(),
            journal: Vec::new(),
        };
        commit(store, None, &record).await?;
        Ok(Self { store, record })
    }

    /// Rouvre un objectif dans le périmètre de `identity`. Une autre identité n'obtient que
    /// `Missing` : la clé qu'elle dérive n'est pas celle du propriétaire.
    pub async fn open(
        store: &'a S,
        identity: &ConversationIdentity,
        goal: &str,
    ) -> Result<Self, RecoveryError<S::Error>> {
        let key = goal_key(identity, goal);
        if !identifier(goal) || !identifier(&key.principal) || !identifier(&key.scope) {
            return Err(RecoveryError::InvalidRecord);
        }
        let bytes = store
            .load(&key)
            .await
            .map_err(RecoveryError::Store)?
            .ok_or(RecoveryError::Missing)?;
        if bytes.len() > MAX_RECOVERY_BYTES {
            return Err(RecoveryError::TooLarge);
        }
        #[derive(Deserialize)]
        struct Header {
            format: u32,
            #[serde(default)]
            kind: Option<String>,
        }
        let header: Header =
            serde_json::from_slice(&bytes).map_err(|_| RecoveryError::InvalidRecord)?;
        if header.kind.as_deref() != Some(GOAL_KIND) {
            return Err(RecoveryError::InvalidRecord);
        }
        if header.format != GOAL_FORMAT {
            return Err(RecoveryError::UnsupportedFormat(header.format));
        }
        let record: GoalRecord =
            serde_json::from_slice(&bytes).map_err(|_| RecoveryError::InvalidRecord)?;
        if record.key != key {
            return Err(RecoveryError::WrongScope);
        }
        let chain_ok = !record.versions.is_empty()
            && record
                .versions
                .iter()
                .enumerate()
                .all(|(i, v)| v.version as usize == i + 1);
        if record.revision == 0 || !chain_ok {
            return Err(RecoveryError::InvalidRecord);
        }
        Ok(Self { store, record })
    }

    pub fn revision(&self) -> u64 {
        self.record.revision
    }

    pub fn owner(&self) -> &str {
        &self.record.owner
    }

    /// Version courante du contrat.
    pub fn current(&self) -> &GoalVersion {
        self.record
            .versions
            .last()
            .expect("open/create garantissent au moins une version")
    }

    /// Toutes les versions, de la plus ancienne à la plus récente.
    pub fn history(&self) -> &[GoalVersion] {
        &self.record.versions
    }

    /// Le prochain pas actif pour la version courante, s'il y en a un.
    pub fn next_step(&self) -> Option<&NextStep> {
        self.record
            .next_step
            .as_ref()
            .filter(|s| s.status == NextStepStatus::Active && s.version == self.current().version)
    }

    /// Le dernier prochain pas enregistré, quel que soit son statut.
    pub fn last_next_step(&self) -> Option<&NextStep> {
        self.record.next_step.as_ref()
    }

    /// Les critères atteints pour la version courante.
    pub fn met(&self) -> impl Iterator<Item = &CriterionMet> {
        let version = self.current().version;
        self.record.met.iter().filter(move |m| m.version == version)
    }

    /// Les critères de la version courante qui restent ouverts.
    pub fn open_criteria(&self) -> Vec<&GoalCriterion> {
        let current = self.current();
        current
            .criteria
            .iter()
            .filter(|c| !self.met().any(|m| m.criterion == c.id))
            .collect()
    }

    /// Vrai si la version courante a des critères et qu'ils sont tous atteints.
    pub fn achieved(&self) -> bool {
        !self.current().criteria.is_empty() && self.open_criteria().is_empty()
    }

    pub fn feedback(&self) -> &[FeedbackRecord] {
        &self.record.feedback
    }

    /// L'objectif d'un run, dérivé de la version courante : les critères ouverts deviennent la
    /// condition d'achèvement, le prochain pas est rappelé dans le texte.
    pub fn brief(&self) -> Goal {
        let current = self.current();
        let mut text = current.text.clone();
        if let Some(step) = self.next_step() {
            text.push_str("\n\nProchain pas : ");
            text.push_str(&step.text);
        }
        let open = self.open_criteria();
        let goal = Goal::new(text);
        if open.is_empty() {
            return goal;
        }
        let condition = open
            .iter()
            .map(|c| format!("- [{}] {}", c.id, c.text))
            .collect::<Vec<_>>()
            .join("\n");
        goal.done_when(condition)
    }

    /// Rappelle, par la mémoire existante, ce qui concerne l'objectif dans le même périmètre.
    /// La requête porte le texte courant ; tout souvenir d'une autre entité ou d'un autre
    /// périmètre est écarté même si le port le rendait.
    pub async fn recall<M: ConversationMemory + ?Sized>(
        &self,
        memory: &M,
        identity: &ConversationIdentity,
    ) -> Result<GoalRecall, String> {
        if !same_owner_scope(identity, &self.record.key) {
            return Err("objectif durable : identité hors du périmètre de l'objectif".into());
        }
        let query = MemoryQuery {
            identity,
            text: &self.current().text,
        };
        let in_scope =
            |i: &ConversationIdentity| i.entity == identity.entity && i.scope == identity.scope;
        let mut exchanges = memory.recall(&query).await?;
        exchanges.retain(|e| in_scope(&e.identity));
        let mut assertions = memory.recall_assertions(&query).await?;
        assertions.retain(|a| in_scope(&a.identity));
        Ok(GoalRecall {
            exchanges,
            assertions,
        })
    }

    /// Applique un changement. Un refus n'écrit rien ; un rejeu identique ne produit rien.
    pub async fn apply(
        &mut self,
        request: &GoalRequest,
    ) -> Result<RevisionOutcome, RecoveryError<S::Error>> {
        if !same_owner_scope(&request.identity, &self.record.key) {
            return Ok(refused("identité hors du périmètre de l'objectif"));
        }
        if !identifier(&request.id) {
            return Ok(refused("identifiant de geste invalide"));
        }
        let Some(digest) = digest(request) else {
            return Err(RecoveryError::InvalidRecord);
        };
        if let Some(outcome) = self.replay(&request.id, &digest) {
            return Ok(outcome);
        }
        let mut next = self.record.clone();
        if let Err(reason) = self.change(&mut next, request) {
            return Ok(refused(reason));
        }
        self.write(next, &request.id, digest).await
    }

    /// Enregistre un retour humain. Il ne change jamais le contrat (texte, critères, version).
    pub async fn give_feedback(
        &mut self,
        feedback: &GoalFeedback,
    ) -> Result<RevisionOutcome, RecoveryError<S::Error>> {
        if !same_owner_scope(&feedback.identity, &self.record.key) {
            return Ok(refused("identité hors du périmètre de l'objectif"));
        }
        if !identifier(&feedback.id)
            || !identifier(&feedback.source.author)
            || !identifier(&feedback.source.id)
            || feedback
                .comment
                .as_deref()
                .is_some_and(|c| c.chars().count() > MAX_GOAL_TEXT_CHARS)
        {
            return Ok(refused("retour invalide"));
        }
        let Some(digest) = digest(feedback) else {
            return Err(RecoveryError::InvalidRecord);
        };
        if let Some(outcome) = self.replay(&feedback.id, &digest) {
            return Ok(outcome);
        }
        if self.record.feedback.len() >= MAX_GOAL_FEEDBACK {
            return Ok(refused("journal des retours plein"));
        }
        let version = self.current().version;
        if let FeedbackTarget::Criterion { id } = &feedback.target
            && !self.current().criteria.iter().any(|c| &c.id == id)
        {
            return Ok(refused("critère inconnu de la version courante"));
        }
        let from_owner = feedback.source.author == self.record.owner;
        let mut next = self.record.clone();
        if from_owner
            && feedback.target == FeedbackTarget::NextStep
            && feedback.kind == MemoryFeedbackKind::Rejected
            && let Some(step) = next.next_step.as_mut()
            && step.status == NextStepStatus::Active
        {
            step.status = NextStepStatus::Rejected;
        }
        next.feedback.push(FeedbackRecord {
            feedback: feedback.clone(),
            version,
            from_owner,
        });
        self.write(next, &feedback.id, digest).await
    }

    fn replay(&self, id: &str, digest: &str) -> Option<RevisionOutcome> {
        let entry = self.record.journal.iter().find(|e| e.id == id)?;
        Some(if entry.digest == digest {
            RevisionOutcome::Replayed
        } else {
            refused("identifiant de geste déjà utilisé pour un autre geste")
        })
    }

    fn change(&self, next: &mut GoalRecord, request: &GoalRequest) -> Result<(), &'static str> {
        let owner = &self.record.owner;
        let current = self.current();
        match &request.change {
            GoalChange::Revise {
                text,
                criteria,
                accord,
            } => {
                if &accord.source.author != owner || !identifier(&accord.source.id) {
                    return Err("révision sans accord du propriétaire");
                }
                if accord.base_version != current.version {
                    return Err("accord donné sur une version qui n'est plus la courante");
                }
                if !text_ok(text) || !criteria_ok(criteria) {
                    return Err("contrat invalide");
                }
                if next.versions.len() >= MAX_GOAL_VERSIONS {
                    return Err("nombre maximal de versions atteint");
                }
                let version = current.version + 1;
                // Un critère inchangé (même id, même texte) garde son atteinte ; les autres
                // sont rouverts.
                let carried: Vec<CriterionMet> = self
                    .met()
                    .filter(|m| {
                        let before = current.criteria.iter().find(|c| c.id == m.criterion);
                        criteria
                            .iter()
                            .any(|c| c.id == m.criterion && Some(c) == before)
                    })
                    .map(|m| CriterionMet {
                        version,
                        ..m.clone()
                    })
                    .collect();
                next.met.extend(carried);
                next.versions.push(GoalVersion {
                    version,
                    text: text.clone(),
                    criteria: criteria.clone(),
                    source: accord.source.clone(),
                    at_ms: request.at_ms,
                    replaces: Some(current.version),
                });
            }
            GoalChange::SetNextStep { text, origin } => {
                if !text_ok(text) {
                    return Err("prochain pas invalide");
                }
                if let BeliefOrigin::Person { source } = origin
                    && (!identifier(&source.id) || !identifier(&source.author))
                {
                    return Err("source invalide");
                }
                next.next_step = Some(NextStep {
                    text: text.clone(),
                    version: current.version,
                    origin: origin.clone(),
                    at_ms: request.at_ms,
                    status: NextStepStatus::Active,
                });
            }
            GoalChange::MarkCriterion {
                criterion,
                met,
                origin,
            } => {
                if !current.criteria.iter().any(|c| &c.id == criterion) {
                    return Err("critère inconnu de la version courante");
                }
                match origin {
                    BeliefOrigin::ModelClaim => {
                        return Err("le modèle seul n'atteste pas un critère");
                    }
                    BeliefOrigin::Person { source } if &source.author != owner => {
                        return Err("seul le propriétaire atteste un critère");
                    }
                    BeliefOrigin::Person { .. } | BeliefOrigin::Observation { .. } => {}
                }
                let version = current.version;
                next.met
                    .retain(|m| !(m.version == version && &m.criterion == criterion));
                if *met {
                    next.met.push(CriterionMet {
                        criterion: criterion.clone(),
                        version,
                        origin: origin.clone(),
                        at_ms: request.at_ms,
                    });
                }
            }
        }
        Ok(())
    }

    async fn write(
        &mut self,
        mut next: GoalRecord,
        id: &str,
        digest: String,
    ) -> Result<RevisionOutcome, RecoveryError<S::Error>> {
        if next.journal.len() >= MAX_GOAL_JOURNAL {
            return Ok(refused("journal des gestes plein"));
        }
        next.journal.push(JournalEntry {
            id: id.into(),
            digest,
        });
        next.revision = self
            .record
            .revision
            .checked_add(1)
            .ok_or(RecoveryError::RevisionExhausted)?;
        commit(self.store, Some(self.record.revision), &next).await?;
        self.record = next;
        Ok(RevisionOutcome::Applied)
    }
}

async fn commit<S: RecoveryStore>(
    store: &S,
    expected: Option<u64>,
    record: &GoalRecord,
) -> Result<(), RecoveryError<S::Error>> {
    let bytes = serde_json::to_vec(record).map_err(|_| RecoveryError::InvalidRecord)?;
    if bytes.len() > MAX_RECOVERY_BYTES {
        return Err(RecoveryError::TooLarge);
    }
    if !store
        .compare_and_swap(&record.key, expected, record.revision, &bytes)
        .await
        .map_err(RecoveryError::Store)?
    {
        return Err(RecoveryError::Conflict);
    }
    Ok(())
}
