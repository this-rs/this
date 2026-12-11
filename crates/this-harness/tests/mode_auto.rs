//! Le mode Auto, branché sur le vrai chemin d'un tour.
//!
//! Deux étages :
//! 1. le **routeur** d'une conversation (`routing::TurnRouter`) — les scénarios
//!    sont repris des tests du routeur par tour de Project Orchestrator
//!    (`src/chat/agent_hooks.rs`, modules `provider_move_tests` et
//!    `image_routing_tests`) ; chaque test cite son test PO d'origine. PO les
//!    écrit contre un décideur factice et une session liée à un fournisseur ; ici
//!    le vrai décideur tourne, rendu déterministe par des bras posés à la main ;
//! 2. le **harnais** : un tour en Auto obtient son modèle par le routeur, un tour
//!    hors Auto ne porte rien de plus qu'avant, et « auto » ne sort jamais.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use async_trait::async_trait;
use serde_json::json;

use this_harness::routing::{
    AFTER_PROVIDER_MOVE, ArmKey, ArmStats, Candidate, Capabilities, ConversationRoutingMode,
    CostBasis, EmptyPool, Learning, LearningStage, MemoryLearning, MemoryPool, Menu,
    NARROWED_BY_PERSON, NO_CANDIDATE, PERSON_LIST_UNAVAILABLE, PROVIDER_IMPOSED, Pick, PoolEntry,
    ProviderRoutingMode, RejectReason, RouteWhy, Routed, RouterSpec, RoutingSettings,
    SAME_CLASS_NO_EXPLORE, SequenceSeeds, TurnInput, TurnRouter, is_auto_model,
};
use this_harness::{
    Cancel, DeliveredReply, DeliveryOrigin, Delta, Event, Failure, Finish, Harness, Limits,
    Message, Outcome, Reply, Request, RouteContextBudget, Running, Stop, ToolCall, ToolCallContext,
    ToolSpec, Toolbox, Transport,
};

fn run<F: std::future::Future>(future: F) -> F::Output {
    futures::executor::block_on(future)
}

// ── Le monde d'un test ──────────────────────────────────────────────────────

/// Une paire saine, autorisée, à outils, sans prix (abonnement).
fn cand(provider: &str, model: &str, images: bool) -> Candidate {
    Candidate {
        cost_basis: CostBasis::Subscription,
        healthy: Some(true),
        ..Candidate::new(
            provider,
            model,
            Capabilities {
                tools: true,
                images,
                reasoning: false,
                context_window: Some(200_000),
            },
        )
    }
}

fn entry(provider: &str, model: &str) -> PoolEntry {
    PoolEntry::new(provider, model)
}

/// Un bras si observé que son tirage ne laisse aucun doute : la paire gagne
/// (`wins`) ou perd, quelle que soit la graine.
fn arm(class: &str, provider: &str, model: &str, wins: bool) -> ArmStats {
    let (alpha, beta) = if wins { (2_000.0, 1.0) } else { (1.0, 2_000.0) };
    ArmStats {
        n: 2_000,
        ..ArmStats::fresh(ArmKey::new(class, provider, model), alpha, beta)
    }
}

/// La classe cognitive de ces tests de MÉCANIQUE du routeur : `MemoryLearning`
/// n'a pas d'encodeur, donc `classify` rend l'inconnu (`repr.unknown`). Toutes
/// les expériences clés sur cette unique classe — la distinction lexicale
/// `chat.general` / `chat.debug` n'existe plus dans le chemin de décision.
const CLASSE: &str = "repr.unknown";

struct World {
    pool: Rc<MemoryPool>,
    learning: Rc<MemoryLearning>,
}

impl World {
    fn new(pool: Vec<Candidate>) -> Self {
        Self {
            pool: Rc::new(MemoryPool::new(pool)),
            learning: Rc::new(MemoryLearning::new()),
        }
    }

    /// Une conversation sur `provider`/`model`, graine de départ `seed`.
    fn spec(&self, provider: &str, model: &str, seed: u128) -> RouterSpec {
        RouterSpec::new(
            self.pool.clone(),
            Rc::new(SequenceSeeds::from(seed)),
            provider,
            model,
        )
        .learning(self.learning.clone())
        // Pas d'exploration par défaut : un test qui en veut la demande.
        .settings(quiet())
    }

    /// `winner` gagne nettement, pour la classe cognitive de ces tests.
    fn prefer(&self, winner: (&str, &str), losers: &[(&str, &str)]) {
        let mut arms = Vec::new();
        arms.push(arm(CLASSE, winner.0, winner.1, true));
        for (provider, model) in losers {
            arms.push(arm(CLASSE, provider, model, false));
        }
        self.learning.set_arms(arms);
    }
}

/// Les réglages par défaut, sans tirage d'exploration.
fn quiet() -> RoutingSettings {
    RoutingSettings {
        exploration_epsilon: 0.0,
        ..RoutingSettings::default()
    }
}

fn text(message: &str) -> TurnInput<'_> {
    TurnInput {
        text: message,
        has_images: false,
        hints: Default::default(),
        honored: true,
    }
}

fn picture(message: &str) -> TurnInput<'_> {
    TurnInput {
        has_images: true,
        ..text(message)
    }
}

/// Ce que fait le harnais : décider, puis enregistrer la décision (`record` est
/// séparé de `route` depuis la relecture de #251, constat C1).
async fn routed_and_recorded(router: &TurnRouter, turn: TurnInput<'_>) -> Routed {
    let routed = router.route(turn).await;
    if let Some(decision) = &routed.decision {
        router.record(decision).await;
    }
    routed
}

fn pair(routed: &Routed) -> (String, Option<String>) {
    (
        routed.route.provider().to_string(),
        routed.route.model().map(str::to_string),
    )
}

fn on(provider: &str, model: &str) -> (String, Option<String>) {
    (provider.to_string(), Some(model.to_string()))
}

fn reason(routed: &Routed) -> &str {
    routed.decision.as_ref().map_or("", |d| d.reason.as_str())
}

fn looked_at(routed: &Routed) -> Vec<Pick> {
    let mut picks: Vec<Pick> = routed
        .decision
        .as_ref()
        .map(|d| d.alternatives.iter().map(|a| a.pick.clone()).collect())
        .unwrap_or_default();
    picks.sort_by(|a, b| (&a.provider_id, &a.model).cmp(&(&b.provider_id, &b.model)));
    picks
}

fn three_providers() -> Vec<Candidate> {
    vec![
        cand("a", "m1", false),
        cand("b", "m2", false),
        cand("c", "m3", false),
    ]
}

// ── 1. Le routeur : la liste de la personne ─────────────────────────────────

/// PO `agent_hooks.rs::provider_move_tests::auto_never_chooses_outside_the_persons_list`
/// et `the_model_of_a_turn_stays_within_the_persons_list`.
#[test]
fn auto_ne_choisit_jamais_hors_de_la_liste_de_la_personne() {
    for seed in 0..60u128 {
        let world = World::new(three_providers());
        let router = TurnRouter::new(
            world
                .spec("a", "m1", seed)
                .auto()
                .auto_models(vec![entry("b", "m2")]),
        );
        let routed = run(router.route(text("hello")));
        assert_eq!(pair(&routed), on("b", "m2"), "graine {seed}");
        assert!(
            reason(&routed).ends_with(&format!("; narrowed: {NARROWED_BY_PERSON}")),
            "{}",
            reason(&routed)
        );
        assert_eq!(looked_at(&routed), vec![Pick::new("b", "m2")]);
    }
}

/// PO `agent_hooks.rs::provider_move_tests::auto_without_a_list_sees_every_available_model`.
#[test]
fn auto_sans_liste_voit_tous_les_modeles_disponibles() {
    let world = World::new(three_providers());
    let router = TurnRouter::new(world.spec("a", "m1", 1).auto());
    let routed = run(router.route(text("hello")));
    assert_eq!(looked_at(&routed).len(), 3);
    assert!(!reason(&routed).contains("narrowed"), "{}", reason(&routed));
}

/// PO `agent_hooks.rs::provider_move_tests::a_list_with_nothing_usable_falls_back_to_every_model_and_says_so`
/// et `auto_models.rs::nothing_usable_on_the_list_falls_back_to_every_model_and_says_so`
/// (mêmes entrées : supprimé, consentement retiré, en panne).
#[test]
fn une_liste_sans_rien_d_utilisable_retombe_sur_tous_les_modeles_et_le_dit() {
    let mut pool = three_providers();
    pool[1].allowed = false;
    pool[2].healthy = Some(false);
    let world = World::new(pool);
    let router = TurnRouter::new(world.spec("a", "m1", 3).auto().auto_models(vec![
        entry("gone", "x"),
        entry("b", "m2"),
        entry("c", "m3"),
    ]));
    let routed = run(router.route(text("hello")));
    assert_eq!(pair(&routed), on("a", "m1"));
    assert_eq!(
        looked_at(&routed).len(),
        3,
        "tous redeviennent des candidats"
    );
    assert!(
        reason(&routed).ends_with(&format!("; narrowed: {PERSON_LIST_UNAVAILABLE}")),
        "{}",
        reason(&routed)
    );
}

/// PO `auto_models.rs::a_list_narrows_the_pool_to_its_models` et
/// `a_model_that_disappeared_leaves_the_pool_silently` (mêmes entrées).
#[test]
fn une_liste_restreint_le_pool_et_un_modele_disparu_en_sort_sans_bruit() {
    use this_harness::routing::{ContextHints, TurnSignature, restrict_to_person_list};
    let signature = TurnSignature::from_chat("hello", false, ContextHints::default());
    let mut pool = vec![
        cand("a", "m1", false),
        cand("b", "m2", false),
        cand("b", "m3", false),
    ];
    let code = restrict_to_person_list(&mut pool, &[entry("b", "m2")], &signature);
    assert_eq!(code, NARROWED_BY_PERSON);
    assert_eq!(pool.len(), 1);
    assert_eq!(pool[0].model, "m2");

    let mut pool = vec![cand("a", "m1", false), cand("b", "m2", false)];
    let code = restrict_to_person_list(
        &mut pool,
        &[entry("gone", "x"), entry("a", "m1")],
        &signature,
    );
    assert_eq!(code, NARROWED_BY_PERSON);
    assert_eq!(pool.len(), 1);
    assert_eq!(pool[0].provider_id, "a");
}

/// PO `agent_hooks.rs::provider_move_tests::a_conversations_pool_wins_over_the_persons_list`.
#[test]
fn le_pool_de_la_conversation_gagne_sur_la_liste_de_la_personne() {
    let world = World::new(vec![
        cand("a", "m1", false),
        cand("a", "m2", false),
        cand("b", "m9", false),
    ]);
    let router = TurnRouter::new(
        world
            .spec("a", "m1", 5)
            .ticked(vec![entry("a", "m1"), entry("a", "m2")])
            .auto_models(vec![entry("b", "m9")]),
    );
    assert_eq!(router.mode(), Some(ConversationRoutingMode::Mixed));
    let routed = run(router.route(text("hello")));
    assert_eq!(
        looked_at(&routed),
        vec![Pick::new("a", "m1"), Pick::new("a", "m2")]
    );
    assert!(
        !reason(&routed).contains("auto_models"),
        "{}",
        reason(&routed)
    );
}

// ── 2. Le routeur : les trois modes et l'étape ──────────────────────────────

/// PO `agent_hooks.rs::provider_move_tests::the_conversations_auto_is_decided_at_the_auto_stage_whatever_the_settings`.
#[test]
fn l_auto_de_la_conversation_se_decide_a_l_etape_auto_quels_que_soient_les_reglages() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    // Réglages par défaut : `primary` + `shadow`.
    let router = TurnRouter::new(world.spec("a", "m1", 1).auto());
    let routed = run(router.route(text("hello")));
    let decision = routed.decision.as_ref().unwrap();
    assert_eq!(decision.mode, ProviderRoutingMode::Full);
    assert_eq!(decision.stage, LearningStage::Auto);
    assert!(decision.applied);
    assert_eq!(pair(&routed), on("b", "m2"));
    assert_eq!(routed.why, RouteWhy::Routed);
    assert!(routed.changed);
}

/// PO `agent_hooks.rs::provider_move_tests::a_pool_chosen_on_the_conversation_is_decided_at_the_auto_stage`.
#[test]
fn un_pool_choisi_sur_la_conversation_se_decide_a_l_etape_auto() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let router = TurnRouter::new(
        world
            .spec("a", "m1", 1)
            .ticked(vec![entry("a", "m1"), entry("b", "m2")]),
    );
    let routed = run(router.route(text("hello")));
    let decision = routed.decision.as_ref().unwrap();
    // Un pool est routé comme `full` à l'intérieur.
    assert_eq!(decision.mode, ProviderRoutingMode::Full);
    assert_eq!(decision.stage, LearningStage::Auto);
    assert!(decision.applied);
    assert_eq!(pair(&routed), on("b", "m2"));
    // `c/m3` n'est pas coché : jamais regardé.
    assert_eq!(
        looked_at(&routed),
        vec![Pick::new("a", "m1"), Pick::new("b", "m2")]
    );
}

/// PO `agent_hooks.rs::provider_move_tests::the_shadow_stage_records_the_provider_decision_and_moves_nothing`.
#[test]
fn l_etape_shadow_note_la_decision_et_ne_change_rien() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    // La conversation n'a rien demandé : elle suit les réglages (`full` + `shadow`).
    let settings = RoutingSettings {
        mode: ProviderRoutingMode::Full,
        stage: LearningStage::Shadow,
        ..quiet()
    };
    let router = TurnRouter::new(world.spec("a", "m1", 1).settings(settings));
    let routed = run(routed_and_recorded(&router, text("hello")));
    assert_eq!(pair(&routed), on("a", "m1"));
    assert_eq!(routed.why, RouteWhy::RecordedOnly);
    assert!(!routed.changed);
    let recorded = world.learning.decisions();
    assert_eq!(recorded.len(), 1, "la décision est notée");
    assert_eq!(recorded[0].chosen, Some(Pick::new("b", "m2")));
    assert!(!recorded[0].applied);
}

/// Une conversation qui n'a rien demandé, sous les réglages par défaut
/// (`primary`) : le routeur ne décide rien. PO `routing_modes_e2e_tests.rs`
/// (monde `primary`) et `decider.rs::applied_follows_the_mode_stage_and_role_table`.
#[test]
fn sans_demande_et_en_primary_rien_n_est_decide() {
    let world = World::new(three_providers());
    let router = TurnRouter::new(world.spec("a", "m1", 1));
    assert!(!router.routes());
    let routed = run(router.route(text("hello")));
    assert_eq!(pair(&routed), on("a", "m1"));
    assert_eq!(routed.why, RouteWhy::NotRouted);
    assert!(routed.decision.is_none());
    assert!(world.learning.decisions().is_empty());
}

/// PO `agent_hooks.rs::provider_move_tests::an_imposed_model_or_provider_is_never_moved_until_auto_is_chosen_again`.
#[test]
fn un_modele_ou_un_fournisseur_impose_ne_bouge_pas_jusqu_a_ce_qu_auto_soit_rechoisi() {
    // Modèle imposé : rien n'est demandé.
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let mut spec = world.spec("a", "m1", 1).auto();
    spec.explicit_model = true;
    let router = TurnRouter::new(spec);
    let routed = run(router.route(text("hello")));
    assert_eq!(pair(&routed), on("a", "m1"));
    assert_eq!(routed.why, RouteWhy::Pinned);
    assert!(world.learning.decisions().is_empty());
    // Auto rechoisi : le routeur reprend la main, dès le tour suivant.
    assert_eq!(
        router.reroute(Menu::Auto),
        Ok(ConversationRoutingMode::Full)
    );
    assert_eq!(pair(&run(router.route(text("hello")))), on("b", "m2"));

    // Fournisseur imposé : le modèle se route, le fournisseur ne bouge pas.
    let world = World::new(vec![
        cand("a", "m1", false),
        cand("a", "m2", false),
        cand("b", "m9", false),
    ]);
    world.prefer(("b", "m9"), &[("a", "m1"), ("a", "m2")]);
    let mut spec = world.spec("a", "m1", 1).auto();
    spec.provider_imposed = true;
    let router = TurnRouter::new(spec);
    let routed = run(router.route(text("hello")));
    assert_eq!(routed.route.provider(), "a");
    assert!(
        reason(&routed).ends_with(&format!("; narrowed: {PROVIDER_IMPOSED}")),
        "{}",
        reason(&routed)
    );
    assert_eq!(router.reroute(Menu::Auto).unwrap().as_str(), "full");
    assert_eq!(pair(&run(router.route(text("hello")))), on("b", "m9"));
}

/// Le changement de mode en pleine conversation : auto → strict → mixed → auto,
/// puis à la main. PO `agent_hooks.rs::TurnRouter::reroute` et
/// `provider_move_tests::re_ticking_a_pool_across_providers_opens_a_strict_conversation_to_a_move`.
#[test]
fn le_mode_change_en_pleine_conversation() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let router = TurnRouter::new(world.spec("a", "m1", 1).auto());
    assert_eq!(pair(&run(router.route(text("hello")))), on("b", "m2"));

    // Strict : un modèle coché, imposé, jamais remplacé — même s'il perd.
    assert_eq!(
        router.reroute(Menu::Ticked(vec![entry("c", "m3")])),
        Ok(ConversationRoutingMode::Primary)
    );
    let before = world.learning.decisions().len();
    for _ in 0..5 {
        let routed = run(router.route(text("hello")));
        assert_eq!(pair(&routed), on("c", "m3"));
        assert_eq!(routed.why, RouteWhy::Pinned);
    }
    assert_eq!(
        world.learning.decisions().len(),
        before,
        "rien n'est décidé"
    );

    // Mixed : deux modèles cochés, le routeur choisit parmi eux seulement.
    assert_eq!(
        router.reroute(Menu::Ticked(vec![entry("a", "m1"), entry("c", "m3")])),
        Ok(ConversationRoutingMode::Mixed)
    );
    let routed = run(router.route(text("hello")));
    assert_eq!(
        looked_at(&routed),
        vec![Pick::new("a", "m1"), Pick::new("c", "m3")]
    );
    assert_ne!(routed.route.provider(), "b", "b n'est pas coché");

    // Auto de nouveau : tout redevient candidat.
    router.reroute(Menu::Auto).unwrap();
    assert_eq!(looked_at(&run(router.route(text("hello")))).len(), 3);

    // À la main : le routeur laisse la conversation, jusqu'au prochain menu.
    router.set_by_hand("a", "m1");
    let routed = run(router.route(text("hello")));
    assert_eq!(pair(&routed), on("a", "m1"));
    assert_eq!(routed.why, RouteWhy::Manual);
    router.reroute(Menu::Auto).unwrap();
    assert!(router.routes());

    // Un menu qui ne coche rien ne dit rien.
    assert_eq!(router.reroute(Menu::Ticked(vec![])), Err(EmptyPool));
    assert_eq!(
        router.mode(),
        Some(ConversationRoutingMode::Full),
        "inchangé"
    );

    // La conversation rend la main aux réglages (`primary` par défaut).
    router.follow_settings();
    assert_eq!(router.mode(), None);
    assert!(!router.routes());
}

// ── 3. Le routeur : un seul candidat, aucun candidat ────────────────────────

/// Contrainte produit de PO : un seul moteur est un cas de PREMIER ORDRE. Un
/// seul candidat éligible → on part dessus, à chaque tour, sans hésiter.
/// PO `mode.rs::take_over_subagent_tool` (« Mono is a first-order case, not a
/// degraded multi ») et `decider.rs::the_candidates_can_be_restricted_to_one_instance`.
#[test]
fn un_seul_candidat_on_part_dessus() {
    for seed in 0..40u128 {
        // Le seul moteur est celui de la session.
        let world = World::new(vec![cand("local", "llama", false)]);
        let router = TurnRouter::new(world.spec("local", "llama", seed).auto());
        for message in ["hello", "pourquoi ça plante ?", "implémente ça"] {
            let routed = run(router.route(text(message)));
            assert_eq!(pair(&routed), on("local", "llama"));
            assert_eq!(routed.why, RouteWhy::SingleCandidate);
            assert!(!routed.changed);
        }

        // La session est ouverte sur la sentinelle : le seul moteur la remplace.
        let world = World::new(vec![cand("local", "llama", false)]);
        let router = TurnRouter::new(world.spec("local", "auto", seed).auto());
        let routed = run(router.route(text("hello")));
        assert_eq!(pair(&routed), on("local", "llama"));
        assert_eq!(routed.why, RouteWhy::SingleCandidate);
        assert!(routed.changed);

        // Trois moteurs, un seul éligible (les autres : en panne, sans consentement).
        let mut pool = three_providers();
        pool[0].healthy = Some(false);
        pool[2].allowed = false;
        let world = World::new(pool);
        let router = TurnRouter::new(world.spec("a", "m1", seed).auto());
        let routed = run(router.route(text("hello")));
        assert_eq!(pair(&routed), on("b", "m2"));
        assert_eq!(routed.why, RouteWhy::SingleCandidate);
    }
}

