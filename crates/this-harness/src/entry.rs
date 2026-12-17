//! Entrée cognitive : ce que le moteur décide AVANT la première requête du modèle, à chaque
//! message, dans la boucle réelle du [`crate::Harness`].
//!
//! Trois issues, et une seule :
//! - [`Entry::Answer`] : réponse locale. Aucun appel de modèle, aucun outil, aucune écriture.
//!   Le texte devient la réponse du tour, par le chemin normal (`Spoke`, `Stopped`, transcript).
//! - [`Entry::Refuse`] : refus typé, nommé dans `Stop::Refused`. Aucun modèle, aucun outil.
//! - [`Entry::Model`] : le tour continue comme avant, avec le modèle et les outils.
//!
//! Ce module ne donne AUCUN droit. [`AllowOnly`] ne fait que RETIRER des outils (jamais en
//! ajouter), et refuse tout appel hors liste par le point d'appel réel, pas seulement par
//! `call`. La liste vient de l'hôte, jamais du texte du message.

use std::{collections::BTreeSet, rc::Rc};

use async_trait::async_trait;

use crate::{
    Cancel, Declaration, Outcome, ToolCall, ToolCallContext, ToolExecutor, ToolSpec, Toolbox,
};

/// La décision d'entrée d'un message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// Le tour continue : modèle, outils, planification à l'intérieur du tour.
    Model,
    /// Réponse locale : aucun modèle, aucun outil, aucune écriture.
    Answer(String),
    /// Refus typé : le run s'arrête en `Stop::Refused(raison)`.
    Refuse(String),
}

/// Ce que l'hôte branche. Appelé exactement une fois par message, avant le premier tour du modèle.
/// `?Send` comme [`crate::Transport`] : l'hôte qui le lit (une page wasm) n'est pas `Send`.
#[async_trait(?Send)]
pub trait TurnEntry {
    async fn enter(&self, question: &str) -> Entry;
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
/// Elle ne lit ni ne modifie aucun état : elle n'a pas de mémoire propre.
pub struct SalutationEntry;

#[async_trait(?Send)]
impl TurnEntry for SalutationEntry {
    async fn enter(&self, question: &str) -> Entry {
        if est_salutation(question) {
            Entry::Answer(REPONSE_SALUTATION.to_string())
        } else {
            Entry::Model
        }
    }
}

/// Retire des outils : seuls les noms listés par l'hôte restent appelables, et les spécifications
/// visibles par le modèle sont réduites à la même liste. Ne peut rien AJOUTER.
pub struct AllowOnly {
    inner: Rc<dyn Toolbox>,
    allowed: BTreeSet<String>,
}

impl AllowOnly {
    pub fn new(inner: Rc<dyn Toolbox>, allowed: impl IntoIterator<Item = String>) -> Self {
        Self {
            inner,
            allowed: allowed.into_iter().collect(),
        }
    }

    fn permis(&self, call: &ToolCall) -> bool {
        self.allowed.contains(&call.name)
    }

    fn refus() -> Outcome {
        Outcome::refused(
            "Action non autorisée pour ce tour : seuls les outils de la liste de l'hôte sont appelables.",
            "entry_action_not_authorized",
        )
    }
}

#[async_trait(?Send)]
impl Toolbox for AllowOnly {
    fn specs(&self) -> Vec<ToolSpec> {
        self.inner
            .specs()
            .into_iter()
            .filter(|s| self.allowed.contains(&s.name))
            .collect()
    }

    fn declarations(&self) -> Vec<Declaration> {
        self.inner
            .declarations()
            .into_iter()
            .filter(|d| self.allowed.contains(&d.tool))
            .collect()
    }

    async fn call(&self, call: &ToolCall) -> Outcome {
        if !self.permis(call) {
            return Self::refus();
        }
        self.inner.call(call).await
    }

    // Les quatre points d'appel sont filtrés : un outil qui surcharge l'un d'eux ne doit pas
    // contourner la liste.
    async fn call_with_cancel(&self, call: &ToolCall, cancel: &Cancel) -> Outcome {
        if !self.permis(call) {
            return Self::refus();
        }
        self.inner.call_with_cancel(call, cancel).await
    }

    async fn call_with_context(
        &self,
        call: &ToolCall,
        cancel: &Cancel,
        context: &ToolCallContext<'_>,
    ) -> Outcome {
        if !self.permis(call) {
            return Self::refus();
        }
        self.inner.call_with_context(call, cancel, context).await
    }

    async fn call_with_executor(
        &self,
        call: &ToolCall,
        cancel: &Cancel,
        context: &ToolCallContext<'_>,
        executor: &dyn ToolExecutor,
    ) -> Outcome {
        if !self.permis(call) {
            return Self::refus();
        }
        self.inner
            .call_with_executor(call, cancel, context, executor)
            .await
    }

    async fn call_nested(
        &self,
        call: &ToolCall,
        cancel: &Cancel,
        parent: Option<&ToolCallContext<'_>>,
    ) -> Outcome {
        if !self.permis(call) {
            return Self::refus();
        }
        self.inner.call_nested(call, cancel, parent).await
    }
}
