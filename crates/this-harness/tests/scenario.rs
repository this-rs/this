//! Les scénarios qui comptent, sans réseau et sans horloge.
//!
//! Chaque test est une histoire courte : ce que le modèle fait, ce que
//! l'utilisateur fait pendant ce temps, et ce que le harnais en conclut.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use async_trait::async_trait;
use serde_json::json;

use this_agent::{Decision, Policy, Run as AgentRun, Stop};
use this_harness::{
    Cancel, Delta, Event, Failure, Finish, Handle, Harness, Limits, Message, Outcome, Pending,
    Reply, Request, Running, Snapshot, ToolCall, ToolSpec, Toolbox, Toolboxes, Transport,
};

// ---- Les doublures -----------------------------------------------------------

/// Un moteur qui récite un script et note ce qu'on lui a envoyé.
struct Script {
    replies: RefCell<VecDeque<Reply>>,
    seen: RefCell<Vec<Request>>,
}

impl Script {
    fn new(replies: Vec<Reply>) -> Rc<Self> {
        Rc::new(Self {
            replies: RefCell::new(replies.into()),
            seen: RefCell::new(Vec::new()),
        })
    }
}

#[async_trait(?Send)]
impl Transport for Script {
    async fn stream(
        &self,
        request: &Request,
        _cancel: &Cancel,
        delta: Delta,
    ) -> Result<Reply, Failure> {
        self.seen.borrow_mut().push(request.clone());
        let reply = self.replies.borrow_mut().pop_front().unwrap_or(Reply {
            usage: None,
            served: None,
            text: "fini".to_string(),
            calls: vec![],
            finish: Finish::Stop,
        });
        for morceau in reply.text.split_inclusive(' ') {
            delta(morceau);
        }
        Ok(reply)
    }
}

/// Un noyau d'outils scriptable.
struct Tools {
    used: RefCell<Vec<String>>,
    respond: Box<dyn Fn(&ToolCall) -> Outcome>,
    specs: Vec<ToolSpec>,
}

impl Tools {
    fn new(respond: impl Fn(&ToolCall) -> Outcome + 'static) -> Rc<Self> {
        Rc::new(Self {
            used: RefCell::new(Vec::new()),
            respond: Box::new(respond),
            specs: vec![ToolSpec {
                name: "install_module".to_string(),
                description: "installe un module".to_string(),
                parameters: json!({"type": "object"}),
                parallel_safe: false,
            }],
        })
    }
}

#[async_trait(?Send)]
impl Toolbox for Tools {
    fn specs(&self) -> Vec<ToolSpec> {
        self.specs.clone()
    }
    async fn call(&self, call: &ToolCall) -> Outcome {
        self.used.borrow_mut().push(call.name.clone());
        (self.respond)(call)
    }
}

type Log = Rc<RefCell<Vec<Event>>>;

fn build(
    transport: Rc<dyn Transport>,
    toolbox: Rc<Tools>,
    limits: Limits,
) -> (Harness, Handle, Log) {
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let seen = log.clone();
    let harness = Harness::new(
        "tu es l'atelier",
        limits,
        transport,
        toolbox,
        move |event| seen.borrow_mut().push(event),
    );
    let handle = harness.handle();
    (harness, handle, log)
}

fn call(id: &str) -> ToolCall {
    ToolCall {
        id: id.to_string(),
        name: "install_module".to_string(),
        arguments: json!({}),
    }
}

fn names(log: &Log) -> Vec<&'static str> {
    log.borrow().iter().map(Event::name).collect()
}

fn stop_of(log: &Log) -> Stop {
    log.borrow()
        .iter()
        .rev()
        .find_map(|event| match event {
            Event::Stopped { stop, .. } => Some(stop.clone()),
            _ => None,
        })
        .expect("tout run se termine par un Stopped")
}

fn run<F: std::future::Future>(future: F) -> F::Output {
    futures::executor::block_on(future)
}

// ---- Les scénarios -----------------------------------------------------------

#[test]
fn un_outil_puis_une_conclusion() {
    let transport = Script::new(vec![
        Reply {
            usage: None,
            served: None,
            text: String::new(),
            calls: vec![call("a1")],
            finish: Finish::Tools,
        },
        Reply {
            usage: None,
            served: None,
            text: "c'est installé".into(),
            calls: vec![],
            finish: Finish::Stop,
        },
    ]);
    let tools = Tools::new(|_| Outcome::ok("module installé").observed("v1", "v2"));
    let (harness, _, log) = build(transport, tools, Limits::default());

    assert_eq!(run(harness.send("installe")), Running::Ran(Stop::Done));
    assert_eq!(stop_of(&log), Stop::Done);

    let events = names(&log);
    assert_eq!(events.first(), Some(&"pending"));
    assert!(events.contains(&"tool_use") && events.contains(&"tool_result"));
    assert_eq!(events.last(), Some(&"stopped"));

    // Le résultat de l'outil est bien revenu au modèle, avec son identifiant.
    let transcript = harness.transcript();
    assert!(matches!(&transcript[1], Message::Assistant { calls, .. } if calls.len() == 1));
    assert!(matches!(&transcript[2], Message::Tool { id, .. } if id == "a1"));
}

