//! H3 natif — **tranche 1** : la RÉVISION inscrite et la résolution comparée.
//!
//! La création inscrite n'est PAS livrée : `creer` est resté au texte d'origine, et les deux
//! témoins `prerequis_*` mesurent le prérequis natif manquant (une préparation de création).
//! Aucun test d'ici ne suppose qu'une inscription précède la visibilité d'une création.
//!
//! Chaque contre-épreuve montre aussi ce que la résolution NATIVE seule aurait conclu : c'est
//! l'écart entre « intégrale pour le substrat » et « compatible avec l'attendu » qui justifie
//! le contrat.
#![cfg(feature = "obrain-cognitive")]

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;

use obrain_common::types::{NodeId, PropertyKey, Value};
use obrain_core::graph::traits::{GraphStore, GraphStoreMut};
use obrain_engine::ObrainDB;
use obrain_substrate::{
    EtatPropriete, IssuePublication, ModePublication, REFERENCE_TENTATIVE_MAGIC,
    REFERENCE_TENTATIVE_VERSION, ReferenceTentative, SubstrateStore,
};
use this::memoire::{
    AdaptateurNatif, AttenduTentative, DivergenceReference, ErreurAttendu, ErreurStockage,
    FaitPublie, InscriptionAttendu, IntegriteTentative, LABEL_FAIT, Memoire, PROP_PROJET,
    PROP_TEXTE, Resultat, StockageFait, VerdictAttendu,
};

/// L'identité logique de l'hôte : opaque pour This, jamais fabriquée ici.
const K: u128 = 0x0123_4567_89ab_cdef_0123_4567_89ab_cdef;

fn repertoire() -> PathBuf {
    std::env::temp_dir().join(format!(
        "this-h3-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ))
}

struct Banc {
    db: ObrainDB,
    store: Arc<SubstrateStore>,
    adaptateur: AdaptateurNatif,
    chemin: PathBuf,
}

fn banc() -> Banc {
    let chemin = repertoire();
    let _ = std::fs::remove_dir_all(&chemin);
    std::fs::create_dir_all(&chemin).expect("répertoire");
    let db = ObrainDB::open(&chemin).expect("open");
    let store = db.substrate_handle().expect("substrate");
    let adaptateur = AdaptateurNatif::nouveau(store.clone());
    Banc {
        db,
        store,
        adaptateur,
        chemin,
    }
}

impl Banc {
    fn fin(self) {
        self.db.close().expect("close");
        let _ = std::fs::remove_dir_all(&self.chemin);
    }
}

/// L'hôte qui inscrit pour de bon et garde ce qu'il a reçu.
#[derive(Default)]
struct Journal {
    vus: RefCell<Vec<AttenduTentative>>,
}

impl Journal {
    fn dernier(&self) -> AttenduTentative {
        self.vus
            .borrow()
            .last()
            .cloned()
            .expect("un attendu inscrit")
    }
}

impl InscriptionAttendu for Journal {
    fn inscrire(&self, attendu: &AttenduTentative) -> Result<(), String> {
        self.vus.borrow_mut().push(attendu.clone());
        Ok(())
    }
}

/// L'hôte dont l'inscription échoue (disque plein, journal fermé…).
struct Refuse;

impl InscriptionAttendu for Refuse {
    fn inscrire(&self, _: &AttenduTentative) -> Result<(), String> {
        Err("disque plein".to_string())
    }
}

/// L'état NATIF d'une des deux clés factuelles. Jamais une erreur convertie en absence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cle {
    Presente,
    Absente,
    Supprimee,
    RessourceInexistante,
}

/// L'état natif de `nom` sur `cible`. Une erreur de lecture est PROPAGÉE : l'assimiler à « pas
/// lisible » est exactement le défaut reproché à `lister`.
fn cle(store: &Arc<SubstrateStore>, cible: NodeId, nom: &str) -> Result<Cle, String> {
    match store.lire_etat_propriete(cible, nom) {
        Ok(EtatPropriete::Presente { .. }) => Ok(Cle::Presente),
        Ok(EtatPropriete::Absente) => Ok(Cle::Absente),
        Ok(EtatPropriete::Supprimee(_)) => Ok(Cle::Supprimee),
        Ok(EtatPropriete::RessourceInexistante) => Ok(Cle::RessourceInexistante),
        Err(e) => Err(format!("lecture native de `{nom}` : {e}")),
    }
}

/// Ce que l'hôte LIT du fait au moment de l'inscription : `Ok(None)` = absent,
/// `Ok(Some)` = présent avec ses deux propriétés, `Err` = erreur de lecture PROPAGÉE (jamais
/// confondue avec « absent » — c'est exactement le défaut reproché à `lister`).
type LectureAuCallback = Result<Option<(String, String)>, String>;

/// L'hôte qui regarde le store AU MOMENT de l'inscription. Sur une révision, il doit voir le
/// texte ANTÉRIEUR : si la révision y était déjà visible, l'inscription ne précéderait plus la
/// publication.
struct Observateur<'a> {
    adaptateur: &'a AdaptateurNatif,
    store: &'a Arc<SubstrateStore>,
    lisible: RefCell<Option<LectureAuCallback>>,
    natif: RefCell<Option<(Cle, Cle)>>,
    attendu: RefCell<Option<AttenduTentative>>,
}