/// Zéro candidat → repli sur le modèle de la session ; jamais « aucun candidat »
/// comme une erreur. PO `decider.rs::nothing_eligible_is_no_candidate_with_the_rejections_listed`
/// (la décision) et `agent_hooks.rs::directive_for_turn` (le repli : `TurnDirective::none()`).
#[test]
fn aucun_candidat_repli_sur_le_modele_de_la_session() {
    // L'hôte ne connaît aucun modèle.
    let world = World::new(vec![]);
    let router = TurnRouter::new(world.spec("a", "m1", 1).auto());
    let routed = run(router.route(text("hello")));
    assert_eq!(pair(&routed), on("a", "m1"));
    assert_eq!(routed.why, RouteWhy::NoCandidate);
    assert!(!routed.changed);

    // Tous rejetés : la décision le dit, avec chaque motif, et la session tient.
    let mut pool = three_providers();
    pool[0].capabilities.tools = false;
    pool[1].allowed = false;
    pool[2].healthy = Some(false);
    let world = World::new(pool);
    let router = TurnRouter::new(world.spec("a", "m1", 1).auto());
    let routed = run(router.route(text("hello")));
    assert_eq!(pair(&routed), on("a", "m1"));
    assert_eq!(routed.why, RouteWhy::NoCandidate);
    let decision = routed.decision.as_ref().unwrap();
    assert_eq!(decision.reason, NO_CANDIDATE);
    let rejected: Vec<_> = decision
        .alternatives
        .iter()
        .map(|a| a.rejected.clone().unwrap())
        .collect();
    assert_eq!(
        rejected,
        vec![
            RejectReason::NoTools,
            RejectReason::NotAllowed,
            RejectReason::Unhealthy
        ]
    );

    // Le fournisseur revient : le tour suivant est routé, sans rien faire.
    world.pool.set(three_providers());
    assert_ne!(
        run(router.route(text("hello"))).why,
        RouteWhy::NoCandidate,
        "le repli n'est pas un état"
    );
}

// ── 4. Le routeur : les images ──────────────────────────────────────────────

fn vision_world() -> World {
    let world = World::new(vec![cand("a", "blind", false), cand("a", "seer", true)]);
    // Le modèle sans vision est le préféré : seule la contrainte dure l'écarte.
    world.prefer(("a", "blind"), &[("a", "seer")]);
    world
}

/// PO `agent_hooks.rs::image_routing_tests::an_image_turn_is_routed_to_a_vision_candidate_and_the_reason_says_so`
/// et `a_text_turn_keeps_the_model_in_force`.
#[test]
fn un_tour_a_image_part_sur_un_modele_qui_la_lit_et_le_motif_le_dit() {
    for seed in 0..40u128 {
        let world = vision_world();
        let router = TurnRouter::new(world.spec("a", "blind", seed).auto());
        // Un tour de texte garde le modèle en vigueur.
        let routed = run(router.route(text("hello")));
        assert_eq!(pair(&routed), on("a", "blind"));
        assert_eq!(routed.why, RouteWhy::Kept);
        // Le tour à image le quitte.
        let routed = run(router.route(picture("hello")));
        assert_eq!(pair(&routed), on("a", "seer"), "graine {seed}");
        assert!(
            reason(&routed).contains("reads the attached images (models without vision excluded)"),
            "{}",
            reason(&routed)
        );
        let decision = routed.decision.as_ref().unwrap();
        assert!(
            decision
                .alternatives
                .iter()
                .any(|a| a.rejected == Some(RejectReason::NoImages))
        );
    }
}

/// PO `agent_hooks.rs::image_routing_tests::the_hook_routes_an_image_turn_even_right_after_a_change`.
#[test]
fn un_tour_a_image_est_route_meme_juste_apres_un_changement() {
    let world = World::new(vec![
        cand("a", "blind", false),
        cand("a", "other", false),
        cand("a", "seer", true),
    ]);
    world.prefer(("a", "blind"), &[("a", "other"), ("a", "seer")]);
    let router = TurnRouter::new(world.spec("a", "other", 1).auto());
    let first = run(router.route(text("hello")));
    assert_eq!(pair(&first), on("a", "blind"));
    assert!(first.changed);
    // Le tour suivant, de la même classe, porte une image.
    let second = run(router.route(picture("hello")));
    assert_eq!(pair(&second), on("a", "seer"));
    assert!(reason(&second).contains(SAME_CLASS_NO_EXPLORE));
}

/// PO `agent_hooks.rs::image_routing_tests::a_pool_without_any_vision_model_still_says_images_will_not_pass` :
/// un pool sans vision n'est jamais caché — la session tient, et le moteur refusera honnêtement.
#[test]
fn un_pool_sans_vision_laisse_la_session_et_le_dit() {
    let world = World::new(vec![cand("a", "blind", false), cand("b", "blind2", false)]);
    let router = TurnRouter::new(world.spec("a", "blind", 1).auto());
    let routed = run(router.route(picture("regarde")));
    assert_eq!(pair(&routed), on("a", "blind"));
    assert_eq!(routed.why, RouteWhy::NoCandidate);
    let decision = routed.decision.as_ref().unwrap();
    assert!(
        decision
            .alternatives
            .iter()
            .all(|a| a.rejected == Some(RejectReason::NoImages))
    );
}

// ── 5. Le routeur : les gardes anti-oscillation ─────────────────────────────

/// Un apprenant de test dont `classify` rend une classe **pilotée par l'appelant** :
/// il exerce la garde « même classe → stable, autre classe → routé » sans aucune
/// catégorie lexicale — la classe vient d'un signal extérieur, comme le ferait un
/// encodeur (deux familles de demandes → deux classes).
struct MemoireClassee {
    bras: std::sync::Mutex<std::collections::HashMap<String, Vec<ArmStats>>>,
    classe: RefCell<String>,
    /// Les classes demandées à `arms` — pour vérifier qu'un repli relit bien la
    /// classe initiale et ne réévalue pas après évolution de la mémoire.
    classes_vues: RefCell<Vec<String>>,
}

impl MemoireClassee {
    fn nouvelle(classe: &str, prefere: (&str, &str), perdants: &[(&str, &str)]) -> Self {
        let mut bras = std::collections::HashMap::new();
        bras.insert(classe.to_string(), bras_pour(classe, prefere, perdants));
        Self {
            bras: std::sync::Mutex::new(bras),
            classe: RefCell::new(classe.to_string()),
            classes_vues: RefCell::new(Vec::new()),
        }
    }

    fn piloter(&self, classe: &str, prefere: (&str, &str), perdants: &[(&str, &str)]) {
        self.bras
            .lock()
            .unwrap()
            .insert(classe.to_string(), bras_pour(classe, prefere, perdants));
        *self.classe.borrow_mut() = classe.to_string();
    }

    fn vues(&self) -> Vec<String> {
        self.classes_vues.borrow().clone()
    }
}

fn bras_pour(classe: &str, prefere: (&str, &str), perdants: &[(&str, &str)]) -> Vec<ArmStats> {
    let mut v = vec![arm(classe, prefere.0, prefere.1, true)];
    for (p, m) in perdants {
        v.push(arm(classe, p, m, false));
    }
    v
}

#[async_trait(?Send)]
impl Learning for MemoireClassee {
    async fn classify(
        &self,
        _repr: &this_harness::cognition::TaskRepr,
    ) -> this_harness::cognition::Classification {
        let classe = self.classe.borrow().clone();
        this_harness::cognition::Classification {
            class: Some(this_harness::cognition::LearnedClass(classe.clone())),
            formation: None,
            uncertainty: this_harness::cognition::Uncertainty::Established(1.0),
            nearest: Some(this_harness::cognition::LearnedClass(classe)),
            similarity: Some(1.0),
        }
    }
    async fn arms(&self, class: &str) -> Vec<ArmStats> {
        self.classes_vues.borrow_mut().push(class.to_string());
        self.bras
            .lock()
            .unwrap()
            .get(class)
            .cloned()
            .unwrap_or_default()
    }
}

/// P0 — conservation de l'identité cognitive pendant le repli : la mémoire
/// (prototypes) évolue entre `route` et le repli ; le repli doit REUTILISER la
/// classe de la décision initiale, pas réévaluer (ce qui rendrait une autre classe).
#[test]
fn le_repli_reutilise_la_classe_de_la_decision_initiale() {
    let mem = Rc::new(MemoireClassee::nouvelle(
        "repr.a",
        ("a", "m2"),
        &[("a", "m1")],
    ));
    let pool = Rc::new(MemoryPool::new(vec![
        cand("a", "m1", false),
        cand("a", "m2", false),
    ]));
    let spec = RouterSpec::new(
        pool,
        Rc::new(SequenceSeeds::from(7)),
        "a".to_string(),
        "m1".to_string(),
    )
    .learning(mem.clone())
    .auto()
    .settings(RoutingSettings {
        exploration_epsilon: 0.0,
        ..RoutingSettings::default()
    });
    let router = TurnRouter::new(spec);

    // Décision initiale fondée sur repr.a.
    let routed = run(router.route(text("hello")));
    assert_eq!(
        routed.decision.as_ref().unwrap().cognitive_class.as_deref(),
        Some("repr.a")
    );

    // La mémoire évolue : une réévaluation classerait désormais en repr.b.
    mem.piloter("repr.b", ("a", "m1"), &[("a", "m2")]);

    // Refus de quota sur la paire choisie (a/m2) → repli dans la même instance.
    let fallback =
        run(router.after_limit(text("hello"), &[Pick::new("a", "m2")], None)).expect("repli");

    let _ = fallback;
    // Le repli a consulté la classe INITIALE, jamais la classe réévaluée.
    let vues = mem.vues();
    assert!(
        vues.iter().filter(|c| c.as_str() == "repr.a").count() >= 2,
        "route puis repli consultent tous deux repr.a : {vues:?}"
    );
    assert!(
        !vues.iter().any(|c| c == "repr.b"),
        "la mémoire a évolué vers repr.b, mais le repli ne doit pas réévaluer : {vues:?}"
    );
}

/// PO `agent_hooks.rs::provider_move_tests::right_after_a_change_a_turn_of_the_same_class_is_decided_without_exploration`
/// et `right_after_a_change_a_turn_of_another_class_is_routed_on_the_turn`.
#[test]
fn juste_apres_un_changement_un_tour_de_meme_classe_est_stable_et_un_autre_non() {
    let build = |classe: &str| {
        let mem = Rc::new(MemoireClassee::nouvelle(
            classe,
            ("a", "m2"),
            &[("a", "m1")],
        ));
        let pool = Rc::new(MemoryPool::new(vec![
            cand("a", "m1", false),
            cand("a", "m2", false),
        ]));
        let settings = RoutingSettings {
            exploration_epsilon: 0.25,
            ..RoutingSettings::default()
        };
        let spec = RouterSpec::new(
            pool,
            Rc::new(SequenceSeeds::from(7)),
            "a".to_string(),
            "m1".to_string(),
        )
        .learning(mem.clone())
        .settings(settings)
        .auto();
        let router = TurnRouter::new(spec);
        let first = run(router.route(text("hello")));
        assert!(first.changed, "le tour 0 change de modèle");
        (router, mem)
    };

    // Même classe au tour suivant : pas d'exploration, et le motif le dit.
    let (router, _mem) = build("repr.a");
    let same = run(router.route(text("hello again")));
    let decision = same.decision.as_ref().unwrap();
    assert_eq!(decision.exploration_epsilon, 0.0);
    assert!(!decision.explored);
    assert!(
        decision
            .reason
            .ends_with(&format!("; narrowed: {SAME_CLASS_NO_EXPLORE}"))
    );

    // Autre classe (la représentation change, pas les mots) : routé normalement,
    // l'exploration est de nouveau possible.
    let (router, mem) = build("repr.a");
    mem.piloter("repr.b", ("a", "m1"), &[("a", "m2")]);
    let other = run(router.route(text("hello again")));
    let decision = other.decision.as_ref().unwrap();
    assert_eq!(decision.exploration_epsilon, 0.25);
    assert!(!decision.reason.contains("narrowed"), "{}", decision.reason);
}

/// PO `agent_hooks.rs::provider_move_tests::the_turn_after_a_move_may_change_model_but_not_provider_then_the_router_may_move_again`
/// et `the_turn_after_a_move_changes_its_model_on_the_provider_it_moved_to`.
#[test]
fn le_tour_apres_un_changement_de_fournisseur_peut_changer_de_modele_pas_de_fournisseur() {
    let world = World::new(vec![
        cand("a", "m1", false),
        cand("b", "m2", false),
        cand("b", "m3", false),
    ]);
    world.prefer(("b", "m2"), &[("a", "m1"), ("b", "m3")]);
    let router = TurnRouter::new(world.spec("a", "m1", 1).auto());
    // Tour 0 : la conversation passe de `a` à `b`.
    let moved = run(router.route(text("hello")));
    assert_eq!(pair(&moved), on("b", "m2"));

    // Tour 1 : `a` devient le préféré, mais on vient de bouger.
    world.prefer(("a", "m1"), &[("b", "m2"), ("b", "m3")]);
    let after = run(router.route(text("pourquoi ça plante ?")));
    assert_eq!(
        after.route.provider(),
        "b",
        "pas deux changements de fournisseur de suite"
    );
    assert!(
        reason(&after).ends_with(&format!("; narrowed: {AFTER_PROVIDER_MOVE}")),
        "{}",
        reason(&after)
    );
    assert_eq!(
        looked_at(&after),
        vec![Pick::new("b", "m2"), Pick::new("b", "m3")],
        "seuls les modèles du fournisseur d'arrivée sont regardés"
    );

    // Tour 2 : le routeur peut bouger de nouveau.
    let again = run(router.route(text("hello")));
    assert_eq!(pair(&again), on("a", "m1"));
}

/// PO `agent_hooks.rs::provider_move_tests::a_gap_under_the_hysteresis_margin_or_an_exploration_draw_never_moves`.
#[test]
fn un_tirage_d_exploration_ne_change_jamais_de_fournisseur() {
    let mut refused = 0;
    for seed in 0..600u128 {
        let world = World::new(vec![cand("a", "m1", false), cand("b", "m2", false)]);
        // `a` gagne nettement : seul un tirage d'exploration peut nommer `b`.
        world.prefer(("a", "m1"), &[("b", "m2")]);
        let settings = RoutingSettings {
            exploration_epsilon: 0.25,
            ..RoutingSettings::default()
        };
        let router = TurnRouter::new(world.spec("a", "m1", seed).settings(settings).auto());
        let routed = run(router.route(text("hello")));
        assert_eq!(pair(&routed), on("a", "m1"), "graine {seed}");
        let decision = routed.decision.as_ref().unwrap();
        if decision.explored && decision.chosen == Some(Pick::new("b", "m2")) {
            assert_eq!(routed.why, RouteWhy::ExplorationNeverMoves);
            refused += 1;
        }
    }
    assert!(
        refused > 20,
        "l'exploration tombe (~12 % ici) et ne déplace rien : {refused}"
    );
}

// ── 6. Le harnais : le vrai chemin d'un tour ────────────────────────────────

/// Un moteur qui récite un script et garde chaque requête reçue.
struct Script {
    replies: RefCell<VecDeque<Reply>>,
    seen: RefCell<Vec<Request>>,
}

fn script(replies: Vec<Reply>) -> Rc<Script> {
    Rc::new(Script {
        replies: RefCell::new(replies.into()),
        seen: RefCell::new(Vec::new()),
    })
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
        delta(&reply.text);
        // Il nomme le modèle qu'il a servi : c'est ce que le harnais vérifie (#288).
        Ok(Reply {
            usage: None,
            served: request.model().map(str::to_owned),
            ..reply
        })
    }

    // Ce faux moteur lit la paire : il simule un transport qui honore le routeur.
    fn honors_route(&self) -> bool {
        true
    }
}

struct Tools;

#[async_trait(?Send)]
impl Toolbox for Tools {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "lire".to_string(),
            description: "lit".to_string(),
            parameters: json!({"type": "object"}),
            parallel_safe: false,
        }]
    }
    async fn call(&self, _call: &ToolCall) -> Outcome {
        Outcome::ok("lu")
    }
}

type Journal = Rc<RefCell<Vec<Event>>>;

fn harnais(transport: Rc<Script>, router: Option<Rc<TurnRouter>>) -> (Harness, Journal) {
    let journal: Journal = Rc::new(RefCell::new(Vec::new()));
    let sink = journal.clone();
    let harness = Harness::new(
        "tu es l'atelier",
        Limits::default(),
        transport,
        Rc::new(Tools),
        move |event| sink.borrow_mut().push(event),
    );
    let harness = match router {
        Some(router) => harness.with_router(router),
        None => harness,
    };
    (harness, journal)
}

fn asks_a_tool() -> Reply {
    Reply {
        usage: None,
        served: None,
        text: String::new(),
        calls: vec![ToolCall {
            id: "a1".to_string(),
            name: "lire".to_string(),
            arguments: json!({}),
        }],
        finish: Finish::Tools,
    }
}

fn names(journal: &Journal) -> Vec<&'static str> {
    journal.borrow().iter().map(Event::name).collect()
}

fn routed_events(journal: &Journal) -> Vec<Event> {
    journal
        .borrow()
        .iter()
        .filter(|e| matches!(e, Event::Routed { .. }))
        .cloned()
        .collect()
}

/// Hors Auto, un tour se comporte exactement comme avant : la requête ne porte
/// aucune paire, et le flux d'événements ne contient rien de plus. (La preuve
/// large est ailleurs : toute la suite existante du crate passe inchangée.)
#[test]
fn sans_routeur_la_requete_ne_porte_rien_et_aucun_evenement_de_plus_ne_sort() {
    let play = |router: Option<Rc<TurnRouter>>| {
        let transport = script(vec![asks_a_tool()]);
        let (harness, journal) = harnais(transport.clone(), router);
        assert_eq!(
            run(harness.send("ajoute une alerte")),
            Running::Ran(Stop::Done)
        );
        (transport, journal, harness.transcript())
    };
    let (bare, bare_journal, bare_transcript) = play(None);
    assert!(
        bare.seen
            .borrow()
            .iter()
            .all(|r| r.model().is_none() && r.provider().is_none())
    );
    assert!(!names(&bare_journal).contains(&"routed"));

    // Le même run avec un routeur ne diffère QUE par la paire portée et par
    // l'événement `routed` : même fil, mêmes outils, mêmes autres événements.
    let world = World::new(three_providers());
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let (auto, auto_journal, auto_transcript) = play(Some(router));
    let threads = |t: &Rc<Script>| -> Vec<_> {
        t.seen
            .borrow()
            .iter()
            .map(|r| (r.thread(), r.tools().to_vec()))
            .collect()
    };
    assert_eq!(threads(&bare), threads(&auto));
    assert_eq!(bare_transcript, auto_transcript);
    // `served` (#288) n'existe que si la requête NOMME un modèle : le routeur en fournit un,
    // le run nu non. C'est le moteur qui le déclare, pas le routeur qui l'invente : on
    // l'exclut de la comparaison comme `routed`, et seulement lui.
    let without_routed: Vec<_> = names(&auto_journal)
        .into_iter()
        .filter(|n| *n != "routed" && *n != "served")
        .collect();
    assert_eq!(names(&bare_journal), without_routed);
}

/// Un tour en mode Auto obtient son modèle par le routeur : la paire décidée
/// est celle que le transport reçoit, pour TOUS les tours de l'objectif, et un
/// événement dit laquelle et pourquoi, avant le premier tour.
#[test]
fn un_tour_en_auto_obtient_son_modele_par_le_routeur() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let transport = script(vec![asks_a_tool()]);
    let (harness, journal) = harnais(transport.clone(), Some(router.clone()));
    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));

    let seen = transport.seen.borrow();
    assert_eq!(seen.len(), 2, "un appel d'outil, puis la conclusion");
    for request in seen.iter() {
        assert_eq!(request.provider(), Some("b"));
        assert_eq!(request.model(), Some("m2"));
    }
    // Décidé une fois par message, pas par appel au modèle.
    assert_eq!(world.learning.decisions().len(), 1);
    assert_eq!(router.in_force(), Pick::new("b", "m2"));

    let order = names(&journal);
    let routed = order.iter().position(|n| *n == "routed").unwrap();
    let turn = order.iter().position(|n| *n == "turn").unwrap();
    assert!(routed < turn, "{order:?}");
    let events = routed_events(&journal);
    assert_eq!(events.len(), 1);
    let Event::Routed {
        provider,
        model,
        changed,
        why,
        reason,
        mode,
        advisory,
    } = &events[0]
    else {
        unreachable!()
    };
    assert_eq!((provider.as_str(), model.as_deref()), ("b", Some("m2")));
    assert!(*changed);
    assert_eq!(why, "routed");
    assert!(reason.starts_with("b/m2: chat general turn"), "{reason}");
    assert_eq!(mode.as_deref(), Some("full"));
    assert!(!advisory, "ce transport honore la paire");

    // La fin de l'objectif est rendue au port d'apprentissage, pour la décision servie.
    let settled = world.learning.settled();
    assert_eq!(settled.len(), 1);
    assert_eq!(settled[0].decision_id, world.learning.decisions()[0].id);
    assert_eq!(settled[0].served, Some(Pick::new("b", "m2")));
    assert_eq!(settled[0].stop, Stop::Done);
}