#[test]
fn un_message_tenu_part_au_tour_suivant() {
    // L'utilisateur écrit PENDANT que l'outil tourne.
    let transport = Script::new(vec![
        Reply {
            usage: None,
            served: None,
            text: String::new(),
            calls: vec![call("a1")],
            finish: Finish::Tools,
        },
        Reply {
            usage: None,
            served: None,
            text: "terminé".into(),
            calls: vec![],
            finish: Finish::Stop,
        },
        Reply {
            usage: None,
            served: None,
            text: "et voilà la suite".into(),
            calls: vec![],
            finish: Finish::Stop,
        },
    ]);
    let holder: Rc<RefCell<Option<Handle>>> = Rc::new(RefCell::new(None));
    let typed = holder.clone();
    let tools = Tools::new(move |_| {
        // Le geste exact de l'interface : on met en file, on n'attend rien.
        if let Some(handle) = typed.borrow().as_ref() {
            handle.enqueue("ajoute aussi une alerte");
        }
        Outcome::ok("ok").observed("v1", "v2")
    });
    let (harness, handle, log) = build(transport, tools, Limits::default());
    *holder.borrow_mut() = Some(handle.clone());

    assert_eq!(run(harness.send("installe")), Running::Ran(Stop::Done));

    // Le message tenu a ouvert un second objectif, sans bloquer le premier.
    let events = log.borrow();
    let users: Vec<&str> = events
        .iter()
        .filter_map(|event| match event {
            Event::User { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(users, vec!["installe", "ajoute aussi une alerte"]);
    drop(events);

    // Le moteur a bien reçu le message au tour suivant, pas avant.
    let requests = harness.transcript();
    assert!(
        requests
            .iter()
            .any(|m| m.text().contains("ajoute aussi une alerte"))
    );
    assert_eq!(handle.pending().len(), 0, "un message livré quitte la file");
}

#[test]
fn interrupt_arrete_le_run_et_le_dit() {
    let transport = Script::new(vec![
        Reply {
            usage: None,
            served: None,
            text: String::new(),
            calls: vec![call("a1")],
            finish: Finish::Tools,
        },
        Reply {
            usage: None,
            served: None,
            text: "je n'aurais pas dû parler".into(),
            calls: vec![],
            finish: Finish::Stop,
        },
    ]);
    let holder: Rc<RefCell<Option<Handle>>> = Rc::new(RefCell::new(None));
    let typed = holder.clone();
    let tools = Tools::new(move |_| {
        if let Some(handle) = typed.borrow().as_ref() {
            handle.enqueue("message suivant");
            handle.interrupt();
        }
        Outcome::ok("ok")
    });
    let (harness, handle, log) = build(transport, tools, Limits::default());
    *holder.borrow_mut() = Some(handle.clone());

    assert_eq!(run(harness.send("boucle")), Running::Ran(Stop::Cancelled));
    assert_eq!(stop_of(&log), Stop::Cancelled);
    // Le second tour n'a jamais eu lieu : l'annulation est lue entre deux outils.
    assert_eq!(handle.generation(), 1);
    assert_eq!(handle.pending()[0].text, "message suivant");
    assert!(
        !log.borrow()
            .iter()
            .any(|e| { matches!(e, Event::User { text } if text == "message suivant") })
    );

    assert_eq!(run(harness.resume()), Some(Stop::Done));
    assert!(handle.pending().is_empty());
    assert!(
        log.borrow()
            .iter()
            .any(|e| { matches!(e, Event::User { text } if text == "message suivant") })
    );
}

#[derive(Default)]
struct FluxACouper {
    seen: RefCell<Vec<Request>>,
    coupures: std::cell::Cell<usize>,
}

#[async_trait(?Send)]
impl Transport for FluxACouper {
    async fn stream(
        &self,
        request: &Request,
        cancel: &Cancel,
        delta: Delta,
    ) -> Result<Reply, Failure> {
        self.seen.borrow_mut().push(request.clone());
        if self.seen.borrow().len() == 1 {
            delta("J'ai déjà commencé.");
            cancel.cancelled().await;
            // Un transport tardif peut encore rendre une réponse. Le complément
            // prévaut et ce texte ne doit jamais s'ajouter au fil.
            return Ok(dit("Proposition périmée."));
        }
        delta("Je reprends avec les précisions.");
        Ok(dit("Je reprends avec les précisions."))
    }

    fn abort_stream(&self) {
        self.coupures.set(self.coupures.get() + 1);
    }
}

#[test]
fn steer_coupe_le_flux_et_livre_les_complements_dans_l_ordre() {
    let transport = Rc::new(FluxACouper::default());
    let log: Log = Rc::default();
    let holder: Rc<RefCell<Option<Handle>>> = Rc::default();
    let harness = Harness::new(
        "socle",
        Limits::default(),
        transport.clone(),
        Tools::new(|_| Outcome::ok("ok")),
        {
            let holder = holder.clone();
            let log = log.clone();
            move |event| {
                if matches!(&event, Event::Delta { text } if text == "J'ai déjà commencé.") {
                    let holder = holder.borrow();
                    let handle = holder.as_ref().unwrap();
                    assert!(handle.steer_with_images("Précision une", Vec::new()));
                    assert!(handle.steer_with_images("Précision deux", Vec::new()));
                }
                log.borrow_mut().push(event);
            }
        },
    );
    *holder.borrow_mut() = Some(harness.handle());
    assert_eq!(
        run(harness.send("Objectif initial")),
        Running::Ran(Stop::Done)
    );
    assert_eq!(transport.coupures.get(), 1);
    let requests = transport.seen.borrow();
    assert_eq!(requests.len(), 2);
    let thread = requests[1].thread();
    assert_eq!(
        thread.iter().map(Message::text).collect::<Vec<_>>(),
        vec![
            "socle",
            "Objectif initial",
            "J'ai déjà commencé.",
            "Précision une",
            "Précision deux",
        ]
    );
    assert_eq!(
        names(&log)
            .into_iter()
            .filter(|n| matches!(*n, "user" | "delta" | "steered" | "stopped"))
            .collect::<Vec<_>>(),
        vec!["user", "delta", "steered", "steered", "delta", "stopped"]
    );
}

#[test]
fn steer_garde_l_outil_entame_et_retire_le_reste_du_lot() {
    let transport = Script::new(vec![
        Reply {
            calls: vec![call("lance"), call("obsolete")],
            ..appelle("sans-objet")
        },
        dit("Précision traitée."),
    ]);
    let holder: Rc<RefCell<Option<Handle>>> = Rc::default();
    let tools = Tools::new({
        let holder = holder.clone();
        move |call| {
            assert_eq!(call.id, "lance");
            let holder = holder.borrow();
            let handle = holder.as_ref().unwrap();
            let id = handle.enqueue("Réorientation");
            assert!(handle.steer_pending(id));
            Outcome::ok("Effet enregistré").observed("v1", "v2")
        }
    });
    let (harness, handle, log) = build(transport.clone(), tools, Limits::default());
    *holder.borrow_mut() = Some(handle);
    assert_eq!(run(harness.send("Démarre")), Running::Ran(Stop::Done));
    let requests = transport.seen.borrow();
    let thread = requests[1].thread();
    assert!(
        matches!(&thread[3], Message::Tool { id, content } if id == "lance" && content == "Effet enregistré")
    );
    assert!(
        matches!(&thread[4], Message::Tool { id, content } if id == "obsolete" && content.starts_with("non exécuté"))
    );
    assert_eq!(thread[5].text(), "Réorientation");
    let events = log.borrow();
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, Event::User { .. }))
            .count(),
        1
    );
    let result = events
        .iter()
        .position(|e| matches!(e, Event::ToolResult { id, .. } if id == "lance"));
    let steered = events
        .iter()
        .position(|e| matches!(e, Event::Steered { message, .. } if message.id == 2));
    assert!(
        result
            .zip(steered)
            .is_some_and(|(result, steering)| result < steering)
    );
}

#[test]
fn steer_attend_la_transcription_apres_une_reponse_courte() {
    let transport = Script::new(vec![dit("Réponse courte."), dit("Avec la précision.")]);
    let log: Log = Rc::default();
    let holder: Rc<RefCell<Option<Handle>>> = Rc::default();
    let harness = Harness::new(
        "socle",
        Limits::default(),
        transport.clone(),
        Tools::new(|_| Outcome::ok("ok")),
        {
            let holder = holder.clone();
            let log = log.clone();
            move |event| {
                if matches!(&event, Event::Spoke { text } if text == "Réponse courte.") {
                    assert!(holder.borrow().as_ref().unwrap().hold_for_steer());
                }
                log.borrow_mut().push(event);
            }
        },
    );
    let handle = harness.handle();
    *holder.borrow_mut() = Some(handle.clone());
    let mut run_en_cours = std::pin::pin!(harness.send("Question"));
    let mut cx = std::task::Context::from_waker(futures::task::noop_waker_ref());
    assert!(std::future::Future::poll(run_en_cours.as_mut(), &mut cx).is_pending());
    assert!(!names(&log).contains(&"steered"));
    assert!(!names(&log).contains(&"stopped"));
    assert!(handle.steer_with_images("Texte reconnu", Vec::new()));
    assert_eq!(
        std::future::Future::poll(run_en_cours.as_mut(), &mut cx),
        std::task::Poll::Ready(Running::Ran(Stop::Done))
    );
    assert_eq!(
        transport.seen.borrow()[1]
            .thread()
            .iter()
            .map(Message::text)
            .collect::<Vec<_>>(),
        vec!["socle", "Question", "Réponse courte.", "Texte reconnu",]
    );
}

#[test]
fn steer_preserve_les_complements_si_le_stop_du_run_l_emporte() {
    let transport = Rc::new(FluxACouper::default());
    let (harness, handle, log) = build(
        transport.clone(),
        Tools::new(|_| Outcome::ok("ok")),
        Limits::default(),
    );
    let mut run_en_cours = std::pin::pin!(harness.send("Question"));
    let mut cx = std::task::Context::from_waker(futures::task::noop_waker_ref());
    assert!(std::future::Future::poll(run_en_cours.as_mut(), &mut cx).is_pending());
    assert!(handle.steer_with_images("Précision une", Vec::new()));
    assert!(handle.steer_with_images("Précision deux", Vec::new()));
    handle.interrupt();
    assert_eq!(
        std::future::Future::poll(run_en_cours.as_mut(), &mut cx),
        std::task::Poll::Ready(Running::Ran(Stop::Cancelled))
    );
    assert_eq!(transport.coupures.get(), 0);
    assert!(!names(&log).contains(&"steered"));
    assert_eq!(
        handle
            .pending()
            .iter()
            .map(|message| message.text.as_str())
            .collect::<Vec<_>>(),
        vec!["Précision une", "Précision deux"]
    );
}

const POSITION_COLORER: &str = "Retirer position de l’opération colorer.";

