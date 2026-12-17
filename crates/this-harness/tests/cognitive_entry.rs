//! L'entrée cognitive, par le VRAI point d'entrée : `Harness::send` → boucle → transport.
//! Aucun mock du point d'entrée : le port est un `TurnEntry` réel (`SalutationEntry` ou un
//! port de planification de ce fichier), le décorateur `AllowOnly` est le réel.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll};

use async_trait::async_trait;
use serde_json::json;

use this_harness::entry::{REPONSE_SALUTATION, est_salutation};
use this_harness::{
    AllowOnly, Cancel, Clock, ConversationIdentity, ConversationMessage, Delta, Entry, Event,
    Failure, Finish, Handle, Harness, Limits, Message, Notice, Outcome, Reply, Request,
    SalutationEntry, Sleep, Stop, ToolCall, ToolSpec, Toolbox, Transport, TurnEntry, TurnInput,
    TurnOrigin,
};

// ---- Horloge et transport scriptés (le modèle est le seul « réseau ») -------------

#[derive(Default)]
struct FakeClock {
    now: Cell<f64>,
}

struct YieldOnce(bool);

impl Future for YieldOnce {
    type Output = ();
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.0 {
            Poll::Ready(())
        } else {
            self.0 = true;
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    }
}

impl Clock for FakeClock {
    fn now_ms(&self) -> f64 {
        self.now.get()
    }
    fn sleep(&self, ms: u64) -> Option<Sleep> {
        self.now.set(self.now.get() + ms as f64);
        Some(Box::pin(YieldOnce(false)))
    }
}

struct Model {
    replies: RefCell<VecDeque<Reply>>,
    seen: RefCell<Vec<Request>>,
}

impl Model {
    fn new(replies: Vec<Reply>) -> Rc<Self> {
        Rc::new(Self {
            replies: RefCell::new(replies.into()),
            seen: RefCell::new(Vec::new()),
        })
    }
    fn calls(&self) -> usize {
        self.seen.borrow().len()
    }
}

fn says(text: &str) -> Reply {
    Reply {
        usage: None,
        served: None,
        text: text.to_string(),
        calls: vec![],
        finish: Finish::Stop,
    }
}

fn asks(name: &str, id: &str) -> Reply {
    Reply {
        usage: None,
        served: None,
        text: String::new(),
        calls: vec![ToolCall {
            id: id.to_string(),
            name: name.to_string(),
            arguments: json!({}),
        }],
        finish: Finish::Tools,
    }
}

#[async_trait(?Send)]
impl Transport for Model {
    async fn stream(
        &self,
        request: &Request,
        _cancel: &Cancel,
        _delta: Delta,
    ) -> Result<Reply, Failure> {
        self.seen.borrow_mut().push(request.clone());
        Ok(self
            .replies
            .borrow_mut()
            .pop_front()
            .unwrap_or_else(|| says("(script épuisé)")))
    }
}

// ---- Outillage : `install_module` exécuterait une écriture -------------------------

struct Tools {
    names: Vec<&'static str>,
    used: RefCell<Vec<String>>,
}

