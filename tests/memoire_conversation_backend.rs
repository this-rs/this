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

#[cfg(feature = "obrain-cognitive")]
mod graphe_conversation {
    use super::*;
    use obrain_core::graph::traits::GraphStore;
    use this::memoire_assertion::ASSERTION_LABEL;
    use this::memoire_conversation::{CONVERSATION_EXCHANGE_LABEL, ConversationSourceFilter};
    use this::memoire_synaptique::ASSOCIATION_LABEL;

    fn echange(rang: u64, question: &str, reponse: &str) -> MemoryExchange {
        MemoryExchange {
            input_id: rang,
            at_ms: rang * 1_000,
            source: Some(ConversationMessageSource {
                id: format!("source-{rang}"),
                author: "utilisateur".into(),
            }),
            user: question.into(),
            assistant: Some(reponse.into()),
            ..echange_source()
        }
    }

    struct SansSource(&'static str);

    #[async_trait(?Send)]
    impl ConversationSourceFilter for SansSource {
        async fn allows(&self, exchange: &MemoryExchange) -> Result<bool, String> {
            Ok(exchange.source.as_ref().is_some_and(|s| s.id != self.0))
        }
    }

    #[tokio::test]
    async fn une_reprise_humaine_survit_au_rejeu_sans_valoir_confirmation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("reprise.obrain");
        let a = echange(1, "spectrographe", "prisme boréal");
        let b = echange(2, "prisme boréal", "rotation");
        {
            let memory = ObrainConversationMemory::new(ObrainStore::open(&path).unwrap())
                .with_conversation_graph();
            memory.observe_published(&a, 2).await.unwrap();
            memory.observe_published(&b, 3).await.unwrap();
        }

        let store = ObrainStore::open(&path).unwrap();
        let mut identity = a.identity.clone();
        identity.session = "réouverture".into();
        let query = MemoryQuery {
            identity: &identity,
            text: "spectrographe",
        };
        let memory = ObrainConversationMemory::new(store.clone());
        assert_eq!(
            memory.recall(&query).await.unwrap(),
            std::slice::from_ref(&a)
        );
        let memory = memory.with_conversation_graph();
        assert_eq!(memory.recall(&query).await.unwrap(), [a.clone(), b.clone()]);

        // Un nouveau numéro de file ne crée pas une deuxième source.
        let mut copie = b.clone();
        copie.identity.session.clone_from(&identity.session);
        copie.input_id = 7;
        copie.at_ms = 9_000;
        memory.observe(&copie).await.unwrap();
        assert_eq!(memory.recall(&query).await.unwrap(), [a.clone(), b]);
        let graph = store.db().substrate_handle().unwrap();
        assert_eq!(graph.nodes_by_label(CONVERSATION_EXCHANGE_LABEL).len(), 2);
        assert!(graph.nodes_by_label(ASSOCIATION_LABEL).is_empty());
        assert!(graph.nodes_by_label(ASSERTION_LABEL).is_empty());

        let filtree = ObrainConversationMemory::new(store)
            .with_conversation_graph()
            .with_source_filter(Rc::new(SansSource("source-2")));
        assert_eq!(
            filtree.recall(&query).await.unwrap(),
            std::slice::from_ref(&a)
        );

        let source = |id: &str| MemoryMessageRef {
            conversation: identity.conversation.clone(),
            id: id.into(),
        };
        let refus = MemoryFeedback {
            id: "refus-explicite".into(),
            identity: identity.clone(),
            first: source("source-1"),
            second: source("source-2"),
            kind: MemoryFeedbackKind::Rejected,
        };
        memory.feedback(&refus).await.unwrap();
        memory.feedback(&refus).await.unwrap();
        assert_eq!(graph.nodes_by_label(ASSOCIATION_LABEL).len(), 1);
        assert_eq!(memory.recall(&query).await.unwrap(), [a]);
    }

    #[tokio::test]
    async fn entree_deja_en_file_avant_publication_et_absence_de_preuve_ne_relient_pas() {
        for next in [None, Some(3)] {
            let dir = tempfile::tempdir().unwrap();
            let store = ObrainStore::open(dir.path().join("chevauche.obrain")).unwrap();
            let memory = ObrainConversationMemory::new(store).with_conversation_graph();
            let a = echange(1, "spectrographe", "prisme boréal");
            let b = echange(2, "prisme boréal", "rotation");
            match next {
                Some(n) => memory.observe_published(&a, n).await.unwrap(),
                None => memory.observe(&a).await.unwrap(),
            }
            memory.observe_published(&b, 3).await.unwrap();
            assert_eq!(
                memory
                    .recall(&MemoryQuery {
                        identity: &a.identity,
                        text: "spectrographe",
                    })
                    .await
                    .unwrap(),
                [a]
            );
        }
    }

