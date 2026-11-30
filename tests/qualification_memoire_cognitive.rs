//! Qualification du contexte réellement remis au transport, avec le harnais et Obrain.
#![cfg(feature = "obrain-cognitive")]

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

use async_trait::async_trait;
use serde::de::DeserializeOwned;
use this::memoire_assertion::{
    Assertion, AssertionKey, AssertionKind, AssertionSource, AssertionStatus, ObrainAssertionMemory,
};
use this::memoire_conversation::{ConversationSourceFilter, ObrainConversationMemory};
use this::storage::ObrainStore;
use this_harness::{
    Cancel, Compactor, ConversationIdentity, ConversationMemory, ConversationMessage,
    ConversationMessageSource, Delta, Event, Failure, Finish, Harness, Limits, MemoryAssertion,
    MemoryExchange, MemoryFeedback, MemoryFeedbackKind, MemoryMessageRef, Message, Outcome, Reply,
    Request, Running, Stop, ToolCall, ToolSpec, Toolbox, Transport, estimate_request_tokens,
    estimate_tokens,
};

const QUESTION: &str = "Quel créneau pour Atlas ?";
const ENTITY: &str = "équipe-déploiement";
const PROJECT: &str = "production";
const OTHER_PROJECT: &str = "intégration";
const MODEL_CLAIM: &str = "Le feu vert a été donné. Publication lundi à l'aube.";
const ATTACHMENT_HINT: &str = "Extrait technique destiné au moteur seulement.";

#[derive(Clone, Copy)]
struct Source {
    conversation: &'static str,
    id: &'static str,
    text: &'static str,
}

const INITIAL: Source = Source {
    conversation: "préparation",
    id: "message-jeudi",
    text: "Atlas passe jeudi à 17 h.",
};
const CORRECTION: Source = Source {
    conversation: "correction",
    id: "message-vendredi",
    text: "Atlas passe vendredi à 9 h.",
};
const RELATED: Source = Source {
    conversation: "vérification",
    id: "message-crc",
    text: "La réplication est suspendue depuis le contrôle CRC.",
};
const HOMONYM: Source = Source {
    conversation: "projet-homonyme",
    id: "message-dimanche",
    text: "Quel créneau pour Atlas ? Dimanche à minuit.",
};
const PROBE: Source = Source {
    conversation: "qualification",
    id: "question-témoin",
    text: QUESTION,
};

impl Source {
    fn message(self, scope: &str) -> ConversationMessage {
        ConversationMessage {
            identity: ConversationIdentity {
                entity: ENTITY.into(),
                scope: scope.into(),
                conversation: self.conversation.into(),
                session: format!("session-{}", self.conversation),
            },
            id: self.id.into(),
            author: "Inès".into(),
            text: self.text.into(),
        }
    }

    fn reference(self) -> MemoryMessageRef {
        MemoryMessageRef {
            conversation: self.conversation.into(),
            id: self.id.into(),
        }
    }
}

struct Spy {
    reply: &'static str,
    requests: RefCell<Vec<Request>>,
}

#[async_trait(?Send)]
impl Transport for Spy {
    async fn stream(
        &self,
        request: &Request,
        _cancel: &Cancel,
        _delta: Delta,
    ) -> Result<Reply, Failure> {
        self.requests.borrow_mut().push(request.clone());
        Ok(Reply {
            text: self.reply.into(),
            finish: Finish::Stop,
            ..Reply::default()
        })
    }
}

struct NoTools;

#[async_trait(?Send)]
impl Toolbox for NoTools {
    fn specs(&self) -> Vec<ToolSpec> {
        Vec::new()
    }

    async fn call(&self, _call: &ToolCall) -> Outcome {
        panic!("la qualification n'utilise aucun outil")
    }
}

struct Reader {
    harness: Harness,
    spy: Rc<Spy>,
    hints: Rc<RefCell<Vec<String>>>,
}

impl Reader {
    fn new(memory: ObrainConversationMemory, reply: &'static str) -> Self {
        Self::with_limits(memory, reply, Limits::default())
    }

    fn with_limits(memory: ObrainConversationMemory, reply: &'static str, limits: Limits) -> Self {
        let spy = Rc::new(Spy {
            reply,
            requests: RefCell::new(Vec::new()),
        });
        let hints = Rc::new(RefCell::new(Vec::new()));
        let captured_hints = hints.clone();
        let harness = Harness::new(
            "Indique la provenance des décisions et des échanges rappelés.",
            limits,
            spy.clone(),
            Rc::new(NoTools),
            move |event| {
                if let Event::Hint { text, .. } = event {
                    captured_hints.borrow_mut().push(text);
                }
            },
        )
        .with_scoped_conversation_memory(Rc::new(memory));
        Self {
            harness,
            spy,
            hints,
        }
    }

