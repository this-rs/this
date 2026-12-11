//! L'origine de livraison et l'index d'origine, jusqu'au dispatch des outils.
//!
//! POURQUOI ce banc : un hôte qui veut rattacher un appel d'outil à la réponse qui l'a
//! demandé ne peut ni se fier à l'événement `ToolUse` (émis avant refus, rejouable) ni à
//! une liste globale par `callId` (un id réutilisé dans une autre réponse l'embrouille,
//! un appel sauté décale la file). Chaque test passe par un vrai `Harness::send` et lit ce
//! que la doublure de l'hôte a REÇU : un contexte qui « existe » mais n'arrive pas à
//! l'outil ne prouverait rien.
//!
//! L'origine est opaque : ici une étiquette, que seul le test sait relire.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use async_trait::async_trait;
use futures::executor::block_on;
use serde_json::json;

use this_agent::Stop;
use this_agent::evidence::Declaration;
use this_agent::substrate::{Grant, Grants};
use this_harness::{
    Cancel, Code, Compactor, DeliveredReply, DeliveryOrigin, Delta, Failure, Finish, Harness,
    Limits, Message, Outcome, Reply, Request, RouteContextBudget, Running, ToolCall,
    ToolCallContext, ToolSpec, Toolbox, Toolboxes, Transport,
};

