#![cfg(all(feature = "obrain", feature = "objects-toolbox"))]
//! **Premier Learning persistant expérimental** — témoin opérationnel de
//! connaissance acquise, relue après réouverture et RÉUTILISÉE.
//!
//! La boucle complète, sans second moteur cognitif, sans mock du stockage,
//! sans statistiques injectées par `set_arms` :
//!
//! ```text
//! décision réelle (TurnRouter)
//!   → observation du bras RÉELLEMENT servi (served, pas used)
//!   → attribution + réservation (ordre : reserver AVANT publication)
//!   → mutation cognitive NATIVE (énergie/synapse/engramme via SubstrateStore)
//!   → publication conditionnelle (check_write)
//!   → fermeture / réouverture
//!   → lecture de la connaissance acquise
//!   → influence mesurable sur une décision ultérieure
//! ```
//!
//! # Les six grandeurs distinguées (jamais confondues)
//!
//! - **observation** : le fait brut (décision K, bras servi, issue), écrit sur
//!   l'engramme avec sa provenance.
//! - **récompense** : l'issue OBSERVÉE du tour (`Stop::Done` → favorable,
//!   `Stop::Failed` → défavorable) — un FAIT fourni par le harness (`resultat`),
//!   jamais une loi.
//! - **poids synaptique** : les comptes SÉPARÉS de succès et d'échecs sur
//!   l'arête `synapse` (`succes` / `echecs`, des `Int64`), dont on dérive le
//!   Beta. Ce n'est PAS une énergie — c'est un décompte fidèle.
//! - **confiance** : le nombre d'observations `n = succes + echecs`.
//! - **énergie cognitive** : la colonne d'énergie NATIVE du substrat Obrain
//!   (`SubstrateStore`), mutée par `boost_node_energy_f32`/`set_node_energy_f32`
//!   qui portent LEURS lois (saturation Q1.15, décroissance `decay_all_energy`).
//!   Le harness ne fournit que le signal de renforcement (une traduction de
//!   l'observation) ; la loi est celle d'Obrain.
//! - **utilité** : la note de décision calculée par le SCOREUR du routeur
//!   (Thompson), jamais écrite ni relue — elle n'existe qu'au moment de décider.
//!
//! # Durabilité
//!
//! L'engramme porte sa provenance : `classe` (identité cognitive K),
//! `generation` (génération de la réservation), `autorite` (identité d'écrivain
//! de l'instance d'`Attribution`), `estampille` (ordre de publication) et
//! `base` (identité durable de la base). L'autorité d'écrivain NE SUFFIT PAS à
//! identifier une base : deux instances issues du même programme portent des
//! valeurs différentes, et rien ne la relie à une base physique. La base est
//! identifiée par `base`, stable à la réouverture.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use obrain_common::types::{EdgeId, NodeId, Value};
use obrain_core::graph::Direction;
use this::storage::obrain::ObrainStore;
use this_agent::Stop;
use this_harness::attribution::{
    Attribution, Definition, Observation, Reception, Resultat, Tentative,
};
use this_harness::cognition::{Classification, LearnedClass, TaskRepr, Uncertainty};
use this_harness::routing::{
    ArmKey, ArmStats, Capabilities, CostBasis, Decision, Learning, MemoryPool, Pick, PriorHints,
    RouterSpec, RoutingSettings, SequenceSeeds, TurnInput, TurnRouter,
};

/// La classe cognitive de l'expérience : UNE identité explicite, jamais un
/// dictionnaire lexical. `classify` la rend, `record`/`settle` attribuent les
/// observations à elle via `Decision::class_key()`.
const CLASSE_TEMOIN: &str = "repr.experience-temoin";
/// Magnitude du signal de renforcement de l'énergie cognitive — une TRADUCTION
/// de l'observation, pas une loi (la loi est portée par la colonne d'Obrain).
const RENFORCEMENT_ENERGIE: f32 = 0.1;
/// Plafond de la colonne d'énergie (saturation Q1.15 d'Obrain).
const ENERGIE_MAX: f32 = 1.0;

fn executer<F: std::future::Future<Output = T>, T>(f: F) -> T {
    futures::executor::block_on(f)
}

/// Clé NON AMBIGUË : chaque champ préfixé par sa longueur en octets.
fn cle(scope: &str, decision: &str) -> String {
    format!("{}:{}|{}:{}", scope.len(), scope, decision.len(), decision)
}

/// Nom NON AMBIGU d'un bras : fournisseur et modèle préfixés par leur longueur.
fn nom_bras(provider: &str, modele: &str) -> String {
    format!(
        "{}:{}|{}:{}",
        provider.len(),
        provider,
        modele.len(),
        modele
    )
}

