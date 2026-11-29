#![cfg(feature = "obrain")]

use std::collections::BTreeSet;
use std::rc::Rc;

use async_trait::async_trait;
use obrain_engine::ObrainDB;
use this::memoire_assertion::{
    Assertion, AssertionKey, AssertionKind, AssertionSource, ObrainAssertionMemory,
};
use this::memoire_conversation::ObrainConversationMemory;
use this::storage::ObrainStore;
use this_harness::{
    ConversationIdentity, ConversationMemory, ConversationMessageSource, Embed, EmbedError,
    EmbeddingModel, MemoryExchange, MemoryQuery, Stop,
};
#[cfg(feature = "obrain-cognitive")]
use this_harness::{MemoryFeedback, MemoryFeedbackKind, MemoryMessageRef};

#[tokio::test]
async fn rejeu_identique_et_identites_isolees_apres_reouverture() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("memoire.obrain");
    let first = MemoryExchange {
        identity: ConversationIdentity {
            entity: "agent-livraison".into(),
            scope: "projet".into(),
            conversation: "source".into(),
            session: "premiere".into(),
        },
        input_id: 1,
        at_ms: 1_000,
        source: None,
        user: "Livraison jeudi".into(),
        assistant: None,
        stop: Stop::Done,
    };
    let mut corrected = first.clone();
    corrected.identity.session = "retour".into();
    corrected.at_ms = 2_000;
    corrected.source = Some(ConversationMessageSource {
        id: "message-correction".into(),
        author: "personne".into(),
    });
    corrected.user = "Correction de la livraison : vendredi".into();
    corrected.assistant = Some("Je retiens vendredi. ".repeat(32));
    let mut private = corrected.clone();
    private.identity.scope = "privé".into();
    let mut other_entity = corrected.clone();
    other_entity.identity.entity = "agent-support".into();

    {
        let memory = ObrainConversationMemory::new(ObrainStore::open(&path).unwrap());
        for exchange in [&corrected, &first, &first, &private, &other_entity] {
            memory.observe(exchange).await.unwrap();
        }
    }

    let memory = ObrainConversationMemory::new(ObrainStore::open(&path).unwrap());
    memory.observe(&first).await.unwrap();
    let mut divergent = first.clone();
    divergent.assistant = Some("Décision annulée.".into());
    assert!(memory.observe(&divergent).await.is_err());

    let mut identity = first.identity.clone();
    identity.conversation = "reprise".into();
    identity.session = "neuve".into();
    let result = memory
        .recall(&MemoryQuery {
            identity: &identity,
            text: "Quand est prévue la livraison ?",
        })
        .await
        .unwrap();
    assert_eq!(result, [first, corrected]);
}

struct Paraphrase(EmbeddingModel);

#[async_trait(?Send)]
impl Embed for Paraphrase {
    fn modele(&self) -> Option<&EmbeddingModel> {
        Some(&self.0)
    }

    async fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        assert_eq!(texts, ["Déployer vendredi ?", "Livraison jeudi\n"]);
        Ok(vec![vec![1.0, 0.0], vec![0.9, 0.1]])
    }
}

#[tokio::test]
async fn paraphrase_sans_mots_communs_dans_le_perimetre_autorise() {
    let dir = tempfile::tempdir().unwrap();
    let store = ObrainStore::open(dir.path().join("memoire.obrain")).unwrap();
    let memory = ObrainConversationMemory::new(store);
    let first = MemoryExchange {
        identity: ConversationIdentity {
            entity: "agent-livraison".into(),
            scope: "projet".into(),
            conversation: "source".into(),
            session: "premiere".into(),
        },
        input_id: 1,
        at_ms: 1_000,
        source: None,
        user: "Livraison jeudi".into(),
        assistant: None,
        stop: Stop::Done,
    };
    let mut private = first.clone();
    private.identity.scope = "privé".into();
    private.user = "Donnée d'un autre périmètre".into();
    let mut moved = first.clone();
    moved.identity.conversation = "ancien-projet".into();
    moved.user = "Donnée d'un fil déplacé".into();
    memory.observe(&first).await.unwrap();
    memory.observe(&private).await.unwrap();
    memory.observe(&moved).await.unwrap();

    let query = MemoryQuery {
        identity: &first.identity,
        text: "Déployer vendredi ?",
    };
    assert!(memory.recall(&query).await.unwrap().is_empty());
    let semantic = memory
        .with_conversations(BTreeSet::from([first.identity.conversation.clone()]))
        .with_embedding(Rc::new(Paraphrase(EmbeddingModel {
            nom: "paraphrase-test".into(),
            dimension: 2,
            revision: Some("1".into()),
        })));
    assert_eq!(semantic.recall(&query).await.unwrap(), [first]);
}

