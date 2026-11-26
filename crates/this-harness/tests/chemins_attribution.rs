//! **Arbitrage des chemins d'attribution — témoins discriminants.**
//!
//! Trois chemins rendent une décision, et un quatrième la construit hors du cycle.
//! L'identité d'attribution doit y dire la MÊME vérité : *aucune connaissance
//! constituée ⇒ aucune attribution*. Les égalités ci-dessous portent sur
//! `Decision::class_key()` — l'accesseur d'ATTRIBUTION — et non sur la clé de
//! LECTURE des bras, qui est une autre grandeur.
//!
//! | chemin | ce qui était rendu avant | ce qui est exigé |
//! |---|---|---|
//! | servi | `None` (déjà juste) | `None` |
//! | consultatif (`honored = false`) | `Some("repr.unknown")` | `None` |
//! | dépassé (`RouteWhy::Superseded`) | `Some("repr.unknown")` | `None` |
//! | `decide()` hors cycle, `class: None` | `Some("chat.general")` | `None` |
//! | `decide()` hors cycle, classe déclarée | `Some(classe)` | `Some(classe)` |
//!
//! `from_chat` produit TOUJOURS `Chat(General)` : `signature.arm_key()` vaut donc la
//! constante `chat.general` pour tout tour de conversation. La replier sur une
//! identité d'attribution reviendrait à faire apprendre toutes les conversations
//! dans une seule classe qui n'a jamais été constituée.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use async_trait::async_trait;
use this_harness::cognition::{
    CLASSE_INCONNUE, Classification, LearnedClass, TaskRepr, Uncertainty,
};
use this_harness::routing::{
    ArmStats, Candidate, Capabilities, CostBasis, DecideRequest, Decision, Learning, MemoryPool,
    PoolEntry, PoolSource, PriorHints, RouteWhy, RouterSpec, RoutingSettings, SequenceSeeds,
    TurnInput, TurnRouter, decide,
};

fn run<F: std::future::Future<Output = T>, T>(f: F) -> T {
    futures::executor::block_on(f)
}

fn cand(p: &str, m: &str) -> Candidate {
    Candidate {
        cost_basis: CostBasis::Subscription,
        healthy: Some(true),
        ..Candidate::new(
            p,
            m,
            Capabilities {
                tools: true,
                images: false,
                reasoning: false,
                context_window: Some(200_000),
            },
        )
    }
}

fn reglages() -> RoutingSettings {
    RoutingSettings {
        exploration_epsilon: 0.0,
        ..RoutingSettings::default()
    }
}

fn tour(honored: bool) -> TurnInput<'static> {
    TurnInput {
        text: "bonjour",
        has_images: false,
        hints: Default::default(),
        honored,
    }
}

/// Un apprenant qui ne constitue RIEN : la représentation existe, mais aucune
/// connaissance n'est constituée (`class: None`, pas de formation enregistrée).
struct SansConnaissance;

#[async_trait(?Send)]
impl Learning for SansConnaissance {
    async fn classify(&self, _repr: &TaskRepr) -> Classification {
        Classification::inconnue()
    }
}

/// Un apprenant qui CONSTITUE une identité : le contrôle positif.
struct AvecConnaissance;

#[async_trait(?Send)]
impl Learning for AvecConnaissance {
    async fn classify(&self, _repr: &TaskRepr) -> Classification {
        Classification {
            class: Some(LearnedClass("repr.K1".to_string())),
            formation: None,
            uncertainty: Uncertainty::Established(1.0),
            nearest: Some(LearnedClass("repr.K1".to_string())),
            similarity: Some(1.0),
        }
    }
}

fn routeur(learning: Rc<dyn Learning>, pool: Rc<dyn PoolSource>) -> TurnRouter {
    TurnRouter::new(
        RouterSpec::new(
            pool,
            Rc::new(SequenceSeeds::from(7)),
            "a".to_string(),
            "m1".to_string(),
        )
        .learning(learning)
        .auto()
        .settings(reglages()),
    )
}

// ── 1. Branche servie : le contrôle positif qui existait déjà ──────────────

#[test]
fn servi_sans_connaissance_n_attribue_rien() {
    let pool = Rc::new(MemoryPool::new(vec![cand("a", "m1"), cand("b", "m2")]));
    let routeur = routeur(Rc::new(SansConnaissance), pool);
    let d = run(routeur.route(tour(true))).decision.expect("décision");
    assert!(d.used.is_some(), "un tour servi a une paire en vigueur");
    assert_eq!(
        d.cognitive_class, None,
        "branche servie : aucune connaissance constituée"
    );
    assert_eq!(d.class_key(), None);
}

// ── 2. Branche consultative ────────────────────────────────────────────────

