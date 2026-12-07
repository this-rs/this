#![cfg(feature = "harness-seeds")]
//! TÉMOIN #391 — erreur d'allocation/persistance : REFUS, jamais de repli silencieux.
//!
//! Le port `Seeds::next_id(&self) -> u128` n'a AUCUN canal d'erreur. La seule issue
//! honnête est donc de REFUSER (panique nommée) plutôt que de retomber sur
//! `SequenceSeeds`. Ce fichier le MESURE : chaque scénario provoque une erreur réelle
//! et vérifie (a) que l'appel refuse, (b) que l'état durable n'est ni avancé, ni
//! réinitialisé, ni recréé.
//!
//! Contrôle positif final : `SequenceSeeds` route normalement et rend 1,2,3 — donc un
//! repli silencieux SERAIT observable comme un succès. Le refus mesuré n'est pas un
//! artefact du témoin : c'est bien un choix distinct du repli.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use this::harness_seeds::SeedsDurables;
use this_harness::routing::{
    Candidate, Capabilities, CostBasis, MemoryPool, RouterSpec, Seeds, SequenceSeeds, TurnInput,
    TurnRouter,
};

fn run<F: std::future::Future<Output = T>, T>(f: F) -> T {
    futures::executor::block_on(f)
}

/// Exécute `f` en capturant une éventuelle panique et en rendant son message.
/// Le hook est neutralisé pour que la sortie du test reste lisible.
fn attraper<F: FnOnce() -> T, T>(f: F) -> Result<T, String> {
    let precedent = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let resultat = catch_unwind(AssertUnwindSafe(f));
    std::panic::set_hook(precedent);
    match resultat {
        Ok(v) => Ok(v),
        Err(payload) => Err(if let Some(s) = payload.downcast_ref::<String>() {
            s.clone()
        } else if let Some(s) = payload.downcast_ref::<&str>() {
            (*s).to_string()
        } else {
            "<panique non textuelle>".to_string()
        }),
    }
}

fn candidat(p: &str, m: &str) -> Candidate {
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

fn routeur(seeds: Rc<dyn Seeds>) -> TurnRouter {
    TurnRouter::new(
        RouterSpec::new(
            Rc::new(MemoryPool::new(vec![
                candidat("a", "m1"),
                candidat("b", "m2"),
            ])),
            seeds,
            "a",
            "m1",
        )
        .auto(),
    )
}

fn un_tour(r: &TurnRouter) -> u128 {
    run(r.route(TurnInput {
        text: "hello",
        has_images: false,
        hints: Default::default(),
        honored: true,
    }))
    .decision
    .expect("tour routé")
    .id
}

fn lire_k(chemin: &Path) -> u128 {
    let octets = std::fs::read(chemin).expect("état lisible");
    let mut b = [0u8; 16];
    b.copy_from_slice(&octets);
    u128::from_le_bytes(b)
}

fn frais(nom: &str) -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join(nom);
    (d, p)
}

// ---------------------------------------------------------------------------
// Scénario 1 — ÉTAT CORROMPU : refus nommé, aucune réécriture silencieuse à 1.
// ---------------------------------------------------------------------------
#[test]
fn s1_etat_corrompu_refuse_et_n_est_pas_reinitialise() {
    let (_d, chemin) = frais("autorite.k");
    let seeds = SeedsDurables::ouvrir(chemin.clone()).expect("ouverture");
    assert_eq!(seeds.next_id(), 1, "contrôle positif : le premier K est bien alloué");
    assert_eq!(lire_k(&chemin), 2, "l'état durable pointe sur le suivant");

    // Corruption : 3 octets au lieu de 16.
    std::fs::write(&chemin, b"tron").expect("corruption");

    let issue = attraper(|| seeds.next_id());
    let message = issue.expect_err("un état corrompu doit REFUSER, pas allouer");
    assert!(
        message.contains("corrompu"),
        "refus nommé attendu, obtenu : {message}"
    );
    assert_eq!(
        std::fs::read(&chemin).unwrap(),
        b"tron",
        "aucune réinitialisation silencieuse : l'état corrompu n'a pas été réécrit à 1"
    );
}

