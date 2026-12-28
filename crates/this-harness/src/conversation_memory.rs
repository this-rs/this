//! Mémoire des échanges, indépendante du stockage choisi par l'hôte.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::Stop;
use crate::speech_attribution::{
    SPEAKER_NOTE, SpeechAttribution, SpeechAttributionRevision, speaker_json,
};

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

/// Statut d'une version de croyance. Un statut inconnu (version future) se lit `Unknown`
/// et n'est jamais traité comme actif.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BeliefStatus {
    /// Version courante, rappelable et renforçable.
    Active,
    /// Remplacée par une version plus récente (`superseded_by`).
    Superseded,
    /// Retirée sans remplaçant, avec un motif. Consultable, non rappelée.
    Invalidated,
    /// Statut inconnu de ce lecteur.
    #[serde(other)]
    Unknown,
}

impl BeliefStatus {
    /// Seule la version `Active` est rappelée et peut être renforcée.
    pub fn is_active(self) -> bool {
        matches!(self, Self::Active)
    }
}

/// D'où vient une croyance. Le modèle seul ne produit jamais une croyance qui écrit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BeliefOrigin {
    /// Parole de la personne, attestée par un extrait verbatim de son message.
    Person { source: ConversationMessageSource },
    /// Constat d'un outil du run courant, prouvé par son empreinte de sortie.
    Observation {
        tool: String,
        step_index: u32,
        out_hash: String,
        level: ProofLevel,
    },
    /// Affirmation du modèle : jamais acceptée pour écrire, gardée pour journaliser un refus.
    ModelClaim,
}

/// Niveau de preuve d'une observation, dérivé par le harnais (jamais déclaré par le modèle).
/// `Read` prouve un souvenir ; `Write` (effet réel, `before ≠ after`) prouve une action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProofLevel {
    Read,
    Write,
}

/// Identité d'une croyance dans son périmètre : sujet et clé stables.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BeliefKey {
    pub subject: String,
    pub key: String,
}

/// Une version d'une croyance. La chaîne de versions est immuable : une révision ajoute une
/// version, elle ne réécrit jamais une version existante.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BeliefRecord {
    pub key: BeliefKey,
    pub version: String,
    pub text: String,
    pub kind: String,
    pub status: BeliefStatus,
    pub origin: BeliefOrigin,
    /// Horloge du harnais, jamais celle du modèle.
    pub recorded_at_ms: u64,
    /// Dernière confirmation observée, le cas échéant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validated_at_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub superseded_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invalidated_reason: Option<String>,
}

/// Opération de révision demandée par l'hôte à partir d'une proposition du modèle.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BeliefOp {
    Supersede {
        previous_version: String,
        replacement_text: String,
    },
    Invalidate {
        version: String,
        reason: String,
    },
    Confirm {
        version: String,
    },
}

/// Une révision prête à être appliquée. Le harnais a déjà prouvé `origin` contre le run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BeliefRevision {
    pub identity: ConversationIdentity,
    pub key: BeliefKey,
    pub op: BeliefOp,
    pub origin: BeliefOrigin,
    pub at_ms: u64,
}

