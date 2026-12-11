//! Golden d'identité (RFC d75c69d9, §6) : un hôte qui ne fournit que `observe` et `recall`
//! doit recevoir, octet pour octet, la même `Request` et la même suite d'événements avant et
//! après l'ajout des ports de révision de croyance à défaut.
//!
//! Le golden a été fixé sur `origin/main` (e1343439), avant toute modification de
//! `conversation_memory.rs`. Toute divergence est une rupture pour les hôtes existants.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use async_trait::async_trait;
use futures::executor::block_on;
use this_harness::{
    Cancel, Clock, ConversationIdentity, ConversationMemory, Delta, Event, Failure, Finish,
    Harness, Limits, MemoryExchange, MemoryQuery, Outcome, Reply, Request, Sleep, ToolCall,
    ToolSpec, Toolbox, Transport,
};

/// Port minimal : seulement `observe` et `recall`, tout le reste reste à défaut.
#[derive(Default)]
struct PortMinimal {
    echanges: RefCell<Vec<MemoryExchange>>,
}

#[async_trait(?Send)]
impl ConversationMemory for PortMinimal {
    async fn observe(&self, echange: &MemoryExchange) -> Result<(), String> {
        self.echanges.borrow_mut().push(echange.clone());
        Ok(())
    }

    async fn recall(&self, _: &MemoryQuery<'_>) -> Result<Vec<MemoryExchange>, String> {
        Ok(self.echanges.borrow().clone())
    }
}

struct Moteur {
    reponses: RefCell<VecDeque<Reply>>,
    requetes: RefCell<Vec<Request>>,
}

#[async_trait(?Send)]
impl Transport for Moteur {
    async fn stream(
        &self,
        request: &Request,
        _cancel: &Cancel,
        delta: Delta,
    ) -> Result<Reply, Failure> {
        self.requetes.borrow_mut().push(request.clone());
        let reponse = self
            .reponses
            .borrow_mut()
            .pop_front()
            .expect("une réponse prévue pour chaque appel");
        delta(&reponse.text);
        Ok(reponse)
    }
}

struct OutilsVides;

#[async_trait(?Send)]
impl Toolbox for OutilsVides {
    fn specs(&self) -> Vec<ToolSpec> {
        Vec::new()
    }

    async fn call(&self, _: &ToolCall) -> Outcome {
        panic!("aucun outil déclaré");
    }
}

/// Horloge figée : temps constant, nonce fixe, pour que la sortie soit déterministe.
#[derive(Default)]
struct HorlogeFigee(Cell<f64>);

impl Clock for HorlogeFigee {
    fn now_ms(&self) -> f64 {
        self.0.get()
    }

    fn sleep(&self, _ms: u64) -> Option<Sleep> {
        Some(Box::pin(std::future::ready(())))
    }

    fn nonce(&self) -> String {
        "0123456789abcdef0123456789abcdef".to_string()
    }
}

fn identite() -> ConversationIdentity {
    ConversationIdentity {
        entity: "agent-golden".into(),
        scope: "dossier-golden".into(),
        conversation: "fil-golden".into(),
        session: "session-golden".into(),
    }
}

/// Rejoue deux tours et rend le texte exact des requêtes envoyées et des événements émis.
fn rejouer() -> (String, String) {
    let moteur = Rc::new(Moteur {
        reponses: RefCell::new(
            vec![
                Reply {
                    text: "Réponse un".into(),
                    finish: Finish::Stop,
                    ..Reply::default()
                },
                Reply {
                    text: "Réponse deux".into(),
                    finish: Finish::Stop,
                    ..Reply::default()
                },
            ]
            .into(),
        ),
        requetes: RefCell::default(),
    });
    let evenements = Rc::new(RefCell::new(Vec::<String>::new()));
    let vus = evenements.clone();
    let harnais = Harness::new(
        "Consigne golden",
        Limits::default(),
        moteur.clone(),
        Rc::new(OutilsVides),
        move |event: Event| vus.borrow_mut().push(format!("{event:?}")),
    )
    .with_conversation_memory(identite(), Rc::new(PortMinimal::default()))
    .with_clock(Rc::new(HorlogeFigee::default()));
    block_on(harnais.send("Première question"));
    block_on(harnais.send("Deuxième question"));
    let requetes = moteur
        .requetes
        .borrow()
        .iter()
        .map(|r| format!("{r:?}"))
        .collect::<Vec<_>>()
        .join("\n");
    let evenements = evenements.borrow().join("\n");
    (requetes, evenements)
}

const GOLDEN_REQUETES: &str = include_str!("golden/identite_memoire.requetes.txt");
const GOLDEN_EVENEMENTS: &str = include_str!("golden/identite_memoire.evenements.txt");

#[test]
fn golden_identite_memoire_requete_et_evenements() {
    let (requetes, evenements) = rejouer();
    assert_eq!(requetes, GOLDEN_REQUETES, "Request divergente");
    assert_eq!(evenements, GOLDEN_EVENEMENTS, "événements divergents");
}