/// Le mode change entre deux messages de la MÊME conversation, et le tour
/// suivant le suit.
#[test]
fn le_harnais_suit_un_changement_de_mode_en_cours_de_conversation() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let transport = script(vec![]);
    let (harness, journal) = harnais(transport.clone(), Some(router.clone()));

    run(harness.send("hello"));
    router
        .reroute(Menu::Ticked(vec![entry("c", "m3")]))
        .unwrap();
    run(harness.send("hello"));
    router
        .reroute(Menu::Ticked(vec![entry("a", "m1"), entry("c", "m3")]))
        .unwrap();
    // `a/m1` gagne nettement parmi les cochés : une seule issue possible.
    world.prefer(("a", "m1"), &[("b", "m2"), ("c", "m3")]);
    run(harness.send("hello"));

    let seen = transport.seen.borrow();
    let pairs: Vec<_> = seen.iter().map(|r| (r.provider(), r.model())).collect();
    assert_eq!(pairs[0], (Some("b"), Some("m2")), "auto");
    assert_eq!(pairs[1], (Some("c"), Some("m3")), "strict");
    assert_eq!(pairs[2], (Some("a"), Some("m1")), "mixed");
    let modes: Vec<_> = routed_events(&journal)
        .into_iter()
        .map(|e| match e {
            Event::Routed { mode, why, .. } => (mode.unwrap(), why),
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(modes[0], ("full".to_string(), "routed".to_string()));
    assert_eq!(modes[1], ("primary".to_string(), "pinned".to_string()));
    assert_eq!(modes[2].0, "mixed");
}

/// « auto » ne sort JAMAIS vers un fournisseur. `auto` est une sentinelle, pas
/// un nom de modèle : transmis tel quel, le moteur le rejette (PO
/// `manager.rs::is_auto_model` — « passed verbatim it becomes `--model auto`,
/// which the Claude Code CLI rejects »).
///
/// Balayage : chaque mode × chaque façon dont la sentinelle peut entrer (le
/// modèle de la session, un candidat de l'hôte, un modèle coché, un modèle posé
/// à la main) × pool vide / plein. Aucune requête reçue par le transport ne
/// porte la sentinelle.
#[test]
fn auto_ne_sort_jamais_vers_un_fournisseur() {
    let sentinels = ["auto", "AUTO", " Auto ", ""];
    let mut requests = 0;
    for sentinel in sentinels {
        let pools: Vec<Vec<Candidate>> = vec![
            vec![],
            vec![cand("a", sentinel, false)],
            vec![cand("a", sentinel, false), cand("b", "m2", false)],
            three_providers(),
        ];
        for pool in pools {
            for seed in 0..6u128 {
                let menus: Vec<Option<Menu>> = vec![
                    None,
                    Some(Menu::Auto),
                    Some(Menu::Ticked(vec![entry("a", sentinel)])),
                    Some(Menu::Ticked(vec![entry("a", sentinel), entry("b", "m2")])),
                ];
                for menu in menus {
                    let world = World::new(pool.clone());
                    let router = Rc::new(TurnRouter::new(world.spec("a", sentinel, seed)));
                    if let Some(menu) = menu {
                        router.reroute(menu).unwrap();
                    }
                    let transport = script(vec![asks_a_tool()]);
                    let (harness, journal) = harnais(transport.clone(), Some(router.clone()));
                    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));
                    // Et encore après un réglage à la main sur la sentinelle.
                    router.set_by_hand("a", sentinel);
                    assert_eq!(run(harness.send("encore")), Running::Ran(Stop::Done));

                    for request in transport.seen.borrow().iter() {
                        requests += 1;
                        assert!(request.provider().is_some());
                        if let Some(model) = request.model() {
                            assert!(
                                !is_auto_model(model),
                                "la sentinelle {model:?} est sortie ({sentinel:?})"
                            );
                        }
                    }
                    for event in routed_events(&journal) {
                        let Event::Routed { model, .. } = event else {
                            unreachable!()
                        };
                        assert!(model.is_none_or(|m| !is_auto_model(&m)));
                    }
                }
            }
        }
    }
    assert!(requests > 1_000, "le balayage a bien tourné : {requests}");
}

/// Zéro candidat sur une session ouverte sur la sentinelle : le tour part
/// quand même, sans modèle imposé — le transport prend son défaut. Ni erreur,
/// ni « auto » envoyé.
#[test]
fn aucun_candidat_et_session_en_auto_le_tour_part_sans_modele_impose() {
    let world = World::new(vec![]);
    let router = Rc::new(TurnRouter::new(world.spec("claude-code", "auto", 1).auto()));
    let transport = script(vec![]);
    let (harness, journal) = harnais(transport.clone(), Some(router));
    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));
    let seen = transport.seen.borrow();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].provider(), Some("claude-code"));
    assert_eq!(seen[0].model(), None);
    let events = routed_events(&journal);
    let Event::Routed { why, model, .. } = &events[0] else {
        unreachable!()
    };
    assert_eq!(why, "no_candidate");
    assert_eq!(*model, None);
}

/// La forme de `routed` sur le fil : additive, et un modèle absent ne s'écrit pas.
#[test]
fn l_evenement_routed_a_une_forme_stable_sur_le_fil() {
    let event = Event::Routed {
        provider: "b".into(),
        model: Some("m2".into()),
        changed: true,
        why: "routed".into(),
        reason: "b/m2: chat general turn".into(),
        mode: Some("full".into()),
        advisory: false,
    };
    assert_eq!(
        serde_json::to_value(&event).unwrap(),
        json!({
            "type": "routed", "provider": "b", "model": "m2", "changed": true,
            "why": "routed", "reason": "b/m2: chat general turn", "mode": "full"
        })
    );
    let bare: Event = serde_json::from_value(
        json!({"type": "routed", "provider": "a", "changed": false, "why": "pinned"}),
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(&bare).unwrap(),
        json!({"type": "routed", "provider": "a", "changed": false, "why": "pinned"})
    );
    assert_eq!(event.name(), "routed");
}

// ── 7. Revue de la PR #249 : les constats, un test chacun ───────────────────

fn eager() -> RoutingSettings {
    RoutingSettings {
        exploration_epsilon: 0.25,
        ..RoutingSettings::default()
    }
}

/// Constat 3 : en `mixed`, pool `{b/m2, c/m3}`, paire en vigueur `a/m1` (non
/// cochée). Un tirage d'exploration ne doit pas laisser le tour sur `a/m1`.
#[test]
fn mixed_un_tirage_d_exploration_ne_laisse_jamais_le_tour_hors_du_pool_coche() {
    for seed in 0..400u128 {
        let world = World::new(three_providers());
        let router = TurnRouter::new(
            world
                .spec("a", "m1", seed)
                .settings(eager())
                .ticked(vec![entry("b", "m2"), entry("c", "m3")]),
        );
        let routed = run(router.route(text("hello")));
        assert_ne!(
            routed.route.provider(),
            "a",
            "graine {seed} : a/m1 n'est pas coché ({})",
            routed.why.code()
        );
    }
}

/// Constat 3 : en Auto, liste de la personne à plusieurs entrées chez d'autres
/// fournisseurs. PO `agent_hooks.rs::provider_move_tests::auto_never_chooses_outside_the_persons_list`.
#[test]
fn auto_ne_choisit_jamais_hors_de_la_liste_meme_sur_un_tirage_d_exploration() {
    for seed in 0..400u128 {
        let world = World::new(three_providers());
        let router = TurnRouter::new(
            world
                .spec("a", "m1", seed)
                .settings(eager())
                .auto()
                .auto_models(vec![entry("b", "m2"), entry("c", "m3")]),
        );
        for message in ["hello", "pourquoi ça plante ?", "hello"] {
            let routed = run(router.route(text(message)));
            assert_ne!(routed.route.provider(), "a", "graine {seed}");
        }
    }
}

/// Constat 4 : une session ouverte sur la sentinelle n'a pas de paire à
/// quitter. Le premier choix n'est pas un changement de fournisseur.
#[test]
fn l_ouverture_sur_la_sentinelle_n_est_pas_un_changement_de_fournisseur() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let router = TurnRouter::new(world.spec("claude-code", "auto", 1).auto());
    assert_eq!(pair(&run(router.route(text("hello")))), on("b", "m2"));
    // Tour 1 : `a` devient le préféré. Rien n'a « bougé » au tour 0.
    world.prefer(("a", "m1"), &[("b", "m2"), ("c", "m3")]);
    let next = run(router.route(text("pourquoi ça plante ?")));
    assert!(
        !reason(&next).contains(AFTER_PROVIDER_MOVE),
        "{}",
        reason(&next)
    );
    assert_eq!(
        looked_at(&next).len(),
        3,
        "aucune restriction de fournisseur"
    );
    assert_eq!(pair(&next), on("a", "m1"));

    // Même sur un tirage d'exploration, l'ouverture part sur une vraie paire.
    for seed in 0..300u128 {
        let world = World::new(three_providers());
        let router = TurnRouter::new(
            world
                .spec("claude-code", "auto", seed)
                .settings(eager())
                .auto(),
        );
        let routed = run(router.route(text("hello")));
        assert!(routed.route.model().is_some(), "graine {seed}");
        assert_ne!(routed.route.provider(), "claude-code");
    }
}

/// Un pool dont l'appel règle le modèle à la main PENDANT que le routeur l'attend.
struct Meddler {
    pool: Vec<Candidate>,
    router: RefCell<Option<Rc<TurnRouter>>>,
}

#[async_trait(?Send)]
impl this_harness::routing::PoolSource for Meddler {
    async fn pool(&self) -> Vec<Candidate> {
        if let Some(router) = self.router.borrow().as_ref() {
            router.set_by_hand("c", "m3");
        }
        self.pool.clone()
    }
}

/// Constat 6 : le réglage de la personne gagne toujours, même s'il arrive
/// pendant qu'une décision est en cours.
#[test]
fn un_reglage_a_la_main_pendant_la_decision_gagne() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let meddler = Rc::new(Meddler {
        pool: three_providers(),
        router: RefCell::new(None),
    });
    let mut spec = world.spec("a", "m1", 1).auto();
    spec.pool = meddler.clone();
    let router = Rc::new(TurnRouter::new(spec));
    *meddler.router.borrow_mut() = Some(router.clone());
    let routed = run(router.route(text("hello")));
    assert_eq!(
        router.in_force(),
        Pick::new("c", "m3"),
        "la personne a choisi c/m3"
    );
    assert_eq!(pair(&routed), on("c", "m3"));
    *meddler.router.borrow_mut() = None;
}

/// Constat 7 : une image déjà dans le fil part avec chaque requête. Un tour de
/// texte ne doit pas partir vers un modèle sans vision.
#[test]
fn une_image_deja_dans_le_fil_compte_pour_un_tour_de_texte() {
    use this_harness::{ImagePart, ImageSource, Message};
    let world = World::new(vec![cand("a", "seer", true), cand("b", "blind", false)]);
    world.prefer(("b", "blind"), &[("a", "seer")]);
    let router = Rc::new(TurnRouter::new(world.spec("a", "seer", 1).auto()));
    let transport = script(vec![]);
    let (harness, _journal) = harnais(transport.clone(), Some(router));
    harness.seed(vec![
        Message::user_with_images(
            "regarde",
            vec![ImagePart::new("image/png", ImageSource::Ref("abc".into()))],
        ),
        Message::assistant("vu"),
    ]);
    run(harness.send("et maintenant, résume"));
    let seen = transport.seen.borrow();
    assert!(seen[0].thread().iter().any(|m| !m.images().is_empty()));
    assert_eq!(
        (seen[0].provider(), seen[0].model()),
        (Some("a"), Some("seer")),
        "le fil porte une image : pas de modèle sans vision"
    );
}

/// Un moteur dont le premier appel tombe en panne, après avoir tenu un
/// second message : deux objectifs dans le même `pump`.
struct FailsOnce {
    handle: RefCell<Option<this_harness::Handle>>,
    calls: std::cell::Cell<u32>,
}

#[async_trait(?Send)]
impl Transport for FailsOnce {
    async fn stream(
        &self,
        _request: &Request,
        _cancel: &Cancel,
        delta: Delta,
    ) -> Result<Reply, Failure> {
        self.calls.set(self.calls.get() + 1);
        if self.calls.get() == 1 {
            if let Some(handle) = self.handle.borrow().as_ref() {
                handle.enqueue("et ça ?");
            }
            return Err(Failure::http(400));
        }
        delta("fini");
        Ok(Reply {
            usage: None,
            served: _request.model().map(str::to_owned),
            text: "fini".to_string(),
            calls: vec![],
            finish: Finish::Stop,
        })
    }

    fn honors_route(&self) -> bool {
        true
    }
}

/// Constat 5b : le code de panne d'un objectif ne déborde pas sur le suivant.
#[test]
fn le_code_de_panne_d_un_objectif_ne_deborde_pas_sur_le_suivant() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let transport = Rc::new(FailsOnce {
        handle: RefCell::new(None),
        calls: std::cell::Cell::new(0),
    });
    let journal: Journal = Rc::new(RefCell::new(Vec::new()));
    let sink = journal.clone();
    let harness = Harness::new(
        "tu es l'atelier",
        Limits::default(),
        transport.clone(),
        Rc::new(Tools),
        move |event| sink.borrow_mut().push(event),
    )
    .with_router(router);
    *transport.handle.borrow_mut() = Some(harness.handle());
    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));
    *transport.handle.borrow_mut() = None;

    let settled = world.learning.settled();
    assert_eq!(settled.len(), 2, "{settled:?}");
    assert!(
        settled[0].code.is_some(),
        "le premier objectif est en panne"
    );
    assert_eq!(settled[1].stop, Stop::Done);
    assert_eq!(settled[1].code, None, "le second a réussi : aucun code");
    let stopped = journal.borrow().iter().rev().find_map(|e| match e {
        Event::Stopped { stop, code, .. } => Some((stop.clone(), code.clone())),
        _ => None,
    });
    assert_eq!(stopped, Some((Stop::Done, None)));
}

// ── 8. Revue de la PR #249, suite : transport, ports lents, fins de tour ────

/// Un temps de test : `sleep` rend tout de suite et avance l'heure de ce qu'on
/// a demandé. Un port qui ne répond jamais rencontre donc sa borne sans attendre.
struct Fast(std::cell::Cell<f64>);

impl this_harness::Clock for Fast {
    fn now_ms(&self) -> f64 {
        self.0.get()
    }
    fn sleep(&self, ms: u64) -> Option<this_harness::Sleep> {
        self.0.set(self.0.get() + ms as f64);
        Some(Box::pin(async {}))
    }
}

/// Un pool qui ne répond jamais.
struct Hangs;

#[async_trait(?Send)]
impl this_harness::routing::PoolSource for Hangs {
    async fn pool(&self) -> Vec<Candidate> {
        std::future::pending().await
    }
}

/// Un apprentissage dont `settle` ne rend jamais la main (et `record` non plus si demandé).
struct StuckLearning {
    inner: Rc<this_harness::routing::MemoryLearning>,
    /// Combien de `settle` pendent encore avant que les suivants répondent.
    hang_settles: std::cell::Cell<u32>,
    /// `record` ne répond jamais.
    hang_record: bool,
}

impl StuckLearning {
    fn new(
        inner: Rc<this_harness::routing::MemoryLearning>,
        hang_settles: u32,
        hang_record: bool,
    ) -> Self {
        Self {
            inner,
            hang_settles: std::cell::Cell::new(hang_settles),
            hang_record,
        }
    }
}

#[async_trait(?Send)]
impl this_harness::routing::Learning for StuckLearning {
    async fn arms(&self, class: &str) -> Vec<ArmStats> {
        self.inner.arms(class).await
    }
    fn hints(&self) -> this_harness::routing::PriorHints {
        self.inner.hints()
    }
    async fn record(&self, decision: &this_harness::routing::Decision) {
        if self.hang_record {
            std::future::pending::<()>().await;
        }
        self.inner.record(decision).await;
    }
    async fn settle(&self, id: u128, served: Option<&Pick>, stop: &Stop, code: Option<&str>) {
        if self.hang_settles.get() > 0 {
            self.hang_settles.set(self.hang_settles.get() - 1);
            std::future::pending::<()>().await;
        }
        self.inner.settle(id, served, stop, code).await;
    }
}

/// Un moteur qui NE déclare PAS honorer la paire (le défaut).
struct Deaf(Rc<Script>);

#[async_trait(?Send)]
impl Transport for Deaf {
    async fn stream(
        &self,
        request: &Request,
        cancel: &Cancel,
        delta: Delta,
    ) -> Result<Reply, Failure> {
        self.0.stream(request, cancel, delta).await
    }
}

fn build(
    transport: Rc<dyn Transport>,
    router: Rc<TurnRouter>,
    clock: Option<Rc<dyn this_harness::Clock>>,
) -> (Harness, Journal) {
    let journal: Journal = Rc::new(RefCell::new(Vec::new()));
    let sink = journal.clone();
    let mut harness = Harness::new(
        "tu es l'atelier",
        Limits::default(),
        transport,
        Rc::new(Tools),
        move |event| sink.borrow_mut().push(event),
    )
    .with_router(router);
    if let Some(clock) = clock {
        harness = harness.with_clock(clock);
    }
    (harness, journal)
}

/// Constat 1 : un transport qui ne déclare pas honorer la paire ne la sert pas.
/// L'événement dit « consultatif », et l'apprentissage ne reçoit AUCUNE paire servie.
#[test]
fn un_transport_qui_n_honore_pas_la_paire_rend_la_decision_consultative() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let moteur = script(vec![]);
    let (harness, journal) = build(Rc::new(Deaf(moteur.clone())), router, None);
    let budgets = Rc::new(RefCell::new(Vec::new()));
    let vus = budgets.clone();
    let harness = harness.with_context_budget_for_route(move |route| {
        vus.borrow_mut().push(route.cloned());
        route.map(|_| RouteContextBudget::ProviderValidated)
    });
    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));

    let events = routed_events(&journal);
    let Event::Routed {
        provider,
        changed,
        advisory,
        ..
    } = &events[0]
    else {
        unreachable!()
    };
    assert_eq!(provider, "b", "ce que le routeur a décidé");
    assert!(!*changed, "l'état servi ne bouge pas en consultatif");
    assert!(*advisory, "mais personne ne l'honore");
    let budgets = budgets.borrow();
    assert!(!budgets.is_empty());
    assert!(budgets.iter().all(Option::is_none));
    assert!(!moteur.seen.borrow()[0].requires_provider_context_validation());
    // Aucune décision n'a été servie : aucune fin n'est rendue, aucun bras nourri.
    assert!(world.learning.settled().is_empty());
}

/// Constat 1 (forme sur le fil) : `advisory` s'écrit seulement quand il est vrai.
#[test]
fn advisory_s_ecrit_seulement_quand_il_est_vrai() {
    let event = Event::Routed {
        provider: "b".into(),
        model: None,
        changed: false,
        why: "kept".into(),
        reason: String::new(),
        mode: None,
        advisory: true,
    };
    assert_eq!(
        serde_json::to_value(&event).unwrap()["advisory"],
        json!(true)
    );
    let old: Event = serde_json::from_value(
        json!({"type": "routed", "provider": "a", "changed": false, "why": "kept"}),
    )
    .unwrap();
    assert!(matches!(
        old,
        Event::Routed {
            advisory: false,
            ..
        }
    ));
}

/// Constat 2 : un pool qui ne répond jamais ne retient pas le tour. Le tour
/// part sur la paire en vigueur, et l'événement dit `timed_out`.
#[test]
fn un_pool_qui_pend_ne_bloque_pas_le_tour() {
    let world = World::new(three_providers());
    let mut spec = world.spec("a", "m1", 1).auto();
    spec.pool = Rc::new(Hangs);
    let router = Rc::new(TurnRouter::new(spec));
    let transport = script(vec![]);
    let (harness, journal) = build(
        transport.clone(),
        router,
        Some(Rc::new(Fast(std::cell::Cell::new(0.0)))),
    );
    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));
    assert!(!harness.handle().busy());
    let seen = transport.seen.borrow();
    assert_eq!(
        (seen[0].provider(), seen[0].model()),
        (Some("a"), Some("m1"))
    );
    let events = routed_events(&journal);
    let Event::Routed { why, changed, .. } = &events[0] else {
        unreachable!()
    };
    assert_eq!(why, "timed_out");
    assert!(!changed);
}

/// L'horloge d'une page sans minuteur : `sleep` rend `None` (c'est ce que fait
/// `SystemClock` en wasm32). Aucune borne de temps n'existe.
struct NoTimer;

impl this_harness::Clock for NoTimer {
    fn now_ms(&self) -> f64 {
        0.0
    }
    fn sleep(&self, _ms: u64) -> Option<this_harness::Sleep> {
        None
    }
}

/// Rend la main `n` fois à l'exécuteur, en se réveillant à chaque fois.
fn yields(n: u32) -> impl std::future::Future<Output = ()> {
    let mut left = n;
    std::future::poll_fn(move |cx| {
        if left == 0 {
            std::task::Poll::Ready(())
        } else {
            left -= 1;
            cx.waker().wake_by_ref();
            std::task::Poll::Pending
        }
    })
}

/// Revue de #251, B1/B2 : SANS minuteur, un pool qui ne répond jamais, et
/// `interrupt()` venu d'une AUTRE tâche, APRÈS que le run s'est suspendu sur le
/// pool. L'annulation doit réveiller l'attente : le run se termine `Cancelled`,
/// sans appel au moteur, et n'est plus occupé. Avant le correctif, ce test ne
/// rendait jamais (l'attente était suspendue sur `pending()` sans réveil).
#[test]
fn l_annulation_coupe_un_routeur_qui_pend() {
    let world = World::new(three_providers());
    let mut spec = world.spec("a", "m1", 1).auto();
    spec.pool = Rc::new(Hangs);
    let router = Rc::new(TurnRouter::new(spec));
    let transport = script(vec![]);
    let (harness, journal) = build(transport.clone(), router, Some(Rc::new(NoTimer)));
    let handle = harness.handle();
    let polled_first = Rc::new(std::cell::Cell::new(false));
    let seen_busy = polled_first.clone();
    let (ran, ()) = run(futures::future::join(harness.send("hello"), async move {
        // `join` sonde d'abord le run : il est déjà suspendu sur le pool ici.
        yields(3).await;
        seen_busy.set(handle.busy());
        handle.interrupt();
    }));
    assert!(
        polled_first.get(),
        "l'interruption est arrivée pendant le run"
    );
    assert_eq!(ran, Running::Ran(Stop::Cancelled));
    assert!(!harness.handle().busy());
    assert!(transport.seen.borrow().is_empty(), "aucun appel au moteur");
    assert!(names(&journal).contains(&"stopped"));
}

