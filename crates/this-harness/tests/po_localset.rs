//! Le cœur du harnais est `?Send` + `Rc` (voir `Transport` dans `ports.rs`) : le même
//! code doit vivre dans une page (`!Send`), dans une app mobile, et dans un serveur
//! multi-thread. Ce fichier est le témoin NATIF du contrat « LocalSet » : les mêmes
//! scénarios partagés que `tests/navigateur.rs` (le témoin navigateur wasm32) tournent
//! ici sur un `LocalSet` mono-thread, pendant qu'un worker multi-thread pousse les
//! entrées (deux sessions simultanées, annulation ciblée, un seul terminal) et qu'un
//! snapshot est sérialisé puis repris. La parité d'événements avec le navigateur est
//! une preuve distincte de la compilation wasm32, elle-même garantie par le job
//! `wasm32_browser` de la CI.
#![cfg(not(target_arch = "wasm32"))]

mod commun;

use std::cell::RefCell;
use std::rc::Rc;
use std::thread;
use std::time::Duration;

use async_trait::async_trait;
use this_harness::{
    Cancel, Delta, Event, Failure, Harness, Limits, Message, Reply, Request, Running, Snapshot,
    Stop, Transport,
};
use tokio::sync::oneshot;
use tokio::task::{LocalSet, spawn_local};
use tokio::time::timeout;

const DEADLINE: Duration = Duration::from_secs(2);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shared_wasm_fixtures_on_native_localset() {
    let local_thread = thread::current().id();
    LocalSet::new()
        .run_until(async move {
            let scenarios = [
                (
                    "transport_muet",
                    commun::un_transport_muet_en_boucle_est_borne as fn(),
                ),
                (
                    "mille_appels",
                    commun::mille_appels_dans_un_tour_restent_ranges,
                ),
                (
                    "interrupt_avant_run",
                    commun::interrupt_avant_le_run_n_empoisonne_pas_le_suivant,
                ),
                (
                    "interrupt_outil_puis_send",
                    commun::interrupt_pendant_un_outil_puis_nouveau_send,
                ),
                (
                    "run_abandonne_pendant_enregistrement",
                    commun::un_run_lache_pendant_l_enregistreur_dit_quand_meme_son_arret,
                ),
                ("rejeux_rup", commun::les_rejeux_rup_sont_independants),
            ];
            for (name, scenario) in scenarios {
                spawn_local(async move {
                    assert_eq!(thread::current().id(), local_thread);
                    scenario();
                    println!("shared scenario passed: {name}");
                })
                .await
                .expect(name);
            }
        })
        .await;
}

struct WaitingTransport(RefCell<Option<oneshot::Sender<()>>>);

#[async_trait(?Send)]
impl Transport for WaitingTransport {
    async fn stream(&self, _: &Request, cancel: &Cancel, _: Delta) -> Result<Reply, Failure> {
        let entered = self.0.borrow_mut().take().expect("one call expected");
        entered.send(()).expect("observer still alive");
        cancel.cancelled().await;
        Err(Failure::aborted())
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_sessions_cancel_and_resume_through_host_bridge() {
    let local_thread = thread::current().id();
    LocalSet::new()
        .run_until(async move {
            let (entered_send, entered_recv) = oneshot::channel();
            let (interrupt_send, interrupt_recv) = oneshot::channel();
            let events = Rc::new(RefCell::new(Vec::new()));
            let record_events = Rc::clone(&events);
            let first = Rc::new(Harness::new(
                "sys",
                Limits::default(),
                Rc::new(WaitingTransport(RefCell::new(Some(entered_send)))),
                Rc::new(commun::ok_tools()),
                move |event| record_events.borrow_mut().push(event),
            ));
            let first_run = Rc::clone(&first);
            let waiting = spawn_local(async move { first_run.send("first conversation").await });
            let worker = tokio::spawn(async move {
                assert_ne!(thread::current().id(), local_thread);
                entered_recv.await.expect("first session entered transport");
                interrupt_send.send(()).expect("local host still alive");
            });
            timeout(DEADLINE, async {
                interrupt_recv.await.expect("interrupt arrives from multithreaded host");
                assert!(first.handle().busy(), "first session is still awaiting its transport");

                let second = spawn_local(async {
                    let (session, record) = commun::harness(
                        Limits::default(),
                        commun::transport(vec![]),
                        commun::ok_tools(),
                    );
                    assert_eq!(session.send("second conversation").await, Running::Ran(Stop::Done));
                    assert_eq!(commun::stops(&record), 1);
                    session.handle().enqueue("queued across host restart");
                    serde_json::to_vec(&session.snapshot()).expect("serialize host snapshot")
                });
                let saved = second.await.expect("second local session finishes");
                assert!(first.handle().busy(), "first session remains independently cancellable");
                first.handle().interrupt();

                assert_eq!(waiting.await.unwrap(), Running::Ran(Stop::Cancelled));
                assert_eq!(
                    events.borrow().iter().filter(|event| matches!(event, Event::Stopped { stop: Stop::Cancelled, .. })).count(),
                    1,
                );
                assert!(!first.handle().busy());

                let restored: Snapshot = serde_json::from_slice(&saved).expect("parse host snapshot");
                let (session, _) = commun::harness(
                    Limits::default(),
                    commun::transport(vec![]),
                    commun::ok_tools(),
                );
                session.restore_trusted(restored);
                assert_eq!(session.resume().await, Some(Stop::Done));
                assert_eq!(
                    session.transcript().iter().filter(|message| matches!(message, Message::User { content, .. } if content == "queued across host restart")).count(),
                    1,
                );
            })
            .await
            .expect("host qualification bounded");
            worker.await.unwrap();
        })
        .await;
}