impl<'a> Observateur<'a> {
    fn new(adaptateur: &'a AdaptateurNatif, store: &'a Arc<SubstrateStore>) -> Self {
        Self {
            adaptateur,
            store,
            lisible: RefCell::new(None),
            natif: RefCell::new(None),
            attendu: RefCell::new(None),
        }
    }
}

impl InscriptionAttendu for Observateur<'_> {
    fn inscrire(&self, attendu: &AttenduTentative) -> Result<(), String> {
        let cible = attendu.reference().cible();
        // Les DEUX clés, séparément, et l'erreur PROPAGÉE (jamais « pas lisible »).
        let texte = cle(self.store, cible, PROP_TEXTE)?;
        let projet = cle(self.store, cible, PROP_PROJET)?;
        *self.natif.borrow_mut() = Some((texte, projet));
        *self.lisible.borrow_mut() =
            Some(self.adaptateur.lire(cible.0).map_err(|e| format!("{e:?}")));
        *self.attendu.borrow_mut() = Some(attendu.clone());
        Ok(())
    }
}

/// L'hôte qui GARDE l'attendu (donc la référence) puis refuse : le refus est total côté store,
/// mais la trace de ce qui a été inscrit reste chez l'hôte — c'est ce qu'il résoudra.
#[derive(Default)]
struct RefuseApresInscription {
    vus: RefCell<Vec<AttenduTentative>>,
}

impl InscriptionAttendu for RefuseApresInscription {
    fn inscrire(&self, attendu: &AttenduTentative) -> Result<(), String> {
        self.vus.borrow_mut().push(attendu.clone());
        Err("journal fermé".to_string())
    }
}

/// L'attendu qu'un hôte aurait reçu à la CRÉATION. Cette tranche ne l'offre pas (création
/// inscrite non livrée) : le témoin le construit depuis la référence RÉELLE du `creer`, pour
/// éprouver la comparaison et la résolution.
fn attendu_de_creation(b: &Banc, fait: &FaitPublie, k: u128) -> AttenduTentative {
    let (texte, projet) = b.adaptateur.lire(fait.id).expect("lu").expect("présent");
    AttenduTentative::new(
        k,
        reference(fait),
        vec![paire(PROP_PROJET, &projet), paire(PROP_TEXTE, &texte)],
        vec![],
    )
    .expect("attendu de création bien formé")
}

/// Une référence OBRT v2 dérivée de `r`, avec un autre domaine et/ou d'autres clés.
fn variante(
    r: &ReferenceTentative,
    domaine: Option<u128>,
    cles: Option<&[&str]>,
) -> ReferenceTentative {
    let mut out = Vec::new();
    out.extend_from_slice(&REFERENCE_TENTATIVE_MAGIC);
    out.push(REFERENCE_TENTATIVE_VERSION);
    out.extend_from_slice(&r.auteur().to_le_bytes());
    out.extend_from_slice(&r.horloge().to_le_bytes());
    out.extend_from_slice(&r.cible().0.to_le_bytes());
    out.extend_from_slice(&domaine.unwrap_or(r.domaine()).to_be_bytes());
    let cles: Vec<String> = match cles {
        Some(c) => c.iter().map(|s| s.to_string()).collect(),
        None => r.effets().to_vec(),
    };
    out.extend_from_slice(&(cles.len() as u32).to_le_bytes());
    for cle in &cles {
        out.extend_from_slice(&(cle.len() as u32).to_le_bytes());
        out.extend_from_slice(cle.as_bytes());
    }
    ReferenceTentative::from_bytes(&out).expect("octets OBRT bien formés")
}

fn reference(fait: &FaitPublie) -> ReferenceTentative {
    fait.reference.clone().expect("référence de la mutation")
}

fn paire(cle: &str, valeur: &str) -> (String, Value) {
    (cle.to_string(), Value::from(valeur))
}

fn verdict(b: &Banc, recue: &ReferenceTentative, attendu: &AttenduTentative) -> VerdictAttendu {
    b.adaptateur
        .resoudre_verifie(recue, attendu)
        .expect("résolution")
}

// ── L'inscription précède la publication ────────────────────────────────────

#[test]
fn l_attendu_est_inscrit_avant_la_publication_et_porte_k_domaine_cible_et_octets_exacts() {
    let b = banc();
    let fait = b.adaptateur.creer("p", "v1").expect("créé");
    let observateur = Observateur::new(&b.adaptateur, &b.store);
    let revise = b
        .adaptateur
        .corriger_inscrit(fait.id, "p", "v2", K, &observateur)
        .expect("révisé");

    // À l'inscription, la révision n'est PAS encore publiée : le store lit encore v1.
    assert_eq!(
        observateur.lisible.borrow().clone(),
        Some(Ok(Some(("v1".to_string(), "p".to_string())))),
        "au moment de l'inscription, la révision n'est pas visible"
    );
    assert_eq!(
        observateur.natif.borrow().clone(),
        Some((Cle::Presente, Cle::Presente)),
        "les deux clés, lues séparément : elles portent encore les valeurs antérieures"
    );
    assert_eq!(revise.integrite, IntegriteTentative::Integrale);
    assert_eq!(
        b.adaptateur.lire(fait.id).expect("lu"),
        Some(("v2".to_string(), "p".to_string())),
        "après publication, la révision est visible"
    );

    let attendu = observateur.attendu.borrow().clone().expect("attendu remis");
    assert_eq!(attendu.k(), K, "le K de l'hôte est porté tel quel");
    assert_eq!(
        attendu.octets(),
        reference(&revise).to_bytes(),
        "octets OBRT exacts"
    );
    assert_eq!(attendu.reference().domaine(), b.store.domaine_id());
    assert_eq!(attendu.reference().cible().0, fait.id);
    assert_eq!(
        attendu.ecritures(),
        [paire(PROP_TEXTE, "v2")].as_slice(),
        "révision : `texte` est la seule écriture"
    );
    assert_eq!(
        attendu.preconditions(),
        [paire(PROP_PROJET, "p")].as_slice(),
        "révision : `projet` est épinglé en précondition, jamais écrit"
    );
    b.fin();
}

