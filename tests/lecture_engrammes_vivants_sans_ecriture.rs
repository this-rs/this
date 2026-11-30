//! La lecture des engrammes vivants (`lire_engramme`, `lire_perimetre`) n'ÉCRIT
//! RIEN : ni contenu, ni inventaire du répertoire, y compris sur une base ouverte
//! en LECTURE-ÉCRITURE à qui il manque des zones d'engramme
//! (`substrate.engram_members`, `substrate.engram_weights`).
//!
//! # Portée
//!
//! Avant le correctif natif d'Obrain (#472, lecture sans création de zone),
//! `Writer::engram_members` et `read_engram_state` ouvraient leurs zones par
//! `open_or_create` (relu au pin `2cfff7c7` : `writer.rs:2770/2888`, `file.rs:1481`) :
//! ces témoins y étaient donc attendus rouges. Le pin d'Obrain est désormais
//! `1f2e5923`, qui intègre #472 : ils y sont attendus verts. Ce fichier est
//! sélectionné par le step `vivants` de `ci.yml` (`--test
//! lecture_engrammes_vivants_sans_ecriture`). Aucun rouge ni vert de ce fichier n'est
//! revendiqué ici : seule la CI qualifie.
//!
//! # Préconditions (reprises du correctif natif, jamais supposées)
//!
//! * disque : l'inventaire est pris APRÈS tout constructeur (`open`), AVANT la
//!   lecture, sans `flush` ni checkpoint entre les deux inventaires ;
//! * les fichiers de zone sont RETIRÉS après la fermeture (la création d'une base
//!   peut les matérialiser) puis leur absence est vérifiée après la réouverture ;
//! * l'incarnation est AUTHENTIQUE (formée par `EngramStore::form`), jamais posée à
//!   la main ;
//! * mémoire : la base disque authentique (membres présents, poids absents) est
//!   instantanée (`instantane`) puis restaurée en RAM (`depuis_instantane`) ; la
//!   précondition vérifie, AVANT la lecture, que les membres sont enregistrés et que
//!   la zone des poids ne l'est pas. Aucune zone n'est retirée du registre privé.
//!
//! Chaque test échoue en le disant si sa précondition est fausse (témoin non
//! discriminant) ; aucun ne passe par défaut.
#![cfg(feature = "obrain-cognitive")]

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use obrain_cognitive::engram::EngramStore;
#[cfg(unix)]
use obrain_cognitive::engram::ErreurLectureNative;
use obrain_common::types::NodeId;
use obrain_core::graph::traits::GraphStoreMut;
use obrain_substrate::SubstrateStore;
#[cfg(unix)]
use this::engrammes_vivants::ErreurLecture;
use this::engrammes_vivants::{Lecture, PoidsAdmis, lire_engramme, lire_perimetre};

const ZONE_MEMBRES: &str = "substrate.engram_members";
const ZONE_POIDS: &str = "substrate.engram_weights";
/// Slot qu'aucun `form` n'attribue : aucun engramme, aucune incarnation.
const SLOT_ABSENT: u64 = 7;

/// Inventaire du répertoire de la base : noms et tailles, trié.
fn inventaire(chemin: &Path) -> BTreeSet<(String, u64)> {
    std::fs::read_dir(chemin)
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            (
                e.file_name().to_string_lossy().into_owned(),
                e.metadata().unwrap().len(),
            )
        })
        .collect()
}

fn present(chemin: &Path, nom: &str) -> bool {
    chemin.join(nom).exists()
}

fn perimetre(slots: &[u32]) -> BTreeSet<u32> {
    slots.iter().copied().collect()
}

/// Base fermée SANS aucun engramme, puis les fichiers de zone d'engramme RETIRÉS.
fn base_sans_zones(chemin: &Path) {
    let st = SubstrateStore::create(chemin).unwrap();
    for _ in 0..2 {
        st.create_node(&["membre"]);
    }
    st.flush().unwrap();
    st.close().unwrap();
    drop(st);
    for zone in [ZONE_MEMBRES, ZONE_POIDS] {
        let _ = std::fs::remove_file(chemin.join(zone));
    }
}

/// Base fermée avec UN engramme AUTHENTIQUE, puis la zone des poids retirée :
/// membres présents, poids absents (forme legacy). Rend l'identifiant de
/// l'engramme et les slots (triés) de ses deux membres.
fn base_membres_sans_poids(chemin: &Path) -> (u64, Vec<u32>) {
    let (id, membres) = {
        let st = Arc::new(SubstrateStore::create(chemin).unwrap());
        let noeuds: Vec<NodeId> = (0..4).map(|_| st.create_node(&["membre"])).collect();
        let es = EngramStore::new(None);
        es.attach_substrate_store(st.clone());
        let id = es.form(&[noeuds[0], noeuds[1]]).unwrap();
        st.flush().unwrap();
        st.close().unwrap();
        let mut membres = vec![noeuds[0].0 as u32, noeuds[1].0 as u32];
        membres.sort_unstable();
        (id.0, membres)
    };
    std::fs::remove_file(chemin.join(ZONE_POIDS)).expect("la zone des poids existait après form");
    (id, membres)
}

