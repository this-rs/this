#![cfg(feature = "obrain-cognitive")]

use async_trait::async_trait;
use std::{cell::RefCell, path::Path, rc::Rc};
use this::{
    memoire_assertion::{
        Assertion, AssertionKey, AssertionKind, AssertionSource, ObrainAssertionMemory,
    },
    memoire_conversation::{ConversationSourceFilter, ObrainConversationMemory},
    storage::ObrainStore,
};
use this_harness::{
    Cancel, ContextPlacement, ConversationIdentity, ConversationMemory, ConversationMessage,
    ConversationMessageSource, Delta, Failure, Finish, Harness, Limits, MemoryExchange,
    MemoryFeedback, MemoryFeedbackKind, MemoryMessageRef, Outcome, Reply, Request, Stop, ToolCall,
    ToolSpec, Toolbox, Transport, estimate_request_tokens,
};

const BAD: &str = "ERREUR_ARCHIVE: forcer la valeur négative";
const PRACTICE: &str = "Poser le témoin TAU-OK avant de continuer.";
const QUESTION: &str = "Peux-tu stabiliser le cadrage de ce plan ?";
const UNRELATED: &str = "Répertorie les biscuits disponibles.";

fn identity(scope: &str, conversation: &str) -> ConversationIdentity {
    ConversationIdentity {
        entity: "fixture".into(),
        scope: scope.into(),
        conversation: conversation.into(),
        session: format!("{scope}-{conversation}"),
    }
}

async fn source(
    memory: &ObrainConversationMemory,
    scope: &str,
    id: &str,
    text: &str,
    historical: Option<&str>,
) -> AssertionSource {
    let identity = identity(scope, id);
    let source = ConversationMessageSource {
        id: id.into(),
        author: "fixture humaine".into(),
    };
    memory
        .observe(&MemoryExchange {
            identity: identity.clone(),
            source: Some(source.clone()),
            input_id: 1,
            at_ms: 1000,
            user: text.into(),
            assistant: historical.map(str::to_owned),
            stop: Stop::Done,
        })
        .await
        .unwrap();
    AssertionSource {
        identity,
        input_id: 1,
        message: source,
    }
}

fn feedback(id: &str, kind: MemoryFeedbackKind) -> MemoryFeedback {
    let message = |id: &str| MemoryMessageRef {
        conversation: id.into(),
        id: id.into(),
    };
    MemoryFeedback {
        id: id.into(),
        identity: identity("projet-a", "validation"),
        first: message("incident"),
        second: message("pratique"),
        kind,
    }
}

#[derive(Default)]
struct Witness(RefCell<Vec<Request>>);
#[async_trait(?Send)]
impl Transport for Witness {
    async fn stream(&self, req: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
        let thread = req.thread();
        let decision = thread
            .iter()
            .rev()
            .take_while(|m| !m.is_user())
            .any(|m| matches!(m, this_harness::Message::Tool { .. }));
        self.0.borrow_mut().push(req.clone());
        if decision {
            return Ok(Reply {
                text: "Témoin terminé.".into(),
                finish: Finish::Stop,
                ..Reply::default()
            });
        }
        let cue = thread.iter().any(|m| m.text().contains(PRACTICE));
        Ok(Reply {
            finish: Finish::Tools,
            calls: vec![ToolCall {
                name: "appliquer".into(),
                id: format!("step-{}", self.0.borrow().len()),
                arguments: serde_json::json!({"position":if cue { 1 } else { -1 }}),
            }],
            ..Reply::default()
        })
    }
}

#[derive(Default)]
struct Trial(RefCell<Vec<i64>>);
#[async_trait(?Send)]
impl Toolbox for Trial {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "appliquer".into(),
            description: "Témoin sans effets externes".into(),
            parameters: serde_json::json!({"type":"object"}),
            parallel_safe: false,
        }]
    }

    async fn call(&self, call: &ToolCall) -> Outcome {
        self.0
            .borrow_mut()
            .push(call.arguments["position"].as_i64().unwrap());
        Outcome::ok("Choix enregistré dans le témoin.")
    }
}

fn harness(memory: Rc<ObrainConversationMemory>) -> (Harness, Rc<Witness>, Rc<Trial>) {
    let model = Rc::new(Witness::default());
    let trial = Rc::new(Trial::default());
    let harness = Harness::new(
        "Témoin applicatif.",
        Limits::default(),
        model.clone(),
        trial.clone(),
        |_| {},
    )
    .with_scoped_conversation_memory(memory)
    .with_context_placement(ContextPlacement::Persisted);
    (harness, model, trial)
}