#[test]
fn la_revision_ecrit_le_texte_et_epingle_le_projet_en_precondition() {
    let b = banc();
    let fait = b.adaptateur.creer("p", "v1").expect("créé");
    let journal = Journal::default();
    let revise = b
        .adaptateur
        .corriger_inscrit(fait.id, "p", "v2", K + 1, &journal)
        .expect("révisé");
    let attendu = journal.dernier();
    assert_eq!(attendu.k(), K + 1);
    assert_eq!(attendu.ecritures(), [paire("texte", "v2")].as_slice());
    assert_eq!(
        attendu.preconditions(),
        [paire("projet", "p")].as_slice(),
        "le projet est lu et épinglé, pas écrit"
    );
    assert_eq!(
        attendu.reference().effets(),
        ["texte".to_string()].as_slice()
    );
    assert_eq!(attendu.octets(), reference(&revise).to_bytes());
    b.fin();
}

// ── Le SERVICE expose la révision inscrite par le trait, pas seulement l'adaptateur ────────
//
// `corriger_inscrit` vit sur `StockageFait` (objet `Arc<dyn>`), et `Memoire::reviser_inscrit`
// le fait passer par le MÊME chemin confirmé que `reviser` : inscription avant publication,
// puis relecture. Les deux témoins ci-dessous passent par le service, jamais par
// `AdaptateurNatif::corriger_inscrit` directement.
//
// LIMITE ASSUMÉE : le K est une constante et le callback est en MÉMOIRE. Ces témoins prouvent le
// PASSAGE du K et l'ORDRE inscription/publication ; ils ne prouvent NI l'émission native du K par
// l'hôte, NI la durabilité de son journal (volet hôte B1/38791).

/// Le callback précède la publication, à travers le service : au moment de l'inscription, le
/// store lit encore le texte ANTÉRIEUR, et le service ne confirme qu'après publication intégrale
/// et relecture.
#[test]
fn le_service_inscrit_avant_publication_et_confirme_par_relecture() {
    let b = banc();
    let adaptateur = Arc::new(AdaptateurNatif::nouveau(b.store.clone()));
    let memoire = Memoire::new(adaptateur.clone());

    let Resultat::Ecrit { id, .. } = memoire.memoriser("p", "v1") else {
        panic!("mémorisation attendue");
    };

    let observateur = Observateur::new(adaptateur.as_ref(), &b.store);
    let revise = match memoire.reviser_inscrit("p", id, "v2", K, &observateur) {
        Resultat::Ecrit { id: fid, reference } => {
            assert_eq!(fid, id, "le même fait");
            reference.expect("référence de la mutation")
        }
        autre => panic!("révision inscrite attendue, mesuré {autre:?}"),
    };

    // À l'inscription, la révision n'est PAS encore publiée : le store lit encore v1.
    assert_eq!(
        observateur.lisible.borrow().clone(),
        Some(Ok(Some(("v1".to_string(), "p".to_string())))),
        "au moment de l'inscription, la révision n'est pas visible"
    );
    assert_eq!(
        observateur.natif.borrow().clone(),
        Some((Cle::Presente, Cle::Presente)),
        "les deux clés, lues séparément : elles portent encore les valeurs antérieures"
    );

    let attendu = observateur.attendu.borrow().clone().expect("attendu remis");
    assert_eq!(attendu.k(), K, "le K de l'hôte est porté tel quel");
    assert_eq!(attendu.octets(), revise.to_bytes(), "octets OBRT exacts");
    assert_eq!(attendu.reference().domaine(), b.store.domaine_id());
    assert_eq!(attendu.reference().cible().0, id);
    assert_eq!(
        attendu.ecritures(),
        [paire(PROP_TEXTE, "v2")].as_slice(),
        "révision : `texte` est la seule écriture"
    );
    assert_eq!(
        attendu.preconditions(),
        [paire(PROP_PROJET, "p")].as_slice(),
        "révision : `projet` est épinglé en précondition, jamais écrit"
    );

    // Le service confirme par relecture, pas par un identifiant brut.
    assert_eq!(
        memoire.faits().expect("liste"),
        vec![(id, "v2".to_string(), "p".to_string())],
        "le service relit la correction"
    );
    b.fin();
}

