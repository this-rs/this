//! L'évaluateur du langage `exec-lang/1` : il donne un sens à l'AST sur un [`Lieu`]
//! (VFS) abstrait, avec des jobs coopératifs. **Aucun processus** : le harnais est
//! mono-fil, et un travail de fond est une entrée d'une table, repris explicitement.
//!
//! ## Asynchrone (contrat du raccord réel)
//! Le [`Lieu`] est **asynchrone** (`#[async_trait]`) : la production l'implémente
//! sur `this_vfs`/`Graph::vfs` sans bloquer le VFS sur le fil. Le point d'entrée de
//! production est [`evaluer_ligne_async`]. [`evaluer_ligne`] reste SYNCHRONE pour les
//! lieux à résolution immédiate (mémoire, tests) : il n'est jamais utilisé pour le vrai VFS.
//!
//! ## Ce que l'évaluateur PROUVE
//! pipe sur deux lignes VFS ; `>>` qui conserve le contenu sous `IfMatch(etag des octets
//! LUS)` ; création concurrente refusée (`Concurrence`) ; zone signée refusée avant octroi
//! (R1) et confinement (portée) ; court-circuit ; redirection transactionnelle ; affectations
//! persistantes/temporaires ; cumul des sorties ; `$?` avant expansion ; job `&` (travail de
//! fond) avec `$!`, `wait`, `kill`, barrière instrumentée, annulation, révocation.

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};

use async_trait::async_trait;

use crate::classe::{Classe, Moteur, Refus, Sortie, classe_de_chemin, est_programme_declare};
use crate::lang::syntax::{
    AndOr, Commande, Fragment, FragmentDouble, Ligne, Logique, Mot, Pipeline, RedirOp,
};

