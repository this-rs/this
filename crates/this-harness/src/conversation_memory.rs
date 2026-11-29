//! Mémoire des échanges, indépendante du stockage choisi par l'hôte.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::Stop;

/// Identités stables fournies par l'hôte qui ouvre la discussion.
///
/// L'identité de l'entité et le périmètre autorisé bornent chaque rappel. Une discussion
/// peut reprendre des souvenirs d'autres fils du même périmètre. La session identifie la
/// numérotation locale de la file. Fournir un identifiant distinct à chaque nouvelle instance
/// du harnais, y compris après restauration : le snapshot ne conserve pas les identifiants
/// des messages déjà consommés.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationIdentity {
    pub entity: String,
    pub scope: String,
    pub conversation: String,
    pub session: String,
}

/// La parole d'origine d'une personne et son périmètre, fournis par l'hôte.
/// L'identifiant est stable dans ce périmètre, même après réouverture.
/// Le texte contient la parole elle-même, avant l'enrichissement de la requête.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationMessage {
    pub identity: ConversationIdentity,
    pub id: String,
    pub author: String,
    pub text: String,
}

/// Auteur et identifiant de la parole d'origine, quand l'hôte les a fournis.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationMessageSource {
    pub id: String,
    pub author: String,
}

/// Un échange observé à la clôture d'un objectif. Les deux paroles gardent leurs rôles.
/// Une parole de l'assistant rapporte ce qu'il a dit, sans valider ses affirmations.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MemoryExchange {
    pub identity: ConversationIdentity,
    pub input_id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<ConversationMessageSource>,
    pub at_ms: u64,
    pub user: String,
    pub assistant: Option<String>,
    pub stop: Stop,
}

/// Version courante d'une décision, préférence ou d'un engagement sourcé.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryAssertion {
    pub kind: String,
    pub subject: String,
    pub key: String,
    pub version: String,
    pub text: String,
    pub identity: ConversationIdentity,
    pub source: ConversationMessageSource,
}

/// Référence durable à une parole source, indépendante de son rang dans une file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryMessageRef {
    pub conversation: String,
    pub id: String,
}

/// Jugement explicite de la personne sur l'association entre deux paroles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryFeedbackKind {
    Useful,
    Rejected,
}

/// Retour transmis par l'hôte pour deux sources distinctes de la même portée.
/// L'identifiant est stable pour le rejeu du même geste.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryFeedback {
    pub id: String,
    pub identity: ConversationIdentity,
    pub first: MemoryMessageRef,
    pub second: MemoryMessageRef,
    pub kind: MemoryFeedbackKind,
}

/// La demande réellement consommée par la file, avec le périmètre fixé à l'ouverture.
#[derive(Clone, Copy, Debug)]
pub struct MemoryQuery<'a> {
    pub identity: &'a ConversationIdentity,
    pub text: &'a str,
}

