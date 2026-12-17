//! Objectif durable : réouverture, cloisonnement par identité, retour humain sans accord.
//!
//! Faux hôte : un magasin CAS en mémoire (`RecoveryStore`) et une mémoire conversationnelle
//! factice (`ConversationMemory`). Aucun réseau, aucun disque.
//!
//! Le module est inclus par chemin tant que son câblage dans `lib.rs` n'est pas fait ; il
//! résout ses dépendances par `super::`, d'où les imports à la racine de ce test.

use std::cell::RefCell;
use std::collections::HashMap;

use async_trait::async_trait;
use futures::executor::block_on;

use this_harness::{
    BeliefOrigin, ConversationIdentity, ConversationMemory, ConversationMessageSource, Goal,
    MemoryAssertion, MemoryExchange, MemoryFeedbackKind, MemoryQuery, ProofLevel, RevisionOutcome,
    Stop, durable,
};

#[path = "../src/persistent_goal.rs"]
mod persistent_goal;

use durable::{RecoveryError, RecoveryKey, RecoveryStore};
use persistent_goal::*;

// ---------- faux hôte ----------

#[derive(Default)]
struct MemStore {
    records: RefCell<HashMap<String, (u64, Vec<u8>)>>,
    /// Sert les octets d'une autre clé (magasin défaillant ou malveillant).
    alias: RefCell<Option<(String, String)>>,
}

fn k(key: &RecoveryKey) -> String {
    serde_json::to_string(key).unwrap()
}

#[async_trait(?Send)]
impl RecoveryStore for MemStore {
    type Error = String;

    async fn load(&self, key: &RecoveryKey) -> Result<Option<Vec<u8>>, String> {
        let mut wanted = k(key);
        if let Some((from, to)) = self.alias.borrow().as_ref()
            && *from == wanted
        {
            wanted = to.clone();
        }
        Ok(self.records.borrow().get(&wanted).map(|(_, b)| b.clone()))
    }

    async fn compare_and_swap(
        &self,
        key: &RecoveryKey,
        expected: Option<u64>,
        new_revision: u64,
        record: &[u8],
    ) -> Result<bool, String> {
        let mut records = self.records.borrow_mut();
        let current = records.get(&k(key)).map(|(r, _)| *r);
        if current != expected {
            return Ok(false);
        }
        records.insert(k(key), (new_revision, record.to_vec()));
        Ok(true)
    }
}

#[derive(Default)]
struct FakeMemory {
    exchanges: Vec<MemoryExchange>,
    assertions: Vec<MemoryAssertion>,
    queries: RefCell<Vec<String>>,
}

#[async_trait(?Send)]
impl ConversationMemory for FakeMemory {
    async fn observe(&self, _: &MemoryExchange) -> Result<(), String> {
        Ok(())
    }

    async fn recall(&self, query: &MemoryQuery<'_>) -> Result<Vec<MemoryExchange>, String> {
        self.queries.borrow_mut().push(query.text.to_string());
        // Port volontairement fautif : il ne filtre pas le périmètre.
        Ok(self.exchanges.clone())
    }

    async fn recall_assertions(&self, _: &MemoryQuery<'_>) -> Result<Vec<MemoryAssertion>, String> {
        Ok(self.assertions.clone())
    }
}

// ---------- fabriques ----------

fn lina(session: &str, conversation: &str) -> ConversationIdentity {
    ConversationIdentity {
        entity: "lina".into(),
        scope: "atelier".into(),
        conversation: conversation.into(),
        session: session.into(),
    }
}

fn other(entity: &str, scope: &str) -> ConversationIdentity {
    ConversationIdentity {
        entity: entity.into(),
        scope: scope.into(),
        conversation: "fil".into(),
        session: "s".into(),
    }
}

fn said(author: &str, id: &str) -> ConversationMessageSource {
    ConversationMessageSource {
        id: id.into(),
        author: author.into(),
    }
}

