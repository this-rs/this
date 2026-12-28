//! Les attributions d'une parole à un locuteur forment une chaîne immuable dans Obrain.
//!
//! L'échange garde l'auteur d'origine, tel qu'il a été observé. Chaque attribution est un
//! nœud à part, rattaché à la parole par la même empreinte que celle de l'échange : une
//! révision ajoute un nœud, elle n'en réécrit aucun. La version courante est la dernière.

use std::sync::Arc;

use obrain_common::types::{NodeId, PropertyKey, Value};
use obrain_core::graph::traits::{GraphStore, GraphStoreMut};
use obrain_substrate::SubstrateStore;
use this_harness::{
    ConversationIdentity, MemoryExchange, MemoryMessageRef, RevisionOutcome,
    SPEECH_ATTRIBUTION_CONTRACT, SpeechAttribution, SpeechAttributionRevision,
};

use crate::memoire_conversation::{
    check_memory_write, exchange_for_message, lock_memory, memory_substrate, message_key,
};
use crate::storage::ObrainStore;

/// Label réservé aux versions d'attribution de la mémoire.
pub const SPEECH_ATTRIBUTION_LABEL: &str = ":ThisSpeechAttribution";
const MESSAGE: &str = "_speech_attribution_message";
const ENTITY: &str = "_speech_attribution_entity";
const SCOPE: &str = "_speech_attribution_scope";
const DATA: &str = "_speech_attribution_data";

/// Nombre maximal de paroles dont une lecture rend l'attribution courante.
pub const SPEECH_ATTRIBUTION_READ_MAX: usize = 64;

pub struct ObrainSpeechAttributions {
    store: Arc<ObrainStore>,
}

impl ObrainSpeechAttributions {
    /// Utilise la même base Obrain que le magasin des échanges.
    pub fn new(store: Arc<ObrainStore>) -> Self {
        Self { store }
    }

    /// Ajoute une version à la chaîne de la parole, ou acquitte le rejeu exact du même geste.
    ///
    /// `attested` est l'échange que l'appelant a fait attester par l'hôte avant de prendre
    /// le verrou : s'il a changé entre-temps, rien n'est écrit.
    pub fn revise(
        &self,
        revision: &SpeechAttributionRevision,
        attested: Option<&MemoryExchange>,
    ) -> Result<RevisionOutcome, String> {
        if let Err(reason) = revision.validate() {
            return Ok(refused(reason));
        }
        let scope = scope_of(&revision.identity, &revision.message);
        let key = message_key(&scope, &revision.message.id)?;
        let _guard = lock_memory()?;
        check_memory_write(&self.store)?;
        let substrate = memory_substrate(&self.store)?;
        let Some(exchange) = exchange_for_message(&substrate, &scope, &revision.message.id)? else {
            return Ok(refused("attribution : parole absente du périmètre"));
        };
        if attested.is_some_and(|attested| *attested != exchange) {
            return Ok(refused(
                "attribution : parole modifiée pendant l'attestation",
            ));
        }
        let chain = chain(&substrate, &scope, &revision.message, &key)?;
        let version = revision.record();
        let expected = revision.expected_revision as usize;
        match chain.get(expected) {
            // La version qui suit celle attendue existe déjà : ce geste, ou un autre.
            Some(recorded) if *recorded == version => {
                self.store.commit_wal().map_err(|e| e.to_string())?;
                return Ok(RevisionOutcome::Replayed);
            }
            Some(_) => {
                return Ok(refused(
                    "attribution : la version attendue n'est plus courante",
                ));
            }
            None if chain.len() != expected => {
                return Ok(refused("attribution : version attendue inconnue"));
            }
            None => {}
        }
        let data = serde_json::to_string(&version).map_err(|e| format!("attribution : {e}"))?;
        // Une seule unité native : la version porte sa parole, son rang et sa preuve.
        let id = substrate.create_node_with_props(
            &[SPEECH_ATTRIBUTION_LABEL],
            &[
                (MESSAGE.into(), Value::from(key.as_str())),
                (ENTITY.into(), Value::from(scope.entity.as_str())),
                (SCOPE.into(), Value::from(scope.scope.as_str())),
                (DATA.into(), Value::from(data.as_str())),
            ],
        );
        if !id.is_valid() || read_version(&substrate, id)? != version {
            return Err("attribution : création incomplète".into());
        }
        self.store.commit_wal().map_err(|e| e.to_string())?;
        Ok(RevisionOutcome::Applied)
    }

