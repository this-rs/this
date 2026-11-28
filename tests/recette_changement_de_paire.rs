//! RECETTE — changement RÉEL de paire fournisseur/modèle entre formation et rappel,
//! après fermeture/réouverture du magasin durable, et contrat des six paires
//! (`this_harness::qualification`) sur le chemin `Learning::record`/`settle`.
//!
//! Session 1 : paire `a/m1`, tour SERVI, révision durable autorisée par la qualification.
//! Session 2 (réouverture) : paire par défaut `b/m2` ; le SECOND transport reçoit une requête
//! adressée à `m2` et le contexte rappelle la trace apprise sous `m1`. Un tour dont le modèle
//! effectivement servi DIVERGE de celui demandé n'attribue rien. Le rejeu exact de K1 reste
//! idempotent. Le cloisonnement par périmètre n'est PAS exercé ici (`EngramManager::recall`
//! n'a pas de périmètre) : il relève de `rappel_cloisonne`.
#![cfg(all(
    feature = "obrain",
    feature = "obrain-cognitive",
    feature = "harness-seeds"
))]

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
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
use this_harness::qualification::{Fondement, Qualification};
use this_harness::routing::{
    ArmStats, Candidate, Capabilities, Decision, Learning, MemoryPool, Pick, PriorHints,
    RouterSpec, RoutingSettings, TurnRouter,
};
use this_harness::{
    Cancel, Delta, Failure, Finish, Harness, Limits, Message, Outcome, Reply, Request, Running,
    ToolCall, ToolSpec, Toolbox, Transport, TurnContext,
};

#[derive(Clone, Copy)]
enum Servi {
    /// Le modèle demandé est servi.
    Demande,
    /// Un AUTRE modèle que celui demandé est servi.
    Autre,
    /// Aucun modèle servi.
    Rien,
}

// ── Transport scripté SEUL : `served` = le modèle DEMANDÉ (jamais « a/m1 »). ──
struct Script {
    servi: RefCell<VecDeque<Servi>>,
    seen: RefCell<Vec<Request>>,
}