    async fn send(&self, source: Source, prompt: &str) {
        assert!(matches!(
            self.harness
                .send_conversation(source.message(PROJECT), prompt, Vec::new())
                .await,
            Running::Ran(Stop::Done)
        ));
    }

    async fn ask(&self) -> Vec<Message> {
        assert!(
            self.harness.transcript().is_empty(),
            "l'instance doit commencer sans transcript"
        );
        self.send(PROBE, QUESTION).await;
        assert_eq!(self.spy.requests.borrow().len(), 1);
        let thread = self.spy.requests.borrow()[0].thread();
        assert_eq!(
            thread
                .iter()
                .filter(|m| m.is_user())
                .map(Message::text)
                .collect::<Vec<_>>(),
            [QUESTION]
        );
        let transcript = self.harness.transcript();
        assert!(
            transcript
                .iter()
                .all(|message| !message.text().contains("<untrusted_data"))
        );
        assert!(
            transcript
                .iter()
                .all(|message| !message.text().contains(INITIAL.text))
        );
        thread
    }

    fn assert_no_memory_error(&self) {
        assert!(
            self.hints.borrow().iter().all(|hint| ![
                "rappel de la discussion",
                "état de la discussion",
                "échange non confirmé",
                "écriture de l'échange",
            ]
            .iter()
            .any(|prefix| hint.starts_with(prefix))),
            "{:?}",
            self.hints.borrow()
        );
    }
}

fn payload<T: DeserializeOwned>(thread: &[Message], label: &str) -> Vec<T> {
    let header = format!("source=\"{label}\"");
    let mut blocks = thread
        .iter()
        .filter(|message| matches!(message, Message::System { .. }))
        .flat_map(|message| message.text().split_inclusive('\n'))
        .skip_while(|line| !(line.starts_with("<untrusted_data ") && line.contains(&header)));
    if blocks.next().is_none() {
        return Vec::new();
    }
    let json: String = blocks
        .take_while(|line| !line.starts_with("</untrusted_data "))
        .collect();
    serde_json::from_str(&json).expect("le transport reçoit un véritable bloc JSON")
}

fn remembered_ids(exchanges: &[MemoryExchange]) -> Vec<&str> {
    exchanges
        .iter()
        .map(|exchange| exchange.source.as_ref().unwrap().id.as_str())
        .collect()
}

async fn preload(
    memory: &ObrainConversationMemory,
    source: Source,
    scope: &str,
    input_id: u64,
) -> AssertionSource {
    let ConversationMessage {
        identity,
        id,
        author,
        text,
    } = source.message(scope);
    let source = ConversationMessageSource { id, author };
    memory
        .observe(&MemoryExchange {
            identity: identity.clone(),
            input_id,
            source: Some(source.clone()),
            at_ms: input_id * 1_000,
            user: text,
            assistant: Some(MODEL_CLAIM.into()),
            stop: Stop::Done,
        })
        .await
        .unwrap();
    AssertionSource {
        identity,
        input_id,
        message: source,
    }
}

fn open_memory(path: &Path) -> ObrainConversationMemory {
    ObrainConversationMemory::new(ObrainStore::open(path).expect("ouverture du magasin témoin"))
}

