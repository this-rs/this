#![cfg(all(
    feature = "obrain",
    feature = "objects-toolbox",
    feature = "observations"
))]
//! **Démarrage à froid — la chaîne complète, sur le registre T3.**
//!
//! ```text
//! représentation inconnue → repli → résultat → formation native
//!        → persistance → rappel → influence sur la décision suivante
//! ```
//!
//! Ce témoin n'invente AUCUNE loi cognitive. Il emploie, dans l'ordre :
//! * `cognition::classer` — le classeur natif (vecteur + prototypes, aucun lexique) ;
//! * `TurnRouter` — le cycle `route → record → settle` réel ;
//! * `Decision::class_key()` — l'identité d'ATTRIBUTION arbitrée (jamais `repr.unknown`) ;
//! * `this::observations` — le registre durable T3 (`SubstrateAtomicEventLedger`),
//!   dont l'`ObservationId` est l'identité LOGIQUE de l'observation.
//!
//! ## Ce que chaque étape prouve, et par quoi
//!
//! | étape | preuve |
//! |---|---|
//! | représentation inconnue | `classer` sans prototype → `class: None`, `formation: Some` |
//! | repli | le routeur lit les bras de `repr.unknown` et APPLIQUE une paire |
//! | **aucune attribution fictive** | `class_key()` est `None` et `record` n'insère rien |
//! | résultat | `settle` reçoit la paire servie et l'issue réelle |
//! | formation native | la proposition vient de `classer`, pas du test |
//! | persistance | nœud prototype + identité, écrits puis `commit_wal`, magasin FERMÉ |
//! | rappel | magasin rouvert : le prototype est relu, `classer` rend `Established` |
//! | influence | même pool, même signature : seule la classe a changé, et le choix change |
//! | identité durable | le rejeu de la MÊME identité ne forme pas une seconde fois |
//!
//! ## L'étage ABSENT de ce témoin — l'optimisation physique
//!
//! Ce témoin couvre **5 des 6 étages** de la chaîne Learning natif : il ne
//! comporte PAS l'étape d'**optimisation physique** (remappage Hilbert /
//! compaction). Cet étage est précisément celui qui est ROUGE au SHA consolidé du
//! principal : `Writer::bulk_sort_by_hilbert` repermute les membres d'un engramme
//! sans remapper la zone des poids ni son empreinte, et la lecture quarantaine
//! alors une connaissance valide (`EngramIncoherent::EmpreinteDivergente`, note
//! `3ae9f1d2`). Le témoin Learning natif qui ajoutera cet étage devra démontrer la
//! conservation SANS perte de connaissance, sur le SHA consolidé — pas ici, pas
//! sur le pin expérimental, et sans contournement dans le harness.
//!
//! ## Ce qui est préservé
//!
//! Le contrôle **Beta-Bernoulli** : les statistiques restent des `ArmStats`
//! (`alpha`, `beta`) lues par le scoreur, jamais réécrites ici ; la formation ne
//! fabrique aucun pseudo-compte. Ce qui change d'un tour à l'autre est la CLASSE
//! par laquelle ces statistiques sont lues, pas les statistiques.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use async_trait::async_trait;
use obrain_common::types::{NodeId, Value};
use this::observations::{
    AtomicEventLedger, LedgerOutcome, ObservationLedger, observation_identity, resource_of_node,
};
use this::storage::obrain::ObrainStore;
use this_agent::Stop;
use this_harness::cognition::{
    CLASSE_INCONNUE, Classification, Formation, LearnedClass, Prototype, SemanticEncoder, TaskRepr,
    Uncertainty, classer,
};
use this_harness::routing::{
    ArmKey, ArmStats, Candidate, Capabilities, CostBasis, Decision, Learning, MemoryPool, Pick,
    RouterSpec, RoutingSettings, SequenceSeeds, TurnInput, TurnRouter,
};

// ── Le banc : une représentation CONTRÔLÉE (pas un dictionnaire) ───────────
//
// Deux tournures, deux vecteurs orthogonaux. Ce n'est pas un lexique : le test
// décide de la correspondance, comme le banc L4 ; aucun mot n'est interprété.

const ALPHA: &str = "tourne la question dans l'autre sens";
const BETA: &str = "résume ce qui a été décidé";

fn vecteur(texte: &str) -> Option<Vec<f32>> {
    match texte {
        ALPHA => Some(vec![1.0, 0.0, 0.0]),
        BETA => Some(vec![0.0, 1.0, 0.0]),
        _ => None,
    }
}