/// Issue d'une révision. Un rejeu identique ne produit qu'un seul effet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RevisionOutcome {
    Applied,
    Refused { reason: String },
    Replayed,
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

    /// Comme `observe`, avec une preuve d'ordre locale : la réponse complète a
    /// été livrée au puits d'événements avant la capture de `next_input_id`.
    /// Une entrée d'identifiant inférieur était déjà en file ; elle ne peut pas
    /// attester une reprise de cette réponse. La session doit être unique et les
    /// identifiants croissants. Ce n'est pas une preuve de lecture humaine.
    /// Les adaptateurs qui masquent/copient l'échange doivent transmettre aussi
    /// cette frontière pour activer les liens réponse→entrée. Par défaut, aucune
    /// preuve n'est transmise : les hôtes existants conservent `observe` inchangé.
    async fn observe_published(
        &self,
        exchange: &MemoryExchange,
        _next_input_id: u64,
    ) -> Result<(), String> {
        self.observe(exchange).await
    }

    async fn recall(&self, query: &MemoryQuery<'_>) -> Result<Vec<MemoryExchange>, String>;

    /// Omet du contexte modèle les identifiants internes répétés. Le choix des
    /// souvenirs, la provenance durable et le format du port restent les mêmes.
    fn compact_prompt(&self) -> bool {
        false
    }

    /// Recompute this projection per model call; never freeze it in the prompt prefix.
    /// Use for recall whose activation or authorization can change without a new transcript.
    fn volatile_recall(&self) -> bool {
        false
    }

    /// État structuré pertinent pour la demande, avec une seule version par affirmation.
    /// Contrat : ne rend que des versions `Active` ; une version remplacée ou invalidée n'entre
    /// jamais dans le rappel automatique (elle reste consultable via `belief_history`).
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

    /// Vrai si le port applique les révisions de croyance (`revise_belief`). Faux par défaut :
    /// dans ce cas le harnais n'expose pas les outils de révision et n'appelle aucune des deux
    /// méthodes suivantes, la requête reste identique à celle d'avant leur ajout.
    fn supports_belief_revision(&self) -> bool {
        false
    }

    /// Applique une révision prouvée par le harnais. Le port ne décide pas de la preuve : il
    /// vérifie que l'origine est au moins aussi forte que la version courante, puis ajoute une
    /// version à la chaîne. Il ne réécrit jamais une version existante.
    async fn revise_belief(&self, _revision: &BeliefRevision) -> Result<RevisionOutcome, String> {
        Err(
            "mémoire conversationnelle : le port ne prend pas en charge la révision de croyance"
                .into(),
        )
    }

    /// Chaîne complète des versions d'une croyance, y compris les versions non actives, dans
    /// l'ordre d'enregistrement. Consultable, mais jamais rappelée automatiquement.
    async fn belief_history(
        &self,
        _query: &MemoryQuery<'_>,
        _key: &BeliefKey,
    ) -> Result<Vec<BeliefRecord>, String> {
        Ok(Vec::new())
    }

    /// Vrai si le port tient les attributions de locuteur (voir [`crate::SpeechAttribution`]).
    /// Faux par défaut : le harnais n'appelle alors aucune des trois méthodes suivantes et la
    /// requête reste identique à celle d'avant leur ajout.
    fn supports_speech_attribution(&self) -> bool {
        false
    }

    /// Ajoute une version à la chaîne d'attribution d'une parole source. Le port vérifie que
    /// la parole existe dans le périmètre et que `expected_revision` est bien la version
    /// courante ; il ne réécrit ni l'échange ni une version existante. Le même geste rejoué à
    /// l'identique ne produit qu'un seul effet.
    async fn attribute_speech(
        &self,
        _revision: &SpeechAttributionRevision,
    ) -> Result<RevisionOutcome, String> {
        Err(
            "mémoire conversationnelle : le port ne prend pas en charge l'attribution des locuteurs"
                .into(),
        )
    }

    /// Version courante de l'attribution de chaque parole demandée, dans le périmètre de la
    /// demande. Une parole sans attribution est absente du résultat.
    async fn speech_attributions(
        &self,
        _query: &MemoryQuery<'_>,
        _messages: &[MemoryMessageRef],
    ) -> Result<Vec<SpeechAttribution>, String> {
        Ok(Vec::new())
    }

    /// Chaîne complète des attributions d'une parole, de la première à la courante.
    /// Consultable, jamais rappelée automatiquement.
    async fn speech_attribution_history(
        &self,
        _query: &MemoryQuery<'_>,
        _message: &MemoryMessageRef,
    ) -> Result<Vec<SpeechAttribution>, String> {
        Ok(Vec::new())
    }
}

/// Les attributions utilisables pour cette demande, par parole : celles de son entité et de
/// son périmètre, et pour une même parole la version la plus récente.
fn speakers<'a>(
    query: &MemoryQuery<'_>,
    attributions: &'a [SpeechAttribution],
) -> std::collections::HashMap<(&'a str, &'a str), &'a SpeechAttribution> {
    let mut speakers = std::collections::HashMap::new();
    for attribution in attributions {
        if attribution.identity.entity != query.identity.entity
            || attribution.identity.scope != query.identity.scope
        {
            continue;
        }
        let key = (
            attribution.message.conversation.as_str(),
            attribution.message.id.as_str(),
        );
        let current = speakers.entry(key).or_insert(attribution);
        if attribution.revision > current.revision {
            *current = attribution;
        }
    }
    speakers
}