/// Un journal qui refuse laisse le fait antérieur intact, à travers le service : `Refuse`, pas
/// une indétermination, et la liste sert encore l'ancien texte.
#[test]
fn le_journal_refuse_la_revision_inscrite_via_le_service_et_le_fait_reste_intact() {
    let b = banc();
    let adaptateur = Arc::new(AdaptateurNatif::nouveau(b.store.clone()));
    let memoire = Memoire::new(adaptateur.clone());

    let Resultat::Ecrit { id, .. } = memoire.memoriser("p", "v1") else {
        panic!("mémorisation attendue");
    };

    match memoire.reviser_inscrit("p", id, "v2", K, &Refuse) {
        Resultat::Refuse { raison } => {
            assert!(raison.contains("aucune propriété factuelle"), "{raison}");
            assert!(raison.contains("disque plein"), "{raison}");
        }
        autre => panic!("attendu un refus d'inscription, mesuré {autre:?}"),
    }

    assert_eq!(
        memoire.faits().expect("liste"),
        vec![(id, "v1".to_string(), "p".to_string())],
        "le texte antérieur est intact"
    );
    b.fin();
}

// ── Un échec d'inscription interdit la publication ──────────────────────────

// ── Prérequis natif : la CRÉATION inscrite n'est pas livrable (caractérisation) ──────────
//
// Une création inscrite exigerait une **préparation de création** : la référence avant toute
// visibilité. Le pin n'en a pas — `Precondition` est opaque, construite par
// `capturer_precondition(cible, ..)` sur un nœud EXISTANT, et `preparer_transformation` exige
// `precondition.cible == cible`. Les deux témoins ci-dessous mesurent les deux raisons pour
// lesquelles ni « créer puis préparer » ni « retirer le label après coup » ne sont sûrs.

/// Créer, capturer, préparer, puis ABANDONNER (ce que ferait une inscription refusée) laisse un
/// nœud `:Fait` nu — et `lister` rend alors la liste ENTIÈRE illisible, fait antérieur compris.
#[test]
fn prerequis_une_creation_abandonnee_empoisonne_la_liste_entiere() {
    let b = banc();
    let fait = b
        .adaptateur
        .creer("p", "un fait bien publié")
        .expect("créé");
    // La séquence EXACTE d'une création inscrite refusée, par les primitives publiques.
    let cible = b.store.create_node(&[LABEL_FAIT]);
    let pre = b
        .store
        .capturer_precondition(cible, &[PROP_TEXTE, PROP_PROJET])
        .expect("capture");
    let prep = b
        .store
        .preparer_transformation(
            cible,
            &[
                (PROP_TEXTE, Value::from("jamais publié")),
                (PROP_PROJET, Value::from("p")),
            ],
            &pre,
            ModePublication::Strict,
        )
        .expect("préparation");
    drop(prep); // l'inscription a refusé : RIEN n'est publié

    // Le défaut mesuré : le fait ANTÉRIEUR devient illisible par la liste, et le rappel avec lui.
    let memoire = Memoire::new(Arc::new(AdaptateurNatif::nouveau(b.store.clone())));
    match memoire.faits() {
        Err(ErreurStockage::AConfirmer { raison, .. }) => {
            assert!(raison.contains(":Fait"), "{raison}");
        }
        autre => panic!("le nœud nu doit rendre la liste illisible, mesuré {autre:?}"),
    }
    assert!(
        memoire.rappeler("p", "publié", 5).is_err(),
        "le rappel passe par la liste : il échoue aussi"
    );
    // La perte est celle de la LISTE : le fait antérieur reste lisible PAR SON ID.
    assert_eq!(
        b.adaptateur.lire(fait.id).expect("lu"),
        Some(("un fait bien publié".to_string(), "p".to_string()))
    );
    b.fin();
}

/// Et une compensation par retrait de label serait PIRE : la cible d'une tentative abandonnée
/// n'est pas réservée. Un AUTRE écrivain y publie légitimement — son fait doit rester lisible,
/// listé et rappelable. C'est ce qui interdit tout `check-then-act` après abandon.
#[test]
fn prerequis_un_autre_ecrivain_publie_sur_la_cible_abandonnee_et_garde_son_fait() {
    let b = banc();
    let cible = b.store.create_node(&[LABEL_FAIT]);

    // Tentative A : capturer, préparer, puis abandonner.
    let pre_a = b
        .store
        .capturer_precondition(cible, &[PROP_TEXTE, PROP_PROJET])
        .expect("capture A");
    let prep_a = b
        .store
        .preparer_transformation(
            cible,
            &[
                (PROP_TEXTE, Value::from("écrit par A, jamais publié")),
                (PROP_PROJET, Value::from("p")),
            ],
            &pre_a,
            ModePublication::Strict,
        )
        .expect("préparation A");
    drop(prep_a);

    // Tentative B, indépendante, publie pour de bon sur la MÊME cible.
    let pre_b = b
        .store
        .capturer_precondition(cible, &[PROP_TEXTE, PROP_PROJET])
        .expect("capture B");
    let prep_b = b
        .store
        .preparer_transformation(
            cible,
            &[
                (PROP_TEXTE, Value::from("un fait publié par B")),
                (PROP_PROJET, Value::from("p")),
            ],
            &pre_b,
            ModePublication::Strict,
        )
        .expect("préparation B");
    assert_eq!(
        b.store
            .publier_si_precondition_intacte(prep_b)
            .expect("publication B"),
        IssuePublication::PublieIntegrale,
        "B publie : la cible n'était pas réservée à A"
    );

    // Le fait de B est CONSERVÉ : lisible, listé, rappelable — positif pour B.
    assert_eq!(
        b.adaptateur.lire(cible.0).expect("lu"),
        Some(("un fait publié par B".to_string(), "p".to_string()))
    );
    let memoire = Memoire::new(Arc::new(AdaptateurNatif::nouveau(b.store.clone())));
    let faits = memoire.faits().expect("la liste est lisible");
    assert_eq!(faits.len(), 1, "un seul fait, celui de B");
    assert_eq!(faits[0].0, cible.0);
    assert_eq!(
        memoire.rappeler("p", "publié", 5).expect("rappel").len(),
        1,
        "le fait de B est rappelable"
    );
    b.fin();
}

