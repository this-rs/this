#![cfg(all(
    feature = "obrain",
    feature = "objects-toolbox",
    feature = "observations"
))]
//! **Identité d'observation et DOMAINE d'autorité — contre-épreuve mesurée.**
//!
//! Arbitrage reçu : `ObservationId` est l'identité **canonique dans son domaine
//! d'autorité** ; **la ressource ne fait PAS implicitement partie de `K`**. Ce
//! fichier mesure ce que cela implique, au SHA épinglé, sans rien transférer :
//! les deux registres sont interrogés ici, sur la même machine, avec le même `K`.
//!
//! ```text
//! A. durable  : même K, MÊME ressource, même définition → Applied puis AlreadyApplied
//! B. durable  : même K, AUTRE ressource, même définition → Applied puis **Applied**
//! C1. mémoire : même K, AUTRE ressource, même définition → Applied puis AlreadyApplied
//! C2. mémoire : même K, AUTRE ressource, définition ≠   → IdentityConflict
//! D. usage juste : un K par opération                   → Applied + Applied, rejeux idempotents
//! ```
//!
//! La définition est tenue CONSTANTE partout où c'est le sens de la mesure : sur
//! les cas B, C1, C2 la SEULE variable est la ressource — c'est donc la ressource
//! qui décide, et les deux registres n'en tirent pas la même conclusion. Le
//! durable déduplique PAR RESSOURCE (propriété `obs:<hex>` sur le nœud) ; le
//! volatile déduplique PAR IDENTITÉ, toutes ressources confondues, et répond
//! `IdentityConflict` dès que la charge diffère — il juge donc l'identité **et le
//! contenu** là où l'identité seule est en cause.
//!
//! **Aucun des deux ne peut faire de `K` une unicité globale**, parce que `K` ne
//! porte pas son domaine. C'est le durable qui est la référence : il ne prétend
//! pas savoir ce qu'il ne sait pas, et il n'invente pas de conflit.
//!
//! **Conséquence contractuelle (celle qui compte pour le consommateur)** : un `K`
//! adresse **une** ressource dans **un** domaine. Réutiliser `K` sur une seconde
//! ressource est une violation de contrat que le registre durable NE DÉTECTE PAS.
//! L'autorité qui produit `K` doit donc déjà discriminer le domaine — `writer.id`
//! ne le fait pas (deux bases partageant `writer.id` produisent des
//! `ReferenceTentative` identiques octet pour octet).

use std::sync::Arc;

use obrain_common::types::Value;
use this::observations::{
    AtomicEventLedger, InMemoryAtomicEventLedger, LedgerOutcome, ObservationLedger,
};
use this::storage::obrain::ObrainStore;

// Deux identités : `K` (celle qu'on réutilise à tort) et deux `K` correctement
// qualifiées par opération.
const K: u128 = 0x1111_2222_3333_4444_5555_6666_7777_8888;
const K_OP1: u128 = 0xaaaa_0000_0000_0000_0000_0000_0000_0001;
const K_OP2: u128 = 0xaaaa_0000_0000_0000_0000_0000_0000_0002;

fn definition(marque: u8) -> Vec<u8> {
    let mut d = b"t3/identite/v1".to_vec();
    d.push(marque);
    d
}

fn effet(marque: u8) -> Vec<u8> {
    let mut e = b"t3/identite-effet/v1".to_vec();
    e.push(marque);
    e
}