impl Script {
    fn neuf(servi: Vec<Servi>) -> Rc<Self> {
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
        let mode = self.servi.borrow_mut().pop_front().unwrap_or(Servi::Rien);
        // `served` est comparé à `Request::model()` : on rend EXACTEMENT ce modèle.
        let served = match mode {
            Servi::Demande => request.model().map(str::to_owned),
            Servi::Autre => Some("modele-etranger".to_string()),
            Servi::Rien => None,
        };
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
    decisions: RefCell<HashMap<u128, Decision>>,
    qualifs: RefCell<Vec<(u128, Qualification)>>,
}

#[async_trait(?Send)]
impl Learning for Formation {
    async fn arms(&self, _c: &str) -> Vec<ArmStats> {
        Vec::new()
    }
    fn hints(&self) -> PriorHints {
        PriorHints::new()
    }
    async fn record(&self, d: &Decision) {
        self.decisions.borrow_mut().insert(d.id, d.clone());
    }
    async fn settle(&self, _id: u128, _s: Option<&Pick>, _stop: &Stop, _c: Option<&str>) {}
    // Point de passage RÉEL : la qualification est calculée par le routeur.
    async fn settle_qualified(
        &self,
        id: u128,
        served: Option<&Pick>,
        _stop: &Stop,
        _code: Option<&str>,
        q: &Qualification,
    ) {
        self.recus.borrow_mut().push((id, served.is_some()));
        self.qualifs.borrow_mut().push((id, *q));
        if !q.autorise_revision() {
            return; // sans action attestée (servie, appliquée), aucune révision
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

fn routeur(seeds: SeedsDurables, formation: Rc<Formation>, defaut: (&str, &str)) -> TurnRouter {
    let cap = || Capabilities {
        tools: true,
        images: false,
        reasoning: false,
        context_window: Some(200_000),
    };
    TurnRouter::new(
        RouterSpec::new(
            // La paire par défaut est la SEULE éligible : changer de paire, c'est changer de pool
            // (fournisseur retiré, modèle remplacé), comme après un changement de configuration.
            Rc::new(MemoryPool::new(vec![Candidate::new(
                defaut.0,
                defaut.1,
                cap(),
            )])),
            Rc::new(seeds),
            defaut.0,
            defaut.1,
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
fn changement_de_paire_entre_formation_et_rappel_apres_reouverture() {
    let td = tempfile::tempdir().unwrap();
    let chemin = td.path().join("kb");
    let k = td.path().join("k");

    // ── Session 1 : tour 1 SERVI ─────────────────────────────────────────────
    let transport1_slot: RefCell<Option<Rc<Script>>> = RefCell::new(None);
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
            decisions: RefCell::new(HashMap::new()),
            qualifs: RefCell::new(Vec::new()),
        });
        let seeds = SeedsDurables::ouvrir(k.clone()).expect("K durable");
        let routeur = routeur(seeds, Rc::clone(&formation), ("a", "m1"));
        let transport = Script::neuf(vec![Servi::Demande]); // tour 1 : modèle SERVI
        let h_transport1 = Rc::clone(&transport);
        *transport1_slot.borrow_mut() = Some(Rc::clone(&transport));
        let h = harnais(transport, recorder, routeur, None);
        let running = block_on(h.send("premier tour"));
        assert!(
            matches!(running, Running::Ran(_)),
            "le premier tour doit RÉELLEMENT tourner : {running:?}"
        );

        assert_eq!(
            h_transport1.seen.borrow()[0].model(),
            Some("m1"),
            "session 1 : requête adressée à la paire a/m1"
        );
        {
            let qs = formation.qualifs.borrow();
            assert_eq!(qs.len(), 1);
            assert!(
                qs[0].1.autorise_revision(),
                "paire servie : révision autorisée"
            );
            assert!(
                !qs[0].1.qualite_attestee(),
                "Done seul n'est pas la qualité"
            );
            assert_eq!(qs[0].1.decision_preuve, Fondement::Propose);
        }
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

    let transport1 = transport1_slot.borrow().clone().expect("transport 1");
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
    let nouveau2 = substrate.create_node(&["membre"]);
    let formation = Rc::new(Formation {
        manager: Rc::clone(&manager),
        membres: vec![],
        nouveau: nouveau2,
        engram: RefCell::new(Some(engram_id)),
        recus: RefCell::new(Vec::new()),
        appliques: RefCell::new(Vec::new()),
        decisions: RefCell::new(HashMap::new()),
        qualifs: RefCell::new(Vec::new()),
    });
    let seeds = SeedsDurables::ouvrir(k).expect("K durable 2");
    let routeur = routeur(seeds, Rc::clone(&formation), ("b", "m2")); // la paire CHANGE
    let transport = Script::neuf(vec![Servi::Demande, Servi::Autre]); // tour 2 : b/m2 servi ; tour 3 : modèle ÉTRANGER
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

    // 1. POSITIF — le SECOND transport reçoit la requête adressée à la NOUVELLE paire.
    {
        let seen = transport.seen.borrow();
        assert_eq!(seen[0].provider(), Some("b"), "fournisseur de la session 2");
        assert_eq!(seen[0].model(), Some("m2"), "modèle de la session 2");
    }
    assert_ne!(
        (
            transport1.seen.borrow()[0].provider(),
            transport1.seen.borrow()[0].model()
        ),
        (Some("b"), Some("m2")),
        "la paire a RÉELLEMENT changé entre les deux sessions"
    );
    // La trace apprise sous a/m1 est rappelée dans le thread envoyé à b/m2 (après réouverture).
    let contenu = {
        let c = rappel
            .contenu()
            .expect("le contexte du tour 2 a été produit");
        assert!(
            c.contains(&format!("{nouveau:?}")),
            "le contexte doit porter le membre appris exact {nouveau:?}, vu {c}"
        );
        c
    };
    let attendu = Message::system(contenu);
    let thread = transport.seen.borrow()[0].thread();
    assert!(
        thread.contains(&attendu),
        "Request::thread doit contenir {attendu:?}, vu {thread:?}"
    );
    // K2 : tour servi par b/m2 → qualification attestée → révision 2 publiée.
    let k2 = {
        let recus = formation.recus.borrow();
        assert_eq!(recus.len(), 1);
        assert!(recus[0].1, "tour b/m2 servi");
        recus[0].0
    };
    assert_ne!(k2, k1, "une NOUVELLE décision, un nouveau K");
    assert_eq!(*formation.appliques.borrow(), vec![(k2, 2)]);
    assert_eq!(manager.observation_revision(engram_id).expect("rév 2"), 2);
    {
        let qs = formation.qualifs.borrow();
        assert!(qs[0].1.autorise_revision());
        assert!(
            !qs[0].1.qualite_attestee(),
            "Done seul n'est pas la qualité"
        );
    }

    // 2. NÉGATIF distinct — un AUTRE modèle que celui demandé est servi : aucune attribution.
    let running = block_on(h.send("troisième tour"));
    assert!(
        matches!(running, Running::Ran(_)),
        "le troisième tour doit tourner : {running:?}"
    );
    {
        let qs = formation.qualifs.borrow();
        assert_eq!(qs.len(), 2);
        assert_eq!(qs[1].1.intention_action, Fondement::Propose);
        assert!(!qs[1].1.autorise_revision());
    }
    assert_eq!(
        formation.appliques.borrow().len(),
        1,
        "le modèle étranger n'ajoute aucune révision"
    );
    assert_eq!(manager.observation_revision(engram_id).expect("rév 3"), 2);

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
        2,
        "le rejeu de K1 n'ajoute pas de révision"
    );
}