/// Ce que l'hôte pose comme origine : une étiquette que le cœur ne lit jamais.
struct Tag(&'static str);

fn call(id: &str, name: &str) -> ToolCall {
    ToolCall {
        id: id.into(),
        name: name.into(),
        arguments: json!({}),
    }
}

/// Une réponse du script : ses appels, l'étiquette de sa livraison, et si le transport
/// annule le run pendant qu'elle arrive.
struct Step {
    calls: Vec<ToolCall>,
    origin: Option<&'static str>,
    cancel: bool,
}

fn step(calls: Vec<ToolCall>, origin: Option<&'static str>) -> Step {
    Step {
        calls,
        origin,
        cancel: false,
    }
}

fn finale() -> Step {
    step(vec![], None)
}

fn reply(calls: Vec<ToolCall>) -> Reply {
    let finish = if calls.is_empty() {
        Finish::Stop
    } else {
        Finish::Tools
    };
    Reply {
        usage: None,
        served: None,
        text: if calls.is_empty() {
            "fini".into()
        } else {
            String::new()
        },
        calls,
        finish,
    }
}

/// Un transport qui livre AVEC origine : il surcharge `stream_delivered`, pas `stream`.
struct Delivering {
    steps: RefCell<VecDeque<Step>>,
    overflow_first: Cell<bool>,
}

impl Delivering {
    fn new(steps: Vec<Step>) -> Rc<Self> {
        Rc::new(Self {
            steps: RefCell::new(steps.into()),
            overflow_first: Cell::new(false),
        })
    }
}

#[async_trait(?Send)]
impl Transport for Delivering {
    async fn stream(&self, _: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
        unreachable!("la session livre par `stream_delivered`")
    }

    async fn stream_delivered(
        &self,
        request: &Request,
        cancel: &Cancel,
        _: Delta,
    ) -> Result<DeliveredReply, Failure> {
        if self.overflow_first.replace(false) {
            assert!(request.requires_provider_context_validation());
            return Err(Failure::new(Code::Provider, "le tokenizer refuse le fil")
                .with_context_overflow(1_490_000, 1_048_576));
        }
        let step = self.steps.borrow_mut().pop_front().expect("script épuisé");
        if step.cancel {
            cancel.cancel();
        }
        Ok(DeliveredReply {
            reply: reply(step.calls),
            origin: step.origin.map(|tag| DeliveryOrigin::new(Tag(tag))),
        })
    }
}

/// Un transport HISTORIQUE : il n'implémente que `stream`, comme avant ce port.
struct Historic {
    steps: RefCell<VecDeque<Vec<ToolCall>>>,
}

#[async_trait(?Send)]
impl Transport for Historic {
    async fn stream(&self, _: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
        Ok(reply(
            self.steps.borrow_mut().pop_front().expect("script épuisé"),
        ))
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Seen {
    id: String,
    name: String,
    index: usize,
    origin: Option<&'static str>,
}

/// L'hôte qui REÇOIT le contexte : il note tout ce qui arrive par `call_with_context`.
struct Recording {
    seen: RefCell<Vec<Seen>>,
    plain: Cell<u32>,
}

impl Recording {
    fn new() -> Rc<Self> {
        Rc::new(Self {
            seen: RefCell::new(Vec::new()),
            plain: Cell::new(0),
        })
    }
    fn seen(&self) -> Vec<Seen> {
        self.seen.borrow().clone()
    }
}

#[async_trait(?Send)]
impl Toolbox for Recording {
    fn specs(&self) -> Vec<ToolSpec> {
        ["a_tool", "b_tool"]
            .into_iter()
            .map(|name| ToolSpec {
                name: name.into(),
                description: name.into(),
                parameters: json!({"type": "object"}),
                parallel_safe: false,
            })
            .collect()
    }
    fn declarations(&self) -> Vec<Declaration> {
        vec![Declaration::writes("a_tool"), Declaration::writes("b_tool")]
    }
    async fn call(&self, _: &ToolCall) -> Outcome {
        self.plain.set(self.plain.get() + 1);
        Outcome::ok("ok")
    }
    async fn call_with_context(
        &self,
        call: &ToolCall,
        _: &Cancel,
        context: &ToolCallContext<'_>,
    ) -> Outcome {
        self.seen.borrow_mut().push(Seen {
            id: call.id.clone(),
            name: call.name.clone(),
            index: context.index,
            origin: context
                .origin
                .and_then(|origin| origin.downcast_ref::<Tag>())
                .map(|tag| tag.0),
        });
        Outcome::ok("ok")
    }
}

fn limits() -> Limits {
    Limits {
        max_relances: 0,
        ..Limits::default()
    }
}

fn harness(transport: Rc<dyn Transport>, tools: Rc<dyn Toolbox>) -> Harness {
    Harness::new("sys", limits(), transport, tools, |_| {})
}

// ----- l'index d'origine survit aux appels sautés ---------------------------------

#[test]
fn un_outil_inconnu_avant_b_ne_decale_pas_l_index_de_b() {
    let tools = Recording::new();
    let transport = Delivering::new(vec![
        step(
            vec![call("u", "ghost_tool"), call("b", "b_tool")],
            Some("d1"),
        ),
        finale(),
    ]);
    block_on(harness(transport, tools.clone()).send("go"));
    assert_eq!(
        tools.seen(),
        vec![Seen {
            id: "b".into(),
            name: "b_tool".into(),
            index: 1,
            origin: Some("d1"),
        }],
        "l'appel inconnu n'atteint jamais l'hôte ; b garde l'index 1 de la liste brute"
    );
    assert_eq!(
        tools.plain.get(),
        0,
        "l'appel inconnu ne passe pas par la voie sans contexte"
    );
}

#[test]
fn un_outil_declare_mais_refuse_avant_b_ne_decale_pas_l_index_de_b() {
    let mut grants = Grants::new();
    grants.put(Grant::refused("a_tool", "user", "module non signé"));
    grants.put(Grant::granted("b_tool", "user"));
    let tools = Recording::new();
    let transport = Delivering::new(vec![
        step(vec![call("a", "a_tool"), call("b", "b_tool")], Some("d1")),
        finale(),
    ]);
    block_on(
        harness(transport, tools.clone())
            .with_grants(grants)
            .send("go"),
    );
    assert_eq!(
        tools.seen(),
        vec![Seen {
            id: "b".into(),
            name: "b_tool".into(),
            index: 1,
            origin: Some("d1"),
        }],
        "l'appel refusé par la garde n'atteint jamais l'hôte ; b garde l'index 1"
    );
    assert_eq!(
        tools.plain.get(),
        0,
        "l'appel refusé ne passe pas par la voie sans contexte"
    );
}

// ----- un id réutilisé dans deux réponses reçoit deux origines --------------------

#[test]
fn un_meme_id_dans_deux_reponses_recoit_deux_origines_distinctes() {
    let tools = Recording::new();
    let transport = Delivering::new(vec![
        step(vec![call("c1", "b_tool")], Some("d1")),
        step(vec![call("c1", "b_tool")], Some("d2")),
        finale(),
    ]);
    let ran = block_on(harness(transport, tools.clone()).send("go"));
    // Le contrôle de doublon porte sur UNE réponse : le même id dans la réponse suivante
    // n'est pas un rejeu, le run va donc au bout.
    assert_eq!(ran, Running::Ran(Stop::Done), "{ran:?}");
    assert_eq!(
        tools.seen(),
        vec![
            Seen {
                id: "c1".into(),
                name: "b_tool".into(),
                index: 0,
                origin: Some("d1"),
            },
            Seen {
                id: "c1".into(),
                name: "b_tool".into(),
                index: 0,
                origin: Some("d2"),
            },
        ],
        "deux livraisons, deux origines, chacune à son index brut 0"
    );
    assert_eq!(
        tools.plain.get(),
        0,
        "aucun appel ne passe par la voie sans contexte"
    );
}

#[test]
fn un_id_rejoue_dans_une_meme_reponse_garde_son_refus_et_n_atteint_pas_l_hote() {
    let tools = Recording::new();
    let transport = Delivering::new(vec![
        step(vec![call("c1", "b_tool"), call("c1", "b_tool")], Some("d1")),
        finale(),
    ]);
    let ran = block_on(harness(transport, tools.clone()).send("go"));
    assert_eq!(tools.plain.get(), 0, "aucune voie sans contexte");
    assert!(
        matches!(ran, Running::Ran(Stop::Failed(_))),
        "le contrôle de doublon garde sa sémantique : {ran:?}"
    );
    assert!(tools.seen().is_empty(), "aucun des deux appels n'est joué");
}

// ----- annulation, origine absente, compatibilité ---------------------------------

#[test]
fn une_annulation_n_atteint_pas_l_hote_et_l_origine_n_est_pas_heritee() {
    let tools = Recording::new();
    let transport = Delivering::new(vec![
        Step {
            calls: vec![call("c1", "b_tool")],
            origin: Some("d1"),
            cancel: true,
        },
        // Le run SUIVANT : sa livraison ne porte aucune origine.
        step(vec![call("c2", "b_tool")], None),
        finale(),
    ]);
    let harness = harness(transport, tools.clone());
    block_on(harness.send("go"));
    assert!(
        tools.seen().is_empty(),
        "annulé avant le dispatch : l'hôte ne reçoit rien"
    );
    block_on(harness.send("encore"));
    assert_eq!(
        tools.seen(),
        vec![Seen {
            id: "c2".into(),
            name: "b_tool".into(),
            index: 0,
            origin: None,
        }],
        "l'origine d1 d'un run annulé ne survit pas dans le run suivant"
    );
    assert_eq!(
        tools.plain.get(),
        0,
        "ni l'annulé ni le suivant ne passent par la voie sans contexte"
    );
}

#[test]
fn une_livraison_sans_origine_arrive_sans_origine() {
    let tools = Recording::new();
    let transport = Delivering::new(vec![step(vec![call("c1", "a_tool")], None), finale()]);
    block_on(harness(transport, tools.clone()).send("go"));
    assert_eq!(
        tools.seen(),
        vec![Seen {
            id: "c1".into(),
            name: "a_tool".into(),
            index: 0,
            origin: None,
        }]
    );
}

#[test]
fn un_transport_historique_livre_sans_origine_et_l_hote_recoit_l_index() {
    let tools = Recording::new();
    let transport = Rc::new(Historic {
        steps: RefCell::new(VecDeque::from([vec![call("c1", "a_tool")], vec![]])),
    });
    block_on(harness(transport, tools.clone()).send("go"));
    assert_eq!(
        tools.seen(),
        vec![Seen {
            id: "c1".into(),
            name: "a_tool".into(),
            index: 0,
            origin: None,
        }],
        "le défaut de `stream_delivered` enveloppe `stream` sans origine"
    );
}

/// Un hôte HISTORIQUE : ni `call_with_cancel` ni `call_with_context`.
struct Legacy {
    calls: Cell<u32>,
}

#[async_trait(?Send)]
impl Toolbox for Legacy {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "a_tool".into(),
            description: "a_tool".into(),
            parameters: json!({"type": "object"}),
            parallel_safe: false,
        }]
    }
    async fn call(&self, _: &ToolCall) -> Outcome {
        self.calls.set(self.calls.get() + 1);
        Outcome::ok("ok")
    }
}