/// Une RÉVISION inscrite puis refusée ne devient jamais `Compatible` : aucun effet n'est engagé,
/// donc `Indetermine`. L'hôte conserve l'attendu et ne rejoue pas à l'aveugle ; le fait reste v1.
#[test]
fn une_revision_inscrite_puis_refusee_n_est_jamais_compatible() {
    let b = banc();
    let fait = b.adaptateur.creer("p", "v1").expect("créé");
    let hote = RefuseApresInscription::default();
    match b.adaptateur.corriger_inscrit(fait.id, "p", "v2", K, &hote) {
        Err(ErreurStockage::Refus(_)) => {}
        autre => panic!("attendu un refus, mesuré {autre:?}"),
    }
    let attendu = hote
        .vus
        .borrow()
        .last()
        .cloned()
        .expect("attendu conservé par l'hôte");
    let recue = attendu.reference().clone();
    match b.adaptateur.resoudre_verifie(&recue, &attendu) {
        Ok(VerdictAttendu::Indetermine) => {}
        Ok(autre) => {
            panic!("jamais publiée : ni Compatible ni Masquée ni Partielle, mesuré {autre:?}")
        }
        Err(e) => panic!("la résolution native doit rester possible, mesuré {e:?}"),
    }
    assert_eq!(
        b.adaptateur.lire(fait.id).expect("lu"),
        Some(("v1".to_string(), "p".to_string())),
        "le fait n'a pas bougé, et il reste lisible"
    );
    assert_eq!(
        b.adaptateur.lister().expect("liste").len(),
        1,
        "la liste reste saine : aucune création n'a eu lieu"
    );
    b.fin();
}

#[test]
fn un_echec_d_inscription_interdit_la_publication_a_la_revision() {
    let b = banc();
    let fait = b.adaptateur.creer("p", "v1").expect("créé");
    match b
        .adaptateur
        .corriger_inscrit(fait.id, "p", "v2", K, &Refuse)
    {
        Err(ErreurStockage::Refus(raison)) => {
            assert!(raison.contains("aucune propriété factuelle"), "{raison}");
            assert!(raison.contains("disque plein"), "{raison}");
        }
        autre => panic!("attendu un refus d'inscription, mesuré {autre:?}"),
    }
    assert_eq!(
        b.adaptateur.lire(fait.id).expect("lu"),
        Some(("v1".to_string(), "p".to_string())),
        "le texte n'a pas bougé"
    );
    b.fin();
}

// ── Un AUTRE écrivain publie PENDANT le callback, puis A rend Ok ou Err ─────
//
// L'autorité compte plus que la visibilité : la cible d'une tentative n'est pas sa propriété.
// Si B publie sur la même cible pendant l'inscription de A, le fait de B doit survivre
// (lisible, listé, rappelable), et A ne doit JAMAIS être confirmée à tort — que le callback
// rende `Ok` (A publie alors sur une précondition périmée) ou `Err` (A ne publie pas).

/// L'hôte dont le callback PUBLIE à la place d'un autre écrivain sur la MÊME cible, puis rend
/// `Ok` ou `Err`. Il garde l'attendu de A pour que sa résolution soit éprouvée.
struct PubliePuis {
    store: Arc<SubstrateStore>,
    texte: String,
    rend: Result<(), String>,
    attendu: RefCell<Option<AttenduTentative>>,
}

impl InscriptionAttendu for PubliePuis {
    fn inscrire(&self, attendu: &AttenduTentative) -> Result<(), String> {
        *self.attendu.borrow_mut() = Some(attendu.clone());
        let cible = attendu.reference().cible();
        // B capture, prépare et publie — indépendamment de la tentative de A.
        let pre = self
            .store
            .capturer_precondition(cible, &[PROP_TEXTE, PROP_PROJET])
            .map_err(|e| format!("B : capture {e}"))?;
        let prep = self
            .store
            .preparer_transformation(
                cible,
                &[(PROP_TEXTE, Value::from(self.texte.as_str()))],
                &pre,
                ModePublication::Strict,
            )
            .map_err(|e| format!("B : préparation {e}"))?;
        let issue = self
            .store
            .publier_si_precondition_intacte(prep)
            .map_err(|e| format!("B : publication {e}"))?;
        assert_eq!(
            issue,
            IssuePublication::PublieIntegrale,
            "B publie pour de bon pendant le callback"
        );
        self.rend.clone()
    }
}

