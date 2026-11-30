//! Le budget de contexte se règle À CHAUD, et il prend effet au tour suivant.
//!
//! POURQUOI ce témoin : `Limits::context_budget` est lu à la construction du
//! harnais, donc figé. Or la fenêtre qui compte est celle du modèle qui servira le
//! tour, qu'un hôte apprend après le montage (catalogue du provider, réglage de la
//! personne) et qui change d'un objectif à l'autre en mode Auto. Sans réglage à
//! chaud, la seule issue était de reconstruire la session — et le transcript vit
//! dedans.
//!
//! Ce qui est mesuré ici est la requête TELLE QU'ELLE PART (le fil que le moteur
//! reçoit), pas un état interne : un budget qui ne change pas ce qui part n'est
//! qu'un champ.

use std::cell::RefCell;
use std::rc::Rc;

use async_trait::async_trait;

use this_harness::{
    Cancel, Delta, Event, Failure, Finish, Harness, Limits, Message, Outcome, Reply, Request,
    ToolCall, ToolSpec, Toolbox, Transport,
};

/// Un moteur qui garde le fil reçu et conclut aussitôt.
struct Vu(RefCell<Vec<Vec<Message>>>);

#[async_trait(?Send)]
impl Transport for Vu {
    async fn stream(&self, request: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
        self.0.borrow_mut().push(request.thread());
        Ok(Reply {
            usage: None,
            served: None,
            text: "fini".into(),
            calls: vec![],
            finish: Finish::Stop,
        })
    }
}

struct SansOutils;

#[async_trait(?Send)]
impl Toolbox for SansOutils {
    fn specs(&self) -> Vec<ToolSpec> {
        Vec::new()
    }
    async fn call(&self, _: &ToolCall) -> Outcome {
        Outcome::ok("rien")
    }
}

fn journal() -> (Rc<RefCell<Vec<Event>>>, impl FnMut(Event) + 'static) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let garde = log.clone();
    (log, move |event| garde.borrow_mut().push(event))
}

/// 20 messages de 400 caractères : de quoi être coupé par un petit budget.
fn fil_long() -> Vec<Message> {
    let mut fil = Vec::new();
    for i in 0..20 {
        fil.push(Message::user(format!("tour {i} : {}", "q".repeat(400))));
        fil.push(Message::assistant("ok"));
    }
    fil
}

fn harnais(vus: Rc<Vu>, budget: usize, sink: impl FnMut(Event) + 'static) -> Harness {
    Harness::new(
        "consigne",
        Limits {
            max_tours: 1,
            max_relances: 0,
            budget_ms: None,
            context_budget: Some(budget),
            ..Limits::default()
        },
        vus,
        Rc::new(SansOutils),
        sink,
    )
}

#[test]
fn relever_le_budget_a_chaud_allonge_la_requete_suivante() {
    const PETIT: usize = 400;
    let vus = Rc::new(Vu(RefCell::new(Vec::new())));
    let (log, sink) = journal();
    let h = harnais(vus.clone(), PETIT, sink);
    h.seed(fil_long());

    // 1. Sous le petit budget : le fil ancien est coupé, et ça se dit.
    let _ = futures::executor::block_on(h.send("première question"));
    let coupe = log
        .borrow()
        .iter()
        .any(|event| matches!(event, Event::Trimmed { messages, .. } if *messages > 0));
    assert!(
        coupe,
        "un petit budget doit couper le fil ancien (aucun Trimmed)"
    );
    let court = vus.0.borrow().last().cloned().expect("un tour");

    // 2. Le budget est relevé : le tour suivant porte le fil entier.
    assert_eq!(h.handle().context_budget(), Some(PETIT));
    assert_eq!(h.handle().set_context_budget(Some(100_000)), Some(PETIT));
    assert_eq!(h.handle().context_budget(), Some(100_000));

    let _ = futures::executor::block_on(h.send("deuxième question"));
    let long = vus.0.borrow().last().cloned().expect("deux tours");
    assert!(
        long.len() > court.len(),
        "le fil envoyé n'a pas grandi après relèvement : {} → {} messages",
        court.len(),
        long.len()
    );
    // Et plus rien n'est coupé : le transcript entier part.
    let coupe_apres = log.borrow()[..]
        .iter()
        .filter(|event| matches!(event, Event::Trimmed { .. }))
        .count();
    assert_eq!(
        coupe_apres, 1,
        "une seule coupe attendue, avant le relèvement"
    );
}

#[test]
fn poser_un_budget_apres_le_tour_ne_reecrit_pas_la_requete_deja_partie() {
    // Le budget est lu quand la requête est assemblée. Ce témoin vérifie qu'une
    // pose tardive ne retouche pas ce qui est déjà parti (aucune requête rejouée,
    // aucun événement émis) : le réglage vaut pour le tour SUIVANT, pas pour
    // l'histoire.
    const PETIT: usize = 400;
    let vus = Rc::new(Vu(RefCell::new(Vec::new())));
    let (_log, sink) = journal();
    let h = harnais(vus.clone(), PETIT, sink);
    h.seed(fil_long());
    let _ = futures::executor::block_on(h.send("question"));
    let apres_coup = vus.0.borrow().last().cloned().expect("un tour");
    // Poser un budget APRÈS coup ne réécrit pas l'historique déjà envoyé.
    h.handle().set_context_budget(Some(100_000));
    assert_eq!(vus.0.borrow().len(), 1);
    assert_eq!(&vus.0.borrow()[0], &apres_coup);
}

#[test]
fn le_budget_par_defaut_reste_celui_des_limites() {
    // Sans réglage, rien ne change : le budget vient de `Limits`, pas d'une
    // constante glissée par le handle.
    let vus = Rc::new(Vu(RefCell::new(Vec::new())));
    let (_log, sink) = journal();
    let h = harnais(vus, 12_345, sink);
    assert_eq!(h.handle().context_budget(), Some(12_345));
    assert_eq!(h.handle().set_context_budget(None), Some(12_345));
    assert_eq!(h.handle().context_budget(), None, "None = tout envoyer");
}