    /// Toutes les versions d'une parole, de la première à la courante.
    pub fn history(
        &self,
        identity: &ConversationIdentity,
        message: &MemoryMessageRef,
    ) -> Result<Vec<SpeechAttribution>, String> {
        let scope = scope_of(identity, message);
        let key = message_key(&scope, &message.id)?;
        let _guard = lock_memory()?;
        let substrate = memory_substrate(&self.store)?;
        chain(&substrate, &scope, message, &key)
    }

    /// La version courante de chaque parole demandée qui en a une.
    pub fn current(
        &self,
        identity: &ConversationIdentity,
        messages: &[MemoryMessageRef],
    ) -> Result<Vec<SpeechAttribution>, String> {
        if messages.len() > SPEECH_ATTRIBUTION_READ_MAX {
            return Err("attribution : trop de paroles demandées".into());
        }
        let _guard = lock_memory()?;
        let substrate = memory_substrate(&self.store)?;
        let mut current = Vec::new();
        for message in messages {
            let scope = scope_of(identity, message);
            let key = message_key(&scope, &message.id)?;
            current.extend(chain(&substrate, &scope, message, &key)?.pop());
        }
        Ok(current)
    }
}

fn refused(reason: &str) -> RevisionOutcome {
    RevisionOutcome::Refused {
        reason: reason.into(),
    }
}

/// Le périmètre de la parole : l'entité et le périmètre de l'appelant, le fil de la parole.
fn scope_of(identity: &ConversationIdentity, message: &MemoryMessageRef) -> ConversationIdentity {
    ConversationIdentity {
        conversation: message.conversation.clone(),
        ..identity.clone()
    }
}

/// Relit la chaîne et refuse de la rendre si elle n'est pas celle de cette parole, version
/// après version. Une chaîne incohérente est une erreur, jamais une attribution au hasard.
fn chain(
    substrate: &SubstrateStore,
    scope: &ConversationIdentity,
    message: &MemoryMessageRef,
    key: &str,
) -> Result<Vec<SpeechAttribution>, String> {
    let mut versions: Vec<SpeechAttribution> = substrate
        .find_nodes_by_properties_for_label(
            SPEECH_ATTRIBUTION_LABEL,
            &[(MESSAGE, Value::from(key))],
        )
        .into_iter()
        .map(|id| read_version(substrate, id))
        .collect::<Result<_, _>>()?;
    versions.sort_unstable_by_key(|version| version.revision);
    for (index, version) in versions.iter().enumerate() {
        if version.contract != SPEECH_ATTRIBUTION_CONTRACT {
            // Écrite par un contrat que ce lecteur ne connaît pas : ne pas la deviner.
            return Err("attribution : version d'un contrat inconnu de ce lecteur".into());
        }
        if version.revision as usize != index + 1
            || version.message != *message
            || version.identity.entity != scope.entity
            || version.identity.scope != scope.scope
        {
            return Err("attribution : chaîne de versions incohérente".into());
        }
    }
    Ok(versions)
}

fn read_version(substrate: &SubstrateStore, id: NodeId) -> Result<SpeechAttribution, String> {
    let data = substrate
        .get_node_property(id, &PropertyKey::new(DATA))
        .ok_or_else(|| format!("contenu absent pour l'attribution {id:?}"))?;
    let text = data
        .as_str()
        .ok_or_else(|| format!("contenu invalide pour l'attribution {id:?}"))?;
    serde_json::from_str(text).map_err(|e| format!("attribution {id:?} illisible : {e}"))
}