fn base(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!(
        "t3_identite_{tag}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let _ = std::fs::remove_dir_all(&d);
    d
}

/// Crée deux nœuds ressources et rend leurs encodages 8 octets big-endian.
fn deux_ressources(store: &Arc<ObrainStore>) -> ([u8; 8], [u8; 8]) {
    let mut s = store.db().session();
    s.begin_transaction().expect("begin");
    let a = s.create_node(&["prototype"]);
    s.set_node_property(a, "nom", Value::String("r-a".into()));
    let b = s.create_node(&["prototype"]);
    s.set_node_property(b, "nom", Value::String("r-b".into()));
    s.commit().expect("commit");
    store.commit_wal().expect("durabilité");
    (a.0.to_be_bytes(), b.0.to_be_bytes())
}

fn appliquer(
    registre: &ObservationLedger,
    k: u128,
    ressource: &[u8],
    precond: u64,
    marque: u8,
    revision: u64,
) -> LedgerOutcome {
    registre
        .ledger()
        .apply_event(
            &this::observations::observation_identity(k).0,
            ressource,
            &definition(marque),
            precond,
            &effet(marque),
            revision,
        )
        .expect("le registre rend une ISSUE, pas une erreur")
}

#[test]
fn meme_k_deux_ressources_divergence_des_deux_registres() {
    let store = ObrainStore::open(base("domaine")).expect("ouverture");
    let registre = ObservationLedger::from_store(&store).expect("registre durable");
    let (r1, r2) = deux_ressources(&store);

    // ── A. Durable, même K, MÊME ressource : la déduplication fonctionne ───
    assert_eq!(
        appliquer(&registre, K, &r1, 0, 1, 1),
        LedgerOutcome::Applied
    );
    match appliquer(&registre, K, &r1, 0, 1, 1) {
        LedgerOutcome::AlreadyApplied { revision, .. } => assert_eq!(revision, 1),
        autre => panic!("A : le rejeu sur la MÊME ressource doit dédupliquer, obtenu {autre:?}"),
    }

    // ── B. Durable, même K, AUTRE ressource, MÊME définition ───────────────
    // Seule variable : la ressource.
    let b = appliquer(&registre, K, &r2, 0, 1, 1);
    assert_eq!(
        b,
        LedgerOutcome::Applied,
        "MESURÉ au SHA épinglé : le registre durable ne voit pas que K a déjà servi \
         ailleurs — la déduplication est PAR RESSOURCE"
    );
    assert_eq!(registre.revision(&r1).expect("rev r1"), 1);
    assert_eq!(registre.revision(&r2).expect("rev r2"), 1);

    // ── C1. En mémoire, même K, AUTRE ressource, MÊME définition ───────────
    let memoire = InMemoryAtomicEventLedger::new();
    let c1 = memoire
        .apply_event(&K.to_be_bytes(), &r1, &definition(1), 0, &effet(1), 1)
        .expect("issue");
    assert_eq!(c1, LedgerOutcome::Applied);
    let c2 = memoire
        .apply_event(&K.to_be_bytes(), &r2, &definition(1), 0, &effet(1), 1)
        .expect("issue");
    assert!(
        matches!(c2, LedgerOutcome::AlreadyApplied { .. }),
        "MESURÉ : le registre de référence déduplique par IDENTITÉ SEULE — il répond \
         « déjà appliquée » pour une ressource où RIEN n'a été appliqué. Obtenu {c2:?}"
    );

    // ── C2. En mémoire, même K, AUTRE ressource, définition DIFFÉRENTE ─────
    let c3 = memoire
        .apply_event(&K.to_be_bytes(), &r2, &definition(2), 0, &effet(2), 1)
        .expect("issue");
    assert!(
        matches!(c3, LedgerOutcome::IdentityConflict { .. }),
        "MESURÉ : le volatile juge l'identité ET le contenu ; la ressource, elle, \
         n'entre jamais dans son verdict. Obtenu {c3:?}"
    );

    // La divergence, énoncée comme une égalité : seconde ressource APPLIQUÉE côté
    // durable, REFUSÉE (deux fois, de deux façons) côté mémoire.
    assert_ne!(
        std::mem::discriminant(&b),
        std::mem::discriminant(&c2),
        "les deux registres DIVERGENT sur « même K, autre ressource »"
    );
    assert!(
        registre.revision(&r2).expect("rev r2") == 1
            && memoire.resource_revision(&r2).expect("rev mem") == 0,
        "côté durable la ressource porte la révision 1 ; côté mémoire elle est à 0 — \
         même situation, deux états"
    );

    // ── D. Usage juste : un K par opération, chacun sur SA ressource ───────
    assert_eq!(
        appliquer(&registre, K_OP1, &r1, 1, 3, 2),
        LedgerOutcome::Applied
    );
    assert_eq!(
        appliquer(&registre, K_OP2, &r2, 1, 4, 2),
        LedgerOutcome::Applied
    );
    // Chaque rejeu reprend SA définition : c'est la même opération rejouée.
    for (k, r, marque) in [(K_OP1, r1, 3), (K_OP2, r2, 4)] {
        match appliquer(&registre, k, &r, 1, marque, 2) {
            LedgerOutcome::AlreadyApplied { revision, .. } => assert_eq!(revision, 2),
            autre => panic!("D : rejeu d'une opération doit être idempotent, obtenu {autre:?}"),
        }
    }

    store.commit_wal().expect("flush final");
}