// ---------------------------------------------------------------------------
// Scénario 2 — ÉTAT DISPARU SOUS VERROU : refus, aucune recréation.
// ---------------------------------------------------------------------------
#[test]
fn s2_etat_disparu_sous_verrou_refuse_sans_recreer() {
    let (_d, chemin) = frais("autorite.k");
    let seeds = SeedsDurables::ouvrir(chemin.clone()).expect("ouverture");
    assert_eq!(seeds.next_id(), 1);
    std::fs::remove_file(&chemin).expect("état retiré");

    let issue = attraper(|| seeds.next_id());
    let message = issue.expect_err("un état disparu doit REFUSER");
    assert!(
        message.contains("disparu sous verrou"),
        "refus nommé attendu, obtenu : {message}"
    );
    assert!(
        !chemin.exists(),
        "aucune recréation : le refus n'a pas fabriqué un état à 1"
    );
}

// ---------------------------------------------------------------------------
// Scénario 3 — PERSISTANCE IMPOSSIBLE : erreur d'écriture propagée, état non avancé.
// ---------------------------------------------------------------------------
#[test]
fn s3_persistance_impossible_refusee_et_etat_non_avance() {
    let (d, chemin) = frais("autorite.k");
    let seeds = SeedsDurables::ouvrir(chemin.clone()).expect("ouverture");
    assert_eq!(seeds.next_id(), 1);
    assert_eq!(lire_k(&chemin), 2);

    // Le répertoire devient non inscriptible : le temporaire ne peut plus être créé.
    let mut perms = std::fs::metadata(d.path()).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(d.path(), perms).expect("répertoire verrouillé");

    let issue = attraper(|| seeds.next_id());
    let message = issue.expect_err("une persistance impossible doit REFUSER");

    // Rétablir les droits AVANT toute assertion qui pourrait paniquer, pour ne pas
    // laisser un répertoire non nettoyable.
    let mut perms = std::fs::metadata(d.path()).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    std::fs::set_permissions(d.path(), perms).expect("droits rétablis");

    assert!(
        message.contains("refus nommé"),
        "refus nommé attendu, obtenu : {message}"
    );
    assert_eq!(
        lire_k(&chemin),
        2,
        "l'état durable n'a PAS avancé : aucun K n'a été brûlé ni publié"
    );
}

// ---------------------------------------------------------------------------
// Scénario 4 — SATURATION : refus sans repli (déjà couvert côté lib, re-mesuré ici
// au niveau du PORT consommé par le routeur).
// ---------------------------------------------------------------------------
#[test]
fn s4_saturation_refusee_par_le_port() {
    let (_d, chemin) = frais("autorite.k");
    std::fs::write(&chemin, u128::MAX.to_le_bytes()).expect("état saturé");
    let seeds = SeedsDurables::ouvrir(chemin.clone()).expect("ouverture");

    let issue = attraper(|| seeds.next_id());
    let message = issue.expect_err("la saturation doit REFUSER");
    assert!(
        message.contains("saturation"),
        "refus nommé attendu, obtenu : {message}"
    );
    assert_eq!(lire_k(&chemin), u128::MAX, "aucun repli : état inchangé");
}

// ---------------------------------------------------------------------------
// CONTRÔLE POSITIF — un repli silencieux serait VISIBLE comme un succès.
// ---------------------------------------------------------------------------
#[test]
fn c1_controle_le_repli_serait_visible_comme_un_succes() {
    let r = routeur(Rc::new(SequenceSeeds::from(1)));
    let ids: Vec<u128> = (0..3).map(|_| un_tour(&r)).collect();
    assert_eq!(
        ids,
        vec![1, 2, 3],
        "SequenceSeeds alloue sans jamais refuser : c'est exactement le comportement \
         qu'un repli silencieux produirait, et qui serait donc observable"
    );
}
