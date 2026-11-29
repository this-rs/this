//! Le rappel synaptique lit des liens appris pendant un autre processus.
#![cfg(feature = "obrain-cognitive")]

use std::cell::RefCell;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;

use async_trait::async_trait;
use obrain_core::graph::traits::GraphStore;

use this::memoire_conversation::{ConversationSourceFilter, ObrainConversationMemory};
use this::memoire_synaptique::ASSOCIATION_LABEL;
use this::storage::ObrainStore;
use this_harness::{
    Cancel, ConversationIdentity, ConversationMemory, ConversationMessage,
    ConversationMessageSource, Delta, Failure, Finish, Harness, Limits, MemoryExchange,
    MemoryFeedback, MemoryFeedbackKind, MemoryMessageRef, MemoryQuery, Message, Outcome, Reply,
    Request, Running, Stop, ToolCall, ToolSpec, Toolbox, Transport,
};

#[derive(Default)]
struct TransportTemoin(RefCell<Vec<Message>>);

#[async_trait(?Send)]
impl Transport for TransportTemoin {
    async fn stream(
        &self,
        request: &Request,
        _cancel: &Cancel,
        _delta: Delta,
    ) -> Result<Reply, Failure> {
        self.0.replace(request.thread());
        Ok(Reply {
            text: "J'ai vérifié le contexte.".into(),
            finish: Finish::Stop,
            ..Reply::default()
        })
    }
}

struct SansMessage(String);

#[async_trait(?Send)]
impl ConversationSourceFilter for SansMessage {
    async fn allows(&self, exchange: &MemoryExchange) -> Result<bool, String> {
        Ok(exchange
            .source
            .as_ref()
            .is_some_and(|source| source.id != self.0))
    }
}

struct SansOutils;

#[async_trait(?Send)]
impl Toolbox for SansOutils {
    fn specs(&self) -> Vec<ToolSpec> {
        Vec::new()
    }

    async fn call(&self, _: &ToolCall) -> Outcome {
        unreachable!("aucun outil dans le parcours mémoire")
    }
}

fn identity(scope: &str, conversation: &str) -> ConversationIdentity {
    ConversationIdentity {
        entity: "responsable".into(),
        scope: scope.into(),
        conversation: conversation.into(),
        session: format!("session-{conversation}"),
    }
}

fn source(conversation: &str, id: &str) -> MemoryMessageRef {
    MemoryMessageRef {
        conversation: conversation.into(),
        id: id.into(),
    }
}

fn exchange(source: &MemoryMessageRef, scope: &str, id: u64, text: &str) -> MemoryExchange {
    MemoryExchange {
        identity: identity(scope, &source.conversation),
        input_id: id,
        source: Some(ConversationMessageSource {
            id: source.id.clone(),
            author: "Inès".into(),
        }),
        at_ms: id * 1000,
        user: text.into(),
        assistant: None,
        stop: Stop::Done,
    }
}

async fn recalled(
    memory: &ObrainConversationMemory,
    identity: &ConversationIdentity,
) -> Vec<String> {
    memory
        .recall(&MemoryQuery {
            identity,
            text: "bastion",
        })
        .await
        .expect("rappel")
        .into_iter()
        .map(|exchange| exchange.source.expect("source").id)
        .collect()
}

fn associations(store: &ObrainStore) -> usize {
    store
        .db()
        .substrate_handle()
        .unwrap()
        .nodes_by_label(ASSOCIATION_LABEL)
        .len()
}

