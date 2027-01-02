//! Candidate cognitive composition crate; no model, network, storage or device
//! access is implied. The production-facing entry consumes explicit semantics.
//! The controlled-language V4.5 experiment is opt-in only.
pub use this_inert_generator::{descent, resolve};
pub mod clock;
#[cfg(feature = "lab-dialogue")]
mod cognitive_native;
#[cfg(feature = "monitor")]
pub mod monitor;
#[cfg(feature = "lab-durable-context")]
pub use cognitive_native::context_head::{ContextError, ContextSession};
mod inverse_page;
#[cfg(feature = "lab-dialogue")]
mod language_features;
#[cfg(feature = "lab-lenses")]
pub mod synthetic_lens;

/// Compose a response with proof and native multiscale descent from supplied
/// semantic assertions and expression candidates. Refuses an unproved assertion.
pub fn compose_semantics(input: &serde_json::Value) -> Result<serde_json::Value, String> {
    inverse_page::inverse(input)
}

/// The existing harness owns semantic representation, learned prototypes and
/// uncertainty. Re-export its types, rather than redefining a parallel model.
#[cfg(feature = "harness-cognition")]
pub use this_harness::cognition::{
    Classification, Prototype, SemanticEncoder, TaskRepr, Uncertainty, classer,
};

/// Install caller-provided experimental classification weights; no assets are shipped.
#[cfg(feature = "lab-dialogue")]
pub fn install_lab_intent_model(blob: &[u8]) -> Result<String, String> {
    cognitive_native::install_intent_model(blob)
}

/// Compatibility entry point for the V4.5 explicitly experimental dialogue.
#[cfg(feature = "lab-dialogue")]
pub fn lab_turn(input: &serde_json::Value) -> Result<serde_json::Value, String> {
    cognitive_native::turn(input)
}

#[cfg(all(test, feature = "harness-cognition"))]
mod contract {
    use super::*;
    use this_harness::cognition::{Constraints, LearnedClass, Modalities};

    #[test]
    fn formation_and_recall_are_not_keywords_or_identities() {
        let absent = TaskRepr::sans_encodeur(Modalities::default(), Constraints::default());
        let unknown = classer(&absent, &[], 0.9, 64);
        assert!(matches!(unknown.uncertainty, Uncertainty::Unknown));
        assert!(unknown.class.is_none() && unknown.formation.is_none());

        // The vectors are explicit synthetic semantic fixtures, not a proof of
        // text encoding or natural-language comprehension.
        let observed = TaskRepr {
            embedding: Some(vec![1.0, 0.0, 0.0]),
            ..Default::default()
        };
        let formed = classer(&observed, &[], 0.9, 64);
        assert!(formed.class.is_none() && formed.formation.is_some());
        // A class exists only after a host has actually persisted it.
        let persisted = Prototype {
            class: LearnedClass("persisted-example".into()),
            vector: formed.formation.unwrap().vector,
        };
        let related = TaskRepr {
            embedding: Some(vec![0.98, 0.02, 0.0]),
            ..Default::default()
        };
        let found = classer(&related, &[persisted], 0.9, 64);
        assert_eq!(found.class_key().as_deref(), Some("persisted-example"));
        assert!(matches!(found.uncertainty, Uncertainty::Established(_)));
    }

    #[test]
    fn representation_does_not_replace_proof() {
        let unsupported = serde_json::json!({"theory":{"known":[],"why":["implies_result"]},"forms":[{"literal":"implies_result","text":"Résultat établi."}]});
        let r = compose_semantics(&unsupported).unwrap();
        assert_eq!(r["kind"], "unknown");
    }
}
