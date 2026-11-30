//! Lecture typée des engrammes VIVANTS sur une vraie base Obrain (pin `1f2e5923`).
//!
//! Chaque test échoue si le comportement manque : la lecture brute
//! `read_engram_state` réadmet un engramme éteint au slot occupé ; l'adaptateur
//! non.
#![cfg(feature = "obrain-cognitive")]

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use obrain_cognitive::engram::{Engram, EngramId, EngramStore, ErreurLectureNative};
use obrain_common::types::{NodeId, PropertyKey, Value};
use obrain_core::graph::traits::{GraphStore, GraphStoreMut};
use obrain_substrate::SubstrateStore;
use this::engrammes_vivants::{ErreurLecture, Lecture, PoidsAdmis, lire_engramme, lire_perimetre};

const LABEL_INCARNATION: &str = "__engram_incarnation__";

fn base(chemin: &Path, creer: bool) -> (Arc<SubstrateStore>, EngramStore) {
    let st = Arc::new(if creer {
        SubstrateStore::create(chemin).unwrap()
    } else {
        SubstrateStore::open(chemin).unwrap()
    });
    let es = EngramStore::new(None);
    es.attach_substrate_store(st.clone());
    (st, es)
}

fn fermer(st: Arc<SubstrateStore>) {
    st.flush().unwrap();
    st.close().unwrap();
}

fn slot_occupe(st: &SubstrateStore, id: u64) -> bool {
    st.writer()
        .read_engram_state(id as u16)
        .unwrap()
        .is_some_and(|(membres, _)| !membres.is_empty())
}

fn perimetre(slots: &[u32]) -> BTreeSet<u32> {
    slots.iter().copied().collect()
}

/// Le nœud d'incarnation vivant d'un engramme.
fn noeud_incarnation(st: &SubstrateStore, id: u64) -> NodeId {
    st.nodes_by_label_balayage(LABEL_INCARNATION)
        .into_iter()
        .find(|n| {
            st.get_node_property(*n, &PropertyKey::from("_engram_id"))
                .and_then(|v| v.as_int64())
                == Some(id as i64)
        })
        .expect("incarnation attestée")
}

/// Retrait INTERROMPU : marqueur d'extinction écrit, slot NON vidé. Même état
/// durable que celui qu'Obrain laisse après une coupure entre les deux temps du
/// retrait (marqueur `_retiree`, relu contre le SHA `2cfff7c7`).
fn eteindre_sans_vider(st: &SubstrateStore, id: u64) {
    let n = noeud_incarnation(st, id);
    st.set_node_property(n, "_retiree", Value::from(true));
    assert!(
        slot_occupe(st, id),
        "le slot reste occupé après l'extinction"
    );
}

fn base_avec_trois_membres(chemin: &Path) -> (Arc<SubstrateStore>, EngramStore) {
    let (st, es) = base(chemin, true);
    for _ in 0..4 {
        st.create_node(&["membre"]);
    }
    (st, es)
}

#[test]
fn vivants_un_engramme_vivant_est_lu_avec_membres_et_poids_dans_le_perimetre() {
    let td = tempfile::tempdir().unwrap();
    let (st, es) = base_avec_trois_membres(&td.path().join("kb"));
    let a = es.form(&[NodeId(1), NodeId(2)]).unwrap();

    match lire_engramme(&st, a.0, &perimetre(&[1, 2, 3])).unwrap() {
        Lecture::Vivant(etat) => {
            let mut membres = etat.membres.clone();
            membres.sort_unstable();
            assert_eq!(membres, vec![1, 2]);
            assert!(matches!(&etat.poids, PoidsAdmis::Lus(p) if p.len() == 2));
        }
        autre => panic!("vivant attendu : {autre:?}"),
    }
}