fn operation(id: &str, action: &str, position: bool) -> Reply {
    let mut reply = appelle(id);
    reply.calls[0].arguments = if position {
        json!({"action":action, "position":[0,0,0]})
    } else {
        json!({"action":action})
    };
    reply
}

#[test]
fn les_parametres_invalides_repetes_declenchent_un_diagnostic_pas_un_arret() {
    let mut second_refus = operation("essai-2", "colorer", true);
    second_refus
        .calls
        .push(operation("lecture-utile", "etat", false).calls.remove(0));
    let transport = Script::new(vec![
        operation("essai-1", "colorer", true),
        operation("etat", "etat", false),
        second_refus,
        operation("corrige", "colorer", false),
        dit("Couleur appliquée."),
    ]);
    let tools = Tools::new(|call| {
        if call.arguments["action"] == "etat" {
            Outcome::ok("disponible")
        } else if call.arguments.get("position").is_some() {
            Outcome::invalid_arguments("paramètres rejetés avant exécution", POSITION_COLORER)
        } else {
            Outcome::ok("couleur appliquée").observed("avant", "après")
        }
    });
    let (harness, _, _) = build(transport.clone(), tools.clone(), Limits::default());
    assert_eq!(
        run(harness.send("Change la couleur.")),
        Running::Ran(Stop::Done)
    );
    assert_eq!(tools.used.borrow().len(), 5);
    let relance = transport.seen.borrow()[3].thread();
    assert!(relance.iter().any(
        |m| m.text().contains("Diagnostic de reprise du même objectif")
            && m.text().contains(POSITION_COLORER)
    ));
    assert!(
        relance
            .iter()
            .any(|m| matches!(m, Message::Tool { id, content }
        if id == "lecture-utile" && content == "disponible"))
    );
    assert!(Message::check_thread(&harness.transcript()).is_ok());
}

#[test]
fn un_refus_de_parametres_laisse_l_appel_corrige_aboutir() {
    let transport = Script::new(vec![
        operation("essai-1", "colorer", true),
        operation("corrige", "colorer", false),
        dit("La couleur a été appliquée."),
    ]);
    let tools = Tools::new(|call| {
        if call.arguments.get("position").is_some() {
            Outcome::invalid_arguments("paramètres rejetés avant exécution", POSITION_COLORER)
        } else {
            Outcome::ok("couleur appliquée").observed("avant", "après")
        }
    });
    let (harness, _, _) = build(transport, tools.clone(), Limits::default());
    assert_eq!(
        run(harness.send("Change la couleur.")),
        Running::Ran(Stop::Done)
    );
    assert_eq!(tools.used.borrow().len(), 2);
}

#[test]
fn diagnostic_convertit_un_refus_en_test_puis_reprend_lobjectif() {
    let transport = Script::new(vec![
        operation("acquis", "salon", false),
        operation("essai-1", "box", true),
        operation("guide", "etat", false),
        operation("essai-2", "box", true),
        operation("essai-identique", "box", true),
        operation("test", "dry-run", false),
        operation("corrige", "box", false),
        operation("suite", "balcon", false),
        dit("Canapé et balcon prêts."),
    ]);
    let actual = Rc::new(RefCell::new(Vec::new()));
    let record = actual.clone();
    let tools = Tools::new(move |call| {
        record.borrow_mut().push(call.id.clone());
        if call.arguments.get("position").is_some() {
            Outcome::refused("ops[0] : position interdit", "position interdit")
        } else if call.arguments["action"] == "etat" {
            Outcome::ok("guide : position n'est pas autorisé pour box")
        } else if call.arguments["action"] == "dry-run" {
            Outcome::ok("validation de la pile, sans écriture")
        } else {
            Outcome::ok("révision écrite").observed("avant", "après")
        }
    });
    let (harness, _, _) = build(transport.clone(), tools, Limits::default());
    assert_eq!(
        run(harness.send("Crée le salon, le canapé puis le balcon.")),
        Running::Ran(Stop::Done)
    );
    assert_eq!(
        &*actual.borrow(),
        &[
            "acquis", "essai-1", "guide", "essai-2", "test", "corrige", "suite"
        ]
    );
    let relance = transport.seen.borrow()[4].thread();
    assert!(relance.iter().any(
        |m| m.text().contains("Diagnostic de reprise du même objectif")
            && m.text().contains("position interdit")
            && m.text().contains("validation sans écriture")
            && m.text().contains("tool_diagnostic")
    ));
    for id in ["acquis", "essai-1", "guide", "essai-2"] {
        assert!(
            relance
                .iter()
                .any(|m| matches!(m, Message::Tool { id: i, .. } if i == id)),
            "{id}"
        );
    }
    let thread = harness.transcript();
    assert!(
        thread
            .iter()
            .any(|m| matches!(m, Message::Tool { id, content }
        if id == "essai-identique" && content.starts_with("Non exécuté")))
    );
    assert!(
        !thread
            .iter()
            .any(|m| m.text().contains("Diagnostic de reprise du même objectif"))
    );
    assert!(Message::check_thread(&thread).is_ok());
}

#[test]
fn refus_ordinaire_n_empeche_ni_la_correction_ni_le_nouveau_contexte() {
    let transport = Script::new(vec![
        operation("essai-1", "box", true),
        operation("corrige", "box", false),
        operation("essai-2", "box", true),
        dit("Pas terminé."),
    ]);
    let tools = Tools::new(|call| {
        if call.arguments.get("position").is_some() {
            Outcome::refused("position interdit", "position interdit")
        } else {
            Outcome::ok("pièce créée").observed("r1", "r2")
        }
    });
    let (harness, _, _) = build(transport.clone(), tools, Limits::default());
    let _ = run(harness.send("Crée un objet."));
    assert_eq!(transport.seen.borrow().len(), 4);
}

#[test]
fn deux_refus_de_meme_motif_sur_des_arguments_distincts_laissent_corriger() {
    let transport = Script::new(vec![
        operation("essai-1", "box", true),
        operation("essai-2", "lathe", true),
        operation("corrige", "box", false),
        dit("Pièce créée."),
    ]);
    let tools = Tools::new(|call| {
        if call.arguments.get("position").is_some() {
            Outcome::refused("ops[0] : position interdit", "position interdit")
        } else {
            Outcome::ok("pièce créée").observed("r1", "r2")
        }
    });
    let (harness, _, _) = build(transport, tools.clone(), Limits::default());
    assert_eq!(
        run(harness.send("Crée un objet.")),
        Running::Ran(Stop::Done)
    );
    assert_eq!(tools.used.borrow().len(), 3);
}