#[test]
fn une_boite_historique_est_appelee_par_les_defauts_meme_avec_une_origine() {
    let tools = Rc::new(Legacy {
        calls: Cell::new(0),
    });
    let transport = Delivering::new(vec![step(vec![call("c1", "a_tool")], Some("d1")), finale()]);
    block_on(harness(transport, tools.clone()).send("go"));
    assert_eq!(tools.calls.get(), 1, "l'origine ne change rien pour elle");
}

// ----- le relais : `Toolboxes` ----------------------------------------------------

#[test]
fn toolboxes_relaie_le_contexte_de_l_appel_original_a_la_part_qui_l_execute() {
    let first = Rc::new(Legacy {
        calls: Cell::new(0),
    });
    let second = Recording::new();
    let composed = Toolboxes::new().with(first.clone()).with(second.clone());
    let transport = Delivering::new(vec![
        step(vec![call("x", "a_tool"), call("b", "b_tool")], Some("d1")),
        finale(),
    ]);
    block_on(harness(transport, Rc::new(composed)).send("go"));
    // `a_tool` est annoncé par la première part (la règle de routage : la première gagne).
    assert_eq!(first.calls.get(), 1);
    assert_eq!(
        second.seen(),
        vec![Seen {
            id: "b".into(),
            name: "b_tool".into(),
            index: 1,
            origin: Some("d1"),
        }],
        "la seconde part reçoit b avec l'index brut 1 et l'origine de sa livraison"
    );
    assert_eq!(
        second.plain.get(),
        0,
        "le contexte n'a pas été perdu en route"
    );
}

