//! Témoin discriminant — le contrat de domaine K vu depuis THIS.
//!
//! Deux bases A, B obtenues par FORK DÉCLARÉ (`forker_domaine`), même auteur et
//! même contenu. La référence produite sur A est RÉSOLUE sur B par le chemin réel
//! de This (`Memoire::resoudre` -> `AdaptateurNatif` -> `store.resoudre_reference`).
//!
//! Ce que ce témoin EXIGE :
//! - abstention INTÉGRALE (`IntegriteTentative::Indeterminee`) sur le domaine étranger ;
//! - AUCUNE lecture de contenu avant la garde : `etat_courant == Absente` (sentinelle),
//!   `valeur_courante == None`, `estampille_courante == None` — alors que le contenu
//!   EST présent dans B (copié depuis A) ;
//! - contrôle POSITIF : la même référence résolue sur SA base A est `Integrale`.
#![cfg(feature = "obrain-cognitive")]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use obrain_engine::ObrainDB;
use obrain_substrate::{EtatPropriete, IntegriteTentative, ResolutionEffet, SubstrateStore};
use this::memoire::{AdaptateurNatif, Memoire, Resultat, StockageFait};

fn repertoire(tag: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!(
        "this-domaine-k-{}-{}-{}",
        std::process::id(),
        tag,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let _ = std::fs::remove_dir_all(&base);
    base
}

fn copier(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).expect("création dst");
    for entry in std::fs::read_dir(src).expect("lecture src") {
        let entry = entry.expect("entrée");
        let ft = entry.file_type().expect("type");
        let to = dst.join(entry.file_name());
        if ft.is_dir() {
            copier(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), &to).expect("copie fichier");
        }
    }
}

fn ouvrir(chemin: &Path) -> (ObrainDB, Arc<SubstrateStore>, Memoire) {
    let db = ObrainDB::open(chemin).expect("ouverture");
    let store = db.substrate_handle().expect("substrate handle");
    let adaptateur: Arc<dyn StockageFait> = Arc::new(AdaptateurNatif::nouveau(store.clone()));
    (db, store, Memoire::new(adaptateur))
}

#[test]
fn reference_etrangere_abstention_integrale_sans_lecture_de_contenu() {
    let chemin_a = repertoire("a");
    let chemin_b = repertoire("b");
    std::fs::create_dir_all(&chemin_a).expect("dir A");

    // ── Base A : écrire un fait, capturer la référence et le domaine ──
    let domaine_a;
    let reference;
    {
        let (db, store, memoire) = ouvrir(&chemin_a);
        domaine_a = store.domaine_id();
        assert_ne!(domaine_a, 0, "un domaine neuf n'est jamais nul");
        let Resultat::Ecrit { reference: Some(r), .. } =
            memoire.memoriser("projet", "le port est 8080")
        else {
            panic!("la mémorisation doit produire une référence");
        };
        reference = r;
        db.close().expect("fermeture A");
    }

    // ── Copie A -> B, puis FORK DÉCLARÉ (domaine distinct) ──
    copier(&chemin_a, &chemin_b);
    let (db_b, store_b, memoire_b) = ouvrir(&chemin_b);
    let domaine_b = store_b.forker_domaine().expect("fork déclaré");
    assert_ne!(domaine_b, domaine_a, "le fork déclaré régénère le domaine");

    // ── Résolution de la référence de A sur B : abstention intégrale ──
    let res_b = memoire_b.resoudre(&reference).expect("résolution sur B");
    assert_eq!(
        res_b.integrite(),
        IntegriteTentative::Indeterminee,
        "domaine étranger => indéterminé, jamais une confirmation"
    );
    assert_eq!(res_b.nb_effets(), 2, "une entrée par clé de la référence");
    for i in 0..res_b.nb_effets() {
        let e = res_b.effet(i);
        assert_eq!(e.etat(), ResolutionEffet::Indetermine, "effet non engagé");
        // La sentinelle : contenu NON consulté avant la garde. Le contenu EST
        // pourtant présent dans B (copié depuis A) — si la garde n'avait pas
        // court-circuité, on aurait `Presente { .. }` et `Engage`.
        assert_eq!(
            e.etat_courant(),
            &EtatPropriete::Absente,
            "sentinelle 'aucune observation' : le contenu n'est pas lu"
        );
        assert_eq!(e.valeur_courante(), None, "aucune valeur lue");
        assert_eq!(e.estampille_courante(), None, "aucune estampille lue");
    }
    db_b.close().expect("fermeture B");

    // ── Contrôle POSITIF : la même référence résolue sur SA base A est intégrale ──
    let (db_a2, store_a2, memoire_a2) = ouvrir(&chemin_a);
    assert_eq!(store_a2.domaine_id(), domaine_a, "A garde son domaine");
    let res_a = memoire_a2.resoudre(&reference).expect("résolution sur A");
    assert_eq!(
        res_a.integrite(),
        IntegriteTentative::Integrale,
        "contrôle positif : sur SA base, la référence est engagée"
    );
    assert_eq!(res_a.nb_effets(), 2);
    for i in 0..res_a.nb_effets() {
        assert_eq!(res_a.effet(i).etat(), ResolutionEffet::Engage);
    }
    db_a2.close().expect("fermeture A2");
}