#[tokio::test]
async fn un_message_rejoue_sous_une_autre_session_garde_sa_premiere_observation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rejeu.obrain");
    let premier = MemoryExchange {
        identity: ConversationIdentity {
            entity: "atelier".into(),
            scope: "production".into(),
            conversation: "discussion".into(),
            session: "avant".into(),
        },
        input_id: 7,
        source: Some(ConversationMessageSource {
            id: "message".into(),
            author: "Inès".into(),
        }),
        at_ms: 100,
        user: "Livraison jeudi".into(),
        assistant: Some("Compris.".into()),
        stop: Stop::Done,
    };
    let avant = ObrainConversationMemory::new(ObrainStore::open(&path).unwrap());
    avant.observe(&premier).await.unwrap();
    drop(avant);
    let apres = ObrainConversationMemory::new(ObrainStore::open(&path).unwrap());
    let mut rejeu = premier.clone();
    rejeu.identity.session = "après".into();
    rejeu.input_id = 1;
    rejeu.at_ms = 200;
    apres.observe(&rejeu).await.unwrap();
    rejeu.user = "Livraison vendredi".into();
    assert!(apres.observe(&rejeu).await.is_err());
    assert_eq!(
        apres
            .recall(&MemoryQuery {
                identity: &rejeu.identity,
                text: "livraison"
            })
            .await
            .unwrap(),
        [premier]
    );
}

fn echange_source() -> MemoryExchange {
    MemoryExchange {
        identity: ConversationIdentity {
            entity: "atelier".into(),
            scope: "production".into(),
            conversation: "discussion".into(),
            session: "session".into(),
        },
        input_id: 1,
        at_ms: 1_000,
        source: Some(ConversationMessageSource {
            id: "message".into(),
            author: "Inès".into(),
        }),
        user: "Livraison jeudi".into(),
        assistant: None,
        stop: Stop::Done,
    }
}

#[tokio::test]
async fn un_store_en_ecriture_partagee_ne_peut_pas_modifier_la_memoire() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("partage.obrain");
    drop(ObrainStore::open(&path).unwrap());
    let store = ObrainStore::from_db(ObrainDB::open_shared_write(&path).unwrap());
    let memory = ObrainConversationMemory::new(store.clone());
    let assertions = ObrainAssertionMemory::new(store);
    let exchange = echange_source();
    let identity = &exchange.identity;
    let source = exchange.source.clone().unwrap();
    let assertion = Assertion {
        key: AssertionKey {
            entity: identity.entity.clone(),
            scope: identity.scope.clone(),
            subject: "livraison".into(),
            key: "date".into(),
        },
        version: "première".into(),
        kind: AssertionKind::Decision,
        text: exchange.user.clone(),
        source: AssertionSource {
            identity: identity.clone(),
            input_id: exchange.input_id,
            message: source,
        },
    };
    let refus = "mémoire conversationnelle : graphe ouvert en écriture partagée";
    assert_eq!(memory.observe(&exchange).await.unwrap_err(), refus);
    assert_eq!(assertions.observe(&assertion).unwrap_err(), refus);

    #[cfg(feature = "obrain-cognitive")]
    {
        let feedback = MemoryFeedback {
            id: "geste".into(),
            identity: identity.clone(),
            first: MemoryMessageRef {
                conversation: identity.conversation.clone(),
                id: "message".into(),
            },
            second: MemoryMessageRef {
                conversation: identity.conversation.clone(),
                id: "autre-message".into(),
            },
            kind: MemoryFeedbackKind::Useful,
        };
        assert_eq!(memory.feedback(&feedback).await.unwrap_err(), refus);
    }

    assert!(
        memory
            .recall(&MemoryQuery {
                identity,
                text: &exchange.user,
            })
            .await
            .unwrap()
            .is_empty()
    );
    assert!(assertions.current(&assertion.key).unwrap().is_none());
}

#[tokio::test]
async fn un_espace_nomme_ne_peut_pas_relire_la_memoire_du_graphe_par_defaut() {
    let dir = tempfile::tempdir().unwrap();
    let store = ObrainStore::open(dir.path().join("espaces.obrain")).unwrap();
    assert!(store.create_space("projet-copie").unwrap());
    let memory = ObrainConversationMemory::new(store.clone());
    let exchange = echange_source();
    let query = MemoryQuery {
        identity: &exchange.identity,
        text: "livraison",
    };
    memory.observe(&exchange).await.unwrap();

    store.use_graph("projet-copie");
    assert_eq!(
        memory.recall(&query).await.unwrap_err(),
        "mémoire conversationnelle : le graphe par défaut est requis"
    );

    store.reset_graph();
    assert_eq!(memory.recall(&query).await.unwrap(), [exchange]);
}
