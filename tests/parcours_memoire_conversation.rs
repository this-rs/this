//! Une discussion normale alimente Obrain et revient dans le contexte d'un autre processus.
#![cfg(feature = "obrain")]

use std::cell::RefCell;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;

use async_trait::async_trait;
use this::memoire_conversation::ObrainConversationMemory;
use this::storage::obrain::ObrainStore;
use this_harness::{
    Cancel, ConversationIdentity, Delta, Event, Failure, Finish, Harness, Limits, Message, Outcome,
    Reply, Request, Running, Stop, ToolCall, Toolbox, Transport,
};

struct Script {
    requests: RefCell<Vec<Request>>,
}

#[async_trait(?Send)]
impl Transport for Script {
    async fn stream(
        &self,
        request: &Request,
        _cancel: &Cancel,
        _delta: Delta,
    ) -> Result<Reply, Failure> {
        self.requests.borrow_mut().push(request.clone());
        Ok(Reply {
            text: "Compris.".into(),
            calls: Vec::new(),
            finish: Finish::Stop,
            served: None,
            usage: None,
        })
    }
}

struct NoTools;

#[async_trait(?Send)]
impl Toolbox for NoTools {
    fn specs(&self) -> Vec<this_harness::ToolSpec> {
        Vec::new()
    }

    async fn call(&self, _call: &ToolCall) -> Outcome {
        unreachable!("ce scénario ne fait appel à aucun outil");
    }
}

fn harness(path: &Path, scope: &str, conversation: &str, session: &str) -> (Harness, Rc<Script>) {
    let store = ObrainStore::open(path).expect("ouverture d'Obrain");
    let transport = Rc::new(Script {
        requests: RefCell::new(Vec::new()),
    });
    let identity = ConversationIdentity {
        entity: "agent-livraison".into(),
        scope: scope.into(),
        conversation: conversation.into(),
        session: session.into(),
    };
    let harness = Harness::new(
        "Aide à préparer la livraison.",
        Limits::default(),
        transport.clone(),
        Rc::new(NoTools),
        |event| {
            if let Event::Hint { text, .. } = event {
                assert!(
                    !text.starts_with("rappel de la discussion")
                        && !text.starts_with("échange non confirmé"),
                    "{text}"
                );
            }
        },
    )
    .with_conversation_memory(identity, Rc::new(ObrainConversationMemory::new(store)));
    (harness, transport)
}

#[tokio::test]
async fn discussion_retrouvee_apres_redemarrage() {
    const PHASE: &str = "THIS_MEMOIRE_CONVERSATION_PHASE";
    const PATH: &str = "THIS_MEMOIRE_CONVERSATION_PATH";
    let question = "Peut-on préparer la livraison pour la fin de semaine ?";
    let decision = "Plan de livraison initial : passer en production jeudi.";
    let correction = "Correction pour la livraison : vendredi, après la sauvegarde.";
    match std::env::var(PHASE).as_deref() {
        Ok("écriture") => {
            let path = std::env::var_os(PATH).expect("chemin d'Obrain");
            let (harness, _) = harness(
                Path::new(&path),
                "production",
                "discussion-source",
                "source",
            );
            assert_eq!(harness.send(decision).await, Running::Ran(Stop::Done));
            assert_eq!(harness.send(correction).await, Running::Ran(Stop::Done));
        }
        Ok("lecture") => {
            let path = std::env::var_os(PATH).expect("chemin d'Obrain");
            let (reader, transport) = harness(Path::new(&path), "production", "reprise", "lecture");
            assert_eq!(reader.send(question).await, Running::Ran(Stop::Done));
            // Le rappel est matérialisé AVANT tout `await` : garder l'emprunt du `RefCell`
            // à travers un point d'attente est un lint (`await_holding_refcell_ref`), et
            // un emprunt long sur un transport n'est jamais nécessaire ici.
            let recall = {
                let requests = transport.requests.borrow();
                let thread = requests[0].thread();
                thread
                    .iter()
                    .filter(|message| matches!(message, Message::System { .. }))
                    .find(|message| message.text().contains("discussion-source"))
                    .unwrap_or_else(|| {
                        panic!("contexte avec la discussion d'origine attendu : {thread:?}")
                    })
                    .text()
                    .to_string()
            };
            assert!(
                recall.contains("source=\"conversation_memory\""),
                "{recall}"
            );
            let initial = recall.find(decision).expect("décision initiale");
            let corrected = recall.find(correction).expect("décision corrigée");
            assert!(initial < corrected, "{recall}");
            assert!(
                !reader
                    .transcript()
                    .iter()
                    .any(|m| m.text().contains(correction))
            );
            drop(reader);

            let (other, transport) = harness(Path::new(&path), "privé", "autre", "autre");
            assert_eq!(other.send(question).await, Running::Ran(Stop::Done));
            let thread = transport.requests.borrow()[0].thread();
            assert!(
                !thread
                    .iter()
                    .any(|m| m.text().contains("discussion-source"))
            );
        }
        Ok(other) => panic!("phase inconnue : {other}"),
        Err(_) => {
            let temp = tempfile::tempdir().expect("répertoire de la recette");
            let path = temp.path().join("obrain");
            for phase in ["écriture", "lecture"] {
                let child = Command::new(std::env::current_exe().expect("binaire courant"))
                    .args([
                        "--exact",
                        "discussion_retrouvee_apres_redemarrage",
                        "--nocapture",
                    ])
                    .env(PHASE, phase)
                    .env(PATH, &path)
                    .output()
                    .expect("exécution de la recette");
                assert!(
                    child.status.success(),
                    "{phase}\n{}\n{}",
                    String::from_utf8_lossy(&child.stdout),
                    String::from_utf8_lossy(&child.stderr)
                );
            }
        }
    }
}