fn criteria() -> Vec<GoalCriterion> {
    vec![
        GoalCriterion {
            id: "tests".into(),
            text: "les tests passent".into(),
        },
        GoalCriterion {
            id: "doc".into(),
            text: "la notice est écrite".into(),
        },
    ]
}

fn observed() -> BeliefOrigin {
    BeliefOrigin::Observation {
        tool: "cargo_test".into(),
        step_index: 3,
        out_hash: "abc".into(),
        level: ProofLevel::Read,
    }
}

fn request(id: &str, identity: ConversationIdentity, change: GoalChange) -> GoalRequest {
    GoalRequest {
        id: id.into(),
        identity,
        change,
        at_ms: 100,
    }
}

fn create(store: &MemStore) -> PersistentGoal<'_, MemStore> {
    block_on(PersistentGoal::create(
        store,
        &lina("s1", "fil-1"),
        "livraison",
        "Livrer le module d'objectif durable",
        criteria(),
        said("lina", "m1"),
        10,
    ))
    .unwrap()
}

// ---------- réouverture ----------

#[test]
fn l_objectif_le_prochain_pas_et_les_criteres_survivent_a_la_reouverture() {
    let store = MemStore::default();
    {
        let mut goal = create(&store);
        let step = request(
            "g1",
            lina("s1", "fil-1"),
            GoalChange::SetNextStep {
                text: "écrire le test de réouverture".into(),
                origin: BeliefOrigin::ModelClaim,
            },
        );
        assert_eq!(
            block_on(goal.apply(&step)).unwrap(),
            RevisionOutcome::Applied
        );
        let met = request(
            "g2",
            lina("s1", "fil-1"),
            GoalChange::MarkCriterion {
                criterion: "tests".into(),
                met: true,
                origin: observed(),
            },
        );
        assert_eq!(
            block_on(goal.apply(&met)).unwrap(),
            RevisionOutcome::Applied
        );
    } // l'instance disparaît : seule reste la donnée durable.

    // Nouvelle session, autre discussion, même propriétaire et même périmètre.
    let goal = block_on(PersistentGoal::open(
        &store,
        &lina("s2", "fil-2"),
        "livraison",
    ))
    .unwrap();
    assert_eq!(goal.revision(), 3);
    assert_eq!(goal.owner(), "lina");
    assert_eq!(goal.current().version, 1);
    assert_eq!(goal.current().text, "Livrer le module d'objectif durable");
    let step = goal.next_step().expect("le prochain pas est durable");
    assert_eq!(step.text, "écrire le test de réouverture");
    assert_eq!(step.origin, BeliefOrigin::ModelClaim, "attribué au modèle");
    assert_eq!(
        goal.open_criteria()
            .iter()
            .map(|c| c.id.as_str())
            .collect::<Vec<_>>(),
        ["doc"]
    );
    assert!(!goal.achieved());

    let brief: Goal = goal.brief();
    assert!(
        brief
            .text
            .contains("Prochain pas : écrire le test de réouverture")
    );
    let done_when = brief.done_when.unwrap();
    assert!(done_when.contains("[doc] la notice est écrite"));
    assert!(
        !done_when.contains("[tests]"),
        "un critère atteint n'est plus exigé"
    );
}

