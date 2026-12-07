//! AUDIT INDÉPENDANT — contre-épreuves sur l'unicité GLOBALE de K (u128).
//!
//! Ces témoins ne font PAS partie de la livraison : ils vérifient la
//! revendication du cahier des charges « K = identité logique u128 allouée
//! UNE fois, persistée avant publication » et la question du VERROU couvrant
//! lecture + incrément + publication.
//!
//! Registre : chaque témoin est une contre-épreuve. Un `assert_eq!(k1, k2)`
//! qui PASSE démontre la NON-unicité (le défaut), pas une garantie.

#![cfg(all(feature = "obrain", feature = "objects-toolbox"))]

use std::path::PathBuf;

use this::autorite_k::AutoriteK;

fn dir(tag: &str) -> PathBuf {
    let mut d = std::env::temp_dir();
    d.push(format!(
        "audit_k_global_{tag}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    d
}

/// Contre-épreuve 1 — deux `AutoriteK` dans DEUX répertoires distincts.
/// Chacun part de 1 et émet le MÊME K. Le compteur monotone n'est donc PAS
/// une unicité GLOBALE : il n'est unique qu'au sein d'UNE autorité (un fichier).
/// Deux autorités indépendantes (deux stores, deux domaines, deux machines)
/// produisent la même séquence K=1,2,3,… — exactement le risque de l'arbitrage
/// « deux bases partageant writer.id produisent des ReferenceTentative identiques ».
#[test]
fn deux_autorites_deux_repertoires_meme_k() {
    let d1 = dir("cp1a");
    let d2 = dir("cp1b");
    let mut a1 = AutoriteK::ouvrir(d1.join("autorite.k")).expect("ouverture 1");
    let mut a2 = AutoriteK::ouvrir(d2.join("autorite.k")).expect("ouverture 2");
    let k1 = a1.emettre().expect("K 1");
    let k2 = a2.emettre().expect("K 2");
    // PASSE ⇒ la même valeur K est émise par deux autorités distinctes.
    assert_eq!(k1, k2, "deux autorités indépendantes émettent le MÊME K (non-unicité globale)");
    assert_eq!(k1, 1);
    let _ = std::fs::remove_dir_all(&d1);
    let _ = std::fs::remove_dir_all(&d2);
}

/// Contre-épreuve 2 — deux instances sur le MÊME fichier : lost update.
/// `emettre(&mut self)` fait lecture + incrément + persistance SANS verrou
/// (ni `Mutex`, ni `flock`, ni CAS). Deux instances qui lisent le même compteur
/// émettent le même K et la dernière écriture écrase l'autre. C'est exactement
/// le comportement de deux PROCESSUS sur la même autorité : `&mut self` ne
/// protège que l'instance, pas le fichier.
#[test]
fn deux_instances_meme_fichier_collision() {
    let d = dir("cp2");
    let chemin = d.join("autorite.k");
    let mut a = AutoriteK::ouvrir(chemin.clone()).expect("ouverture A");
    let mut b = AutoriteK::ouvrir(chemin.clone()).expect("ouverture B");
    // A et B ont TOUTES DEUX lu prochain = 1.
    let ka = a.emettre().expect("K A"); // persiste 2
    let kb = b.emettre().expect("K B"); // b.prochain était encore 1 → K=1, persiste 2
    // PASSE ⇒ collision : deux émissions ont rendu le même K.
    assert_eq!(ka, kb, "deux instances sur le même fichier émettent le même K (aucun verrou)");
    assert_eq!(ka, 1);
    // Le fichier final vaut 2, alors que 2 K « distincts » ont été rendus.
    let final_prochain = {
        let relu = AutoriteK::ouvrir(chemin).expect("relecture");
        relu.prochain()
    };
    assert_eq!(final_prochain, 2, "le fichier n'a avancé que d'un cran pour deux émissions");
    let _ = std::fs::remove_dir_all(&d);
}

/// Contre-épreuve 3 — restauration d'une sauvegarde ANCIENNE : ré-émission d'un
/// K déjà publié. Le format ne porte aucune notion de « déjà émis » : restaurer
/// un compteur antérieur fait ré-émettre un K déjà consommé.
#[test]
fn restauration_sauvegarde_anterieure_reemission() {
    let d = dir("cp3");
    let chemin = d.join("autorite.k");
    let mut ak = AutoriteK::ouvrir(chemin.clone()).expect("ouverture");
    let _k1 = ak.emettre().expect("K 1"); // 1
    let k2 = ak.emettre().expect("K 2"); // 2
    // Restaure un état ANCIEN (compteur = 2, soit « après K1, avant K2 »).
    std::fs::write(&chemin, 2u128.to_le_bytes()).expect("restauration sauvegarde");
    let mut relu = AutoriteK::ouvrir(chemin).expect("réouverture après restauration");
    let k3 = relu.emettre().expect("K 3");
    // PASSE ⇒ ré-émission d'un K déjà publié.
    assert_eq!(k3, k2, "restaurer une sauvegarde antérieure ré-émet un K déjà publié");
    let _ = std::fs::remove_dir_all(&d);
}

/// Contrôle POSITIF — saturation u128 : `checked_add` refuse au lieu de wrapper.
/// (Le code le fait ; aucun test de la livraison ne l'exerce.)
#[test]
fn saturation_u128_refusee() {
    let d = dir("cp4");
    std::fs::create_dir_all(&d).expect("dir");
    let chemin = d.join("autorite.k");
    std::fs::write(&chemin, u128::MAX.to_le_bytes()).expect("état max");
    let mut ak = AutoriteK::ouvrir(chemin).expect("ouverture au max");
    let err = ak.emettre().expect_err("saturation attendue");
    assert_eq!(err.kind(), std::io::ErrorKind::Other);
    assert!(err.to_string().contains("saturation"), "erreur nommée : {err}");
    let _ = std::fs::remove_dir_all(&d);
}