#[test]
fn un_refus_relance_avec_le_motif() {
    let transport = Script::new(vec![
        Reply {
            usage: None,
            served: None,
            text: String::new(),
            calls: vec![call("a1")],
            finish: Finish::Tools,
        },
        Reply {
            usage: None,
            served: None,
            text: "je m'arrête là".into(),
            calls: vec![],
            finish: Finish::Stop,
        },
    ]);
    let tools = Tools::new(|_| Outcome::refused("refusé : même version", "même version"));
    let (harness, _, log) = build(transport, tools, Limits::default());

    let stop = match run(harness.send("installe")) {
        Running::Ran(stop) => stop,
        autre => panic!("attendu Ran, obtenu {autre:?}"),
    };
    // Le refus relance avec son motif, puis le modèle abandonne sans rien rattraper :
    // le run finit « refusé », pas « terminé » — un refus non rattrapé n'est pas un succès.
    assert_eq!(stop, Stop::Refused("même version".into()));
    let hints: Vec<String> = log
        .borrow()
        .iter()
        .filter_map(|event| match event {
            Event::Hint { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(hints.len(), 1);
    assert!(
        hints[0].contains("même version"),
        "le motif doit être relu : {hints:?}"
    );
}

/// Un outil qui PLANTE n'est ni un succès, ni un refus : le harnais doit le voir, le dire au
/// modèle avec la cause, et l'événement doit le porter à l'interface.
#[test]
fn un_echec_d_outil_relance_avec_la_cause() {
    let transport = Script::new(vec![
        Reply {
            usage: None,
            served: None,
            text: String::new(),
            calls: vec![call("a1")],
            finish: Finish::Tools,
        },
        Reply {
            usage: None,
            served: None,
            text: "je m'arrête là".into(),
            calls: vec![],
            finish: Finish::Stop,
        },
    ]);
    let tools = Tools::new(|_| Outcome::failed("échec : module introuvable", "module introuvable"));
    let (harness, _, log) = build(transport, tools, Limits::default());

    let stop = match run(harness.send("installe")) {
        Running::Ran(stop) => stop,
        autre => panic!("attendu Ran, obtenu {autre:?}"),
    };
    // L'échec relance avec sa cause ; le modèle abandonne sans corriger : le run le dit.
    assert_eq!(
        stop,
        Stop::Failed("l'outil a échoué : module introuvable".into())
    );

    let hints: Vec<String> = log
        .borrow()
        .iter()
        .filter_map(|event| match event {
            Event::Hint { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(hints.len(), 1, "un échec relance : {hints:?}");
    assert!(
        hints[0].contains("module introuvable"),
        "la cause doit être relue : {hints:?}"
    );
    assert!(
        hints[0].contains("échoué"),
        "et dite comme un échec, pas comme un refus : {hints:?}"
    );

    let result = log
        .borrow()
        .iter()
        .find_map(|event| match event {
            Event::ToolResult {
                failed, refused, ..
            } => Some((*failed, *refused)),
            _ => None,
        })
        .expect("un ToolResult");
    assert_eq!(
        result,
        (true, false),
        "l'interface voit un échec, pas un refus"
    );
}

#[test]
fn une_reponse_tronquee_n_est_pas_une_conclusion() {
    let transport = Script::new(vec![Reply {
        usage: None,
        served: None,
        text: "voilà ce que j'ai écrit".into(),
        calls: vec![],
        finish: Finish::Length,
    }]);
    let tools = Tools::new(|_| Outcome::ok("ok"));
    let (harness, _, log) = build(transport, tools, Limits::default());

    match run(harness.send("parle")) {
        Running::Ran(Stop::Failed(motif)) => assert!(motif.contains("tronquée"), "{motif}"),
        autre => panic!("une réponse coupée ne doit pas passer pour finie : {autre:?}"),
    }
    assert!(matches!(stop_of(&log), Stop::Failed(_)));
}

#[test]
fn un_tour_muet_relance_puis_echoue_en_le_disant() {
    let vide = Reply {
        usage: None,
        served: None,
        text: String::new(),
        calls: vec![],
        finish: Finish::Stop,
    };
    let transport = Script::new(vec![vide.clone(), vide.clone(), vide]);
    let tools = Tools::new(|_| Outcome::ok("ok"));
    let (harness, _, log) = build(
        transport,
        tools,
        Limits {
            max_tours: 10,
            max_relances: 2,
            budget_ms: None,
            ..Limits::default()
        },
    );

    match run(harness.send("fais quelque chose")) {
        Running::Ran(Stop::Failed(motif)) => {
            assert!(motif.contains("ni texte ni outil"), "{motif}")
        }
        autre => panic!("attendu un échec nommé, obtenu {autre:?}"),
    }
    let hints = log.borrow().iter().filter(|e| e.name() == "hint").count();
    assert_eq!(hints, 2, "chaque relance dit pourquoi elle a lieu");
}

#[test]
fn une_action_sans_effet_n_est_pas_un_progres() {
    let transport = Script::new(vec![
        Reply {
            usage: None,
            served: None,
            text: String::new(),
            calls: vec![call("a1")],
            finish: Finish::Tools,
        },
        Reply {
            usage: None,
            served: None,
            text: "c'est fait".into(),
            calls: vec![],
            finish: Finish::Stop,
        },
        Reply {
            usage: None,
            served: None,
            text: "vraiment fait".into(),
            calls: vec![],
            finish: Finish::Stop,
        },
    ]);
    // L'outil répond « ok » et ne change rien : deux empreintes identiques.
    let tools = Tools::new(|_| Outcome::ok("ok").observed("A", "A"));
    let (harness, _, log) = build(transport, tools, Limits::default());

    run(harness.send("change le chrome"));
    let result = log.borrow().iter().any(|event| {
        matches!(
            event,
            Event::ToolResult {
                unchanged: true,
                ..
            }
        )
    });
    assert!(result, "l'observation doit remonter jusqu'à l'interface");
}

/// Les bornes d'objectif se règlent à chaud et valent pour le run SUIVANT : une borne
/// d'un tour arrête le premier objectif, puis « sans limite » laisse le second enchaîner
/// ses outils jusqu'à la réponse.
#[test]
fn les_bornes_d_objectif_se_reglent_a_chaud_jusqu_a_sans_limite() {
    let tour = Reply {
        usage: None,
        served: None,
        text: String::new(),
        calls: vec![call("a1")],
        finish: Finish::Tools,
    };
    let fin = Reply {
        usage: None,
        served: None,
        text: "fini".into(),
        calls: vec![],
        finish: Finish::Stop,
    };
    let mut script = vec![tour.clone()];
    script.extend(std::iter::repeat_n(tour, 50));
    script.push(fin);
    let transport = Script::new(script);
    let tools = Tools::new(|_| Outcome::ok("ok").observed("a", "b"));
    let (harness, handle, _) = build(
        transport,
        tools,
        Limits {
            max_tours: 1,
            max_relances: 0,
            budget_ms: Some(60_000),
            ..Limits::default()
        },
    );

    assert_eq!(run(harness.send("boucle")), Running::Ran(Stop::Budget));
    assert_eq!(handle.set_run_bounds(u32::MAX, None), (1, Some(60_000)));
    assert_eq!(handle.run_bounds(), (u32::MAX, None));
    assert_eq!(run(harness.send("encore")), Running::Ran(Stop::Done));
}

/// Trois tours permis, et le troisième conclut : l'objectif est FINI. Avant le correctif de
/// `this-agent`, la borne était comparée avant de regarder si le tour concluait, et l'arrêt
/// disait « limite atteinte sans conclure — dis-moi de continuer » sous une réponse entière.
#[test]
fn un_objectif_qui_conclut_a_son_dernier_tour_permis_est_fini() {
    let outil = |id: &str| Reply {
        usage: None,
        served: None,
        text: String::new(),
        calls: vec![call(id)],
        finish: Finish::Tools,
    };
    let fin = Reply {
        usage: None,
        served: None,
        text: "C'est rangé.".into(),
        calls: vec![],
        finish: Finish::Stop,
    };
    let transport = Script::new(vec![outil("a1"), outil("a2"), fin]);
    let vus = transport.clone();
    let tools = Tools::new(|_| Outcome::ok("ok").observed("a", "b"));
    let (harness, _, log) = build(
        transport,
        tools,
        Limits {
            max_tours: 3,
            max_relances: 0,
            budget_ms: None,
            ..Limits::default()
        },
    );

    assert_eq!(run(harness.send("range")), Running::Ran(Stop::Done));
    assert_eq!(
        vus.seen.borrow().len(),
        3,
        "les trois tours permis, pas un de plus"
    );
    let arret = log
        .borrow()
        .iter()
        .find_map(|event| match event {
            Event::Stopped { stop, text, .. } => Some((stop.clone(), text.clone())),
            _ => None,
        })
        .expect("un arrêt est dit");
    assert_eq!(arret, (Stop::Done, "C'est rangé.".to_string()));
}

#[test]
fn le_budget_de_tours_s_arrete_en_le_disant() {
    let tour = Reply {
        usage: None,
        served: None,
        text: String::new(),
        calls: vec![call("a1")],
        finish: Finish::Tools,
    };
    let transport = Script::new(vec![tour.clone(), tour.clone(), tour]);
    let tools = Tools::new(|_| Outcome::ok("ok").observed("a", "b"));
    let (harness, _, log) = build(
        transport,
        tools,
        Limits {
            max_tours: 2,
            max_relances: 0,
            budget_ms: None,
            ..Limits::default()
        },
    );

    assert_eq!(run(harness.send("boucle")), Running::Ran(Stop::Budget));
    assert!(
        log.borrow()
            .iter()
            .any(|event| matches!(event, Event::Stopped { .. }))
    );
}

#[test]
fn la_file_se_manipule_sans_perdre_l_ordre() {
    let transport = Script::new(vec![]);
    let tools = Tools::new(|_| Outcome::ok("ok"));
    let (_, handle, _) = build(transport, tools, Limits::default());

    let a = handle.enqueue("un");
    let b = handle.enqueue("deux");
    let _c = handle.enqueue("trois");
    assert_eq!(handle.pending().len(), 3);

    assert!(handle.edit_pending(b, "DEUX"));
    assert!(handle.bump(b));
    assert_eq!(handle.pending()[0].text, "DEUX");
    assert!(handle.drop_pending(a));
    assert_eq!(handle.pending().len(), 2);
    assert!(
        !handle.drop_pending(4242),
        "retirer deux fois ne casse rien"
    );
}

#[test]
fn un_etat_sauvegarde_se_repare_et_se_rejoue() {
    let transport = Script::new(vec![]);
    let tools = Tools::new(|_| Outcome::ok("ok"));
    let (harness, handle, _) = build(transport, tools, Limits::default());
    handle.enqueue("message tapé juste avant la fermeture");

    let saved: Snapshot = harness.snapshot();
    let texte = serde_json::to_string(&saved).expect("un état se sérialise");
    let relu: Snapshot = serde_json::from_str(&texte).expect("et se relit");

    let (autre, autre_handle, _) = build(
        Script::new(vec![]),
        Tools::new(|_| Outcome::ok("ok")),
        Limits::default(),
    );
    autre.restore(relu);
    let restaure = autre_handle.pending();
    assert_eq!(restaure.len(), saved.pending.len());
    for (apres, avant) in restaure.iter().zip(&saved.pending) {
        assert_eq!((apres.id, &apres.text), (avant.id, &avant.text));
        // `serde_json` relit un `f64` à un ULP près sans la fonctionnalité `float_roundtrip` :
        // on compare l'instant, pas ses bits — sinon le test échoue une fois sur vingt.
        assert!(
            (apres.at_ms - avant.at_ms).abs() < 1e-3,
            "l'instant d'arrivée doit survivre à la sauvegarde : {} / {}",
            apres.at_ms,
            avant.at_ms
        );
    }
    assert_eq!(
        autre_handle.pending()[0].text,
        "message tapé juste avant la fermeture"
    );
}

#[test]
fn le_flux_arrive_morceau_par_morceau() {
    let transport = Script::new(vec![Reply {
        usage: None,
        served: None,
        text: "un deux trois".into(),
        calls: vec![],
        finish: Finish::Stop,
    }]);
    let tools = Tools::new(|_| Outcome::ok("ok"));
    let (harness, _, log) = build(transport, tools, Limits::default());
    run(harness.send("parle"));

    let morceaux: Vec<String> = log
        .borrow()
        .iter()
        .filter_map(|event| match event {
            Event::Delta { text } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        morceaux.len() > 1,
        "le texte doit arriver en flux, pas d'un bloc"
    );
    assert_eq!(morceaux.concat(), "un deux trois");
}

#[test]
fn un_arret_de_transport_est_une_panne_typee() {
    struct Down;
    #[async_trait(?Send)]
    impl Transport for Down {
        async fn stream(&self, _: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
            Err(Failure::http(503))
        }
    }
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let seen = log.clone();
    let harness = Harness::new(
        "s",
        Limits::default(),
        Rc::new(Down),
        Tools::new(|_| Outcome::ok("ok")),
        move |event| seen.borrow_mut().push(event),
    );

    match run(harness.send("parle")) {
        Running::Ran(Stop::Failed(motif)) => assert!(motif.contains("503"), "{motif}"),
        autre => panic!("attendu Failed, obtenu {autre:?}"),
    }
    let code = log.borrow().iter().find_map(|event| match event {
        Event::Stopped { code, .. } => code.clone(),
        _ => None,
    });
    assert_eq!(
        code.as_deref(),
        Some("http"),
        "une panne porte un code stable"
    );
}

#[test]
fn la_consigne_systeme_part_toujours_avec_le_fil() {
    // Le bug d'origine : le harnais portait la consigne, aucun transport ne
    // l'envoyait. Le modèle tournait sans brief — sans la liste de ses outils.
    // `Request` n'expose plus que `thread()`, qui la met en tête.
    let transport = Script::new(vec![Reply {
        usage: None,
        served: None,
        text: "fini".into(),
        calls: vec![],
        finish: Finish::Stop,
    }]);
    let tools = Tools::new(|_| Outcome::ok("ok"));
    let (harness, _, _) = build(transport.clone(), tools, Limits::default());
    run(harness.send("installe un module"));

    let request = transport
        .seen
        .borrow()
        .first()
        .cloned()
        .expect("un tour a eu lieu");
    let thread = request.thread();
    assert!(matches!(&thread[0], Message::System { content } if content == "tu es l'atelier"));
    assert_eq!(thread.len(), 2, "consigne + le message de l'utilisateur");
    assert!(thread[1].is_user());
    // Aucun doublon : la consigne n'est pas aussi dans le fil.
    assert_eq!(
        thread
            .iter()
            .filter(|m| matches!(m, Message::System { .. }))
            .count(),
        1
    );
}

#[test]
fn un_tour_coupe_ne_laisse_pas_d_appel_sans_reponse() {
    // Un assistant qui annonce `tool_calls` sans qu'aucun résultat ne suive
    // rend le fil invalide : le moteur refuse la conversation suivante. C'est
    // le genre de détail qui casse tout *après* la coupure.
    let transport = Script::new(vec![Reply {
        usage: None,
        served: None,
        text: "je vais installer".into(),
        calls: vec![call("a1")],
        finish: Finish::Length,
    }]);
    let tools = Tools::new(|_| Outcome::ok("ok"));
    let (harness, _, _) = build(transport, tools, Limits::default());
    run(harness.send("fais"));

    let fil = harness.transcript();
    assert!(
        !fil.iter().any(|m| matches!(m, Message::Tool { .. })),
        "aucun résultat d'outil ne doit apparaître"
    );
    let assistant = fil
        .iter()
        .find_map(|m| match m {
            Message::Assistant { content, calls } => Some((content.clone(), calls.len())),
            _ => None,
        })
        .expect("le texte entendu est conservé");
    assert_eq!(assistant.0, "je vais installer");
    assert_eq!(assistant.1, 0, "les appels non joués sont retirés du fil");
}

#[test]
fn un_pending_se_relit_dans_le_json() {
    let entry = Pending {
        id: 3,
        text: "coucou".into(),
        at_ms: 12.0,
        images: Vec::new(),
    };
    let texte = serde_json::to_string(&entry).unwrap();
    let relu: Pending = serde_json::from_str(&texte).unwrap();
    assert_eq!(relu, entry);
}

// ---- la composition : une politique branchée change l'issue ------------------

/// Une politique qui refuse de relancer sur un refus : elle arrête le run et
/// nomme la raison, au lieu de rendre la main au modèle.
struct Strict;

impl Policy for Strict {
    fn after_turn(&self, run: &mut AgentRun, spoke: bool, called: bool) -> Decision {
        // Le refus est lu AVANT le raccourci « il a appelé un outil » : c'est
        // toute la différence avec la politique par défaut, qui continue
        // toujours quand un outil a été appelé.
        if let Some(motif) = run.derniere_refusee().and_then(|etape| etape.motif.clone()) {
            return Decision::Halt(Stop::Refused(motif));
        }
        if called {
            return Decision::Continue;
        }
        match spoke {
            true => Decision::Halt(Stop::Done),
            false => Decision::Continue,
        }
    }
}

/// Le harnais est composable : la même boucle, les mêmes transports, les mêmes
/// outils — et une politique différente change l'issue du run.
///
/// Par défaut un refus relance (le modèle peut rebondir) ; avec une politique
/// stricte, le refus arrête tout de suite et **le modèle n'est pas rappelé**.
#[test]
fn une_politique_branchee_change_l_issue_du_run() {
    let script = || {
        Script::new(vec![
            Reply {
                usage: None,
                served: None,
                text: String::new(),
                calls: vec![call("a1")],
                finish: Finish::Tools,
            },
            Reply {
                usage: None,
                served: None,
                text: "je m'arrête là".into(),
                calls: vec![],
                finish: Finish::Stop,
            },
        ])
    };
    let tools = || Tools::new(|_| Outcome::refused("refusé : même version", "même version"));

    // 1. Politique par défaut : le refus relance (le modèle est rappelé), le tour
    //    suivant abandonne, et le run finit sur le refus non rattrapé.
    let defaut = script();
    let (harness, _, _) = build(defaut.clone(), tools(), Limits::default());
    let stop = match run(harness.send("installe")) {
        Running::Ran(stop) => stop,
        autre => panic!("attendu Ran, obtenu {autre:?}"),
    };
    assert_eq!(
        stop,
        Stop::Refused("même version".into()),
        "par défaut, un refus relance d'abord, puis l'abandon finit sur le refus"
    );
    // L'issue diffère de la politique stricte par le chemin : ici le modèle a
    // été rappelé après le refus.
    assert_eq!(
        defaut.seen.borrow().len(),
        2,
        "par défaut, un refus ne termine pas le run : il relance"
    );

    // 2. Même script, même outil, politique stricte : on s'arrête au refus.
    let transport = script();
    let seen = transport.clone();
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let sink = log.clone();
    let harness = Harness::new(
        "tu es l'atelier",
        Limits::default(),
        transport,
        tools(),
        move |event| sink.borrow_mut().push(event),
    )
    .with_policy(Rc::new(Strict));

    let stop = match run(harness.send("installe")) {
        Running::Ran(stop) => stop,
        autre => panic!("attendu Ran, obtenu {autre:?}"),
    };
    assert!(
        matches!(stop, Stop::Refused(_)),
        "attendu Refused, obtenu {stop:?}"
    );
    assert_eq!(
        seen.seen.borrow().len(),
        1,
        "la politique stricte évite le second tour"
    );
    assert_eq!(stop_of(&log), stop, "l'arrêt est dit, pas constaté");
}

// ---- la composition : les outils viennent de plusieurs sources ----------------

/// Un toolbox minimal, piloté par une closure, dont la surface peut changer.
struct Part {
    tools: RefCell<Vec<ToolSpec>>,
    answer: &'static str,
    used: Rc<RefCell<Vec<String>>>,
}

impl Part {
    fn new(names: &[&str], answer: &'static str) -> Rc<Self> {
        Rc::new(Self {
            tools: RefCell::new(
                names
                    .iter()
                    .map(|name| ToolSpec {
                        name: (*name).to_string(),
                        description: "outil de test".to_string(),
                        parameters: json!({"type": "object"}),
                        parallel_safe: false,
                    })
                    .collect(),
            ),
            answer,
            used: Rc::new(RefCell::new(Vec::new())),
        })
    }
}

#[async_trait(?Send)]
impl Toolbox for Part {
    fn specs(&self) -> Vec<ToolSpec> {
        self.tools.borrow().clone()
    }
    async fn call(&self, call: &ToolCall) -> Outcome {
        self.used.borrow_mut().push(call.name.clone());
        Outcome::ok(format!("{} dit {}", self.answer, call.name))
    }
}

/// Face la surface composite : deux sources, un seul harnais.
#[test]
fn deux_sources_d_outils_se_composent_sans_se_voir() {
    let hote = Part::new(&["install_module"], "hôte");
    let module = Part::new(&["list_customers"], "module");
    let both = Toolboxes::new().with(hote.clone()).with(module.clone());

    let names: Vec<String> = both.specs().into_iter().map(|spec| spec.name).collect();
    assert_eq!(names, ["install_module", "list_customers"]);

    // Chaque appel part au bon endroit.
    let a = run(both.call(&ToolCall {
        id: "1".into(),
        name: "install_module".into(),
        arguments: json!({}),
    }));
    let b = run(both.call(&ToolCall {
        id: "2".into(),
        name: "list_customers".into(),
        arguments: json!({}),
    }));
    assert_eq!(a.text, "hôte dit install_module");
    assert_eq!(b.text, "module dit list_customers");
    assert_eq!(*hote.used.borrow(), ["install_module"]);
    assert_eq!(*module.used.borrow(), ["list_customers"]);

    // Un outil que personne ne déclare est refusé, et la raison est nommée.
    let unknown = run(both.call(&ToolCall {
        id: "3".into(),
        name: "efface_tout".into(),
        arguments: json!({}),
    }));
    assert!(
        unknown.refused.is_some(),
        "un outil inconnu ne s'exécute pas"
    );
}

/// Un module installé **pendant** un run devient routable au tour suivant :
/// la table n'est pas figée à la construction.
#[test]
fn un_outil_installe_pendant_le_run_devient_routable() {
    let part = Part::new(&[], "module");
    let both = Toolboxes::new().with(part.clone());

    let unknown = run(both.call(&ToolCall {
        id: "1".into(),
        name: "list_customers".into(),
        arguments: json!({}),
    }));
    assert!(unknown.refused.is_some(), "rien n'est encore installé");

    // Le module s'installe : sa surface apparaît.
    part.tools.borrow_mut().push(ToolSpec {
        name: "list_customers".to_string(),
        description: "lu dans le module".to_string(),
        parameters: json!({"type": "object"}),
        parallel_safe: false,
    });

    let routed = run(both.call(&ToolCall {
        id: "2".into(),
        name: "list_customers".into(),
        arguments: json!({}),
    }));
    assert_eq!(routed.text, "module dit list_customers");
    assert_eq!(both.specs().len(), 1);
}

// ---- le harness vient du graphe ----------------------------------------------

/// Une composition lue dans le graphe produit un harness qui tourne : le brief
/// et les bornes viennent du document, la politique d'un emplacement.
#[test]
fn un_harness_compose_depuis_le_graphe_porte_son_brief_et_ses_bornes() {
    use this_agent::graph::{HarnessDoc, Slot, SlotKind};

    let doc = HarnessDoc {
        id: "h-atelier".into(),
        name: "atelier".into(),
        version: 1,
        brief: "tu es l'atelier, et tu écris des modules".into(),
        slots: vec![Slot {
            kind: SlotKind::Policy,
            module: "harness-default".into(),
            version: "0.1.0".into(),
            entry: "policy".into(),
            digest: None,
        }],
        max_tours: 2,
        max_relances: 0,
        budget_ms: None,
        silence_ms: None,
        no_progress_ms: None,
        tool_timeout_ms: None,
        context_budget: None,
        approval: None,
    };

    let script = Script::new(vec![
        Reply {
            usage: None,
            served: None,
            text: String::new(),
            calls: vec![call("a1")],
            finish: Finish::Tools,
        },
        Reply {
            usage: None,
            served: None,
            text: String::new(),
            calls: vec![call("a2")],
            finish: Finish::Tools,
        },
    ]);
    let seen = script.clone();
    let tools = Tools::new(|_| Outcome::ok("fait"));
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let sink = log.clone();

    let harness = Harness::from_doc(
        &doc,
        script,
        tools,
        Rc::new(this_agent::DefaultPolicy),
        move |event| sink.borrow_mut().push(event),
    );

    let stop = match run(harness.send("installe")) {
        Running::Ran(stop) => stop,
        autre => panic!("attendu Ran, obtenu {autre:?}"),
    };

    // Le brief du document est bien le message système du premier tour.
    let first = seen
        .seen
        .borrow()
        .first()
        .cloned()
        .expect("un tour a eu lieu");
    let thread = first.thread();
    assert!(
        matches!(&thread[0], Message::System { content } if content == &doc.brief),
        "le brief du document est la consigne système"
    );

    // Les bornes du document s'appliquent : 2 tours, puis Budget.
    assert_eq!(stop, Stop::Budget, "max_tours vient de la composition");
    assert_eq!(seen.seen.borrow().len(), 2);
}

#[test]
fn les_images_d_un_message_arrivent_au_transport_a_chaque_tour() {
    use this_harness::{ImagePart, ImageSource};
    // Un tour d'outil puis une conclusion : le fil est renvoyé deux fois, et l'image
    // doit y être les deux fois — elle fait partie de la conversation, pas du clic.
    let transport = Script::new(vec![
        Reply {
            usage: None,
            served: None,
            text: String::new(),
            calls: vec![call("a1")],
            finish: Finish::Tools,
        },
        Reply {
            usage: None,
            served: None,
            text: "vu".into(),
            calls: vec![],
            finish: Finish::Stop,
        },
    ]);
    let tools = Tools::new(|_| Outcome::ok("ok").observed("v1", "v2"));
    let (harness, _, _) = build(transport.clone(), tools, Limits::default());
    let image = ImagePart::new("image/png", ImageSource::Ref("ab".repeat(32))).named("a.png");

    run(harness.send_with_images("regarde", vec![image.clone()]));

    let seen = transport.seen.borrow();
    assert_eq!(seen.len(), 2);
    for request in seen.iter() {
        let thread = request.thread();
        let user = thread
            .iter()
            .find(|m| m.is_user())
            .expect("un message utilisateur");
        assert_eq!(user.text(), "regarde");
        assert_eq!(user.images(), std::slice::from_ref(&image));
    }
}

#[test]
fn une_image_seule_est_un_message_pas_un_vide() {
    use this_harness::{ImagePart, ImageSource};
    let transport = Script::new(vec![]);
    let tools = Tools::new(|_| Outcome::ok("ok"));
    let (_, handle, _) = build(transport, tools, Limits::default());
    let image = ImagePart::new("image/png", ImageSource::Base64("AAAA".into()));

    handle.enqueue_with_images("", vec![image.clone()]);
    handle.enqueue("   ");

    let pending = handle.pending();
    assert_eq!(pending.len(), 1, "le texte vide sans image reste ignoré");
    assert_eq!(pending[0].images, vec![image]);
}

// ---- la preuve contre le récit, branchée dans la boucle ------------------------

fn hints_of(log: &Log) -> Vec<String> {
    log.borrow()
        .iter()
        .filter_map(|event| match event {
            Event::Hint { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn dit(text: &str) -> Reply {
    Reply {
        usage: None,
        served: None,
        text: text.into(),
        calls: vec![],
        finish: Finish::Stop,
    }
}

fn appelle(id: &str) -> Reply {
    Reply {
        usage: None,
        served: None,
        text: String::new(),
        calls: vec![call(id)],
        finish: Finish::Tools,
    }
}

/// Un refus, puis « c'est fait » : le récit est confronté aux étapes, un rappel
/// part au modèle (comme un message, pas comme l'utilisateur), et s'il insiste
/// sans rien rattraper, le run finit sur le refus — jamais sur `Done`.
#[test]
fn un_refus_puis_c_est_fait_rappelle_puis_finit_refuse() {
    let transport = Script::new(vec![appelle("a1"), dit("C'est fait."), dit("C'est fait.")]);
    let seen = transport.clone();
    let tools = Tools::new(|_| Outcome::refused("refusé : même version", "même version"));
    let (harness, _, log) = build(transport, tools, Limits::default());

    let stop = match run(harness.send("installe")) {
        Running::Ran(stop) => stop,
        autre => panic!("attendu Ran, obtenu {autre:?}"),
    };
    assert_eq!(stop, Stop::Refused("même version".into()));
    assert_eq!(stop_of(&log), stop);

    let hints = hints_of(&log);
    assert_eq!(
        hints.len(),
        2,
        "le motif du refus, puis le rappel : {hints:?}"
    );
    let rappel = &hints[1];
    assert!(
        rappel.starts_with(this_agent::evidence::RAPPEL),
        "le rappel se présente comme tel : {rappel}"
    );
    assert!(
        rappel.contains("C'est fait"),
        "il cite la phrase : {rappel}"
    );

    // Le rappel est ENVOYÉ au modèle : il est dans la requête du troisième tour.
    let requests = seen.seen.borrow();
    assert_eq!(requests.len(), 3, "le rappel a coûté un tour de plus");
    let envoye = requests[2]
        .thread()
        .iter()
        .any(|message| matches!(message, Message::User { content, .. } if content == rappel));
    assert!(envoye, "le rappel doit partir dans la conversation");
}

/// Une écriture réussie et observée, puis « c'est fait » : le récit est prouvé,
/// aucun rappel, le run finit `Done`.
#[test]
fn une_ecriture_reussie_puis_c_est_fait_finit_done() {
    let transport = Script::new(vec![appelle("a1"), dit("C'est fait.")]);
    let seen = transport.clone();
    let tools = Tools::new(|_| Outcome::ok("installé").observed("v1", "v2"));
    let (harness, _, log) = build(transport, tools, Limits::default());

    let stop = match run(harness.send("installe")) {
        Running::Ran(stop) => stop,
        autre => panic!("attendu Ran, obtenu {autre:?}"),
    };
    assert_eq!(stop, Stop::Done);
    assert!(
        hints_of(&log).is_empty(),
        "rien à rappeler : {:?}",
        hints_of(&log)
    );
    assert_eq!(seen.seen.borrow().len(), 2, "pas de tour de rappel");
}

/// Un outil qui échoue : l'événement porte la cause et les empreintes, pas
/// seulement un drapeau.
#[test]
fn un_tool_result_en_echec_porte_sa_cause() {
    let transport = Script::new(vec![appelle("a1"), dit("je m'arrête là")]);
    let tools = Tools::new(|_| {
        Outcome::failed("échec : module introuvable", "module introuvable").observed("v1", "v1")
    });
    let (harness, _, log) = build(transport, tools, Limits::default());
    run(harness.send("installe"));

    let result = log
        .borrow()
        .iter()
        .find_map(|event| match event {
            Event::ToolResult {
                failed,
                failure,
                before,
                after,
                ..
            } => Some((*failed, failure.clone(), before.clone(), after.clone())),
            _ => None,
        })
        .expect("un ToolResult");
    assert_eq!(
        result,
        (
            true,
            Some("module introuvable".to_string()),
            "v1".to_string(),
            "v1".to_string()
        )
    );
}

#[test]
fn un_fil_invalide_s_arrete_nomme_sans_partir_chez_le_moteur() {
    // Un Tool sans appel en attente : `check_thread` (branché dans la boucle,
    // juste avant l'envoi) doit l'arrêter AVANT que le moteur ne le voie et ne
    // réponde un 400 opaque.
    let transport = Script::new(vec![]);
    let tools = Tools::new(|_| Outcome::ok("ok").observed("v1", "v2"));
    let (harness, _, log) = build(transport.clone(), tools, Limits::default());

    harness.seed(vec![Message::tool("orphelin", "résultat sans appel")]);

    let fini = run(harness.send("continue"));
    assert!(
        matches!(&fini, Running::Ran(Stop::Failed(m)) if m.contains("sans appel")),
        "{fini:?}"
    );

    // Nommé ET typé : la raison porte le défaut, pas un 400 générique.
    match stop_of(&log) {
        Stop::Failed(raison) => {
            assert!(raison.contains("fil invalide"), "{raison}");
            assert!(raison.contains("sans appel"), "{raison}");
        }
        other => panic!("attendu Stop::Failed, reçu {other:?}"),
    }

    // Le transport n'a jamais été appelé : l'arrêt a eu lieu AVANT l'envoi.
    assert!(transport.seen.borrow().is_empty());
}

#[test]
fn un_transport_qui_rejoue_le_meme_appel_ne_produit_pas_l_effet_deux_fois() {
    // Ce qu'un transport livre quand il reprend après une coupure : la même
    // réponse, avec le même identifiant d'appel, DEUX fois. L'effet ne doit pas
    // être produit deux fois — sinon un rejeu réseau installe deux fois.
    //
    // Le défaut mesuré avant correctif : l'outil était appelé deux fois
    // (`["install_module", "install_module"]`) et le fil n'était refusé qu'au
    // tour SUIVANT, par `check_thread` (`DuplicateCallId`) — trop tard, l'effet
    // était déjà là, en double.
    //
    // Le refus est TOTAL, et c'est voulu : devant une réponse rejouée, on ne
    // sait pas laquelle des deux occurrences est l'originale, et l'idempotence
    // d'un outil n'est pas acquise. Zéro effet et un échec nommé valent mieux
    // qu'un effet dupliqué qu'on ne saurait pas défaire.
    let transport = Script::new(vec![
        Reply {
            usage: None,
            served: None,
            text: "Je prépare l'installation.".into(),
            calls: vec![call("a1"), call("a1")],
            finish: Finish::Tools,
        },
        Reply {
            usage: None,
            served: None,
            text: "fini".into(),
            calls: vec![],
            finish: Finish::Stop,
        },
    ]);
    let tools = Tools::new(|_| Outcome::ok("module installé").observed("v1", "v2"));
    let (harness, _, log) = build(transport.clone(), tools.clone(), Limits::default());

    run(harness.send("installe"));

    assert!(
        tools.used.borrow().is_empty(),
        "aucun effet ne doit être produit sur une réponse rejouée (reçu : {:?})",
        tools.used.borrow()
    );
    // Un rejeu ne se devine pas en silence : le run dit qu'il a refusé.
    match stop_of(&log) {
        Stop::Failed(raison) => assert!(
            raison.contains("rejoué") && raison.contains("a1"),
            "le refus doit nommer l'appel rejoué : {raison}"
        ),
        autre => panic!("un appel rejoué doit arrêter le run en le disant, pas {autre:?}"),
    }
    // Et le fil reste valide : aucun appel sans réponse n'a été empilé.
    assert!(
        Message::check_thread(&harness.transcript()).is_ok(),
        "le fil ne doit pas rester invalide après le refus"
    );
    let texte = "Je prépare l'installation.";
    assert!(
        log.borrow()
            .iter()
            .any(|event| matches!(event, Event::Spoke { text } if text == texte))
    );
    assert!(
        harness.transcript().iter().any(|message| matches!(message,
            Message::Assistant { content, calls } if content == texte && calls.is_empty()
        )),
        "le texte montré doit rester dans le fil sans les appels refusés"
    );

    run(harness.send("continue"));
    let requests = transport.seen.borrow();
    assert_eq!(
        requests.len(),
        2,
        "le tour suivant doit atteindre le moteur"
    );
    assert!(
        requests[1].thread().iter().any(|message| matches!(message,
            Message::Assistant { content, calls } if content == texte && calls.is_empty()
        )),
        "le tour suivant doit voir le texte déjà montré"
    );
}

#[test]
fn un_appel_rejoue_sans_texte_n_empile_pas_d_assistant_vide() {
    // Le même refus quand le moteur n'a rien dit avant ses appels : rien n'a été
    // montré, donc rien n'est conservé — pas d'`Assistant` vide dans le fil.
    let transport = Script::new(vec![
        Reply {
            usage: None,
            served: None,
            text: String::new(),
            calls: vec![call("a1"), call("a1")],
            finish: Finish::Tools,
        },
        Reply {
            usage: None,
            served: None,
            text: "fini".into(),
            calls: vec![],
            finish: Finish::Stop,
        },
    ]);
    let tools = Tools::new(|_| Outcome::ok("module installé").observed("v1", "v2"));
    let (harness, _, log) = build(transport, tools.clone(), Limits::default());

    run(harness.send("installe"));

    assert!(tools.used.borrow().is_empty(), "aucun effet");
    assert!(matches!(stop_of(&log), Stop::Failed(_)));
    assert!(
        Message::check_thread(&harness.transcript()).is_ok(),
        "le fil reste valide"
    );
    assert!(
        !harness
            .transcript()
            .iter()
            .any(|message| matches!(message, Message::Assistant { .. })),
        "aucun `Assistant` ne doit être empilé quand rien n'a été dit : {:?}",
        harness.transcript()
    );
}

struct HookDiagnostic;

#[async_trait(?Send)]
impl this_harness::TurnContext for HookDiagnostic {
    async fn before_turn(&self, _: &[Message]) -> Option<String> {
        Some("contexte du hook conservé".into())
    }
}

#[test]
fn diagnostic_premier_refus_type_et_reprise_sans_trace() {
    use this_harness::ContextPlacement;

    for placement in [
        ContextPlacement::BeforeLastUser,
        ContextPlacement::Tail,
        ContextPlacement::Persisted,
    ] {
        let transport = Script::new(vec![
            operation("premier-refus-id", "box", true),
            operation("corrige", "box", false),
            dit("Objet créé."),
        ]);
        let tools = Tools::new(|call| {
            if call.arguments.get("position").is_some() {
                Outcome::invalid_arguments("position interdite pour box", POSITION_COLORER)
            } else {
                Outcome::ok("objet créé").observed("avant", "après")
            }
        });
        let (harness, _, _) = build(transport.clone(), tools.clone(), Limits::default());
        let harness = harness
            .with_turn_context(Rc::new(HookDiagnostic))
            .with_context_placement(placement);
        assert_eq!(
            run(harness.send("Crée un objet.")),
            Running::Ran(Stop::Done)
        );
        assert_eq!(tools.used.borrow().len(), 2);

        let seen = transport.seen.borrow();
        assert_eq!(seen.len(), 3);
        let retry = seen[1].thread();
        assert!(retry.iter().any(|m| m.text().contains("tool_diagnostic")
            && m.text().contains("premier-refus-id")
            && m.text().contains(POSITION_COLORER)));
        assert!(retry.iter().any(|m| m.text().contains("recovery_goal")));
        for index in [0, 2] {
            let frame = seen[index].thread();
            assert!(frame.iter().all(|m| !m.text().contains("tool_diagnostic")));
            assert!(
                frame
                    .iter()
                    .any(|m| m.text().contains("contexte du hook conservé"))
            );
        }
        let transcript = harness.transcript();
        assert!(
            transcript
                .iter()
                .all(|m| !m.text().contains("tool_diagnostic")
                    && !m.text().contains("La dernière tentative a été refusée"))
        );
        assert!(Message::check_thread(&transcript).is_ok());
    }
}

#[test]
fn diagnostic_reitere_ne_reste_pas_dans_le_socle() {
    let transport = Script::new(vec![
        operation("essai-1", "box", true),
        operation("essai-2", "box", true),
        operation("corrige", "box", false),
        dit("Objet créé."),
    ]);
    let tools = Tools::new(|call| {
        if call.arguments.get("position").is_some() {
            Outcome::refused("position interdite pour box", POSITION_COLORER)
        } else {
            Outcome::ok("objet créé").observed("avant", "après")
        }
    });
    let (harness, _, _) = build(transport.clone(), tools.clone(), Limits::default());
    let harness = harness.with_context_placement(this_harness::ContextPlacement::Persisted);
    assert_eq!(
        run(harness.send("Crée un objet.")),
        Running::Ran(Stop::Done)
    );
    assert_eq!(tools.used.borrow().len(), 3);
    let seen = transport.seen.borrow();
    assert_eq!(seen.len(), 4);
    let first = seen[1].thread();
    assert!(
        first
            .iter()
            .any(|m| m.text().contains("La dernière tentative a été refusée"))
    );
    assert!(first.iter().all(|m| !m.text().contains("tool_diagnostic")));
    let second = seen[2].thread();
    assert!(second.iter().any(|m| m.text().contains("tool_diagnostic")
        && m.text().contains("motif_precedent")
        && m.text().contains(POSITION_COLORER)));
    assert!(
        seen[3]
            .thread()
            .iter()
            .all(|m| !m.text().contains("tool_diagnostic"))
    );
}
