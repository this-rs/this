#![cfg(feature = "obrain")]

use this::memoire_assertion::{
    Assertion, AssertionKey, AssertionKind, AssertionSource, AssertionStatus, ObrainAssertionMemory,
};
use this::memoire_conversation::ObrainConversationMemory;
use this::storage::ObrainStore;
use this_harness::{
    ConversationIdentity, ConversationMemory, ConversationMessageSource, MemoryExchange,
    MemoryQuery, Stop,
};

fn exchange(conversation: &str, scope: &str, id: u64, text: &str) -> MemoryExchange {
    MemoryExchange {
        identity: ConversationIdentity {
            entity: "responsable-publication".into(),
            scope: scope.into(),
            conversation: conversation.into(),
            session: format!("session-{conversation}"),
        },
        input_id: id,
        at_ms: 1_000 * id,
        source: Some(ConversationMessageSource {
            id: format!("message-{conversation}-{id}"),
            author: "alice".into(),
        }),
        user: text.into(),
        assistant: None,
        stop: Stop::Done,
    }
}

fn source(exchange: &MemoryExchange) -> AssertionSource {
    AssertionSource {
        identity: exchange.identity.clone(),
        input_id: exchange.input_id,
        message: exchange.source.clone().unwrap(),
    }
}

#[tokio::test]
async fn correction_conserve_les_messages_sources_et_une_seule_version_courante() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assertions.obrain");
    let first = exchange("préparation", "production", 1, "On livre jeudi.");
    let correction = exchange("incident", "production", 2, "Livrons vendredi à la place.");
    let private = exchange("brouillon", "privé", 3, "On pourrait livrer mercredi.");
    let key = AssertionKey {
        entity: first.identity.entity.clone(),
        scope: first.identity.scope.clone(),
        subject: "publication-v2".into(),
        key: "jour-de-livraison".into(),
    };
    let decision = Assertion {
        key: key.clone(),
        version: "version-jeudi".into(),
        kind: AssertionKind::Decision,
        text: "On livre jeudi.".into(),
        source: source(&first),
    };
    let revised = Assertion {
        version: "version-vendredi".into(),
        text: "Livrons vendredi à la place.".into(),
        source: source(&correction),
        ..decision.clone()
    };
    let private_decision = Assertion {
        key: AssertionKey {
            scope: private.identity.scope.clone(),
            ..key.clone()
        },
        version: "version-mercredi".into(),
        text: "livrer mercredi".into(),
        source: source(&private),
        ..decision.clone()
    };

    {
        let store = ObrainStore::open(&path).unwrap();
        let messages = ObrainConversationMemory::new(store.clone());
        let assertions = ObrainAssertionMemory::new(store);
        for message in [&first, &correction, &private] {
            messages.observe(message).await.unwrap();
        }
        assertions.observe(&decision).unwrap();
        assert!(assertions.observe(&revised).is_err());

        let mut invalid = revised.clone();
        invalid.source = source(&private);
        assert!(assertions.correct(&decision.version, &invalid).is_err());
        invalid.source = revised.source.clone();
        invalid.source.input_id += 99;
        assert!(assertions.correct(&decision.version, &invalid).is_err());
        invalid.source = revised.source.clone();
        invalid.source.message.author = "bob".into();
        assert!(assertions.correct(&decision.version, &invalid).is_err());
        invalid.source = revised.source.clone();
        invalid.text = "Livrons mercredi à la place.".into();
        assert!(assertions.correct(&decision.version, &invalid).is_err());

        assertions.correct(&decision.version, &revised).unwrap();
        assertions.correct(&decision.version, &revised).unwrap();
        assertions.observe(&private_decision).unwrap();
    }

    let store = ObrainStore::open(&path).unwrap();
    let assertions = ObrainAssertionMemory::new(store.clone());
    let memory = ObrainConversationMemory::new(store);
    let query = MemoryQuery {
        identity: &first.identity,
        text: "Quel jour pour la publication ?",
    };
    let result = memory.recall_assertions(&query).await.unwrap();
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].version, revised.version);
    // Dissimuler la version courante ne réactive pas la version précédente.
    let memory = memory.with_conversations([first.identity.conversation.clone()].into());
    assert!(memory.recall_assertions(&query).await.unwrap().is_empty());
    let history = assertions.history(&key).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].status, AssertionStatus::Superseded);
    assert_eq!(history[0].assertion, decision);
    assert_eq!(history[1].status, AssertionStatus::Current);
    assert_eq!(history[1].assertion, revised);
    assert_eq!(
        history[1].replaces.as_deref(),
        Some(decision.version.as_str())
    );
    assert_eq!(assertions.current(&key).unwrap(), Some(history[1].clone()));
    assert_eq!(
        assertions
            .current_in_scope(&key.entity, &key.scope)
            .unwrap(),
        [history[1].clone()]
    );
    assert_eq!(
        assertions.resolve_source(&key, &decision.source).unwrap(),
        first
    );
    assert_eq!(
        assertions.resolve_source(&key, &revised.source).unwrap(),
        correction
    );

    assertions.observe(&decision).unwrap();
    assertions.correct(&decision.version, &revised).unwrap();
    let mut divergent = revised.clone();
    divergent.text = "vendredi".into();
    assert!(assertions.correct(&decision.version, &divergent).is_err());
    divergent.version = "version-lundi".into();
    assert!(assertions.correct(&decision.version, &divergent).is_err());
    assert_eq!(assertions.history(&key).unwrap(), history);

    let private_key = AssertionKey {
        scope: "privé".into(),
        ..key
    };
    let private_current = assertions.current(&private_key).unwrap().unwrap();
    assert_eq!(private_current.assertion, private_decision);
    assert_eq!(
        assertions
            .current_in_scope(&private_key.entity, "privé")
            .unwrap(),
        [private_current]
    );
    assert!(
        assertions
            .current_in_scope("autre-entité", "privé")
            .unwrap()
            .is_empty()
    );
    assert!(
        assertions
            .resolve_source(&private_key, &revised.source)
            .is_err()
    );
}
