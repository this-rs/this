//! H01 — identité de reprise : le `turn_id` fourni par l'hôte est transporté dans le
//! tour, le snapshot et le `Recorder`, et survit à la reprise. Maquette locale non publiée.
//!
//! Prouve, avec DEUX identifiants d'hôte (des UUID PO) et un transport scripté :
//!  - le message ADMIS porte son `turn_id` ; le `run_id` journalisé par le `Recorder` est CE
//!    `turn_id`, pas `run-N` ;
//!  - le snapshot conserve le `turn_id` du message en attente ;
//!  - une NOUVELLE instance qui reprend le snapshot journalise le MÊME `turn_id` (pas un id
//!    interne régénéré) ;
//!  - aucun deuxième effet : un appel de transport par tour, jamais plus.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use async_trait::async_trait;
use this_harness::{
    Cancel, Clock, Delta, Failure, Finish, Harness, Limits, Outcome, Recorder, Reply, Request, Run,
    Sleep, Step, Stop, ToolCall, ToolSpec, Toolbox, Transport,
};

/// Transport scripté : un appel par tour, une réponse `Stop`, aucun outil.
#[derive(Default)]
struct Scripte {
    appels: Cell<u32>,
}

#[async_trait(?Send)]
impl Transport for Scripte {
    async fn stream(&self, _r: &Request, _c: &Cancel, _d: Delta) -> Result<Reply, Failure> {
        self.appels.set(self.appels.get() + 1);
        Ok(Reply {
            text: "fini".into(),
            finish: Finish::Stop,
            ..Reply::default()
        })
    }
}

/// Outillage vide : ce témoin n'exerce ni outil ni effet réel.
struct SansOutils;

#[async_trait(?Send)]
impl Toolbox for SansOutils {
    fn specs(&self) -> Vec<ToolSpec> {
        Vec::new()
    }
    async fn call(&self, _c: &ToolCall) -> Outcome {
        unreachable!("aucun outil dans ce témoin")
    }
}

/// Enregistreur qui retient les `run_id` remis par la boucle (`step` + `stopped`).
#[derive(Default)]
struct JournalRuns {
    runs: Rc<RefCell<Vec<String>>>,
}

#[async_trait(?Send)]
impl Recorder for JournalRuns {
    async fn step(&self, run_id: &str, _run: &Run, _step: &Step) {
        self.runs.borrow_mut().push(run_id.to_string());
    }
    async fn stopped(&self, run_id: &str, _run: &Run, _stop: &Stop) {
        self.runs.borrow_mut().push(run_id.to_string());
    }
}

#[derive(Default)]
struct Horloge {
    now: Cell<f64>,
}

impl Clock for Horloge {
    fn now_ms(&self) -> f64 {
        self.now.get()
    }
    fn sleep(&self, _ms: u64) -> Option<Sleep> {
        None
    }
}

const UUID_A: &str = "urn:turn:aaaa-1111";
const UUID_B: &str = "urn:turn:bbbb-2222";

fn harnais(journal: Rc<JournalRuns>, transport: Rc<Scripte>) -> Harness {
    Harness::new(
        "sys",
        Limits::default(),
        transport,
        Rc::new(SansOutils),
        |_| {},
    )
    .with_clock(Rc::new(Horloge::default()))
    .with_recorder(journal)
}

#[tokio::test(flavor = "current_thread")]
async fn le_turn_id_de_l_hote_survit_au_snapshot_et_a_la_reprise() {
    let transport = Rc::new(Scripte::default());
    let journal = Rc::new(JournalRuns::default());
    let a = harnais(journal.clone(), transport.clone());

    // Tour A : message admis avec turn_id A, exécuté une fois.
    a.handle().enqueue_with_turn("premier message", UUID_A);
    assert_eq!(a.resume().await, Some(Stop::Done));
    assert_eq!(transport.appels.get(), 1);

    // Message B mis en file avec turn_id B, NON consommé : il attend la reprise.
    a.handle().enqueue_with_turn("message en attente", UUID_B);

    // Le snapshot conserve le turn_id B du message en attente.
    let snapshot = a.snapshot();
    assert_eq!(snapshot.pending.len(), 1);
    assert_eq!(snapshot.pending[0].turn_id.as_deref(), Some(UUID_B));

    // Nouvelle instance (nouveau journal), reprise du snapshot.
    let journal_b = Rc::new(JournalRuns::default());
    let b = harnais(journal_b.clone(), transport.clone());
    b.restore_trusted(snapshot);
    assert_eq!(b.resume().await, Some(Stop::Done));

    // Le tour A est journalisé sous UUID_A (pas run-1) ; la reprise sous UUID_B (pas régénéré).
    let runs_a = journal.runs.borrow();
    assert!(
        runs_a.contains(&UUID_A.to_string()),
        "le tour A est journalisé sous le turn_id A, pas un id interne"
    );
    let runs_b = journal_b.runs.borrow();
    assert_eq!(
        runs_b.last().map(|s| s.as_str()),
        Some(UUID_B),
        "la reprise est journalisée sous le turn_id B"
    );
    assert!(
        !runs_b.iter().any(|s| s == "run-1"),
        "aucun id interne régénéré sur la reprise"
    );

    // Pas de deuxième effet : un appel de transport par tour, deux tours = deux appels.
    assert_eq!(transport.appels.get(), 2);
}