/// L'issue que A doit rendre, selon ce que le callback a fait : deux assertions SÉPARÉES, pas
/// un « l'un ou l'autre ».
#[derive(Debug, Clone, Copy)]
enum IssueAttendue {
    /// Le callback a rendu `Ok` : A publie alors sur une précondition périmée → conflit.
    Conflit,
    /// Le callback a rendu `Err` : A ne publie pas → refus.
    Refus,
}

/// Le scénario, pour les DEUX issues du callback — l'issue attendue est un PARAMÈTRE.
fn revision_avec_callback_b(b: &Banc, rend: Result<(), String>, attendue: IssueAttendue) {
    let fait = b.adaptateur.creer("p", "v1").expect("créé");
    let hote = PubliePuis {
        store: b.store.clone(),
        texte: "publié par B pendant le callback".to_string(),
        rend,
        attendu: RefCell::new(None),
    };
    let issue_a = b.adaptateur.corriger_inscrit(fait.id, "p", "vA", K, &hote);
    match (issue_a, attendue) {
        (Err(ErreurStockage::AConfirmer { raison, .. }), IssueAttendue::Conflit) => assert!(
            raison.contains("précondition en conflit"),
            "callback Ok : A doit rendre AConfirmer NOMMANT le conflit, mesuré : {raison}"
        ),
        (Err(ErreurStockage::Refus(raison)), IssueAttendue::Refus) => {
            assert!(raison.contains("journal fermé"), "{raison}");
        }
        (autre, attendue) => panic!("attendu {attendue:?}, mesuré {autre:?}"),
    }

    // Le fait de B SURVIT : personne n'a d'autorité pour l'effacer après coup.
    assert_eq!(
        b.adaptateur.lire(fait.id).expect("lu"),
        Some((
            "publié par B pendant le callback".to_string(),
            "p".to_string()
        )),
        "le fait de B est intact"
    );
    let memoire = Memoire::new(Arc::new(AdaptateurNatif::nouveau(b.store.clone())));
    let faits = memoire.faits().expect("la liste est lisible");
    assert_eq!(faits.len(), 1, "un seul fait, celui de B");
    assert_eq!(faits[0].1, "publié par B pendant le callback");
    assert_eq!(
        memoire.rappeler("p", "callback", 5).expect("rappel").len(),
        1,
        "le fait de B est rappelable"
    );

    // A n'est JAMAIS confirmée à tort : aucun de ses effets n'est engagé.
    let attendu = hote
        .attendu
        .borrow()
        .clone()
        .expect("A a bien inscrit son attendu");
    let recue = attendu.reference().clone();
    let verdict_a = b
        .adaptateur
        .resoudre_verifie(&recue, &attendu)
        .expect("résolution de A");
    assert_ne!(
        verdict_a,
        VerdictAttendu::Compatible,
        "A ne doit jamais être confirmée"
    );
    assert_eq!(
        verdict_a,
        VerdictAttendu::Indetermine,
        "aucun effet de A n'est engagé : rien n'est prouvé"
    );
}

#[test]
fn une_revision_avec_un_autre_ecrivain_qui_publie_puis_rend_ok_ne_confirme_jamais_a() {
    let b = banc();
    revision_avec_callback_b(&b, Ok(()), IssueAttendue::Conflit);
    b.fin();
}

#[test]
fn une_revision_avec_un_autre_ecrivain_qui_publie_puis_rend_err_ne_confirme_jamais_a() {
    let b = banc();
    revision_avec_callback_b(&b, Err("journal fermé".to_string()), IssueAttendue::Refus);
    b.fin();
}

/// Le SERVICE, APRÈS préparation : `PubliePuis` publie B puis rend `Ok`, donc A entre en conflit
/// de précondition APRÈS que son OBRT a été préparée. L'`AConfirmer` du service doit conserver
/// l'identifiant ET la référence, et cette référence doit être EXACTEMENT l'OBRT capturée par le
/// callback — le service ne promeut JAMAIS en `Ecrit`. (Le cas `reference=None` AVANT préparation
/// — backend en panne — reste couvert séparément dans `memoire.rs`.)
#[test]
fn le_service_conserve_l_obrt_apres_preparation_quand_a_n_est_pas_confirmee() {
    let b = banc();
    let adaptateur = Arc::new(AdaptateurNatif::nouveau(b.store.clone()));
    let memoire = Memoire::new(adaptateur.clone());

    let Resultat::Ecrit { id, .. } = memoire.memoriser("p", "v1") else {
        panic!("mémorisation attendue");
    };
    let hote = PubliePuis {
        store: b.store.clone(),
        texte: "publié par B pendant le callback".to_string(),
        rend: Ok(()),
        attendu: RefCell::new(None),
    };
    match memoire.reviser_inscrit("p", id, "vA", K, &hote) {
        Resultat::AConfirmer {
            raison,
            id: fid,
            reference,
        } => {
            assert!(raison.contains("précondition en conflit"), "{raison}");
            assert_eq!(fid, Some(id), "l'identifiant est conservé");
            let reference = reference.expect("l'OBRT est conservée APRÈS préparation");
            let attendu = hote
                .attendu
                .borrow()
                .clone()
                .expect("A a bien inscrit son attendu");
            assert_eq!(
                reference.to_bytes(),
                attendu.octets(),
                "l'OBRT rendue par AConfirmer est EXACTEMENT celle capturée par le callback"
            );
        }
        autre => panic!("attendu AConfirmer post-préparation, mesuré {autre:?}"),
    }

    // A n'a pas écrit : le fait de B survit ; aucune promotion en `Ecrit`.
    assert_eq!(
        memoire.faits().expect("liste"),
        vec![(
            id,
            "publié par B pendant le callback".to_string(),
            "p".to_string()
        )],
        "le fait de B est intact, A n'a rien publié"
    );
    b.fin();
}