    #[tokio::test]
    async fn trois_points_de_depart_mais_pas_un_quatrieme() {
        let dir = tempfile::tempdir().unwrap();
        let store = ObrainStore::open(dir.path().join("trois-graines.obrain")).unwrap();
        let memory = ObrainConversationMemory::new(store.clone()).with_conversation_graph();
        let a = echange(1, "prisme boréal", "declencheur");
        memory.observe(&a).await.unwrap();
        for n in 2..=4 {
            memory
                .observe(&echange(n, &format!("theme{n} propre{n}"), "declencheur"))
                .await
                .unwrap();
        }
        let cible = echange(5, "prisme boréal", "rotation");
        memory.observe(&cible).await.unwrap();
        let query = MemoryQuery {
            identity: &a.identity,
            text: "declencheur",
        };
        let quatre = memory.recall(&query).await.unwrap();
        assert_eq!(quatre.len(), 4);
        assert!(
            !quatre.contains(&cible),
            "le 4e résultat direct ne doit pas amorcer le graphe"
        );
        let trois = ObrainConversationMemory::new(store)
            .with_conversation_graph()
            .with_source_filter(Rc::new(SansSource("source-4")))
            .recall(&query)
            .await
            .unwrap();
        assert_eq!(trois.len(), 4);
        assert!(
            trois.contains(&cible),
            "le 3e point de départ doit encore participer"
        );
    }

    #[tokio::test]
    async fn au_plus_deux_places_libres_sur_huit_sans_supplanter_les_resultats_directs() {
        let motifs = [
            "prisme boréal",
            "accord mineur",
            "cristal orange",
            "jardin suspendu",
        ];
        for directs in 5..=8 {
            let dir = tempfile::tempdir().unwrap();
            let store = ObrainStore::open(dir.path().join("huit-places.obrain")).unwrap();
            let memory = ObrainConversationMemory::new(store).with_conversation_graph();
            let mut a = echange(1, &motifs.join(". "), "declencheur");
            a.at_ms = 90_000; // Le pont est l'un des trois premiers résultats directs.
            memory.observe(&a).await.unwrap();
            let mut attendus = vec![a.clone()];
            for n in 2..=directs {
                let e = echange(n, &format!("theme{n} propre{n}"), "declencheur");
                memory.observe(&e).await.unwrap();
                attendus.push(e);
            }
            for (i, motif) in motifs.iter().enumerate() {
                memory
                    .observe(&echange(100 + i as u64, motif, "rotation"))
                    .await
                    .unwrap();
            }
            let rows = memory
                .recall(&MemoryQuery {
                    identity: &a.identity,
                    text: "declencheur",
                })
                .await
                .unwrap();
            let places = (8 - directs).min(2) as usize;
            assert_eq!(rows.len(), directs as usize + places, "{directs} directs");
            assert_eq!(rows.iter().filter(|e| e.input_id >= 100).count(), places);
            assert!(
                attendus.iter().all(|e| rows.contains(e)),
                "aucun résultat direct évincé"
            );
        }
    }

    #[tokio::test]
    async fn ni_echo_du_modele_ni_mots_disperses_ni_paire_courte_ne_relient_deux_echanges() {
        let dir = tempfile::tempdir().unwrap();
        let store = ObrainStore::open(dir.path().join("echo.obrain")).unwrap();
        let memory = ObrainConversationMemory::new(store).with_conversation_graph();
        let a = echange(1, "spectrographe", "prisme boréal lune rose");
        memory.observe_published(&a, 2).await.unwrap();
        for autre in [
            echange(2, "rotation", "prisme boréal"),
            echange(3, "prisme isolé boréal", "objectif"),
            echange(4, "lune rose", "cratère"),
        ] {
            memory
                .observe_published(&autre, autre.input_id + 1)
                .await
                .unwrap();
        }
        let query = MemoryQuery {
            identity: &a.identity,
            text: "spectrographe",
        };
        assert_eq!(memory.recall(&query).await.unwrap(), [a]);
    }
}
