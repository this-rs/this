//! RECETTE — les six paires de #404 sur le VRAI chemin `Harness::send` → session →
//! `TurnRouter` → `Learning::settle_qualified`, contre un magasin Obrain RÉEL.
//!
//! - Le verdict vient de la session (`session.rs` → `settle_run`) : un tour avec écriture
//!   observée est `Proven`, un tour sans preuve ne l'est pas.
//! - Le cycle d'attribution et les observations sont tenus par l'AUTORITÉ (ici, le
//!   `Learning`), qui complète la qualification après avoir publié l'effet
//!   (`Qualification::confirmee_par` / `repetee_par`).
//! - Négatifs : autre périmètre, K contradictoire, verdict non prouvé, cycle perdu au
//!   redémarrage ; rejeu d'un K déjà appliqué sans nouvel effet.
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
use serde_json::json;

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
use this_harness::attribution::{Attribution, Definition, Observation, Resultat};
use this_harness::qualification::{Fondement, ObservationVue, Preuve, Qualification};
use this_harness::routing::{
    ArmStats, Candidate, Capabilities, Decision, Learning, MemoryPool, Pick, PriorHints,
    RouterSpec, RoutingSettings, TurnRouter,
};
use this_harness::{
    Cancel, Delta, Failure, Finish, Harness, Limits, Outcome, Reply, Request, Running, ToolCall,
    ToolSpec, Toolbox, Transport,
};

const PERIMETRE: &str = "conv-1";

/// Un tour : avec ou sans écriture observée. Toujours servi par le modèle demandé.
#[derive(Clone, Copy)]
enum Tour {
    AvecEcriture,
    SansPreuve,
    /// Une réponse nomme la paire et appelle un outil, puis le moteur échoue (HTTP 500).
    EcriturePuisPanne,
    /// Le moteur répond par une erreur HTTP : arrêt en échec AVEC un code observé.
    Panne,
}

struct Script {
    tours: RefCell<VecDeque<Tour>>,
    en_cours: RefCell<Option<Tour>>,
}

#[async_trait(?Send)]
impl Transport for Script {
    async fn stream(&self, request: &Request, _c: &Cancel, delta: Delta) -> Result<Reply, Failure> {
        let tour = {
            let mut cur = self.en_cours.borrow_mut();
            match cur.take() {
                Some(t) => t, // 2e requête du même tour : la réponse finale
                None => {
                    let t = self.tours.borrow_mut().pop_front().expect("tour scripté");
                    match t {
                        Tour::AvecEcriture => *cur = Some(Tour::SansPreuve),
                        Tour::EcriturePuisPanne => *cur = Some(Tour::Panne),
                        _ => {}
                    }
                    t
                }
            }
        };
        let served = request.model().map(str::to_owned);
        if matches!(tour, Tour::Panne) {
            return Err(Failure::http(500));
        }
        let r = match tour {
            Tour::AvecEcriture | Tour::EcriturePuisPanne => Reply {
                usage: None,
                served,
                text: String::new(),
                calls: vec![ToolCall {
                    id: "c1".into(),
                    name: "install_module".into(),
                    arguments: json!({}),
                }],
                finish: Finish::Tools,
            },
            Tour::SansPreuve | Tour::Panne => Reply {
                usage: None,
                served,
                text: "ok".into(),
                calls: vec![],
                finish: Finish::Stop,
            },
        };
        delta(&r.text);
        Ok(r)
    }
    fn honors_route(&self) -> bool {
        true
    }
}

struct Outils;
#[async_trait(?Send)]
impl Toolbox for Outils {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "install_module".into(),
            description: "installe".into(),
            parameters: json!({"type": "object"}),
            parallel_safe: false,
        }]
    }
    async fn call(&self, _c: &ToolCall) -> Outcome {
        Outcome::ok("installé").observed("v1", "v2")
    }
}

/// L'AUTORITÉ : forme/révise l'engramme, tient le cycle d'attribution et les observations,
/// et complète la qualification que le routeur lui remet.
struct Autorite {
    manager: Rc<EngramManager>,
    membres: Vec<NodeId>,
    nouveaux: RefCell<VecDeque<NodeId>>,
    engram: RefCell<Option<EngramId>>,
    decisions: RefCell<HashMap<u128, Decision>>,
    attribution: RefCell<Attribution>,
    vues: RefCell<Vec<ObservationVue>>,
    /// (K, qualification brute du routeur, qualification complétée par l'autorité)
    reglements: RefCell<Vec<(u128, Qualification, Qualification)>>,
    appliques: RefCell<Vec<(u128, u64)>>,
}