// ── La résolution comparée à l'attendu ──────────────────────────────────────

#[test]
fn la_resolution_nominale_est_compatible() {
    let b = banc();
    let fait = b.adaptateur.creer("p", "v1").expect("créé");
    let journal = Journal::default();
    let revise = b
        .adaptateur
        .corriger_inscrit(fait.id, "p", "v2", K, &journal)
        .expect("révisé");
    assert_eq!(
        verdict(&b, &reference(&revise), &journal.dernier()),
        VerdictAttendu::Compatible
    );
    b.fin();
}

#[test]
fn une_reference_reduite_texte_projet_vers_texte_est_tronquee_alors_que_le_natif_la_dit_integrale()
{
    let b = banc();
    let fait = b.adaptateur.creer("p", "t").expect("créé");
    let attendu = attendu_de_creation(&b, &fait, K);
    let complete = reference(&fait);
    assert_eq!(
        variante(&complete, None, None).to_bytes(),
        complete.to_bytes(),
        "l'aide de test reproduit exactement le codec"
    );
    let tronquee = variante(&complete, None, Some(&[PROP_TEXTE]));

    // Le substrat seul : une intégrité calculée sur les clés REÇUES ne ferme rien.
    let native = b.adaptateur.resoudre(&tronquee).expect("résolution native");
    assert_eq!(native.integrite(), IntegriteTentative::Integrale);

    assert_eq!(
        verdict(&b, &tronquee, &attendu),
        VerdictAttendu::ReferenceDivergente(DivergenceReference::Tronquee)
    );

    // Le codec accepte ZÉRO effet. Le point NOUVEAU (la révision inscrite) : une référence à
    // UN effet réduite à AUCUN reste une RÉDUCTION de la tentative attendue, jamais une
    // absence indifférenciée.
    let fait2 = b.adaptateur.creer("p", "w1").expect("créé");
    let journal2 = Journal::default();
    let revise = b
        .adaptateur
        .corriger_inscrit(fait2.id, "p", "w2", K + 1, &journal2)
        .expect("révisé");
    let aucune: &[&str] = &[];
    let vide = variante(&reference(&revise), None, Some(aucune));
    assert!(vide.effets().is_empty(), "zéro clé : le codec le permet");
    assert_eq!(
        verdict(&b, &vide, &journal2.dernier()),
        VerdictAttendu::ReferenceDivergente(DivergenceReference::Tronquee),
        "une révision réduite à zéro effet est une réduction, pas une autre tentative"
    );
    b.fin();
}

#[test]
fn un_domaine_etranger_ou_non_specifie_est_refuse_sans_consulter_le_contenu() {
    let b = banc();
    let fait = b.adaptateur.creer("p", "t").expect("créé");
    let attendu = attendu_de_creation(&b, &fait, K);
    let complete = reference(&fait);

    // 1. Reçu étranger NON NUL, et reçu non spécifié (0) : refusés sans consulter le contenu.
    for domaine in [complete.domaine().wrapping_add(1), 0] {
        let etrangere = variante(&complete, Some(domaine), None);
        assert_eq!(
            verdict(&b, &etrangere, &attendu),
            VerdictAttendu::ReferenceDivergente(DivergenceReference::DomaineEtranger),
            "reçu de domaine {domaine:#x}"
        );
    }

    // 2. La garde du STORE : la MÊME référence étrangère NON NULLE des deux côtés. Les octets
    //    sont identiques, donc la comparaison champ par champ ne peut rien reprocher : seule la
    //    garde de domaine de `resoudre_verifie` peut refuser — c'est elle, et elle seule, qu'on
    //    mesure ici.
    let etrangere = variante(&complete, Some(complete.domaine().wrapping_add(1)), None);
    let attendu_etranger = AttenduTentative::new(
        K,
        etrangere.clone(),
        vec![paire(PROP_PROJET, "p"), paire(PROP_TEXTE, "t")],
        vec![],
    )
    .expect("attendu étranger bien formé");
    assert_eq!(
        verdict(&b, &etrangere, &attendu_etranger),
        VerdictAttendu::ReferenceDivergente(DivergenceReference::DomaineEtranger)
    );

    // 3. `domaine == 0` n'est pas un domaine : l'attendu qui en porterait un est refusé à la
    //    CONSTRUCTION (il ne distingue aucune base, donc ne lie aucune tentative).
    assert!(
        matches!(
            AttenduTentative::new(
                K,
                variante(&complete, Some(0), None),
                vec![paire(PROP_PROJET, "p"), paire(PROP_TEXTE, "t")],
                vec![],
            ),
            Err(ErreurAttendu::DomaineNonSpecifie)
        ),
        "domaine 0 refusé à la construction de l'attendu"
    );
    b.fin();
}