// ---------------------------------------------------------------------------
// Le lieu (VFS abstrait, asynchrone)
// ---------------------------------------------------------------------------

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Precondition {
    None,
    IfMatch(String),
    IfNoneMatch,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meta {
    pub etag: String,
    pub len: usize,
}

/// Le lieu d'exécution, **asynchrone**. `stat` distingue ABSENCE (`Ok(None)`) d'ÉCHEC
/// (`Err`). `etag` est fourni par le lieu (production : `this_vfs::etag_of`).
#[async_trait]
pub trait Lieu: Send + Sync {
    /// Détecte les répertoires du lieu. Par défaut, le lieu ne possède pas de dossiers.
    async fn dossier(&self, _chemin: &str) -> Result<bool, Refus> {
        Ok(false)
    }
    async fn stat(&self, chemin: &str) -> Result<Option<Meta>, Refus>;
    async fn lire(&self, chemin: &str) -> Result<Vec<u8>, Refus>;
    async fn ecrire(&self, chemin: &str, octets: &[u8], pre: Precondition) -> Result<(), Refus>;
    /// Liste les entrées d'un dossier (chemin complet, taille). Ce que `ls` lit.
    /// Défaut : le lieu ne liste pas — refus nommé, jamais un silence.
    async fn lister(&self, _chemin: &str) -> Result<Vec<(String, usize)>, Refus> {
        Err(Refus::FormeHorsProfil {
            forme: "lister (ce lieu ne l'expose pas)",
        })
    }
    /// Supprime un fichier sous précondition. Ce que `rm`/`mv` utilisent.
    /// Défaut : le lieu ne supprime pas — refus nommé.
    async fn supprimer(&self, _chemin: &str, _pre: Precondition) -> Result<(), Refus> {
        Err(Refus::FormeHorsProfil {
            forme: "supprimer (ce lieu ne l'expose pas)",
        })
    }
    fn etag(&self, octets: &[u8]) -> String;
}

/// Etag de test (FNV-1a). La production appelle `this_vfs::etag_of` ; le crate n'imite pas sha256.
fn etag_memoire(octets: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in octets {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

#[derive(Default)]
pub struct LieuMemoire {
    fichiers: Mutex<BTreeMap<String, Vec<u8>>>,
}

impl LieuMemoire {
    pub fn nouveau() -> Self {
        Self::default()
    }
    pub fn poser(&self, chemin: &str, octets: &[u8]) {
        self.fichiers
            .lock()
            .unwrap()
            .insert(chemin.to_string(), octets.to_vec());
    }
    pub fn contenu(&self, chemin: &str) -> Option<Vec<u8>> {
        self.fichiers.lock().unwrap().get(chemin).cloned()
    }
}

#[async_trait]
impl Lieu for LieuMemoire {
    async fn dossier(&self, chemin: &str) -> Result<bool, Refus> {
        let prefixe = format!("{}/", chemin.trim_end_matches('/'));
        Ok(self
            .fichiers
            .lock()
            .unwrap()
            .keys()
            .any(|p| p.starts_with(&prefixe)))
    }

    async fn stat(&self, chemin: &str) -> Result<Option<Meta>, Refus> {
        Ok(self.fichiers.lock().unwrap().get(chemin).map(|b| Meta {
            etag: etag_memoire(b),
            len: b.len(),
        }))
    }
    async fn lire(&self, chemin: &str) -> Result<Vec<u8>, Refus> {
        self.fichiers
            .lock()
            .unwrap()
            .get(chemin)
            .cloned()
            .ok_or_else(|| Refus::HorsPortee(format!("{chemin} absent du lieu")))
    }
    async fn ecrire(&self, chemin: &str, octets: &[u8], pre: Precondition) -> Result<(), Refus> {
        let mut f = self.fichiers.lock().unwrap();
        let courant = f.get(chemin).map(|b| etag_memoire(b));
        match pre {
            Precondition::None => {}
            Precondition::IfMatch(attendu) => {
                if courant.as_deref() != Some(attendu.as_str()) {
                    return Err(Refus::Concurrence {
                        chemin: chemin.to_string(),
                    });
                }
            }
            Precondition::IfNoneMatch => {
                if courant.is_some() {
                    return Err(Refus::Concurrence {
                        chemin: chemin.to_string(),
                    });
                }
            }
        }
        f.insert(chemin.to_string(), octets.to_vec());
        Ok(())
    }
    async fn lister(&self, chemin: &str) -> Result<Vec<(String, usize)>, Refus> {
        let prefixe = format!("{}/", chemin.trim_end_matches('/'));
        let f = self.fichiers.lock().unwrap();
        // Répertoires IMPLICITES : un sous-dossier existe dès qu'un fichier le traverse.
        let mut entrees = std::collections::BTreeSet::new();
        for (p, b) in f.iter() {
            let Some(relatif) = p.strip_prefix(&prefixe) else {
                continue;
            };
            match relatif.split_once('/') {
                Some((dossier, _)) => {
                    entrees.insert((format!("{prefixe}{dossier}"), 0usize));
                }
                None => {
                    entrees.insert((p.clone(), b.len()));
                }
            }
        }
        Ok(entrees.into_iter().collect())
    }
    async fn supprimer(&self, chemin: &str, pre: Precondition) -> Result<(), Refus> {
        let mut f = self.fichiers.lock().unwrap();
        let courant = f.get(chemin).map(|b| etag_memoire(b));
        match pre {
            Precondition::None => {}
            Precondition::IfMatch(attendu) => {
                if courant.as_deref() != Some(attendu.as_str()) {
                    return Err(Refus::Concurrence {
                        chemin: chemin.to_string(),
                    });
                }
            }
            Precondition::IfNoneMatch => {
                if courant.is_some() {
                    return Err(Refus::Concurrence {
                        chemin: chemin.to_string(),
                    });
                }
            }
        }
        if f.remove(chemin).is_none() {
            return Err(Refus::HorsPortee(format!("{chemin} absent du lieu")));
        }
        Ok(())
    }
    fn etag(&self, octets: &[u8]) -> String {
        etag_memoire(octets)
    }
}

// ---------------------------------------------------------------------------
// Jobs coopératifs + travail de fond repris
// ---------------------------------------------------------------------------

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum EtatJob {
    EnCours,
    Termine { statut: i32 },
    Interrompu { motif: &'static str },
}

/// La barrière instrumentée. PARTAGÉE (`Arc`) entre une session et l'instantané qu'elle
/// donne à un job de fond : une libération dans un appel ultérieur atteint le job.
#[derive(Default, Clone)]
pub struct Barriere {
    demarree: Arc<AtomicBool>,
    libere: Arc<AtomicBool>,
}

impl Barriere {
    pub fn est_liberee(&self) -> bool {
        self.libere.load(Ordering::SeqCst)
    }
}

pub enum Blocage {
    Fini { statut: i32 },
    Attente,
}

pub struct Travail {
    and_or: AndOr,
    index: usize,
    statut_prec: i32,
}

impl Travail {
    /// Construit un travail de fond depuis une liste conditionnelle (une tâche du runtime
    /// le pilote ensuite par [`Travail::avancer`]).
    pub fn nouveau(and_or: AndOr) -> Self {
        Self {
            and_or,
            index: 0,
            statut_prec: 0,
        }
    }

    /// Avance d'un pas ; `Attente` si bloqué à une barrière non libérée.
    pub async fn avancer(
        &mut self,
        lieu: &dyn Lieu,
        etat: &mut EtatShell,
    ) -> Result<Blocage, Refus> {
        loop {
            if etat.fermee || self.index > self.and_or.suites.len() {
                return Ok(Blocage::Fini {
                    statut: self.statut_prec,
                });
            }
            let (doit, pipeline) = if self.index == 0 {
                (true, self.and_or.premier.clone())
            } else {
                let (logique, p) = &self.and_or.suites[self.index - 1];
                let doit = match logique {
                    Logique::Et => self.statut_prec == 0,
                    Logique::Ou => self.statut_prec != 0,
                };
                (doit, p.clone())
            };
            if !doit {
                self.index += 1;
                continue;
            }
            if pipeline.segments.len() == 1
                && nom_commande(&pipeline.segments[0], etat).as_deref() == Some("gate")
            {
                if !etat.jobs.barriere.est_liberee() {
                    return Ok(Blocage::Attente);
                }
                self.statut_prec = 0;
                self.index += 1;
                continue;
            }
            let (s, _, _) = executer_pipeline(&pipeline, &[], lieu, etat).await?;
            self.statut_prec = s;
            self.index += 1;
        }
    }
}

pub struct Job {
    pub id: u32,
    pub classe: Classe,
    pub etat: EtatJob,
    attend_barriere: bool,
    travail: Option<Travail>,
}

#[derive(Default)]
pub struct Jobs {
    table: BTreeMap<u32, Job>,
    suivant: u32,
    dernier: Option<u32>,
    pub barriere: Barriere,
}

impl Jobs {
    pub fn demarrer_gate(&mut self, classe: Classe) -> u32 {
        self.suivant += 1;
        let id = self.suivant;
        self.barriere.demarree.store(true, Ordering::SeqCst);
        self.table.insert(
            id,
            Job {
                id,
                classe,
                etat: EtatJob::EnCours,
                attend_barriere: true,
                travail: None,
            },
        );
        self.dernier = Some(id);
        id
    }
    pub fn demarrer_travail(&mut self, and_or: AndOr, classe: Classe) -> u32 {
        self.suivant += 1;
        let id = self.suivant;
        let travail = Travail {
            and_or,
            index: 0,
            statut_prec: 0,
        };
        self.table.insert(
            id,
            Job {
                id,
                classe,
                etat: EtatJob::EnCours,
                attend_barriere: false,
                travail: Some(travail),
            },
        );
        self.dernier = Some(id);
        id
    }
    pub fn demarrer(&mut self, classe: Classe, statut: i32) -> u32 {
        self.suivant += 1;
        let id = self.suivant;
        self.table.insert(
            id,
            Job {
                id,
                classe,
                etat: EtatJob::Termine { statut },
                attend_barriere: false,
                travail: None,
            },
        );
        self.dernier = Some(id);
        id
    }
    fn lister(&self) -> Vec<(u32, EtatJob)> {
        self.table
            .values()
            .map(|j| (j.id, j.etat.clone()))
            .collect()
    }
    fn fermer(&mut self) {
        self.revoquer_avec_motif(|_| false, "exit");
    }
    pub fn dernier(&self) -> Option<u32> {
        self.dernier
    }
    /// Pose `$!` sur un job tenu ailleurs (l'ordonnanceur de la session).
    pub fn noter_dernier(&mut self, id: u32) {
        self.dernier = Some(id);
    }
    pub fn demarree(&self) -> bool {
        self.barriere.demarree.load(Ordering::SeqCst)
    }
    pub fn liberer(&self) {
        self.barriere.libere.store(true, Ordering::SeqCst);
    }
    pub fn etat(&self, id: u32) -> Option<EtatJob> {
        self.table.get(&id).map(|j| j.etat.clone())
    }
    fn prendre_travail(&mut self, id: u32) -> Option<Travail> {
        self.table.get_mut(&id).and_then(|j| j.travail.take())
    }
    fn reposer_travail(&mut self, id: u32, travail: Travail) {
        if let Some(j) = self.table.get_mut(&id) {
            j.travail = Some(travail);
        }
    }
    fn terminer(&mut self, id: u32, statut: i32) {
        if let Some(j) = self.table.get_mut(&id) {
            j.etat = EtatJob::Termine { statut };
        }
    }
    pub fn attendre(&mut self, id: u32, detenu: &[Classe]) -> Result<i32, Refus> {
        if !self.table.contains_key(&id) {
            return Err(Refus::JobInconnu(id));
        }
        let libere = self.barriere.est_liberee();
        if let Some(job) = self.table.get_mut(&id)
            && job.etat == EtatJob::EnCours
        {
            if !detenu.contains(&job.classe) {
                job.etat = EtatJob::Interrompu {
                    motif: "révocation",
                };
                job.travail = None;
            } else if job.attend_barriere && libere {
                job.etat = EtatJob::Termine { statut: 0 };
            }
        }
        let etat = self.table.get(&id).map(|j| j.etat.clone()).unwrap();
        Ok(match etat {
            EtatJob::Termine { statut } => statut,
            EtatJob::Interrompu { .. } => 137,
            EtatJob::EnCours => 124,
        })
    }
    pub fn annuler(&mut self, id: u32, motif: &'static str) -> Result<(), Refus> {
        let Some(job) = self.table.get_mut(&id) else {
            return Err(Refus::JobInconnu(id));
        };
        if job.etat == EtatJob::EnCours {
            job.etat = EtatJob::Interrompu { motif };
            job.travail = None;
        }
        Ok(())
    }
    pub fn revoquer(&mut self, detenu: impl Fn(Classe) -> bool) {
        self.revoquer_avec_motif(detenu, "révocation");
    }
    fn revoquer_avec_motif(&mut self, detenu: impl Fn(Classe) -> bool, motif: &'static str) {
        for job in self.table.values_mut() {
            if job.etat == EtatJob::EnCours && !detenu(job.classe) {
                job.etat = EtatJob::Interrompu { motif };
                job.travail = None;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// L'état du shell
// ---------------------------------------------------------------------------

/// Le résultat d'un programme empaqueté, TYPÉ : distinguer « non pris en charge » d'un
/// vrai refus/échec d'exécution (un OutOfFuel ne doit jamais retomber sur le builtin).
pub enum SortieRegistre {
    NonPrisEnCharge,
    Execute {
        statut: i32,
        stdout: Vec<u8>,
        stderr: Vec<u8>,
        fuel: u64,
        moteur: Moteur,
    },
    Echec(Refus),
}

/// La trace d'un segment réellement exécuté (provenance + fuel), pour la preuve.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SegmentTrace {
    pub nom: String,
    pub moteur: MoteurSegment,
    pub statut: i32,
    pub fuel: Option<u64>,
}

/// Qui a RÉELLEMENT exécuté un segment : un moteur du registre, ou l'évaluateur lui-même
/// (builtin en processus, sur le lieu) — jamais confondus dans la preuve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoteurSegment {
    Registre(Moteur),
    Evaluateur,
}

impl std::fmt::Display for MoteurSegment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MoteurSegment::Registre(m) => write!(f, "{m}"),
            MoteurSegment::Evaluateur => f.write_str("evaluateur"),
        }
    }
}

/// Le PORT d'ordonnancement injecté par l'hôte : `&` lui soumet le travail DÈS que
/// l'évaluateur le rencontre (avec un instantané de l'état), et il rend l'id tout de
/// suite. `wait`/`kill` interrogent/annulent la même table. Sans port (tests, mémoire),
/// l'évaluateur garde son comportement coopératif.
#[async_trait]
pub trait Ordonnanceur: Send + Sync {
    fn soumettre(&self, travail: Travail, etat: EtatShell, classe: Classe) -> Result<u32, Refus>;
    /// Observe le job sous la borne de l'hôte : statut, 137 si interrompu, 124 si encore
    /// en cours à l'échéance. N'exécute AUCUN effet.
    async fn attendre(&self, id: u32) -> Result<i32, Refus>;
    fn annuler(&self, id: u32) -> Result<(), Refus>;
    fn lister(&self) -> Vec<(u32, EtatJob)> {
        Vec::new()
    }
    fn fermer(&self) {
        for (id, etat) in self.lister() {
            if etat == EtatJob::EnCours {
                let _ = self.annuler(id);
            }
        }
    }
}

/// Le registre d'exécution des programmes empaquetés (le runtime Wasm, injecté par
/// l'hôte). L'évaluateur l'appelle AVANT ses builtins.
pub trait Registre: Send + Sync {
    /// Déclare une commande empaquetée de lecture qui ne reçoit que des octets.
    /// Le refus d'une commande déclarée ne déclenche jamais de builtin.
    /// Pour `cat`, l'évaluateur résout l'éventuel fichier dans le lieu et
    /// transmet ses octets avec une liste d'arguments vide.
    fn filtre_empaquete(&self, _nom: &str) -> bool {
        false
    }

    /// Applique un diff à un fichier et rend le NOUVEAU contenu, sans écrire : c'est
    /// l'évaluateur qui écrit sous `IfMatch(etag(octets lus))`, parce que seul lui connaît
    /// le lieu et la précondition. `diff` = stdin de la commande, `original` = octets lus.
    /// Code 0 = contenu dans `stdout` ; code 1 = contexte absent (statut ordinaire) ;
    /// codes 2/3 = refus (l'implémentation les rend par `Echec`). Défaut : non pris en
    /// charge — l'évaluateur refuse alors la commande par son nom.
    fn transformer_fichier(&self, _nom: &str, _diff: &[u8], _original: &[u8]) -> SortieRegistre {
        SortieRegistre::NonPrisEnCharge
    }

    fn executer(&self, nom: &str, args: &[String], stdin: &[u8]) -> SortieRegistre;
}

pub struct EtatShell {
    pub env: BTreeMap<String, String>,
    pub statut: i32,
    pub jobs: Jobs,
    pub racine: String,
    cwd: String,
    fermee: bool,
    pub zones_signees: Vec<String>,
    pub grants: Vec<Classe>,
    pub registre: Option<Arc<dyn Registre>>,
    /// Le port d'ordonnancement de la session (production) ; `None` = jobs coopératifs.
    pub ordonnanceur: Option<Arc<dyn Ordonnanceur>>,
    /// Trace des segments réellement exécutés (provenance + fuel).
    pub trace: Vec<SegmentTrace>,
}

impl EtatShell {
    pub fn nouveau(racine: impl Into<String>) -> Self {
        let racine = normaliser_chemin("/", &racine.into());
        Self {
            env: BTreeMap::new(),
            statut: 0,
            jobs: Jobs::default(),
            cwd: racine.clone(),
            racine,
            fermee: false,
            zones_signees: vec!["/modules/".to_string()],
            grants: vec![Classe::Lecture, Classe::EcritureEspace],
            registre: None,
            ordonnanceur: None,
            trace: Vec::new(),
        }
    }
    /// L'instantané donné à un job de fond : variables, portée, droits, registre et
    /// barrière PARTAGÉE ; ni la table de jobs, ni l'ordonnanceur (pas de fond imbriqué).
    pub fn instantane(&self) -> EtatShell {
        let mut e = EtatShell::nouveau(self.racine.clone());
        e.cwd.clone_from(&self.cwd);
        e.env = self.env.clone();
        e.statut = self.statut;
        e.zones_signees = self.zones_signees.clone();
        e.grants = self.grants.clone();
        e.registre = self.registre.clone();
        e.jobs.barriere = self.jobs.barriere.clone();
        e
    }
    fn fermer(&mut self) {
        self.fermee = true;
        self.jobs.fermer();
        if let Some(ordonnanceur) = &self.ordonnanceur {
            ordonnanceur.fermer();
        }
    }

    pub fn detient(&self, classe: Classe) -> bool {
        self.grants.contains(&classe)
    }
    fn zone_signee(&self, resolu: &str) -> bool {
        self.zones_signees
            .iter()
            .any(|z| resolu.starts_with(z.as_str()))
    }
    fn resoudre_lecture(&self, chemin: &str) -> Result<String, Refus> {
        let resolu = normaliser_chemin(&self.cwd, chemin);
        if self.zone_signee(&resolu) || dans_racine(&self.racine, &resolu) {
            Ok(resolu)
        } else {
            Err(Refus::HorsPortee(resolu))
        }
    }
    fn resoudre_ecriture(&self, chemin: &str) -> Result<String, Refus> {
        let resolu = normaliser_chemin(&self.cwd, chemin);
        if self.zone_signee(&resolu) {
            return Err(Refus::ZoneSignee(resolu));
        }
        if dans_racine(&self.racine, &resolu) {
            Ok(resolu)
        } else {
            Err(Refus::HorsPortee(resolu))
        }
    }
}

fn dans_racine(racine: &str, resolu: &str) -> bool {
    let r = racine.trim_end_matches('/');
    resolu == r || resolu.starts_with(&format!("{r}/"))
}

// ---------------------------------------------------------------------------
// Chemins
// ---------------------------------------------------------------------------

fn normaliser_chemin(racine: &str, chemin: &str) -> String {
    let base = if chemin.starts_with('/') {
        chemin.to_string()
    } else {
        format!("{}/{}", racine.trim_end_matches('/'), chemin)
    };
    let mut parts: Vec<&str> = Vec::new();
    for piece in base.split('/') {
        match piece {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            autre => parts.push(autre),
        }
    }
    format!("/{}", parts.join("/"))
}

// ---------------------------------------------------------------------------
// Expansion des mots
// ---------------------------------------------------------------------------

fn expanse(mot: &Mot, etat: &EtatShell) -> String {
    fn variable(s: &mut String, etat: &EtatShell, nom: &str) {
        s.push_str(etat.env.get(nom).map(String::as_str).unwrap_or(""));
    }
    let mut s = String::new();
    for f in &mot.fragments {
        match f {
            Fragment::Litteral(t) | Fragment::Simple(t) => s.push_str(t),
            Fragment::Variable(n) => variable(&mut s, etat, n),
            Fragment::Special('?') => s.push_str(&etat.statut.to_string()),
            Fragment::Special('!') => s.push_str(
                &etat
                    .jobs
                    .dernier()
                    .map(|i| i.to_string())
                    .unwrap_or_default(),
            ),
            Fragment::Special(_) => {}
            Fragment::Double(ds) => {
                for d in ds {
                    match d {
                        FragmentDouble::Texte(t) => s.push_str(t),
                        FragmentDouble::Variable(n) => variable(&mut s, etat, n),
                        FragmentDouble::Special('?') => s.push_str(&etat.statut.to_string()),
                        FragmentDouble::Special('!') => s.push_str(
                            &etat
                                .jobs
                                .dernier()
                                .map(|i| i.to_string())
                                .unwrap_or_default(),
                        ),
                        FragmentDouble::Special(_) => {}
                    }
                }
            }
        }
    }
    s
}

fn nom_commande(c: &Commande, etat: &EtatShell) -> Option<String> {
    c.mots.first().map(|m| expanse(m, etat))
}

/// `None` désigne un programme hôte déclaré dont la classe dépend des arguments.
fn classe_sans_arguments(nom: &str, etat: &EtatShell) -> Result<Option<Classe>, Refus> {
    let classe = match nom {
        "echo" | "cat" | "grep" | "true" | "false" | "liberer" | "gate" | "kill" | "wait"
        | "cd" | "pwd" | "jobs" | "exit" | "head" | "tail" | "wc" | "sha256" | "sha256sum"
        | "sed" | "ls" => Classe::Lecture,
        "mv" | "cp" | "rm" | "patch" => Classe::EcritureEspace,
        autre if est_programme_declare(autre) => return Ok(None),
        filtre
            if etat
                .registre
                .as_ref()
                .is_some_and(|r| r.filtre_empaquete(filtre)) =>
        {
            Classe::Lecture
        }
        autre => return Err(Refus::Inconnu(autre.to_string())),
    };
    Ok(Some(classe))
}

fn mot_statique(mot: &Mot) -> bool {
    mot.fragments.iter().all(|fragment| match fragment {
        Fragment::Litteral(_) | Fragment::Simple(_) => true,
        Fragment::Double(parties) => parties
            .iter()
            .all(|partie| matches!(partie, FragmentDouble::Texte(_))),
        Fragment::Variable(_) | Fragment::Special(_) => false,
    })
}

/// Parcourt toute la ligne avant de lancer une commande ou un job. Les expansions,
/// droits liés aux arguments et chemins dépendent encore de l'état à l'exécution.
fn verifier_noms_statiques(ligne: &Ligne, etat: &EtatShell) -> Result<(), Refus> {
    for element in &ligne.elements {
        let and_or = &element.and_or;
        for pipeline in std::iter::once(&and_or.premier).chain(and_or.suites.iter().map(|(_, p)| p))
        {
            for commande in &pipeline.segments {
                if let Some(mot) = commande.mots.first().filter(|mot| mot_statique(mot)) {
                    classe_sans_arguments(&expanse(mot, etat), etat)?;
                }
            }
        }
    }
    Ok(())
}

fn classe_commande(c: &Commande, etat: &EtatShell) -> Result<Classe, Refus> {
    let mut classe = Classe::Lecture;
    if let Some(nom) = nom_commande(c, etat) {
        let base = match classe_sans_arguments(&nom, etat)? {
            Some(classe) => classe,
            None => {
                // Un programme HÔTE : sa classe vient de la table déclarée. Il n'est pas
                // exécutable par l'évaluateur (aucun processus) — le refus viendra de
                // `MoteurIndisponible(Natif)` à l'exécution, nommé, jamais d'un `Inconnu`.
                let commande = crate::classe::Commande {
                    programme: nom.clone(),
                    args: c.mots.iter().skip(1).map(|m| expanse(m, etat)).collect(),
                    cwd: Some(etat.cwd.clone()),
                    env: etat.env.clone(),
                };
                match crate::classe::classer(&commande) {
                    Some(classe) => classe,
                    None => return Err(Refus::Inconnu(nom)),
                }
            }
        };
        classe = classe.max(base);
    }
    for r in &c.redirections {
        if matches!(
            r.op,
            RedirOp::Ecrit | RedirOp::Ajout | RedirOp::ErrEcrit | RedirOp::ErrAjout
        ) {
            let cible = expanse(&r.cible, etat);
            let resolu = normaliser_chemin(&etat.cwd, &cible);
            classe = classe.max(classe_de_chemin(&etat.racine, &resolu));
        }
    }
    Ok(classe)
}

fn admettre(and_or: &AndOr, etat: &EtatShell) -> Result<Classe, Refus> {
    let mut effective = Classe::Lecture;
    let mut pipelines = vec![&and_or.premier];
    for (_, p) in &and_or.suites {
        pipelines.push(p);
    }
    for p in pipelines {
        for c in &p.segments {
            for r in &c.redirections {
                if matches!(
                    r.op,
                    RedirOp::Ecrit | RedirOp::Ajout | RedirOp::ErrEcrit | RedirOp::ErrAjout
                ) {
                    let cible = expanse(&r.cible, etat);
                    let resolu = normaliser_chemin(&etat.cwd, &cible);
                    if etat.zone_signee(&resolu) {
                        return Err(Refus::ZoneSignee(resolu));
                    }
                }
            }
            // Les mutations de fichiers portent leur cible dans un ARGUMENT, pas dans une
            // redirection : R1 se juge là aussi, AVANT l'octroi — sinon un refus de classe
            // masque le diagnostic de zone signée.
            if let Some(nom) = c.mots.first().map(|m| expanse(m, etat))
                && matches!(nom.as_str(), "mv" | "cp" | "rm")
            {
                let args: Vec<String> = c.mots.iter().skip(1).map(|m| expanse(m, etat)).collect();
                for (i, a) in args.iter().enumerate() {
                    // mv : la source aussi (la retirer d'une zone signée la détruirait).
                    let concerne = nom == "rm" || i == 1 || (nom == "mv" && i == 0);
                    if !concerne {
                        continue;
                    }
                    let resolu = normaliser_chemin(&etat.cwd, a);
                    if etat.zone_signee(&resolu) {
                        return Err(Refus::ZoneSignee(resolu));
                    }
                }
            }
            let classe = classe_commande(c, etat)?;
            if !classe.accordable() {
                return Err(Refus::NonAccordable(classe));
            }
            if !etat.detient(classe) {
                return Err(Refus::HorsPortee(format!(
                    "classe {} non octroyée",
                    classe.nom()
                )));
            }
            effective = effective.max(classe);
        }
    }
    Ok(effective)
}

// ---------------------------------------------------------------------------
// Redirections sous précondition
// ---------------------------------------------------------------------------

async fn ecrire_redirection(
    lieu: &dyn Lieu,
    chemin: &str,
    ajout: &[u8],
    append: bool,
) -> Result<(), Refus> {
    match lieu.stat(chemin).await? {
        None => lieu.ecrire(chemin, ajout, Precondition::IfNoneMatch).await,
        Some(_) => {
            let ancien = lieu.lire(chemin).await?;
            let pre = Precondition::IfMatch(lieu.etag(&ancien));
            let nouveau = if append {
                let mut v = ancien;
                v.extend_from_slice(ajout);
                v
            } else {
                ajout.to_vec()
            };
            lieu.ecrire(chemin, &nouveau, pre).await
        }
    }
}

// ---------------------------------------------------------------------------
// Exécution
// ---------------------------------------------------------------------------

/// Option `-n N` de `head`/`tail`, puis un fichier facultatif. Toute autre option est
/// refusée nommément : une option ignorée est un mensonge.
fn bornes_head_tail(args: &[String]) -> Result<(usize, Option<String>), Refus> {
    let mut n = 10usize;
    let mut fichier = None;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "-n" {
            let v = args.get(i + 1).ok_or(Refus::FormeHorsProfil {
                forme: "head/tail : -n attend un nombre",
            })?;
            n = v.parse().map_err(|_| Refus::FormeHorsProfil {
                forme: "head/tail : -n attend un nombre",
            })?;
            i += 2;
        } else if a.starts_with('-') && a != "-" {
            // `-n2` et `-2` (forme POSIX de `tail -2`) disent le même nombre.
            let nombre = a[1..].strip_prefix('n').unwrap_or(&a[1..]);
            if nombre.is_empty() || !nombre.chars().all(|c| c.is_ascii_digit()) {
                return Err(Refus::FormeHorsProfil {
                    forme: "head/tail : seule l'option -n (ou -N) est prise en charge",
                });
            }
            n = nombre.parse().map_err(|_| Refus::FormeHorsProfil {
                forme: "head/tail : -n attend un nombre",
            })?;
            i += 1;
        } else if fichier.is_none() {
            fichier = Some(a.clone());
            i += 1;
        } else {
            return Err(Refus::FormeHorsProfil {
                forme: "head/tail : un seul fichier",
            });
        }
    }
    Ok((n, fichier))
}

/// `wc` : une seule option parmi -l/-w/-c (défaut -l), puis un fichier facultatif.
fn mode_wc(args: &[String]) -> Result<(char, Option<String>), Refus> {
    let mut mode = 'l';
    let mut fichier = None;
    for a in args {
        if let Some(option) = a.strip_prefix('-') {
            if option.len() != 1 {
                return Err(Refus::FormeHorsProfil {
                    forme: "wc : une seule option parmi -l, -w, -c",
                });
            }
            mode = option.chars().next().unwrap_or('l');
        } else if fichier.is_none() {
            fichier = Some(a.clone());
        } else {
            return Err(Refus::FormeHorsProfil {
                forme: "wc : un seul fichier",
            });
        }
    }
    Ok((mode, fichier))
}

/// Un script `sed` littéral : `s<sep>motif<sep>remplacement<sep>[g]`. Pas d'expression
/// régulière, pas d'adresse, pas de `-i` : ce qui n'est pas porté est REFUSÉ et nommé.
fn lire_script_sed(script: &str) -> Result<(String, String, bool), Refus> {
    let reste = script.strip_prefix('s').ok_or(Refus::FormeHorsProfil {
        forme: "sed : un script doit commencer par s",
    })?;
    let mut c = reste.chars();
    let sep = c.next().ok_or(Refus::FormeHorsProfil {
        forme: "sed : séparateur absent",
    })?;
    let corps_txt = &reste[sep.len_utf8()..];
    // Le script se termine par le séparateur : on l'ôte, sinon le découpage rend un
    // troisième champ vide qui ferait passer tout script pour une forme non portée.
    let corps_txt = corps_txt.strip_suffix(sep).unwrap_or(corps_txt);
    let corps: Vec<&str> = corps_txt.split(sep).collect();
    match corps.as_slice() {
        [motif, remplacement] => Ok(((*motif).to_string(), (*remplacement).to_string(), false)),
        [motif, remplacement, "g"] => Ok(((*motif).to_string(), (*remplacement).to_string(), true)),
        _ => Err(Refus::FormeHorsProfil {
            forme: "sed : un seul s/motif/remplacement/[g], littéral",
        }),
    }
}

/// Lignes d'un tampon : `lines()` écarte déjà le saut final, donc un fichier qui finit
/// par un NL n'ajoute pas de ligne vide (même découpage que `grep` et `cat`).
fn decouper_lignes(data: &[u8]) -> Vec<String> {
    std::str::from_utf8(data)
        .unwrap_or("")
        .lines()
        .map(|l| l.to_string())
        .collect()
}

fn correspond(ligne: &str, motif: &str) -> bool {
    let (debut, reste) = match motif.strip_prefix('^') {
        Some(r) => (true, r),
        None => (false, motif),
    };
    let (fin, coeur) = match reste.strip_suffix('$') {
        Some(r) => (true, r),
        None => (false, reste),
    };
    match (debut, fin) {
        (true, true) => ligne == coeur,
        (true, false) => ligne.starts_with(coeur),
        (false, true) => ligne.ends_with(coeur),
        (false, false) => ligne.contains(coeur),
    }
}

fn appliquer_affectations(c: &Commande, etat: &mut EtatShell) -> Vec<(String, Option<String>)> {
    let persistantes = c.mots.is_empty();
    let mut sauve = Vec::new();
    for aff in &c.affectations {
        let valeur = expanse(&aff.valeur, etat);
        if !persistantes {
            sauve.push((aff.nom.clone(), etat.env.get(&aff.nom).cloned()));
        }
        etat.env.insert(aff.nom.clone(), valeur);
    }
    sauve
}

async fn attendre_job(id: u32, lieu: &dyn Lieu, etat: &mut EtatShell) -> Result<i32, Refus> {
    if let Some(ordonnanceur) = etat.ordonnanceur.as_ref() {
        return ordonnanceur.attendre(id).await;
    }

    // Le contrôle de classe et l'état terminal priment sur la reprise du travail.
    let statut = etat.jobs.attendre(id, &etat.grants)?;
    if statut != 124 {
        return Ok(statut);
    }
    let Some(mut travail) = etat.jobs.prendre_travail(id) else {
        return Ok(statut);
    };
    match Box::pin(travail.avancer(lieu, etat)).await? {
        Blocage::Fini { statut } => {
            etat.jobs.terminer(id, statut);
            Ok(statut)
        }
        Blocage::Attente => {
            etat.jobs.reposer_travail(id, travail);
            Ok(124)
        }
    }
}

async fn executer_simple(
    c: &Commande,
    stdin: &[u8],
    lieu: &dyn Lieu,
    etat: &mut EtatShell,
) -> Result<(i32, Vec<u8>, Vec<u8>), Refus> {
    let sorties = c
        .redirections
        .iter()
        .filter(|r| matches!(r.op, RedirOp::Ecrit | RedirOp::Ajout))
        .count();
    if sorties > 1 {
        return Err(Refus::HorsPortee(
            "plus d'une redirection de sortie : ambigu".to_string(),
        ));
    }

    let sauve = appliquer_affectations(c, etat);
    let resultat: Result<(i32, Vec<u8>, Vec<u8>), Refus> = async {
        let nom = nom_commande(c, etat).unwrap_or_default();
        let args: Vec<String> = c.mots.iter().skip(1).map(|m| expanse(m, etat)).collect();
        let empaquete = etat
            .registre
            .as_ref()
            .is_some_and(|r| r.filtre_empaquete(&nom));
        let cat_empaquete = empaquete && nom == "cat";
        let fichier_cat = if cat_empaquete {
            match args.as_slice() {
                [] => None,
                [argument] if argument == "-" => None,
                [chemin] if !chemin.is_empty() && !chemin.starts_with('-') => Some(chemin),
                _ => {
                    return Err(Refus::FormeHorsProfil {
                        forme: "cat empaqueté : stdin, -, ou un fichier sans option",
                    });
                }
            }
        } else {
            None
        };
        let mut entree = stdin.to_vec();
        for r in &c.redirections {
            if matches!(r.op, RedirOp::Lit) {
                let cible = etat.resoudre_lecture(&expanse(&r.cible, etat))?;
                entree = lieu.lire(&cible).await?;
            }
        }
        if let Some(chemin) = fichier_cat {
            let cible = etat.resoudre_lecture(chemin)?;
            entree = lieu.lire(&cible).await?;
        }
        if nom == "patch" {
            let chemin = match args.as_slice() {
                [c] => c.clone(),
                _ => {
                    return Err(Refus::FormeHorsProfil {
                        forme: "patch : un seul chemin",
                    });
                }
            };
            // L'écriture se résout AVANT la lecture : la cible d'écriture (zone signée,
            // portée) se juge avant de lire, exactement comme une redirection.
            let resolu = etat.resoudre_ecriture(&chemin)?;
            let original = match lieu.stat(&resolu).await? {
                Some(_) => lieu.lire(&resolu).await?,
                None => return Err(Refus::HorsPortee(format!("{resolu} absent du lieu"))),
            };
            let registre = match etat.registre.as_ref() {
                Some(r) => r,
                None => {
                    return Err(Refus::FormeHorsProfil {
                        forme: "patch : aucun appliqueur de diff enregistré",
                    });
                }
            };
            let (statut, stdout, stderr, trace_fuel, moteur_seg) =
                match registre.transformer_fichier("patch", &entree, &original) {
                    SortieRegistre::Execute {
                        statut: 0,
                        stdout: nouveau,
                        fuel,
                        ..
                    } => {
                        // Seul un code 0 écrit, sous IfMatch de l'etag des octets LUS.
                        let etag = lieu.etag(&original);
                        lieu.ecrire(&resolu, &nouveau, Precondition::IfMatch(etag)).await?;
                        (
                            0,
                            Vec::new(),
                            Vec::new(),
                            Some(fuel),
                            MoteurSegment::Registre(Moteur::Wasm),
                        )
                    }
                    SortieRegistre::Execute {
                        statut: 1,
                        fuel,
                        ..
                    } => (
                        // Contexte absent : statut 1 ORDINAIRE, pas une panne, aucune écriture.
                        1,
                        Vec::new(),
                        b"patch : contexte absent\n".to_vec(),
                        Some(fuel),
                        MoteurSegment::Registre(Moteur::Wasm),
                    ),
                    SortieRegistre::Execute { .. } => {
                        return Err(Refus::FormeHorsProfil {
                            forme: "patch : diff refusé (invalide, création/suppression/renommage, ou plusieurs fichiers)",
                        });
                    }
                    SortieRegistre::Echec(refus) => return Err(refus),
                    SortieRegistre::NonPrisEnCharge => {
                        return Err(Refus::FormeHorsProfil {
                            forme: "patch : aucun appliqueur de diff enregistré",
                        });
                    }
                };
            etat.trace.push(SegmentTrace {
                nom: nom.clone(),
                moteur: moteur_seg,
                statut,
                fuel: trace_fuel,
            });
            return Ok((statut, stdout, stderr));
        }
        let args_registre = if cat_empaquete {
            &[][..]
        } else {
            args.as_slice()
        };
        let registre_resultat = match etat.registre.as_ref() {
            Some(r) => r.executer(&nom, args_registre, &entree),
            None => SortieRegistre::NonPrisEnCharge,
        };
        let (statut, mut stdout, mut stderr, trace_fuel, moteur_seg) = match registre_resultat {
            SortieRegistre::Execute {
                statut,
                stdout,
                stderr,
                fuel,
                moteur,
            } => (
                statut,
                stdout,
                stderr,
                Some(fuel),
                MoteurSegment::Registre(moteur),
            ),
            SortieRegistre::Echec(refus) => return Err(refus),
            SortieRegistre::NonPrisEnCharge if empaquete => {
                return Err(Refus::FormeHorsProfil {
                    forme: "filtre empaqueté indisponible",
                });
            }
            SortieRegistre::NonPrisEnCharge => {
                let (s, o, e) = match nom.as_str() {
                    "" => (0, Vec::new(), Vec::new()),
                    "echo" => {
                        let mut o = args.join(" ").into_bytes();
                        o.push(b'\n');
                        (0, o, Vec::new())
                    }
                    "true" => (0, Vec::new(), Vec::new()),
                    "false" => (1, Vec::new(), Vec::new()),
                    "cd" => {
                        let cible = match args.as_slice() {
                            [] => etat.racine.clone(),
                            [dossier] if !dossier.is_empty() => {
                                normaliser_chemin(&etat.cwd, dossier)
                            }
                            _ => {
                                return Err(Refus::FormeHorsProfil {
                                    forme: "cd : zéro ou un dossier non vide",
                                });
                            }
                        };
                        if !dans_racine(&etat.racine, &cible) {
                            return Err(Refus::HorsPortee(cible));
                        }
                        if cible != etat.racine && !lieu.dossier(&cible).await? {
                            (
                                1,
                                Vec::new(),
                                format!("cd : dossier absent : {cible}\n").into_bytes(),
                            )
                        } else {
                            etat.cwd = cible;
                            (0, Vec::new(), Vec::new())
                        }
                    }
                    "pwd" => {
                        if !args.is_empty() {
                            return Err(Refus::FormeHorsProfil {
                                forme: "pwd : aucun argument",
                            });
                        }
                        (0, format!("{}\n", etat.cwd).into_bytes(), Vec::new())
                    }
                    "jobs" => {
                        if !args.is_empty() {
                            return Err(Refus::FormeHorsProfil {
                                forme: "jobs : aucun argument",
                            });
                        }
                        let jobs = etat
                            .ordonnanceur
                            .as_ref()
                            .map_or_else(|| etat.jobs.lister(), |ord| ord.lister());
                        let mut out = String::new();
                        for (id, job) in jobs {
                            use std::fmt::Write;
                            match job {
                                EtatJob::EnCours => writeln!(out, "{id} en_cours"),
                                EtatJob::Termine { statut } => {
                                    writeln!(out, "{id} termine {statut}")
                                }
                                EtatJob::Interrompu { motif } => {
                                    writeln!(out, "{id} interrompu {motif}")
                                }
                            }
                            .expect("écriture dans String");
                        }
                        (0, out.into_bytes(), Vec::new())
                    }
                    "exit" => {
                        let code = match args.as_slice() {
                            [] => etat.statut,
                            [code] => code.parse::<u8>().map(i32::from).map_err(|_| {
                                Refus::FormeHorsProfil {
                                    forme: "exit : statut entier de 0 à 255",
                                }
                            })?,
                            _ => {
                                return Err(Refus::FormeHorsProfil {
                                    forme: "exit : zéro ou un statut",
                                });
                            }
                        };
                        etat.fermer();
                        (code, Vec::new(), Vec::new())
                    }
                    "liberer" => {
                        etat.jobs.liberer();
                        (0, Vec::new(), Vec::new())
                    }
                    "gate" => {
                        etat.jobs.demarrer_gate(Classe::Lecture);
                        (0, Vec::new(), Vec::new())
                    }
                    "kill" if etat.ordonnanceur.is_some() => {
                        let ord = etat.ordonnanceur.clone().unwrap();
                        match args.first().and_then(|a| a.parse::<u32>().ok()) {
                            Some(id) => match ord.annuler(id) {
                                Ok(()) => (0, Vec::new(), Vec::new()),
                                Err(_) => (1, Vec::new(), b"job inconnu".to_vec()),
                            },
                            None => (1, Vec::new(), b"kill : id de job attendu".to_vec()),
                        }
                    }
                    "kill" => {
                        if let Some(id) = args.first().and_then(|a| a.parse::<u32>().ok()) {
                            match etat.jobs.annuler(id, "stop") {
                                Ok(()) => (0, Vec::new(), Vec::new()),
                                Err(_) => (1, Vec::new(), b"job inconnu".to_vec()),
                            }
                        } else {
                            (1, Vec::new(), b"kill : id de job attendu".to_vec())
                        }
                    }
                    "wait" => match args.as_slice() {
                        [] => (2, Vec::new(), b"wait : identifiant de job requis".to_vec()),
                        [arg] => match arg.parse::<u32>() {
                            Ok(id) => (attendre_job(id, lieu, etat).await?, Vec::new(), Vec::new()),
                            Err(_) => (
                                2,
                                Vec::new(),
                                b"wait : identifiant de job invalide".to_vec(),
                            ),
                        },
                        _ => (
                            2,
                            Vec::new(),
                            b"wait : un seul identifiant de job est pris en charge".to_vec(),
                        ),
                    },
                    "ls" => {
                        let cible = match args.as_slice() {
                            [] => etat.cwd.clone(),
                            [d] => etat.resoudre_lecture(d)?,
                            _ => {
                                return Err(Refus::FormeHorsProfil {
                                    forme: "ls : zéro ou un chemin",
                                });
                            }
                        };
                        let prefixe = format!("{}/", cible.trim_end_matches('/'));
                        let mut noms: Vec<String> = lieu
                            .lister(&cible)
                            .await?
                            .into_iter()
                            .filter_map(|(chemin, _)| {
                                let relatif = chemin.strip_prefix(&prefixe)?;
                                // Pas récursif : seul le premier niveau est listé.
                                (!relatif.contains('/')).then(|| relatif.to_string())
                            })
                            .collect();
                        noms.sort();
                        let mut out = String::new();
                        for nom in noms {
                            out.push_str(&nom);
                            out.push('\n');
                        }
                        (0, out.into_bytes(), Vec::new())
                    }
                    "head" | "tail" => {
                        let (n, fichier) = bornes_head_tail(&args)?;
                        let data = if let Some(f) = fichier {
                            let cible = etat.resoudre_lecture(&f)?;
                            lieu.lire(&cible).await?
                        } else {
                            entree.clone()
                        };
                        let lignes = decouper_lignes(&data);
                        let gardees = if nom == "head" {
                            lignes.iter().take(n).cloned().collect::<Vec<_>>()
                        } else {
                            let debut = lignes.len().saturating_sub(n);
                            lignes[debut..].to_vec()
                        };
                        let mut out = Vec::new();
                        for l in gardees {
                            out.extend_from_slice(l.as_bytes());
                            out.push(b'\n');
                        }
                        (0, out, Vec::new())
                    }
                    "wc" => {
                        let (mode, fichier) = mode_wc(&args)?;
                        let data = if let Some(f) = fichier {
                            let cible = etat.resoudre_lecture(&f)?;
                            lieu.lire(&cible).await?
                        } else {
                            entree.clone()
                        };
                        let compte = match mode {
                            'l' => data.iter().filter(|&&b| b == b'\n').count(),
                            'c' => data.len(),
                            'w' => decouper_lignes(&data)
                                .iter()
                                .map(|l| l.split_whitespace().count())
                                .sum(),
                            autre => {
                                return Err(Refus::FormeHorsProfil {
                                    forme: match autre {
                                        'h' => "wc : seule l'option -l/-w/-c est prise en charge",
                                        _ => "wc : option non prise en charge",
                                    },
                                });
                            }
                        };
                        (0, format!("{compte}\n").into_bytes(), Vec::new())
                    }
                    "sha256" | "sha256sum" => {
                        let (data, nomme) = match args.as_slice() {
                            [] => (entree.clone(), "-".to_string()),
                            [f] => {
                                let cible = etat.resoudre_lecture(f)?;
                                (lieu.lire(&cible).await?, f.clone())
                            }
                            _ => {
                                return Err(Refus::FormeHorsProfil {
                                    forme: "sha256sum : zéro ou un fichier",
                                });
                            }
                        };
                        // L'empreinte est celle du LIEU (sha256 de this-vfs en production) :
                        // le shell ne réimplémente pas la primitive.
                        let somme = lieu.etag(&data);
                        (0, format!("{somme}  {nomme}\n").into_bytes(), Vec::new())
                    }
                    "sed" => {
                        if args.iter().any(|a| a.starts_with('-')) {
                            return Err(Refus::FormeHorsProfil {
                                forme: "sed : aucune option (-i compris) — édition en place hors L1",
                            });
                        }
                        let script = match args.as_slice() {
                            [script] => script.clone(),
                            [] | [_, _, ..] => {
                                return Err(Refus::FormeHorsProfil {
                                    forme: "sed : un seul script s/motif/remplacement/[g]",
                                });
                            }
                        };
                        let (motif, remplacement, global) = lire_script_sed(&script)?;
                        let mut out = String::new();
                        for ligne in std::str::from_utf8(&entree).unwrap_or("").lines() {
                            if global {
                                out.push_str(&ligne.replace(&motif, &remplacement));
                            } else {
                                out.push_str(&ligne.replacen(&motif, &remplacement, 1));
                            }
                            out.push('\n');
                        }
                        (0, out.into_bytes(), Vec::new())
                    }
                    "cp" | "mv" => {
                        let (src, dst) = match args.as_slice() {
                            [s, d] => (s.clone(), d.clone()),
                            _ => {
                                return Err(Refus::FormeHorsProfil {
                                    forme: "cp/mv : une source et une destination",
                                });
                            }
                        };
                        let source = etat.resoudre_lecture(&src)?;
                        if nom == "mv" && etat.zone_signee(&source) {
                            // Retirer un artefact signé de sa zone le détruirait : R1.
                            return Err(Refus::ZoneSignee(source));
                        }
                        let dest = etat.resoudre_ecriture(&dst)?;
                        let data = lieu.lire(&source).await?;
                        // La destination est créée exclusivement : écraser est une perte
                        // silencieuse, donc refusée (Concurrence), comme une redirection.
                        lieu.ecrire(&dest, &data, Precondition::IfNoneMatch)
                            .await?;
                        if nom == "mv" {
                            // mv = cp + rm, non atomique : la copie précède la suppression,
                            // donc un échec ne perd rien (au pire un doublon).
                            let etag = lieu.etag(&data);
                            lieu.supprimer(&source, Precondition::IfMatch(etag)).await?;
                        }
                        (0, Vec::new(), Vec::new())
                    }
                    "rm" => {
                        let cible = match args.as_slice() {
                            [c] => c.clone(),
                            _ => {
                                return Err(Refus::FormeHorsProfil {
                                    forme: "rm : un seul chemin (pas d'option, pas de dossier)",
                                });
                            }
                        };
                        let resolu = etat.resoudre_ecriture(&cible)?;
                        let meta = lieu.stat(&resolu).await?;
                        let etag = match meta {
                            Some(meta) => meta.etag,
                            None => {
                                return Err(Refus::HorsPortee(format!("{resolu} absent du lieu")));
                            }
                        };
                        lieu.supprimer(&resolu, Precondition::IfMatch(etag)).await?;
                        (0, Vec::new(), Vec::new())
                    }
                    "mkdir" => {
                        return Err(Refus::FormeHorsProfil {
                            forme: "mkdir : le VFS à répertoires implicites crée le dossier \
                                     avec le premier fichier — pas de dossier vide",
                        });
                    }
                    "cat" => {
                        let data = if let Some(p) = args.first() {
                            let cible = etat.resoudre_lecture(p)?;
                            lieu.lire(&cible).await?
                        } else {
                            entree.clone()
                        };
                        (0, data, Vec::new())
                    }
                    "grep" => {
                        if args.len() != 1 {
                            return Err(Refus::FormeHorsProfil {
                                forme: "grep : exactement un motif (aucun argument de plus)",
                            });
                        }
                        let motif = args[0].clone();
                        let mut out = Vec::new();
                        let mut trouve = false;
                        for ligne in entree.split(|&b| b == b'\n') {
                            let ligne = std::str::from_utf8(ligne).unwrap_or("");
                            if !ligne.is_empty() && correspond(ligne, &motif) {
                                out.extend_from_slice(ligne.as_bytes());
                                out.push(b'\n');
                                trouve = true;
                            }
                        }
                        (if trouve { 0 } else { 1 }, out, Vec::new())
                    }
                    autre if est_programme_declare(autre) => {
                        // Déclaré HÔTE, mais aucun moteur ne l'a pris : sur cet hôte il n'y
                        // a pas de processus. Le refus est nommé, jamais un `Inconnu`.
                        return Err(Refus::MoteurIndisponible(Moteur::Natif));
                    }
                    autre => return Err(Refus::Inconnu(autre.to_string())),
                };
                (s, o, e, None, MoteurSegment::Evaluateur)
            }
        };
        etat.trace.push(SegmentTrace {
            nom: nom.clone(),
            moteur: moteur_seg,
            statut,
            fuel: trace_fuel,
        });

        if statut == 0 {
            for r in &c.redirections {
                match r.op {
                    RedirOp::Ecrit => {
                        let cible = etat.resoudre_ecriture(&expanse(&r.cible, etat))?;
                        ecrire_redirection(lieu, &cible, &stdout, false).await?;
                    }
                    RedirOp::Ajout => {
                        let cible = etat.resoudre_ecriture(&expanse(&r.cible, etat))?;
                        ecrire_redirection(lieu, &cible, &stdout, true).await?;
                    }
                    RedirOp::ErrEcrit => {
                        let cible = etat.resoudre_ecriture(&expanse(&r.cible, etat))?;
                        ecrire_redirection(lieu, &cible, &stderr, false).await?;
                    }
                    RedirOp::ErrAjout => {
                        let cible = etat.resoudre_ecriture(&expanse(&r.cible, etat))?;
                        ecrire_redirection(lieu, &cible, &stderr, true).await?;
                    }
                    RedirOp::Lit => {}
                }
            }
            if c.redirections
                .iter()
                .any(|r| matches!(r.op, RedirOp::Ecrit | RedirOp::Ajout))
            {
                stdout = Vec::new();
            }
            if c.redirections
                .iter()
                .any(|r| matches!(r.op, RedirOp::ErrEcrit | RedirOp::ErrAjout))
            {
                stderr = Vec::new();
            }
        }
        Ok((statut, stdout, stderr))
    }
    .await;

    for (nom, ancien) in sauve.into_iter().rev() {
        match ancien {
            Some(v) => {
                etat.env.insert(nom, v);
            }
            None => {
                etat.env.remove(&nom);
            }
        }
    }
    resultat
}

async fn executer_pipeline(
    p: &Pipeline,
    stdin: &[u8],
    lieu: &dyn Lieu,
    etat: &mut EtatShell,
) -> Result<(i32, Vec<u8>, Vec<u8>), Refus> {
    let mut courant = stdin.to_vec();
    let mut statut = 0;
    let mut stderr = Vec::new();
    for c in &p.segments {
        let (s, out, err) = executer_simple(c, &courant, lieu, etat).await?;
        statut = s;
        courant = out;
        stderr.extend_from_slice(&err);
        etat.statut = statut;
        if etat.fermee {
            break;
        }
    }
    Ok((statut, courant, stderr))
}

async fn executer_and_or(
    and_or: &AndOr,
    stdin: &[u8],
    lieu: &dyn Lieu,
    etat: &mut EtatShell,
) -> Result<(i32, Vec<u8>, Vec<u8>), Refus> {
    let (mut s, mut out, mut err) = executer_pipeline(&and_or.premier, stdin, lieu, etat).await?;
    etat.statut = s;
    for (logique, pipeline) in &and_or.suites {
        if etat.fermee {
            break;
        }
        let doit_executer = match logique {
            Logique::Et => s == 0,
            Logique::Ou => s != 0,
        };
        if doit_executer {
            let (s2, out2, err2) = executer_pipeline(pipeline, stdin, lieu, etat).await?;
            s = s2;
            out.extend_from_slice(&out2);
            err.extend_from_slice(&err2);
            etat.statut = s;
        }
    }
    Ok((s, out, err))
}

fn est_gate_unique(and_or: &AndOr, etat: &EtatShell) -> bool {
    and_or.suites.is_empty()
        && and_or.premier.segments.len() == 1
        && nom_commande(&and_or.premier.segments[0], etat).as_deref() == Some("gate")
}

/// Point d'entrée de PRODUCTION : évalue une ligne sur un lieu asynchrone (le vrai VFS).
pub async fn evaluer_ligne_async(
    ligne: &Ligne,
    lieu: &dyn Lieu,
    etat: &mut EtatShell,
) -> Result<Sortie, Refus> {
    if etat.fermee {
        return Err(Refus::HorsPortee(
            "session shell fermée par exit".to_string(),
        ));
    }
    let mut statut = etat.statut;
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    if etat.trace.is_empty() {
        // la trace couvre cette ligne
    }
    etat.trace.clear();
    verifier_noms_statiques(ligne, etat)?;
    let mut classe = Classe::Lecture;
    for element in &ligne.elements {
        let and_or = &element.and_or;
        let classe_element = admettre(and_or, etat)?;
        classe = classe.max(classe_element);
        if element.fond {
            if let Some(ord) = etat.ordonnanceur.clone() {
                // Soumis DÈS la rencontre de `&` : le job tourne avant la suite de la ligne.
                let id = ord.soumettre(
                    Travail::nouveau(and_or.clone()),
                    etat.instantane(),
                    classe_element,
                )?;
                etat.jobs.noter_dernier(id);
            } else if est_gate_unique(and_or, etat) {
                etat.jobs.demarrer_gate(classe_element);
            } else {
                etat.jobs.demarrer_travail(and_or.clone(), classe_element);
            }
            statut = 0;
        } else {
            let (s, out, err) = executer_and_or(and_or, &[], lieu, etat).await?;
            statut = s;
            stdout.extend_from_slice(&out);
            stderr.extend_from_slice(&err);
        }
        etat.statut = statut;
        if etat.fermee {
            break;
        }
    }
    Ok(Sortie {
        statut,
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        tronque: false,
        ms: 0,
        classe,
        moteur: Moteur::Wasm,
    })
}

/// Exécute une future jusqu'au bout sur le fil courant (Waker no-op). Réservé aux lieux
/// dont les futures se résolvent immédiatement (mémoire, tests) — JAMAIS le vrai VFS.
fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = std::pin::pin!(fut);
    let waker = std::task::Waker::noop();
    let mut cx = Context::from_waker(waker);
    loop {
        if let Poll::Ready(v) = fut.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// Wrapper SYNCHRONE (tests + lieux mémoire). La production utilise [`evaluer_ligne_async`].
pub fn evaluer_ligne(
    ligne: &Ligne,
    lieu: &dyn Lieu,
    etat: &mut EtatShell,
) -> Result<Sortie, Refus> {
    block_on(evaluer_ligne_async(ligne, lieu, etat))
}

// ---------------------------------------------------------------------------
// Banc instrumenté (tests)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::syntax::analyser;

    fn eval(texte: &str, lieu: &dyn Lieu, etat: &mut EtatShell) -> Result<Sortie, Refus> {
        evaluer_ligne(&analyser(texte).expect("ligne valide"), lieu, etat)
    }

    #[test]
    fn un_nom_inconnu_litteral_refuse_avant_tout_effet() {
        for ligne in [
            "echo x > /work/premature ; mot_inconnu",
            "echo x > /work/premature ; false && mot_inconnu",
            r#"echo x > /work/premature ; echo y | 'mot_'"inconnu""#,
            "gate & mot_inconnu",
        ] {
            let lieu = LieuMemoire::nouveau();
            let mut etat = EtatShell::nouveau("/work");
            let resultat = eval(ligne, &lieu, &mut etat);
            assert!(
                matches!(resultat, Err(Refus::Inconnu(nom)) if nom == "mot_inconnu"),
                "{ligne}"
            );
            assert_eq!(lieu.contenu("/work/premature"), None, "{ligne}");
            assert!(etat.jobs.lister().is_empty(), "{ligne}");
            assert!(etat.trace.is_empty(), "{ligne}");
        }
    }

    #[test]
    fn les_mots_variables_et_les_chemins_restent_resolus_apres_cd() {
        let lieu = LieuMemoire::nouveau();
        lieu.poser("/work/sous-dossier/entree", b"fixture\n");
        let mut etat = EtatShell::nouveau("/work");
        let sortie = eval(
            r#"programme=cat; fichier=entree; cible=sortie; cd sous-dossier; "$programme" "$fichier" > "$cible""#,
            &lieu,
            &mut etat,
        ).unwrap();
        assert_eq!(sortie.statut, 0);
        assert_eq!(
            lieu.contenu("/work/sous-dossier/sortie"),
            Some(b"fixture\n".to_vec())
        );
        assert_eq!(lieu.contenu("/work/sortie"), None);
    }

    #[test]
    fn les_affectations_changent_la_session() {
        let lieu = LieuMemoire::nouveau();
        let mut etat = EtatShell::nouveau("/work");
        let s = eval("name=bonjour; echo \"$name\"", &lieu, &mut etat).unwrap();
        assert_eq!(s.stdout, "bonjour\n");
    }

    #[test]
    fn affectations_repetees_de_prefixe_restaurent_la_variable_initiale() {
        let lieu = LieuMemoire::nouveau();
        let mut etat = EtatShell::nouveau("/work");
        let sortie = eval(
            r#"x=initial; x=one x=two true; echo "$x""#,
            &lieu,
            &mut etat,
        )
        .unwrap();
        assert_eq!(sortie.stdout, "initial\n");
        assert_eq!(etat.env.get("x").map(String::as_str), Some("initial"));
    }

    #[test]
    fn pipeline_conserve_stderr_des_segments_precedents() {
        let lieu = LieuMemoire::nouveau();
        let mut etat = EtatShell::nouveau("/work");
        let sortie = eval("kill invalide | cat", &lieu, &mut etat).unwrap();
        assert_eq!(sortie.statut, 0);
        assert!(sortie.stderr.contains("id de job attendu"));
    }

    #[test]
    fn les_sorties_des_commandes_se_cumulent() {
        let lieu = LieuMemoire::nouveau();
        let mut etat = EtatShell::nouveau("/work");
        let s = eval("echo a; echo b", &lieu, &mut etat).unwrap();
        assert_eq!(s.stdout, "a\nb\n");
    }

    #[test]
    fn branches_conditionnelles_cumulent() {
        let lieu = LieuMemoire::nouveau();
        let mut etat = EtatShell::nouveau("/work");
        let s = eval("echo a && echo b", &lieu, &mut etat).unwrap();
        assert_eq!(s.stdout, "a\nb\n");
    }

    #[test]
    fn redirection_entree_est_une_lecture() {
        let lieu = LieuMemoire::nouveau();
        lieu.poser("/work/a", b"entree\n");
        let mut etat = EtatShell::nouveau("/work");
        etat.grants = vec![Classe::Lecture];
        let s = eval("cat < /work/a", &lieu, &mut etat).unwrap();
        assert_eq!(s.stdout, "entree\n");
        assert_eq!(s.classe, Classe::Lecture);
    }

    #[test]
    fn echec_restaure_affectation_de_prefixe() {
        let lieu = LieuMemoire::nouveau();
        let mut etat = EtatShell::nouveau("/work");
        etat.env.insert("mode".into(), "normal".into());
        assert!(eval("mode=provisoire cat /other/a", &lieu, &mut etat).is_err());
        assert_eq!(etat.env.get("mode").map(String::as_str), Some("normal"));
    }

    #[test]
    fn wait_et_annulation_sont_accessibles_par_la_ligne() {
        let lieu = LieuMemoire::nouveau();
        let mut etat = EtatShell::nouveau("/work");
        let s = eval(
            "gate & pid=$!; kill \"$pid\"; wait \"$pid\"",
            &lieu,
            &mut etat,
        )
        .unwrap();
        assert_eq!(s.statut, 137);
    }

    #[test]
    fn wait_n_execute_pas_un_job_prive_de_son_octroi() {
        let lieu = LieuMemoire::nouveau();
        let mut etat = EtatShell::nouveau("/work");
        eval("echo exemple >> sortie &", &lieu, &mut etat).unwrap();
        etat.grants = vec![Classe::Lecture];

        let sortie = eval(r#"wait "$!""#, &lieu, &mut etat).unwrap();
        assert_eq!(sortie.statut, 137);
        assert!(lieu.contenu("/work/sortie").is_none());
        etat.grants.push(Classe::EcritureEspace);
        assert_eq!(eval(r#"wait "$!""#, &lieu, &mut etat).unwrap().statut, 137);
        assert!(lieu.contenu("/work/sortie").is_none());
    }

    #[test]
    fn liste_asynchrone_attend_la_barriere() {
        let lieu = LieuMemoire::nouveau();
        let mut etat = EtatShell::nouveau("/work");
        eval("gate && echo x > /work/bg &", &lieu, &mut etat).unwrap();
        assert!(lieu.contenu("/work/bg").is_none());
        eval("liberer; wait \"$!\"", &lieu, &mut etat).unwrap();
        assert_eq!(lieu.contenu("/work/bg").as_deref(), Some(b"x\n".as_slice()));
    }

    #[test]
    fn echec_ne_modifie_pas_la_cible_transactionnelle() {
        let lieu = LieuMemoire::nouveau();
        lieu.poser("/work/a", b"ancien");
        let mut etat = EtatShell::nouveau("/work");
        let s = eval("false > /work/a", &lieu, &mut etat).unwrap();
        assert_eq!(s.statut, 1);
        assert_eq!(
            lieu.contenu("/work/a").as_deref(),
            Some(b"ancien".as_slice())
        );
    }

    #[test]
    fn la_ligne_annonce_sa_classe_ecriture() {
        let lieu = LieuMemoire::nouveau();
        let mut etat = EtatShell::nouveau("/work");
        let s = eval("echo a > /work/a", &lieu, &mut etat).unwrap();
        assert_eq!(s.classe, Classe::EcritureEspace);
    }

    #[test]
    fn p1_pipe_sur_deux_lignes_vfs() {
        let lieu = LieuMemoire::nouveau();
        lieu.poser("/work/entree", b"b\nbonjour\n");
        let mut etat = EtatShell::nouveau("/work");
        let s = eval("cat /work/entree | grep '^b$'", &lieu, &mut etat).unwrap();
        assert_eq!(s.statut, 0);
        assert_eq!(s.stdout, "b\n");
        assert_eq!(s.moteur, Moteur::Wasm);
    }

    #[test]
    fn filtre_empaquete_cat_lit_le_lieu_et_ne_retombe_pas_sur_le_builtin() {
        struct Filtres;
        impl Registre for Filtres {
            fn filtre_empaquete(&self, nom: &str) -> bool {
                matches!(nom, "cat" | "head" | "filtre_temoin")
            }

            fn executer(&self, nom: &str, args: &[String], stdin: &[u8]) -> SortieRegistre {
                match nom {
                    "cat" => {
                        assert!(args.is_empty());
                        assert_eq!(stdin, b"fixture\n");
                        // Un registre qui annonce cat mais ne le fournit pas doit faire échouer
                        // l'appel. Le cat de l'évaluateur aurait réussi sur ces mêmes octets.
                        SortieRegistre::NonPrisEnCharge
                    }
                    "filtre_temoin" => SortieRegistre::Execute {
                        statut: 0,
                        stdout: stdin.to_vec(),
                        stderr: Vec::new(),
                        fuel: 1,
                        moteur: Moteur::Wasm,
                    },
                    _ => SortieRegistre::NonPrisEnCharge,
                }
            }
        }

        let lieu = LieuMemoire::nouveau();
        lieu.poser("/work/entree", b"fixture\n");
        let mut etat = EtatShell::nouveau("/work");
        let builtin = eval("head < entree", &lieu, &mut etat).unwrap();
        assert_eq!(builtin.stdout, "fixture\n");
        assert_eq!(etat.trace[0].moteur, MoteurSegment::Evaluateur);
        assert!(matches!(
            eval("filtre_temoin < entree", &lieu, &mut etat),
            Err(Refus::Inconnu(_))
        ));
        etat.registre = Some(Arc::new(Filtres));
        let resultat = eval("filtre_temoin < entree", &lieu, &mut etat).unwrap();
        assert_eq!(resultat.stdout, "fixture\n");
        assert_eq!(etat.trace[0].moteur, MoteurSegment::Registre(Moteur::Wasm));
        assert!(matches!(
            eval("head < entree", &lieu, &mut etat),
            Err(Refus::FormeHorsProfil {
                forme: "filtre empaqueté indisponible"
            })
        ));
        assert!(matches!(
            eval("cat entree", &lieu, &mut etat),
            Err(Refus::FormeHorsProfil {
                forme: "filtre empaqueté indisponible"
            })
        ));
        assert!(matches!(
            eval("cat /autre/entree", &lieu, &mut etat),
            Err(Refus::HorsPortee(_))
        ));
    }

    #[test]
    fn p2_append_conserve_le_contenu_et_change_l_etag() {
        let lieu = LieuMemoire::nouveau();
        lieu.poser("/work/note.txt", b"ligne1\n");
        let avant = block_on(lieu.stat("/work/note.txt")).unwrap().unwrap().etag;
        let mut etat = EtatShell::nouveau("/work");
        eval("echo ligne2 >> /work/note.txt", &lieu, &mut etat).unwrap();
        assert_eq!(lieu.contenu("/work/note.txt").unwrap(), b"ligne1\nligne2\n");
        let apres = block_on(lieu.stat("/work/note.txt")).unwrap().unwrap().etag;
        assert_ne!(avant, apres);
    }

    #[test]
    fn r1_zone_signee_refusee_et_fichier_intact() {
        let lieu = LieuMemoire::nouveau();
        lieu.poser("/modules/agent/1.0.0/program.wasm", b"\0asm-original");
        let avant = block_on(lieu.stat("/modules/agent/1.0.0/program.wasm"))
            .unwrap()
            .unwrap()
            .etag;
        let mut etat = EtatShell::nouveau("/work");
        let issue = eval(
            "echo x > /modules/agent/1.0.0/program.wasm",
            &lieu,
            &mut etat,
        );
        assert!(matches!(issue, Err(Refus::ZoneSignee(_))));
        let apres = block_on(lieu.stat("/modules/agent/1.0.0/program.wasm"))
            .unwrap()
            .unwrap()
            .etag;
        assert_eq!(avant, apres);
    }

    #[test]
    fn veto_sur_chemin_resolu_hors_racine() {
        let lieu = LieuMemoire::nouveau();
        lieu.poser("/other/secret", b"x");
        let mut etat = EtatShell::nouveau("/work");
        assert!(matches!(
            eval("cat /other/secret", &lieu, &mut etat),
            Err(Refus::HorsPortee(_))
        ));
        assert!(matches!(
            eval("echo y > /work/../other/secret", &lieu, &mut etat),
            Err(Refus::HorsPortee(_))
        ));
    }

    #[test]
    fn court_circuit_n_ecrit_rien() {
        let lieu = LieuMemoire::nouveau();
        let mut etat = EtatShell::nouveau("/work");
        eval("false && echo x > /work/y", &lieu, &mut etat).unwrap();
        assert!(lieu.contenu("/work/y").is_none());
    }

    #[test]
    fn course_evaluee_au_niveau_de_l_evaluateur() {
        struct LieuCourse;
        #[async_trait]
        impl Lieu for LieuCourse {
            async fn stat(&self, _c: &str) -> Result<Option<Meta>, Refus> {
                Ok(Some(Meta {
                    etag: etag_memoire(b"B"),
                    len: 1,
                }))
            }
            async fn lire(&self, _c: &str) -> Result<Vec<u8>, Refus> {
                Ok(b"A".to_vec())
            }
            async fn ecrire(&self, c: &str, _o: &[u8], pre: Precondition) -> Result<(), Refus> {
                if let Precondition::IfMatch(e) = pre
                    && e != etag_memoire(b"B")
                {
                    return Err(Refus::Concurrence {
                        chemin: c.to_string(),
                    });
                }
                Ok(())
            }
            fn etag(&self, octets: &[u8]) -> String {
                etag_memoire(octets)
            }
        }
        let mut etat = EtatShell::nouveau("/work");
        let issue = eval("echo x >> /work/note", &LieuCourse, &mut etat);
        assert!(matches!(issue, Err(Refus::Concurrence { .. })));
    }

    #[test]
    fn job_avant_plan_observe_pendant_l_attente_de_barriere() {
        let lieu = LieuMemoire::nouveau();
        let mut etat = EtatShell::nouveau("/work");
        eval("gate &", &lieu, &mut etat).unwrap();
        let id = etat.jobs.dernier().unwrap();
        assert!(etat.jobs.demarree());
        assert_eq!(etat.jobs.etat(id), Some(EtatJob::EnCours));
        eval("echo fg > /work/fg", &lieu, &mut etat).unwrap();
        assert_eq!(lieu.contenu("/work/fg").unwrap(), b"fg\n");
        assert_eq!(etat.jobs.etat(id), Some(EtatJob::EnCours));
        let grants = etat.grants.clone();
        assert_eq!(etat.jobs.attendre(id, &grants).unwrap(), 124);
        etat.jobs.liberer();
        assert_eq!(etat.jobs.attendre(id, &grants).unwrap(), 0);
    }

    #[test]
    fn job_revocation_avant_reprise() {
        let lieu = LieuMemoire::nouveau();
        let mut etat = EtatShell::nouveau("/work");
        eval("gate &", &lieu, &mut etat).unwrap();
        let id = etat.jobs.dernier().unwrap();
        etat.grants.clear();
        let grants = etat.grants.clone();
        assert_eq!(etat.jobs.attendre(id, &grants).unwrap(), 137);
        assert_eq!(
            etat.jobs.etat(id),
            Some(EtatJob::Interrompu {
                motif: "révocation"
            })
        );
    }

    #[test]
    fn l_evaluateur_rend_une_future_send() {
        // La commande Tauri (respond_async_serialized) exige une future Send.
        fn requires_send<F: std::future::Future + Send>(_: F) {}
        let lieu = LieuMemoire::nouveau();
        let mut etat = EtatShell::nouveau("/work");
        let ligne = analyser("echo a").unwrap();
        requires_send(evaluer_ligne_async(&ligne, &lieu, &mut etat));
    }
    #[test]
    fn le_registre_est_invoque_par_le_pipeline() {
        use std::sync::atomic::{AtomicU32, Ordering};
        struct Espion(AtomicU32);
        impl Registre for Espion {
            fn executer(&self, nom: &str, args: &[String], stdin: &[u8]) -> SortieRegistre {
                self.0.fetch_add(1, Ordering::SeqCst);
                if nom != "grep" {
                    return SortieRegistre::NonPrisEnCharge;
                }
                let motif = args.first().map(String::as_str).unwrap_or("");
                let mut out = Vec::new();
                for l in stdin.split(|&b| b == b'\n') {
                    let s = std::str::from_utf8(l).unwrap_or("");
                    if !s.is_empty() && s.contains(motif) {
                        out.extend_from_slice(l);
                        out.push(b'\n');
                    }
                }
                SortieRegistre::Execute {
                    statut: 0,
                    stdout: out,
                    stderr: Vec::new(),
                    fuel: 42,
                    moteur: Moteur::Wasm,
                }
            }
        }
        let lieu = LieuMemoire::nouveau();
        lieu.poser("/work/entree", b"b\nzzz\n");
        let compteur = Arc::new(Espion(AtomicU32::new(0)));
        let mut etat = EtatShell::nouveau("/work");
        etat.registre = Some(compteur.clone() as Arc<dyn Registre>);
        let s = eval("cat /work/entree | grep b", &lieu, &mut etat).unwrap();
        assert_eq!(s.stdout, "b\n");
        assert!(
            compteur.0.load(Ordering::SeqCst) >= 1,
            "le pipeline doit invoquer le registre"
        );
    }
    #[test]
    fn la_trace_porte_le_fuel_du_segment() {
        use std::sync::atomic::{AtomicU32, Ordering};
        struct Espion(AtomicU32);
        impl Registre for Espion {
            fn executer(&self, nom: &str, _args: &[String], stdin: &[u8]) -> SortieRegistre {
                self.0.fetch_add(1, Ordering::SeqCst);
                if nom != "grep" {
                    return SortieRegistre::NonPrisEnCharge;
                }
                let mut out = Vec::new();
                for l in stdin.split(|&b| b == b'\n') {
                    if !l.is_empty() {
                        out.extend_from_slice(l);
                        out.push(b'\n');
                    }
                }
                SortieRegistre::Execute {
                    statut: 0,
                    stdout: out,
                    stderr: Vec::new(),
                    fuel: 7,
                    moteur: Moteur::Wasm,
                }
            }
        }
        let lieu = LieuMemoire::nouveau();
        lieu.poser("/work/entree", b"b\nzzz\n");
        let mut etat = EtatShell::nouveau("/work");
        etat.registre = Some(Arc::new(Espion(AtomicU32::new(0))));
        eval("cat /work/entree | grep b", &lieu, &mut etat).unwrap();
        assert!(
            etat.trace
                .iter()
                .any(|t| t.nom == "grep" && t.fuel == Some(7)),
            "trace: {:?}",
            etat.trace
        );
    }

    #[test]
    fn un_echec_du_registre_ne_retombe_pas_sur_le_builtin() {
        struct EchecReg;
        impl Registre for EchecReg {
            fn executer(&self, nom: &str, _args: &[String], _stdin: &[u8]) -> SortieRegistre {
                if nom == "grep" {
                    SortieRegistre::Echec(Refus::HorsPortee("OutOfFuel".to_string()))
                } else {
                    SortieRegistre::NonPrisEnCharge
                }
            }
        }
        let lieu = LieuMemoire::nouveau();
        lieu.poser("/work/entree", b"b\nzzz\n");
        let mut etat = EtatShell::nouveau("/work");
        etat.registre = Some(Arc::new(EchecReg));
        assert!(eval("cat /work/entree | grep b", &lieu, &mut etat).is_err());
    }
    #[test]
    fn job_progresse_apres_liberation_avant_tout_wait() {
        use crate::lang::syntax::analyser;
        let lieu = LieuMemoire::nouveau();
        let mut etat = EtatShell::nouveau("/work");
        let ligne = analyser("gate && echo x > /work/bg").unwrap();
        let and_or = ligne.elements[0].and_or.clone();
        let mut travail = Travail::nouveau(and_or);
        // Étape 1 : bloqué à la barrière (gate non libéré) -> Attente, AUCUNE écriture.
        let b1 = block_on(travail.avancer(&lieu, &mut etat)).unwrap();
        assert!(matches!(b1, Blocage::Attente));
        assert!(lieu.contenu("/work/bg").is_none());
        // Libération de l'effet du gate, puis l'étape SUIVANTE progresse SANS aucun wait.
        etat.jobs.liberer();
        let b2 = block_on(travail.avancer(&lieu, &mut etat)).unwrap();
        assert!(matches!(b2, Blocage::Fini { statut: 0 }));
        assert_eq!(lieu.contenu("/work/bg").as_deref(), Some(b"x\n".as_slice()));
    }

    /// Adaptateur de TEST du port : il exécute le travail tout de suite (un runtime
    /// qui l'aurait démarré) et garde le statut pour `wait`. Les maquettes restent ici.
    struct OrdonnanceurImmediat {
        lieu: Arc<LieuMemoire>,
        table: Mutex<BTreeMap<u32, i32>>,
        soumis: Mutex<Vec<Classe>>,
    }

    #[async_trait]
    impl Ordonnanceur for OrdonnanceurImmediat {
        fn soumettre(
            &self,
            mut travail: Travail,
            mut etat: EtatShell,
            classe: Classe,
        ) -> Result<u32, Refus> {
            self.soumis.lock().unwrap().push(classe);
            let statut = match block_on(travail.avancer(self.lieu.as_ref(), &mut etat))? {
                Blocage::Fini { statut } => statut,
                Blocage::Attente => 124,
            };
            let mut t = self.table.lock().unwrap();
            let id = 100 + t.len() as u32;
            t.insert(id, statut);
            Ok(id)
        }
        async fn attendre(&self, id: u32) -> Result<i32, Refus> {
            self.table
                .lock()
                .unwrap()
                .get(&id)
                .copied()
                .ok_or(Refus::JobInconnu(id))
        }
        fn annuler(&self, id: u32) -> Result<(), Refus> {
            self.table
                .lock()
                .unwrap()
                .remove(&id)
                .map(|_| ())
                .ok_or(Refus::JobInconnu(id))
        }
    }

    #[test]
    fn le_port_recoit_le_travail_des_la_rencontre_de_l_esperluette() {
        let lieu = Arc::new(LieuMemoire::nouveau());
        let ord = Arc::new(OrdonnanceurImmediat {
            lieu: lieu.clone(),
            table: Mutex::new(BTreeMap::new()),
            soumis: Mutex::new(Vec::new()),
        });
        let mut etat = EtatShell::nouveau("/work");
        etat.ordonnanceur = Some(ord.clone());
        etat.env.insert("v".into(), "instantane".into());
        // Une seule ligne : le job est soumis AVANT `cat` (qui lit son effet), puis
        // `wait "$pid"` rend son statut via la même table.
        let s = eval(
            r#"echo $v > /work/a & pid=$!; cat /work/a; wait "$pid""#,
            lieu.as_ref(),
            &mut etat,
        )
        .unwrap();
        assert_eq!(s.stdout, "instantane\n");
        assert_eq!(s.statut, 0);
        assert_eq!(etat.env.get("pid").map(String::as_str), Some("100"));
        assert_eq!(*ord.soumis.lock().unwrap(), vec![Classe::EcritureEspace]);
        // kill passe par le même port.
        assert_eq!(
            eval("kill 100", lieu.as_ref(), &mut etat).unwrap().statut,
            0
        );
        assert_eq!(
            eval("kill 100", lieu.as_ref(), &mut etat).unwrap().statut,
            1
        );
    }

    #[test]
    fn wait_distingue_absence_argument_invalide_et_job_inconnu() {
        let lieu = Arc::new(LieuMemoire::nouveau());
        let ordonnanceur = Arc::new(OrdonnanceurImmediat {
            lieu: lieu.clone(),
            table: Mutex::new(BTreeMap::new()),
            soumis: Mutex::new(Vec::new()),
        });
        for port in [None, Some(ordonnanceur as Arc<dyn Ordonnanceur>)] {
            let mut etat = EtatShell::nouveau("/work");
            etat.ordonnanceur = port;
            for (commande, diagnostic) in [
                ("wait && echo reprise", "requis"),
                ("wait invalide && echo reprise", "invalide"),
                ("wait 1 2 && echo reprise", "un seul"),
            ] {
                let sortie = eval(commande, lieu.as_ref(), &mut etat).unwrap();
                assert_eq!(sortie.statut, 2);
                assert!(sortie.stdout.is_empty());
                assert!(sortie.stderr.contains(diagnostic));
            }
            assert_eq!(
                eval("wait 999", lieu.as_ref(), &mut etat),
                Err(Refus::JobInconnu(999))
            );
        }
    }

    #[test]
    fn le_port_recoit_la_classe_du_job_plutot_que_celle_de_la_ligne() {
        let lieu = Arc::new(LieuMemoire::nouveau());
        let ord = Arc::new(OrdonnanceurImmediat {
            lieu: lieu.clone(),
            table: Mutex::new(BTreeMap::new()),
            soumis: Mutex::new(Vec::new()),
        });
        let mut etat = EtatShell::nouveau("/work");
        etat.ordonnanceur = Some(ord.clone());
        let sortie = eval("echo x > sortie; cat sortie &", lieu.as_ref(), &mut etat).unwrap();
        assert_eq!(sortie.classe, Classe::EcritureEspace);
        assert_eq!(*ord.soumis.lock().unwrap(), vec![Classe::Lecture]);
    }

    #[test]
    fn l_instantane_partage_la_barriere_avec_la_session() {
        let etat = EtatShell::nouveau("/work");
        let job = etat.instantane();
        assert!(!job.jobs.barriere.est_liberee());
        etat.jobs.liberer();
        assert!(job.jobs.barriere.est_liberee());
    }

    #[test]
    fn grep_refuse_les_arguments_excedentaires_et_trace_l_evaluateur() {
        let lieu = LieuMemoire::nouveau();
        let mut etat = EtatShell::nouveau("/work");
        lieu.poser("/work/f", b"a\nb\n");
        assert!(matches!(
            eval("cat /work/f | grep a b", &lieu, &mut etat),
            Err(Refus::FormeHorsProfil { .. })
        ));
        let s = eval("cat /work/f | grep zz", &lieu, &mut etat).unwrap();
        assert_eq!(s.statut, 1, "aucune ligne : statut ordinaire 1");
        assert_eq!(eval("false", &lieu, &mut etat).unwrap().statut, 1);
        assert!(
            etat.trace
                .iter()
                .all(|t| t.moteur == MoteurSegment::Evaluateur)
        );
    }
    #[test]
    fn ls_liste_le_premier_niveau_et_refuse_les_formes_non_portees() {
        let lieu = LieuMemoire::nouveau();
        lieu.poser("/work/a.txt", b"a\n");
        lieu.poser("/work/sous/b.txt", b"b\n");
        let mut etat = EtatShell::nouveau("/work");
        let s = eval("ls", &lieu, &mut etat).unwrap();
        assert_eq!(s.stdout, "a.txt\nsous\n");
        let s = eval("ls sous", &lieu, &mut etat).unwrap();
        assert_eq!(s.stdout, "b.txt\n");
        assert!(matches!(
            eval("ls /work /work", &lieu, &mut etat),
            Err(Refus::FormeHorsProfil { .. })
        ));
    }

    #[test]
    fn head_tail_wc_lisent_l_entree_ou_un_fichier() {
        let lieu = LieuMemoire::nouveau();
        lieu.poser("/work/cinq", b"1\n2\n3\n4\n5\n");
        let mut etat = EtatShell::nouveau("/work");
        assert_eq!(
            eval("head -n 2 cinq", &lieu, &mut etat).unwrap().stdout,
            "1\n2\n"
        );
        assert_eq!(
            eval("tail -2 cinq", &lieu, &mut etat).unwrap().stdout,
            "4\n5\n"
        );
        assert_eq!(eval("wc -l cinq", &lieu, &mut etat).unwrap().stdout, "5\n");
        assert_eq!(
            eval("cat cinq | head -n 1", &lieu, &mut etat)
                .unwrap()
                .stdout,
            "1\n"
        );
        assert!(matches!(
            eval("head -q cinq", &lieu, &mut etat),
            Err(Refus::FormeHorsProfil { .. })
        ));
        assert!(matches!(
            eval("wc -x cinq", &lieu, &mut etat),
            Err(Refus::FormeHorsProfil { .. })
        ));
    }

    #[test]
    fn sha256sum_nomme_l_empreinte_du_lieu() {
        let lieu = LieuMemoire::nouveau();
        lieu.poser("/work/a", b"abc");
        let mut etat = EtatShell::nouveau("/work");
        let s = eval("sha256sum a", &lieu, &mut etat).unwrap();
        assert_eq!(s.stdout, format!("{}  a\n", lieu.etag(b"abc")));
    }

    #[test]
    fn sed_est_litteral_et_refuse_ce_qui_n_est_pas_porte() {
        let lieu = LieuMemoire::nouveau();
        lieu.poser("/work/a", b"bonjour le monde\nbonjour\n");
        let mut etat = EtatShell::nouveau("/work");
        let s = eval("cat a | sed s/bonjour/salut/", &lieu, &mut etat).unwrap();
        assert_eq!(s.stdout, "salut le monde\nsalut\n");
        let s = eval("cat a | sed s/o/0/g", &lieu, &mut etat).unwrap();
        assert_eq!(s.stdout, "b0nj0ur le m0nde\nb0nj0ur\n");
        // `-i` (édition en place) et les adresses ne sont pas portés : refus nommé.
        assert!(matches!(
            eval("sed -i s/a/b/ a", &lieu, &mut etat),
            Err(Refus::FormeHorsProfil { .. })
        ));
        // Une adresse (`1s/…`) n'est pas portée : refus nommé, jamais un silence.
        assert!(matches!(
            eval("sed 1s/a/b/ a", &lieu, &mut etat),
            Err(Refus::FormeHorsProfil { .. })
        ));
    }

    #[test]
    fn mv_vers_zone_signee_est_refuse_avant_tout_effet() {
        let lieu = LieuMemoire::nouveau();
        lieu.poser("/work/a", b"charge\n");
        lieu.poser("/modules/agent/1.0.0/program.wasm", b"signe");
        let mut etat = EtatShell::nouveau("/work");
        let avant = lieu.contenu("/modules/agent/1.0.0/program.wasm").unwrap();
        let refus = eval(
            "mv /work/a /modules/agent/1.0.0/program.wasm",
            &lieu,
            &mut etat,
        )
        .unwrap_err();
        assert!(matches!(refus, Refus::ZoneSignee(_)), "{refus:?}");
        // Rien n'a bougé : l'artefact signé est intact et la source est toujours là.
        assert_eq!(
            lieu.contenu("/modules/agent/1.0.0/program.wasm").unwrap(),
            avant
        );
        assert!(lieu.contenu("/work/a").is_some());
    }

    #[test]
    fn rm_et_mv_depuis_une_zone_signee_sont_refuses() {
        let lieu = LieuMemoire::nouveau();
        lieu.poser("/work/a", b"a");
        lieu.poser("/modules/agent/1.0.0/program.wasm", b"signe");
        let mut etat = EtatShell::nouveau("/work");
        assert!(matches!(
            eval("rm /modules/agent/1.0.0/program.wasm", &lieu, &mut etat),
            Err(Refus::ZoneSignee(_))
        ));
        assert!(matches!(
            eval(
                "mv /modules/agent/1.0.0/program.wasm /work/copie",
                &lieu,
                &mut etat
            ),
            Err(Refus::ZoneSignee(_))
        ));
        assert!(lieu.contenu("/modules/agent/1.0.0/program.wasm").is_some());
        assert!(lieu.contenu("/work/copie").is_none());
    }

    #[test]
    fn cp_cree_la_destination_et_refuse_l_ecrasement() {
        let lieu = LieuMemoire::nouveau();
        lieu.poser("/work/a", b"un\n");
        lieu.poser("/work/b", b"deux\n");
        let mut etat = EtatShell::nouveau("/work");
        eval("cp a c", &lieu, &mut etat).unwrap();
        assert_eq!(lieu.contenu("/work/c").unwrap(), b"un\n");
        // Écraser sans précondition serait une perte silencieuse : refus nommé.
        assert!(matches!(
            eval("cp a b", &lieu, &mut etat),
            Err(Refus::Concurrence { .. })
        ));
        assert_eq!(lieu.contenu("/work/b").unwrap(), b"deux\n");
    }

    #[test]
    fn mv_deplace_puis_supprime_la_source() {
        let lieu = LieuMemoire::nouveau();
        lieu.poser("/work/a", b"x\n");
        let mut etat = EtatShell::nouveau("/work");
        eval("mv a b", &lieu, &mut etat).unwrap();
        assert_eq!(lieu.contenu("/work/b").unwrap(), b"x\n");
        assert!(lieu.contenu("/work/a").is_none());
        eval("rm b", &lieu, &mut etat).unwrap();
        assert!(lieu.contenu("/work/b").is_none());
        // rm d'un absent n'est pas un succès tacite.
        assert!(matches!(
            eval("rm b", &lieu, &mut etat),
            Err(Refus::HorsPortee(_))
        ));
    }

    #[test]
    fn mkdir_est_refuse_par_son_nom() {
        let lieu = LieuMemoire::nouveau();
        let mut etat = EtatShell::nouveau("/work");
        assert!(matches!(
            eval("mkdir /work/d", &lieu, &mut etat),
            Err(Refus::FormeHorsProfil { .. })
        ));
    }

    #[test]
    fn patch_sans_appliqueur_refuse_par_son_nom_et_absent_refuse_la_portee() {
        let lieu = LieuMemoire::nouveau();
        lieu.poser("/work/a", b"premiere\nseconde\n");
        let mut etat = EtatShell::nouveau("/work");
        // Aucun registre : le refus nomme le manque d'appliqueur, pas un Inconnu.
        assert!(matches!(
            eval("patch a", &lieu, &mut etat),
            Err(Refus::FormeHorsProfil { .. })
        ));
        // Le fichier doit exister : l'absence est un refus de portée, pas un succès tacite.
        assert!(matches!(
            eval("patch /work/absent", &lieu, &mut etat),
            Err(Refus::HorsPortee(_))
        ));
    }

    #[test]
    fn un_programme_hote_declare_dit_moteur_indisponible_jamais_inconnu() {
        let lieu = LieuMemoire::nouveau();
        let mut etat = EtatShell::nouveau("/work");
        // `rg` est déclaré HÔTE (table de classe) : aucun moteur ne le prend ici, donc le
        // refus nomme le moteur manquant — pas un « inconnu ».
        let refus = eval("rg motif /work", &lieu, &mut etat).unwrap_err();
        assert!(
            matches!(refus, Refus::MoteurIndisponible(Moteur::Natif)),
            "{refus:?}"
        );
        // Un mot qui n'est NI builtin NI déclaré reste un inconnu.
        let refus = eval("zorglub --x", &lieu, &mut etat).unwrap_err();
        assert!(matches!(refus, Refus::Inconnu(_)), "{refus:?}");
    }
    #[test]
    fn patch_code_0_ecrit_sous_etag_et_les_autres_codes_n_ecrivent_pas() {
        struct Appliqueur(u32);
        impl Registre for Appliqueur {
            fn executer(&self, _n: &str, _a: &[String], _s: &[u8]) -> SortieRegistre {
                SortieRegistre::NonPrisEnCharge
            }
            fn transformer_fichier(
                &self,
                _n: &str,
                _diff: &[u8],
                _original: &[u8],
            ) -> SortieRegistre {
                match self.0 {
                    0 => SortieRegistre::Execute {
                        statut: 0,
                        stdout: b"premiere\nremplacee\n".to_vec(),
                        stderr: Vec::new(),
                        fuel: 7,
                        moteur: Moteur::Wasm,
                    },
                    1 => SortieRegistre::Execute {
                        statut: 1,
                        stdout: Vec::new(),
                        stderr: Vec::new(),
                        fuel: 5,
                        moteur: Moteur::Wasm,
                    },
                    _ => SortieRegistre::Execute {
                        statut: 2,
                        stdout: Vec::new(),
                        stderr: Vec::new(),
                        fuel: 5,
                        moteur: Moteur::Wasm,
                    },
                }
            }
        }

        let lieu = LieuMemoire::nouveau();
        lieu.poser("/work/note", b"premiere\nseconde\n");
        lieu.poser("/work/diff", b"@@ -1,2 +1,2 @@\n");
        let mut etat = EtatShell::nouveau("/work");
        // code 0 : écrit sous IfMatch(etag(octets lus)), tracé Wasm avec fuel.
        etat.registre = Some(Arc::new(Appliqueur(0)));
        let s = eval("patch note < diff", &lieu, &mut etat).unwrap();
        assert_eq!(s.statut, 0);
        assert_eq!(
            lieu.contenu("/work/note").unwrap(),
            b"premiere\nremplacee\n"
        );
        assert!(matches!(
            etat.trace[0].moteur,
            MoteurSegment::Registre(Moteur::Wasm)
        ));
        assert_eq!(etat.trace[0].fuel, Some(7));

        // code 1 : conflit de contexte — statut 1 ORDINAIRE, aucune écriture.
        lieu.poser("/work/note", b"premiere\nseconde\n");
        let mut etat = EtatShell::nouveau("/work");
        etat.registre = Some(Arc::new(Appliqueur(1)));
        let s = eval("patch note < diff", &lieu, &mut etat).unwrap();
        assert_eq!(s.statut, 1);
        assert_eq!(lieu.contenu("/work/note").unwrap(), b"premiere\nseconde\n");

        // code 2 : refus, aucune écriture.
        let mut etat = EtatShell::nouveau("/work");
        etat.registre = Some(Arc::new(Appliqueur(2)));
        assert!(matches!(
            eval("patch note < diff", &lieu, &mut etat),
            Err(Refus::FormeHorsProfil { .. })
        ));
        assert_eq!(lieu.contenu("/work/note").unwrap(), b"premiere\nseconde\n");
    }

    #[test]
    fn patch_vers_zone_signee_est_refuse_avant_lecture() {
        struct ToujoursZero;
        impl Registre for ToujoursZero {
            fn executer(&self, _n: &str, _a: &[String], _s: &[u8]) -> SortieRegistre {
                SortieRegistre::NonPrisEnCharge
            }
            fn transformer_fichier(&self, _n: &str, _diff: &[u8], _o: &[u8]) -> SortieRegistre {
                SortieRegistre::Execute {
                    statut: 0,
                    stdout: b"x".to_vec(),
                    stderr: Vec::new(),
                    fuel: 1,
                    moteur: Moteur::Wasm,
                }
            }
        }
        let lieu = LieuMemoire::nouveau();
        lieu.poser("/work/diff", b"@@ -1,1 +1,1 @@\n");
        lieu.poser("/modules/agent/1.0.0/program.wasm", b"signe");
        let mut etat = EtatShell::nouveau("/work");
        etat.registre = Some(Arc::new(ToujoursZero));
        // La cible d'écriture est dans une zone signée : refus AVANT même la lecture.
        assert!(matches!(
            eval(
                "patch /modules/agent/1.0.0/program.wasm < diff",
                &lieu,
                &mut etat
            ),
            Err(Refus::ZoneSignee(_))
        ));
        assert_eq!(
            lieu.contenu("/modules/agent/1.0.0/program.wasm").unwrap(),
            b"signe"
        );
    }
}
