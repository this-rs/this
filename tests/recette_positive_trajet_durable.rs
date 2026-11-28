//! RECETTE POSITIVE — révision depuis `Learning::settle` du routeur, APRÈS un tour
//! RÉELLEMENT servi ; rejeu de la DÉFINITION EXACTE. PRÉPARÉE, NON poussée : dépend
//! d'`EngramManager::attach_substrate_natif` (Obrain #441, tête `9346b6e2`).
//!
//! Corrige les trois bloquants de la relecture :
//! - `Reply.served` est un NOM DE MODÈLE comparé à `Request::model()` (`session.rs`),
//!   donc le tour 1 sert EXACTEMENT `request.model()` (jamais `a/m1`), le tour 2 `None` ;
//! - le hook `Rappel` n'est attaché QU'AU harnais du tour 2 : il rend le contexte dès
//!   son PREMIER appel local (pas de compteur 0 puis <2) ;
//! - le contexte sérialise les membres en `NodeId(...)` (pas en u64), et l'assertion
//!   est STRUCTURÉE sur `Message::System` avec la représentation IDENTIQUE.
#![cfg(all(
    feature = "obrain",
    feature = "obrain-cognitive",
    feature = "harness-seeds"
))]

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;

use async_trait::async_trait;
use futures::executor::block_on;

use obrain_cognitive::engram::traits::InMemoryVectorIndex;
use obrain_cognitive::engram::{
    EngramId, EngramManager, EngramManagerConfig, ObservationId, ObservationOutcome, SourceRevision,
};
use obrain_common::types::NodeId;
use obrain_core::graph::GraphStoreMut;
use obrain_substrate::SubstrateStore;
use this::harness_seeds::SeedsDurables;
use this::server::ServerBuilder;
use this::storage::ObrainStore;
use this_agent::Stop;
use this_harness::routing::{
    ArmStats, Candidate, Capabilities, Decision, Learning, MemoryPool, Pick, PriorHints,
    RouterSpec, RoutingSettings, TurnRouter,
};
use this_harness::{
    Cancel, Delta, Failure, Finish, Harness, Limits, Message, Outcome, Reply, Request, Running,
    ToolCall, ToolSpec, Toolbox, Transport, TurnContext,
};

// ── Transport scripté SEUL : `served` = le modèle DEMANDÉ (jamais « a/m1 »). ──
struct Script {
    servi: RefCell<VecDeque<bool>>,
    seen: RefCell<Vec<Request>>,
}