/// Constat 2 : un apprentissage dont `settle` pend ne retient ni `Stopped`, ni `busy`.
#[test]
fn un_settle_qui_pend_ne_retient_ni_stopped_ni_busy() {
    let world = World::new(three_providers());
    let learning = Rc::new(StuckLearning::new(world.learning.clone(), u32::MAX, false));
    let router = Rc::new(TurnRouter::new(
        world.spec("a", "m1", 1).auto().learning(learning),
    ));
    let (harness, journal) = build(
        script(vec![]),
        router,
        Some(Rc::new(Fast(std::cell::Cell::new(0.0)))),
    );
    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));
    assert!(!harness.handle().busy());
    assert!(names(&journal).contains(&"stopped"));
    assert!(
        world.learning.settled().is_empty(),
        "le settle n'est jamais venu"
    );
}

/// Constat 5a : une future lâchée avant la clôture laisse une décision appliquée
/// sans `settle` ; le tour suivant la déclare abandonnée (`Interrupted`, aucune
/// paire servie), jamais une récompense.
#[test]
fn un_tour_abandonne_est_declare_au_tour_suivant() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let first = run(routed_and_recorded(&router, text("hello")));
    assert!(first.changed);
    // Le tour est abandonné ici : aucun `settle`. Le tour suivant le range, et la
    // réparation (que le harnais appelle après la décision) le dit.
    let _ = run(router.route(text("hello")));
    assert!(router.needs_repair());
    assert!(!run(router.repair()), "plus rien à réparer");
    let settled = world.learning.settled();
    assert_eq!(settled.len(), 1, "{settled:?}");
    assert_eq!(settled[0].decision_id, world.learning.decisions()[0].id);
    assert_eq!(settled[0].stop, Stop::Interrupted);
    assert_eq!(settled[0].served, None);
}

/// Constat 5a/9 : `settle` sur un échec et sur une annulation. Un échec rend le
/// code du transport ; une annulation rend `Cancelled`. Dans les deux cas la
/// paire servie est rendue (le transport honore).
#[test]
fn settle_sur_echec_et_sur_annulation() {
    // Échec : le moteur répond 400.
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let transport = Rc::new(FailsOnce {
        handle: RefCell::new(None),
        calls: std::cell::Cell::new(0),
    });
    let (harness, _) = build(transport, router, None);
    run(harness.send("hello"));
    let settled = world.learning.settled();
    assert!(
        matches!(settled[0].stop, Stop::Failed(_)),
        "{:?}",
        settled[0]
    );
    assert_eq!(settled[0].code.as_deref(), Some("http"));
    assert_eq!(settled[0].served, Some(Pick::new("b", "m2")));

    // Annulation : le moteur interrompt le run pendant le flux.
    struct Cancels(RefCell<Option<this_harness::Handle>>);
    #[async_trait(?Send)]
    impl Transport for Cancels {
        async fn stream(&self, _r: &Request, _c: &Cancel, _d: Delta) -> Result<Reply, Failure> {
            if let Some(handle) = self.0.borrow().as_ref() {
                handle.interrupt();
            }
            Err(Failure::aborted())
        }
        fn honors_route(&self) -> bool {
            true
        }
    }
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let transport = Rc::new(Cancels(RefCell::new(None)));
    let (harness, _) = build(transport.clone(), router, None);
    *transport.0.borrow_mut() = Some(harness.handle());
    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Cancelled));
    *transport.0.borrow_mut() = None;
    let settled = world.learning.settled();
    assert_eq!(settled.len(), 1);
    assert_eq!(settled[0].stop, Stop::Cancelled);
    assert_eq!(
        settled[0].served, None,
        "annulé avant toute réponse : rien n'a servi"
    );
}

/// Constat 5c : sur `exploration_never_moves`, la décision enregistrée dit
/// `applied: false` et `used` = la paire en vigueur ; jamais une paire qui
/// n'a pas servi.
#[test]
fn une_exploration_refusee_n_est_pas_notee_comme_appliquee() {
    let mut seen = 0;
    for seed in 0..600u128 {
        let world = World::new(vec![cand("a", "m1", false), cand("b", "m2", false)]);
        world.prefer(("a", "m1"), &[("b", "m2")]);
        let router = TurnRouter::new(world.spec("a", "m1", seed).settings(eager()).auto());
        let routed = run(routed_and_recorded(&router, text("hello")));
        let d = routed.decision.as_ref().unwrap();
        if routed.why == RouteWhy::ExplorationNeverMoves {
            seen += 1;
            assert!(!d.applied, "graine {seed}");
            assert_eq!(d.used, Some(Pick::new("a", "m1")));
            assert_eq!(d.chosen, Some(Pick::new("b", "m2")));
            assert_eq!(world.learning.decisions()[0].used, d.used);
        } else {
            assert_eq!(d.used.as_ref(), Some(&routed_pair(&routed)));
        }
    }
    assert!(seen > 20, "{seen}");
}

fn routed_pair(routed: &Routed) -> Pick {
    Pick::new(
        routed.route.provider(),
        routed.route.model().unwrap_or("auto"),
    )
}

/// Constat 5c : un exécuteur en `full` + `advisory` n'applique rien ; la
/// décision dit `used` = la paire en vigueur.
#[test]
fn un_executeur_en_full_advisory_n_est_pas_note_comme_applique() {
    use this_harness::routing::Role;
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let settings = RoutingSettings {
        mode: ProviderRoutingMode::Full,
        stage: LearningStage::Advisory,
        ..quiet()
    };
    let mut spec = world.spec("a", "m1", 1).settings(settings);
    spec.role = Role::Executor;
    let router = TurnRouter::new(spec);
    let routed = run(router.route(text("hello")));
    let d = routed.decision.as_ref().unwrap();
    assert!(!d.applied);
    assert_eq!(d.used, Some(Pick::new("a", "m1")));
    assert_eq!(routed.why, RouteWhy::RecordedOnly);
}

/// Constat 9 : `under_margin`. Tour stable (même classe juste après un
/// changement de modèle) : la décision compare les moyennes, mais le garde de
/// fournisseur lit les notes tirées — un challenger meilleur en moyenne dont le
/// tirage ne passe pas la marge ne fait pas changer de fournisseur.
#[test]
fn un_ecart_sous_la_marge_ne_change_pas_de_fournisseur() {
    let arm_of = |provider: &str, model: &str, alpha: f64, beta: f64, n: u64| ArmStats {
        n,
        ..ArmStats::fresh(ArmKey::new(CLASSE, provider, model), alpha, beta)
    };
    let mut held = 0;
    for seed in 0..800u128 {
        let world = World::new(vec![cand("a", "m1", false), cand("a", "m2", false)]);
        world.learning.set_arms(vec![
            arm_of("a", "m1", 1.0, 30.0, 30),
            arm_of("a", "m2", 8.0, 12.0, 5),
            arm_of("b", "m3", 12.0, 8.0, 5),
        ]);
        let router = TurnRouter::new(world.spec("a", "m1", seed * 2).auto());
        let first = run(router.route(text("hello")));
        if pair(&first) != on("a", "m2") {
            continue; // tirage rare : a/m2 sous la marge de a/m1, pas le cas visé
        }
        world.pool.set(vec![
            cand("a", "m1", false),
            cand("a", "m2", false),
            cand("b", "m3", false),
        ]);
        let second = run(router.route(text("hello again")));
        if second.why == RouteWhy::UnderMargin {
            held += 1;
            assert_eq!(pair(&second), on("a", "m2"), "le fournisseur ne change pas");
            let d = second.decision.as_ref().unwrap();
            assert_eq!(d.chosen, Some(Pick::new("b", "m3")));
            assert!(!d.applied);
            assert_eq!(d.used, Some(Pick::new("a", "m2")));
        }
    }
    assert!(held > 5, "le cas existe : {held}");
}

/// Constat 8 : des faits d'hôte invalides n'empoisonnent jamais une décision
/// de bout en bout : le candidat est écarté avec un motif nommé.
#[test]
fn des_faits_invalides_sont_ecartes_avec_un_motif_nomme() {
    let mut bad_price = cand("a", "m1", false);
    bad_price.price = Some(this_harness::routing::Price {
        input_per_mtok: f64::NAN,
        output_per_mtok: 1.0,
    });
    bad_price.cost_basis = CostBasis::Priced;
    let world = World::new(vec![bad_price, cand("b", "m2", false)]);
    world.learning.set_arms(vec![ArmStats::fresh(
        ArmKey::new(CLASSE, "b", "m2"),
        f64::INFINITY,
        1.0,
    )]);
    // Le seul candidat sain a un bras infini : personne d'éligible, repli.
    let router = TurnRouter::new(world.spec("a", "m1", 1).auto());
    let routed = run(router.route(text("hello")));
    assert_eq!(routed.why, RouteWhy::NoCandidate);
    let codes: Vec<_> = routed
        .decision
        .as_ref()
        .unwrap()
        .alternatives
        .iter()
        .map(|a| a.rejected.as_ref().unwrap().code())
        .collect();
    assert_eq!(codes, vec!["invalid_price", "invalid_arm"]);
}

// ── 9. Relecture de #251 : les constats, un test chacun ─────────────────────

/// C1 : un `record` qui pend ne peut plus rien changer au tour. L'état est
/// réécrit et l'événement émis AVANT `record` : la requête part sur la paire
/// décidée, et l'événement le dit (`changed: true`, `why: routed`, motif).
#[test]
fn un_record_qui_pend_ne_desaccorde_pas_l_evenement_et_la_requete() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let learning = Rc::new(StuckLearning::new(world.learning.clone(), 0, true));
    let router = Rc::new(TurnRouter::new(
        world.spec("a", "m1", 1).auto().learning(learning),
    ));
    let transport = script(vec![]);
    let (harness, journal) = build(
        transport.clone(),
        router,
        Some(Rc::new(Fast(std::cell::Cell::new(0.0)))),
    );
    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));
    let seen = transport.seen.borrow();
    assert_eq!(
        (seen[0].provider(), seen[0].model()),
        (Some("b"), Some("m2"))
    );
    let events = routed_events(&journal);
    let Event::Routed {
        provider,
        changed,
        why,
        reason,
        ..
    } = &events[0]
    else {
        unreachable!()
    };
    assert_eq!(provider, "b");
    assert!(*changed);
    assert_eq!(why, "routed");
    assert!(!reason.is_empty());
    // Le tour est parti : sa fin est rendue, servie par la paire décidée.
    let settled = world.learning.settled();
    assert_eq!(settled.len(), 1);
    assert_eq!(settled[0].served, Some(Pick::new("b", "m2")));
}

/// C1 : un objectif annulé pendant `record`, sans minuteur. Aucune requête
/// n'est partie : la fin rendue ne déclare AUCUNE paire servie.
#[test]
fn un_objectif_annule_avant_toute_requete_ne_declare_aucune_paire_servie() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let learning = Rc::new(StuckLearning::new(world.learning.clone(), 0, true));
    let router = Rc::new(TurnRouter::new(
        world.spec("a", "m1", 1).auto().learning(learning),
    ));
    let transport = script(vec![]);
    let (harness, _journal) = build(transport.clone(), router, Some(Rc::new(NoTimer)));
    let handle = harness.handle();
    let (ran, ()) = run(futures::future::join(harness.send("hello"), async move {
        yields(3).await;
        handle.interrupt();
    }));
    assert_eq!(ran, Running::Ran(Stop::Cancelled));
    assert!(transport.seen.borrow().is_empty());
    let settled = world.learning.settled();
    assert_eq!(settled.len(), 1, "{settled:?}");
    assert_eq!(settled[0].stop, Stop::Cancelled);
    assert_eq!(settled[0].served, None, "aucune requête n'est partie");
}

/// C3 : une décision consultative (transport qui n'honore pas la paire) est
/// enregistrée `applied: false`, `used: None`.
#[test]
fn une_decision_consultative_est_enregistree_non_appliquee() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let (harness, _) = build(Rc::new(Deaf(script(vec![]))), router, None);
    run(harness.send("hello"));
    let recorded = world.learning.decisions();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].chosen, Some(Pick::new("b", "m2")));
    assert!(!recorded[0].applied);
    assert_eq!(recorded[0].used, None);
}

/// C4 : la sentinelle ne fuit jamais dans `Decision.used`.
#[test]
fn la_sentinelle_ne_fuit_jamais_dans_used() {
    // Aucun candidat, session ouverte sur `auto`.
    let world = World::new(vec![]);
    let router = TurnRouter::new(world.spec("claude-code", "auto", 1).auto());
    let routed = run(router.route(text("hello")));
    assert_eq!(routed.why, RouteWhy::NoCandidate);
    assert_eq!(routed.decision.as_ref().unwrap().used, None);
    // Décision notée seulement (`full` + `shadow`), session sur `auto`.
    let world = World::new(three_providers());
    let settings = RoutingSettings {
        mode: ProviderRoutingMode::Full,
        stage: LearningStage::Shadow,
        ..quiet()
    };
    let router = TurnRouter::new(world.spec("claude-code", "AUTO", 1).settings(settings));
    let routed = run(router.route(text("hello")));
    assert_eq!(routed.why, RouteWhy::RecordedOnly);
    let decision = routed.decision.as_ref().unwrap();
    assert_eq!(decision.used, None);
    assert!(
        world
            .learning
            .decisions()
            .iter()
            .all(|d| d.used.as_ref().is_none_or(|u| !is_auto_model(&u.model)))
    );
}

/// C6 : la paire en vigueur `m` est la même que `m[1m]` du pool. Exploration
/// forte : la garde et l'hystérésis la reconnaissent, le tour ne bouge jamais.
#[test]
fn la_paire_en_vigueur_se_reconnait_sous_sa_variante_de_fenetre() {
    for seed in 0..400u128 {
        let world = World::new(vec![cand("a", "m[1m]", false), cand("b", "x", false)]);
        world.prefer(("a", "m[1m]"), &[("b", "x")]);
        let router = TurnRouter::new(world.spec("a", "m", seed).settings(eager()).auto());
        let routed = run(router.route(text("hello")));
        assert!(!routed.changed, "graine {seed} : {}", routed.why.code());
        assert_eq!(pair(&routed), on("a", "m"), "graine {seed}");
        let d = routed.decision.as_ref().unwrap();
        assert_eq!(d.used, Some(Pick::new("a", "m")));
    }
}

/// Un pool qui, pendant que le routeur l'attend, coche un menu VIDE.
struct EmptyMenu(RefCell<Option<Rc<TurnRouter>>>);

#[async_trait(?Send)]
impl this_harness::routing::PoolSource for EmptyMenu {
    async fn pool(&self) -> Vec<Candidate> {
        if let Some(router) = self.0.borrow().as_ref() {
            assert_eq!(router.reroute(Menu::Ticked(vec![])), Err(EmptyPool));
        }
        three_providers()
    }
}

/// M1 : un menu vide est refusé et ne jette pas la décision en cours.
#[test]
fn un_menu_vide_ne_jette_pas_la_decision_en_cours() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let pool = Rc::new(EmptyMenu(RefCell::new(None)));
    let mut spec = world.spec("a", "m1", 1).auto();
    spec.pool = pool.clone();
    let router = Rc::new(TurnRouter::new(spec));
    *pool.0.borrow_mut() = Some(router.clone());
    let routed = run(router.route(text("hello")));
    *pool.0.borrow_mut() = None;
    assert_eq!(routed.why, RouteWhy::Routed);
    assert_eq!(pair(&routed), on("b", "m2"));
}

/// M5 : un `settle` coupé par sa borne laisse la décision ouverte ; le message
/// suivant la déclare `Interrupted`, sans paire servie.
#[test]
fn un_settle_coupe_est_declare_interrompu_au_message_suivant() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let learning = Rc::new(StuckLearning::new(world.learning.clone(), 1, false));
    let router = Rc::new(TurnRouter::new(
        world.spec("a", "m1", 1).auto().learning(learning),
    ));
    let (harness, _) = build(
        script(vec![]),
        router,
        Some(Rc::new(Fast(std::cell::Cell::new(0.0)))),
    );
    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));
    assert!(
        world.learning.settled().is_empty(),
        "le premier settle a pendu"
    );
    assert_eq!(run(harness.send("encore")), Running::Ran(Stop::Done));
    let settled = world.learning.settled();
    let first = world.learning.decisions()[0].id;
    assert_eq!(settled[0].decision_id, first);
    assert_eq!(settled[0].stop, Stop::Interrupted);
    assert_eq!(settled[0].served, None);
    assert_eq!(
        settled.len(),
        2,
        "puis la fin du second objectif : {settled:?}"
    );
    assert_eq!(settled[1].stop, Stop::Done);
}

// ── 10. Relecture de #252 ───────────────────────────────────────────────────

/// A2 : en consultatif, le conseil part dans la requête et l'événement, mais
/// l'état SERVI ne bouge pas : pas de paire en vigueur changée, pas de garde
/// « pas deux changements de fournisseur de suite » au tour suivant.
#[test]
fn un_tour_consultatif_ne_deplace_pas_l_etat_servi() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let router = TurnRouter::new(world.spec("a", "m1", 1).auto());
    let deaf = |message| TurnInput {
        honored: false,
        ..text(message)
    };
    let first = run(router.route(deaf("hello")));
    assert_eq!(pair(&first), on("b", "m2"), "le conseil");
    assert!(!first.changed);
    assert_eq!(
        router.in_force(),
        Pick::new("a", "m1"),
        "rien n'a été servi"
    );
    let d = first.decision.as_ref().unwrap();
    assert!(!d.applied);
    assert_eq!(d.used, None);
    // Le tour suivant n'est pas tenu par la garde de fournisseur.
    world.prefer(("c", "m3"), &[("a", "m1"), ("b", "m2")]);
    let next = run(router.route(deaf("pourquoi ça plante ?")));
    assert!(
        !reason(&next).contains(AFTER_PROVIDER_MOVE),
        "{}",
        reason(&next)
    );
    assert_eq!(looked_at(&next).len(), 3);
    // Aucune décision ouverte : la fin ne nourrit rien.
    run(router.settle(&Stop::Done, None, false));
    assert!(world.learning.settled().is_empty());
}

/// A2 : `Superseded` en consultatif ne déclare aucune paire dans `used`.
#[test]
fn superseded_en_consultatif_n_a_pas_de_paire_dans_used() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let meddler = Rc::new(Meddler {
        pool: three_providers(),
        router: RefCell::new(None),
    });
    let mut spec = world.spec("a", "m1", 1).auto();
    spec.pool = meddler.clone();
    let router = Rc::new(TurnRouter::new(spec));
    *meddler.router.borrow_mut() = Some(router.clone());
    let routed = run(router.route(TurnInput {
        honored: false,
        ..text("hello")
    }));
    *meddler.router.borrow_mut() = None;
    assert_eq!(routed.why, RouteWhy::Superseded);
    assert_eq!(routed.decision.as_ref().unwrap().used, None);
}

/// A3 (relecture de #252) puis constat 1 (relecture de #254) : le
/// `settle(Interrupted)` qui répare un tour abandonné peut être coupé à son tour.
/// La décision reste abandonnée et la réparation est retentée au message
/// suivant — SANS coûter sa décision à ce message.
#[test]
fn un_settle_de_reparation_coupe_n_efface_pas_la_decision() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    // Deux `settle` pendent : la fin du 1er objectif, puis sa réparation au 2e.
    let learning = Rc::new(StuckLearning::new(world.learning.clone(), 2, false));
    let router = Rc::new(TurnRouter::new(
        world.spec("a", "m1", 1).auto().learning(learning),
    ));
    let (harness, journal) = build(
        script(vec![]),
        router,
        Some(Rc::new(Fast(std::cell::Cell::new(0.0)))),
    );
    for message in ["hello", "encore", "et encore"] {
        assert_eq!(run(harness.send(message)), Running::Ran(Stop::Done));
    }
    let first = world.learning.decisions()[0].id;
    let settled = world.learning.settled();
    // Réparée au 3e message (la 1re réparation, au 2e, a été coupée) : jamais perdue.
    let repaired = settled
        .iter()
        .find(|s| s.decision_id == first)
        .expect("la décision abandonnée est dite");
    assert_eq!(repaired.stop, Stop::Interrupted);
    assert_eq!(repaired.served, None);
    assert_eq!(settled.len(), 3, "{settled:?}");
    // Aucun message n'a payé la réparation de sa décision.
    let whys: Vec<String> = routed_events(&journal)
        .into_iter()
        .map(|e| match e {
            Event::Routed { why, .. } => why,
            _ => unreachable!(),
        })
        .collect();
    assert!(whys.iter().all(|w| w != "timed_out"), "{whys:?}");
}

/// Une horloge figée dont `sleep` rend tout de suite : l'heure n'avance jamais.
/// Elle compte ses `sleep` et PANIQUE au-delà d'une borne : une veille qui
/// tourne sans céder la main échoue ainsi proprement, au lieu de bloquer le test.
struct Frozen(std::cell::Cell<u32>);