#[tokio::test]
async fn les_associations_rejouables_survivent_au_redemarrage() {
    const PHASE: &str = "THIS_MEMOIRE_SYNAPTIQUE_PHASE";
    const PATH: &str = "THIS_MEMOIRE_SYNAPTIQUE_PATH";

    let identity = identity("production", "préparation");
    let origine = source("préparation", "déploiement");
    let lien = source("diagnostic", "incident");
    let consequence = source("continuité", "sauvegarde");
    let prive = source("privé", "secret");
    let associer = |id: &str, first: &MemoryMessageRef, second: &MemoryMessageRef| MemoryFeedback {
        id: id.into(),
        identity: identity.clone(),
        first: first.clone(),
        second: second.clone(),
        kind: MemoryFeedbackKind::Useful,
    };
    match std::env::var(PHASE).as_deref() {
        Ok("formation") => {
            let path = std::env::var_os(PATH).expect("chemin d'Obrain");
            let store = ObrainStore::open(Path::new(&path)).unwrap();
            let memory = ObrainConversationMemory::new(store.clone());
            for (source, scope, id, text) in [
                (&origine, "production", 1, "Accès au bastion"),
                (&lien, "production", 2, "Incident réseau"),
                (&consequence, "production", 3, "Sauvegarde obsolète"),
                (&prive, "investigation", 4, "Bastion privé"),
            ] {
                memory
                    .observe(&exchange(source, scope, id, text))
                    .await
                    .unwrap();
            }
            assert_eq!(recalled(&memory, &identity).await, ["déploiement"]);

            let premier = associer("premier", &origine, &lien);
            for source_masquee in [&origine, &lien] {
                let filtree = ObrainConversationMemory::new(store.clone())
                    .with_source_filter(Rc::new(SansMessage(source_masquee.id.clone())));
                assert!(filtree.feedback(&premier).await.is_err());
                assert_eq!(associations(&store), 0);
                assert_eq!(recalled(&memory, &identity).await, ["déploiement"]);
            }

            let filtree = ObrainConversationMemory::new(store.clone())
                .with_source_filter(Rc::new(SansMessage("message-inexistant".into())));
            filtree.feedback(&premier).await.unwrap();
            // Une réponse perdue peut être rejouée avec le même identifiant.
            memory.feedback(&premier).await.unwrap();
            let mut divergent = premier.clone();
            divergent.kind = MemoryFeedbackKind::Rejected;
            assert!(memory.feedback(&divergent).await.is_err());
            assert!(
                memory
                    .feedback(&associer("interdit", &origine, &prive))
                    .await
                    .is_err()
            );
            for n in 0..3 {
                memory
                    .feedback(&associer(&format!("second-{n}"), &lien, &consequence))
                    .await
                    .unwrap();
            }
            assert_eq!(
                recalled(&memory, &identity).await,
                ["déploiement", "incident", "sauvegarde"]
            );
        }
        Ok("reprise") => {
            let path = std::env::var_os(PATH).expect("chemin d'Obrain");
            let store = ObrainStore::open(Path::new(&path)).unwrap();
            let memory = ObrainConversationMemory::new(store.clone());
            let events = associations(&store);
            assert_eq!(events, 4);
            let mut rejeu = associer("premier", &lien, &origine);
            rejeu.identity.session = "session-après-redémarrage".into();
            memory.feedback(&rejeu).await.unwrap();
            rejeu.identity.conversation = "autre-fil-de-confirmation".into();
            assert!(memory.feedback(&rejeu).await.is_err());
            assert_eq!(associations(&store), events);
            for _ in 0..4 {
                assert_eq!(
                    recalled(&memory, &identity).await,
                    ["déploiement", "incident", "sauvegarde"]
                );
            }
            let hors_pont = ObrainConversationMemory::new(store.clone()).with_conversations(
                [
                    origine.conversation.clone(),
                    consequence.conversation.clone(),
                ]
                .into(),
            );
            assert_eq!(recalled(&hors_pont, &identity).await, ["déploiement"]);
            let hors_message = ObrainConversationMemory::new(store)
                .with_source_filter(Rc::new(SansMessage(lien.id.clone())));
            assert_eq!(recalled(&hors_message, &identity).await, ["déploiement"]);

            for n in 0..8 {
                let mut feedback = associer(&format!("affaiblir-{n}"), &origine, &lien);
                feedback.kind = MemoryFeedbackKind::Rejected;
                memory.feedback(&feedback).await.unwrap();
            }
            assert_eq!(recalled(&memory, &identity).await, ["déploiement"]);
            memory
                .feedback(&associer("rétabli", &origine, &lien))
                .await
                .unwrap();
            assert_eq!(
                recalled(&memory, &identity).await,
                ["déploiement", "incident", "sauvegarde"]
            );
            let moteur = Rc::new(TransportTemoin::default());
            let harnais = Harness::new(
                "Prépare le déploiement.",
                Limits::default(),
                moteur.clone(),
                Rc::new(SansOutils),
                |_| {},
            )
            .with_scoped_conversation_memory(Rc::new(memory));
            // Les questions répétées ont le même score lexical que la source.
            // La dernière fait correspondre les deux extrémités du lien.
            const REPETITIONS: usize = 12;
            for (n, texte) in std::iter::repeat_n("bastion", REPETITIONS)
                .chain(["bastion sauvegarde"])
                .enumerate()
            {
                let question = ConversationMessage {
                    identity: identity.clone(),
                    id: format!("question-{n}"),
                    author: "Inès".into(),
                    text: texte.into(),
                };
                assert_eq!(
                    harnais.send_conversation(question, texte, Vec::new()).await,
                    Running::Ran(Stop::Done)
                );
                if n + 1 >= REPETITIONS {
                    let fil = moteur.0.borrow();
                    let contexte = fil
                        .iter()
                        .find(|m| m.text().contains("source=\"conversation_memory\""))
                        .expect("ensemble rappelé et reçu par le transport")
                        .text();
                    assert!(contexte.contains("Accès au bastion"), "{contexte}");
                    assert!(contexte.contains("Sauvegarde obsolète"), "{contexte}");
                    assert!(!contexte.contains("Bastion privé"), "{contexte}");
                }
            }
            assert!(
                harnais
                    .transcript()
                    .iter()
                    .all(|m| !m.text().contains("Sauvegarde obsolète"))
            );
        }
        Ok(mode) => panic!("phase inconnue : {mode}"),
        Err(_) => {
            let dir = tempfile::tempdir().expect("répertoire");
            let path = dir.path().join("memoire.obrain");
            for phase in ["formation", "reprise"] {
                let output = Command::new(std::env::current_exe().unwrap())
                    .args([
                        "--exact",
                        "les_associations_rejouables_survivent_au_redemarrage",
                        "--nocapture",
                    ])
                    .env(PHASE, phase)
                    .env(PATH, &path)
                    .output()
                    .expect("processus témoin");
                assert!(
                    output.status.success(),
                    "{phase}\n{}\n{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                );
            }
        }
    }
}