#[test]
fn vivants_sans_ecriture_rw_sans_zones_aucun_fichier_cree() {
    let td = tempfile::tempdir().unwrap();
    let chemin = td.path().join("kb");
    base_sans_zones(&chemin);

    let st = SubstrateStore::open(&chemin).unwrap();
    assert!(
        !st.est_lecture_seule(),
        "précondition : poignée en écriture"
    );
    assert!(
        !present(&chemin, ZONE_MEMBRES) && !present(&chemin, ZONE_POIDS),
        "précondition fausse : l'ouverture a déjà matérialisé les zones (témoin non discriminant)"
    );
    let avant = inventaire(&chemin);

    // Zone absente = absence : abstention, jamais une liste vide ni une erreur.
    let tous = perimetre(&[0, 1, 2, 3]);
    assert_eq!(
        lire_engramme(&st, SLOT_ABSENT, &tous).unwrap(),
        Lecture::Abstention
    );
    assert!(
        lire_perimetre(&st, &[SLOT_ABSENT], &tous)
            .unwrap()
            .is_empty()
    );

    assert_eq!(
        avant,
        inventaire(&chemin),
        "la lecture a modifié le répertoire (avant #472, au pin 2cfff7c7 : {ZONE_MEMBRES} créé vide)"
    );
}

#[test]
fn vivants_sans_ecriture_rw_membres_sans_poids_la_zone_des_poids_n_est_pas_creee() {
    let td = tempfile::tempdir().unwrap();
    let chemin = td.path().join("kb");
    let (id, attendus) = base_membres_sans_poids(&chemin);

    let st = SubstrateStore::open(&chemin).unwrap();
    assert!(
        !st.est_lecture_seule(),
        "précondition : poignée en écriture"
    );
    assert!(
        present(&chemin, ZONE_MEMBRES) && !present(&chemin, ZONE_POIDS),
        "précondition fausse : membres absents ou poids déjà présents (témoin non discriminant)"
    );
    let avant = inventaire(&chemin);

    let tous: BTreeSet<u32> = (0..8).collect();
    match lire_engramme(&st, id, &tous).unwrap() {
        Lecture::Vivant(etat) => {
            let mut lus = etat.membres.clone();
            lus.sort_unstable();
            assert_eq!(lus, attendus, "le snapshot des membres est conservé");
            assert_eq!(
                etat.poids,
                PoidsAdmis::NonDisponibles,
                "zone des poids absente : aucun poids inventé"
            );
        }
        autre => panic!(
            "précondition fausse : l'incarnation authentique n'est pas admise ({autre:?}) — témoin non discriminant"
        ),
    }

    assert_eq!(
        avant,
        inventaire(&chemin),
        "la lecture admise a modifié le répertoire (avant #472, au pin 2cfff7c7 : {ZONE_POIDS} créé vide)"
    );
}

#[test]
fn vivants_sans_ecriture_ro_membres_sans_poids_controle_meme_verdict() {
    let td = tempfile::tempdir().unwrap();
    let chemin = td.path().join("kb");
    let (id, attendus) = base_membres_sans_poids(&chemin);

    let st = SubstrateStore::open_read_only(&chemin).unwrap();
    assert!(st.est_lecture_seule(), "précondition : lecture seule");
    assert!(
        present(&chemin, ZONE_MEMBRES) && !present(&chemin, ZONE_POIDS),
        "précondition fausse : membres absents ou poids déjà présents (témoin non discriminant)"
    );
    let avant = inventaire(&chemin);

    let tous: BTreeSet<u32> = (0..8).collect();
    match lire_engramme(&st, id, &tous).unwrap() {
        Lecture::Vivant(etat) => {
            let mut lus = etat.membres.clone();
            lus.sort_unstable();
            assert_eq!(lus, attendus, "même verdict qu'en lecture-écriture");
            assert_eq!(etat.poids, PoidsAdmis::NonDisponibles);
        }
        autre => panic!("précondition fausse : incarnation non admise en RO ({autre:?})"),
    }
    assert_eq!(avant, inventaire(&chemin), "contrôle RO : rien n'est créé");
}