#[test]
fn consultatif_sans_connaissance_n_attribue_rien() {
    let pool = Rc::new(MemoryPool::new(vec![cand("a", "m1"), cand("b", "m2")]));
    let routeur = routeur(Rc::new(SansConnaissance), pool);
    let routed = run(routeur.route(tour(false)));
    let d = routed.decision.expect("une décision de conseil est rendue");
    assert!(!d.applied, "consultatif : rien n'est appliqué");
    assert_eq!(d.used, None, "consultatif : aucune paire n'a servi");
    assert_eq!(
        d.cognitive_class, None,
        "branche consultative : la clé de lecture {CLASSE_INCONNUE:?} n'est PAS une identité"
    );
    assert_eq!(d.class_key(), None);
}

// ── 3. Branche dépassée : la personne a réglé pendant l'attente ────────────

/// Un pool qui, à sa PREMIÈRE lecture, fait changer un réglage : c'est
/// exactement ce que fait une personne qui touche le menu pendant que la
/// décision est en vol. `route` voit alors `state.generation` bouger et rend la
/// décision « dépassée ».
struct PoolQuiRegle {
    router: RefCell<Option<Rc<TurnRouter>>>,
    deja: Cell<bool>,
}

#[async_trait(?Send)]
impl PoolSource for PoolQuiRegle {
    async fn pool(&self) -> Vec<Candidate> {
        if !self.deja.replace(true)
            && let Some(r) = self.router.borrow().as_ref()
        {
            // Un réglage qui a abouti : il incrémente `generation`.
            r.set_auto_models(Vec::<PoolEntry>::new());
        }
        vec![cand("a", "m1"), cand("b", "m2")]
    }
}

#[test]
fn depasse_sans_connaissance_n_attribue_rien() {
    let pool = Rc::new(PoolQuiRegle {
        router: RefCell::new(None),
        deja: Cell::new(false),
    });
    let routeur = Rc::new(routeur(Rc::new(SansConnaissance), pool.clone()));
    *pool.router.borrow_mut() = Some(Rc::clone(&routeur));

    let routed = run(routeur.route(tour(true)));
    assert_eq!(
        routed.why,
        RouteWhy::Superseded,
        "le témoin doit VRAIMENT atteindre la branche dépassée"
    );
    let d = routed.decision.expect("une décision est rendue");
    assert!(!d.applied, "dépassée : rien n'est appliqué");
    assert_eq!(
        d.cognitive_class, None,
        "branche dépassée : aucune connaissance constituée ⇒ aucune attribution"
    );
    assert_eq!(d.class_key(), None);
}

// ── 4. Contrôle positif : une connaissance constituée EST attribuée ────────

#[test]
fn servi_avec_connaissance_attribue_la_classe() {
    let pool = Rc::new(MemoryPool::new(vec![cand("a", "m1"), cand("b", "m2")]));
    let routeur = routeur(Rc::new(AvecConnaissance), pool);
    let d = run(routeur.route(tour(true))).decision.expect("décision");
    assert_eq!(d.cognitive_class.as_deref(), Some("repr.K1"));
    assert_eq!(d.class_key().as_deref(), Some("repr.K1"));
}

// ── 5. `decide()` HORS cycle ───────────────────────────────────────────────

fn demande(
    signature: this_harness::routing::TurnSignature,
    class: Option<String>,
) -> DecideRequest {
    let mut req = DecideRequest::new(
        signature,
        reglages(),
        vec![cand("a", "m1"), cand("b", "m2")],
    );
    req.class = class;
    req
}

fn signature() -> this_harness::routing::TurnSignature {
    this_harness::routing::TurnSignature::from_chat("bonjour", false, Default::default())
}

#[test]
fn decide_hors_cycle_sans_classe_declaree_n_attribue_rien() {
    let req = demande(signature(), None);
    let d: Decision = decide(42, &req, &Vec::<ArmStats>::new(), &PriorHints::new());
    // La clé de LECTURE a bien servi, et c'est la métadonnée de compatibilité.
    assert_eq!(req.class_key(), signature().arm_key());
    // L'identité d'ATTRIBUTION, elle, n'existe pas : l'appelant n'en a déclaré aucune.
    assert_eq!(
        d.cognitive_class,
        None,
        "hors cycle, sans classe déclarée : aucune attribution (jamais {:?})",
        signature().arm_key()
    );
    assert_eq!(d.class_key(), None);
}

#[test]
fn decide_hors_cycle_avec_classe_declaree_l_attribue() {
    let req = demande(signature(), Some("repr.K7".to_string()));
    let d: Decision = decide(43, &req, &Vec::<ArmStats>::new(), &PriorHints::new());
    assert_eq!(d.class_key().as_deref(), Some("repr.K7"));
}

#[test]
fn la_sentinelle_n_est_jamais_une_identite_meme_declaree() {
    // Un hôte qui recopierait la clé neutre du routeur dans `class` ne doit pas
    // pouvoir fabriquer une identité avec le nom de l'ABSENCE de connaissance.
    let req = demande(signature(), Some(CLASSE_INCONNUE.to_string()));
    let d: Decision = decide(44, &req, &Vec::<ArmStats>::new(), &PriorHints::new());
    assert_eq!(
        d.class_key(),
        None,
        "{CLASSE_INCONNUE:?} nomme l'absence de connaissance, pas une classe"
    );
}