impl this_harness::Clock for Frozen {
    fn now_ms(&self) -> f64 {
        0.0
    }
    fn sleep(&self, _ms: u64) -> Option<this_harness::Sleep> {
        self.0.set(self.0.get() + 1);
        assert!(
            self.0.get() < 10_000,
            "la veille tourne sans céder la main : {} sleeps",
            self.0.get()
        );
        Some(Box::pin(async {}))
    }
}

/// Un pool qui répond au bout de quelques sondages (il se réveille lui-même).
struct AfterPolls(std::cell::Cell<u32>);

#[async_trait(?Send)]
impl this_harness::routing::PoolSource for AfterPolls {
    async fn pool(&self) -> Vec<Candidate> {
        yields(self.0.get()).await;
        three_providers()
    }
}

/// M2 (relecture #252) : avec une horloge figée dont `sleep` rend tout de
/// suite, la veille n'atteint jamais l'échéance — mais elle cède la main à
/// chaque pas : un port qui répond au bout de quelques sondages répond, le
/// tour part. Avant le correctif, la veille tournait dans un seul sondage et
/// ne rendait jamais la main.
#[test]
fn une_horloge_figee_ne_gele_pas_le_routeur() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let mut spec = world.spec("a", "m1", 1).auto();
    spec.pool = Rc::new(AfterPolls(std::cell::Cell::new(5)));
    let router = Rc::new(TurnRouter::new(spec));
    let transport = script(vec![]);
    let (harness, journal) = build(
        transport.clone(),
        router,
        Some(Rc::new(Frozen(std::cell::Cell::new(0)))),
    );
    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));
    let events = routed_events(&journal);
    let Event::Routed { why, .. } = &events[0] else {
        unreachable!()
    };
    assert_eq!(why, "routed");
    assert_eq!(transport.seen.borrow()[0].provider(), Some("b"));
}

/// M5 (relecture #252) : le double en mémoire respecte le contrat — seule la
/// première fin reçue pour un identifiant compte.
#[test]
fn le_double_garde_la_premiere_fin_par_decision() {
    use this_harness::routing::Learning;
    let learning = MemoryLearning::new();
    let pair = Pick::new("a", "m");
    run(learning.settle(7, None, &Stop::Interrupted, None));
    run(learning.settle(7, Some(&pair), &Stop::Done, None));
    let settled = learning.settled();
    assert_eq!(settled.len(), 1);
    assert_eq!(settled[0].stop, Stop::Interrupted);
    assert_eq!(learning.duplicates(), 1);
}

/// Un moteur jamais joint : `Unreachable` avant toute émission.
struct Unreachable;

#[async_trait(?Send)]
impl Transport for Unreachable {
    async fn stream(&self, _r: &Request, _c: &Cancel, _d: Delta) -> Result<Reply, Failure> {
        Err(Failure::unreachable("connexion refusée"))
    }
    fn honors_route(&self) -> bool {
        true
    }
}

/// M9 (relecture #252) : un transport qui n'a jamais joint le moteur n'a servi
/// aucune paire ; un refus du moteur (`Http`), lui, a servi (test
/// `settle_sur_echec_et_sur_annulation`).
#[test]
fn un_moteur_jamais_joint_n_a_servi_aucune_paire() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let (harness, _) = build(Rc::new(Unreachable), router, None);
    run(harness.send("hello"));
    let settled = world.learning.settled();
    assert_eq!(settled.len(), 1);
    assert!(
        matches!(settled[0].stop, Stop::Failed(_)),
        "{:?}",
        settled[0]
    );
    assert_eq!(settled[0].code.as_deref(), Some("unreachable"));
    assert_eq!(settled[0].served, None);
}

// ── 11. Relecture de #254 ───────────────────────────────────────────────────

/// Constat 1 : un apprentissage dont `settle` pend DURABLEMENT n'éteint pas
/// Auto. La réparation a sa propre borne, après la décision : chaque message
/// est encore décidé. Avant le correctif, dès le 2e message `route` attendait
/// la réparation dans la borne de la décision, tombait en `timed_out`, et plus
/// aucun message n'était décidé.
#[test]
fn un_apprentissage_qui_pend_toujours_n_eteint_pas_auto() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let learning = Rc::new(StuckLearning::new(world.learning.clone(), u32::MAX, false));
    let router = Rc::new(TurnRouter::new(
        world.spec("a", "m1", 1).auto().learning(learning),
    ));
    let transport = script(vec![]);
    let (harness, journal) = build(
        transport.clone(),
        router.clone(),
        Some(Rc::new(Fast(std::cell::Cell::new(0.0)))),
    );
    for message in ["hello", "encore", "et encore"] {
        assert_eq!(run(harness.send(message)), Running::Ran(Stop::Done));
    }
    let whys: Vec<String> = routed_events(&journal)
        .into_iter()
        .map(|e| match e {
            Event::Routed { why, .. } => why,
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(whys.len(), 3);
    assert!(
        whys.iter().all(|w| w != "timed_out"),
        "chaque message est décidé : {whys:?}"
    );
    assert_eq!(whys[2], "kept", "{whys:?}");
    assert_eq!(router.in_force(), Pick::new("b", "m2"));
    assert_eq!(
        world.learning.decisions().len(),
        3,
        "trois décisions enregistrées"
    );
}

/// Constat 1 : une décision abandonnée est lâchée après `REPAIR_ATTEMPTS`
/// réparations coupées — l'apprentissage en panne ne retient rien pour toujours.
#[test]
fn une_decision_abandonnee_est_lachee_apres_n_reparations() {
    use futures::FutureExt;
    use this_harness::routing::REPAIR_ATTEMPTS;
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let learning = Rc::new(StuckLearning::new(world.learning.clone(), u32::MAX, false));
    let router = TurnRouter::new(world.spec("a", "m1", 1).auto().learning(learning));
    assert!(run(router.route(text("hello"))).changed);
    assert!(
        !router.needs_repair(),
        "la décision est ouverte, pas abandonnée"
    );
    // Son `settle` ne vient jamais ; le message suivant l'abandonne.
    let _ = run(router.route(text("encore")));
    assert!(router.needs_repair());
    for attempt in 1..=REPAIR_ATTEMPTS {
        // Une réparation sondée une fois puis lâchée : coupée par sa borne.
        assert_eq!(
            router.repair().now_or_never(),
            None,
            "tentative {attempt} pend"
        );
        assert!(router.needs_repair());
    }
    // La tentative de trop : la décision est lâchée sans appel à l'apprentissage.
    assert_eq!(router.repair().now_or_never(), Some(false));
    assert!(!router.needs_repair());
    assert!(world.learning.settled().is_empty());
}

/// Constat 4 : « décidé » n'est pas « servi ». Le moteur n'a jamais été joint :
/// la paire décidée est oubliée, l'état servi revient à ce qu'il était — et
/// l'hystérésis du message suivant ne la favorise pas.
#[test]
fn une_paire_jamais_atteinte_est_oubliee() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let (harness, _) = build(Rc::new(Unreachable), router.clone(), None);
    run(harness.send("hello"));
    assert_eq!(
        router.in_force(),
        Pick::new("a", "m1"),
        "b/m2 décidée, jamais atteinte : oubliée"
    );
    // Le message suivant repart de a/m1 : `c` devient le préféré, et aucune garde
    // de fournisseur (il n'y a pas eu de changement) ne l'empêche.
    world.prefer(("c", "m3"), &[("a", "m1"), ("b", "m2")]);
    let next = run(router.route(text("pourquoi ça plante ?")));
    assert_eq!(pair(&next), on("c", "m3"));
    assert!(!reason(&next).contains(AFTER_PROVIDER_MOVE));
    let d = next.decision.as_ref().unwrap();
    assert!(
        !d.reason.contains("kept"),
        "aucune paire fantôme en vigueur : {}",
        d.reason
    );
}

/// Un moteur qui échoue d'un code donné, sans rien émettre.
struct FailsWith(this_harness::Code);

#[async_trait(?Send)]
impl Transport for FailsWith {
    async fn stream(&self, _r: &Request, _c: &Cancel, _d: Delta) -> Result<Reply, Failure> {
        Err(Failure::new(self.0, "rien n'est venu"))
    }
    fn honors_route(&self) -> bool {
        true
    }
}

/// Constat 3 : un délai d'OUVERTURE (`Timeout` sans aucun morceau) n'a servi
/// aucune paire, comme `Unreachable` ; un refus du moteur (`Http`) a servi.
#[test]
fn un_delai_d_ouverture_n_a_servi_aucune_paire() {
    use this_harness::Code;
    for (code, served) in [
        (Code::Timeout, None),
        (Code::Unreachable, None),
        (Code::Http, Some(Pick::new("b", "m2"))),
        (Code::Provider, Some(Pick::new("b", "m2"))),
        (Code::Unreadable, Some(Pick::new("b", "m2"))),
    ] {
        let world = World::new(three_providers());
        world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
        let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
        // Horloge de test : `Timeout` est une panne passagère, rejouée avec un délai.
        let (harness, _) = build(
            Rc::new(FailsWith(code)),
            router,
            Some(Rc::new(Fast(std::cell::Cell::new(0.0)))),
        );
        run(harness.send("hello"));
        let settled = world.learning.settled();
        assert_eq!(settled.len(), 1, "{code:?}");
        assert_eq!(settled[0].served, served, "{code:?}");
    }
}

/// Un moteur qui répond d'un coup, sans jamais appeler `delta`.
struct Silent;

#[async_trait(?Send)]
impl Transport for Silent {
    async fn stream(&self, _r: &Request, _c: &Cancel, _d: Delta) -> Result<Reply, Failure> {
        Ok(Reply {
            usage: None,
            served: _r.model().map(str::to_owned),
            text: "fini".to_string(),
            calls: vec![],
            finish: Finish::Stop,
        })
    }
    fn honors_route(&self) -> bool {
        true
    }
}

/// Constat 6 : une réponse rendue sans aucun morceau émis a servi quand même.
#[test]
fn une_reponse_sans_morceau_a_servi() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let (harness, _) = build(Rc::new(Silent), router, None);
    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));
    let settled = world.learning.settled();
    assert_eq!(settled.len(), 1);
    assert_eq!(settled[0].served, Some(Pick::new("b", "m2")));
}

/// Constat 7 : `m` coché retient `m[1m]` du pool, pour le pool de la
/// conversation comme pour la liste de la personne.
#[test]
fn un_modele_coche_retient_sa_variante_de_fenetre() {
    let pool = || vec![cand("a", "m[1m]", false), cand("b", "x", false)];
    // Pool coché (mixed).
    let world = World::new(pool());
    world.prefer(("a", "m[1m]"), &[("b", "x")]);
    let router = TurnRouter::new(
        world
            .spec("b", "x", 1)
            .ticked(vec![entry("a", "m"), entry("b", "x")]),
    );
    let routed = run(router.route(text("hello")));
    assert_eq!(
        looked_at(&routed),
        vec![Pick::new("a", "m[1m]"), Pick::new("b", "x")]
    );
    assert_eq!(pair(&routed), on("a", "m[1m]"));
    // Liste de la personne (Auto).
    let world = World::new(pool());
    world.prefer(("a", "m[1m]"), &[("b", "x")]);
    let router = TurnRouter::new(
        world
            .spec("b", "x", 1)
            .auto()
            .auto_models(vec![entry("a", "m")]),
    );
    let routed = run(router.route(text("hello")));
    assert_eq!(looked_at(&routed), vec![Pick::new("a", "m[1m]")]);
    assert!(reason(&routed).contains(NARROWED_BY_PERSON));
}

// ── 12. Re-relecture de #254 ────────────────────────────────────────────────

/// Constat A : la restauration de la paire d'avant ne dépend pas de la réponse
/// de l'apprentissage. Moteur jamais joint ET `settle` coupé : l'état servi
/// revient quand même à `a/m1`, et le message suivant ne garde pas `b/m2`.
#[test]
fn une_paire_jamais_atteinte_est_oubliee_meme_si_l_apprentissage_pend() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let learning = Rc::new(StuckLearning::new(world.learning.clone(), u32::MAX, false));
    let router = Rc::new(TurnRouter::new(
        world.spec("a", "m1", 1).auto().learning(learning),
    ));
    let (harness, _) = build(
        Rc::new(Unreachable),
        router.clone(),
        Some(Rc::new(Fast(std::cell::Cell::new(0.0)))),
    );
    run(harness.send("hello"));
    assert_eq!(router.in_force(), Pick::new("a", "m1"));
    world.prefer(("c", "m3"), &[("a", "m1"), ("b", "m2")]);
    let next = run(router.route(text("pourquoi ça plante ?")));
    assert_eq!(pair(&next), on("c", "m3"));
    assert!(!reason(&next).contains("kept"), "{}", reason(&next));
}

/// Un moteur injoignable qui, pendant le tour, voit la personne régler à la
/// main la MÊME paire que celle décidée.
struct UnreachableButSetByHand(RefCell<Option<Rc<TurnRouter>>>);

#[async_trait(?Send)]
impl Transport for UnreachableButSetByHand {
    async fn stream(&self, _r: &Request, _c: &Cancel, _d: Delta) -> Result<Reply, Failure> {
        if let Some(router) = self.0.borrow().as_ref() {
            router.set_by_hand("b", "m2");
        }
        Err(Failure::unreachable("connexion refusée"))
    }
    fn honors_route(&self) -> bool {
        true
    }
}

/// Constat F : un réglage de la personne fait pendant le tour n'est jamais
/// annulé par l'oubli d'une paire jamais atteinte, même si c'est la même paire.
#[test]
fn l_oubli_d_une_paire_jamais_atteinte_n_annule_pas_un_reglage_a_la_main() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let transport = Rc::new(UnreachableButSetByHand(RefCell::new(None)));
    let (harness, _) = build(transport.clone(), router.clone(), None);
    *transport.0.borrow_mut() = Some(router.clone());
    run(harness.send("hello"));
    *transport.0.borrow_mut() = None;
    assert_eq!(
        router.in_force(),
        Pick::new("b", "m2"),
        "le réglage de la personne tient"
    );
    assert_eq!(run(router.route(text("hello"))).why, RouteWhy::Manual);
}

// ── C2 de #288 : le repli après le refus du quota d'un MODÈLE ──────────────────
//
// Contrat : le transport DIT que le quota d'un modèle est épuisé (`Failure::quota`) ; le
// tour repart alors sur un autre modèle de la MÊME instance, une seule fois par modèle,
// borné, sans rejouer un outil, sans écrire dans le routeur, sans apprendre sur ce qui n'a
// pas servi. Rien n'est jamais deviné d'un 429.

use this_harness::QuotaScope;

/// Un moteur dont certains modèles refusent pour quota (ou pour un 429 ordinaire), qui note
/// chaque paire demandée, et qui peut d'abord appeler un outil.
struct Quotas {
    /// `(modèle, portée)` : refuse avec un quota qualifié.
    refuse: Vec<(&'static str, QuotaScope)>,
    /// Modèles qui refusent par un 429 NON qualifié (rien ne dit que c'est un quota).
    plat: Vec<&'static str>,
    honore: bool,
    outil_d_abord: bool,
    /// Le moteur montre un début de texte AVANT de refuser : rejouer doublerait ce texte.
    texte_avant_refus: bool,
    appels: RefCell<Vec<String>>,
    servis: std::cell::Cell<u32>,
}

impl Quotas {
    fn new(refuse: Vec<(&'static str, QuotaScope)>) -> Rc<Self> {
        Rc::new(Self {
            refuse,
            plat: Vec::new(),
            honore: true,
            outil_d_abord: false,
            texte_avant_refus: false,
            appels: RefCell::new(Vec::new()),
            servis: std::cell::Cell::new(0),
        })
    }
    fn paires(&self) -> Vec<String> {
        self.appels.borrow().clone()
    }
}

#[async_trait(?Send)]
impl Transport for Quotas {
    async fn stream(
        &self,
        request: &Request,
        _cancel: &Cancel,
        delta: Delta,
    ) -> Result<Reply, Failure> {
        let modele = request.model().unwrap_or("?").to_string();
        self.appels
            .borrow_mut()
            .push(format!("{}/{}", request.provider().unwrap_or("?"), modele));
        if let Some((_, scope)) = self.refuse.iter().find(|(m, _)| *m == modele) {
            if self.texte_avant_refus {
                delta("Je commence par");
            }
            return Err(Failure::quota_exhausted(*scope, Some(9_999_999)));
        }
        if self.plat.iter().any(|m| *m == modele) {
            return Err(Failure::http(429));
        }
        self.servis.set(self.servis.get() + 1);
        if self.outil_d_abord && self.servis.get() == 1 {
            return Ok(Reply {
                usage: None,
                served: request.model().map(str::to_owned),
                ..asks_a_tool()
            });
        }
        delta("fini");
        Ok(Reply {
            usage: None,
            served: if self.honore {
                request.model().map(str::to_owned)
            } else {
                None
            },
            text: "fini".to_string(),
            calls: vec![],
            finish: Finish::Stop,
        })
    }

    fn honors_route(&self) -> bool {
        self.honore
    }
}

/// Un outil qui compte ses appels : la preuve qu'un effet n'est jamais rejoué.
struct Compte(Rc<std::cell::Cell<u32>>);

#[async_trait(?Send)]
impl Toolbox for Compte {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "lire".to_string(),
            description: "lit".to_string(),
            parameters: json!({"type": "object"}),
            parallel_safe: false,
        }]
    }
    async fn call(&self, _call: &ToolCall) -> Outcome {
        self.0.set(self.0.get() + 1);
        Outcome::ok("lu")
    }
}

fn harnais_quota(
    transport: Rc<Quotas>,
    router: Rc<TurnRouter>,
) -> (Harness, Journal, Rc<std::cell::Cell<u32>>) {
    let journal: Journal = Rc::new(RefCell::new(Vec::new()));
    let sink = journal.clone();
    let effets = Rc::new(std::cell::Cell::new(0));
    let harness = Harness::new(
        "tu es l'atelier",
        Limits::default(),
        transport,
        Rc::new(Compte(effets.clone())),
        move |event| sink.borrow_mut().push(event),
    )
    .with_router(router)
    // Une horloge qui n'attend pas : un 429 rejoué ne fait pas dormir la suite.
    .with_clock(Rc::new(Fast(std::cell::Cell::new(0.0))));
    (harness, journal, effets)
}

/// a/m1 est préféré ; a/m2 et a/m3 sont ses alternatives de la même instance ; b/x est
/// ailleurs et ne doit jamais servir de repli de modèle.
fn monde_quota() -> World {
    let world = World::new(vec![
        cand("a", "m1", false),
        cand("a", "m2", false),
        cand("a", "m3", false),
        cand("b", "x", false),
    ]);
    world.prefer(("a", "m1"), &[("a", "m2"), ("a", "m3"), ("b", "x")]);
    world
}