fn candidat(p: &str, m: &str) -> this_harness::routing::Candidate {
    this_harness::routing::Candidate {
        cost_basis: CostBasis::Subscription,
        healthy: Some(true),
        ..this_harness::routing::Candidate::new(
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

fn parametres(epsilon: f64) -> RoutingSettings {
    RoutingSettings {
        exploration_epsilon: epsilon,
        ..Default::default()
    }
}

/// Issue d'une publication conditionnelle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Publication {
    /// Effet écrit (ou déjà écrit à l'identique : rejeu).
    Confirme,
    /// Écriture refusée (contrôle d'entrée) : rien n'a été écrit, certain.
    Refus,
}

/// L'engramme relu depuis le graphe — la preuve DURABLE de la mutation.
#[derive(Debug, Clone, PartialEq)]
struct EngramRelu {
    classe: String,
    provider: String,
    modele: String,
    resultat: String,
    autorite: i64,
    generation: i64,
    estampille: i64,
    base: String,
}

/// Bilan exhaustif : chaque décision tombe dans EXACTEMENT un seau.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Compteurs {
    /// `record` avec paire servie.
    decisions: u64,
    /// `record` sans paire (décision consultative).
    consultatives: u64,
    /// `settle` sans `record` correspondant.
    id_absent: u64,
    /// `settle` avec `served = None` (tour interrompu, aucun moteur servi).
    served_none: u64,
    /// `settle` avec un `Stop` non exploitable.
    stop_non_exploitable: u64,
    /// Observation réémise à l'identique (rejeu de réception).
    recevoir_rejeu: u64,
    /// Réservation obtenue.
    reservations: u64,
    /// Publication confirmée (écrite ou rejeu d'engramme).
    publications_confirmees: u64,
    /// Publication refusée (contrôle d'entrée d'écriture).
    publications_refusees: u64,
    /// Publication d'issue inconnue (transaction échouée).
    publications_indeterminees: u64,
    /// Engramme identique déjà présent (rejeu).
    rejeux: u64,
    /// Engramme présent avec contenu incompatible (conflit).
    conflits: u64,
}

/// Apprenant NATIF : écrit la mutation cognitive dans le graphe Obrain
/// (SubstrateStore), pas un simple enregistrement d'observation GQL.
struct ApprisNatif {
    store: Arc<ObrainStore>,
    scope: String,
    /// Identité DURABLE de la base — stable à la réouverture, distincte de
    /// l'autorité d'écrivain (qui, elle, est propre à chaque instance).
    base: String,
    candidats: Vec<(String, String)>,
    /// Cycle logique d'attribution (RAM) : record → recevoir → reserver → confirmer.
    attribution: Mutex<Attribution>,
    /// decision_id → classe, pour retrouver la classe au `settle`.
    en_cours: Mutex<HashMap<u128, String>>,
    /// Estampille monotone de publication (ordre LWW).
    estampille: Cell<i64>,
    compteurs: Mutex<Compteurs>,
}

impl ApprisNatif {
    fn nouveau(
        store: Arc<ObrainStore>,
        scope: &str,
        base: &str,
        candidats: Vec<(String, String)>,
    ) -> Self {
        Self {
            store,
            scope: scope.to_string(),
            base: base.to_string(),
            candidats,
            attribution: Mutex::new(Attribution::new()),
            en_cours: Mutex::new(HashMap::new()),
            estampille: Cell::new(0),
            compteurs: Mutex::new(Compteurs::default()),
        }
    }

    fn graphe(&self) -> Arc<dyn obrain_core::graph::GraphStoreMut> {
        self.store.db().graph_store()
    }

    fn compteurs(&self) -> Compteurs {
        *self.compteurs.lock().unwrap()
    }

    /// Un nœud portant `nom` sous le label `label`, s'il existe déjà.
    fn trouver_noeud(&self, label: &str, nom: &str) -> Option<NodeId> {
        let gs = self.graphe();
        for id in gs.find_nodes_by_property("nom", &Value::String(nom.into())) {
            if let Some(n) = gs.get_node(id)
                && n.has_label(label)
            {
                return Some(id);
            }
        }
        None
    }

    /// L'arête `synapse` (classe → bras), si elle existe déjà.
    fn trouver_synapse(&self, classe: NodeId, bras: NodeId) -> Option<EdgeId> {
        let gs = self.graphe();
        for (voisin, eid) in gs.edges_from(classe, Direction::Outgoing) {
            if voisin == bras
                && let Some(e) = gs.get_edge(eid)
                && e.edge_type.as_str() == "synapse"
            {
                return Some(eid);
            }
        }
        None
    }

    /// Relit le POIDS SYNAPTIQUE persistant d'une association : (succès, échecs).
    /// `None` : aucune observation pour ce bras (a priori neutre 1/1).
    fn relire_synapse(&self, classe: &str, provider: &str, modele: &str) -> Option<(i64, i64)> {
        let c = self.trouver_noeud("classe", classe)?;
        let b = self.trouver_noeud("bras", &nom_bras(provider, modele))?;
        let eid = self.trouver_synapse(c, b)?;
        let e = self.graphe().get_edge(eid)?;
        let succes = e
            .get_property("succes")
            .and_then(|v| v.as_int64())
            .unwrap_or(0);
        let echecs = e
            .get_property("echecs")
            .and_then(|v| v.as_int64())
            .unwrap_or(0);
        Some((succes, echecs))
    }

    /// Relit l'ÉNERGIE COGNITIVE native d'un bras — la colonne d'énergie du
    /// substrat, mutée par Obrain (`boost_node_energy_f32`) qui porte SES lois.
    /// `None` : substrat absent ou bras inconnu.
    fn relire_energie_cognitive(&self, provider: &str, modele: &str) -> Option<f32> {
        let b = self.trouver_noeud("bras", &nom_bras(provider, modele))?;
        let substrate = self.store.db().substrate_handle()?;
        substrate.get_node_energy_f32(b).ok().flatten()
    }

    /// Relit un engramme par sa clé d'événement — la preuve durable de
    /// l'attribution (K, génération, autorité), lue depuis le graphe.
    fn relire_engram(&self, evenement: &str) -> Option<EngramRelu> {
        let gs = self.graphe();
        for id in gs.find_nodes_by_property("evenement", &Value::String(evenement.into())) {
            let n = gs.get_node(id)?;
            if !n.has_label("engram") {
                continue;
            }
            let s = |k: &str| {
                n.get_property(k)
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string()
            };
            let i = |k: &str| n.get_property(k).and_then(|v| v.as_int64()).unwrap_or(0);
            return Some(EngramRelu {
                classe: s("classe"),
                provider: s("provider"),
                modele: s("modele"),
                resultat: s("resultat"),
                autorite: i("autorite"),
                generation: i("generation"),
                estampille: i("estampille"),
                base: s("base"),
            });
        }
        None
    }

    /// Nombre d'engrammes réellement persistés dans le graphe (pas une insertion RAM).
    fn engrammes_persistes(&self) -> usize {
        self.graphe().nodes_by_label("engram").len()
    }

    /// Mutation cognitive NATIVE + publication conditionnelle.
    ///
    /// `tentative` porte la preuve de réservation (autorité + génération) ; elle
    /// est écrite sur l'engramme comme provenance.
    fn publier(
        &self,
        tentative: &Tentative,
        id: u128,
        classe: &str,
        provider: &str,
        modele: &str,
        resultat: Resultat,
    ) -> Publication {
        // Publication CONDITIONNELLE : le contrôle d'entrée d'écriture, à passer
        // AVANT toute écriture menée hors des services de données. Un écrivain
        // périmé est refusé au lieu d'écrire dans le dos du détenteur du bail.
        if let Err(refus) = self.store.check_write() {
            eprintln!("mutation NON écrite (écriture refusée) : {refus}");
            self.compteurs.lock().unwrap().publications_refusees += 1;
            return Publication::Refus;
        }

        let favorable = matches!(resultat, Resultat::Succes);
        let resultat_str = if favorable { "succes" } else { "echec" };
        let evenement = cle(&self.scope, &id.to_string());

        // Déduplication par identité (jamais par contenu) : un même identifiant
        // déjà écrit est un rejeu (contenu identique) ou un conflit.
        if let Some(existant) = self.relire_engram(&evenement) {
            if existant.classe == classe
                && existant.provider == provider
                && existant.modele == modele
                && existant.resultat == resultat_str
            {
                self.compteurs.lock().unwrap().rejeux += 1;
                return Publication::Confirme; // effet déjà présent
            }
            self.compteurs.lock().unwrap().conflits += 1;
            panic!("conflit d'engramme : même identité, contenu incompatible");
        }

        // ── Lecture de l'état courant (committé), avant transaction ─────────
        let gs = self.graphe();
        let classe_existant = self.trouver_noeud("classe", classe);
        let bras_existant = self.trouver_noeud("bras", &nom_bras(provider, modele));
        let synapse_existant = match (classe_existant, bras_existant) {
            (Some(c), Some(b)) => self.trouver_synapse(c, b),
            _ => None,
        };
        let (succes, echecs) = match synapse_existant.and_then(|eid| gs.get_edge(eid)) {
            Some(e) => (
                e.get_property("succes")
                    .and_then(|v| v.as_int64())
                    .unwrap_or(0),
                e.get_property("echecs")
                    .and_then(|v| v.as_int64())
                    .unwrap_or(0),
            ),
            None => (0, 0),
        };
        let (nouveaux_succes, nouveaux_echecs) = if favorable {
            (succes + 1, echecs)
        } else {
            (succes, echecs + 1)
        };
        let estampille = self.estampille.get() + 1;
        self.estampille.set(estampille);

        // ── Mutation NATIVE (écritures directes du graphe, auto-commit + WAL) ─
        let db = self.store.db();
        // Nœud classe (K) : trouvé ou créé.
        let classe_noeud = classe_existant.unwrap_or_else(|| {
            let id = db.create_node(&["classe"]);
            db.set_node_property(id, "nom", Value::String(classe.into()));
            id
        });
        // Nœud bras : trouvé ou créé.
        let bras_noeud = bras_existant.unwrap_or_else(|| {
            let id = db.create_node(&["bras"]);
            db.set_node_property(id, "nom", Value::String(nom_bras(provider, modele).into()));
            id
        });
        // Engramme : la trace mnésique durable, avec sa provenance.
        let eng = db.create_node(&["engram"]);
        db.set_node_property(eng, "evenement", Value::String(evenement.clone().into()));
        db.set_node_property(eng, "classe", Value::String(classe.into()));
        db.set_node_property(eng, "provider", Value::String(provider.into()));
        db.set_node_property(eng, "modele", Value::String(modele.into()));
        db.set_node_property(eng, "resultat", Value::String(resultat_str.into()));
        db.set_node_property(eng, "autorite", Value::Int64(tentative.autorite() as i64));
        db.set_node_property(
            eng,
            "generation",
            Value::Int64(tentative.generation() as i64),
        );
        db.set_node_property(eng, "estampille", Value::Int64(estampille));
        db.set_node_property(eng, "base", Value::String(self.base.clone().into()));
        // Poids synaptique : comptes SÉPARÉS de succès/échecs (jamais une énergie).
        let eid =
            synapse_existant.unwrap_or_else(|| db.create_edge(classe_noeud, bras_noeud, "synapse"));
        db.set_edge_property(eid, "succes", Value::Int64(nouveaux_succes));
        db.set_edge_property(eid, "echecs", Value::Int64(nouveaux_echecs));

        // Énergie cognitive NATIVE : la colonne d'énergie du substrat, mutée par
        // Obrain (`boost_node_energy_f32`) qui porte SES lois (saturation Q1.15,
        // décroissance). Le harness ne fournit que le signal de renforcement.
        if let Some(substrate) = self.store.db().substrate_handle() {
            let renforcement = if favorable {
                RENFORCEMENT_ENERGIE
            } else {
                -RENFORCEMENT_ENERGIE
            };
            let _ = substrate.boost_node_energy_f32(bras_noeud, renforcement, ENERGIE_MAX);
        }

        self.compteurs.lock().unwrap().publications_confirmees += 1;
        Publication::Confirme
    }

    /// La moitié « observation → réservation → publication » du cycle, partagée
    /// par `settle` et les contre-épreuves.
    fn appliquer_observation(
        &self,
        id: u128,
        classe: &str,
        provider: &str,
        modele: &str,
        resultat: Resultat,
    ) -> Publication {
        let reception = self.attribution.lock().unwrap().recevoir(
            id,
            Observation {
                fournisseur: provider.to_string(),
                modele: modele.to_string(),
                resultat: resultat.clone(),
            },
        );
        match reception {
            Reception::Recu => {}
            Reception::Rejeu => {
                self.compteurs.lock().unwrap().recevoir_rejeu += 1;
                return Publication::Confirme;
            }
            _ => return Publication::Refus, // incompatible/divergente/terminée/absente
        }
        // Réservation AVANT publication.
        let Some(tentative) = self.attribution.lock().unwrap().reserver(id) else {
            return Publication::Refus;
        };
        self.compteurs.lock().unwrap().reservations += 1;
        let issue = self.publier(&tentative, id, classe, provider, modele, resultat);
        match issue {
            Publication::Confirme => {
                let _ = self.attribution.lock().unwrap().confirmer(id, tentative);
            }
            Publication::Refus => {
                let _ = self
                    .attribution
                    .lock()
                    .unwrap()
                    .echec_certain(id, tentative);
            }
        }
        issue
    }

    /// Enregistre une décision (attribution + classe en attente de `settle`).
    fn enregistrer(&self, d: &Decision) {
        let mut c = self.compteurs.lock().unwrap();
        if let Some(used) = d.used.as_ref() {
            c.decisions += 1;
            if let Some(classe) = d.class_key() {
                self.en_cours.lock().unwrap().insert(d.id, classe.clone());
                let def = Definition {
                    identite: Some(classe),
                    prevue: d
                        .chosen
                        .as_ref()
                        .map(|p| (p.provider_id.clone(), p.model.clone())),
                    servie: Some((used.provider_id.clone(), used.model.clone())),
                };
                let _ = self.attribution.lock().unwrap().record(d.id, def);
            }
        } else {
            c.consultatives += 1;
        }
    }
}

#[async_trait(?Send)]
impl Learning for ApprisNatif {
    async fn classify(&self, _repr: &TaskRepr) -> Classification {
        // Laboratoire à classe unique : identité explicite, jamais un lexique.
        Classification {
            class: Some(LearnedClass(CLASSE_TEMOIN.to_string())),
            formation: None,
            uncertainty: Uncertainty::Established(1.0),
            nearest: Some(LearnedClass(CLASSE_TEMOIN.to_string())),
            similarity: Some(1.0),
        }
    }

    async fn arms(&self, class: &str) -> Vec<ArmStats> {
        // Projection relue depuis le GRAPHE (persisté), jamais un compteur RAM.
        let mut stats = Vec::new();
        for (p, m) in &self.candidats {
            let (alpha, beta, n) = match self.relire_synapse(class, p, m) {
                Some((succes, echecs)) => {
                    let alpha = 1.0 + succes as f64;
                    let beta = 1.0 + echecs as f64;
                    (alpha, beta, (succes + echecs) as u64)
                }
                None => (1.0, 1.0, 0),
            };
            let mut st = ArmStats::fresh(ArmKey::new(class, p.clone(), m.clone()), alpha, beta);
            st.n = n;
            stats.push(st);
        }
        stats
    }

    fn hints(&self) -> PriorHints {
        PriorHints::new()
    }

    async fn record(&self, d: &Decision) {
        self.enregistrer(d);
    }

    async fn settle(&self, id: u128, served: Option<&Pick>, stop: &Stop, _code: Option<&str>) {
        let Some(classe) = self.en_cours.lock().unwrap().remove(&id) else {
            self.compteurs.lock().unwrap().id_absent += 1;
            return;
        };
        // Observation du bras RÉELLEMENT servi : `None` = aucun moteur servi
        // (tour interrompu) — aucun bras n'est nourri, le cycle est abandonné.
        let Some(pick) = served else {
            self.compteurs.lock().unwrap().served_none += 1;
            let _ = self
                .attribution
                .lock()
                .unwrap()
                .abandonner_sans_tentative(id);
            return;
        };
        let resultat = match stop {
            Stop::Done => Resultat::Succes,
            Stop::Failed(_) => Resultat::Echec,
            _ => {
                self.compteurs.lock().unwrap().stop_non_exploitable += 1;
                let _ = self
                    .attribution
                    .lock()
                    .unwrap()
                    .abandonner_sans_tentative(id);
                return;
            }
        };
        self.appliquer_observation(id, &classe, &pick.provider_id, &pick.model, resultat);
    }
}

// ── Le témoin : les 8 étapes, de la décision réelle à l'influence ───────────

fn routeur_pour(
    learning: Rc<dyn Learning>,
    graine: u128,
    courant: &str,
    epsilon: f64,
) -> TurnRouter {
    let spec = RouterSpec::new(
        Rc::new(MemoryPool::new(vec![
            candidat("a", "m1"),
            candidat("b", "m2"),
        ])),
        Rc::new(SequenceSeeds::from(graine)),
        courant.to_string(),
        if courant == "a" { "m1" } else { "m2" }.to_string(),
    )
    .learning(learning)
    .auto()
    .settings(parametres(epsilon));
    TurnRouter::new(spec)
}

fn tirages(graine: u64, n: usize) -> Vec<[bool; 2]> {
    let mut rng = graine;
    let mut v = Vec::with_capacity(n);
    for _ in 0..n {
        let mut l = [false, false];
        for (c, case) in l.iter_mut().enumerate() {
            rng = rng
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            // Bras a favorable à 80 %, bras b à 20 % : le résultat doit pencher vers a.
            *case = (rng % 100) < if c == 0 { 80 } else { 20 };
        }
        v.push(l);
    }
    v
}

#[test]
fn temoin_huit_etapes_et_influence_mesurable() {
    let d = std::env::temp_dir().join(format!("temoin_lp_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let scope = "temoin-apprentissage";
    let base = format!("base:{}", d.display());
    let candidats: Vec<(String, String)> = vec![
        ("a".to_string(), "m1".to_string()),
        ("b".to_string(), "m2".to_string()),
    ];

    // ── Étape 1..5 : décision réelle → mutation native ──────────────────────
    let (
        succes_a_avant,
        echecs_a_avant,
        succes_b_avant,
        echecs_b_avant,
        energie_a_avant,
        energie_b_avant,
        autorite_ecrite,
        generation_ecrite,
        premier_id,
    ) = {
        let store = ObrainStore::open(&d).expect("ouverture");
        let appris = Rc::new(ApprisNatif::nouveau(
            store.clone(),
            scope,
            &base,
            candidats.clone(),
        ));
        let routeur = routeur_pour(appris.clone(), 1u128, "a", 0.1);
        let mut premier_id: Option<String> = None;

        for ligne in tirages(1, 120).iter() {
            let routed = executer(routeur.route(TurnInput {
                text: "hello",
                has_images: false,
                hints: Default::default(),
                honored: true,
            }));
            let Some(dec) = routed.decision.clone() else {
                continue;
            };
            let Some(used) = dec.used.clone() else {
                continue;
            };
            if premier_id.is_none() && dec.applied {
                premier_id = Some(dec.id.to_string());
            }
            let idx = if used.provider_id == "a" { 0 } else { 1 };
            let ok = ligne[idx];
            executer(routeur.record(&dec));
            let stop = if ok {
                Stop::Done
            } else {
                Stop::Failed("transport".to_string())
            };
            executer(routeur.settle(&stop, None, true));
        }

        // La mutation est PERSISTÉE, lue depuis le graphe (pas la RAM).
        let (sa, fa) = appris
            .relire_synapse(CLASSE_TEMOIN, "a", "m1")
            .expect("synapse a persistée");
        let (sb, fb) = appris
            .relire_synapse(CLASSE_TEMOIN, "b", "m2")
            .expect("synapse b persistée");
        // Énergie cognitive NATIVE, lue depuis la colonne du substrat.
        let cea = appris
            .relire_energie_cognitive("a", "m1")
            .expect("énergie cognitive a persistée");
        let ceb = appris
            .relire_energie_cognitive("b", "m2")
            .expect("énergie cognitive b persistée");
        assert!(
            (sa + fa) > 0 && (sb + fb) > 0,
            "des observations ont été écrites (a={sa}/{fa}, b={sb}/{fb})"
        );
        assert!(
            sa > fa,
            "le bras a réussit plus qu'il n'échoue (a={sa}/{fa})"
        );
        assert!(
            fb > sb,
            "le bras b échoue plus qu'il ne réussit (b={sb}/{fb})"
        );
        assert!(
            cea > ceb,
            "l'énergie cognitive du bras a dépasse celle de b (a={cea}, b={ceb})"
        );
        assert!(
            appris.engrammes_persistes() > 0,
            "des engrammes sont persistés"
        );
        eprintln!(
            "MESURÉ (avant fermeture) : a=(succès {sa}, échecs {fa}, énergie {cea}), b=(succès {sb}, échecs {fb}, énergie {ceb}), engrammes {}",
            appris.engrammes_persistes()
        );

        // Provenance d'un engramme : autorité et génération de la réservation.
        let evenement = cle(
            scope,
            premier_id.as_deref().expect("première décision appliquée"),
        );
        let eng = appris
            .relire_engram(&evenement)
            .expect("engramme de la première décision relu");
        assert_eq!(eng.classe, CLASSE_TEMOIN, "K est l'identité cognitive");
        assert_eq!(eng.base, base, "la base est identifiée durablement");
        let (autorite_ecrite, generation_ecrite) = (eng.autorite, eng.generation);

        store.commit_wal().expect("flush");
        (
            sa,
            fa,
            sb,
            fb,
            cea,
            ceb,
            autorite_ecrite,
            generation_ecrite,
            premier_id.expect("première décision appliquée"),
        )
    };

    // ── Étape 6..7 : fermeture / réouverture, lecture de la connaissance ─────
    let store2 = ObrainStore::open(&d).expect("réouverture");
    let relu = Rc::new(ApprisNatif::nouveau(
        store2.clone(),
        scope,
        &base,
        candidats.clone(),
    ));
    let (sa2, fa2) = relu
        .relire_synapse(CLASSE_TEMOIN, "a", "m1")
        .expect("synapse a relue après réouverture");
    let (sb2, fb2) = relu
        .relire_synapse(CLASSE_TEMOIN, "b", "m2")
        .expect("synapse b relue après réouverture");
    let cea2 = relu
        .relire_energie_cognitive("a", "m1")
        .expect("énergie cognitive a relue après réouverture");
    let ceb2 = relu
        .relire_energie_cognitive("b", "m2")
        .expect("énergie cognitive b relue après réouverture");
    assert_eq!(
        (sa2, fa2),
        (succes_a_avant, echecs_a_avant),
        "poids synaptique PERSISTÉ à l'identique (bras a)"
    );
    assert_eq!(
        (sb2, fb2),
        (succes_b_avant, echecs_b_avant),
        "poids synaptique PERSISTÉ à l'identique (bras b)"
    );
    assert!(
        (cea2 - energie_a_avant).abs() < 1e-6,
        "énergie cognitive PERSISTÉE (bras a : {cea2} vs {energie_a_avant})"
    );
    assert!(
        (ceb2 - energie_b_avant).abs() < 1e-6,
        "énergie cognitive PERSISTÉE (bras b : {ceb2} vs {energie_b_avant})"
    );
    assert!(cea2 > ceb2, "l'énergie cognitive survit à la réouverture");
    eprintln!(
        "MESURÉ (après réouverture) : a=(succès {sa2}, échecs {fa2}, énergie {cea2}), b=(succès {sb2}, échecs {fb2}, énergie {ceb2})"
    );

    // Durabilité : l'autorité d'écrivain NE suffit PAS à identifier une base.
    // La nouvelle instance porte une autorité DIFFÉRENTE ; la base, elle, est stable.
    let nouvelle_autorite = relu.attribution.lock().unwrap().autorite() as i64;
    assert_ne!(
        nouvelle_autorite, autorite_ecrite,
        "l'autorité d'écrivain change d'une instance à l'autre : ce n'est pas une identité de base"
    );
    assert_eq!(generation_ecrite, 1, "première réservation = génération 1");
    let evenement = cle(scope, &premier_id);
    let eng2 = relu
        .relire_engram(&evenement)
        .expect("engramme relu après réouverture");
    assert_eq!(eng2.base, base, "la base est la même après réouverture");
    assert_eq!(
        eng2.autorite, autorite_ecrite,
        "l'autorité ÉCRITE est conservée telle quelle"
    );
    assert_eq!(
        eng2.generation, generation_ecrite,
        "la génération ÉCRITE est conservée"
    );

    // ── Étape 8 : influence MESURABLE sur une décision ultérieure ────────────
    // Les bras relus depuis le graphe doivent pencher la décision vers a, même
    // depuis un courant b, sans exploration (choix déterministe sur les moyennes).
    let bras = executer(relu.arms(CLASSE_TEMOIN));
    let moyen = |p: &str| {
        bras.iter()
            .find(|s| s.key.provider_id == p)
            .map(|s| s.mean())
            .unwrap()
    };
    assert!(
        moyen("a") > moyen("b"),
        "la moyenne du bras a dépasse celle de b (a={}, b={})",
        moyen("a"),
        moyen("b")
    );

    let routeur2 = routeur_pour(relu.clone(), 10_000u128, "b", 0.0);
    let dec2 = executer(routeur2.route(TurnInput {
        text: "hello",
        has_images: false,
        hints: Default::default(),
        honored: true,
    }));
    let Some(decision) = dec2.decision else {
        panic!("une décision était attendue");
    };
    let choisi = decision.chosen.expect("un bras choisi");
    assert_eq!(
        choisi.provider_id, "a",
        "la connaissance acquise a fait pencher la décision vers a (choisi {})",
        choisi.provider_id
    );
    eprintln!(
        "MESURÉ (influence) : moyen(a)={}, moyen(b)={}, décision={}/{}",
        moyen("a"),
        moyen("b"),
        choisi.provider_id,
        choisi.model
    );

    drop(relu);
    drop(store2);
    let _ = std::fs::remove_dir_all(&d);
}

// ── Contre-épreuves ─────────────────────────────────────────────────────────

use this_harness::attribution::{Etat, RésolutionBackend};

/// Décision de laboratoire : enregistre puis applique une observation, via le
/// même chemin que `settle` (record → recevoir → reserver → publier → confirmer).
fn cycle(
    appris: &ApprisNatif,
    id: u128,
    classe: &str,
    provider: &str,
    modele: &str,
    resultat: Resultat,
) -> Publication {
    appris.attribution.lock().unwrap().record(
        id,
        Definition {
            identite: Some(classe.to_string()),
            prevue: Some((provider.to_string(), modele.to_string())),
            servie: Some((provider.to_string(), modele.to_string())),
        },
    );
    appris.appliquer_observation(id, classe, provider, modele, resultat)
}

fn def(identite: &str, p: &str, m: &str) -> Definition {
    Definition {
        identite: Some(identite.to_string()),
        prevue: Some((p.to_string(), m.to_string())),
        servie: Some((p.to_string(), m.to_string())),
    }
}

/// Répétition de la MÊME observation : rejeu reconnu, aucun double comptage.
#[test]
fn contre_epreuve_repetition_est_un_rejeu() {
    let store = ObrainStore::new_in_memory();
    let appris = ApprisNatif::nouveau(
        store.clone(),
        "cp1",
        "base:cp1",
        vec![("a".to_string(), "m1".to_string())],
    );
    let id = 1u128;
    // Réservation : le descripteur porte autorité + génération (provenance).
    appris
        .attribution
        .lock()
        .unwrap()
        .record(id, def(CLASSE_TEMOIN, "a", "m1"));
    appris.attribution.lock().unwrap().recevoir(
        id,
        Observation {
            fournisseur: "a".to_string(),
            modele: "m1".to_string(),
            resultat: Resultat::Succes,
        },
    );
    let tentative = appris
        .attribution
        .lock()
        .unwrap()
        .reserver(id)
        .expect("réservation");

    // Première écriture.
    assert_eq!(
        appris.publier(&tentative, id, CLASSE_TEMOIN, "a", "m1", Resultat::Succes),
        Publication::Confirme
    );
    assert_eq!(
        appris.relire_synapse(CLASSE_TEMOIN, "a", "m1"),
        Some((1, 0))
    );

    // Répétition du MÊME événement : rejeu reconnu au niveau persistant, pas de double mutation.
    assert_eq!(
        appris.publier(&tentative, id, CLASSE_TEMOIN, "a", "m1", Resultat::Succes),
        Publication::Confirme,
        "rejeu = effet déjà présent"
    );
    assert_eq!(
        appris.relire_synapse(CLASSE_TEMOIN, "a", "m1"),
        Some((1, 0)),
        "poids synaptique non doublé"
    );
    assert_eq!(appris.engrammes_persistes(), 1, "un seul engramme");
    assert_eq!(appris.compteurs().rejeux, 1, "rejeu compté comme rejeu");
}

/// Deux décisions INDÉPENDANTES de contenu identique : pas de déduplication
/// par contenu. Chacune écrit son propre engramme, le poids synaptique s'accumule.
#[test]
fn contre_epreuve_contenu_identique_deux_decisions_independantes() {
    let store = ObrainStore::new_in_memory();
    let appris = ApprisNatif::nouveau(
        store.clone(),
        "cp2",
        "base:cp2",
        vec![("a".to_string(), "m1".to_string())],
    );
    // Deux identifiants DISTINCTS, même bras servi, même résultat.
    assert_eq!(
        cycle(&appris, 11, CLASSE_TEMOIN, "a", "m1", Resultat::Succes),
        Publication::Confirme
    );
    assert_eq!(
        cycle(&appris, 22, CLASSE_TEMOIN, "a", "m1", Resultat::Succes),
        Publication::Confirme
    );
    // Deux engrammes distincts (aucun dédup par contenu), poids synaptique accumulé.
    assert_eq!(
        appris.engrammes_persistes(),
        2,
        "deux observations indépendantes"
    );
    assert_eq!(
        appris.relire_synapse(CLASSE_TEMOIN, "a", "m1"),
        Some((2, 0))
    );
}

/// Échec RÉELLEMENT observé (`Stop::Failed`) : un échec est compté, et
/// l'énergie cognitive native est renforcée négativement (boost −ε, saturée à 0).
#[test]
fn contre_epreuve_echec_reel_compte_un_echec() {
    let store = ObrainStore::new_in_memory();
    let appris = ApprisNatif::nouveau(
        store.clone(),
        "cp3",
        "base:cp3",
        vec![("a".to_string(), "m1".to_string())],
    );
    let id = 3u128;
    appris
        .attribution
        .lock()
        .unwrap()
        .record(id, def(CLASSE_TEMOIN, "a", "m1"));
    appris
        .en_cours
        .lock()
        .unwrap()
        .insert(id, CLASSE_TEMOIN.to_string());
    let pick = Pick::new("a", "m1");
    // Le tour échoue réellement : `settle` reçoit `Stop::Failed`.
    executer(appris.settle(
        id,
        Some(&pick),
        &Stop::Failed("transport".to_string()),
        None,
    ));
    assert_eq!(
        appris.relire_synapse(CLASSE_TEMOIN, "a", "m1"),
        Some((0, 1))
    );
    // L'engramme porte le résultat observé, pas un verdict inventé.
    let evenement = cle("cp3", &id.to_string());
    assert_eq!(appris.relire_engram(&evenement).unwrap().resultat, "echec");
}

/// Tour interrompu SANS bras servi (`served = None`) : aucun bras nourri.
#[test]
fn contre_epreuve_tour_interrompu_sans_bras_servi() {
    let store = ObrainStore::new_in_memory();
    let appris = ApprisNatif::nouveau(
        store.clone(),
        "cp4",
        "base:cp4",
        vec![("a".to_string(), "m1".to_string())],
    );
    let id = 4u128;
    appris
        .attribution
        .lock()
        .unwrap()
        .record(id, def(CLASSE_TEMOIN, "a", "m1"));
    appris
        .en_cours
        .lock()
        .unwrap()
        .insert(id, CLASSE_TEMOIN.to_string());
    executer(appris.settle(id, None, &Stop::Interrupted, None));
    assert_eq!(appris.compteurs().served_none, 1, "tour interrompu compté");
    assert_eq!(
        appris.engrammes_persistes(),
        0,
        "aucune mutation sans bras servi"
    );
    assert_eq!(appris.relire_synapse(CLASSE_TEMOIN, "a", "m1"), None);
}

/// Publication REFUSÉE (écrivain périmé) : rien n'est écrit, l'issue est nommée.
#[test]
fn contre_epreuve_publication_refusee() {
    let d = std::env::temp_dir().join(format!("temoin_refus_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("dir");
    let store = ObrainStore::open(&d).expect("ouverture");
    // Arme le fencing, puis simule la reprise du bail par un autre écrivain.
    let authority = this::storage::writer_lease::FileAuthority::new(d.clone());
    store
        .enable_write_fencing_with(&authority)
        .expect("bail armé");
    store.fence_write_lease_for_test(1);
    assert!(store.check_write().is_err(), "le contrôle d'entrée refuse");

    let appris = ApprisNatif::nouveau(
        store.clone(),
        "cp5",
        "base:cp5",
        vec![("a".to_string(), "m1".to_string())],
    );
    let issue = cycle(&appris, 5, CLASSE_TEMOIN, "a", "m1", Resultat::Succes);
    assert_eq!(issue, Publication::Refus, "publication refusée, pas écrite");
    assert_eq!(appris.engrammes_persistes(), 0, "rien n'a été écrit");
    assert_eq!(appris.compteurs().publications_refusees, 1);
    // Le cycle est relâché (échec certain) : une nouvelle tentative est possible.
    assert_eq!(
        appris.attribution.lock().unwrap().etat(5).unwrap().etat,
        Etat::Recu,
        "échec certain relâche la réservation"
    );
    store.release_write_fencing();
    drop(appris);
    drop(store);
    let _ = std::fs::remove_dir_all(&d);
}

/// Réponse perdue puis RÉCONCILIATION : l'effet est attesté par le graphe,
/// confirmé une seule fois, jamais ré-publié à l'aveugle.
#[test]
fn contre_epreuve_reponse_perdue_puis_reconciliation() {
    let store = ObrainStore::new_in_memory();
    let appris = ApprisNatif::nouveau(
        store.clone(),
        "cp6",
        "base:cp6",
        vec![("a".to_string(), "m1".to_string())],
    );
    let id = 6u128;
    appris
        .attribution
        .lock()
        .unwrap()
        .record(id, def(CLASSE_TEMOIN, "a", "m1"));
    appris.attribution.lock().unwrap().recevoir(
        id,
        Observation {
            fournisseur: "a".to_string(),
            modele: "m1".to_string(),
            resultat: Resultat::Succes,
        },
    );
    let tentative = appris
        .attribution
        .lock()
        .unwrap()
        .reserver(id)
        .expect("réservation");
    // L'écriture a réellement eu lieu…
    assert_eq!(
        appris.publier(&tentative, id, CLASSE_TEMOIN, "a", "m1", Resultat::Succes),
        Publication::Confirme
    );
    // … mais la réponse est PERDUE : le cycle est marqué indéterminé, pas confirmé.
    assert!(
        appris
            .attribution
            .lock()
            .unwrap()
            .indetermine(id, tentative)
    );
    assert_eq!(
        appris.attribution.lock().unwrap().etat(id).unwrap().etat,
        Etat::Indetermine
    );
    // Pas de ré-publication aveugle : réservation refusée pendant Indetermine.
    assert!(appris.attribution.lock().unwrap().reserver(id).is_none());

    // Réconciliation : on relit le backend, l'effet y est attesté.
    let evenement = cle("cp6", &id.to_string());
    assert!(
        appris.relire_engram(&evenement).is_some(),
        "l'effet est attesté par le graphe après réconciliation"
    );
    assert!(appris.attribution.lock().unwrap().resoudre(
        id,
        tentative,
        RésolutionBackend::EffetConfirme
    ));
    assert_eq!(
        appris.attribution.lock().unwrap().etat(id).unwrap().etat,
        Etat::Confirme
    );
    assert_eq!(
        appris.engrammes_persistes(),
        1,
        "l'apprentissage est compté UNE fois"
    );
    assert_eq!(
        appris.relire_synapse(CLASSE_TEMOIN, "a", "m1"),
        Some((1, 0))
    );
}