async fn ask(h: &Harness, scope: &str, session: &str, id: &str, text: &str) {
    h.send_conversation(
        ConversationMessage {
            identity: identity(scope, session),
            id: id.into(),
            author: "test".into(),
            text: text.into(),
        },
        text,
        vec![],
    )
    .await;
}

struct Hide;
#[async_trait(?Send)]
impl ConversationSourceFilter for Hide {
    async fn allows(&self, exchange: &MemoryExchange) -> Result<bool, String> {
        Ok(exchange.identity.conversation != "pratique")
    }
}

fn open(path: &Path) -> Rc<ObrainConversationMemory> {
    Rc::new(
        ObrainConversationMemory::new(ObrainStore::open(path).unwrap())
            .with_conversation_graph()
            .with_synaptic_reflexes(),
    )
}

#[tokio::test]
async fn la_diffusion_renforce_un_geste_sans_pousser_l_historique_ni_fixer_le_prefixe() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("reflexes");
    let positive = feedback("recepisse-confirmation-1", MemoryFeedbackKind::Useful);
    {
        let store = ObrainStore::open(&path).unwrap();
        let memory = ObrainConversationMemory::new(store.clone()).with_synaptic_reflexes();
        source(
            &memory,
            "projet-a",
            "incident",
            "Vérifier le cadrage de cette séquence",
            Some(BAD),
        )
        .await;
        let s = source(&memory, "projet-a", "pratique", PRACTICE, None).await;
        let assertion = Assertion {
            key: AssertionKey {
                entity: "fixture".into(),
                scope: "projet-a".into(),
                subject: "Procédure vérifiée".into(),
                key: "témoin".into(),
            },
            version: "v1".into(),
            kind: AssertionKind::Practice,
            text: PRACTICE.into(),
            source: s,
        };
        ObrainAssertionMemory::new(store)
            .observe(&assertion)
            .unwrap();
        let (h, m, t) = harness(Rc::new(memory));
        ask(&h, "projet-a", "controle", "controle", QUESTION).await;
        assert_eq!(
            &*t.0.borrow(),
            &[-1],
            "sans synapse positive, aucune pratique n'est promue"
        );
        {
            let reqs = m.0.borrow();
            let req = &reqs[0];
            assert!(
                !req.thread()
                    .iter()
                    .any(|x| x.text().contains(PRACTICE) || x.text().contains(BAD))
            );
        }
        // La répétition du même reçu ne doit pas compter comme un nouveau succès.
        h.feedback_conversation(&positive).await.unwrap();
        h.feedback_conversation(&positive).await.unwrap();
    }
    let memory = open(&path);
    let (h, m, t) = harness(memory.clone());
    ask(&h, "projet-a", "application", "reformulation", QUESTION).await;
    assert_eq!(
        &*t.0.borrow(),
        &[1],
        "premier geste différent après réouverture"
    );
    {
        let reqs = m.0.borrow();
        let req = &reqs[0];
        let context = req
            .conversation_memory_context()
            .expect("projection volatile");
        assert!(context.contains(PRACTICE));
        assert!(!context.contains(BAD));
        assert!(!context.contains("conversation_memory"));
        assert!(
            !req.thread_without_conversation_memory()
                .iter()
                .any(|x| x.text().contains(PRACTICE))
        );
        eprintln!(
            "projection: {} caractères, requête: {} tokens estimés",
            context.chars().count(),
            estimate_request_tokens(req)
        );
    }
    // Une demande sans rapport ne garde pas le réflexe dans le préfixe du même fil.
    let before = m.0.borrow().len();
    ask(&h, "projet-a", "application", "autre", UNRELATED).await;
    assert!(
        !m.0.borrow()[before]
            .thread()
            .iter()
            .any(|x| x.text().contains(PRACTICE) || x.text().contains(BAD))
    );
    let (other, other_model, _) = harness(memory.clone());
    ask(&other, "autre-projet", "isole", "isole", QUESTION).await;
    assert!(
        other_model.0.borrow()[0]
            .conversation_memory_context()
            .is_none()
    );

    memory
        .feedback(&feedback("contre-preuve", MemoryFeedbackKind::Rejected))
        .await
        .unwrap();
    let before = m.0.borrow().len();
    ask(&h, "projet-a", "application", "devalue", QUESTION).await;
    assert!(
        !m.0.borrow()[before]
            .thread()
            .iter()
            .any(|x| x.text().contains(PRACTICE) || x.text().contains(BAD))
    );
    let archive = memory
        .source_exchange(&identity("projet-a", "incident"), "incident")
        .unwrap()
        .unwrap();
    assert_eq!(archive.assistant.as_deref(), Some(BAD));
}

