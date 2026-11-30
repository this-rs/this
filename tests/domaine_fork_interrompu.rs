//! FORK INTERROMPU CÔTÉ THIS — `kill -9` RÉEL aux 4 frontières du journal, récupération
//! par le VRAI chemin d'ouverture de This (`ObrainDB::open` -> `substrate_handle` ->
//! `forker_domaine` / `domaine_id`), et référence d'un ANCIEN domaine REFUSÉE après
//! récupération.
//!
//! Miroir du natif `obrain-substrate/tests/domaine_fork_interruption_kill9.rs`, mais au
//! niveau This. Nécessite la feature `points-de-crash` d'obrain-substrate (jamais en
//! production), activée par la feature This `domaine-kill9`.
//!
//! Frontières : (a) avant_journal, (b) apres_journal, (c) entre_id_et_init,
//! (d) avant_retrait_journal ; (e) récupération puis SECOND fork.
//!
//! DIFFÉRENCE ASSUMÉE : interruption de PROCESSUS (SIGKILL) ≠ perte électrique.
#![cfg(feature = "domaine-kill9")]

use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use obrain_engine::ObrainDB;
use obrain_substrate::{
    FICHIER_DOMAINE_FORK, FICHIER_DOMAINE_ID, FICHIER_DOMAINE_INIT, IntegriteTentative,
    ReferenceTentative,
};
use this::memoire::{AdaptateurNatif, Memoire, Resultat, StockageFait};

const ENV_DIR: &str = "OBRAIN_FORK_INTERRUPT_DIR";
const ENV_POINT: &str = "OBRAIN_SUBSTRATE_POINT_DE_CRASH";
const TEST_ENFANT: &str = "enfant_fork_interruption_this";

