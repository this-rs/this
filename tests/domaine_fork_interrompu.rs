//! FORK INTERROMPU CÔTÉ THIS — `kill -9` RÉEL aux 4 frontières du journal par la FAÇADE
//! This (`this::storage::ObrainStore::open` -> `.db().substrate_handle()` ->
//! `forker_domaine` / `domaine_id`), récupération par la même façade, et référence d'un
//! ANCIEN domaine REFUSÉE après fork.
//!
//! Miroir du natif `obrain-substrate/tests/domaine_fork_interruption_kill9.rs` au niveau
//! This. La feature `points-de-crash` (jamais en production) est activée par la feature
//! This `domaine-kill9`, qui SÉLECTIONNE ces tests sous Unix.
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
    IntegriteTentative, ReferenceTentative, ResolutionEffet, ResolutionTentative, SubstrateStore,
};
use this::memoire::{AdaptateurNatif, Memoire, Resultat, StockageFait};
use this::storage::ObrainStore;

const ENV_DIR: &str = "OBRAIN_FORK_INTERRUPT_DIR";
const ENV_POINT: &str = "OBRAIN_SUBSTRATE_POINT_DE_CRASH";
const TEST_ENFANT: &str = "enfant_fork_interruption_this";
const MAGIC_ID: &[u8; 6] = b"OBRD1\n";
const MAGIC_INIT: &[u8; 6] = b"OBRI1\n";
const MAGIC_FORK: &[u8; 6] = b"OBRF1\n";

/// Racine TEMPORAIRE propre à CE test (`root/kb`, `root/copie`), jamais partagée.
fn racine(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "this-domaine-b2-{}-{}-{}",
        std::process::id(),
        tag,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("création racine");
    root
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

/// Lit l'identité d'un fichier EXACTEMENT formaté. `None` SEULEMENT si absent.
/// Longueur / magic / valeur nulle invalides ⇒ PANIQUE (jamais « absence »).
fn lire_u128(p: &Path, magic: &[u8; 6]) -> Option<u128> {
    let b = match std::fs::read(p) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => panic!("lecture identité {} : {e}", p.display()),
    };
    assert_eq!(b.len(), 22, "{} : longueur {} != 22", p.display(), b.len());
    assert_eq!(&b[0..6], magic, "{} : magic inattendu", p.display());
    let id = u128::from_be_bytes(b[6..22].try_into().expect("16 octets"));
    assert_ne!(id, 0, "{} : domaine NUL interdit", p.display());
    Some(id)
}

#[derive(Debug, PartialEq)]
struct EtatDisque {
    id: Option<u128>,
    init: Option<u128>,
    journal: Option<u128>,
}

fn etat_disque(base: &Path) -> EtatDisque {
    EtatDisque {
        id: lire_u128(&base.join(FICHIER_DOMAINE_ID), MAGIC_ID),
        init: lire_u128(&base.join(FICHIER_DOMAINE_INIT), MAGIC_INIT),
        journal: lire_u128(&base.join(FICHIER_DOMAINE_FORK), MAGIC_FORK),
    }
}

/// Ouvre une base par la FAÇADE This et rend (store, substrat, domaine).
fn ouvrir(base: &Path) -> (Arc<ObrainStore>, Arc<SubstrateStore>, u128) {
    let store = ObrainStore::open(base).expect("ObrainStore::open (façade This)");
    let substrate = store.db().substrate_handle().expect("substrate handle");
    let d = substrate.domaine_id();
    (store, substrate, d)
}

/// Ferme PROPREMENT : `commit_wal` PUIS `close`, tous deux exigés.
fn fermer(store: &Arc<ObrainStore>) {
    store.commit_wal().expect("commit_wal");
    store.db().close().expect("close");
}

fn memoire_de(substrate: Arc<SubstrateStore>) -> Memoire {
    let adaptateur: Arc<dyn StockageFait> = Arc::new(AdaptateurNatif::nouveau(substrate));
    Memoire::new(adaptateur)
}

