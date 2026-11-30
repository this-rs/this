//! FORK INTERROMPU CÔTÉ THIS — `kill -9` RÉEL aux 4 frontières du journal par la FAÇADE
//! This (`this::storage::ObrainStore::open` -> `.db().substrate_handle()` ->
//! `forker_domaine` / `domaine_id`), récupération par la même façade, et référence d'un
//! ANCIEN domaine REFUSÉE après fork.
//!
//! Miroir du natif `obrain-substrate/tests/domaine_fork_interruption_kill9.rs` au niveau
//! This. La feature `points-de-crash` d'obrain-substrate (jamais en production) est
//! activée par la feature This `domaine-kill9`, qui SÉLECTIONNE ces tests sous Unix.
//!
//! DIFFÉRENCE ASSUMÉE : interruption de PROCESSUS (SIGKILL) ≠ perte électrique.
#![cfg(all(feature = "domaine-kill9", unix))]

use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use obrain_substrate::{
    EtatPropriete, FICHIER_DOMAINE_FORK, FICHIER_DOMAINE_ID, FICHIER_DOMAINE_INIT,
    IntegriteTentative, ReferenceTentative, ResolutionEffet, SubstrateStore,
};
use this::memoire::{AdaptateurNatif, Memoire, Resultat, StockageFait};
use this::storage::ObrainStore;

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

/// Ouvre une base par la FAÇADE This et rend (store, substrat, domaine).
fn ouvrir(base: &Path) -> (Arc<ObrainStore>, Arc<SubstrateStore>, u128) {
    let store = ObrainStore::open(base).expect("ObrainStore::open (façade This)");
    let substrate = store.db().substrate_handle().expect("substrate handle");
    let d = substrate.domaine_id();
    (store, substrate, d)
}

fn memoire_de(substrate: Arc<SubstrateStore>) -> Memoire {
    let adaptateur: Arc<dyn StockageFait> = Arc::new(AdaptateurNatif::nouveau(substrate));
    Memoire::new(adaptateur)
}