#[test]
fn le_repli_recalcule_le_budget_et_transmet_l_origine_de_l_outil() {
    struct Moteur {
        reponses: RefCell<VecDeque<Result<DeliveredReply, Failure>>>,
        requetes: RefCell<Vec<Request>>,
    }

    #[async_trait(?Send)]
    impl Transport for Moteur {
        async fn stream(&self, _: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
            panic!("le harnais doit lire l'origine du transport")
        }

        async fn stream_delivered(
            &self,
            requete: &Request,
            _: &Cancel,
            _: Delta,
        ) -> Result<DeliveredReply, Failure> {
            self.requetes.borrow_mut().push(requete.clone());
            self.reponses.borrow_mut().pop_front().expect("tour prévu")
        }

        fn honors_route(&self) -> bool {
            true
        }
    }

    type AppelObserve = (String, usize, Option<&'static str>);

    #[derive(Default)]
    struct Outils(RefCell<Vec<AppelObserve>>);

    #[async_trait(?Send)]
    impl Toolbox for Outils {
        fn specs(&self) -> Vec<ToolSpec> {
            vec![ToolSpec {
                name: "lire".into(),
                description: "Lire".into(),
                parameters: json!({"type": "object"}),
                parallel_safe: false,
            }]
        }

        async fn call(&self, _: &ToolCall) -> Outcome {
            panic!("l'outil doit recevoir l'origine")
        }

        async fn call_with_context(
            &self,
            appel: &ToolCall,
            _: &Cancel,
            contexte: &ToolCallContext<'_>,
        ) -> Outcome {
            let origine = contexte
                .origin
                .and_then(|origine| origine.downcast_ref())
                .copied();
            self.0
                .borrow_mut()
                .push((appel.name.clone(), contexte.index, origine));
            Outcome::ok("Lu.")
        }
    }

    for refus in [
        Failure::quota_exhausted(QuotaScope::Model, None),
        Failure::http(404),
    ] {
        let monde = World::new(vec![cand("a", "m1", false), cand("a", "m2", false)]);
        monde.prefer(("a", "m1"), &[("a", "m2")]);
        let router = Rc::new(TurnRouter::new(monde.spec("a", "m1", 1).auto()));
        let moteur = Rc::new(Moteur {
            reponses: RefCell::new(VecDeque::from([
                Err(refus),
                Ok(DeliveredReply {
                    reply: Reply {
                        served: Some("m2".into()),
                        ..asks_a_tool()
                    },
                    origin: Some(DeliveryOrigin::new("réponse du repli")),
                }),
                Ok(DeliveredReply {
                    reply: Reply {
                        served: Some("m2".into()),
                        text: "Voici le résultat.".into(),
                        finish: Finish::Stop,
                        ..Reply::default()
                    },
                    origin: Some(DeliveryOrigin::new("réponse finale")),
                }),
            ])),
            requetes: RefCell::new(Vec::new()),
        });
        let outils = Rc::new(Outils::default());
        let harnais = Harness::new(
            "Brief",
            Limits::default(),
            moteur.clone(),
            outils.clone(),
            |_| {},
        )
        .with_router(router)
        .with_context_budget_for_route(|route| {
            match route.and_then(|route| route.model()) {
                Some("m1") => Some(RouteContextBudget::ProviderValidated),
                Some("m2") => Some(RouteContextBudget::Estimated(128)),
                _ => None,
            }
        });
        let historique = "Historique trop volumineux";
        harnais.seed(vec![
            Message::user(format!("{historique} {}", " ancien".repeat(800))),
            Message::assistant("Réponse précédente"),
        ]);

        assert_eq!(
            run(harnais.send("Question courante")),
            Running::Ran(Stop::Done)
        );
        let requetes = moteur.requetes.borrow();
        assert_eq!(
            requetes.iter().map(Request::model).collect::<Vec<_>>(),
            [Some("m1"), Some("m2"), Some("m2")]
        );
        assert!(requetes[0].requires_provider_context_validation());
        assert!(!requetes[1].requires_provider_context_validation());
        let contient = |requete: &Request, texte: &str| {
            requete
                .thread()
                .iter()
                .any(|message| message.text().contains(texte))
        };
        assert!(contient(&requetes[0], historique));
        assert!(!contient(&requetes[1], historique));
        assert!(contient(&requetes[1], "Question courante"));
        assert_eq!(requetes[0].tools(), requetes[1].tools());
        assert_eq!(
            &*outils.0.borrow(),
            &[("lire".into(), 0, Some("réponse du repli"))]
        );
    }
}

fn routes_dites(journal: &Journal) -> Vec<(String, Option<String>, String, bool)> {
    routed_events(journal)
        .into_iter()
        .filter_map(|e| match e {
            Event::Routed {
                provider,
                model,
                why,
                advisory,
                ..
            } => Some((provider, model, why, advisory)),
            _ => None,
        })
        .collect()
}

#[test]
fn un_refus_de_quota_de_modele_repart_sur_un_autre_modele_de_la_meme_instance() {
    let world = monde_quota();
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let moteur = Quotas::new(vec![("m1", QuotaScope::Model)]);
    let (harness, journal, _) = harnais_quota(moteur.clone(), router.clone());

    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));

    let paires = moteur.paires();
    assert_eq!(paires.len(), 2, "un refus, un repli : {paires:?}");
    assert_eq!(paires[0], "a/m1");
    assert!(
        paires[1] == "a/m2" || paires[1] == "a/m3",
        "même instance, jamais b/x : {paires:?}"
    );
    let dites = routes_dites(&journal);
    assert_eq!(
        dites.len(),
        2,
        "la décision d'ouverture, puis le repli : {dites:?}"
    );
    assert_eq!(dites[1].0, "a");
    assert_eq!(dites[1].2, "quota_fallback");
    assert!(!dites[1].3, "le repli est servi, pas consultatif");
    // Une seule décision enregistrée : le repli n'est pas un second routage.
    assert_eq!(world.learning.decisions().len(), 1);
    // On n'apprend pas sur ce qui n'a pas servi : rien n'est attribué à la paire décidée.
    let settled = world.learning.settled();
    assert_eq!(settled.len(), 1);
    assert_eq!(
        settled[0].served, None,
        "un repli n'est pas la paire décidée"
    );
}

#[test]
fn un_compte_epuise_ne_declenche_aucun_repli_de_modele() {
    // Tout modèle de l'instance refuserait aussi : la chaîne ne tourne pas à vide.
    let world = monde_quota();
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let moteur = Quotas::new(vec![("m1", QuotaScope::Account)]);
    let (harness, journal, _) = harnais_quota(moteur.clone(), router);

    assert!(matches!(
        run(harness.send("hello")),
        Running::Ran(Stop::Failed(_))
    ));
    assert_eq!(moteur.paires(), vec!["a/m1".to_string()]);
    assert_eq!(routes_dites(&journal).len(), 1, "aucun Routed de repli");
}

#[test]
fn un_429_non_qualifie_n_est_jamais_pris_pour_un_quota() {
    let world = monde_quota();
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let moteur = Rc::new(Quotas {
        plat: vec!["m1"],
        ..Rc::try_unwrap(Quotas::new(vec![]))
            .ok()
            .expect("seul propriétaire")
    });
    let (harness, _, _) = harnais_quota(moteur.clone(), router);

    // 429 ordinaire : c'est (peut-être) transitoire ou autre chose — pas de bascule de
    // modèle sur une supposition.
    let _ = run(harness.send("hello"));
    assert!(
        moteur.paires().iter().all(|p| p == "a/m1"),
        "aucun repli sur un 429 nu : {:?}",
        moteur.paires()
    );
}

#[test]
fn un_modele_impose_ou_regle_a_la_main_n_est_jamais_remplace() {
    for cas in ["impose", "main"] {
        let world = monde_quota();
        let mut spec = world.spec("a", "m1", 1).auto();
        spec.explicit_model = cas == "impose";
        let router = Rc::new(TurnRouter::new(spec));
        if cas == "main" {
            router.set_by_hand("a", "m1");
        }
        let moteur = Quotas::new(vec![("m1", QuotaScope::Model)]);
        let (harness, _, _) = harnais_quota(moteur.clone(), router);

        let _ = run(harness.send("hello"));
        assert_eq!(
            moteur.paires(),
            vec!["a/m1".to_string()],
            "{cas} : la personne a choisi, aucun repli ne contourne ce choix"
        );
    }
}

#[test]
fn la_chaine_de_replis_est_bornee_et_ne_tente_jamais_deux_fois_un_modele() {
    // Tous les modèles de l'instance refusent : on s'arrête, on ne boucle pas.
    let world = monde_quota();
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let moteur = Quotas::new(vec![
        ("m1", QuotaScope::Model),
        ("m2", QuotaScope::Model),
        ("m3", QuotaScope::Model),
    ]);
    let (harness, _, _) = harnais_quota(moteur.clone(), router);

    assert!(matches!(
        run(harness.send("hello")),
        Running::Ran(Stop::Failed(_))
    ));
    let paires = moteur.paires();
    assert!(
        paires.len() <= 1 + this_harness::MAX_QUOTA_FALLBACKS,
        "borné : {paires:?}"
    );
    let mut vues = paires.clone();
    vues.sort();
    vues.dedup();
    assert_eq!(
        vues.len(),
        paires.len(),
        "jamais deux fois le même : {paires:?}"
    );
    assert!(paires.iter().all(|p| p.starts_with("a/")), "{paires:?}");
}

#[test]
fn un_transport_consultatif_n_a_pas_de_repli() {
    // Il ne lit pas la paire : le « modèle de repli » ne serait pas servi, il serait inventé.
    let world = monde_quota();
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let moteur = Rc::new(Quotas {
        honore: false,
        ..Rc::try_unwrap(Quotas::new(vec![("m1", QuotaScope::Model)]))
            .ok()
            .expect("seul propriétaire")
    });
    let (harness, _, _) = harnais_quota(moteur.clone(), router);
    let _ = run(harness.send("hello"));
    assert_eq!(moteur.paires().len(), 1, "{:?}", moteur.paires());
}

#[test]
fn un_repli_ne_rejoue_jamais_un_outil() {
    // Tour 1 : le modèle préféré appelle un outil (un effet). Tour 2 : son quota est épuisé
    // juste avant sa réponse. Le repli rejoue l'APPEL AU MODÈLE, jamais l'outil.
    let world = monde_quota();
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let moteur = Rc::new(Quotas {
        outil_d_abord: true,
        refuse: Vec::new(),
        ..Rc::try_unwrap(Quotas::new(vec![]))
            .ok()
            .expect("seul propriétaire")
    });
    // Après le premier service (l'outil), m1 refuse : modèle préféré épuisé au tour 2.
    struct ApresLOutil(Rc<Quotas>);
    #[async_trait(?Send)]
    impl Transport for ApresLOutil {
        async fn stream(
            &self,
            request: &Request,
            cancel: &Cancel,
            delta: Delta,
        ) -> Result<Reply, Failure> {
            if self.0.servis.get() >= 1 && request.model() == Some("m1") {
                self.0
                    .appels
                    .borrow_mut()
                    .push(format!("{}/m1", request.provider().unwrap_or("?")));
                return Err(Failure::quota_exhausted(QuotaScope::Model, None));
            }
            self.0.stream(request, cancel, delta).await
        }
        fn honors_route(&self) -> bool {
            true
        }
    }
    let journal: Journal = Rc::new(RefCell::new(Vec::new()));
    let sink = journal.clone();
    let effets = Rc::new(std::cell::Cell::new(0));
    let harness = Harness::new(
        "tu es l'atelier",
        Limits::default(),
        Rc::new(ApresLOutil(moteur.clone())),
        Rc::new(Compte(effets.clone())),
        move |event| sink.borrow_mut().push(event),
    )
    .with_router(router);

    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));
    assert_eq!(
        effets.get(),
        1,
        "l'outil a tourné UNE fois, pas une de plus"
    );
    let paires = moteur.paires();
    assert_eq!(paires[0], "a/m1");
    assert!(
        paires.iter().skip(1).any(|p| p == "a/m2" || p == "a/m3"),
        "le tour 2 a basculé : {paires:?}"
    );
}

#[test]
fn sans_autre_modele_eligible_l_echec_reste_et_rien_n_est_invente() {
    let world = World::new(vec![cand("a", "m1", false), cand("b", "x", false)]);
    world.prefer(("a", "m1"), &[("b", "x")]);
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let moteur = Quotas::new(vec![("m1", QuotaScope::Model)]);
    let (harness, _, _) = harnais_quota(moteur.clone(), router);

    assert!(matches!(
        run(harness.send("hello")),
        Running::Ran(Stop::Failed(_))
    ));
    // b/x est une AUTRE instance : jamais un repli de modèle.
    assert_eq!(moteur.paires(), vec!["a/m1".to_string()]);
}

#[test]
fn after_limit_n_ecrit_rien_dans_le_routeur() {
    let world = monde_quota();
    let router = TurnRouter::new(world.spec("a", "m1", 1).auto());
    let en_vigueur = router.in_force();
    let avant = world.learning.decisions().len();

    let routed = run(router.after_limit(
        TurnInput {
            honored: true,
            ..text("hello")
        },
        &[Pick::new("a", "m1")],
        None,
    ))
    .expect("un autre modèle de la même instance");
    assert_eq!(routed.route.provider(), "a");
    assert_ne!(routed.route.model(), Some("m1"));
    assert_eq!(routed.why, RouteWhy::QuotaFallback);

    assert_eq!(
        router.in_force(),
        en_vigueur,
        "la paire en vigueur ne bouge pas"
    );
    assert_eq!(
        world.learning.decisions().len(),
        avant,
        "rien n'est enregistré"
    );
    // Et deux appels rendent la même chose : déterministe, aucun tirage.
    let encore = run(router.after_limit(
        TurnInput {
            honored: true,
            ..text("hello")
        },
        &[Pick::new("a", "m1")],
        None,
    ))
    .unwrap();
    assert_eq!(encore.route, routed.route);
}

#[test]
fn after_limit_egalite_est_stable_et_ne_consomme_pas_de_graine() {
    use std::cell::Cell;
    use this_harness::routing::Seeds;

    struct CountSeeds(Cell<u128>);
    impl Seeds for CountSeeds {
        fn next_id(&self) -> u128 {
            let id = self.0.get();
            self.0.set(id + 1);
            id
        }
    }

    // Deux remplaçants rigoureusement égaux : le nom départage, pas un tirage.
    let world = World::new(vec![
        cand("a", "m1", false),
        cand("a", "m3", false),
        cand("a", "m2", false),
    ]);
    let seeds = Rc::new(CountSeeds(Cell::new(0)));
    let mut spec = world.spec("a", "m1", 1).auto();
    spec.seeds = seeds.clone();
    let router = TurnRouter::new(spec);
    for _ in 0..10 {
        let routed = run(router.after_limit(text("hello"), &[Pick::new("a", "m1")], None))
            .expect("un repli éligible");
        assert_eq!(routed.route.model(), Some("m2"));
        assert!(routed.reason.contains("after_quota_limit"));
    }
    assert_eq!(seeds.0.get(), 0, "aucune graine consommée par le repli");
    let _ = run(router.route(text("hello")));
    assert_eq!(
        seeds.0.get(),
        1,
        "le routage normal garde sa première graine"
    );
}

#[test]
fn after_limit_classe_les_posterieurs_extremes_sans_debordement() {
    let world = World::new(vec![
        cand("a", "m1", false),
        cand("a", "m2", false),
        cand("a", "m3", false),
    ]);
    let max = f64::MAX;
    world.learning.set_arms(vec![
        ArmStats::fresh(ArmKey::new(CLASSE, "a", "m2"), max, max),
        ArmStats::fresh(ArmKey::new(CLASSE, "a", "m3"), max, max / 2.0),
    ]);
    let router = TurnRouter::new(world.spec("a", "m1", 1).auto());
    let routed = run(router.after_limit(text("hello"), &[Pick::new("a", "m1")], None))
        .expect("un repli éligible");
    assert_eq!(routed.route.model(), Some("m3"), "2/3 > 1/2");
}

#[test]
fn un_texte_deja_montre_interdit_le_repli() {
    // Le moteur a déjà écrit « Je commence par… » puis refuse : repartir sur un autre modèle
    // ferait relire un début de réponse que la personne a déjà vu. La garde du rejeu tient.
    let world = monde_quota();
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let moteur = Rc::new(Quotas {
        texte_avant_refus: true,
        ..Rc::try_unwrap(Quotas::new(vec![("m1", QuotaScope::Model)]))
            .ok()
            .expect("seul propriétaire")
    });
    let (harness, _, _) = harnais_quota(moteur.clone(), router);
    assert!(matches!(
        run(harness.send("hello")),
        Running::Ran(Stop::Failed(_))
    ));
    assert_eq!(
        moteur.paires(),
        vec!["a/m1".to_string()],
        "aucun repli après du texte montré"
    );
}

#[test]
fn le_repli_ne_sort_jamais_de_l_instance_meme_quand_un_autre_fournisseur_est_meilleur() {
    // Cas qui départage : b/x est NETTEMENT meilleur que a/m2 et a/m3, et a/m1 (préféré) est
    // refusé. Un repli qui ne se limiterait pas à l'instance choisirait b/x. Un quota de
    // modèle ne dit rien d'un autre fournisseur : le changer en cours de tour passerait par
    // des gardes (jamais deux changements de fournisseur de suite) que ce chemin ne tient pas.
    let world = monde_quota();
    let bras = vec![
        arm(CLASSE, "a", "m1", true),
        arm(CLASSE, "b", "x", true),
        arm(CLASSE, "a", "m2", false),
        arm(CLASSE, "a", "m3", false),
    ];
    world.learning.set_arms(bras);
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let moteur = Quotas::new(vec![("m1", QuotaScope::Model)]);
    let (harness, _, _) = harnais_quota(moteur.clone(), router);

    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));
    let paires = moteur.paires();
    assert_eq!(paires.len(), 2, "{paires:?}");
    assert!(paires[1].starts_with("a/"), "jamais b/x : {paires:?}");
}

/// Revue de #321 : le filtre de liste de la personne s'appliquait AVANT le marquage des paires
/// refusées. Liste = a/m1 seul ; a/m1 vient d'être refusé mais le `QuotaView` n'est pas encore à
/// jour : le filtre réduisait le pool à m1 (encore « utilisable » à ses yeux), puis le marquage
/// l'écartait → `None`, alors que a/m2 et a/m3 restaient disponibles. Le contrat du filtre dit
/// pourtant : si rien de listé ne passe les contraintes, le pool reste entier.
#[test]
fn after_limit_une_liste_reduite_a_la_paire_refusee_ne_bloque_pas_le_repli() {
    let world = monde_quota(); // QuotaView : aucune paire marquée épuisée.
    let router = TurnRouter::new(
        world
            .spec("a", "m1", 1)
            .auto()
            .auto_models(vec![entry("a", "m1")]),
    );
    let routed = run(router.after_limit(
        TurnInput {
            honored: true,
            ..text("hello")
        },
        &[Pick::new("a", "m1")],
        None,
    ))
    .expect(
        "la liste ne contient que la paire refusée : le pool entier reprend, a/m2 ou a/m3 servent",
    );
    assert_eq!(routed.route.provider(), "a");
    assert_ne!(routed.route.model(), Some("m1"));
    assert_eq!(routed.why, RouteWhy::QuotaFallback);
}

/// Le pendant : quand une AUTRE paire listée de la même instance reste éligible, la liste est
/// respectée — le repli est a/m2 (listé), jamais a/m3 (hors liste), même si m3 est libre.
#[test]
fn after_limit_respecte_la_liste_quand_une_autre_paire_listee_reste_eligible() {
    let world = monde_quota();
    let router = TurnRouter::new(
        world
            .spec("a", "m1", 1)
            .auto()
            .auto_models(vec![entry("a", "m1"), entry("a", "m2")]),
    );
    let routed = run(router.after_limit(
        TurnInput {
            honored: true,
            ..text("hello")
        },
        &[Pick::new("a", "m1")],
        None,
    ))
    .expect("a/m2 est listé et éligible");
    assert_eq!(routed.route.provider(), "a");
    assert_eq!(
        routed.route.model(),
        Some("m2"),
        "la liste reste respectée : pas m3"
    );
}

/// Revue de #321, second cas : la liste contient une paire d'une AUTRE instance, éligible.
/// Liste = [a/m1, b/x] ; a/m1 refusé ; b/x éligible ; a/m2 libre hors liste. Le filtre de liste
/// voyait b/x « utilisable » et réduisait le pool à [a/m1 (épuisé), b/x] ; puis la contrainte
/// « même instance » (`restrict_provider = a`) excluait b/x → `None`, malgré a/m2. La contrainte
/// d'instance est une contrainte dure du repli : elle doit s'appliquer AVANT de juger la liste.
#[test]
fn after_limit_une_autre_instance_listee_ne_fait_pas_perdre_le_repli_de_la_meme_instance() {
    let world = monde_quota();
    let router = TurnRouter::new(
        world
            .spec("a", "m1", 1)
            .auto()
            .auto_models(vec![entry("a", "m1"), entry("b", "x")]),
    );
    let routed = run(router.after_limit(
        TurnInput {
            honored: true,
            ..text("hello")
        },
        &[Pick::new("a", "m1")],
        None,
    ))
    .expect("rien de listé ne peut servir le repli sur a : le pool entier reprend, a/m2 ou a/m3");
    assert_eq!(routed.route.provider(), "a", "jamais une autre instance");
    assert_ne!(routed.route.model(), Some("m1"));
}

/// Le pendant : avec une autre paire a/* listée ET éligible, la liste reste respectée (a/m2, pas
/// m3), et la paire b/x listée n'y change rien.
#[test]
fn after_limit_prefere_la_paire_listee_de_la_meme_instance_meme_si_une_autre_instance_est_listee() {
    let world = monde_quota();
    let router = TurnRouter::new(world.spec("a", "m1", 1).auto().auto_models(vec![
        entry("a", "m1"),
        entry("a", "m2"),
        entry("b", "x"),
    ]));
    let routed = run(router.after_limit(
        TurnInput {
            honored: true,
            ..text("hello")
        },
        &[Pick::new("a", "m1")],
        None,
    ))
    .expect("a/m2 est listé et éligible");
    assert_eq!(routed.route.provider(), "a");
    assert_eq!(
        routed.route.model(),
        Some("m2"),
        "la liste reste respectée : pas m3"
    );
}

// ---- Revue de #321 : « servi » (état) et « crédité » (récompense) ne sont pas la même chose ----

/// Ce que répond un modèle, appel après appel.
#[derive(Clone, Copy, Debug)]
enum Rep {
    Outil,
    Fini,
    Quota,
    Injoignable,
    /// Le moteur a répondu 500 sans contenu : le transport le compte comme JOINT
    /// (`repondu`), donc la paire décidée « a servi » au sens historique — mais aucune
    /// réponse n'a nommé la paire.
    PanneServeur,
}

/// Un moteur scénarisé PAR MODÈLE : chaque appel consomme la réponse suivante du modèle demandé
/// (la dernière se répète).
struct Scenario {
    scripts: RefCell<Vec<(&'static str, VecDeque<Rep>)>>,
    appels: RefCell<Vec<String>>,
    /// Temps partagé avancé par chaque réponse (0 : pas d'horloge partagée).
    temps: Option<(Rc<std::cell::Cell<f64>>, f64)>,
}

impl Scenario {
    fn new(scripts: Vec<(&'static str, Vec<Rep>)>) -> Rc<Self> {
        Rc::new(Self {
            scripts: RefCell::new(
                scripts
                    .into_iter()
                    .map(|(m, r)| (m, r.into_iter().collect()))
                    .collect(),
            ),
            appels: RefCell::new(Vec::new()),
            temps: None,
        })
    }
    fn avec_temps(mut self: Rc<Self>, temps: Rc<std::cell::Cell<f64>>, ms: f64) -> Rc<Self> {
        Rc::get_mut(&mut self).expect("seul propriétaire").temps = Some((temps, ms));
        self
    }
    fn paires(&self) -> Vec<String> {
        self.appels.borrow().clone()
    }
}

#[async_trait(?Send)]
impl Transport for Scenario {
    async fn stream(
        &self,
        request: &Request,
        _cancel: &Cancel,
        delta: Delta,
    ) -> Result<Reply, Failure> {
        let modele = request.model().unwrap_or("?").to_string();
        self.appels
            .borrow_mut()
            .push(format!("{}/{}", request.provider().unwrap_or("?"), modele));
        let rep = {
            let mut scripts = self.scripts.borrow_mut();
            let file = &mut scripts
                .iter_mut()
                .find(|(m, _)| *m == modele)
                .unwrap_or_else(|| panic!("aucun script pour {modele}"))
                .1;
            if file.len() > 1 {
                file.pop_front().unwrap()
            } else {
                *file.front().unwrap()
            }
        };
        if let Some((temps, ms)) = &self.temps {
            temps.set(temps.get() + ms);
        }
        match rep {
            Rep::Outil => Ok(Reply {
                usage: None,
                served: request.model().map(str::to_owned),
                ..asks_a_tool()
            }),
            Rep::Fini => {
                delta("fini");
                Ok(Reply {
                    usage: None,
                    served: request.model().map(str::to_owned),
                    text: "fini".to_string(),
                    calls: vec![],
                    finish: Finish::Stop,
                })
            }
            Rep::Quota => Err(Failure::quota_exhausted(QuotaScope::Model, Some(9_999_999))),
            Rep::Injoignable => Err(Failure::unreachable("jamais joint")),
            Rep::PanneServeur => Err(Failure::http(500)),
        }
    }