struct Reperes;

#[async_trait(?Send)]
impl Compactor for Reperes {
    async fn compact(&self, _: &[Message]) -> Result<Message, Failure> {
        Ok(Message::hint("repères des échanges anciens"))
    }
}

#[test]
fn le_repli_de_contexte_dispatch_avec_l_origine_de_la_reponse_admise() {
    let transport = Delivering::new(vec![
        step(vec![call("a", "a_tool")], Some("compacte")),
        finale(),
    ]);
    transport.overflow_first.set(true);
    let tools = Recording::new();
    let mut grants = Grants::new();
    grants.put(Grant::granted("a_tool", "user"));
    let harness = harness(transport.clone(), tools.clone())
        .with_grants(grants)
        .with_compactor(Rc::new(Reperes))
        .with_context_budget_for_route(|_| Some(RouteContextBudget::ProviderValidated));
    harness.seed(vec![
        Message::user("historique ".repeat(600)),
        Message::assistant("réponse ancienne ".repeat(600)),
    ]);
    block_on(harness.send("go"));
    assert!(transport.steps.borrow().is_empty());
    assert_eq!(
        tools.seen(),
        vec![Seen {
            id: "a".into(),
            name: "a_tool".into(),
            index: 0,
            origin: Some("compacte"),
        }]
    );
}
