#![cfg(feature = "obrain")]

use std::rc::Rc;

use async_trait::async_trait;
use this::memoire_conversation::ObrainConversationMemory;
use this::storage::ObrainStore;
use this_harness::{
    ConversationIdentity, ConversationMemory, Embed, EmbedError, EmbeddingModel, MemoryExchange,
    MemoryQuery, Stop,
};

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
        user: "Livraison jeudi".into(),
        assistant: None,
        stop: Stop::Done,
    };
    let mut corrected = first.clone();
    corrected.identity.session = "retour".into();
    corrected.at_ms = 2_000;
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
        user: "Livraison jeudi".into(),
        assistant: None,
        stop: Stop::Done,
    };
    let mut private = first.clone();
    private.identity.scope = "privé".into();
    private.user = "Donnée d'un autre périmètre".into();
    memory.observe(&first).await.unwrap();
    memory.observe(&private).await.unwrap();

    let query = MemoryQuery {
        identity: &first.identity,
        text: "Déployer vendredi ?",
    };
    assert!(memory.recall(&query).await.unwrap().is_empty());
    let semantic = memory.with_embedding(Rc::new(Paraphrase(EmbeddingModel {
        nom: "paraphrase-test".into(),
        dimension: 2,
        revision: Some("1".into()),
    })));
    assert_eq!(semantic.recall(&query).await.unwrap(), [first]);
}