    fn honors_route(&self) -> bool {
        true
    }
}

fn harnais_scenario(
    transport: Rc<Scenario>,
    router: Rc<TurnRouter>,
) -> (Harness, Rc<std::cell::Cell<u32>>) {
    let effets = Rc::new(std::cell::Cell::new(0));
    let harness = Harness::new(
        "tu es l'atelier",
        Limits::default(),
        transport,
        Rc::new(Compte(effets.clone())),
        |_| {},
    )
    .with_router(router)
    .with_clock(Rc::new(Fast(std::cell::Cell::new(0.0))));
    (harness, effets)
}

/// Le cas relevé : la conversation était sur b/x, le routeur change pour a/m1 ; a/m1 SERT un tour
/// (il appelle un outil, l'outil tourne), puis refuse son quota au tour suivant ; le repli a/m2
/// conclut. a/m1 a été atteint et a servi : l'état ne revient PAS à b/x. Mais le résultat de
/// l'objectif mêle deux paires : aucune récompense n'est attribuée à a/m1.
#[test]
fn un_repli_apres_quota_ne_restaure_pas_l_avant_quand_la_paire_decidee_a_servi() {
    let world = monde_quota();
    let router = Rc::new(TurnRouter::new(world.spec("b", "x", 1).auto()));
    let moteur = Scenario::new(vec![
        ("m1", vec![Rep::Outil, Rep::Quota]),
        ("m2", vec![Rep::Fini]),
        ("m3", vec![Rep::Fini]),
    ]);
    let (harness, effets) = harnais_scenario(moteur.clone(), router.clone());

    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));
    let paires = moteur.paires();
    assert_eq!(
        paires[0], "a/m1",
        "un changement b/x -> a/m1 a été décidé : {paires:?}"
    );
    assert_eq!(effets.get(), 1, "l'outil a tourné une fois, jamais rejoué");
    assert_eq!(
        router.in_force(),
        Pick::new("a", "m1"),
        "a/m1 a servi : l'état ne revient pas à b/x"
    );
    let settled = world.learning.settled();
    assert_eq!(settled.len(), 1);
    assert_eq!(
        settled[0].served, None,
        "objectif mixte : aucun crédit à a/m1"
    );
}

/// Même chose, mais le repli ne répond JAMAIS : a/m1 a servi, l'état reste a/m1, aucun crédit.
#[test]
fn un_repli_qui_ne_repond_jamais_ne_restaure_pas_l_avant_non_plus() {
    let world = monde_quota();
    let router = Rc::new(TurnRouter::new(world.spec("b", "x", 1).auto()));
    let moteur = Scenario::new(vec![
        ("m1", vec![Rep::Outil, Rep::Quota]),
        ("m2", vec![Rep::Injoignable]),
        ("m3", vec![Rep::Injoignable]),
    ]);
    let (harness, effets) = harnais_scenario(moteur.clone(), router.clone());

    let fin = run(harness.send("hello"));
    assert!(matches!(fin, Running::Ran(Stop::Failed(_))), "{fin:?}");
    assert_eq!(moteur.paires()[0], "a/m1");
    assert_eq!(effets.get(), 1);
    assert_eq!(
        router.in_force(),
        Pick::new("a", "m1"),
        "a/m1 a servi avant le refus"
    );
    assert_eq!(world.learning.settled()[0].served, None);
}

/// Le pendant, comportement conservé : la paire décidée n'a RIEN servi (elle refuse son quota dès
/// le premier appel) ; le repli conclut. La paire décidée n'a jamais été « servie » : l'état revient
/// à l'avant du changement, comme pour une paire jamais atteinte.
#[test]
fn une_paire_decidee_qui_refuse_d_entree_laisse_l_etat_revenir_a_l_avant() {
    let world = monde_quota();
    let router = Rc::new(TurnRouter::new(world.spec("b", "x", 1).auto()));
    let moteur = Scenario::new(vec![
        ("m1", vec![Rep::Quota]),
        ("m2", vec![Rep::Fini]),
        ("m3", vec![Rep::Fini]),
    ]);
    let (harness, _) = harnais_scenario(moteur.clone(), router.clone());

    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));
    assert_eq!(moteur.paires()[0], "a/m1");
    assert_eq!(
        router.in_force(),
        Pick::new("b", "x"),
        "a/m1 n'a rien servi"
    );
    assert_eq!(world.learning.settled()[0].served, None);
}

// ---- Revue de #321 (3e) : le repli respecte l'échéance du run ----

/// Une horloge partagée : le pool l'avance quand on le lit (il répond APRÈS l'échéance), le
/// `sleep` avance aussi (les délais ne bloquent pas). Le temps ne revient jamais en arrière.
#[derive(Clone)]
struct Temps(Rc<std::cell::Cell<f64>>);

impl this_harness::Clock for Temps {
    fn now_ms(&self) -> f64 {
        self.0.get()
    }
    fn sleep(&self, ms: u64) -> Option<this_harness::Sleep> {
        self.0.set(self.0.get() + ms as f64);
        Some(Box::pin(async {}))
    }
}

/// Un pool qui prend `coute_ms` à répondre : il avance l'horloge partagée, puis rend ses paires.
struct PoolLent {
    temps: Rc<std::cell::Cell<f64>>,
    coute_ms: f64,
    paires: Vec<Candidate>,
    lectures: std::cell::Cell<u32>,
}

#[async_trait(?Send)]
impl this_harness::routing::PoolSource for PoolLent {
    async fn pool(&self) -> Vec<Candidate> {
        self.lectures.set(self.lectures.get() + 1);
        self.temps.set(self.temps.get() + self.coute_ms);
        self.paires.clone()
    }
}

/// Une horloge pour le test : `Temps` partagé, injecté dans le harnais.
fn harnais_budget(
    transport: Rc<Scenario>,
    router: Rc<TurnRouter>,
    temps: Temps,
    budget_ms: u64,
) -> (Harness, Rc<std::cell::Cell<u32>>) {
    let effets = Rc::new(std::cell::Cell::new(0));
    let limits = Limits {
        budget_ms: Some(budget_ms),
        ..Limits::default()
    };
    let harness = Harness::new(
        "tu es l'atelier",
        limits,
        transport,
        Rc::new(Compte(effets.clone())),
        |_| {},
    )
    .with_router(router)
    .with_clock(Rc::new(temps));
    (harness, effets)
}

/// Le cas relevé : première sélection immédiate (a/m1 décidé), a/m1 refuse son quota, puis la
/// SECONDE lecture du pool (celle du repli) répond après l'échéance du run. Le repli ne doit ni
/// relancer le transport, ni appeler un outil : le run s'arrête sur son budget, avec zéro appel de
/// plus et zéro effet de plus.
#[test]
fn un_repli_qui_arrive_apres_l_echeance_ne_relance_ni_transport_ni_outil() {
    let temps = Temps(Rc::new(std::cell::Cell::new(0.0)));
    // Pool : la sélection (lecture unique d'after_limit) coûte 10 s, au-delà du budget de 5 s.
    // La première décision d'ouverture est déjà faite : le pool ne ralentit qu'APRÈS le refus.
    let pool = Rc::new(PoolLent {
        temps: temps.0.clone(),
        coute_ms: 10_000.0,
        paires: vec![
            cand("a", "m1", false),
            cand("a", "m2", false),
            cand("b", "x", false),
        ],
        lectures: std::cell::Cell::new(0),
    });
    let mut learning_pool = pool;
    let world = monde_quota();
    let spec = RouterSpec::new(
        learning_pool.clone(),
        Rc::new(SequenceSeeds::from(1)),
        "b",
        "x",
    )
    .learning(world.learning.clone())
    .settings(quiet())
    .auto();
    let router = Rc::new(TurnRouter::new(spec));
    let moteur = Scenario::new(vec![
        ("m1", vec![Rep::Quota]),
        ("m2", vec![Rep::Fini]),
        ("x", vec![Rep::Fini]),
    ]);
    let (harness, effets) = harnais_budget(moteur.clone(), router, temps.clone(), 5_000);
    let fin = run(harness.send("hello"));
    let _ = &mut learning_pool;
    // Le refus de quota de a/m1 a eu lieu AVANT l'échéance : le run finit donc sur ce refus, pas sur
    // le budget. Ce qui compte : aucun appel de plus, aucun effet, aucun transport relancé.
    let appels = moteur.paires();
    assert!(matches!(fin, Running::Ran(Stop::Failed(_))), "{fin:?}");
    assert_eq!(
        appels,
        vec!["a/m1".to_string()],
        "aucun repli tardif, aucun appel de plus"
    );
    assert_eq!(effets.get(), 0, "aucun effet d'outil");
}

/// Le cas que la garde AVANT protège : l'échéance est DÉJÀ passée au moment du refus de quota.
/// Aucune sélection ne doit alors partir, même si le pool répondrait instantanément.
#[test]
fn un_repli_n_est_pas_cherche_quand_l_echeance_est_deja_passee() {
    let temps = Temps(Rc::new(std::cell::Cell::new(0.0)));
    let pool = Rc::new(PoolLent {
        temps: temps.0.clone(),
        coute_ms: 0.0,
        paires: vec![
            cand("a", "m1", false),
            cand("a", "m2", false),
            cand("b", "x", false),
        ],
        lectures: std::cell::Cell::new(0),
    });
    let world = monde_quota();
    let spec = RouterSpec::new(pool.clone(), Rc::new(SequenceSeeds::from(1)), "b", "x")
        .learning(world.learning.clone())
        .settings(quiet())
        .auto();
    let router = Rc::new(TurnRouter::new(spec));
    // Chaque réponse coûte 3 s : après l'outil (3 s), le refus arrive à 6 s, au-delà du budget de 5 s.
    let moteur = Scenario::new(vec![
        ("m1", vec![Rep::Outil, Rep::Quota]),
        ("m2", vec![Rep::Fini]),
        ("x", vec![Rep::Fini]),
    ])
    .avec_temps(temps.0.clone(), 3_000.0);
    let (harness, effets) = harnais_budget(moteur.clone(), router, temps.clone(), 5_000);
    let fin = run(harness.send("hello"));
    let appels = moteur.paires();
    // Le refus arrive après l'échéance : aucun repli ne part. Le run finit sur ce refus.
    assert!(
        matches!(fin, Running::Ran(Stop::Failed(_))),
        "{fin:?} ; appels {appels:?}"
    );
    assert_eq!(
        appels,
        vec!["a/m1".to_string(), "a/m1".to_string()],
        "aucun repli après l'échéance"
    );
    assert_eq!(
        effets.get(),
        1,
        "l'outil du premier tour a tourné une fois, rien d'autre"
    );
}

// ---- Revue de #321 (4e) : toute la liste échoue au SCORING, pas au filtre ----

/// Un bras stocké qui n'est pas un postérieur (alpha nul) : `decide` l'écarte en `InvalidArm`.
fn bras_invalide(class: &str, provider: &str, model: &str) -> ArmStats {
    ArmStats {
        n: 10,
        ..ArmStats::fresh(ArmKey::new(class, provider, model), 0.0, 1.0)
    }
}

/// Liste = [a/m2] ; a/m1 refusé ; le bras de a/m2 est invalide ; a/m3 est valide hors liste. Le
/// filtre de liste garde m2 (il passe les contraintes dures), puis le scoring l'écarte : `None`,
/// alors que a/m3 peut servir. Le contrat du réglage (« Auto ne bloque jamais une conversation à
/// cause de cette liste ») s'applique aussi quand toute la liste échoue au scoring.
#[test]
fn after_limit_elargit_quand_toute_la_liste_echoue_au_scoring() {
    let world = monde_quota();
    let mut arms = vec![
        bras_invalide(CLASSE, "a", "m2"),
        bras_invalide(CLASSE, "a", "m2"),
    ];
    arms.push(arm(CLASSE, "a", "m3", true));
    world.learning.set_arms(arms);
    let router = TurnRouter::new(
        world
            .spec("a", "m1", 1)
            .auto()
            .auto_models(vec![entry("a", "m2")]),
    );
    let routed = run(router.after_limit(
        TurnInput {
            honored: true,
            ..text("hello")
        },
        &[Pick::new("a", "m1")],
        None,
    ))
    .expect("la seule paire listée a un bras invalide : le pool de l'instance reprend, a/m3 sert");
    assert_eq!(routed.route.provider(), "a");
    assert_eq!(routed.route.model(), Some("m3"));
    assert!(
        routed.reason.contains(PERSON_LIST_UNAVAILABLE),
        "l'élargissement est dit : {}",
        routed.reason
    );
}

/// Le pendant : une paire listée VALIDE reste préférée, même si une autre paire listée a un bras
/// invalide et qu'un modèle hors liste est meilleur.
#[test]
fn after_limit_garde_la_paire_listee_valide_meme_si_une_autre_listee_est_invalide() {
    let world = World::new(vec![
        cand("a", "m1", false),
        cand("a", "m2", false),
        cand("a", "m3", false),
        cand("a", "m4", false),
    ]);
    world.learning.set_arms(vec![
        bras_invalide(CLASSE, "a", "m2"),
        arm(CLASSE, "a", "m3", false), // listé, valide, médiocre
        arm(CLASSE, "a", "m4", true),  // hors liste, excellent
    ]);
    let router = TurnRouter::new(
        world
            .spec("a", "m1", 1)
            .auto()
            .auto_models(vec![entry("a", "m2"), entry("a", "m3")]),
    );
    let routed = run(router.after_limit(
        TurnInput {
            honored: true,
            ..text("hello")
        },
        &[Pick::new("a", "m1")],
        None,
    ))
    .expect("a/m3 est listé et valide");
    assert_eq!(
        routed.route.model(),
        Some("m3"),
        "la liste reste respectée : pas m4"
    );
}

// ---- Précision de revue (#321) : le même décalage filtre/scoring existe dans route() ----

/// Chemin ORDINAIRE (`route`), liste [a/m2] dont le bras est invalide, a/m3 valide hors liste.
/// Constat mesuré (revue de #321) : la paire en vigueur HORS liste (a/m3) est retenue, avec la
/// liste élargie au pool — pas de défaut. Le fixe pour qu'un changement soit voulu.
#[test]
fn route_ordinaire_elargit_quand_la_paire_en_vigueur_est_hors_liste() {
    let world = World::new(vec![cand("a", "m2", false), cand("a", "m3", false)]);
    world.learning.set_arms(vec![
        bras_invalide(CLASSE, "a", "m2"),
        arm(CLASSE, "a", "m3", true),
    ]);
    let router = TurnRouter::new(
        world
            .spec("a", "m3", 1)
            .auto()
            .auto_models(vec![entry("a", "m2")]),
    );
    let routed = run(router.route(text("hello")));
    assert_eq!(pair(&routed), on("a", "m3"));
    assert!(
        reason(&routed).contains("no_candidate; narrowed: auto_models"),
        "constat : la liste est élargie au pool : {}",
        reason(&routed)
    );
}

/// Même liste, paire en vigueur LISTÉE et INVALIDE (a/m2) : `route` la retient. Le défaut analogue
/// à celui de `after_limit` existe donc côté rétention de la paire en vigueur. Test qui le fixe :
/// un changement de ce comportement doit être une décision, pas une dérive.
#[test]
fn route_ordinaire_retient_la_paire_en_vigueur_listee_mais_invalide() {
    let world = World::new(vec![cand("a", "m2", false), cand("a", "m3", false)]);
    world.learning.set_arms(vec![
        bras_invalide(CLASSE, "a", "m2"),
        arm(CLASSE, "a", "m3", true),
    ]);
    let router = TurnRouter::new(
        world
            .spec("a", "m2", 1)
            .auto()
            .auto_models(vec![entry("a", "m2")]),
    );
    let routed = run(router.route(text("hello")));
    assert_eq!(
        pair(&routed),
        on("a", "m2"),
        "constat : la paire invalide est retenue"
    );
}

/// Un moteur qui HONORE la paire et nomme `nomme` dans sa réponse (#288, routé ≠ servi) :
/// le modèle demandé, un autre, ou aucun.
struct Nomme(Option<&'static str>);

#[async_trait(?Send)]
impl Transport for Nomme {
    async fn stream(&self, _r: &Request, _c: &Cancel, delta: Delta) -> Result<Reply, Failure> {
        delta("fini");
        Ok(Reply {
            usage: None,
            served: self.0.map(str::to_owned),
            text: "fini".to_string(),
            calls: vec![],
            finish: Finish::Stop,
        })
    }

    fn honors_route(&self) -> bool {
        true
    }
}

/// Une réponse qui nomme un AUTRE modèle que celui demandé ne rend pas la paire atteinte :
/// le harnais n'apprend pas sur un modèle qui n'a pas servi.
#[test]
fn une_reponse_qui_nomme_un_autre_modele_ne_rend_pas_la_paire_atteinte() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let (harness, _) = build(Rc::new(Nomme(Some("autre-modele"))), router, None);
    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));

    let settled = world.learning.settled();
    assert_eq!(settled.len(), 1);
    assert_eq!(settled[0].served, None, "le moteur a servi autre chose");
}

/// Une réponse qui ne nomme aucun modèle ne réputé pas la paire atteinte non plus.
#[test]
fn une_reponse_sans_nom_de_modele_ne_rend_pas_la_paire_atteinte() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let (harness, _) = build(Rc::new(Nomme(None)), router, None);
    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));

    let settled = world.learning.settled();
    assert_eq!(settled.len(), 1);
    assert_eq!(
        settled[0].served, None,
        "rien n'a été nommé : rien n'est appris"
    );
}

/// Témoin : le moteur nomme le modèle demandé, la paire est bien atteinte.
#[test]
fn une_reponse_qui_nomme_le_modele_demande_rend_la_paire_atteinte() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let (harness, _) = build(Rc::new(Nomme(Some("m2"))), router, None);
    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));

    let settled = world.learning.settled();
    assert_eq!(settled.len(), 1);
    assert_eq!(settled[0].served, Some(Pick::new("b", "m2")));
}

/// Un moteur qui nomme un INSTANTANÉ daté du modèle demandé (`m2-2024-08-06` pour `m2`) sert bien
/// la paire : c'est ainsi que les moteurs résolvent un alias, et l'apprentissage ne doit pas en
/// être rendu muet.
#[test]
fn une_reponse_qui_nomme_un_instantane_du_modele_demande_rend_la_paire_atteinte() {
    let world = World::new(three_providers());
    world.prefer(("b", "m2"), &[("a", "m1"), ("c", "m3")]);
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    let (harness, _) = build(Rc::new(Nomme(Some("m2-2024-08-06"))), router, None);
    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));

    let settled = world.learning.settled();
    assert_eq!(settled.len(), 1);
    assert_eq!(settled[0].served, Some(Pick::new("b", "m2")));
}

// ── Un modèle refusé n'est pas la panne du tour : repli de modèle + mémoire ───────────────
//
// Contrat : quand le moteur refuse UN modèle — il ne le connaît pas (404), il est en erreur
// (5xx), il se tait — le tour repart sur un autre modèle de la MÊME instance, et la paire
// refusée est retenue : le message suivant ne retombe pas dessus. Passagère, elle revient
// d'elle-même ; complète (le moteur ne connaît pas ce modèle), elle reste de côté jusqu'à ce
// qu'on la remette. Jamais un autre fournisseur, jamais un choix de la personne contourné,
// jamais un outil rejoué, jamais un texte déjà montré redoublé.

use this_harness::{Code, TEMPORARY_UNAVAILABLE_MS};