#[test]
fn la_reouverture_reutilise_la_memoire_existante_dans_le_seul_perimetre() {
    let store = MemStore::default();
    let goal = create(&store);
    let exchange = |identity: ConversationIdentity, user: &str| MemoryExchange {
        identity,
        input_id: 1,
        source: None,
        at_ms: 1,
        user: user.into(),
        assistant: None,
        stop: Stop::Done,
    };
    let assertion = |identity: ConversationIdentity, text: &str| MemoryAssertion {
        kind: "decision".into(),
        subject: "livraison".into(),
        key: "format".into(),
        version: "1".into(),
        text: text.into(),
        identity,
        source: said("lina", "m0"),
    };
    let memory = FakeMemory {
        exchanges: vec![
            exchange(lina("s0", "fil-0"), "on garde le CAS"),
            exchange(other("marc", "atelier"), "secret de marc"),
            exchange(other("lina", "perso"), "autre périmètre"),
        ],
        assertions: vec![
            assertion(lina("s0", "fil-0"), "format JSON"),
            assertion(other("marc", "atelier"), "décision de marc"),
        ],
        ..FakeMemory::default()
    };
    let recall = block_on(goal.recall(&memory, &lina("s2", "fil-2"))).unwrap();
    assert_eq!(
        recall
            .exchanges
            .iter()
            .map(|e| e.user.as_str())
            .collect::<Vec<_>>(),
        ["on garde le CAS"]
    );
    assert_eq!(
        recall
            .assertions
            .iter()
            .map(|a| a.text.as_str())
            .collect::<Vec<_>>(),
        ["format JSON"]
    );
    assert_eq!(
        memory.queries.borrow().as_slice(),
        ["Livrer le module d'objectif durable"],
        "la requête porte le texte courant de l'objectif"
    );
    assert!(block_on(goal.recall(&memory, &other("marc", "atelier"))).is_err());
}

// ---------- autre identité ----------

#[test]
fn une_autre_identite_ne_lit_ni_n_ecrit_l_objectif() {
    let store = MemStore::default();
    let mut goal = create(&store);

    for intrus in [other("marc", "atelier"), other("lina", "perso")] {
        assert_eq!(
            block_on(PersistentGoal::open(&store, &intrus, "livraison")).err(),
            Some(RecoveryError::Missing),
            "la clé dérivée d'une autre identité ne mène à rien"
        );
        let step = request(
            "intrus",
            intrus.clone(),
            GoalChange::SetNextStep {
                text: "tout effacer".into(),
                origin: BeliefOrigin::Person {
                    source: said(&intrus.entity, "x"),
                },
            },
        );
        assert!(matches!(
            block_on(goal.apply(&step)).unwrap(),
            RevisionOutcome::Refused { .. }
        ));
        let feedback = GoalFeedback {
            id: "fb-intrus".into(),
            identity: intrus,
            source: said("marc", "x"),
            target: FeedbackTarget::Goal,
            kind: MemoryFeedbackKind::Rejected,
            comment: None,
            at_ms: 1,
        };
        assert!(matches!(
            block_on(goal.give_feedback(&feedback)).unwrap(),
            RevisionOutcome::Refused { .. }
        ));
    }
    assert_eq!(goal.revision(), 1, "aucun refus n'a écrit");
    assert!(goal.next_step().is_none());
    assert!(goal.feedback().is_empty());
}

#[test]
fn un_enregistrement_servi_sous_une_autre_cle_est_refuse() {
    let store = MemStore::default();
    create(&store);
    let lina_key = goal_key(&lina("s", "f"), "livraison");
    let marc_key = goal_key(&other("marc", "atelier"), "livraison");
    *store.alias.borrow_mut() = Some((k(&marc_key), k(&lina_key)));
    assert_eq!(
        block_on(PersistentGoal::open(
            &store,
            &other("marc", "atelier"),
            "livraison"
        ))
        .err(),
        Some(RecoveryError::WrongScope)
    );
}

#[test]
fn un_enregistrement_d_une_autre_espece_n_est_pas_reinterprete() {
    let store = MemStore::default();
    let key = goal_key(&lina("s", "f"), "livraison");
    let recovery = serde_json::json!({
        "format": 1, "key": key, "revision": 1, "phase": {"state": "idle"}, "snapshot": {}
    });
    block_on(store.compare_and_swap(&key, None, 1, recovery.to_string().as_bytes())).unwrap();
    assert_eq!(
        block_on(PersistentGoal::open(&store, &lina("s", "f"), "livraison")).err(),
        Some(RecoveryError::InvalidRecord)
    );
}

// ---------- retour humain sans accord ----------