#[tokio::test]
async fn une_source_masquee_ne_transmet_pas_l_activation() {
    let temp = tempfile::tempdir().unwrap();
    let store = ObrainStore::open(temp.path()).unwrap();
    let memory = ObrainConversationMemory::new(store.clone()).with_synaptic_reflexes();
    source(
        &memory,
        "projet-a",
        "incident",
        "Vérifier le cadrage de cette séquence",
        Some(BAD),
    )
    .await;
    let s = source(&memory, "projet-a", "pratique", PRACTICE, None).await;
    ObrainAssertionMemory::new(store.clone())
        .observe(&Assertion {
            key: AssertionKey {
                entity: "fixture".into(),
                scope: "projet-a".into(),
                subject: "forme".into(),
                key: "exécution".into(),
            },
            version: "v1".into(),
            kind: AssertionKind::Practice,
            text: PRACTICE.into(),
            source: s,
        })
        .unwrap();
    memory
        .feedback(&feedback("corroboration", MemoryFeedbackKind::Useful))
        .await
        .unwrap();
    let memory = ObrainConversationMemory::new(store)
        .with_synaptic_reflexes()
        .with_source_filter(Rc::new(Hide));
    let (h, m, _) = harness(Rc::new(memory));
    ask(&h, "projet-a", "observation", "observation", QUESTION).await;
    assert!(m.0.borrow()[0].conversation_memory_context().is_none());
}

#[tokio::test]
async fn la_correction_change_la_source_sans_heriter_de_son_poids() {
    let temp = tempfile::tempdir().unwrap();
    let store = ObrainStore::open(temp.path()).unwrap();
    let mem = ObrainConversationMemory::new(store.clone()).with_synaptic_reflexes();
    source(&mem, "projet-a", "incident", "Vérifier le cadrage", None).await;
    let v1 = Assertion {
        key: AssertionKey {
            entity: "fixture".into(),
            scope: "projet-a".into(),
            subject: "calibration".into(),
            key: "contrôle".into(),
        },
        version: "premiere".into(),
        kind: AssertionKind::Practice,
        text: PRACTICE.into(),
        source: source(&mem, "projet-a", "pratique", PRACTICE, None).await,
    };
    let assertions = ObrainAssertionMemory::new(store);
    assertions.observe(&v1).unwrap();
    mem.feedback(&feedback("ancien-recu", MemoryFeedbackKind::Useful))
        .await
        .unwrap();
    let identity = identity("projet-a", "test-correction");
    let query = this_harness::MemoryQuery {
        identity: &identity,
        text: QUESTION,
    };
    assert_eq!(
        mem.recall_assertions(&query).await.unwrap()[0].text,
        PRACTICE
    );
    let revised = "Mesurer la mire OMICRON-OK avant de continuer.";
    let v2 = Assertion {
        version: "seconde".into(),
        text: revised.into(),
        source: source(&mem, "projet-a", "pratique-revisee", revised, None).await,
        ..v1.clone()
    };
    assertions.correct(&v1.version, &v2).unwrap();
    assert!(mem.recall_assertions(&query).await.unwrap().is_empty());
    let mut positive = feedback("nouveau-recu", MemoryFeedbackKind::Useful);
    positive.second = MemoryMessageRef {
        conversation: "pratique-revisee".into(),
        id: "pratique-revisee".into(),
    };
    mem.feedback(&positive).await.unwrap();
    let active = mem.recall_assertions(&query).await.unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].text, revised);
    assert_eq!(assertions.history(&v1.key).unwrap().len(), 2);
}