/// MÉMOIRE, base authentique (membres présents, poids absents) : les lectures natives
/// de `lire_engramme` n'enregistrent pas la zone des poids dans le registre RAM.
/// Fixture publique : la base disque est instantanée puis restaurée en RAM par
/// `depuis_instantane`. Aucune zone n'est retirée à la main du registre privé ; chaque
/// précondition est vérifiée AVANT la lecture et échoue en le disant.
///
/// LIMITE MESURÉE (CI locale, pin `1f2e5923`) : un store RAM n'a pas de `props_zone`, donc
/// l'incarnation d'un engramme n'y est pas relisible : `lire_engramme` rend
/// `Native(LiaisonIllisible("… pas de props_zone"))` AVANT d'atteindre les poids. Ce témoin
/// ne passe donc pas par `lire_engramme`, mais par les deux lectures natives qu'il
/// enchaîne (`engram_members` du préfiltre, puis `read_engram_state` du corps de
/// `lire_etat_natif_vivant`) : ce sont elles qui ouvraient la zone des poids.
#[test]
fn vivants_sans_ecriture_memoire_engramme_vivant_poids_absents_inventaire_identique() {
    let td = tempfile::tempdir().unwrap();
    let chemin = td.path().join("kb");
    let (id, attendus) = base_membres_sans_poids(&chemin);

    let disque = SubstrateStore::open(&chemin).unwrap();
    assert!(
        !present(&chemin, ZONE_POIDS),
        "précondition fausse : l'ouverture disque a matérialisé les poids avant l'instantané"
    );
    let image = disque.instantane().unwrap();
    let st = SubstrateStore::depuis_instantane(&image).unwrap();

    let noms = |st: &SubstrateStore| {
        let mut v = st.writer().substrate().lock().zone_names().unwrap();
        v.sort();
        v
    };
    let avant = noms(&st);
    assert!(
        avant.iter().any(|n| n == ZONE_MEMBRES),
        "précondition fausse : la zone des membres manque après restauration : {avant:?}"
    );
    assert!(
        !avant.iter().any(|n| n == ZONE_POIDS),
        "précondition fausse : la zone des poids est déjà enregistrée en mémoire (témoin non discriminant) : {avant:?}"
    );

    let slot = u16::try_from(id).expect("slot de l'engramme formé");
    // Préfiltre de `lire_engramme` : membres seuls.
    let mut membres = st
        .writer()
        .engram_members(slot)
        .unwrap()
        .expect("précondition fausse : les membres ne sont pas relus en RAM");
    membres.sort_unstable();
    assert_eq!(membres, attendus, "les membres exacts des deux nœuds créés");
    // Corps de `lire_etat_natif_vivant` : membres ET poids (poids absents = `None`).
    let (mut lus, poids) = st
        .writer()
        .read_engram_state(slot)
        .unwrap()
        .expect("précondition fausse : l'état n'est pas relu en RAM");
    lus.sort_unstable();
    assert_eq!(lus, attendus, "le snapshot des membres est conservé");
    assert_eq!(poids, None, "zone des poids absente : aucun poids inventé");

    assert_eq!(
        avant,
        noms(&st),
        "la lecture a modifié l'inventaire RAM (avant #472, au pin 2cfff7c7 : {ZONE_POIDS} enregistrée)"
    );
}

/// Seul `NotFound` vaut absence. Une zone des poids PRÉSENTE mais non ouvrable (ici
/// un répertoire à la place du fichier) n'est JAMAIS masquée en « poids non
/// disponibles », et l'autorité de périmètre reste AVANT les poids : hors
/// périmètre, aucun poids n'est ouvert, donc aucune erreur.
///
/// Précondition NON QUALIFIÉE : que `SubstrateStore::open` n'ouvre pas la zone des
/// poids au démarrage et que l'ouverture d'un répertoire échoue autrement que par
/// `NotFound` sont supposés ; sinon le test échoue en le disant.
#[cfg(unix)]
#[test]
fn vivants_sans_ecriture_une_zone_presente_illisible_n_est_pas_prise_pour_une_absence() {
    let td = tempfile::tempdir().unwrap();
    let chemin = td.path().join("kb");
    let (id, attendus) = base_membres_sans_poids(&chemin);
    std::fs::create_dir(chemin.join(ZONE_POIDS)).unwrap();

    let st = SubstrateStore::open(&chemin).expect(
        "précondition fausse : l'ouverture refuse la base à zone des poids non ouvrable (témoin non discriminant)",
    );
    assert!(chemin.join(ZONE_POIDS).is_dir(), "précondition");
    let avant = inventaire(&chemin);

    // Hors périmètre : préfiltre sur les membres seuls, les poids ne sont jamais ouverts.
    let trop_petit = perimetre(&[attendus[0]]);
    assert_eq!(
        lire_engramme(&st, id, &trop_petit).unwrap(),
        Lecture::HorsPerimetre,
        "l'autorité de périmètre précède les poids"
    );

    // Dans le périmètre : l'erreur d'ouverture est rendue, jamais une absence.
    let tous: BTreeSet<u32> = (0..8).collect();
    let resultat = lire_engramme(&st, id, &tous);
    assert!(
        matches!(
            resultat,
            Err(ErreurLecture::Native(ErreurLectureNative::Lecture(_)))
        ),
        "une zone présente non ouvrable doit rendre ErreurLecture::Native(Lecture(_)), comme tests/lecture_engrammes_vivants.rs, jamais « poids non disponibles » ni une autre cause : {resultat:?}"
    );
    assert_eq!(avant, inventaire(&chemin), "aucune écriture sur l'erreur");
}