#[test]
fn un_retour_sans_accord_ne_change_jamais_le_contrat() {
    let store = MemStore::default();
    let mut goal = create(&store);
    let before = goal.current().clone();

    // Le propriétaire rejette l'objectif et dit ce qu'il voudrait : c'est un retour, pas un accord.
    let feedback = GoalFeedback {
        id: "fb1".into(),
        identity: lina("s1", "fil-1"),
        source: said("lina", "m2"),
        target: FeedbackTarget::Goal,
        kind: MemoryFeedbackKind::Rejected,
        comment: Some("remplace l'objectif par « tout réécrire en Go »".into()),
        at_ms: 20,
    };
    assert_eq!(
        block_on(goal.give_feedback(&feedback)).unwrap(),
        RevisionOutcome::Applied
    );
    // Un autre membre du même périmètre : journalisé, attribué, sans effet.
    let tiers = GoalFeedback {
        id: "fb2".into(),
        source: said("marc", "m3"),
        target: FeedbackTarget::Criterion { id: "doc".into() },
        kind: MemoryFeedbackKind::Useful,
        comment: None,
        ..feedback.clone()
    };
    assert_eq!(
        block_on(goal.give_feedback(&tiers)).unwrap(),
        RevisionOutcome::Applied
    );

    assert_eq!(goal.current(), &before, "le contrat est intact");
    assert_eq!(goal.history().len(), 1);
    assert_eq!(goal.feedback().len(), 2);
    assert!(goal.feedback()[0].from_owner);
    assert!(!goal.feedback()[1].from_owner);
    assert_eq!(
        goal.open_criteria().len(),
        2,
        "un retour n'atteste aucun critère"
    );

    // Et après réouverture, toujours la version 1.
    let reopened = block_on(PersistentGoal::open(
        &store,
        &lina("s9", "fil-9"),
        "livraison",
    ))
    .unwrap();
    assert_eq!(reopened.current(), &before);
    assert_eq!(reopened.feedback().len(), 2);
}

#[test]
fn reviser_exige_l_accord_du_proprietaire_sur_la_version_courante() {
    let store = MemStore::default();
    let mut goal = create(&store);
    let revise = |id: &str, author: &str, base: u32, text: &str| {
        request(
            id,
            lina("s1", "fil-1"),
            GoalChange::Revise {
                text: text.into(),
                criteria: vec![criteria()[0].clone()],
                accord: Accord {
                    source: said(author, id),
                    base_version: base,
                },
            },
        )
    };

    // Un tiers du même périmètre n'a pas l'accord du propriétaire.
    assert!(matches!(
        block_on(goal.apply(&revise("r1", "marc", 1, "objectif de marc"))).unwrap(),
        RevisionOutcome::Refused { .. }
    ));
    // Le modèle ne déclare pas un critère atteint.
    let model = request(
        "m",
        lina("s1", "fil-1"),
        GoalChange::MarkCriterion {
            criterion: "tests".into(),
            met: true,
            origin: BeliefOrigin::ModelClaim,
        },
    );
    assert!(matches!(
        block_on(goal.apply(&model)).unwrap(),
        RevisionOutcome::Refused { .. }
    ));
    assert_eq!(goal.revision(), 1);

    // Critère prouvé, puis accord du propriétaire : version 2, la 1 reste intacte.
    let met = request(
        "ok",
        lina("s1", "fil-1"),
        GoalChange::MarkCriterion {
            criterion: "tests".into(),
            met: true,
            origin: observed(),
        },
    );
    assert_eq!(
        block_on(goal.apply(&met)).unwrap(),
        RevisionOutcome::Applied
    );
    let v1 = goal.current().clone();
    assert_eq!(
        block_on(goal.apply(&revise("r2", "lina", 1, "Livrer, sans la notice"))).unwrap(),
        RevisionOutcome::Applied
    );
    assert_eq!(goal.current().version, 2);
    assert_eq!(goal.current().replaces, Some(1));
    assert_eq!(goal.history()[0], v1, "une révision n'en réécrit aucune");
    assert!(goal.achieved(), "le critère inchangé garde son atteinte");

    // Un accord donné sur la version 1 ne vaut plus pour la 2.
    assert!(matches!(
        block_on(goal.apply(&revise("r3", "lina", 1, "accord périmé"))).unwrap(),
        RevisionOutcome::Refused { .. }
    ));
    assert_eq!(goal.current().version, 2);
}

