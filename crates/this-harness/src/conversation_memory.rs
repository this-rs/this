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

/// Un échange observé à la clôture d'un objectif. Les deux paroles gardent leurs rôles.
/// Une parole de l'assistant rapporte ce qu'il a dit, sans valider ses affirmations.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MemoryExchange {
    pub identity: ConversationIdentity,
    pub input_id: u64,
    pub at_ms: u64,
    pub user: String,
    pub assistant: Option<String>,
    pub stop: Stop,
}

/// La demande réellement consommée par la file, avec le périmètre fixé à l'ouverture.
#[derive(Clone, Copy, Debug)]
pub struct MemoryQuery<'a> {
    pub identity: &'a ConversationIdentity,
    pub text: &'a str,
}

/// Stockage et recherche de la mémoire des discussions.
///
/// Une observation est idempotente sous (identity, input_id). Le stockage applique le
/// périmètre avant de classer les souvenirs et les rend dans l'ordre de lecture voulu.
#[async_trait(?Send)]
pub trait ConversationMemory {
    async fn observe(&self, exchange: &MemoryExchange) -> Result<(), String>;
    async fn recall(&self, query: &MemoryQuery<'_>) -> Result<Vec<MemoryExchange>, String>;
}

/// Formate des données sources pour un seul appel au modèle.
pub(crate) fn render(
    query: &MemoryQuery<'_>,
    input_id: u64,
    exchanges: Vec<MemoryExchange>,
    nonce: &str,
) -> Option<String> {
    let max_chars = this_agent::untrusted::DEFAULT_MAX_CHARS;
    let mut chars_left = max_chars - 4; // crochets JSON, retours à la ligne
    let mut sources = Vec::new();
    let mut abridged = false;
    for mut exchange in exchanges
        .into_iter()
        .filter(|exchange| {
            let source = &exchange.identity;
            source.entity == query.identity.entity
                && source.scope == query.identity.scope
                && (source != query.identity || exchange.input_id != input_id)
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

fn clip(text: &mut String, max_chars: usize) -> bool {
    let Some((byte, _)) = text.char_indices().nth(max_chars) else {
        return false;
    };
    text.truncate(byte);
    text.push('…');
    true
}