impl Tools {
    fn new(names: &[&'static str]) -> Rc<Self> {
        Rc::new(Self {
            names: names.to_vec(),
            used: RefCell::new(Vec::new()),
        })
    }
    fn executed(&self) -> Vec<String> {
        self.used.borrow().clone()
    }
}

#[async_trait(?Send)]
impl Toolbox for Tools {
    fn specs(&self) -> Vec<ToolSpec> {
        self.names
            .iter()
            .map(|name| ToolSpec {
                name: name.to_string(),
                description: format!("outil {name}"),
                parameters: json!({"type": "object"}),
                parallel_safe: false,
            })
            .collect()
    }
    async fn call(&self, call: &ToolCall) -> Outcome {
        self.used.borrow_mut().push(call.name.clone());
        Outcome::ok(format!("{} exécuté", call.name))
    }
}

// ---- Ports d'entrée réels ---------------------------------------------------------

/// Planification minimale : une tâche complexe est confiée au modèle, sous la liste
/// autorisée ; un message listé ici reçoit sa décision explicite.
struct Planner {
    decisions: Vec<(&'static str, Entry)>,
    calls: Cell<usize>,
}

#[async_trait(?Send)]
impl TurnEntry for Planner {
    async fn enter(&self, input: &TurnInput) -> Entry {
        self.calls.set(self.calls.get() + 1);
        self.decisions
            .iter()
            .find(|(q, _)| *q == input.question)
            .map(|(_, d)| d.clone())
            .unwrap_or(Entry::Model)
    }
}

/// Compte les entrées et délègue au port de salutation réel.
struct Counting {
    inner: SalutationEntry,
    calls: Cell<usize>,
}

#[async_trait(?Send)]
impl TurnEntry for Counting {
    async fn enter(&self, input: &TurnInput) -> Entry {
        self.calls.set(self.calls.get() + 1);
        self.inner.enter(input).await
    }
}

/// Appelle `interrupt()` DANS l'entrée, puis rend `Model` : l'annulation doit être relue
/// par la boucle avant le premier tour du modèle.
struct InterruptsDuringEntry {
    handle: Rc<RefCell<Option<Handle>>>,
}

#[async_trait(?Send)]
impl TurnEntry for InterruptsDuringEntry {
    async fn enter(&self, _input: &TurnInput) -> Entry {
        if let Some(handle) = self.handle.borrow().as_ref() {
            handle.interrupt();
        }
        Entry::Model
    }
}

// ---- Montage ----------------------------------------------------------------------

fn run<F: Future>(future: F) -> F::Output {
    futures::executor::block_on(future)
}

/// Le `Stop` d'un tour rendu : `send` rend `Running::Ran(stop)` quand le run a tourné.
fn ran(running: this_harness::Running) -> Stop {
    match running {
        this_harness::Running::Ran(stop) => stop,
        _ => panic!("le run n'a pas tourné"),
    }
}

type Log = Rc<RefCell<Vec<Event>>>;

fn harness(model: &Rc<Model>, toolbox: Rc<dyn Toolbox>) -> (Harness, Log) {
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let seen = log.clone();
    let h = Harness::new(
        "tu es l'atelier",
        Limits::default(),
        model.clone(),
        toolbox,
        move |event| seen.borrow_mut().push(event),
    )
    .with_clock(Rc::new(FakeClock::default()));
    (h, log)
}

fn spoke(log: &Log) -> Vec<String> {
    log.borrow()
        .iter()
        .filter_map(|e| match e {
            Event::Spoke { text } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn stopped(log: &Log) -> Vec<Stop> {
    log.borrow()
        .iter()
        .filter_map(|e| match e {
            Event::Stopped { stop, .. } => Some(stop.clone()),
            _ => None,
        })
        .collect()
}

// ---- Tests ------------------------------------------------------------------------

#[test]
fn salut_est_repondu_localement_une_seule_fois_sans_aucun_appel_de_modele() {
    // Le modèle a une réponse prête : si l'entrée échoue, elle sera consommée et visible.
    let model = Model::new(vec![says("NE DOIT PAS ARRIVER")]);
    let tools = Tools::new(&["install_module"]);
    let port = Rc::new(Counting {
        inner: SalutationEntry,
        calls: Cell::new(0),
    });
    let (h, log) = harness(&model, tools.clone());
    let h = h.with_turn_entry(port.clone());

    let stop = ran(run(h.send("salut")));

    assert_eq!(stop, Stop::Done);
    assert_eq!(port.calls.get(), 1, "une entrée par message");
    assert_eq!(model.calls(), 0, "aucun appel de modèle");
    assert!(tools.executed().is_empty(), "aucun outil");
    assert_eq!(spoke(&log), vec![REPONSE_SALUTATION.to_string()]);
    assert_eq!(stopped(&log), vec![Stop::Done]);
    let fil = h.transcript();
    assert_eq!(fil.len(), 2, "transcript : [User, Assistant]");
    assert!(matches!(fil[0], Message::User { .. }));
    assert!(matches!(&fil[1], Message::Assistant { content, .. } if content == REPONSE_SALUTATION));
}

#[test]
fn les_variantes_de_salutation_sont_reconnues_et_une_tache_ne_l_est_pas() {
    for q in ["Salut !", "  BONJOUR ", "hello?", "coucou…", "Hey."] {
        assert!(est_salutation(q), "{q:?} doit être une salutation");
    }
    // Une demande, même avec « salut » en tête, n'est pas une salutation.
    for q in [
        "salut, crée un module",
        "salut installe le module",
        "",
        "bonjour tout le monde",
    ] {
        assert!(!est_salutation(q), "{q:?} ne doit pas être une salutation");
    }
}

#[test]
fn sans_port_d_entree_le_salut_suit_le_tour_normal() {
    let model = Model::new(vec![says("Salut à toi.")]);
    let (h, log) = harness(&model, Tools::new(&[]));

    run(h.send("salut"));

    assert_eq!(model.calls(), 1, "sans port, le modèle répond comme avant");
    assert_eq!(spoke(&log), vec!["Salut à toi.".to_string()]);
}

#[test]
fn une_tache_complexe_atteint_le_modele_sous_la_liste_autorisee() {
    let model = Model::new(vec![says("Je lis la note.")]);
    let tools = Tools::new(&["read_note", "install_module"]);
    let planner = Rc::new(Planner {
        decisions: vec![],
        calls: Cell::new(0),
    });
    let allowed: Rc<dyn Toolbox> =
        Rc::new(AllowOnly::new(tools.clone(), ["read_note".to_string()]));
    let (h, log) = harness(&model, allowed.clone());
    let h = h.with_turn_entry(planner.clone());

    run(h.send("crée un module de facturation"));

    assert_eq!(planner.calls.get(), 1);
    assert_eq!(model.calls(), 1, "la tâche complexe atteint le modèle");
    let vus: Vec<String> = model.seen.borrow()[0]
        .tools()
        .iter()
        .map(|s| s.name.clone())
        .collect();
    assert_eq!(
        vus,
        vec!["read_note".to_string()],
        "le modèle ne voit que la liste"
    );
    assert_eq!(spoke(&log), vec!["Je lis la note.".to_string()]);
    assert!(tools.executed().is_empty());
}

#[test]
fn un_outil_hors_liste_est_refuse_meme_appele_par_le_modele() {
    // Le modèle hallucine un appel à `install_module`, qui n'est pas autorisé.
    // Tour 1 : hors liste (refusé). Tour 2 : autorisé (exécuté une fois). Tour 3 : réponse.
    let model = Model::new(vec![
        asks("install_module", "a1"),
        asks("read_note", "r1"),
        says("fait"),
    ]);
    let tools = Tools::new(&["read_note", "install_module"]);
    let allowed: Rc<dyn Toolbox> =
        Rc::new(AllowOnly::new(tools.clone(), ["read_note".to_string()]));
    let (h, log) = harness(&model, allowed);
    let h = h.with_turn_entry(Rc::new(Planner {
        decisions: vec![],
        calls: Cell::new(0),
    }));

    run(h.send("crée un module"));

    assert_eq!(
        tools.executed(),
        vec!["read_note".to_string()],
        "install_module n'a jamais été exécuté ; read_note l'a été une fois"
    );
    let refus = log
        .borrow()
        .iter()
        .any(|e| matches!(e, Event::ToolResult { refused: true, .. }));
    assert!(refus, "le refus est visible comme résultat d'outil refusé");
}

#[test]
fn la_decision_refuse_arrete_le_run_sans_modele() {
    let model = Model::new(vec![says("NE DOIT PAS ARRIVER")]);
    let (h, log) = harness(&model, Tools::new(&["read_note"]));
    let h = h.with_turn_entry(Rc::new(Planner {
        decisions: vec![(
            "supprime tout",
            Entry::Refuse("tâche sans plan validé".to_string()),
        )],
        calls: Cell::new(0),
    }));

    let stop = ran(run(h.send("supprime tout")));

    assert_eq!(stop, Stop::Refused("tâche sans plan validé".to_string()));
    assert_eq!(model.calls(), 0);
    assert!(spoke(&log).is_empty());
}

#[test]
fn une_annulation_pendant_l_entree_arrete_avant_le_modele() {
    let model = Model::new(vec![says("NE DOIT PAS ARRIVER")]);
    let (h, log) = harness(&model, Tools::new(&[]));
    let slot: Rc<RefCell<Option<Handle>>> = Rc::new(RefCell::new(None));
    let h = h.with_turn_entry(Rc::new(InterruptsDuringEntry {
        handle: slot.clone(),
    }));
    *slot.borrow_mut() = Some(h.handle());

    let stop = ran(run(h.send("crée un module")));

    assert_eq!(stop, Stop::Cancelled);
    assert_eq!(model.calls(), 0, "aucun tour du modèle après annulation");
    assert_eq!(stopped(&log), vec![Stop::Cancelled]);
}

#[test]
fn l_entree_est_appelee_a_chaque_message_et_jamais_deux_fois_dans_un_meme_message() {
    let model = Model::new(vec![says("ok")]);
    let port = Rc::new(Counting {
        inner: SalutationEntry,
        calls: Cell::new(0),
    });
    let (h, _log) = harness(&model, Tools::new(&[]));
    let h = h.with_turn_entry(port.clone());

    run(h.send("salut"));
    run(h.send("salut"));
    run(h.send("encore une chose"));

    assert_eq!(
        port.calls.get(),
        3,
        "une entrée par message, trois messages"
    );
    assert_eq!(
        model.calls(),
        1,
        "seul « encore une chose » atteint le modèle"
    );
}

/// Un exécuteur qui ne doit JAMAIS être atteint : s'il l'est, la garde ne couvre pas ce point.
struct NeverExecutes;

#[async_trait(?Send)]
impl this_harness::ToolExecutor for NeverExecutes {
    async fn call(
        &self,
        _toolbox: &dyn Toolbox,
        _call: &ToolCall,
        _cancel: &Cancel,
    ) -> this_harness::ToolExecution {
        panic!("l'exécuteur a été atteint : la garde d'AllowOnly ne couvre pas ce point d'appel");
    }
}

#[test]
fn le_decorateur_garde_les_quatre_points_d_appel_du_toolbox() {
    // Appel directement l'outillage décoré : c'est la garde elle-même qui est testée,
    // pas le harnais (qui refuse déjà les noms absents des spécifications).
    let tools = Tools::new(&["read_note", "install_module"]);
    let allowed = AllowOnly::new(tools.clone(), ["read_note".to_string()]);
    let cancel = Cancel::new();
    let context = this_harness::ToolCallContext {
        index: 0,
        origin: None,
    };
    let interdit = ToolCall {
        id: "x".to_string(),
        name: "install_module".to_string(),
        arguments: json!({}),
    };

    let refus = |o: Outcome| assert!(o.refused.is_some(), "un appel hors liste doit être refusé");
    refus(run(allowed.call(&interdit)));
    refus(run(allowed.call_with_cancel(&interdit, &cancel)));
    refus(run(allowed.call_with_context(&interdit, &cancel, &context)));
    refus(run(allowed.call_with_executor(
        &interdit,
        &cancel,
        &context,
        &NeverExecutes,
    )));
    refus(run(allowed.call_nested(&interdit, &cancel, None)));

    assert!(
        tools.executed().is_empty(),
        "install_module n'a été exécuté par aucun des cinq chemins"
    );
    // Et l'outil autorisé passe, par le même décorateur.
    let ok = run(allowed.call_with_cancel(
        &ToolCall {
            id: "r".to_string(),
            name: "read_note".to_string(),
            arguments: json!({}),
        },
        &cancel,
    ));
    assert!(ok.refused.is_none(), "read_note, autorisé, passe");
    assert_eq!(tools.executed(), vec!["read_note".to_string()]);
}

// ---- Contexte natif immuable par objectif : origine reçue, jamais déduite ----

/// Enregistre l'origine reçue à chaque entrée ; interrompt une fois si on le lui demande.
struct Origins {
    seen: RefCell<Vec<TurnOrigin>>,
    interrupt_once: RefCell<Option<Handle>>,
}

impl Origins {
    fn new() -> Rc<Self> {
        Rc::new(Self {
            seen: RefCell::new(Vec::new()),
            interrupt_once: RefCell::new(None),
        })
    }
    fn seen(&self) -> Vec<TurnOrigin> {
        self.seen.borrow().clone()
    }
}

#[async_trait(?Send)]
impl TurnEntry for Origins {
    async fn enter(&self, input: &TurnInput) -> Entry {
        self.seen.borrow_mut().push(input.origin.clone());
        if let Some(handle) = self.interrupt_once.borrow_mut().take() {
            handle.interrupt();
        }
        Entry::Model
    }
}

fn message(conversation: &str, id: &str, text: &str) -> ConversationMessage {
    ConversationMessage {
        identity: ConversationIdentity {
            entity: "e".into(),
            scope: "s".into(),
            conversation: conversation.into(),
            session: "x".into(),
        },
        id: id.into(),
        author: "utilisateur".into(),
        text: text.into(),
    }
}

fn conversation_of(m: &ConversationMessage) -> TurnOrigin {
    TurnOrigin::Conversation(m.clone())
}

fn notice_origin() -> TurnOrigin {
    TurnOrigin::Notice {
        ticket: "t-1".into(),
        source: "shell".into(),
    }
}

fn send_conv(h: &Harness, m: &ConversationMessage) -> Stop {
    ran(run(h.send_conversation(m.clone(), m.text.clone(), vec![])))
}

fn notice(h: &Harness, ticket: &str, text: &str) {
    assert!(h.handle().expect_notice(ticket));
    let _ = run(h.notify(Notice::new(ticket, "shell", text)));
}

#[test]
fn chaque_objectif_recoit_son_origine_native() {
    let model = Model::new(vec![]);
    let (h, _log) = harness(&model, Tools::new(&[]));
    let origins = Origins::new();
    let h = h.with_turn_entry(origins.clone());
    let a = message("conv-A", "m-A", "bonjour");

    run(h.send("salut"));
    send_conv(&h, &a);
    notice(&h, "t-1", "salut");

    assert_eq!(
        origins.seen(),
        vec![TurnOrigin::Direct, conversation_of(&a), notice_origin()]
    );
}

#[test]
fn une_notice_de_meme_texte_apres_une_conversation_ne_recoit_pas_son_message() {
    let model = Model::new(vec![]);
    let (h, _log) = harness(&model, Tools::new(&[]));
    let origins = Origins::new();
    let h = h.with_turn_entry(origins.clone());
    let a = message("conv-A", "m-A", "salut");

    send_conv(&h, &a);
    notice(&h, "t-1", "salut");

    assert_eq!(origins.seen(), vec![conversation_of(&a), notice_origin()]);
}

#[test]
fn un_vrai_interrupt_puis_un_nouvel_envoi_ne_resservent_pas_l_identite_annulee() {
    let model = Model::new(vec![]);
    let (h, log) = harness(&model, Tools::new(&[]));
    let origins = Origins::new();
    let h = h.with_turn_entry(origins.clone());
    *origins.interrupt_once.borrow_mut() = Some(h.handle());
    let a = message("conv-A", "m-A", "salut");
    let b = message("conv-B", "m-B", "salut");

    assert_eq!(
        send_conv(&h, &a),
        Stop::Cancelled,
        "A est annulé pendant l'entrée"
    );
    run(h.send("salut")); // même texte, aucune liaison
    notice(&h, "t-1", "salut"); // même texte, notice
    send_conv(&h, &b);

    assert_eq!(
        origins.seen(),
        vec![
            conversation_of(&a),
            TurnOrigin::Direct,
            notice_origin(),
            conversation_of(&b),
        ]
    );
    assert!(stopped(&log).contains(&Stop::Cancelled));
}

#[test]
fn un_objectif_arrete_avant_l_entree_ne_laisse_rien_au_suivant() {
    let model = Model::new(vec![]);
    let (h, _log) = harness(&model, Tools::new(&[]));
    let origins = Origins::new();
    let h = h.with_turn_entry(origins.clone());
    let a = message("conv-A", "m-A", "salut");

    let (tours, budget) = h.handle().set_run_bounds(0, None);
    assert_eq!(send_conv(&h, &a), Stop::Budget);
    h.handle().set_run_bounds(tours, budget);
    notice(&h, "t-1", "salut");
    run(h.send("salut"));

    assert_eq!(
        origins.seen(),
        vec![notice_origin(), TurnOrigin::Direct],
        "A n'a jamais atteint l'entrée ; rien de A n'est servi ensuite"
    );
}

#[test]
fn une_notice_salut_n_est_pas_une_salutation() {
    let model = Model::new(vec![says("rapport lu")]);
    let (h, log) = harness(&model, Tools::new(&[]));
    let h = h.with_turn_entry(Rc::new(SalutationEntry));

    notice(&h, "t-1", "salut");

    assert_eq!(
        model.calls(),
        1,
        "la notice va au modèle, jamais à la réponse locale"
    );
    assert!(!spoke(&log).contains(&REPONSE_SALUTATION.to_string()));
}

/// Épingle l'ordre sur lequel s'appuie un consommateur qui lit les événements (Atelier
/// 903d3b32) : pour une parole liée, `ConversationUser` est émis JUSTE avant `User`.
#[test]
fn ordre_conversation_user_puis_user_pour_une_parole_liee() {
    let model = Model::new(vec![]);
    let (h, log) = harness(&model, Tools::new(&[]));
    let a = message("conv-A", "m-A", "salut");

    send_conv(&h, &a);

    let events = log.borrow();
    let i = events
        .iter()
        .position(|e| matches!(e, Event::ConversationUser { .. }))
        .expect("ConversationUser émis");
    assert!(
        matches!(&events[i], Event::ConversationUser { source } if *source == a),
        "le message relayé est celui de l'hôte, inchangé"
    );
    assert!(
        matches!(events.get(i + 1), Some(Event::User { .. })),
        "User suit immédiatement ConversationUser"
    );
}