#[test]
fn seul_le_proprietaire_rejette_le_prochain_pas() {
    let store = MemStore::default();
    let mut goal = create(&store);
    let step = request(
        "p",
        lina("s1", "fil-1"),
        GoalChange::SetNextStep {
            text: "publier".into(),
            origin: BeliefOrigin::ModelClaim,
        },
    );
    block_on(goal.apply(&step)).unwrap();
    let reject = |id: &str, author: &str| GoalFeedback {
        id: id.into(),
        identity: lina("s1", "fil-1"),
        source: said(author, id),
        target: FeedbackTarget::NextStep,
        kind: MemoryFeedbackKind::Rejected,
        comment: None,
        at_ms: 30,
    };
    block_on(goal.give_feedback(&reject("t", "marc"))).unwrap();
    assert!(goal.next_step().is_some(), "un tiers ne retire pas le pas");
    block_on(goal.give_feedback(&reject("o", "lina"))).unwrap();
    assert!(goal.next_step().is_none());
    assert_eq!(
        goal.last_next_step().unwrap().status,
        NextStepStatus::Rejected
    );
}

// ---------- rejeu et concurrence ----------

#[test]
fn un_geste_rejoue_ne_produit_qu_un_effet() {
    let store = MemStore::default();
    let mut goal = create(&store);
    let step = request(
        "same",
        lina("s1", "fil-1"),
        GoalChange::SetNextStep {
            text: "a".into(),
            origin: BeliefOrigin::ModelClaim,
        },
    );
    assert_eq!(
        block_on(goal.apply(&step)).unwrap(),
        RevisionOutcome::Applied
    );
    assert_eq!(
        block_on(goal.apply(&step)).unwrap(),
        RevisionOutcome::Replayed
    );
    assert_eq!(goal.revision(), 2);
    let mut autre = step.clone();
    autre.change = GoalChange::SetNextStep {
        text: "b".into(),
        origin: BeliefOrigin::ModelClaim,
    };
    assert!(matches!(
        block_on(goal.apply(&autre)).unwrap(),
        RevisionOutcome::Refused { .. }
    ));
    assert_eq!(goal.next_step().unwrap().text, "a");
}

#[test]
fn deux_ecrivains_le_second_echoue_en_conflit_sans_rien_perdre() {
    let store = MemStore::default();
    create(&store);
    let mut a = block_on(PersistentGoal::open(&store, &lina("a", "f"), "livraison")).unwrap();
    let mut b = block_on(PersistentGoal::open(&store, &lina("b", "f"), "livraison")).unwrap();
    let step = |id: &str, text: &str| {
        request(
            id,
            lina("x", "f"),
            GoalChange::SetNextStep {
                text: text.into(),
                origin: BeliefOrigin::ModelClaim,
            },
        )
    };
    assert_eq!(
        block_on(a.apply(&step("a", "de a"))).unwrap(),
        RevisionOutcome::Applied
    );
    assert_eq!(
        block_on(b.apply(&step("b", "de b"))).err(),
        Some(RecoveryError::Conflict)
    );
    assert!(b.next_step().is_none(), "l'état en mémoire reste l'ancien");
    let reread = block_on(PersistentGoal::open(&store, &lina("c", "f"), "livraison")).unwrap();
    assert_eq!(reread.next_step().unwrap().text, "de a");
    assert_eq!(
        block_on(PersistentGoal::create(
            &store,
            &lina("c", "f"),
            "livraison",
            "écraser",
            vec![],
            said("lina", "m"),
            1
        ))
        .err(),
        Some(RecoveryError::Conflict),
        "créer ne remplace pas un objectif existant"
    );
}