fn repertoire(tag: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!(
        "this-domaine-b2-{}-{}-{}",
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

fn lire_u128(p: &Path) -> Option<u128> {
    let b = std::fs::read(p).ok()?;
    if b.len() != 22 {
        return None;
    }
    Some(u128::from_be_bytes(b[6..22].try_into().expect("16 octets")))
}

#[derive(Debug)]
struct EtatDisque {
    id: Option<u128>,
    init: Option<u128>,
    journal: Option<u128>,
}

fn etat_disque(base: &Path) -> EtatDisque {
    EtatDisque {
        id: lire_u128(&base.join(FICHIER_DOMAINE_ID)),
        init: lire_u128(&base.join(FICHIER_DOMAINE_INIT)),
        journal: lire_u128(&base.join(FICHIER_DOMAINE_FORK)),
    }
}

fn tuer_9(child: &mut Child) {
    let pid = child.id();
    let status = Command::new("kill")
        .args(["-9", &pid.to_string()])
        .status()
        .expect("kill -9");
    assert!(status.success(), "kill -9 a échoué");
    let st = child.wait().expect("wait enfant");
    assert_eq!(st.signal(), Some(9), "l'enfant doit MOURIR par SIGKILL (9)");
}

fn attendre_marqueur(marqueur: &Path, child: &mut Child) {
    let debut = Instant::now();
    loop {
        if marqueur.exists() {
            return;
        }
        if let Some(st) = child.try_wait().expect("try_wait") {
            panic!("enfant terminé ({st}) avant le marqueur — le point n'a pas tiré");
        }
        assert!(
            debut.elapsed() < Duration::from_secs(60),
            "marqueur non apparu en 60 s"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn ouvrir_domaine(base: &Path) -> u128 {
    let db = ObrainDB::open(base).expect("ouverture This");
    let store = db.substrate_handle().expect("substrate handle");
    let d = store.domaine_id();
    db.close().expect("close");
    d
}

/// ENFANT — ouvre la base par le chemin THIS puis déclenche un fork ; le point armé tire
/// (pose un marqueur puis dort) jusqu'au `kill -9`. No-op sans `ENV_DIR`.
#[test]
fn enfant_fork_interruption_this() {
    let Some(dir) = std::env::var_os(ENV_DIR) else {
        return;
    };
    let base = PathBuf::from(dir).join("kb");
    let db = ObrainDB::open(&base).expect("ouvrir la base (This)");
    let store = db.substrate_handle().expect("substrate handle");
    let _ = store.forker_domaine();
    db.close().expect("close");
    std::process::exit(0);
}

/// Crée la base (d0), écrit un fait (référence sous d0), lance l'enfant sur `point`,
/// le tue -9 au point, relit l'état disque brut, rouvre (récupération) et rend l'état.
fn derouler(
    tag: &str,
    point: &str,
) -> (
    PathBuf,
    u128,
    Option<ReferenceTentative>,
    EtatDisque,
    u128,
    EtatDisque,
) {
    let base = repertoire(tag);
    let (d0, reference) = {
        let db = ObrainDB::open(&base).expect("création base");
        let store = db.substrate_handle().expect("substrate handle");
        let d0 = store.domaine_id();
        let adaptateur: Arc<dyn StockageFait> = Arc::new(AdaptateurNatif::nouveau(store.clone()));
        let memoire = Memoire::new(adaptateur);
        let reference = match memoire.memoriser("projet", "le port est 8080") {
            Resultat::Ecrit { reference, .. } => reference,
            autre => panic!("mémorisation inattendue : {autre:?}"),
        };
        db.close().expect("close base");
        (d0, reference)
    };
    let marqueur = base.join("marqueur");
    let exe = std::env::current_exe().expect("current_exe");
    let consigne = format!("{point}:{}", marqueur.display());
    let mut child = Command::new(&exe)
        .args([TEST_ENFANT, "--exact", "--test-threads=1", "--nocapture"])
        .env(ENV_DIR, &base)
        .env(ENV_POINT, consigne)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("lancer l'enfant");
    attendre_marqueur(&marqueur, &mut child);
    tuer_9(&mut child);
    let avant = etat_disque(&base);
    let recupere = ouvrir_domaine(&base);
    let apres = etat_disque(&base);
    (base, d0, reference, avant, recupere, apres)
}

/// (a) Avant la publication du journal : aucune trace persistée → identité INITIALE.
#[test]
fn a_fork_interrompu_avant_journal_rend_l_identite_initiale() {
    let (_base, d0, _r, avant, recupere, apres) = derouler("a", "domaine:fork:avant_journal");
    assert_eq!(avant.journal, None, "aucun journal avant sa publication");
    assert_eq!(avant.id, Some(d0), "domaine.id intact");
    assert_eq!(avant.init, Some(d0), "domaine.init intact");
    assert_eq!(recupere, d0, "fork jamais déclaré : identité initiale conservée");
    assert_eq!(apres.journal, None);
    assert_eq!(apres.id, Some(d0));
}

/// (b) Après le journal, avant `domaine.id` : le journal rend le fork RÉCUPÉRABLE.
#[test]
fn b_fork_interrompu_apres_journal_est_recupere() {
    let (_base, d0, _r, avant, recupere, apres) = derouler("b", "domaine:fork:apres_journal");
    let d1 = avant.journal.expect("le journal est posé");
    assert_ne!(d1, d0, "le journal porte une identité NEUVE");
    assert_eq!(avant.id, Some(d0), "domaine.id pas encore réécrit");
    assert_eq!(recupere, d1, "la réouverture converge vers le journal");
    assert_eq!(apres.journal, None, "journal retiré après récupération");
    assert_eq!(apres.id, Some(d1));
    assert_eq!(apres.init, Some(d1), "marqueur réécrit");
}

/// (c) Entre `domaine.id` et `domaine.init` : paire discordante récupérable, ET
/// référence de l'ANCIEN domaine d0 refusée sur la base récupérée (d1).
#[test]
fn c_fork_interrompu_entre_id_et_init_est_recupere_et_ref_etrangere_refusee() {
    let (base, d0, reference, avant, recupere, apres) =
        derouler("c", "domaine:fork:entre_id_et_init");
    let d1 = avant.journal.expect("journal");
    assert_eq!(avant.id, Some(d1), "domaine.id RÉÉCRIT");
    assert_eq!(avant.init, Some(d0), "marqueur ENCORE ancien (paire discordante)");
    assert_ne!(avant.id, avant.init, "fenêtre (c) = paire discordante");
    assert_eq!(recupere, d1);
    assert_eq!(apres.journal, None);
    assert_eq!(apres.id, Some(d1));
    assert_eq!(apres.init, Some(d1));
    // Référence produite sous l'ANCIEN domaine d0 : refusée sur la base récupérée (d1).
    let reference = reference.expect("référence d0");
    let db = ObrainDB::open(&base).expect("ouverture post-récupération");
    let store = db.substrate_handle().expect("substrate handle");
    let adaptateur: Arc<dyn StockageFait> = Arc::new(AdaptateurNatif::nouveau(store.clone()));
    let memoire = Memoire::new(adaptateur);
    let res = memoire.resoudre(&reference).expect("résolution");
    db.close().expect("close");
    assert_eq!(
        res.integrite(),
        IntegriteTentative::Indeterminee,
        "référence d0 refusée sur d1 (domaine étranger)"
    );
}

/// (d) Avant le retrait du journal : paire déjà cohérente, seul le journal reste.
#[test]
fn d_fork_interrompu_avant_retrait_journal_est_recupere() {
    let (_base, _d0, _r, avant, recupere, apres) =
        derouler("d", "domaine:fork:avant_retrait_journal");
    let d1 = avant.journal.expect("le journal est encore là");
    assert_eq!(avant.id, Some(d1));
    assert_eq!(avant.init, Some(d1), "paire déjà cohérente");
    assert_eq!(recupere, d1);
    assert_eq!(apres.journal, None);
    assert_eq!(apres.id, Some(d1));
    assert_eq!(apres.init, Some(d1));
}

/// (e) Après récupération : la base est STABLE et un SECOND fork réussit.
#[test]
fn e_apres_recuperation_un_second_fork_reussit() {
    let (base, d0, _r, avant, recupere, _apres) =
        derouler("e", "domaine:fork:entre_id_et_init");
    let d1 = avant.journal.expect("journal");
    assert_eq!(recupere, d1);
    let d2 = {
        let db = ObrainDB::open(&base).unwrap();
        let store = db.substrate_handle().unwrap();
        let d2 = store.forker_domaine().unwrap();
        db.close().unwrap();
        d2
    };
    assert_ne!(d2, d0, "le second fork régénère l'identité");
    assert_ne!(d2, d1, "le second fork diffère du premier fork récupéré");
    let relu = ouvrir_domaine(&base);
    assert_eq!(relu, d2, "la réouverture relit la seconde identité");
}