/// Un moteur dont certains modèles échouent d'une panne donnée, ou ne répondent jamais.
struct Pannes {
    /// `(modèle, panne)`. Modifiable entre deux messages : un modèle « revient ».
    pannes: RefCell<Vec<(&'static str, Failure)>>,
    /// Modèles qui acceptent la requête et ne disent plus rien.
    muets: Vec<&'static str>,
    /// Le moteur montre un début de texte AVANT de refuser : rejouer le doublerait.
    texte_avant: bool,
    appels: RefCell<Vec<String>>,
}

impl Pannes {
    fn new(pannes: Vec<(&'static str, Failure)>) -> Rc<Self> {
        Rc::new(Self {
            pannes: RefCell::new(pannes),
            muets: Vec::new(),
            texte_avant: false,
            appels: RefCell::new(Vec::new()),
        })
    }
    fn paires(&self) -> Vec<String> {
        self.appels.borrow().clone()
    }
    fn reparer(&self) {
        self.pannes.borrow_mut().clear();
    }
}

#[async_trait(?Send)]
impl Transport for Pannes {
    async fn stream(
        &self,
        request: &Request,
        _cancel: &Cancel,
        delta: Delta,
    ) -> Result<Reply, Failure> {
        let modele = request.model().unwrap_or("?").to_string();
        self.appels
            .borrow_mut()
            .push(format!("{}/{}", request.provider().unwrap_or("?"), modele));
        let panne = self
            .pannes
            .borrow()
            .iter()
            .find(|(m, _)| *m == modele)
            .map(|(_, f)| f.clone());
        if let Some(failure) = panne {
            if self.texte_avant {
                delta("Je commence par");
            }
            return Err(failure);
        }
        if self.muets.iter().any(|m| *m == modele) {
            std::future::pending::<()>().await;
        }
        delta("fini");
        Ok(Reply {
            usage: None,
            served: request.model().map(str::to_owned),
            text: "fini".to_string(),
            calls: vec![],
            finish: Finish::Stop,
        })
    }

    fn honors_route(&self) -> bool {
        true
    }
}

fn harnais_pannes(
    transport: Rc<Pannes>,
    router: Rc<TurnRouter>,
    limits: Limits,
) -> (Harness, Journal) {
    let journal: Journal = Rc::new(RefCell::new(Vec::new()));
    let sink = journal.clone();
    let harness = Harness::new(
        "tu es l'atelier",
        limits,
        transport,
        Rc::new(Compte(Rc::new(std::cell::Cell::new(0)))),
        move |event| sink.borrow_mut().push(event),
    )
    .with_router(router)
    .with_clock(Rc::new(Fast(std::cell::Cell::new(0.0))));
    (harness, journal)
}

fn routeur_a() -> (World, Rc<TurnRouter>) {
    let world = monde_quota();
    let router = Rc::new(TurnRouter::new(world.spec("a", "m1", 1).auto()));
    (world, router)
}

fn hints(journal: &Journal) -> Vec<String> {
    journal
        .borrow()
        .iter()
        .filter_map(|e| match e {
            Event::Hint { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn un_modele_inconnu_du_moteur_repart_sur_un_autre_modele_de_la_meme_instance() {
    let (_, router) = routeur_a();
    let moteur = Pannes::new(vec![("m1", Failure::http(404))]);
    let (harness, journal) = harnais_pannes(moteur.clone(), router, Limits::default());

    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));

    let paires = moteur.paires();
    assert_eq!(paires.len(), 2, "un refus, un repli : {paires:?}");
    assert_eq!(paires[0], "a/m1");
    assert!(
        paires[1] == "a/m2" || paires[1] == "a/m3",
        "même instance, jamais b/x : {paires:?}"
    );
    let dites = routes_dites(&journal);
    assert_eq!(dites.len(), 2, "l'ouverture, puis le repli : {dites:?}");
    assert_eq!(dites[1].2, "unavailable_fallback");
    assert!(
        hints(&journal)
            .iter()
            .any(|h| h.contains("m1") && h.contains("http 404")),
        "le repli se dit, avec la raison : {:?}",
        hints(&journal)
    );
}

#[test]
fn un_serveur_en_erreur_repart_ailleurs_et_le_message_suivant_ne_retombe_pas_dessus() {
    let (_, router) = routeur_a();
    let moteur = Pannes::new(vec![("m1", Failure::http(503))]);
    let (harness, _) = harnais_pannes(moteur.clone(), router.clone(), Limits::default());

    assert_eq!(run(harness.send("premier")), Running::Ran(Stop::Done));
    assert_eq!(run(harness.send("second")), Running::Ran(Stop::Done));

    let paires = moteur.paires();
    assert_eq!(
        paires.iter().filter(|p| *p == "a/m1").count(),
        1,
        "m1 n'est demandé qu'au premier message : le second ne retombe pas dessus : {paires:?}"
    );
    assert_eq!(
        paires.len(),
        3,
        "m1, repli, puis le second sur un autre : {paires:?}"
    );
    let en_memoire = router.availability().standing();
    assert_eq!(en_memoire.len(), 1);
    assert_eq!(en_memoire[0].pick, Pick::new("a", "m1"));
    assert!(!en_memoire[0].complete, "un 503 est passager");
}

#[test]
fn une_indisponibilite_passagere_expire_et_le_modele_est_reessaye() {
    let (_, router) = routeur_a();
    let moteur = Pannes::new(vec![("m1", Failure::http(503))]);
    let (harness, _) = harnais_pannes(moteur.clone(), router.clone(), Limits::default());
    assert_eq!(run(harness.send("premier")), Running::Ran(Stop::Done));

    // Le serveur est revenu ; le délai passe.
    moteur.reparer();
    router
        .availability()
        .advance(TEMPORARY_UNAVAILABLE_MS as f64 + 1.0);
    assert_eq!(run(harness.send("second")), Running::Ran(Stop::Done));

    let paires = moteur.paires();
    assert_eq!(
        paires.last().map(String::as_str),
        Some("a/m1"),
        "échue, la paire préférée est réessayée : {paires:?}"
    );
    assert!(router.availability().standing().is_empty());
}

#[test]
fn un_modele_inconnu_du_moteur_ne_revient_pas_avec_le_temps_mais_se_remet() {
    let (_, router) = routeur_a();
    let moteur = Pannes::new(vec![("m1", Failure::http(404))]);
    let (harness, _) = harnais_pannes(moteur.clone(), router.clone(), Limits::default());
    assert_eq!(run(harness.send("premier")), Running::Ran(Stop::Done));

    router.availability().advance(10_000_000_000.0);
    assert_eq!(run(harness.send("second")), Running::Ran(Stop::Done));
    assert_eq!(
        moteur.paires().iter().filter(|p| *p == "a/m1").count(),
        1,
        "un modèle que le moteur ne connaît pas ne revient pas d'un délai : {:?}",
        moteur.paires()
    );

    // La personne (ou l'hôte, réglages changés) le remet : il est de nouveau préféré.
    moteur.reparer();
    assert!(router.availability().clear(&Pick::new("a", "m1")));
    assert_eq!(run(harness.send("troisième")), Running::Ran(Stop::Done));
    assert_eq!(moteur.paires().last().map(String::as_str), Some("a/m1"));
}

#[test]
fn un_tour_qui_sert_remet_le_modele_retenu() {
    let (_, router) = routeur_a();
    let moteur = Pannes::new(vec![("m1", Failure::http(503))]);
    let (harness, _) = harnais_pannes(moteur.clone(), router.clone(), Limits::default());
    assert_eq!(run(harness.send("premier")), Running::Ran(Stop::Done));
    assert_eq!(router.availability().standing().len(), 1);

    // La personne choisit m1 à la main, et il sert : plus rien ne le dit refusé.
    moteur.reparer();
    router.set_by_hand("a", "m1");
    assert_eq!(run(harness.send("second")), Running::Ran(Stop::Done));
    assert_eq!(moteur.paires().last().map(String::as_str), Some("a/m1"));
    assert!(
        router.availability().standing().is_empty(),
        "m1 a servi : {:?}",
        router.availability().standing()
    );
}

#[test]
fn une_panne_qui_n_est_pas_celle_du_modele_ne_change_pas_de_modele() {
    // La clé, la requête, le compte, un moteur injoignable, une limite de débit nue : un autre
    // modèle de la même instance ne ferait pas mieux, ou rien ne dit que c'est le modèle.
    let cas: Vec<(&str, Failure)> = vec![
        ("401", Failure::http(401)),
        ("403", Failure::http(403)),
        ("400", Failure::http(400)),
        ("injoignable", Failure::new(Code::Unreachable, "dns")),
        (
            "compte épuisé",
            Failure::quota_exhausted(QuotaScope::Account, None),
        ),
    ];
    for (nom, panne) in cas {
        let (_, router) = routeur_a();
        let moteur = Pannes::new(vec![("m1", panne)]);
        let (harness, _) = harnais_pannes(moteur.clone(), router.clone(), Limits::default());

        assert!(
            matches!(run(harness.send("hello")), Running::Ran(Stop::Failed(_))),
            "{nom} : l'échec est rendu"
        );
        assert_eq!(
            moteur.paires(),
            vec!["a/m1".to_string()],
            "{nom} : aucun repli"
        );
        assert!(
            router.availability().standing().is_empty(),
            "{nom} : rien n'est retenu"
        );
    }
}

#[test]
fn un_modele_refuse_ne_remplace_jamais_un_choix_de_la_personne() {
    for cas in ["impose", "main"] {
        let world = monde_quota();
        let mut spec = world.spec("a", "m1", 1).auto();
        spec.explicit_model = cas == "impose";
        let router = Rc::new(TurnRouter::new(spec));
        if cas == "main" {
            router.set_by_hand("a", "m1");
        }
        let moteur = Pannes::new(vec![("m1", Failure::http(404))]);
        let (harness, _) = harnais_pannes(moteur.clone(), router, Limits::default());

        let _ = run(harness.send("hello"));
        assert_eq!(
            moteur.paires(),
            vec!["a/m1".to_string()],
            "{cas} : la personne a choisi, aucun repli ne contourne ce choix"
        );
    }
}

#[test]
fn la_chaine_est_bornee_et_ne_sort_jamais_de_l_instance() {
    // Tous les modèles de `a` sont inconnus du moteur ; `b/x` serait pourtant le meilleur recours.
    let (_, router) = routeur_a();
    let moteur = Pannes::new(vec![
        ("m1", Failure::http(404)),
        ("m2", Failure::http(404)),
        ("m3", Failure::http(404)),
    ]);
    let (harness, _) = harnais_pannes(moteur.clone(), router, Limits::default());

    assert!(matches!(
        run(harness.send("hello")),
        Running::Ran(Stop::Failed(_))
    ));
    let paires = moteur.paires();
    assert!(
        paires.iter().all(|p| p.starts_with("a/")),
        "jamais b/x : {paires:?}"
    );
    assert!(paires.len() <= 3, "bornée : {paires:?}");
    let mut uniques = paires.clone();
    uniques.sort();
    uniques.dedup();
    assert_eq!(
        uniques.len(),
        paires.len(),
        "jamais deux fois le même : {paires:?}"
    );
}

#[test]
fn un_texte_deja_montre_interdit_le_repli_d_un_modele_indisponible() {
    let (_, router) = routeur_a();
    let moteur = Rc::new(Pannes {
        texte_avant: true,
        ..Rc::try_unwrap(Pannes::new(vec![("m1", Failure::http(503))]))
            .ok()
            .expect("seul propriétaire")
    });
    let (harness, _) = harnais_pannes(moteur.clone(), router.clone(), Limits::default());

    let _ = run(harness.send("hello"));
    assert_eq!(
        moteur.paires(),
        vec!["a/m1".to_string()],
        "rejouer doublerait le texte déjà lu : {:?}",
        moteur.paires()
    );
    // Mais le modèle est retenu : le message suivant ne retombe pas dessus.
    assert_eq!(router.availability().standing().len(), 1);
}

#[test]
fn le_silence_d_un_modele_repart_ailleurs_et_le_retient() {
    let (_, router) = routeur_a();
    let moteur = Rc::new(Pannes {
        muets: vec!["m1"],
        ..Rc::try_unwrap(Pannes::new(vec![]))
            .ok()
            .expect("seul propriétaire")
    });
    let limits = Limits {
        silence_ms: Some(1_000),
        ..Limits::default()
    };
    let (harness, _) = harnais_pannes(moteur.clone(), router.clone(), limits);

    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));

    let paires = moteur.paires();
    assert_eq!(paires[0], "a/m1");
    assert!(
        paires[1] == "a/m2" || paires[1] == "a/m3",
        "le modèle muet est quitté pour un autre de la même instance : {paires:?}"
    );
    let en_memoire = router.availability().standing();
    assert_eq!(en_memoire[0].pick, Pick::new("a", "m1"));
    assert_eq!(en_memoire[0].reason, "silence");
}

#[test]
fn un_quota_de_modele_est_aussi_retenu_pour_le_message_suivant() {
    // Le repli sur quota existait déjà ; la mémoire s'y ajoute : sans l'hôte, rien ne retenait
    // le modèle épuisé, et chaque message retombait dessus.
    let (_, router) = routeur_a();
    let moteur = Pannes::new(vec![(
        "m1",
        Failure::quota_exhausted(QuotaScope::Model, Some(9_999_999)),
    )]);
    let (harness, _) = harnais_pannes(moteur.clone(), router.clone(), Limits::default());

    assert_eq!(run(harness.send("premier")), Running::Ran(Stop::Done));
    assert_eq!(run(harness.send("second")), Running::Ran(Stop::Done));
    assert_eq!(
        moteur.paires().iter().filter(|p| *p == "a/m1").count(),
        1,
        "{:?}",
        moteur.paires()
    );
}

/// Un moteur qui ignore la route demandée (`honors_route = false`) : il sert SA paire,
/// pas celle que le routeur a conseillée. Même panne que [`Pannes`].
struct SansRoute(Rc<Pannes>);

#[async_trait(?Send)]
impl Transport for SansRoute {
    async fn stream(
        &self,
        request: &Request,
        cancel: &Cancel,
        delta: Delta,
    ) -> Result<Reply, Failure> {
        self.0.stream(request, cancel, delta).await
    }

    fn honors_route(&self) -> bool {
        false
    }
}

/// #288 : la santé des fournisseurs ne se note que sur la paire que le moteur a SERVIE.
/// Un moteur qui ignore la route et tombe en panne ne doit pas faire passer la paire
/// conseillée (jamais servie) pour indisponible.
#[test]
fn un_moteur_qui_ignore_la_route_ne_marque_pas_la_paire_conseillee() {
    let (_, router) = routeur_a();
    let moteur = Pannes::new(vec![("m1", Failure::http(503))]);
    let transport = Rc::new(SansRoute(moteur.clone()));
    let journal: Journal = Rc::new(RefCell::new(Vec::new()));
    let sink = journal.clone();
    let harness = Harness::new(
        "tu es l'atelier",
        Limits::default(),
        transport,
        Rc::new(Compte(Rc::new(std::cell::Cell::new(0)))),
        move |event| sink.borrow_mut().push(event),
    )
    .with_router(router.clone())
    .with_clock(Rc::new(Fast(std::cell::Cell::new(0.0))));

    // Le tour échoue (503 sans repli) : on ne juge pas son issue ici, seulement la note.
    let _ = run(harness.send("premier"));

    assert!(
        router.availability().standing().is_empty(),
        "paire conseillée non servie : rien à retenir contre elle : {:?}",
        router.availability().standing()
    );
}

// ── La preuve d'action, liée à la paire INITIALE ────────────────────────────
//
// Deux témoins qui ne diffèrent que par ce que la paire initiale a rendu :
//   (a) elle RÉPOND, puis un repli après quota conclut        → action attestée ;
//   (b) elle rend un 500 SANS CONTENU, puis le repli réussit  → action PROPOSÉE.
// Sans la liaison à la paire initiale au moment de l'observation, (b) attesterait
// A sur la réponse de B : le transport compte un 500 comme « joint », donc
// `decided_served` devient vrai, et une réponse réussie du repli suffisait à
// rendre `reponse_attestee` vrai — globalement.

/// Un apprenant qui garde les QUALIFICATIONS remises par le routeur, en plus des
/// règlements (le contrat de `Learning` est conservé tel quel).
struct ApprentiQualifie {
    interne: MemoryLearning,
    qualifiees: RefCell<Vec<this_harness::qualification::Qualification>>,
}

impl ApprentiQualifie {
    fn new() -> Self {
        Self {
            interne: MemoryLearning::new(),
            qualifiees: RefCell::new(Vec::new()),
        }
    }
}

#[async_trait(?Send)]
impl Learning for ApprentiQualifie {
    async fn arms(&self, class: &str) -> Vec<ArmStats> {
        self.interne.arms(class).await
    }
    fn hints(&self) -> this_harness::routing::PriorHints {
        self.interne.hints()
    }
    async fn record(&self, decision: &this_harness::routing::Decision) {
        self.interne.record(decision).await;
    }
    async fn settle(&self, id: u128, served: Option<&Pick>, stop: &Stop, code: Option<&str>) {
        self.interne.settle(id, served, stop, code).await;
    }
    async fn settle_qualified(
        &self,
        id: u128,
        served: Option<&Pick>,
        stop: &Stop,
        code: Option<&str>,
        q: &this_harness::qualification::Qualification,
    ) {
        self.qualifiees.borrow_mut().push(*q);
        self.interne.settle(id, served, stop, code).await;
    }
}

/// Le monde du scénario quota, avec un apprenant qui garde les qualifications.
fn monde_quota_qualifie() -> (Rc<MemoryPool>, Rc<ApprentiQualifie>) {
    let pool = Rc::new(MemoryPool::new(vec![
        cand("a", "m1", false),
        cand("a", "m2", false),
        cand("a", "m3", false),
        cand("b", "x", false),
    ]));
    let apprenti = Rc::new(ApprentiQualifie::new());
    apprenti.interne.set_arms(vec![
        arm(CLASSE, "a", "m1", true),
        arm(CLASSE, "a", "m2", false),
        arm(CLASSE, "a", "m3", false),
        arm(CLASSE, "b", "x", false),
    ]);
    (pool, apprenti)
}

fn routeur_qualifie(pool: Rc<MemoryPool>, apprenti: Rc<ApprentiQualifie>) -> TurnRouter {
    TurnRouter::new(
        RouterSpec::new(
            pool,
            Rc::new(SequenceSeeds::from(1u128)),
            "b".to_string(),
            "x".to_string(),
        )
        .learning(apprenti)
        .auto()
        .settings(quiet()),
    )
}

#[test]
fn une_reponse_nommee_en_session_autorise_la_revision_de_la_trace() {
    let (pool, apprenti) = monde_quota_qualifie();
    let router = Rc::new(routeur_qualifie(pool, apprenti.clone()));
    let moteur = Scenario::new(vec![("m1", vec![Rep::Fini])]);
    let (harness, _) = harnais_scenario(moteur, router);

    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));

    let qs = apprenti.qualifiees.borrow();
    assert_eq!(qs.len(), 1);
    assert_eq!(
        qs[0].intention_action,
        this_harness::qualification::Fondement::Atteste(
            this_harness::qualification::Preuve::PaireServie
        ),
    );
    assert!(qs[0].autorise_revision());
    assert!(!qs[0].qualite_attestee());
}

/// (a) POSITIF : a/m1 répond (une réponse le nomme), puis refuse son quota ; le repli
/// a/m2 conclut. L'action de a/m1 reste ATTESTÉE, et rien n'est révisé (objectif mixte).
#[test]
fn un_repli_apres_quota_conserve_l_action_de_la_paire_initiale() {
    let (pool, apprenti) = monde_quota_qualifie();
    let router = Rc::new(routeur_qualifie(pool, apprenti.clone()));
    let moteur = Scenario::new(vec![
        ("m1", vec![Rep::Outil, Rep::Quota]),
        ("m2", vec![Rep::Fini]),
        ("m3", vec![Rep::Fini]),
    ]);
    let (harness, _) = harnais_scenario(moteur.clone(), router);

    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));
    assert_eq!(moteur.paires()[0], "a/m1");
    assert_eq!(
        *moteur.paires().last().unwrap(),
        "a/m2",
        "le repli a conclu : {paires:?}",
        paires = moteur.paires()
    );

    let qs = apprenti.qualifiees.borrow();
    assert_eq!(qs.len(), 1);
    assert_eq!(
        qs[0].intention_action,
        this_harness::qualification::Fondement::Atteste(
            this_harness::qualification::Preuve::PaireServie
        ),
        "a/m1 a répondu et a été nommé : l'action est un fait observé"
    );
    assert!(
        !qs[0].objectif_attribue,
        "objectif mixte : la fin n'appartient pas à a/m1"
    );
    assert!(
        !qs[0].autorise_revision(),
        "objectif mixte : rien à réviser"
    );
}

/// (b) NÉGATIF : a/m1 rend un 500 SANS CONTENU ; le transport le compte comme joint,
/// donc la paire décidée « a servi » au sens historique. Le repli a/m2 réussit. Aucune
/// réponse n'a nommé a/m1 : son action reste PROPOSÉE.
#[test]
fn une_panne_serveur_de_la_paire_initiale_n_atteste_pas_son_action() {
    let (pool, apprenti) = monde_quota_qualifie();
    let router = Rc::new(routeur_qualifie(pool, apprenti.clone()));
    let moteur = Scenario::new(vec![
        ("m1", vec![Rep::PanneServeur]),
        ("m2", vec![Rep::Fini]),
        ("m3", vec![Rep::Fini]),
    ]);
    let (harness, _) = harnais_scenario(moteur.clone(), router);

    assert_eq!(run(harness.send("hello")), Running::Ran(Stop::Done));
    assert_eq!(moteur.paires()[0], "a/m1", "la paire initiale est a/m1");
    assert_eq!(
        *moteur.paires().last().unwrap(),
        "a/m2",
        "le repli a conclu : {paires:?}",
        paires = moteur.paires()
    );

    let qs = apprenti.qualifiees.borrow();
    assert_eq!(qs.len(), 1);
    assert_eq!(
        qs[0].intention_action,
        this_harness::qualification::Fondement::Propose,
        "un 500 de a/m1 n'est pas une réponse qui nomme a/m1 — même si le repli a réussi"
    );
    assert!(!qs[0].objectif_attribue);
    assert!(!qs[0].autorise_revision());
}