/// Garde : sur échec, tue SEULEMENT l'enfant possédé ; vidée après un wait réussi.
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
    fn desactiver(&mut self) {
        self.0 = None;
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

/// Attend un marqueur portant un PID COMPLET (le fichier peut être vide entre create et
/// write), puis le compare EXACTEMENT à `child.id` (un PID étranger n'est jamais ignoré).
fn attendre_marqueur(marqueur: &Path, child: &mut Child) {
    let debut = Instant::now();
    loop {
        if marqueur.exists() {
            if let Ok(contenu) = std::fs::read_to_string(marqueur) {
                if let Ok(pid) = contenu.trim().parse::<u32>() {
                    assert_eq!(pid, child.id(), "marqueur d'un AUTRE processus");
                    return;
                }
            }
        }
        if let Some(st) = child.try_wait().expect("try_wait") {
            panic!("enfant terminé ({st}) avant un marqueur complet");
        }
        assert!(
            debut.elapsed() < Duration::from_secs(60),
            "marqueur complet non apparu en 60 s"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// ENFANT — ouvre EXACTEMENT `ENV_DIR/kb` par la façade puis forke ; le point tire.
#[test]
fn enfant_fork_interruption_this() {
    let Some(dir) = std::env::var_os(ENV_DIR) else {
        return;
    };
    let base = PathBuf::from(dir).join("kb");
    let (store, substrate, _d) = ouvrir(&base);
    let _ = substrate.forker_domaine();
    fermer(&store);
    std::process::exit(0);
}

/// Prépositif STRICT : `r0` porte D0, deux effets EXACTS, valeurs et estampilles présentes.
fn verifier_positif(res: &ResolutionTentative, r0: &ReferenceTentative, d0: u128) {
    assert_eq!(r0.domaine(), d0, "r0 porte le domaine D0");
    assert_eq!(
        r0.effets().to_vec(),
        vec!["texte".to_string(), "projet".to_string()],
        "r0 : deux effets exacts (texte, projet)"
    );
    assert_eq!(res.nb_effets(), r0.effets().len());
    assert_eq!(res.integrite(), IntegriteTentative::Integrale);
    let attendus = ["le port est 8080", "projet"];
    for (i, attendu) in attendus.iter().enumerate() {
        let e = res.effet(i);
        assert_eq!(e.etat(), ResolutionEffet::Engage, "effet {i} engagé");
        assert_eq!(
            e.valeur_courante().as_ref().and_then(|v| v.as_str()),
            Some(*attendu),
            "valeur exacte de l'effet {i}"
        );
        assert!(
            e.estampille_courante().is_some(),
            "estampille présente pour l'effet {i}"
        );
    }
}

/// Base forkée (D1) : le Fait EXACT reste lisible, `r0` (D0) refusée SANS lecture ;
/// la COPIE (D0) garde `r0` POSITIVE.
fn verifier_refus_etranger(
    base: &Path,
    copie: &Path,
    r0: &ReferenceTentative,
    d0: u128,
    d1: u128,
) {
    {
        let (store, substrate, d) = ouvrir(base);
        assert_eq!(d, d1, "seconde ouverture : domaine == D1 attendu");
        let memoire = memoire_de(substrate);
        let faits = memoire.faits().expect("faits base forkée");
        assert_eq!(
            faits,
            vec![(
                r0.cible().0,
                "le port est 8080".to_string(),
                "projet".to_string()
            )],
            "le Fait EXACT reste lisible après fork"
        );
        let res = memoire.resoudre(r0).expect("résolution base forkée");
        assert_eq!(res.integrite(), IntegriteTentative::Indeterminee);
        assert_eq!(res.nb_effets(), r0.effets().len(), "une entrée par effet");
        assert_eq!(res.nb_effets(), 2);
        for i in 0..res.nb_effets() {
            let e = res.effet(i);
            assert_eq!(e.etat(), ResolutionEffet::Indetermine);
            assert_eq!(e.etat_courant(), &EtatPropriete::Absente, "sentinelle");
            assert_eq!(e.valeur_courante(), None, "aucune valeur");
            assert_eq!(e.estampille_courante(), None, "aucune estampille");
        }
        drop(memoire);
        fermer(&store);
    }
    {
        let (store, substrate, d) = ouvrir(copie);
        assert_eq!(d, d0, "la copie reste en D0");
        let memoire = memoire_de(substrate);
        let res = memoire.resoudre(r0).expect("résolution copie D0");
        verifier_positif(&res, r0, d0);
        drop(memoire);
        fermer(&store);
    }
}

struct Deroulement {
    root: PathBuf,
    base: PathBuf,
    copie: PathBuf,
    d0: u128,
    r0: ReferenceTentative,
    avant: EtatDisque,
    recupere: u128,
    apres: EtatDisque,
}

fn derouler(tag: &str, point: &str) -> Deroulement {
    let root = racine(tag);
    let base = root.join("kb");
    let copie = root.join("copie");
    std::fs::create_dir_all(&base).expect("création base");

    // (1) Base D0 + Fait + r0 ; résolution PLEINE et stricte sur l'ORIGINAL avant fork.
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
        verifier_positif(&res, &r0, d0);
        drop(memoire);
        fermer(&store);
        (d0, r0)
    };

    // (2) Copie cohérente D0 ; résolution PLEINE et stricte sur la COPIE avant fork.
    copier(&base, &copie);
    {
        let (store, substrate, d_copie) = ouvrir(&copie);
        assert_eq!(d_copie, d0, "la copie partage D0");
        let memoire = memoire_de(substrate);
        let res = memoire.resoudre(&r0).expect("résolution copie avant fork");
        verifier_positif(&res, &r0, d0);
        drop(memoire);
        fermer(&store);
    }

    // (3) Fork interrompu sur la BASE (ENV_DIR = root ⇒ l'enfant ouvre root/kb = BASE).
    let marqueur = base.join("marqueur");
    let _ = std::fs::remove_file(&marqueur);
    let exe = std::env::current_exe().expect("current_exe");
    let consigne = format!("{point}:{}", marqueur.display());
    let child = Command::new(&exe)
        .args([TEST_ENFANT, "--exact", "--test-threads=1", "--nocapture"])
        .env(ENV_DIR, &root)
        .env(ENV_POINT, consigne)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("lancer l'enfant");
    let mut enfant = Enfant(Some(child));
    attendre_marqueur(&marqueur, enfant.as_child());
    tuer_9(enfant.as_child());
    enfant.desactiver(); // wait réussi : ne PAS retuer

    // (4) id/init/journal bruts APRÈS kill, AVANT l'open réparateur.
    let avant = etat_disque(&base);

    // (5) Réouverture (réparation) par la façade.
    let recupere = {
        let (store, _s, d) = ouvrir(&base);
        fermer(&store);
        d
    };
    let apres = etat_disque(&base);

    Deroulement {
        root,
        base,
        copie,
        d0,
        r0,
        avant,
        recupere,
        apres,
    }
}

/// (a) Avant le journal : aucune trace → identité INITIALE (D0), r0 encore intégrale.
#[test]
fn a_fork_interrompu_avant_journal_rend_l_identite_initiale() {
    let d = derouler("a", "domaine:fork:avant_journal");
    assert_eq!(d.avant.journal, None);
    assert_eq!(d.avant.id, Some(d.d0), "domaine.id intact");
    assert_eq!(d.avant.init, Some(d.d0), "domaine.init intact");
    assert_eq!(d.recupere, d.d0, "fork perdu : identité initiale");
    assert_eq!(d.apres.journal, None);
    assert_eq!(d.apres.id, Some(d.d0));
    let _ = &d.root;
    // r0 reste INTÉGRALE en D0 après réouverture.
    let (store, substrate, dr) = ouvrir(&d.base);
    assert_eq!(dr, d.d0, "réouverture : domaine == D0 attendu");
    let memoire = memoire_de(substrate);
    let res = memoire.resoudre(&d.r0).expect("résolution A");
    verifier_positif(&res, &d.r0, d.d0);
    drop(memoire);
    fermer(&store);
}

/// (b) Après le journal, avant `domaine.id` : récupération vers le D1 du journal.
#[test]
fn b_fork_interrompu_apres_journal_est_recupere() {
    let d = derouler("b", "domaine:fork:apres_journal");
    let d1 = d.avant.journal.expect("journal posé");
    assert_ne!(d1, d.d0);
    assert_eq!(d.avant.id, Some(d.d0), "domaine.id pas encore réécrit");
    assert_eq!(d.avant.init, Some(d.d0), "avant.init == D0 exigé");
    assert_eq!(d.recupere, d1);
    assert_eq!(d.apres.journal, None);
    assert_eq!(d.apres.id, Some(d1));
    assert_eq!(d.apres.init, Some(d1));
    verifier_refus_etranger(&d.base, &d.copie, &d.r0, d.d0, d1);
}

/// (c) Entre `domaine.id` et `domaine.init` : paire discordante récupérable.
#[test]
fn c_fork_interrompu_entre_id_et_init_est_recupere() {
    let d = derouler("c", "domaine:fork:entre_id_et_init");
    let d1 = d.avant.journal.expect("journal");
    assert_eq!(d.avant.id, Some(d1), "domaine.id RÉÉCRIT");
    assert_eq!(d.avant.init, Some(d.d0), "marqueur ancien");
    assert_ne!(d.avant.id, d.avant.init, "paire discordante");
    assert_eq!(d.recupere, d1);
    assert_eq!(d.apres.journal, None);
    assert_eq!(d.apres.id, Some(d1));
    assert_eq!(d.apres.init, Some(d1));
    verifier_refus_etranger(&d.base, &d.copie, &d.r0, d.d0, d1);
}

/// (d) Avant le retrait du journal : paire cohérente, seul le journal reste.
#[test]
fn d_fork_interrompu_avant_retrait_journal_est_recupere() {
    let d = derouler("d", "domaine:fork:avant_retrait_journal");
    let d1 = d.avant.journal.expect("journal");
    assert_ne!(d1, d.d0, "D1 != D0 exigé");
    assert_eq!(d.avant.id, Some(d1));
    assert_eq!(d.avant.init, Some(d1), "paire cohérente");
    assert_eq!(d.recupere, d1);
    assert_eq!(d.apres.journal, None);
    assert_eq!(d.apres.id, Some(d1));
    assert_eq!(d.apres.init, Some(d1));
    verifier_refus_etranger(&d.base, &d.copie, &d.r0, d.d0, d1);
}

/// (e) Après récupération : D1 constaté AVANT second fork, puis id/init == D2, journal absent.
#[test]
fn e_apres_recuperation_un_second_fork_reussit() {
    let d = derouler("e", "domaine:fork:entre_id_et_init");
    let d1 = d.avant.journal.expect("journal");
    assert_eq!(d.recupere, d1, "D1 constaté avant second fork");
    let d2 = {
        let (store, substrate, dr) = ouvrir(&d.base);
        assert_eq!(dr, d1, "la base est en D1 avant le second fork");
        let d2 = substrate.forker_domaine().expect("second fork");
        let _ = substrate;
        fermer(&store);
        d2
    };
    assert_ne!(d2, d.d0);
    assert_ne!(d2, d1);
    let apres = etat_disque(&d.base);
    assert_eq!(apres.journal, None, "aucun journal résiduel");
    assert_eq!(apres.id, Some(d2), "id == D2");
    assert_eq!(apres.init, Some(d2), "init == D2");
    let (store, _s, relu) = ouvrir(&d.base);
    assert_eq!(relu, d2, "réouverture relit D2");
    fermer(&store);
}

/// (f) Contrôle POSITIF : fork NOMINAL (sans seam) ; exige `Ecrit` pour la mémorisation.
#[test]
fn f_fork_nominal_sans_seam_regenere() {
    let root = racine("f");
    let base = root.join("kb");
    std::fs::create_dir_all(&base).expect("création base");
    let (d0, d1) = {
        let (store, substrate, d0) = ouvrir(&base);
        assert_ne!(d0, 0);
        let memoire = memoire_de(substrate.clone());
        assert!(
            memoire.memoriser("projet", "le port est 8080").visible(),
            "la mémorisation doit être un Ecrit (contrôle)"
        );
        let d1 = substrate.forker_domaine().expect("fork nominal");
        assert_ne!(d1, d0);
        drop(memoire);
        fermer(&store);
        (d0, d1)
    };
    let (store, _s, relu) = ouvrir(&base);
    assert_eq!(relu, d1, "réouverture relit D1");
    assert_ne!(relu, d0);
    fermer(&store);
}