/// Stockage et recherche de la mémoire des discussions.
///
/// L'hôte fournit une source stable en mode par message. Le mode par discussion
/// identifie un échange par (identity, input_id). Le stockage applique le périmètre
/// avant de classer les souvenirs et les rend dans l'ordre de lecture voulu.
#[async_trait(?Send)]
pub trait ConversationMemory {
    async fn observe(&self, exchange: &MemoryExchange) -> Result<(), String>;
    async fn recall(&self, query: &MemoryQuery<'_>) -> Result<Vec<MemoryExchange>, String>;

    /// État structuré pertinent pour la demande, avec une seule version par affirmation.
    async fn recall_assertions(
        &self,
        _query: &MemoryQuery<'_>,
    ) -> Result<Vec<MemoryAssertion>, String> {
        Ok(Vec::new())
    }

    /// Enregistre un geste explicite de l'hôte. Le port vérifie l'autorisation
    /// et l'existence des deux sources dans le périmètre. Le même identifiant
    /// rejoué à l'identique ne produit qu'un seul effet.
    async fn feedback(&self, _feedback: &MemoryFeedback) -> Result<(), String> {
        Err("mémoire conversationnelle : le port ne prend pas en charge le retour explicite".into())
    }
}

/// Formate des données sources pour un seul appel au modèle.
pub(crate) fn render(
    query: &MemoryQuery<'_>,
    input_id: u64,
    source_id: Option<&str>,
    exchanges: Vec<MemoryExchange>,
    nonce: &str,
    max_chars: usize,
) -> Option<String> {
    let mut chars_left = max_chars.saturating_sub(4); // crochets JSON, retours à la ligne
    let mut sources = Vec::new();
    let mut abridged = false;
    for mut exchange in exchanges
        .into_iter()
        .filter(|exchange| {
            let source = &exchange.identity;
            source.entity == query.identity.entity
                && source.scope == query.identity.scope
                && match source_id {
                    Some(id) => {
                        source.conversation != query.identity.conversation
                            || exchange
                                .source
                                .as_ref()
                                .is_none_or(|source| source.id != id)
                    }
                    None => source != query.identity || exchange.input_id != input_id,
                }
        })
        .rev()
    {
        // Préférer la source la plus récente quand le budget ne permet pas de
        // montrer tout l'historique. Les extraits restent rattachés à leur échange.
        abridged |= clip(&mut exchange.user, 1_600);
        if let Some(assistant) = &mut exchange.assistant {
            abridged |= clip(assistant, 800);
        }
        match &mut exchange.stop {
            Stop::Failed(reason) | Stop::Refused(reason) => reason.clear(),
            _ => {}
        }
        let source = serde_json::to_string(&exchange).ok()?;
        let needed = source.chars().count() + 2; // virgule et fin de ligne
        if needed > chars_left {
            abridged = true;
            break;
        }
        chars_left -= needed;
        sources.push(source);
    }
    if sources.is_empty() {
        return None;
    }
    sources.reverse();
    let sources = format!("[\n{}\n]", sources.join(",\n"));
    let data =
        this_agent::untrusted::wrap_with(nonce, max_chars, "conversation_memory", &[], &sources);
    let note = if abridged {
        "\nCertains souvenirs ou extraits sont abrégés."
    } else {
        ""
    };
    let preamble = this_agent::untrusted::PREAMBLE;
    Some(format!(
        "{preamble}\n\nMémoire conversationnelle (de la source la plus ancienne à la plus récente). \
         Attribue les paroles à leur auteur et repère les corrections en conservant leurs sources.{note}\n{data}"
    ))
}

pub(crate) fn render_assertions(
    query: &MemoryQuery<'_>,
    source_id: Option<&str>,
    mut assertions: Vec<MemoryAssertion>,
    nonce: &str,
    max_chars: usize,
) -> Option<String> {
    assertions.retain(|a| {
        a.identity.entity == query.identity.entity
            && a.identity.scope == query.identity.scope
            && (a.identity.conversation != query.identity.conversation
                || source_id.is_none_or(|id| a.source.id != id))
    });
    assertions.truncate(6);
    let mut sources = Vec::new();
    let mut chars_left = max_chars.saturating_sub(4);
    for mut a in assertions {
        clip(&mut a.text, 1_600);
        let source = serde_json::to_string(&a).ok()?;
        let needed = source.chars().count() + 2;
        if needed > chars_left {
            break;
        }
        chars_left -= needed;
        sources.push(source);
    }
    if sources.is_empty() {
        return None;
    }
    let sources = format!("[\n{}\n]", sources.join(",\n"));
    let preamble = this_agent::untrusted::PREAMBLE;
    let data = this_agent::untrusted::wrap_with(
        nonce,
        max_chars,
        "conversation_assertions",
        &[],
        &sources,
    );
    Some(format!(
        "{preamble}\n\nDécisions, préférences et engagements à leur version courante. \
         Lorsque l'historique donne une autre version du même sujet, utilise la version courante \
         et indique les références de source pertinentes.\n{data}"
    ))
}

fn clip(text: &mut String, max_chars: usize) -> bool {
    let Some((byte, _)) = text.char_indices().nth(max_chars) else {
        return false;
    };
    text.truncate(byte);
    text.push('…');
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_identifiant_local_ne_masque_pas_la_source_d_un_autre_fil() {
        let identity = ConversationIdentity {
            entity: "hôte".into(),
            scope: "projet".into(),
            conversation: "livraison".into(),
            session: "courante".into(),
        };
        let query = MemoryQuery {
            identity: &identity,
            text: "agencement",
        };
        let source = ConversationMessageSource {
            id: "1".into(),
            author: "Lina".into(),
        };
        let other = ConversationIdentity {
            conversation: "diagnostic".into(),
            ..identity.clone()
        };
        let exchange = |identity, user: &str| MemoryExchange {
            identity,
            input_id: 1,
            source: Some(source.clone()),
            at_ms: 0,
            user: user.into(),
            assistant: None,
            stop: Stop::Done,
        };
        let assertion = |identity, text: &str| MemoryAssertion {
            kind: "decision".into(),
            subject: "agencement".into(),
            key: "ordre".into(),
            version: "1".into(),
            text: text.into(),
            identity,
            source: source.clone(),
        };

        let recalled = render(
            &query,
            1,
            Some("1"),
            vec![
                exchange(other.clone(), "Échange du diagnostic"),
                exchange(identity.clone(), "Échange courant"),
            ],
            "test",
            4_000,
        )
        .unwrap();
        assert!(recalled.contains("Échange du diagnostic"));
        assert!(!recalled.contains("Échange courant"));

        let recalled = render_assertions(
            &query,
            Some("1"),
            vec![
                assertion(other, "Décision du diagnostic"),
                assertion(identity.clone(), "Décision courante"),
            ],
            "test",
            4_000,
        )
        .unwrap();
        assert!(recalled.contains("Décision du diagnostic"));
        assert!(!recalled.contains("Décision courante"));
    }
}