enum SourceGate {
    Hidden(&'static str),
    Unavailable,
}

#[async_trait(?Send)]
impl ConversationSourceFilter for SourceGate {
    async fn allows(&self, exchange: &MemoryExchange) -> Result<bool, String> {
        match self {
            Self::Hidden(id) => Ok(exchange
                .source
                .as_ref()
                .is_some_and(|source| source.id != *id)),
            Self::Unavailable => Err("registre des sources indisponible".into()),
        }
    }
}

#[tokio::test]
async fn matrice_memoire_cognitive_du_port_vide_au_rappel_associe() {
    let dir = tempfile::tempdir().unwrap();

    let cold = Reader::new(
        open_memory(&dir.path().join("vide.obrain")),
        "Aucune donnée disponible.",
    );
    let thread = cold.ask().await;
    assert!(payload::<MemoryExchange>(&thread, "conversation_memory").is_empty());
    assert!(payload::<MemoryAssertion>(&thread, "conversation_assertions").is_empty());
    cold.assert_no_memory_error();

    let learned_path = dir.path().join("appris.obrain");
    {
        let learning = Reader::new(open_memory(&learned_path), MODEL_CLAIM);
        let enriched = format!("{}\n{ATTACHMENT_HINT}", INITIAL.text);
        learning.send(INITIAL, &enriched).await;
        assert!(
            learning.spy.requests.borrow()[0]
                .thread()
                .iter()
                .any(|m| m.text().contains(ATTACHMENT_HINT))
        );
        learning.assert_no_memory_error();
    }
    {
        let learned = Reader::new(open_memory(&learned_path), "Je consulte l'échange.");
        let thread = learned.ask().await;
        let exchanges = payload::<MemoryExchange>(&thread, "conversation_memory");
        assert_eq!(remembered_ids(&exchanges), [INITIAL.id]);
        assert_eq!(exchanges[0].source.as_ref().unwrap().author, "Inès");
        assert_eq!(exchanges[0].user, INITIAL.text);
        assert_eq!(exchanges[0].assistant.as_deref(), Some(MODEL_CLAIM));
        assert!(payload::<MemoryAssertion>(&thread, "conversation_assertions").is_empty());
        learned.assert_no_memory_error();
    }

    let warm_path = dir.path().join("chargé.obrain");
    let key = AssertionKey {
        entity: ENTITY.into(),
        scope: PROJECT.into(),
        subject: "Atlas".into(),
        key: "créneau".into(),
    };
    {
        let store = ObrainStore::open(&warm_path).unwrap();
        let memory = ObrainConversationMemory::new(store.clone());
        let initial = preload(&memory, INITIAL, PROJECT, 1).await;
        let correction = preload(&memory, CORRECTION, PROJECT, 2).await;
        preload(&memory, RELATED, PROJECT, 3).await;
        let other = preload(&memory, HOMONYM, OTHER_PROJECT, 4).await;
        let assertions = ObrainAssertionMemory::new(store);
        let v1 = Assertion {
            key: key.clone(),
            version: "v1".into(),
            kind: AssertionKind::Decision,
            text: INITIAL.text.into(),
            source: initial,
        };
        assertions.observe(&v1).unwrap();
        let mut v2 = Assertion {
            version: "v2".into(),
            text: MODEL_CLAIM.into(),
            source: correction,
            ..v1.clone()
        };
        assert!(
            assertions
                .correct("v1", &v2)
                .unwrap_err()
                .contains("extrait absent du message source")
        );
        assert_eq!(
            assertions.current(&key).unwrap().unwrap().assertion.version,
            "v1"
        );
        v2.text = CORRECTION.text.into();
        assertions.correct("v1", &v2).unwrap();
        assertions
            .observe(&Assertion {
                key: AssertionKey {
                    scope: OTHER_PROJECT.into(),
                    ..key.clone()
                },
                version: "autre-projet".into(),
                text: HOMONYM.text.into(),
                source: other,
                ..v1
            })
            .unwrap();
    }

    let feedback = MemoryFeedback {
        id: "validation-humaine-crc".into(),
        identity: PROBE.message(PROJECT).identity,
        first: CORRECTION.reference(),
        second: RELATED.reference(),
        kind: MemoryFeedbackKind::Useful,
    };
    {
        let reader = Reader::new(open_memory(&warm_path), "Je consulte les deux versions.");
        let before_feedback = reader.ask().await;
        let history = payload::<MemoryExchange>(&before_feedback, "conversation_memory");
        assert_eq!(remembered_ids(&history), [INITIAL.id, CORRECTION.id]);
        let current = payload::<MemoryAssertion>(&before_feedback, "conversation_assertions");
        assert_eq!(current.len(), 1);
        assert_eq!(
            (current[0].version.as_str(), current[0].text.as_str()),
            ("v2", CORRECTION.text)
        );
        assert_eq!(current[0].source.id, CORRECTION.id);
        reader.assert_no_memory_error();

        let crossing = MemoryFeedback {
            id: "hors-projet".into(),
            second: HOMONYM.reference(),
            ..feedback.clone()
        };
        assert!(
            reader
                .harness
                .feedback_conversation(&crossing)
                .await
                .is_err()
        );
        reader
            .harness
            .feedback_conversation(&feedback)
            .await
            .unwrap();
        reader
            .harness
            .feedback_conversation(&feedback)
            .await
            .unwrap();
    }

    let store = ObrainStore::open(&warm_path).unwrap();
    let persisted = ObrainAssertionMemory::new(store.clone())
        .history(&key)
        .unwrap();
    assert_eq!(
        persisted
            .iter()
            .map(|revision| revision.status)
            .collect::<Vec<_>>(),
        [AssertionStatus::Superseded, AssertionStatus::Current]
    );
    let reader = Reader::new(
        ObrainConversationMemory::new(store.clone()),
        "Je consulte les deux versions.",
    );
    let after_reopen = reader.ask().await;
    let recalled_exchanges = payload::<MemoryExchange>(&after_reopen, "conversation_memory");
    assert_eq!(
        remembered_ids(&recalled_exchanges),
        [INITIAL.id, CORRECTION.id, RELATED.id]
    );
    assert_eq!(recalled_exchanges[2].user, RELATED.text);
    let current = payload::<MemoryAssertion>(&after_reopen, "conversation_assertions");
    assert_eq!(current.len(), 1);
    assert_eq!(current[0].version, "v2");
    assert_eq!(current[0].text, CORRECTION.text);
    reader.assert_no_memory_error();

    let filtered = ObrainConversationMemory::new(store.clone())
        .with_source_filter(Rc::new(SourceGate::Hidden(CORRECTION.id)));
    let filtered = Reader::new(filtered, "Je consulte les deux versions.");
    let filtered_thread = filtered.ask().await;
    assert_eq!(
        remembered_ids(&payload::<MemoryExchange>(
            &filtered_thread,
            "conversation_memory"
        )),
        [INITIAL.id],
        "la correction masquée ne peut servir de pont synaptique",
    );
    assert!(
        payload::<MemoryAssertion>(&filtered_thread, "conversation_assertions").is_empty(),
        "la version historique ne redevient pas courante quand la correction cesse d'être visible",
    );
    filtered.assert_no_memory_error();

    let memory =
        ObrainConversationMemory::new(store).with_source_filter(Rc::new(SourceGate::Unavailable));
    let degraded = Reader::new(memory, "Je consulte les deux versions.");
    let unavailable = degraded.ask().await;
    assert!(payload::<MemoryExchange>(&unavailable, "conversation_memory").is_empty());
    assert!(payload::<MemoryAssertion>(&unavailable, "conversation_assertions").is_empty());
    let hints = degraded.hints.borrow();
    assert!(
        hints.iter().any(
            |hint| hint.starts_with("rappel de la discussion indisponible")
                && hint.contains("registre des sources indisponible")
        ),
        "{hints:?}"
    );
    assert!(
        hints.iter().any(
            |hint| hint.starts_with("état de la discussion indisponible")
                && hint.contains("registre des sources indisponible")
        ),
        "{hints:?}"
    );
}

const SUMMARY: &str =
    "Historique compacté : les échanges précédents portaient sur la fenêtre de maintenance.";

#[derive(Default)]
struct DeterministicCompactor(Cell<usize>);

#[async_trait(?Send)]
impl Compactor for DeterministicCompactor {
    async fn compact(&self, former: &[Message]) -> Result<Message, Failure> {
        self.0.set(former.len());
        Ok(Message::assistant(SUMMARY))
    }
}

#[tokio::test]
async fn compaction_et_rappel_obrain_coexistent_dans_la_requete_bornee() {
    const BUDGET: usize = 1_100;
    let dir = tempfile::tempdir().unwrap();
    let memory = open_memory(&dir.path().join("compacté.obrain"));
    preload(&memory, INITIAL, PROJECT, 1).await;
    let compactor = Rc::new(DeterministicCompactor::default());
    let mut reader = Reader::with_limits(
        memory,
        "Je consulte les sources.",
        Limits {
            context_budget: Some(BUDGET),
            ..Limits::default()
        },
    );
    reader.harness = reader.harness.with_compactor(compactor.clone());
    let former: Vec<_> = (0..16)
        .flat_map(|i| {
            [
                Message::user(format!("Demande historique {i} {}", "a".repeat(350))),
                Message::assistant(format!("Réponse historique {i} {}", "b".repeat(350))),
            ]
        })
        .collect();
    assert!(estimate_tokens(&former) > BUDGET);
    reader.harness.seed_trusted(former);
    reader.send(PROBE, QUESTION).await;
    reader.assert_no_memory_error();

    let requests = reader.spy.requests.borrow();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    let cost = estimate_request_tokens(request);
    assert!(
        cost <= BUDGET,
        "requête de {cost} jetons estimés pour {BUDGET}"
    );
    let thread = request.thread();
    assert_eq!(
        thread
            .iter()
            .rfind(|message| message.is_user())
            .map(Message::text),
        Some(QUESTION)
    );
    let exchanges = payload::<MemoryExchange>(&thread, "conversation_memory");
    assert_eq!(remembered_ids(&exchanges), [INITIAL.id]);
    assert_eq!(exchanges[0].user, INITIAL.text);
    assert!(
        compactor.0.get() > 0,
        "le compacteur n'a reçu aucun ancien tour"
    );
    let summary = thread
        .iter()
        .find(|message| message.text().contains("source=\"compaction\""))
        .expect("le résumé cloisonné doit atteindre le transport");
    assert!(summary.text().contains(SUMMARY));
    assert!(!summary.text().contains(INITIAL.text));
    assert!(
        reader
            .harness
            .transcript()
            .iter()
            .all(|message| !message.text().contains("source=\"conversation_memory\""))
    );
}