/// Remplace l'auteur d'origine d'une source par son attribution courante.
fn attributed(
    mut value: serde_json::Value,
    attribution: &SpeechAttribution,
    compact: bool,
) -> serde_json::Value {
    if let Some(source) = value.get_mut("source").and_then(|s| s.as_object_mut()) {
        source.remove("author");
    }
    value["speaker"] = speaker_json(attribution, compact);
    value
}

/// Formate des données sources pour un seul appel au modèle.
/// Filtre de la composition par socle ([`crate::ContextPlacement::Persisted`]) : ne rendre
/// que ce qui n'a jamais été montré, et pas les échanges de la conversation en cours.
#[derive(Debug, Default)]
pub(crate) struct Filtre {
    /// Les souvenirs (JSON d'origine) déjà entrés dans le fil.
    pub(crate) vus: std::collections::HashSet<String>,
    /// Exclure les échanges de la conversation en cours : le fil les porte déjà.
    pub(crate) hors_conversation_courante: bool,
    /// Les souvenirs rendus par cet appel.
    pub(crate) montres: Vec<String>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render(
    query: &MemoryQuery<'_>,
    input_id: u64,
    source_id: Option<&str>,
    exchanges: Vec<MemoryExchange>,
    nonce: &str,
    max_chars: usize,
    compact: bool,
    attributions: &[SpeechAttribution],
    mut filtre: Option<&mut Filtre>,
) -> Option<String> {
    let mut chars_left = max_chars.saturating_sub(4); // crochets JSON, retours à la ligne
    let mut sources = Vec::new();
    let mut abridged = false;
    let speakers = speakers(query, attributions);
    let mut attribue = false;
    let hors_courante = filtre
        .as_ref()
        .is_some_and(|f| f.hors_conversation_courante);
    for mut exchange in exchanges
        .into_iter()
        .filter(|exchange| {
            let source = &exchange.identity;
            !(hors_courante && source.conversation == query.identity.conversation)
                && source.entity == query.identity.entity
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
        // L'attribution courante de la parole, si le port en tient une : elle entre dans la
        // forme d'origine, donc une correction se montre même si le souvenir l'a déjà été.
        let speaker = exchange.source.as_ref().and_then(|source| {
            speakers
                .get(&(exchange.identity.conversation.as_str(), source.id.as_str()))
                .copied()
        });
        let original = match speaker {
            None => serde_json::to_string(&exchange).ok()?,
            Some(attribution) => {
                attributed(serde_json::to_value(&exchange).ok()?, attribution, false).to_string()
            }
        };
        if let Some(f) = filtre.as_deref_mut()
            && f.vus.contains(&original)
        {
            continue;
        }
        let needed = original.chars().count() + 2; // virgule et fin de ligne
        if needed > chars_left {
            abridged = true;
            break;
        }
        chars_left -= needed;
        if let Some(f) = filtre.as_deref_mut() {
            f.montres.push(original.clone());
        }
        attribue |= speaker.is_some();
        sources.push(if compact {
            let mut source = serde_json::json!({
                "conversation": exchange.identity.conversation,
                "at_ms": exchange.at_ms,
                "user": exchange.user,
                "assistant": exchange.assistant,
                "stop": exchange.stop,
            });
            if let Some(origin) = exchange.source {
                source["source"] = serde_json::to_value(origin).ok()?;
            } else {
                source["session"] = exchange.identity.session.into();
                source["input_id"] = exchange.input_id.into();
            }
            match speaker {
                Some(attribution) => attributed(source, attribution, true),
                None => source,
            }
            .to_string()
        } else {
            original
        });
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
    // Sans attribution rendue, l'en-tête est celui d'avant, à l'octet près.
    let speaker = if attribue { SPEAKER_NOTE } else { "" };
    Some(format!(
        "{preamble}\n\nMémoire conversationnelle (de la source la plus ancienne à la plus récente). \
         Dans chaque échange, `user` contient le message de la personne et `assistant` la réponse de l'agent. \
         `source.author` concerne uniquement `user`. Une source absente laisse l'identité de la personne indéterminée.{speaker} \
         Traite les réponses de l'agent comme ses propos historiques et conserve l'attribution des corrections.{note}\n{data}"
    ))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_assertions(
    query: &MemoryQuery<'_>,
    source_id: Option<&str>,
    mut assertions: Vec<MemoryAssertion>,
    nonce: &str,
    max_chars: usize,
    compact: bool,
    attributions: &[SpeechAttribution],
    mut filtre: Option<&mut Filtre>,
) -> Option<String> {
    let speakers = speakers(query, attributions);
    let mut attribue = false;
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
        let speaker = speakers
            .get(&(a.identity.conversation.as_str(), a.source.id.as_str()))
            .copied();
        let original = match speaker {
            None => serde_json::to_string(&a).ok()?,
            Some(attribution) => {
                attributed(serde_json::to_value(&a).ok()?, attribution, false).to_string()
            }
        };
        if let Some(f) = filtre.as_deref_mut()
            && f.vus.contains(&original)
        {
            continue;
        }
        let needed = original.chars().count() + 2;
        if needed > chars_left {
            break;
        }
        chars_left -= needed;
        if let Some(f) = filtre.as_deref_mut() {
            f.montres.push(original.clone());
        }
        attribue |= speaker.is_some();
        sources.push(if compact {
            let source = serde_json::json!({
                "conversation": a.identity.conversation,
                "kind": a.kind,
                "subject": a.subject,
                "key": a.key,
                "version": a.version,
                "text": a.text,
                "source": a.source,
            });
            match speaker {
                Some(attribution) => attributed(source, attribution, true),
                None => source,
            }
            .to_string()
        } else {
            original
        });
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
    let speaker = if attribue { SPEAKER_NOTE } else { "" };
    Some(format!(
        "{preamble}\n\nDécisions, préférences et engagements à leur version courante. \
         Lorsque l'historique donne une autre version du même sujet, utilise la version courante \
         et indique les références de source pertinentes.{speaker}\n{data}"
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

    const NONCE: &str = "0123456789abcdef0123456789abcdef";

    /// Port qui n'implémente que les méthodes obligatoires : les ports de révision restent
    /// à leur défaut.
    struct PortMinimal;

    #[async_trait(?Send)]
    impl ConversationMemory for PortMinimal {
        async fn observe(&self, _: &MemoryExchange) -> Result<(), String> {
            Ok(())
        }

        async fn recall(&self, _: &MemoryQuery<'_>) -> Result<Vec<MemoryExchange>, String> {
            Ok(Vec::new())
        }
    }

    #[test]
    fn un_statut_inconnu_se_lit_unknown_et_n_est_jamais_actif() {
        let statut: BeliefStatus = serde_json::from_str("\"gelee_future\"").unwrap();
        assert_eq!(statut, BeliefStatus::Unknown);
        assert!(!statut.is_active());
        assert!(BeliefStatus::Active.is_active());
        for connu in [
            BeliefStatus::Superseded,
            BeliefStatus::Invalidated,
            BeliefStatus::Unknown,
        ] {
            assert!(!connu.is_active());
        }
    }

    #[test]
    fn le_niveau_write_l_emporte_sur_read() {
        assert!(ProofLevel::Write > ProofLevel::Read);
        assert_eq!(
            serde_json::to_string(&ProofLevel::Write).unwrap(),
            "\"write\""
        );
    }

    #[test]
    fn un_port_sans_revision_garde_les_defauts_neutres() {
        let identity = ConversationIdentity {
            entity: "hôte".into(),
            scope: "projet".into(),
            conversation: "fil".into(),
            session: "session".into(),
        };
        let query = MemoryQuery {
            identity: &identity,
            text: "question",
        };
        let key = BeliefKey {
            subject: "livraison".into(),
            key: "date".into(),
        };
        let port = PortMinimal;
        assert!(!port.supports_belief_revision());
        let revision = BeliefRevision {
            identity: identity.clone(),
            key: key.clone(),
            op: BeliefOp::Confirm {
                version: "v1".into(),
            },
            origin: BeliefOrigin::ModelClaim,
            at_ms: 1,
        };
        let refus = futures::executor::block_on(port.revise_belief(&revision)).unwrap_err();
        assert!(refus.contains("révision de croyance"));
        let historique = futures::executor::block_on(port.belief_history(&query, &key)).unwrap();
        assert!(historique.is_empty());

        // Même neutralité pour l'attribution des locuteurs : rien n'est tenu, rien n'est écrit.
        assert!(!port.supports_speech_attribution());
        let parole = MemoryMessageRef {
            conversation: "fil".into(),
            id: "m1".into(),
        };
        let attribution = SpeechAttributionRevision {
            identity: identity.clone(),
            message: parole.clone(),
            expected_revision: 0,
            track: None,
            segment: None,
            recognition: crate::SpeakerRecognition::Unknown,
            attested_by: "empreinte vocale".into(),
            at_ms: 1,
            reason: None,
        };
        let refus = futures::executor::block_on(port.attribute_speech(&attribution)).unwrap_err();
        assert!(refus.contains("attribution des locuteurs"));
        let courantes = futures::executor::block_on(
            port.speech_attributions(&query, std::slice::from_ref(&parole)),
        )
        .unwrap();
        assert!(courantes.is_empty());
        let chaine =
            futures::executor::block_on(port.speech_attribution_history(&query, &parole)).unwrap();
        assert!(chaine.is_empty());
    }

    #[test]
    fn les_propos_de_l_agent_ne_prennent_pas_l_auteur_de_la_source_humaine() {
        let identity = ConversationIdentity {
            entity: "hôte".into(),
            scope: "projet".into(),
            conversation: "atelier".into(),
            session: "session".into(),
        };
        let query = MemoryQuery {
            identity: &identity,
            text: "Qui a proposé le bleu ?",
        };
        let echange = MemoryExchange {
            identity: identity.clone(),
            input_id: 1,
            source: Some(ConversationMessageSource {
                id: "message-1".into(),
                author: "Lina".into(),
            }),
            at_ms: 10,
            user: "Je retiens l'ocre.".into(),
            assistant: Some("J'avais proposé le bleu.".into()),
            stop: Stop::Done,
        };
        let ancien = MemoryExchange {
            input_id: 2,
            source: None,
            at_ms: 20,
            user: "Je maintiens l'ocre.".into(),
            assistant: None,
            ..echange.clone()
        };
        let echanges = vec![echange, ancien];
        let rendu = render(
            &query,
            3,
            None,
            echanges.clone(),
            NONCE,
            4_000,
            false,
            &[],
            None,
        )
        .unwrap();
        let (entete, donnees) = rendu
            .split_once(
                format!("<untrusted_data id=\"{NONCE}\" source=\"conversation_memory\">\n")
                    .as_str(),
            )
            .unwrap();
        assert!(entete.contains("`user` contient le message de la personne"));
        assert!(entete.contains("`assistant` la réponse de l'agent"));
        assert!(entete.contains("`source.author` concerne uniquement `user`"));
        assert!(
            entete.contains("Une source absente laisse l'identité de la personne indéterminée.")
        );
        let json = donnees
            .strip_suffix(format!("\n</untrusted_data id=\"{NONCE}\">").as_str())
            .unwrap();
        let sources: Vec<MemoryExchange> = serde_json::from_str(json).unwrap();
        assert_eq!(sources[0].source.as_ref().unwrap().author, "Lina");
        assert_eq!(sources[0].user, "Je retiens l'ocre.");
        assert_eq!(
            sources[0].assistant.as_deref(),
            Some("J'avais proposé le bleu.")
        );
        assert_eq!(sources[1].source, None);
        assert_eq!(sources[1].user, "Je maintiens l'ocre.");
        assert_eq!(sources[1].assistant, None);

        let budget = serde_json::to_string(&echanges[1]).unwrap().chars().count() + 6;
        let court = render(
            &query,
            3,
            None,
            echanges.clone(),
            NONCE,
            budget,
            true,
            &[],
            None,
        )
        .unwrap();
        assert!(court.contains("Je maintiens l'ocre.") && !court.contains("Je retiens l'ocre."));

        let compact = render(&query, 3, None, echanges, NONCE, 4_000, true, &[], None).unwrap();
        assert!(compact.len() < rendu.len());
        let (_, donnees) = compact
            .split_once("source=\"conversation_memory\">\n")
            .unwrap();
        let (donnees, _) = donnees.rsplit_once("\n</untrusted_data").unwrap();
        let sources: Vec<serde_json::Value> = serde_json::from_str(donnees).unwrap();
        assert_eq!(sources.len(), 2);
        assert_eq!(sources[0]["conversation"], "atelier");
        assert_eq!(
            sources[0]["source"],
            serde_json::json!({"id": "message-1", "author": "Lina"})
        );
        assert_eq!(sources[0]["user"], "Je retiens l'ocre.");
        assert_eq!(sources[0]["assistant"], "J'avais proposé le bleu.");
        assert!(sources[0].get("identity").is_none());
        assert!(sources[1].get("source").is_none());
        assert_eq!(sources[1]["session"], "session");
        assert_eq!(sources[1]["input_id"], 2);
    }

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
            NONCE,
            4_000,
            false,
            &[],
            None,
        )
        .unwrap();
        assert!(recalled.contains("Échange du diagnostic"));
        assert!(!recalled.contains("Échange courant"));

        let assertions = vec![
            assertion(other, "Décision du diagnostic"),
            assertion(identity.clone(), "Décision courante"),
        ];
        let recalled = render_assertions(
            &query,
            Some("1"),
            assertions.clone(),
            NONCE,
            4_000,
            false,
            &[],
            None,
        )
        .unwrap();
        assert!(recalled.contains("Décision du diagnostic"));
        assert!(!recalled.contains("Décision courante"));
        let compact =
            render_assertions(&query, Some("1"), assertions, NONCE, 4_000, true, &[], None)
                .unwrap();
        assert!(compact.len() < recalled.len());
        let (_, donnees) = compact
            .split_once("source=\"conversation_assertions\">\n")
            .unwrap();
        let donnees = donnees
            .strip_suffix(format!("\n</untrusted_data id=\"{NONCE}\">").as_str())
            .unwrap();
        let sources: Vec<serde_json::Value> = serde_json::from_str(donnees).unwrap();
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0]["text"], "Décision du diagnostic");
        assert_eq!(sources[0]["conversation"], "diagnostic");
        assert_eq!(
            sources[0]["source"],
            serde_json::json!({"id": "1", "author": "Lina"})
        );
    }

    fn attribution_de(
        identity: &ConversationIdentity,
        message: &str,
        revision: u32,
        nom: &str,
    ) -> SpeechAttribution {
        SpeechAttribution {
            contract: crate::SPEECH_ATTRIBUTION_CONTRACT,
            identity: identity.clone(),
            message: MemoryMessageRef {
                conversation: identity.conversation.clone(),
                id: message.into(),
            },
            revision,
            track: None,
            segment: None,
            recognition: crate::SpeakerRecognition::Confirmed {
                person: crate::SpeakerPerson {
                    id: format!("p-{nom}"),
                    name: nom.into(),
                },
            },
            attested_by: "empreinte vocale".into(),
            at_ms: 5,
            reason: None,
        }
    }

    #[test]
    fn une_attribution_remplace_l_auteur_et_seule_celle_du_perimetre_compte() {
        let source = ConversationIdentity {
            entity: "hôte".into(),
            scope: "projet".into(),
            conversation: "atelier".into(),
            session: "session".into(),
        };
        let ici = ConversationIdentity {
            conversation: "bureau".into(),
            ..source.clone()
        };
        let query = MemoryQuery {
            identity: &ici,
            text: "Qui retient l'ocre ?",
        };
        let echange = |id: &str, texte: &str| MemoryExchange {
            identity: source.clone(),
            input_id: 1,
            source: Some(ConversationMessageSource {
                id: id.into(),
                author: "utilisateur".into(),
            }),
            at_ms: 10,
            user: texte.into(),
            assistant: None,
            stop: Stop::Done,
        };
        let echanges = vec![
            echange("m1", "Je retiens l'ocre."),
            echange("m2", "Moi le bleu."),
        ];
        let rendre = |attributions: &[SpeechAttribution], compact: bool| {
            render(
                &query,
                9,
                None,
                echanges.clone(),
                NONCE,
                4_000,
                compact,
                attributions,
                None,
            )
            .unwrap()
        };
        let lire = |rendu: &str| -> Vec<serde_json::Value> {
            let (_, donnees) = rendu
                .split_once("source=\"conversation_memory\">\n")
                .unwrap();
            let (donnees, _) = donnees.rsplit_once("\n</untrusted_data").unwrap();
            serde_json::from_str(donnees).unwrap()
        };
        let sans = rendre(&[], false);
        assert!(!sans.contains("speaker"));

        // Une attribution d'un autre périmètre ou d'une autre entité, qu'un port rendrait par
        // erreur, ne change pas un octet du rappel.
        let mut autre_perimetre = attribution_de(&source, "m1", 3, "Intrus");
        autre_perimetre.identity.scope = "autre-projet".into();
        let mut autre_entite = attribution_de(&source, "m1", 3, "Intrus");
        autre_entite.identity.entity = "autre-hôte".into();
        assert_eq!(rendre(&[autre_perimetre, autre_entite], false), sans);

        // La plus récente des versions rendues l'emporte, quel que soit leur ordre.
        let versions = [
            attribution_de(&source, "m1", 1, "Lina"),
            attribution_de(&source, "m1", 2, "Noé"),
        ];
        let inverse = [versions[1].clone(), versions[0].clone()];
        let rendu = rendre(&versions, false);
        assert_eq!(rendre(&inverse, false), rendu);
        assert!(rendu.contains(SPEAKER_NOTE));
        let sources = lire(&rendu);
        assert_eq!(sources[0]["source"], serde_json::json!({"id": "m1"}));
        assert_eq!(
            sources[0]["speaker"],
            serde_json::json!({
                "state": "confirmed", "revision": 2, "person": "Noé", "person_id": "p-Noé",
            })
        );
        assert_eq!(sources[0]["user"], "Je retiens l'ocre.");
        // La parole sans attribution garde sa forme d'origine.
        assert_eq!(
            sources[1]["source"],
            serde_json::json!({"id": "m2", "author": "utilisateur"})
        );
        assert!(sources[1].get("speaker").is_none());
        assert!(!rendu.contains("Lina"));

        let compact = lire(&rendre(&versions, true));
        assert_eq!(compact[0]["source"], serde_json::json!({"id": "m1"}));
        assert_eq!(
            compact[0]["speaker"],
            serde_json::json!({"state": "confirmed", "revision": 2, "person": "Noé"})
        );
        assert!(compact[0].get("identity").is_none());
    }

    #[test]
    fn une_correction_se_montre_meme_si_le_souvenir_l_a_deja_ete() {
        let source = ConversationIdentity {
            entity: "hôte".into(),
            scope: "projet".into(),
            conversation: "atelier".into(),
            session: "session".into(),
        };
        let ici = ConversationIdentity {
            conversation: "bureau".into(),
            ..source.clone()
        };
        let query = MemoryQuery {
            identity: &ici,
            text: "Qui retient l'ocre ?",
        };
        let echange = MemoryExchange {
            identity: source.clone(),
            input_id: 1,
            source: Some(ConversationMessageSource {
                id: "m1".into(),
                author: "utilisateur".into(),
            }),
            at_ms: 10,
            user: "Je retiens l'ocre.".into(),
            assistant: None,
            stop: Stop::Done,
        };
        let mut vus = std::collections::HashSet::new();
        let mut rendre = |attributions: &[SpeechAttribution]| {
            let mut filtre = Filtre {
                vus: vus.clone(),
                hors_conversation_courante: true,
                montres: Vec::new(),
            };
            let rendu = render(
                &query,
                9,
                Some("m9"),
                vec![echange.clone()],
                NONCE,
                4_000,
                false,
                attributions,
                Some(&mut filtre),
            );
            vus.extend(filtre.montres);
            rendu
        };
        let lina = [attribution_de(&source, "m1", 1, "Lina")];
        assert!(rendre(&lina).unwrap().contains("Lina"));
        // Déjà dans le fil : rien à redire tant que l'attribution n'a pas changé.
        assert_eq!(rendre(&lina), None);
        let corrige = [attribution_de(&source, "m1", 2, "Noé")];
        let rendu = rendre(&corrige).expect("la correction est montrée");
        assert!(rendu.contains("Noé") && !rendu.contains("Lina"));
        assert_eq!(rendre(&corrige), None);
    }
}