#[test]
fn vivants_un_engramme_eteint_au_slot_occupe_n_est_pas_readmis_alors_que_la_lecture_brute_le_rend()
{
    let td = tempfile::tempdir().unwrap();
    let (st, es) = base_avec_trois_membres(&td.path().join("kb"));
    let a = es.form(&[NodeId(1), NodeId(2)]).unwrap();
    eteindre_sans_vider(&st, a.0);

    // Le défaut : la lecture brute rend toujours l'état de l'incarnation éteinte.
    assert!(
        st.writer()
            .read_engram_state(a.0 as u16)
            .unwrap()
            .is_some_and(|(m, _)| !m.is_empty()),
        "la lecture brute réadmettrait l'incarnation éteinte"
    );
    // L'adaptateur ne la publie pas.
    assert_eq!(
        lire_engramme(&st, a.0, &perimetre(&[1, 2])).unwrap(),
        Lecture::Abstention
    );
    assert!(
        lire_perimetre(&st, &[a.0], &perimetre(&[1, 2]))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn vivants_un_engramme_historique_non_atteste_n_est_pas_publie_et_rien_n_est_cree() {
    let td = tempfile::tempdir().unwrap();
    let (st, _es) = base_avec_trois_membres(&td.path().join("kb"));
    // Historique : slot occupé par l'écrivain seul, AUCUNE incarnation.
    let legacy = EngramStore::new(None);
    legacy.attach_substrate(st.writer_arc());
    legacy.insert(Engram::new(
        EngramId(7),
        vec![(NodeId(1), 1.0), (NodeId(3), 1.0)],
    ));
    assert!(slot_occupe(&st, 7));
    let avant = st.nodes_by_label_balayage(LABEL_INCARNATION).len();

    assert_eq!(
        lire_engramme(&st, 7, &perimetre(&[1, 3])).unwrap(),
        Lecture::Abstention
    );
    // Aucune migration, aucun blanchiment : la lecture n'a créé aucune incarnation.
    assert_eq!(st.nodes_by_label_balayage(LABEL_INCARNATION).len(), avant);
}

#[test]
fn vivants_un_engramme_dont_un_membre_sort_du_perimetre_n_est_pas_expose() {
    let td = tempfile::tempdir().unwrap();
    let (st, es) = base_avec_trois_membres(&td.path().join("kb"));
    let a = es.form(&[NodeId(1), NodeId(2)]).unwrap();

    assert_eq!(
        lire_engramme(&st, a.0, &perimetre(&[3, 4])).unwrap(),
        Lecture::HorsPerimetre
    );
    // Un seul membre dans le périmètre ne suffit pas : aucun membre n'est écarté
    // en silence, l'engramme n'est pas admis.
    assert_eq!(
        lire_engramme(&st, a.0, &perimetre(&[1])).unwrap(),
        Lecture::HorsPerimetre
    );
    assert!(
        lire_perimetre(&st, &[a.0], &perimetre(&[1]))
            .unwrap()
            .is_empty()
    );
}

/// Poids illisibles : un remappage des membres sans les poids laisse l'empreinte
/// stockée périmée (`EmpreinteDivergente` à la lecture des poids).
fn rendre_les_poids_illisibles(st: &SubstrateStore, id: u64, nouveaux_membres: Vec<u32>) {
    st.writer()
        .set_engram_members(id as u16, nouveaux_membres)
        .unwrap();
    assert!(
        st.writer().read_engram_state(id as u16).is_err(),
        "les poids sont devenus illisibles"
    );
}

#[test]
fn vivants_des_poids_illisibles_hors_perimetre_ne_sont_jamais_lus() {
    let td = tempfile::tempdir().unwrap();
    let (st, es) = base_avec_trois_membres(&td.path().join("kb"));
    let a = es.form(&[NodeId(1), NodeId(2)]).unwrap();
    rendre_les_poids_illisibles(&st, a.0, vec![3, 4]);

    // Hors périmètre : préfiltre sur les membres seuls, aucun poids lu, aucune erreur.
    assert_eq!(
        lire_engramme(&st, a.0, &perimetre(&[1, 2])).unwrap(),
        Lecture::HorsPerimetre
    );
    // Dans le périmètre : l'erreur est rendue, jamais une liste vide.
    assert!(matches!(
        lire_engramme(&st, a.0, &perimetre(&[3, 4])),
        Err(ErreurLecture::Native(ErreurLectureNative::Lecture(_)))
    ));
    assert!(lire_perimetre(&st, &[a.0], &perimetre(&[3, 4])).is_err());
}

#[test]
fn vivants_une_liaison_ambigue_est_une_erreur_et_non_une_liste_vide() {
    let td = tempfile::tempdir().unwrap();
    let (st, es) = base_avec_trois_membres(&td.path().join("kb"));
    let a = es.form(&[NodeId(1), NodeId(2)]).unwrap();
    // Deux nœuds d'incarnation revendiquent le même identifiant.
    let doublon = st.create_node(&[LABEL_INCARNATION]);
    st.set_node_property(doublon, "_engram_id", Value::from(a.0 as i64));

    assert_eq!(
        lire_engramme(&st, a.0, &perimetre(&[1, 2])),
        Err(ErreurLecture::Native(ErreurLectureNative::LiaisonAmbigue))
    );
    // Un refus d'un engramme refuse l'ensemble : jamais une liste partielle.
    assert!(lire_perimetre(&st, &[a.0], &perimetre(&[1, 2])).is_err());
}

const ENV_ENFANT: &str = "LECTURE_VIVANTS_ENFANT";

/// Corps de l'enfant : un SECOND PROCESSUS ouvre la base en LECTURE SEULE. Le slot
/// de l'engramme éteint est occupé avant ET après l'abstention ; seul le vivant
/// est publié ; aucune incarnation n'est créée.
fn enfant_lecture_seule(chemin: &Path, vivant: u64, eteint: u64) {
    let st = SubstrateStore::open_read_only(chemin).expect("ouverture en lecture seule");
    let incarnations = st.nodes_by_label_balayage(LABEL_INCARNATION).len();
    let tous = perimetre(&[1, 2, 3, 4]);

    assert!(slot_occupe(&st, eteint), "slot éteint occupé AVANT");
    assert_eq!(
        lire_engramme(&st, eteint, &tous).unwrap(),
        Lecture::Abstention,
        "l'extinction est durable : pas de résurrection"
    );
    assert!(slot_occupe(&st, eteint), "slot éteint occupé APRÈS");

    let lus = lire_perimetre(&st, &[vivant, eteint], &tous).unwrap();
    assert_eq!(lus.len(), 1);
    assert_eq!(lus[0].0, vivant);
    assert_eq!(
        st.nodes_by_label_balayage(LABEL_INCARNATION).len(),
        incarnations,
        "aucune incarnation créée"
    );
}

#[test]
fn vivants_la_lecture_survit_a_une_reouverture_en_lecture_seule_par_un_second_processus() {
    const NOM: &str =
        "vivants_la_lecture_survit_a_une_reouverture_en_lecture_seule_par_un_second_processus";
    if let Ok(spec) = std::env::var(ENV_ENFANT) {
        let mut champs = spec.split('|');
        let chemin = champs.next().unwrap().to_string();
        let vivant: u64 = champs.next().unwrap().parse().unwrap();
        let eteint: u64 = champs.next().unwrap().parse().unwrap();
        enfant_lecture_seule(Path::new(&chemin), vivant, eteint);
        return;
    }
    let td = tempfile::tempdir().unwrap();
    let chemin = td.path().join("kb");
    let (vivant, eteint) = {
        let (st, es) = base_avec_trois_membres(&chemin);
        let v = es.form(&[NodeId(1), NodeId(2)]).unwrap();
        let e = es.form(&[NodeId(3), NodeId(4)]).unwrap();
        eteindre_sans_vider(&st, e.0);
        fermer(st);
        (v.0, e.0)
    };
    let sortie = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", NOM, "--nocapture"])
        .env(
            ENV_ENFANT,
            format!("{}|{vivant}|{eteint}", chemin.display()),
        )
        .output()
        .expect("lancement du second processus");
    assert!(
        sortie.status.success(),
        "le second processus a échoué : {:?}\n{}\n{}",
        sortie.status,
        String::from_utf8_lossy(&sortie.stdout),
        String::from_utf8_lossy(&sortie.stderr)
    );
}
