//! Le contrat des six paires est appliqué PAR LE ROUTEUR au règlement : un apprenant qui
//! implémente `settle_qualified` reçoit la qualification calculée depuis la décision que
//! le routeur a ouverte ; un apprenant existant (`settle` seul) reste inchangé.
use std::cell::RefCell;
use std::rc::Rc;

use async_trait::async_trait;
use futures::executor::block_on;
use this_agent::Stop;
use this_agent::evidence::Verdict;
use this_harness::qualification::{Fondement, Qualification};
use this_harness::routing::{
    ArmStats, Candidate, Capabilities, Decision, Learning, MemoryPool, Pick, PriorHints,
    RouterSpec, RoutingSettings, SequenceSeeds, TurnInput, TurnRouter,
};

#[derive(Default)]
struct Lecteur {
    qualifiees: RefCell<Vec<Qualification>>,
    simples: RefCell<Vec<u128>>,
    fins: RefCell<Vec<(u128, bool, Stop)>>,
}

#[async_trait(?Send)]
impl Learning for Lecteur {
    async fn arms(&self, _c: &str) -> Vec<ArmStats> {
        Vec::new()
    }
    fn hints(&self) -> PriorHints {
        PriorHints::new()
    }
    async fn record(&self, _d: &Decision) {}
    async fn settle(&self, id: u128, _s: Option<&Pick>, _st: &Stop, _c: Option<&str>) {
        self.simples.borrow_mut().push(id);
    }
    async fn settle_qualified(
        &self,
        id: u128,
        s: Option<&Pick>,
        st: &Stop,
        _c: Option<&str>,
        q: &Qualification,
    ) {
        self.fins.borrow_mut().push((id, s.is_some(), st.clone()));
        self.qualifiees.borrow_mut().push(*q);
    }
}

fn routeur(l: Rc<Lecteur>) -> TurnRouter {
    let cap = Capabilities {
        tools: true,
        images: false,
        reasoning: false,
        context_window: Some(200_000),
    };
    TurnRouter::new(
        RouterSpec::new(
            Rc::new(MemoryPool::new(vec![Candidate::new("a", "m1", cap)])),
            Rc::new(SequenceSeeds::from(3u128)),
            "a".to_string(),
            "m1".to_string(),
        )
        .learning(l)
        .auto()
        .settings(RoutingSettings {
            exploration_epsilon: 0.0,
            ..Default::default()
        }),
    )
}

fn tour(r: &TurnRouter, honored: bool) -> Decision {
    let routed = block_on(r.route(TurnInput {
        text: "x",
        has_images: false,
        hints: Default::default(),
        honored,
    }));
    let d = routed.decision.expect("décision");
    block_on(r.record(&d));
    d
}

#[test]
fn applique_et_servi_autorise_la_revision_mais_pas_la_qualite() {
    let l = Rc::new(Lecteur::default());
    let r = routeur(l.clone());
    let d = tour(&r, true);
    assert!(d.applied);
    block_on(r.settle(&Stop::Done, None, true));
    let q = l.qualifiees.borrow()[0];
    assert!(q.autorise_revision());
    assert!(!q.qualite_attestee(), "Done seul n'est pas la qualité");
    assert_eq!(q.provenance.decision_id, d.id);
    assert_eq!(q.decision_preuve, Fondement::Propose);
    assert!(l.simples.borrow().is_empty());
}

#[test]
fn une_paire_non_atteinte_n_est_pas_une_action_attestee() {
    let l = Rc::new(Lecteur::default());
    let r = routeur(l.clone());
    tour(&r, true);
    block_on(r.settle(&Stop::Done, None, false)); // la paire décidée n'a pas servi
    let q = l.qualifiees.borrow()[0];
    assert_eq!(q.intention_action, Fondement::Propose);
    assert!(!q.autorise_revision());
}

#[test]
fn le_consultatif_meme_paire_par_defaut_n_est_pas_attribuable() {
    let l = Rc::new(Lecteur::default());
    let r = routeur(l.clone());
    // Le transport n'honore pas la paire : `applied` faux, bien que choix == paire par défaut.
    let d = tour(&r, false);
    assert!(!d.applied, "consultatif");
    block_on(r.settle(&Stop::Done, None, false));
    assert!(
        l.qualifiees.borrow().iter().all(|q| !q.autorise_revision()),
        "aucune révision autorisée en consultatif"
    );
}

/// Un apprenant qui ne traite QUE `settle_qualified` apprend l'abandon réparé :
/// `Interrupted`, aucune paire servie, rien d'autorisé.
#[test]
fn la_reparation_notifie_l_abandon_par_le_nouveau_callback() {
    let l = Rc::new(Lecteur::default());
    let r = routeur(l.clone());
    let abandonnee = tour(&r, true);
    tour(&r, true); // seconde décision sans régler la première
    assert!(r.needs_repair());
    block_on(r.repair());
    let fins = l.fins.borrow();
    assert_eq!(
        *fins,
        vec![(abandonnee.id, false, Stop::Interrupted)],
        "abandon notifié une fois, sans paire servie"
    );
    let q = l.qualifiees.borrow()[0];
    assert_eq!(q.provenance.decision_id, abandonnee.id);
    assert!(!q.autorise_revision());
    assert!(l.simples.borrow().is_empty(), "`settle` n'est pas le canal");
}

/// Le verdict du run réglé avec la décision est une preuve SEULEMENT si la fin est
/// attribuée à la paire décidée ; la qualité exige en plus un cycle confirmé.
#[test]
fn le_verdict_du_run_regle_ne_prouve_que_s_il_est_attribue() {
    let l = Rc::new(Lecteur::default());
    let r = routeur(l.clone());
    tour(&r, true);
    block_on(r.settle_run(&Stop::Done, None, true, true, true, Some(Verdict::Proven)));
    tour(&r, true);
    // Repli : la paire a servi, mais la fin (et son verdict) appartient à une autre paire.
    block_on(r.settle_run(&Stop::Done, None, true, false, true, Some(Verdict::Proven)));
    tour(&r, true);
    block_on(r.settle_run(
        &Stop::Done,
        None,
        true,
        true,
        true,
        Some(Verdict::Unverified),
    ));
    let qs = l.qualifiees.borrow();
    assert!(
        qs[0].decision_preuve.est_atteste(),
        "verdict prouvé, attribué"
    );
    assert!(
        !qs[0].qualite_attestee(),
        "sans cycle confirmé, pas la qualité"
    );
    assert_eq!(
        qs[1].decision_preuve,
        Fondement::Propose,
        "verdict d'une autre paire"
    );
    assert_eq!(qs[2].decision_preuve, Fondement::Propose, "Done non prouvé");
}