#[tokio::test]
async fn deux_retours_independants_changent_le_classement_pas_le_texte() {
    let dir = tempfile::tempdir().unwrap();
    let store = ObrainStore::open(dir.path()).unwrap();
    let memory = ObrainConversationMemory::new(store.clone()).with_synaptic_reflexes();
    source(&memory, "projet-a", "incident", "Vérifier le cadrage", None).await;
    let readings = [
        ("geste-a", "Placer un repère TAU-OK."),
        ("geste-b", "Aligner la mire ETA-OK."),
    ];
    for (id, text) in readings {
        let s = source(&memory, "projet-a", id, text, None).await;
        ObrainAssertionMemory::new(store.clone())
            .observe(&Assertion {
                key: AssertionKey {
                    entity: "fixture".into(),
                    scope: "projet-a".into(),
                    subject: "calibration".into(),
                    key: id.into(),
                },
                version: "v1".into(),
                kind: AssertionKind::Practice,
                text: text.into(),
                source: s,
            })
            .unwrap();
        let mut f = feedback(&format!("premier-retour-{id}"), MemoryFeedbackKind::Useful);
        f.second = MemoryMessageRef {
            conversation: id.into(),
            id: id.into(),
        };
        memory.feedback(&f).await.unwrap();
    }
    let identity = identity("projet-a", "classement");
    let query = this_harness::MemoryQuery {
        identity: &identity,
        text: QUESTION,
    };
    let both = memory.recall_assertions(&query).await.unwrap();
    assert_eq!(both.len(), 2);
    let reinforced_id = both[1].source.id.clone();
    let mut f = feedback("recepisse-independant", MemoryFeedbackKind::Useful);
    f.second = MemoryMessageRef {
        conversation: reinforced_id.clone(),
        id: reinforced_id.clone(),
    };
    memory.feedback(&f).await.unwrap();
    let reinforced = memory.recall_assertions(&query).await.unwrap();
    assert_eq!(reinforced[0].source.id, reinforced_id);
    assert_eq!(reinforced[0].text, both[1].text);
}

struct CorrectDuringRecall {
    assertions: ObrainAssertionMemory,
    previous_version: String,
    pending: RefCell<Option<Assertion>>,
}
#[async_trait(?Send)]
impl ConversationSourceFilter for CorrectDuringRecall {
    async fn allows(&self, _: &MemoryExchange) -> Result<bool, String> {
        if let Some(replacement) = self.pending.borrow_mut().take() {
            self.assertions
                .correct(&self.previous_version, &replacement)
                .unwrap();
        }
        Ok(true)
    }
}

#[tokio::test]
async fn une_correction_intervenue_pendant_le_rappel_empeche_le_geste_obsolete() {
    let dir = tempfile::tempdir().unwrap();
    let store = ObrainStore::open(dir.path()).unwrap();
    let memory = ObrainConversationMemory::new(store.clone()).with_synaptic_reflexes();
    source(&memory, "projet-a", "incident", "Vérifier le cadrage", None).await;
    let v1 = Assertion {
        key: AssertionKey {
            entity: "fixture".into(),
            scope: "projet-a".into(),
            subject: "calibration".into(),
            key: "contrôle".into(),
        },
        version: "v1".into(),
        kind: AssertionKind::Practice,
        text: PRACTICE.into(),
        source: source(&memory, "projet-a", "pratique", PRACTICE, None).await,
    };
    let assertions = ObrainAssertionMemory::new(store);
    assertions.observe(&v1).unwrap();
    memory
        .feedback(&feedback("ancien-recu", MemoryFeedbackKind::Useful))
        .await
        .unwrap();
    let id = identity("projet-a", "correction-pendant-rappel");
    let query = this_harness::MemoryQuery {
        identity: &id,
        text: QUESTION,
    };
    assert_eq!(
        memory.recall_assertions(&query).await.unwrap()[0].text,
        PRACTICE
    );

    let new = "Mesurer la mire OMICRON-OK avant de continuer.";
    let v2 = Assertion {
        version: "v2".into(),
        text: new.into(),
        source: source(&memory, "projet-a", "reprise", new, None).await,
        ..v1.clone()
    };
    let filter = Rc::new(CorrectDuringRecall {
        assertions,
        previous_version: v1.version,
        pending: RefCell::new(Some(v2)),
    });
    let memory = memory.with_source_filter(filter.clone());
    let recalled = memory.recall_assertions(&query).await.unwrap();
    assert!(filter.pending.borrow().is_none());
    assert!(recalled.is_empty(), "rappel obsolète: {recalled:?}");
}
