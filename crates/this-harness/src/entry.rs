//! Entrée cognitive : ce que le moteur décide AVANT la première requête du modèle, à chaque
//! message, dans la boucle réelle du [`crate::Harness`].
//!
//! Trois issues, et une seule :
//! - [`Entry::Answer`] : réponse locale pour un message sans pièce jointe. Aucun appel de modèle
//!   ni outil. Le texte suit la sortie et la journalisation normales du tour.
//! - [`Entry::Refuse`] : refus typé, nommé dans `Stop::Refused`. Aucun modèle, aucun outil.
//! - [`Entry::Model`] : le tour continue comme avant, avec le modèle et les outils.
//!
//! Ce module ne donne aucun droit et ne change pas la politique des outils.

use async_trait::async_trait;

/// La décision d'entrée d'un message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// Le tour continue : modèle, outils, planification à l'intérieur du tour.
    Model,
    /// Réponse locale sans appel du modèle ni outil, si le message n'a pas de pièce jointe.
    Answer(String),
    /// Refus typé : le run s'arrête en `Stop::Refused(raison)`.
    Refuse(String),
}

/// D'où vient l'objectif, tel que l'hôte l'a remis au harnais. Fixé par le harnais pour CET
/// objectif, à partir de sa propre file : jamais déduit du texte ni d'un événement antérieur.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnOrigin {
    /// `send` / `enqueue` : une parole locale, sans liaison.
    Direct,
    /// Une entrée restaurée sans confiance (file réimportée) : aucune liaison n'est reprise.
    Imported,
    /// `send_conversation` : la parole liée par l'hôte, identité et identifiant compris.
    Conversation(crate::ConversationMessage),
    /// Le rapport d'un travail lancé (`Handle::notify`) : jamais une parole.
    Notice { ticket: String, source: String },
}

/// Le contexte natif et immuable d'UNE entrée : la question et l'origine de son objectif.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnInput {
    pub question: String,
    pub origin: TurnOrigin,
    /// Pièce jointe fournie avec cet objectif par l'hôte, jamais déduite du texte.
    pub has_images: bool,
}

impl TurnInput {
    /// La parole liée par l'hôte pour CET objectif, s'il y en a une.
    pub fn conversation(&self) -> Option<&crate::ConversationMessage> {
        match &self.origin {
            TurnOrigin::Conversation(message) => Some(message),
            _ => None,
        }
    }

    pub fn is_notice(&self) -> bool {
        matches!(self.origin, TurnOrigin::Notice { .. })
    }
}

/// Ce que l'hôte branche. Appelé exactement une fois par objectif, avant le premier tour du
/// modèle, avec le [`TurnInput`] de CET objectif. `?Send` comme [`crate::Transport`].
#[async_trait(?Send)]
pub trait TurnEntry {
    async fn enter(&self, input: &TurnInput) -> Entry;
}

/// Les salutations reconnues, en correspondance EXACTE après normalisation (casse, espaces,
/// ponctuation de fin). « salut, crée un outil » n'en est pas une : c'est une tâche.
const SALUTATIONS: [&str; 7] = [
    "salut", "bonjour", "bonsoir", "hello", "hi", "coucou", "hey",
];

/// La réponse locale d'une salutation. Constante : aucun texte du message n'y entre.
pub const REPONSE_SALUTATION: &str = "Salut. Je suis là : dis-moi ce que tu veux faire.";

/// Vrai si le message est, et seulement, une salutation.
pub fn est_salutation(question: &str) -> bool {
    let normalise: String = question
        .trim()
        .to_lowercase()
        .trim_end_matches(|c: char| matches!(c, '!' | '?' | '.' | ',' | '…' | ' '))
        .trim()
        .to_string();
    SALUTATIONS.contains(&normalise.as_str())
}

/// L'entrée de référence : une salutation reçoit la réponse locale, tout le reste passe au modèle.
/// Une notice n'est jamais une salutation, quel que soit son texte. Aucune mémoire propre.
pub struct SalutationEntry;

#[async_trait(?Send)]
impl TurnEntry for SalutationEntry {
    async fn enter(&self, input: &TurnInput) -> Entry {
        if !input.has_images && !input.is_notice() && est_salutation(&input.question) {
            Entry::Answer(REPONSE_SALUTATION.to_string())
        } else {
            Entry::Model
        }
    }
}