/// Garde : sur échec, tue SEULEMENT l'enfant possédé (jamais d'autre processus).
struct Enfant(Option<Child>);
impl Drop for Enfant {
    fn drop(&mut self) {
        if let Some(mut c) = self.0.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}
impl Enfant {
    fn as_child(&mut self) -> &mut Child {
        self.0.as_mut().expect("enfant vivant")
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

/// Attend le marqueur NEUF et vérifie qu'il porte le PID de CET enfant.
fn attendre_marqueur(marqueur: &Path, child: &mut Child) {
    let debut = Instant::now();
    loop {
        if marqueur.exists() {
            let contenu = std::fs::read_to_string(marqueur).expect("lire marqueur");
            assert_eq!(
                contenu.trim(),
                child.id().to_string(),
                "marqueur d'un AUTRE processus (PID ≠ child.id)"
            );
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

/// ENFANT — ouvre la base par la FAÇADE This puis déclenche un fork ; le point armé tire
/// (écrit le marqueur = PID, puis dort) jusqu'au `kill -9`. No-op sans `ENV_DIR`.
#[test]
fn enfant_fork_interruption_this() {
    let Some(dir) = std::env::var_os(ENV_DIR) else {
        return;
    };
    let base = PathBuf::from(dir).join("kb");
    let (store, substrate, _d) = ouvrir(&base);
    let _ = substrate.forker_domaine();
    let _ = store.db().close();
    std::process::exit(0);
}

/// Crée la base (D0) + un Fait + r0 ; copie cohérente D0 ; résout r0 sur ORIGINAL et
/// COPIE (les deux `Integrale`) ; fork interrompu (child + kill -9) ; relit le disque
/// brut AVANT l'open réparateur ; répare.
struct Deroulement {
    base: PathBuf,
    copie: PathBuf,
    d0: u128,
    r0: ReferenceTentative,
    avant: EtatDisque,
    recupere: u128,
    apres: EtatDisque,
}

fn derouler(tag: &str, point: &str) -> Deroulement {
    let base = repertoire(tag);
    let copie = base.with_file_name(format!("{tag}-copie"));

    // (1) Base D0 + Fait + r0, et résolution PLEINE sur l'original AVANT fork.
    let (d0, r0) = {
        let (store, substrate, d0) = ouvrir(&base);
        assert_ne!(d0, 0, "un domaine neuf n'est jamais nul");
        let memoire = memoire_de(substrate);
        let r0 = match memoire.memoriser("projet", "le port est 8080") {
            Resultat::Ecrit {
                reference: Some(r),
                ..
            } => r,
            autre => panic!("mémorisation inattendue : {autre:?}"),
        };
        let res = memoire.resoudre(&r0).expect("résolution original avant fork");
        assert_eq!(
            res.integrite(),
            IntegriteTentative::Integrale,
            "original D0 : r0 positive AVANT fork"
        );
        let _ = store.db().close();
        (d0, r0)
    };

    // (2) Copie cohérente D0, résolution PLEINE sur la copie AVANT fork.
    copier(&base, &copie);
    {
        let (store, substrate, d_copie) = ouvrir(&copie);
        assert_eq!(d_copie, d0, "la copie partage D0");
        let memoire = memoire_de(substrate);
        let res = memoire
            .resoudre(&r0)
            .expect("résolution copie avant fork");
        assert_eq!(
            res.integrite(),
            IntegriteTentative::Integrale,
            "copie D0 : r0 positive AVANT fork"
        );
        let _ = store.db().close();
    }

    // (3) Fork interrompu sur la BASE (children + kill -9).
    let marqueur = base.join("marqueur");
    let _ = std::fs::remove_file(&marqueur); // marqueur NEUF
    let exe = std::env::current_exe().expect("current_exe");
    let consigne = format!("{point}:{}", marqueur.display());
    let child = Command::new(&exe)
        .args([TEST_ENFANT, "--exact", "--test-threads=1", "--nocapture"])
        .env(ENV_DIR, &base)
        .env(ENV_POINT, consigne)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("lancer l'enfant");
    let mut enfant = Enfant(Some(child));
    attendre_marqueur(&marqueur, enfant.as_child());
    tuer_9(enfant.as_child());
    drop(enfant); // l'enfant est mort par SIGKILL

    // (4) Lire id/init/journal bruts APRÈS kill, AVANT l'open réparateur.
    let avant = etat_disque(&base);

    // (5) Réouverture (réparation) par la façade.
    let recupere = {
        let (store, _substrate, d) = ouvrir(&base);
        let _ = store.db().close();
        d
    };
    let apres = etat_disque(&base);

    Deroulement {
        base,
        copie,
        d0,
        r0,
        avant,
        recupere,
        apres,
    }
}

/// Dans B/C/D : la base forkée (D1) refuse r0 (D0) sans lire le contenu, mais le Fait
/// reste lisible ; la COPIE (D0) garde r0 POSITIVE.
fn verifier_refus_etranger(base: &Path, copie: &Path, r0: &ReferenceTentative) {
    {
        let (store, substrate, _d) = ouvrir(base);
        let memoire = memoire_de(substrate);
        let faits = memoire.faits().expect("faits base forkée");
        assert!(!faits.is_empty(), "le Fait reste lisible après fork");
        let res = memoire.resoudre(r0).expect("résolution base forkée");
        assert_eq!(
            res.integrite(),
            IntegriteTentative::Indeterminee,
            "r0 (D0) refusée sur la base forkée (D1)"
        );
        for i in 0..res.nb_effets() {
            let e = res.effet(i);
            assert_eq!(e.etat(), ResolutionEffet::Indetermine, "effet non engagé");
            assert_eq!(
                e.etat_courant(),
                &EtatPropriete::Absente,
                "sentinelle : contenu non lu"
            );
            assert_eq!(e.valeur_courante(), None, "aucune valeur lue");
            assert_eq!(e.estampille_courante(), None, "aucune estampille lue");
        }
        let _ = store.db().close();
    }
    {
        let (store, substrate, _d) = ouvrir(copie);
        let memoire = memoire_de(substrate);
        let res = memoire.resoudre(r0).expect("résolution copie D0");
        assert_eq!(
            res.integrite(),
            IntegriteTentative::Integrale,
            "copie D0 : r0 reste POSITIVE"
        );
        let _ = store.db().close();
    }
}

/// (a) Avant le journal : aucune trace persistée → identité INITIALE (D0).
#[test]
fn a_fork_interrompu_avant_journal_rend_l_identite_initiale() {
    let d = derouler("a", "domaine:fork:avant_journal");
    assert_eq!(d.avant.journal, None, "aucun journal avant sa publication");
    assert_eq!(d.avant.id, Some(d.d0), "domaine.id intact");
    assert_eq!(d.avant.init, Some(d.d0), "domaine.init intact");
    assert_eq!(d.recupere, d.d0, "fork perdu : identité initiale conservée");
    assert_eq!(d.apres.journal, None);
    assert_eq!(d.apres.id, Some(d.d0));
}

/// (b) Après le journal, avant `domaine.id` : récupération vers le D1 EXACT du journal.
#[test]
fn b_fork_interrompu_apres_journal_est_recupere() {
    let d = derouler("b", "domaine:fork:apres_journal");
    let d1 = d.avant.journal.expect("le journal est posé");
    assert_ne!(d1, d.d0, "le journal porte une identité NEUVE");
    assert_eq!(d.avant.id, Some(d.d0), "domaine.id pas encore réécrit");
    assert_eq!(d.recupere, d1, "la réouverture converge vers le journal");
    // Seconde ouverture : id == init == d1, journal absent.
    assert_eq!(d.apres.journal, None, "journal retiré");
    assert_eq!(d.apres.id, Some(d1));
    assert_eq!(d.apres.init, Some(d1), "marqueur réécrit au nouveau domaine");
    verifier_refus_etranger(&d.base, &d.copie, &d.r0);
}

/// (c) Entre `domaine.id` et `domaine.init` : paire discordante récupérable.
#[test]
fn c_fork_interrompu_entre_id_et_init_est_recupere() {
    let d = derouler("c", "domaine:fork:entre_id_et_init");
    let d1 = d.avant.journal.expect("journal");
    assert_eq!(d.avant.id, Some(d1), "domaine.id RÉÉCRIT");
    assert_eq!(d.avant.init, Some(d.d0), "marqueur ENCORE ancien");
    assert_ne!(d.avant.id, d.avant.init, "fenêtre (c) = paire discordante");
    assert_eq!(d.recupere, d1);
    assert_eq!(d.apres.journal, None);
    assert_eq!(d.apres.id, Some(d1));
    assert_eq!(d.apres.init, Some(d1));
    verifier_refus_etranger(&d.base, &d.copie, &d.r0);
}

/// (d) Avant le retrait du journal : paire cohérente, seul le journal reste.
#[test]
fn d_fork_interrompu_avant_retrait_journal_est_recupere() {
    let d = derouler("d", "domaine:fork:avant_retrait_journal");
    let d1 = d.avant.journal.expect("le journal est encore là");
    assert_eq!(d.avant.id, Some(d1));
    assert_eq!(d.avant.init, Some(d1), "paire déjà cohérente");
    assert_eq!(d.recupere, d1);
    assert_eq!(d.apres.journal, None);
    assert_eq!(d.apres.id, Some(d1));
    assert_eq!(d.apres.init, Some(d1));
    verifier_refus_etranger(&d.base, &d.copie, &d.r0);
}

/// (e) Après récupération : la base est STABLE et un SECOND fork réussit.
#[test]
fn e_apres_recuperation_un_second_fork_reussit() {
    let d = derouler("e", "domaine:fork:entre_id_et_init");
    let d1 = d.avant.journal.expect("journal");
    assert_eq!(d.recupere, d1);
    let d2 = {
        let (store, substrate, _d) = ouvrir(&d.base);
        let d2 = substrate.forker_domaine().expect("second fork");
        let _ = store.db().close();
        d2
    };
    assert_ne!(d2, d.d0, "le second fork régénère l'identité");
    assert_ne!(d2, d1, "le second fork diffère du fork récupéré");
    let (store, _s, relu) = ouvrir(&d.base);
    let _ = store.db().close();
    assert_eq!(relu, d2, "la réouverture relit la seconde identité");
}

/// (f) Contrôle POSITIF : un fork NOMINAL (sans seam) régénère et se relit.
#[test]
fn f_fork_nominal_sans_seam_regenere() {
    let base = repertoire("f");
    let d0 = {
        let (store, substrate, d0) = ouvrir(&base);
        assert_ne!(d0, 0);
        // Fait + r0 sous D0
        let memoire = memoire_de(substrate.clone());
        let _ = memoire.memoriser("projet", "le port est 8080");
        let d1 = substrate.forker_domaine().expect("fork nominal");
        assert_ne!(d1, d0, "le fork nominal régénère l'identité");
        let _ = store.db().close();
        (d0, d1)
    };
    let (d0, d1) = d0;
    let (store, _s, relu) = ouvrir(&base);
    let _ = store.db().close();
    assert_eq!(relu, d1, "la réouverture relit D1");
    assert_ne!(relu, d0);
}