#[async_trait(?Send)]
impl Learning for Autorite {
    async fn arms(&self, _c: &str) -> Vec<ArmStats> {
        Vec::new()
    }
    fn hints(&self) -> PriorHints {
        PriorHints::new()
    }
    async fn record(&self, d: &Decision) {
        self.decisions.borrow_mut().insert(d.id, d.clone());
    }
    async fn settle(&self, _i: u128, _s: Option<&Pick>, _st: &Stop, _c: Option<&str>) {}
    async fn settle_qualified(
        &self,
        id: u128,
        _served: Option<&Pick>,
        stop: &Stop,
        _code: Option<&str>,
        q: &Qualification,
    ) {
        let mut complete = *q;
        if q.autorise_revision() {
            let engram_id = {
                let mut e = self.engram.borrow_mut();
                *e.get_or_insert_with(|| self.manager.store().form(&self.membres).expect("former"))
            };
            let nouveau = self.nouveaux.borrow_mut().pop_front().expect("membre");
            let src = self.manager.observation_revision(engram_id).expect("rév");
            let (issue, _) = self
                .manager
                .revise_with_id(
                    ObservationId::from_u128(id),
                    engram_id,
                    &[nouveau],
                    0.5,
                    SourceRevision(src),
                )
                .expect("révision");
            if let ObservationOutcome::Applied { revision, .. } = issue {
                self.appliques.borrow_mut().push((id, revision));
                // L'effet est publié : l'autorité ferme le cycle, puis qualifie.
                let mut att = self.attribution.borrow_mut();
                att.record(
                    id,
                    Definition {
                        identite: None,
                        prevue: None,
                        servie: None,
                    },
                );
                att.recevoir(
                    id,
                    Observation {
                        fournisseur: "a".into(),
                        modele: "m1".into(),
                        resultat: if matches!(stop, Stop::Done) {
                            Resultat::Succes
                        } else {
                            Resultat::Echec
                        },
                    },
                );
                let t = att.reserver(id).expect("tentative");
                assert!(att.confirmer(id, t));
                self.vues.borrow_mut().push(ObservationVue {
                    k: id,
                    perimetre: PERIMETRE.into(),
                    concorde: true,
                });
                complete = q
                    .confirmee_par(&att)
                    .repetee_par(PERIMETRE, &self.vues.borrow());
            }
        }
        self.reglements.borrow_mut().push((id, *q, complete));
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

fn routeur(seeds: SeedsDurables, a: Rc<Autorite>) -> TurnRouter {
    let cap = Capabilities {
        tools: true,
        images: false,
        reasoning: false,
        context_window: Some(200_000),
    };
    TurnRouter::new(
        RouterSpec::new(
            Rc::new(MemoryPool::new(vec![Candidate::new("a", "m1", cap)])),
            Rc::new(seeds),
            "a",
            "m1",
        )
        .learning(a)
        .auto()
        .settings(RoutingSettings {
            exploration_epsilon: 0.0,
            ..Default::default()
        }),
    )
}

fn jouer_panne(h: &Harness, texte: &str) {
    match block_on(h.send(texte)) {
        Running::Ran(Stop::Failed(_)) => {}
        autre => panic!("le tour doit se terminer en Failed : {autre:?}"),
    }
}

fn jouer(h: &Harness, texte: &str) {
    match block_on(h.send(texte)) {
        Running::Ran(Stop::Done) => {}
        autre => panic!("le tour doit se terminer en Done : {autre:?}"),
    }
}

#[test]
fn six_paires_sur_le_chemin_session_vers_le_magasin_reel() {
    let td = tempfile::tempdir().unwrap();
    let chemin = td.path().join("kb");
    let k = td.path().join("k");

    let (engram_id, ks, nouveau1, rev_avant_redemarrage, q_k1_brute) = {
        let obrain = ObrainStore::open(&chemin).expect("store");
        let substrate = obrain.db().substrate_handle().expect("substrat");
        let host = ServerBuilder::new()
            .with_obrain_store(Arc::clone(&obrain))
            .without_write_fencing()
            .build_host()
            .expect("host");
        let manager = Rc::new(manager_natif(&substrate));
        let m: Vec<NodeId> = (0..2).map(|_| substrate.create_node(&["membre"])).collect();
        let nouveaux: VecDeque<NodeId> =
            (0..4).map(|_| substrate.create_node(&["membre"])).collect();
        let nouveau1 = nouveaux[0];
        let autorite = Rc::new(Autorite {
            manager: Rc::clone(&manager),
            membres: m,
            nouveaux: RefCell::new(nouveaux),
            engram: RefCell::new(None),
            decisions: RefCell::new(HashMap::new()),
            attribution: RefCell::new(Attribution::new()),
            vues: RefCell::new(vec![
                // Négatif PÉRIMÈTRE : une observation concordante d'une AUTRE conversation.
                ObservationVue {
                    k: 9_999,
                    perimetre: "conv-autre".into(),
                    concorde: true,
                },
            ]),
            reglements: RefCell::new(Vec::new()),
            appliques: RefCell::new(Vec::new()),
        });
        let routeur = routeur(
            SeedsDurables::ouvrir(k.clone()).expect("K"),
            autorite.clone(),
        );
        let transport = Rc::new(Script {
            tours: RefCell::new(
                vec![
                    Tour::AvecEcriture,
                    Tour::SansPreuve,
                    Tour::SansPreuve,
                    Tour::EcriturePuisPanne,
                ]
                .into(),
            ),
            en_cours: RefCell::new(None),
        });
        let h = Harness::new(
            "tu es l'atelier",
            Limits::default(),
            transport,
            Rc::new(Outils),
            |_| {},
        )
        .with_recorder(Rc::new(host.harness_recorder().expect("recorder")))
        .with_router(Rc::new(routeur));

        // ── T1 : écriture observée → verdict Proven (calculé par la SESSION) ──────────
        jouer(&h, "installe");
        let k1 = autorite.reglements.borrow()[0].0;
        {
            let (_, brute, q) = autorite.reglements.borrow()[0];
            assert!(brute.decision_preuve.est_atteste(), "verdict de la session");
            assert_eq!(
                brute.tentative_reussite,
                Fondement::Propose,
                "cycle pas encore publié"
            );
            assert!(q.hypothese_fait.est_atteste() && q.intention_action.est_atteste());
            assert!(
                q.tentative_reussite.est_atteste(),
                "cycle confirmé par l'autorité"
            );
            assert!(q.qualite_attestee(), "verdict + cycle + action");
            assert_eq!(
                q.repetition_experience,
                Fondement::Propose,
                "une seule observation de CE périmètre ; celle d'une autre conversation ne compte pas"
            );
        }

        // ── T2 : aucun verdict prouvé ; l'autorité reçoit une observation CONTRADICTOIRE ─
        jouer(&h, "dis-moi");
        let k2 = autorite.reglements.borrow()[1].0;
        {
            let (_, brute, q) = autorite.reglements.borrow()[1];
            assert_eq!(
                brute.decision_preuve,
                Fondement::Propose,
                "pas de preuve → proposé"
            );
            assert!(q.tentative_reussite.est_atteste());
            assert!(
                !q.qualite_attestee(),
                "Done sans preuve n'est pas la qualité"
            );
            // K1 et K2 concordants dans le périmètre : deux expériences.
            assert!(q.repetition_experience.est_atteste());
        }
        // K2 devient contradictoire (même K, issue discordante) : exclu avant de compter.
        autorite.vues.borrow_mut().push(ObservationVue {
            k: k2,
            perimetre: PERIMETRE.into(),
            concorde: false,
        });

        // ── T3 : K2 contradictoire ne compte plus ; K1 + K3 = deux K distincts ────────
        jouer(&h, "encore");
        let k3 = autorite.reglements.borrow()[2].0;
        {
            let (_, _, q) = autorite.reglements.borrow()[2];
            assert!(q.repetition_experience.est_atteste(), "K1 et K3");
        }
        // ── T5 : la paire est NOMMÉE par une réponse, puis le moteur échoue (HTTP 500) ───
        jouer_panne(&h, "installe puis plante");
        {
            let regl = autorite.reglements.borrow();
            let (_, brute, q) = regl[3];
            assert!(
                brute.intention_action.est_atteste(),
                "la réponse attestée avant l'échec garde la preuve d'action"
            );
            assert_eq!(
                brute.decision_preuve,
                Fondement::Propose,
                "le run a échoué : verdict non Proven malgré l'écriture observée"
            );
            assert_eq!(
                brute.erreur_observation,
                Fondement::Atteste(Preuve::CodeObserve)
            );
            // L'autorité publie la trace d'un tour servi ; la RÉUSSITE n'est pas attestée.
            assert!(q.autorise_revision());
            assert_eq!(
                q.tentative_reussite,
                Fondement::Propose,
                "un tour qui s'achève en échec n'atteste pas la réussite"
            );
            assert!(!q.qualite_attestee());
        }
        // ── T4 : le moteur échoue (HTTP 500) : erreur + code observé, aucune révision ────
        // Le pool de h est désormais marqué indisponible par l'échec de T5 : T4 a SON routeur.
        let transport4 = Rc::new(Script {
            tours: RefCell::new(vec![Tour::Panne].into()),
            en_cours: RefCell::new(None),
        });
        let routeur4 = crate::routeur(
            SeedsDurables::ouvrir(k.clone()).expect("K"),
            autorite.clone(),
        );
        let h4 = Harness::new(
            "tu es l'atelier",
            Limits::default(),
            transport4,
            Rc::new(Outils),
            |_| {},
        )
        .with_recorder(Rc::new(host.harness_recorder().expect("recorder")))
        .with_router(Rc::new(routeur4));
        jouer_panne(&h4, "plante");
        {
            let regl = autorite.reglements.borrow();
            let (_, brute, q) = regl[4];
            assert_eq!(
                brute.erreur_observation,
                Fondement::Atteste(Preuve::CodeObserve),
                "l'échec porte son code observé"
            );
            assert!(
                !q.autorise_revision(),
                "aucune paire servie : aucune révision"
            );
            assert_eq!(
                q.intention_action,
                Fondement::Propose,
                "erreur du moteur : joint pour la disponibilité, rien de nommé"
            );
        }
        assert!([k1, k2, k3].iter().all(|k| *k != 0));
        assert_eq!(
            autorite.appliques.borrow().len(),
            4,
            "T4 (erreur du moteur) : aucune révision ; T5 (réponse attestée puis échec) : une"
        );

        let engram_id = autorite.engram.borrow().expect("engramme");
        let rev = manager.observation_revision(engram_id).expect("rév");
        assert_eq!(rev, 4);
        let q_k1_brute = autorite.reglements.borrow()[0].1;
        obrain.commit_wal().expect("flush");
        (engram_id, [k1, k2, k3], nouveau1, rev, q_k1_brute)
    };

    // ── Redémarrage : le cycle RAM est perdu ; le rejeu n'a aucun nouvel effet ───────────
    let obrain = ObrainStore::open(&chemin).expect("store 2");
    let substrate = obrain.db().substrate_handle().expect("substrat 2");
    let manager = manager_natif(&substrate);
    assert_eq!(
        manager.observation_revision(engram_id).expect("rév relue"),
        rev_avant_redemarrage,
        "les quatre révisions survivent à la réouverture"
    );
    let (rejeu, _) = manager
        .revise_with_id(
            ObservationId::from_u128(ks[0]),
            engram_id,
            &[nouveau1],
            0.5,
            SourceRevision(0),
        )
        .expect("rejeu");
    assert!(
        matches!(rejeu, ObservationOutcome::Replayed { .. }),
        "rejeu de K1 : idempotent, obtenu {rejeu:?}"
    );
    assert_eq!(
        manager.observation_revision(engram_id).expect("rév finale"),
        rev_avant_redemarrage,
        "le rejeu n'ajoute aucune révision"
    );
    // L'autorité neuve ne connaît plus le cycle de K1 : la réussite n'est PAS reconstituée.
    let neuve = Attribution::new();
    assert_eq!(
        q_k1_brute.confirmee_par(&neuve).tentative_reussite,
        Fondement::Propose,
        "cycle perdu au redémarrage : proposé, jamais présumé"
    );
}