#[test]
fn une_autre_tentative_authentique_de_meme_cible_et_meme_cle_est_refusee() {
    let b = banc();
    let fait = b.adaptateur.creer("p", "v1").expect("créé");
    let (j2, j3) = (Journal::default(), Journal::default());
    let r2 = reference(
        &b.adaptateur
            .corriger_inscrit(fait.id, "p", "v2", K, &j2)
            .expect("v2"),
    );
    let r3 = reference(
        &b.adaptateur
            .corriger_inscrit(fait.id, "p", "v3", K, &j3)
            .expect("v3"),
    );
    assert_eq!(r2.cible(), r3.cible());
    assert_eq!(r2.effets(), r3.effets(), "mêmes clés");
    assert_ne!(r2.horloge(), r3.horloge());

    // Le substrat seul dit « intégrale » : la tentative v3 est authentique.
    let native = b.adaptateur.resoudre(&r3).expect("résolution native");
    assert_eq!(native.integrite(), IntegriteTentative::Integrale);

    // Mais ce n'est pas la tentative AUTORISÉE par l'attendu v2.
    assert_eq!(
        verdict(&b, &r3, &j2.dernier()),
        VerdictAttendu::ReferenceDivergente(DivergenceReference::Horloge)
    );
    b.fin();
}

#[test]
fn un_masquage_par_une_ecriture_posterieure_n_est_pas_compatible() {
    let b = banc();
    let fait = b.adaptateur.creer("p", "v1").expect("créé");
    let (j2, j3) = (Journal::default(), Journal::default());
    let r2 = reference(
        &b.adaptateur
            .corriger_inscrit(fait.id, "p", "v2", K, &j2)
            .expect("v2"),
    );
    let r3 = reference(
        &b.adaptateur
            .corriger_inscrit(fait.id, "p", "v3", K, &j3)
            .expect("v3"),
    );
    let native = b.adaptateur.resoudre(&r2).expect("résolution native");
    assert_eq!(
        native.integrite(),
        IntegriteTentative::Integrale,
        "v2 est engagée : le substrat ne dit rien de son masquage"
    );
    assert_eq!(
        verdict(&b, &r2, &j2.dernier()),
        VerdictAttendu::Masque {
            cles: vec!["texte".to_string()]
        }
    );
    assert_eq!(verdict(&b, &r3, &j3.dernier()), VerdictAttendu::Compatible);
    b.fin();
}

#[test]
fn la_meme_valeur_avec_une_autre_estampille_n_est_pas_compatible() {
    let b = banc();
    let fait = b.adaptateur.creer("p", "v1").expect("créé");
    let (j2, j3) = (Journal::default(), Journal::default());
    let r2 = reference(
        &b.adaptateur
            .corriger_inscrit(fait.id, "p", "v2", K, &j2)
            .expect("v2"),
    );
    // Même texte, écrit par une AUTRE tentative : la valeur courante est celle attendue,
    // l'estampille canonique ne l'est plus.
    let r3 = reference(
        &b.adaptateur
            .corriger_inscrit(fait.id, "p", "v2", K, &j3)
            .expect("v2 bis"),
    );
    assert_eq!(
        b.adaptateur.lire(fait.id).expect("lu"),
        Some(("v2".to_string(), "p".to_string())),
        "la valeur courante est bien celle de la première tentative"
    );
    assert_eq!(
        verdict(&b, &r2, &j2.dernier()),
        VerdictAttendu::Masque {
            cles: vec!["texte".to_string()]
        }
    );
    assert_eq!(verdict(&b, &r3, &j3.dernier()), VerdictAttendu::Compatible);
    b.fin();
}

/// `Compatible` porte sur les EFFETS ÉCRITS par la tentative, et sur eux seuls : une révision
/// écrit `texte` et ne fait de `projet` qu'une PRÉCONDITION. Un `projet` changé APRÈS coup par
/// un autre écrivain ne rend donc pas la révision incompatible — c'est cohérent avec ce qui a
/// été écrit, et c'est à l'hôte de revalider `projet`/périmètre depuis son slot fiable
/// (K + tentative) avant d'admettre le fait. Aucune ACL, aucune autorité implicite.
#[test]
fn une_revision_reste_compatible_si_le_projet_change_apres_coup() {
    let b = banc();
    let fait = b.adaptateur.creer("p", "v1").expect("créé");
    let journal = Journal::default();
    let revise = b
        .adaptateur
        .corriger_inscrit(fait.id, "p", "v2", K, &journal)
        .expect("révisé");
    // Un AUTRE écrivain change le projet directement dans le store (écriture HORS transaction,
    // chemin legacy), sans retoucher `texte`. On relit par CE chemin-là : ce que la chaîne
    // versionnée en dit n'est pas l'objet de ce témoin.
    b.store
        .set_node_property(NodeId(fait.id), "projet", Value::from("q"));
    assert_eq!(
        b.store
            .get_node_property(NodeId(fait.id), &PropertyKey::new("projet")),
        Some(Value::from("q")),
        "le projet a bien changé après la révision"
    );
    assert_eq!(
        verdict(&b, &reference(&revise), &journal.dernier()),
        VerdictAttendu::Compatible,
        "les effets ÉCRITS (texte) sont engagés et canoniques : le contrat porte sur eux"
    );
    b.fin();
}