struct Encodeur;
impl SemanticEncoder for Encodeur {
    fn encode(&self, text: &str) -> Option<Vec<f32>> {
        vecteur(text)
    }
}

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

// ── L'encodage du consommateur (octets opaques pour le registre) ──────────
//
// `ObservationDefinition` d'obrain décrit une observation d'ENGRAMME (ensemble
// de `NodeId` + erreur de prédiction) : elle n'a pas de place pour le contenu
// d'une observation de ROUTAGE (vecteur, paire, issue). Le registre est
// générique par construction (« tout est octets opaques ») : le consommateur
// fournit donc SON encodage, versionné et préfixé, et n'emprunte pas celui de
// l'adaptateur cognitif — qui reste juste pour les engrammes.

const PREFIXE_DEFINITION: &[u8] = b"t3/harness-obs/v1";
const PREFIXE_EFFET: &[u8] = b"t3/harness-formation/v1";

fn definition_bytes(v: &[f32], provider: &str, model: &str, issue: bool) -> Vec<u8> {
    let mut out = PREFIXE_DEFINITION.to_vec();
    out.push(v.len() as u8);
    for x in v {
        out.extend_from_slice(&x.to_bits().to_le_bytes());
    }
    for s in [provider, model] {
        out.extend_from_slice(&(s.len() as u16).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
    }
    out.push(u8::from(issue));
    out
}

fn effet_bytes(classe: &str, v: &[f32]) -> Vec<u8> {
    let mut out = PREFIXE_EFFET.to_vec();
    out.extend_from_slice(&(classe.len() as u16).to_le_bytes());
    out.extend_from_slice(classe.as_bytes());
    out.push(v.len() as u8);
    for x in v {
        out.extend_from_slice(&x.to_bits().to_le_bytes());
    }
    out
}

// ── L'apprenant : prototypes lus dans le graphe, bras lus par classe ──────

/// Un règlement reçu par l'apprentissage : quelle décision, quelle classe lui a
/// été attribuée (absente = aucune), quelle paire a SERVI, et l'issue.
struct Reglement {
    id: u128,
    classe: Option<String>,
    servi: Pick,
    issue_ok: bool,
}

struct Appris {
    store: Arc<ObrainStore>,
    /// Les bras, par classe. Semés par le test, JAMAIS modifiés par le cycle.
    bras: HashMap<String, Vec<ArmStats>>,
    /// `decision_id → classe attribuée` (absente = aucune attribution).
    en_cours: RefCell<HashMap<u128, String>>,
    /// Les règlements réellement reçus, dans l'ordre.
    regles: RefCell<Vec<Reglement>>,
    /// Combien de décisions ont été attribuées (0 pour un tour sans connaissance).
    attributions: Cell<u32>,
}

impl Appris {
    fn new(store: Arc<ObrainStore>, bras: HashMap<String, Vec<ArmStats>>) -> Self {
        Self {
            store,
            bras,
            en_cours: RefCell::new(HashMap::new()),
            regles: RefCell::new(Vec::new()),
            attributions: Cell::new(0),
        }
    }

    /// Les prototypes PERSISTÉS, relus depuis le graphe (pas depuis la mémoire
    /// du processus : c'est ce qui rend le rappel réel).
    fn prototypes(&self) -> Vec<Prototype> {
        let r = self
            .store
            .execute_query(
                "gql",
                "MATCH (p:prototype) RETURN p.nom AS n, p.vecteur AS v",
                10_000,
            )
            .expect("lecture des prototypes");
        let colonnes: Vec<String> = r
            .get("columns")
            .and_then(|c| c.as_array())
            .expect("colonnes")
            .iter()
            .map(|v| v.as_str().expect("nom de colonne").to_string())
            .collect();
        let idx = |nom: &str| {
            colonnes
                .iter()
                .position(|c| c == nom)
                .unwrap_or_else(|| panic!("colonne '{nom}' absente : {colonnes:?}"))
        };
        let (in_, iv) = (idx("n"), idx("v"));
        // `create_node` rend un `NodeId` ; la ressource du registre est son
        // encodage 8 octets big-endian (voir `resource_of_node`).
        r.get("rows")
            .and_then(|v| v.as_array())
            .expect("lignes")
            .iter()
            .map(|ligne| {
                let l = ligne.as_array().expect("ligne");
                let nom = l[in_].as_str().expect("nom textuel").to_string();
                let v: Vec<f32> = l[iv]
                    .as_array()
                    .expect("vecteur en liste")
                    .iter()
                    .map(|x| x.as_f64().expect("composante numérique") as f32)
                    .collect();
                Prototype {
                    class: LearnedClass(nom),
                    vector: v,
                }
            })
            .collect()
    }
}

#[async_trait(?Send)]
impl Learning for Appris {
    async fn classify(&self, repr: &TaskRepr) -> Classification {
        // Le classeur NATIF : aucun mot, seulement des vecteurs et des prototypes.
        classer(repr, &self.prototypes(), 0.95, 1_000)
    }

    async fn arms(&self, class: &str) -> Vec<ArmStats> {
        self.bras.get(class).cloned().unwrap_or_default()
    }

    async fn record(&self, d: &Decision) {
        // La règle arbitrée : on n'attribue QUE ce que la décision déclare comme
        // identité constituée. `d.used` dit qu'un tour a réellement eu lieu.
        if d.used.is_some()
            && let Some(c) = d.class_key()
        {
            self.attributions.set(self.attributions.get() + 1);
            self.en_cours.borrow_mut().insert(d.id, c);
        }
    }

    async fn settle(&self, id: u128, served: Option<&Pick>, stop: &Stop, _code: Option<&str>) {
        let Some(p) = served else { return };
        let classe = self.en_cours.borrow_mut().remove(&id);
        self.regles.borrow_mut().push(Reglement {
            id,
            classe,
            servi: p.clone(),
            issue_ok: matches!(stop, Stop::Done),
        });
    }
}

fn faire_routeur(appris: Rc<Appris>) -> TurnRouter {
    let pool = Rc::new(MemoryPool::new(vec![cand("a", "m1"), cand("b", "m2")]));
    TurnRouter::new(
        RouterSpec::new(
            pool,
            Rc::new(SequenceSeeds::from(11)),
            "a".to_string(),
            "m1".to_string(),
        )
        .learning(appris)
        .encoder(Rc::new(Encodeur))
        .auto()
        .settings(reglages()),
    )
}

// ── La formation : nœud prototype + identité, sur le registre T3 ──────────

/// Crée le nœud prototype (la RESSOURCE du registre), puis applique l'événement
/// avec l'identité logique `k`. Rend `(NodeId, issue)`.
///
/// L'identité vient de l'APPELANT (`k`), pas d'un `pid` ni d'un compteur local :
/// `observation_identity` n'est qu'un encodage. Le nœud est créé et validé
/// AVANT l'application, parce que le registre exige une ressource existante
/// (refus nommé sinon) — l'identité et l'effet, eux, sont bien écrits dans la
/// MÊME bascule.
fn former(
    store: &Arc<ObrainStore>,
    registre: &ObservationLedger,
    k: u128,
    classe: &str,
    v: &[f32],
    definition: &[u8],
) -> (NodeId, LedgerOutcome) {
    let mut s = store.db().session();
    s.begin_transaction().expect("begin");
    let n = s.create_node(&["prototype"]);
    s.set_node_property(n, "nom", Value::String(classe.into()));
    // `Value::List` de flottants : la lecture GQL rend un tableau JSON de
    // nombres, sans ambiguïté d'encodage. (`Value::Vector` a un piège mesuré —
    // note « Ne PAS migrer `_vec2` vers `Value::Vector` ».)
    let liste: Arc<[Value]> = v
        .iter()
        .map(|x| Value::Float64(f64::from(*x)))
        .collect::<Vec<_>>()
        .into();
    s.set_node_property(n, "vecteur", Value::List(liste));
    s.commit().expect("commit du prototype");
    store.commit_wal().expect("durabilité du prototype");

    let issue = registre
        .ledger()
        .apply_event(
            &observation_identity(k).0,
            &resource_of_node(n.0),
            definition,
            0,
            &effet_bytes(classe, v),
            1,
        )
        .expect("le registre rend une ISSUE, pas une erreur");
    (n, issue)
}

fn compter_prototypes(store: &Arc<ObrainStore>) -> usize {
    let r = store
        .execute_query("gql", "MATCH (p:prototype) RETURN p.nom AS n", 10_000)
        .expect("comptage");
    r.get("rows")
        .and_then(|v| v.as_array())
        .map(|l| l.len())
        .unwrap_or(0)
}

fn base(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!(
        "t3_demarrage_froid_{tag}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let _ = std::fs::remove_dir_all(&d);
    d
}

/// Deux paires, deux classes : les bras de `repr.unknown` préfèrent `a`,
/// ceux de la classe formée préfèrent `b`. Écarts énormes (100:1) pour que
/// le tirage Beta ne puisse pas inverser l'ordre : la seule variable est la CLASSE.
fn bras_semes() -> HashMap<String, Vec<ArmStats>> {
    let mut m = HashMap::new();
    m.insert(
        CLASSE_INCONNUE.to_string(),
        vec![
            ArmStats::fresh(ArmKey::new(CLASSE_INCONNUE, "a", "m1"), 100.0, 1.0),
            ArmStats::fresh(ArmKey::new(CLASSE_INCONNUE, "b", "m2"), 1.0, 100.0),
        ],
    );
    m.insert(
        "repr.c0".to_string(),
        vec![
            ArmStats::fresh(ArmKey::new("repr.c0", "a", "m1"), 1.0, 100.0),
            ArmStats::fresh(ArmKey::new("repr.c0", "b", "m2"), 100.0, 1.0),
        ],
    );
    m
}

#[test]
fn demarrage_a_froid_de_la_representation_inconnue_a_l_influence() {
    let d = base("chaine");
    let k: u128 = 0x9f2c_1a4b_5d6e_7081_92a3_b4c5_d6e7_f809; // identité fournie
    let v = vecteur(ALPHA).expect("vecteur");

    // ── 1. Le magasin neuf, le registre, l'apprenant sans aucun prototype ──
    let store = ObrainStore::open(&d).expect("ouverture du magasin");
    let registre = ObservationLedger::from_store(&store).expect("registre durable");
    let appris = Rc::new(Appris::new(store.clone(), bras_semes()));
    assert!(
        appris.prototypes().is_empty(),
        "démarrage à froid : AUCUN prototype persisté"
    );
    let routeur1 = faire_routeur(Rc::clone(&appris));

    // ── 2. Représentation inconnue → repli → résultat ──────────────────────
    let routed = run(routeur1.route(TurnInput {
        text: ALPHA,
        has_images: false,
        hints: Default::default(),
        honored: true,
    }));
    let d1 = routed.decision.clone().expect("décision du tour 1");
    assert!(d1.applied, "le repli APPLIQUE une paire (politique neutre)");
    let servi1 = d1.used.clone().expect("un tour servi a une paire");
    assert_eq!(
        (servi1.provider_id.as_str(), servi1.model.as_str()),
        ("a", "m1"),
        "sans connaissance, les bras de {CLASSE_INCONNUE} décident"
    );
    // Aucune attribution fictive : ni `repr.unknown`, ni `chat.general`.
    assert_eq!(
        d1.class_key(),
        None,
        "représentation inconnue : aucune identité constituée, donc aucune attribution"
    );
    run(routeur1.record(&d1));
    assert_eq!(
        appris.attributions.get(),
        0,
        "record n'attribue RIEN sans identité constituée"
    );
    run(routeur1.settle(&Stop::Done, None, true));
    assert_eq!(
        appris.regles.borrow().len(),
        1,
        "le résultat est bien parvenu à l'apprentissage"
    );
    {
        let r = &appris.regles.borrow()[0];
        assert_eq!(r.id, d1.id, "le règlement porte la décision qui l'a ouvert");
        assert_eq!(
            (&r.servi.provider_id, &r.servi.model),
            (&servi1.provider_id, &servi1.model),
            "le règlement porte la paire qui a RÉELLEMENT servi"
        );
        assert!(r.issue_ok, "l'issue réelle du tour 1 est parvenue");
        assert_eq!(
            r.classe, None,
            "le résultat du tour 1 n'est attribué à aucune classe"
        );
    }

    // ── 3. Formation NATIVE : la proposition vient de `classer` ────────────
    let repr = TaskRepr {
        embedding: Some(v.clone()),
        ..Default::default()
    };
    let c1 = run(appris.classify(&repr));
    assert!(
        c1.class.is_none(),
        "aucune connaissance n'est encore constituée"
    );
    assert_eq!(c1.uncertainty, Uncertainty::Formed(0.0));
    let formation: &Formation = c1.formation.as_ref().expect("proposition de formation");
    assert_eq!(
        formation.vector, v,
        "la proposition porte la représentation observée"
    );

    // ── 4. Persistance : nœud + identité, puis magasin FERMÉ ──────────────
    let definition = definition_bytes(&v, &servi1.provider_id, &servi1.model, true);
    let (n, issue) = former(&store, &registre, k, "repr.c0", &v, &definition);
    assert_eq!(issue, LedgerOutcome::Applied, "première application");
    assert_eq!(
        registre.revision(&resource_of_node(n.0)).expect("révision"),
        1
    );
    assert_eq!(compter_prototypes(&store), 1);

    // Rejeu de la MÊME identité : aucune seconde formation, aucun second compte.
    let rejeu = registre
        .ledger()
        .apply_event(
            &observation_identity(k).0,
            &resource_of_node(n.0),
            &definition,
            0,
            &effet_bytes("repr.c0", &v),
            1,
        )
        .expect("rejeu");
    match rejeu {
        LedgerOutcome::AlreadyApplied { revision, .. } => assert_eq!(
            revision, 1,
            "le rejeu rend la révision ENREGISTRÉE, pas une nouvelle"
        ),
        autre => {
            panic!("le rejeu d'une identité connue doit rendre AlreadyApplied, obtenu {autre:?}")
        }
    }
    assert_eq!(
        compter_prototypes(&store),
        1,
        "le rejeu ne crée pas une seconde connaissance"
    );

    store.commit_wal().expect("durabilité avant fermeture");
    drop(routeur1);
    drop(appris);
    drop(registre);
    drop(store);

    // ── 5. Rappel : magasin ROUVERT, apprenant NEUF, prototypes relus ──────
    let store2 = ObrainStore::open(&d).expect("réouverture du magasin");
    let registre2 = ObservationLedger::from_store(&store2).expect("registre durable");
    assert_eq!(
        registre2
            .revision(&resource_of_node(n.0))
            .expect("révision"),
        1,
        "l'identité et sa révision survivent à la fermeture du magasin"
    );
    let appris2 = Rc::new(Appris::new(store2.clone(), bras_semes()));
    let prototypes = appris2.prototypes();
    assert_eq!(prototypes.len(), 1, "UN prototype persisté, relu du graphe");
    assert_eq!(prototypes[0].class.as_str(), "repr.c0");

    let repr2 = TaskRepr {
        embedding: Some(v.clone()),
        ..Default::default()
    };
    let c2 = run(appris2.classify(&repr2));
    assert_eq!(
        c2.class.as_ref().map(LearnedClass::as_str),
        Some("repr.c0"),
        "rappel : la représentation rejoint la connaissance constituée"
    );
    assert!(matches!(c2.uncertainty, Uncertainty::Established(_)));
    assert!(
        c2.formation.is_none(),
        "une connaissance constituée ne se re-propose pas"
    );

    // ── 6. Influence : MÊME pool, MÊME signature, seule la CLASSE change ───
    let routeur2 = faire_routeur(Rc::clone(&appris2));
    let routed2 = run(routeur2.route(TurnInput {
        text: ALPHA,
        has_images: false,
        hints: Default::default(),
        honored: true,
    }));
    let d2 = routed2.decision.clone().expect("décision du tour 2");
    assert_eq!(
        d2.class_key().as_deref(),
        Some("repr.c0"),
        "l'attribution du tour 2 suit la connaissance rappelée"
    );
    let servi2 = d2.used.clone().expect("paire servie au tour 2");
    assert_eq!(
        (servi2.provider_id.as_str(), servi2.model.as_str()),
        ("b", "m2"),
        "le choix a CHANGÉ : il est maintenant lu dans les bras de la classe formée"
    );
    run(routeur2.record(&d2));
    assert_eq!(
        appris2.attributions.get(),
        1,
        "record attribue la connaissance rappelée"
    );
    run(routeur2.settle(&Stop::Done, None, true));
    assert_eq!(
        appris2.regles.borrow()[0].classe.as_deref(),
        Some("repr.c0"),
        "le résultat du tour 2 est attribué à la classe"
    );

    // ── 7. Le contrôle Beta-Bernoulli est intact ──────────────────────────
    let semes = bras_semes();
    for (classe, attendus) in &semes {
        let lus = run(appris2.arms(classe));
        assert_eq!(
            lus.len(),
            attendus.len(),
            "la formation n'ajoute aucun bras à {classe}"
        );
        for (a, b) in lus.iter().zip(attendus.iter()) {
            assert_eq!(
                (a.alpha, a.beta, a.n),
                (b.alpha, b.beta, b.n),
                "alpha/beta intacts"
            );
        }
    }

    store2.commit_wal().expect("flush final");
}