impl Script {
    fn neuf(servi: Vec<bool>) -> Rc<Self> {
        Rc::new(Self {
            servi: RefCell::new(servi.into()),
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
        let sert = self.servi.borrow_mut().pop_front().unwrap_or(false);
        // `served` est comparé à `Request::model()` : on rend EXACTEMENT ce modèle.
        let served = sert.then(|| request.model().map(str::to_owned)).flatten();
        let r = Reply {
            usage: None,
            served,
            text: "ok".to_string(),
            calls: vec![],
            finish: Finish::Stop,
        };
        delta(&r.text);
        Ok(r)
    }
    fn honors_route(&self) -> bool {
        true
    }
}

struct Tools;
#[async_trait(?Send)]
impl Toolbox for Tools {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![]
    }
    async fn call(&self, _c: &ToolCall) -> Outcome {
        Outcome::ok("ok")
    }
}

// ── Learning du routeur : forme + révise sur un tour RÉELLEMENT servi. ──
struct Formation {
    manager: Rc<EngramManager>,
    membres: Vec<NodeId>,
    nouveau: NodeId,
    engram: RefCell<Option<EngramId>>,
    recus: RefCell<Vec<(u128, bool)>>,
    appliques: RefCell<Vec<(u128, u64)>>,
}

#[async_trait(?Send)]
impl Learning for Formation {
    async fn arms(&self, _c: &str) -> Vec<ArmStats> {
        Vec::new()
    }
    fn hints(&self) -> PriorHints {
        PriorHints::new()
    }
    async fn record(&self, _d: &Decision) {}
    async fn settle(&self, id: u128, served: Option<&Pick>, _stop: &Stop, _c: Option<&str>) {
        self.recus.borrow_mut().push((id, served.is_some()));
        if served.is_none() {
            return; // aucun effet sans paire réellement servie
        }
        let obs = ObservationId::from_u128(id); // identité = K alloué
        let engram_id = {
            let mut e = self.engram.borrow_mut();
            match *e {
                Some(x) => x,
                None => {
                    let x = self.manager.store().form(&self.membres).expect("former");
                    *e = Some(x);
                    x
                }
            }
        };
        let src = self
            .manager
            .observation_revision(engram_id)
            .expect("révision");
        let (issue, _) = self
            .manager
            .revise_with_id(obs, engram_id, &[self.nouveau], 0.5, SourceRevision(src))
            .expect("révision");
        if let ObservationOutcome::Applied { revision, .. } = issue {
            self.appliques.borrow_mut().push((id, revision));
        }
    }
}

// ── TurnContext du tour 2 : re-lit le manager ROUVERT, injecte les `NodeId(...)`. ──
struct Rappel {
    manager: Rc<EngramManager>,
    cue: NodeId,
    contenu: RefCell<Option<String>>,
}

impl Rappel {
    fn contenu(&self) -> Option<String> {
        self.contenu.borrow().clone()
    }
}

#[async_trait(?Send)]
impl TurnContext for Rappel {
    async fn before_turn(&self, _t: &[Message]) -> Option<String> {
        // Premier appel LOCAL (ce harnais n'existe que pour le tour 2) : on rend le
        // contexte tout de suite — pas de compteur qui laisserait passer le tour.
        if self.contenu.borrow().is_none() {
            let premier = self.manager.recall(&[self.cue], 5).into_iter().next()?;
            let membres: Vec<NodeId> = premier.engram.ensemble.iter().map(|(n, _)| *n).collect();
            *self.contenu.borrow_mut() = Some(format!(
                "souvenir: engramme {:?} membres {:?}",
                premier.engram_id, membres
            ));
        }
        self.contenu.borrow().clone()
    }
}

fn manager_natif(store: &Arc<SubstrateStore>) -> EngramManager {
    let m = EngramManager::new(
        EngramManagerConfig::default(),
        Arc::new(InMemoryVectorIndex::new()),
    );
    m.attach_substrate_natif(Arc::clone(store));
    m
}

fn routeur(seeds: SeedsDurables, formation: Rc<Formation>) -> TurnRouter {
    let cap = || Capabilities {
        tools: true,
        images: false,
        reasoning: false,
        context_window: Some(200_000),
    };
    TurnRouter::new(
        RouterSpec::new(
            Rc::new(MemoryPool::new(vec![
                Candidate::new("a", "m1", cap()),
                Candidate::new("b", "m2", cap()),
            ])),
            Rc::new(seeds),
            "a",
            "m1",
        )
        .learning(formation)
        .auto()
        .settings(RoutingSettings {
            exploration_epsilon: 0.0,
            ..Default::default()
        }),
    )
}

fn harnais(
    transport: Rc<Script>,
    recorder: this::server::host::HostRecorder,
    routeur: TurnRouter,
    rappel: Option<Rc<Rappel>>,
) -> Harness {
    let h = Harness::new(
        "tu es l'atelier",
        Limits::default(),
        transport,
        Rc::new(Tools),
        |_| {},
    )
    .with_recorder(Rc::new(recorder))
    .with_router(Rc::new(routeur));
    match rappel {
        Some(r) => h.with_turn_context(r),
        None => h,
    }
}

#[test]
fn recette_learning_du_routeur_apuie_sur_tour_servi_et_rejeu_identique() {
    let td = tempfile::tempdir().unwrap();
    let chemin = td.path().join("kb");
    let k = td.path().join("k");

    // ── Session 1 : tour 1 SERVI ─────────────────────────────────────────────
    let (engram_id, k1, nouveau) = {
        let obrain = ObrainStore::open(&chemin).expect("store");
        let substrate = obrain.db().substrate_handle().expect("substrat");
        let host = ServerBuilder::new()
            .with_obrain_store(Arc::clone(&obrain))
            .without_write_fencing()
            .build_host()
            .expect("host");
        let recorder = host.harness_recorder().expect("recorder");
        let manager = Rc::new(manager_natif(&substrate));

        let m1 = substrate.create_node(&["membre"]);
        let m2 = substrate.create_node(&["membre"]);
        let nouveau = substrate.create_node(&["membre"]);

        let formation = Rc::new(Formation {
            manager: Rc::clone(&manager),
            membres: vec![m1, m2],
            nouveau,
            engram: RefCell::new(None),
            recus: RefCell::new(Vec::new()),
            appliques: RefCell::new(Vec::new()),
        });
        let seeds = SeedsDurables::ouvrir(k.clone()).expect("K durable");
        let routeur = routeur(seeds, Rc::clone(&formation));
        let transport = Script::neuf(vec![true]); // tour 1 : modèle SERVI
        let h = harnais(transport, recorder, routeur, None);
        let running = block_on(h.send("premier tour"));
        assert!(
            matches!(running, Running::Ran(_)),
            "le premier tour doit RÉELLEMENT tourner : {running:?}"
        );

        let recus = formation.recus.borrow();
        assert!(
            recus.iter().any(|(_, p)| *p),
            "échec obligatoire si l'attribution `served` manque : {recus:?}"
        );
        let k1 = recus
            .iter()
            .find(|(_, p)| *p)
            .map(|(id, _)| *id)
            .expect("K");
        drop(recus);
        assert_eq!(
            *formation.appliques.borrow(),
            vec![(k1, 1)],
            "exactement une révision publiée au tour servi"
        );
        assert_eq!(ObservationId::from_u128(k1).as_u128(), k1);

        let engram_id = manager
            .store()
            .list()
            .into_iter()
            .next()
            .expect("engramme")
            .id;
        assert_eq!(manager.observation_revision(engram_id).expect("rév"), 1);

        obrain.commit_wal().expect("flush");
        (engram_id, k1, nouveau)
    };

    // ── Session 2 : réouverture ; tour 2 NON servi, contexte = membre exact ──
    let obrain = ObrainStore::open(&chemin).expect("store 2");
    let substrate = obrain.db().substrate_handle().expect("substrat 2");
    let host = ServerBuilder::new()
        .with_obrain_store(Arc::clone(&obrain))
        .without_write_fencing()
        .build_host()
        .expect("host 2");
    let recorder = host.harness_recorder().expect("recorder 2");
    let manager = Rc::new(manager_natif(&substrate));

    assert_eq!(
        manager.observation_revision(engram_id).expect("rév relue"),
        1,
        "la révision survit à la réouverture"
    );

    let rappel = Rc::new(Rappel {
        manager: Rc::clone(&manager),
        cue: nouveau,
        contenu: RefCell::new(None),
    });
    let formation = Rc::new(Formation {
        manager: Rc::clone(&manager),
        membres: vec![],
        nouveau,
        engram: RefCell::new(Some(engram_id)),
        recus: RefCell::new(Vec::new()),
        appliques: RefCell::new(Vec::new()),
    });
    let seeds = SeedsDurables::ouvrir(k).expect("K durable 2");
    let routeur = routeur(seeds, Rc::clone(&formation));
    let transport = Script::neuf(vec![false]); // tour 2 : modèle NON servi
    let h = harnais(
        transport.clone(),
        recorder,
        routeur,
        Some(Rc::clone(&rappel)),
    );
    let running = block_on(h.send("second tour"));
    assert!(
        matches!(running, Running::Ran(_)),
        "le second tour doit RÉELLEMENT tourner : {running:?}"
    );

    // ZÉRO EFFET : settle(served=None) → rien publié, révision inchangée.
    assert!(
        formation.recus.borrow().iter().any(|(_, p)| !*p),
        "le tour non servi doit être réglé avec served=None"
    );
    assert!(
        formation.appliques.borrow().is_empty(),
        "aucun effet sans paire servie"
    );
    assert_eq!(manager.observation_revision(engram_id).expect("rév 2"), 1);

    // ASSERTION STRUCTURÉE : `Message::System` identique au contexte injecté, dont
    // la représentation contient le membre révisé EXACT `NodeId(nouveau)`.
    let contenu = {
        let c = rappel
            .contenu()
            .expect("le contexte du tour 2 a été produit");
        assert!(
            c.contains(&format!("{nouveau:?}")),
            "le contexte doit porter le membre exact {nouveau:?}, vu {c}"
        );
        c
    };
    let attendu = Message::system(contenu);
    let thread = transport.seen.borrow()[0].thread(); // 1 seule requête : ce harnais = tour 2
    assert!(
        thread.contains(&attendu),
        "Request::thread doit contenir {attendu:?}, vu {thread:?}"
    );

    // REJEU IDEMPOTENT : DÉFINITION EXACTE (même obs=K1, même membre `nouveau`, rev 0).
    let (rejeu, _) = manager
        .revise_with_id(
            ObservationId::from_u128(k1),
            engram_id,
            &[nouveau],
            0.5,
            SourceRevision(0),
        )
        .expect("rejeu");
    assert!(
        matches!(rejeu, ObservationOutcome::Replayed { .. }),
        "rejeu idempotent attendu, obtenu {rejeu:?}"
    );
    assert_eq!(
        manager.observation_revision(engram_id).expect("rév finale"),
        1
    );
}
