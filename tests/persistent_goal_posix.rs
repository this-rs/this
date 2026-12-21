#![cfg(all(unix, feature = "harness-recovery"))]
use this::durable_harness::FileRecoveryStore;
use this_harness::{
    BeliefOrigin, ConversationIdentity, ConversationMessageSource, RevisionOutcome,
    durable::{RecoveryError, RecoveryStore},
    persistent_goal::{GoalChange, GoalCriterion, GoalRequest, PersistentGoal, goal_key},
};

fn identity(scope: &str, conversation: &str) -> ConversationIdentity {
    ConversationIdentity {
        entity: "lina".into(),
        scope: scope.into(),
        conversation: conversation.into(),
        session: format!("session-{conversation}"),
    }
}

#[tokio::test]
async fn separate_native_store_reopens_replays_and_refuses_other_scope() {
    let dir = tempfile::tempdir().unwrap();
    // Exactly the maximum permitted identifier length.
    let id = "g".repeat(256);
    let initial = identity("atelier", "initial");
    let other = identity("another-scope", "next");
    let allowed_reopen = identity("atelier", "next");
    let key = goal_key(&initial, &id);
    assert!(key.conversation.len() <= 256);
    let request = GoalRequest {
        id: "next-v1".into(),
        identity: initial.clone(),
        change: GoalChange::SetNextStep {
            text: "read tests".into(),
            origin: BeliefOrigin::ModelClaim,
        },
        at_ms: 2,
    };
    {
        let recovery = FileRecoveryStore::open(dir.path()).unwrap();
        let goals = FileRecoveryStore::open_goals(dir.path()).unwrap();
        assert!(matches!(
            PersistentGoal::create(
                &recovery,
                &initial,
                &id,
                "Run tests",
                vec![],
                ConversationMessageSource {
                    id: "m1".into(),
                    author: "lina".into()
                },
                1
            )
            .await,
            Err(RecoveryError::Store(_))
        ));
        let mut goal = PersistentGoal::create(
            &goals,
            &initial,
            &id,
            "Run tests",
            vec![GoalCriterion {
                id: "test".into(),
                text: "passes".into(),
            }],
            ConversationMessageSource {
                id: "m1".into(),
                author: "lina".into(),
            },
            1,
        )
        .await
        .unwrap();
        assert_eq!(
            goal.apply(&request).await.unwrap(),
            RevisionOutcome::Applied
        );
        assert!(recovery.load(&key).await.unwrap().is_none());
        // A recovery namespace may have the exact same key, without touching the goal.
        let recovery_header =
            serde_json::to_vec(&serde_json::json!({"format":1,"key":key,"revision":1})).unwrap();
        assert!(
            recovery
                .compare_and_swap(&key, None, 1, &recovery_header)
                .await
                .unwrap()
        );
        assert_eq!(
            goals.load(&key).await.unwrap().unwrap(),
            goals
                .load(&goal_key(&allowed_reopen, &id))
                .await
                .unwrap()
                .unwrap()
        );
        assert_ne!(
            goals.load(&key).await.unwrap(),
            recovery.load(&key).await.unwrap()
        );
    }
    let goals = FileRecoveryStore::open_goals(dir.path()).unwrap();
    assert!(matches!(
        PersistentGoal::open(&goals, &other, &id).await,
        Err(RecoveryError::Missing)
    ));
    let mut goal = PersistentGoal::open(&goals, &allowed_reopen, &id)
        .await
        .unwrap();
    assert_eq!(goal.revision(), 2);
    assert_eq!(goal.next_step().unwrap().text, "read tests");
    assert_eq!(
        goal.apply(&request).await.unwrap(),
        RevisionOutcome::Replayed
    );
    let mut forbidden = request;
    forbidden.identity = other;
    assert!(matches!(
        goal.apply(&forbidden).await.unwrap(),
        RevisionOutcome::Refused { .. }
    ));
    assert_eq!(goal.revision(), 2);
}

#[tokio::test]
async fn shared_native_store_accepts_eval_and_wake_namespaces() {
    // Shared CAS only interprets the envelope. Full payload validation belongs
    // to the corresponding ledger, not the native storage adapter.
    // Header shapes track persistent_eval #573 and persistent_wake #574.
    let dir = tempfile::tempdir().unwrap();
    let recovery = FileRecoveryStore::open(dir.path()).unwrap();
    let goal_store = FileRecoveryStore::open_goals(dir.path()).unwrap();
    for (class, field, tag) in [
        ("evaluation", "kind", "persistent-eval-v1"),
        ("wake", "ledger", "persistent_wake"),
    ] {
        let key = this_harness::durable::RecoveryKey {
            principal: "lina".into(),
            scope: "atelier".into(),
            conversation: format!("{class}:test"),
        };
        let row = |r: u64| {
            let mut value = serde_json::json!({"format":1,"key":key,"revision":r});
            value[field] = serde_json::json!(tag);
            serde_json::to_vec(&value).unwrap()
        };
        assert!(
            recovery
                .compare_and_swap(&key, None, 1, &row(1))
                .await
                .unwrap()
        );
        assert!(
            recovery
                .compare_and_swap(&key, Some(1), 2, &row(2))
                .await
                .unwrap()
        );
        assert!(
            goal_store
                .compare_and_swap(&key, None, 1, &row(1))
                .await
                .is_err()
        );
        assert_eq!(
            FileRecoveryStore::open(dir.path())
                .unwrap()
                .load(&key)
                .await
                .unwrap(),
            Some(row(2))
        );
        assert_eq!(goal_store.load(&key).await.unwrap(), None);
    }
}
