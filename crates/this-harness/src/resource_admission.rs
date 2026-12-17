//! # Admission par ressources partagées, par machine, entre conversations
//!
//! Un harnais borne déjà **son** run (`Limits` : tours, temps, contexte, et
//! `max_parallel` pour un lot d'outils). Aucune de ces bornes ne voit les AUTRES
//! conversations : deux fils qui lancent chacun « une compilation » sur le même Mac
//! se croient seuls, et la machine tombe en swap. Ce module tient le compte
//! **commun** : une réservation CPU / RAM / disque / ressource exclusive, par
//! charge de travail et par machine, admise de façon atomique par l'hôte.
//!
//! ## Le partage des rôles
//!
//! - **La génération propose** ([`Proposal`], [`LocalAdmission::preview`]) : un
//!   aperçu ne réserve rien et ne rend aucun droit de lancer.
//! - **L'hôte admet** ([`LocalAdmission::admit`]) : vérification et réservation
//!   sous un seul verrou, sans point de suspension. Seule une admission produit un
//!   [`Lease`], et un `Lease` ne se fabrique pas hors de ce module (champs privés,
//!   ni `Clone` ni constructeur public).
//! - **L'hôte réclame le lancement** une seule fois après
//!   [`LocalAdmission::claim_launch`]. Avant ce geste, une annulation peut
//!   libérer ([`LocalAdmission::cancel_unstarted`]). Après, il faut constater
//!   la sortie ou l'absence de processus ([`LocalAdmission::release_confirmed`]).
//!   Une demande d'interruption seule ne libère rien.
//!
//! ## Estimé n'est pas mesuré
//!
//! Une réservation porte une [`Estimate`] — toujours nommée estimation, avec sa
//! base ([`Basis`] : historique de N mesures, ou déclaration non vérifiée). Les
//! mesures ([`Measured`]) n'entrent que par l'hôte, à la libération ou par
//! [`LocalAdmission::record_measured`]. L'estimation est prudente : le pic de
//! chaque dimension sur les tâches de même `kind`, majoré de [`SAFETY_PERCENT`],
//! doublé ([`UNCERTAIN_FACTOR`]) quand la base est mince ou dispersée.
//!
//! ## Ce qui est disponible
//!
//! `min(capacité − réservé, libre observé) − marge`, par dimension. Le double
//! compte (une tâche réservée ET visible dans l'observation) est voulu : il
//! sur-estime l'occupation, jamais l'inverse. Sans observation, ou avec une
//! observation trop vieille, rien n'est admis.
//!
//! ## Un bail expiré ne libère rien
//!
//! L'expiration d'un [`Lease`] ne rend pas ses ressources. [`LocalAdmission::reap`]
//! interroge l'hôte ([`ProcessProbe`]) : seul `Exited` libère ; `Running` et
//! `Unknown` laissent la réservation en place, marquée en retard.
//!
//! ## Portée
//!
//! L'état vit dans un `Arc<Mutex<…>>` : partagé par toutes les conversations d'un
//! même **processus**, sur un ou plusieurs fils. Deux processus distincts ont
//! deux registres : la coordination entre processus demande un hôte (démon, verrou
//! de fichier) qui ne fait pas partie de ce module. Une conversation est une
//! étiquette de l’hôte, pas une identité ni une permission : l’hôte authentifie
//! son caller et détermine la machine et la charge; le modèle ne reçoit ni bail
//! ni accès au registre. L’intégrateur possède l’arrêt et la preuve de sortie.
//! Aucun harnais ni lanceur n’installe ce port par défaut.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, Weak};

use super::Clock;

/// Pourcentage ajouté au pic mesuré.
pub const SAFETY_PERCENT: u64 = 25;
/// Multiplicateur appliqué quand la base est mince, dispersée ou seulement déclarée.
pub const UNCERTAIN_FACTOR: u64 = 2;
/// En dessous de ce nombre de mesures, l'estimation est incertaine.
pub const MIN_SAMPLES: usize = 3;
/// Rapport durée max / durée min au-delà duquel les mesures sont jugées dispersées.
pub const SPREAD_LIMIT: u64 = 4;
/// Mesures gardées par `kind` (les plus récentes).
pub const MAX_SAMPLES_PER_KIND: usize = 32;
/// Nombre de `kind` distincts gardés en historique.
pub const MAX_KINDS: usize = 128;
/// Baux simultanés, toutes machines confondues.
pub const MAX_LEASES: usize = 256;
/// Demandes en attente, toutes machines confondues.
pub const MAX_WAITING: usize = 256;
/// Ressources exclusives par charge.
pub const MAX_EXCLUSIVE: usize = 16;
/// Longueur maximale d'un identifiant (conversation, charge, machine, kind, ressource).
pub const MAX_ID_CHARS: usize = 128;

// ---------------------------------------------------------------- quantités

/// Une quantité de ressources. CPU en millièmes de cœur, RAM et disque en Mio.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Resources {
    pub cpu_milli: u64,
    pub ram_mib: u64,
    pub disk_mib: u64,
}

impl Resources {
    pub const fn new(cpu_milli: u64, ram_mib: u64, disk_mib: u64) -> Self {
        Self {
            cpu_milli,
            ram_mib,
            disk_mib,
        }
    }

    fn zip(self, other: Self, f: impl Fn(u64, u64) -> u64) -> Self {
        Self::new(
            f(self.cpu_milli, other.cpu_milli),
            f(self.ram_mib, other.ram_mib),
            f(self.disk_mib, other.disk_mib),
        )
    }

    fn map(self, f: impl Fn(u64) -> u64) -> Self {
        Self::new(f(self.cpu_milli), f(self.ram_mib), f(self.disk_mib))
    }

    pub fn saturating_add(self, other: Self) -> Self {
        self.zip(other, u64::saturating_add)
    }

    pub fn saturating_sub(self, other: Self) -> Self {
        self.zip(other, u64::saturating_sub)
    }

    pub fn min(self, other: Self) -> Self {
        self.zip(other, u64::min)
    }

    pub fn max(self, other: Self) -> Self {
        self.zip(other, u64::max)
    }

    /// Les dimensions où `self` dépasse `available` (vide : ça tient).
    pub fn short_of(&self, available: &Self) -> Vec<Dimension> {
        let mut short = Vec::new();
        if self.cpu_milli > available.cpu_milli {
            short.push(Dimension::Cpu);
        }
        if self.ram_mib > available.ram_mib {
            short.push(Dimension::Ram);
        }
        if self.disk_mib > available.disk_mib {
            short.push(Dimension::Disk);
        }
        short
    }

    pub fn fits_in(&self, available: &Self) -> bool {
        self.short_of(available).is_empty()
    }

    /// `ceil(x × percent / 100)`, saturé.
    fn scale_percent(self, percent: u64) -> Self {
        self.map(|x| x.saturating_mul(percent).div_ceil(100))
    }
}

/// Une dimension de ressource.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dimension {
    Cpu,
    Ram,
    Disk,
}

// ---------------------------------------------------------------- machine et observations

/// Ce qu'une machine offre et ce qu'il faut toujours lui laisser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachinePolicy {
    /// Ce que la machine possède.
    pub capacity: Resources,
    /// Ce qui n'est jamais réservé (système, interface, l'humain devant l'écran).
    pub margin: Resources,
    /// Âge maximal d'une observation pour qu'elle compte.
    pub max_observation_age_ms: u64,
    /// Durée d'un bail avant qu'il doive être renouvelé.
    pub lease_ttl_ms: u64,
    /// Une charge peut passer devant une attente si sa durée estimée ne dépasse pas ceci.
    pub bypass_max_ms: u64,
    /// Nombre de fois qu'une même attente peut être dépassée (anti-famine).
    pub max_bypasses: u32,
    /// Une attente non redemandée depuis ce délai est oubliée.
    pub wait_ttl_ms: u64,
}

/// Ce que l'hôte a vu de libre sur la machine, et quand (horloge monotone).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Observation {
    pub free: Resources,
    pub at_mono_ms: f64,
}

/// Ce que l'hôte a MESURÉ d'une exécution terminée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Measured {
    pub peak: Resources,
    pub duration_ms: u64,
}

// ---------------------------------------------------------------- charges et estimations

/// Ce qu'une charge DIT d'elle-même, sans mesure : une donnée non vérifiée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Declared {
    pub resources: Resources,
    pub duration_ms: u64,
}

/// Une charge de travail à placer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workload {
    /// La conversation qui la demande (traçabilité, pas un budget).
    pub conversation: String,
    /// Identifiant unique de la charge : un seul bail par charge.
    pub workload: String,
    /// La machine visée.
    pub machine: String,
    /// La famille de tâches (« compile », « unit-test ») : clé de l'historique.
    pub kind: String,
    /// Ressources exclusives (répertoire cible, périphérique…).
    pub exclusive: Vec<String>,
    /// Ce que la charge déclare, si elle le fait.
    pub declared: Option<Declared>,
}

/// D'où vient une estimation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Basis {
    /// Des mesures de tâches de même `kind`.
    History { samples: usize, uncertain: bool },
    /// La déclaration seule, jamais vérifiée : toujours incertaine.
    Declared,
}

impl Basis {
    pub fn uncertain(&self) -> bool {
        match self {
            Basis::History { uncertain, .. } => *uncertain,
            Basis::Declared => true,
        }
    }
}

/// Une ESTIMATION — le type ne peut pas être pris pour une mesure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Estimate {
    /// Ce qui sera réservé.
    pub resources: Resources,
    /// Durée prévue (la plus longue observée ou déclarée, majorée).
    pub duration_ms: u64,
    pub basis: Basis,
}

/// Une proposition de la génération : des données, aucun pouvoir.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Proposal {
    pub workloads: Vec<Workload>,
}

// ---------------------------------------------------------------- décisions

/// Identifiant d'un bail.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LeaseId(u64);

impl LeaseId {
    pub fn get(&self) -> u64 {
        self.0
    }
}

// A lease ID is diagnostic and only unique within one registry. Authenticate the
// capability by the exact process-local registry Arc, not by its ID or labels.
#[derive(Debug)]
struct LeaseOrigin(Weak<Mutex<State>>);

impl PartialEq for LeaseOrigin {
    fn eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }
}
impl Eq for LeaseOrigin {}

/// Le droit de lancer UNE charge sur UNE machine. Ne se fabrique, ne se clone et
/// ne se modifie pas hors de ce module.
#[derive(Debug, PartialEq, Eq)]
pub struct Lease {
    origin: LeaseOrigin,
    id: LeaseId,
    workload: String,
    conversation: String,
    machine: String,
    estimate: Estimate,
    exclusive: Vec<String>,
    granted_at_ms: u64,
}

impl Lease {
    pub fn id(&self) -> LeaseId {
        self.id
    }
    pub fn workload(&self) -> &str {
        &self.workload
    }
    pub fn conversation(&self) -> &str {
        &self.conversation
    }
    pub fn machine(&self) -> &str {
        &self.machine
    }
    pub fn estimate(&self) -> Estimate {
        self.estimate
    }
    pub fn exclusive(&self) -> &[String] {
        &self.exclusive
    }
    pub fn granted_at_ms(&self) -> u64 {
        self.granted_at_ms
    }
}

/// Pourquoi attendre. Une attente est réessayable ; elle garde la place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeferReason {
    /// Pas assez de place maintenant. `uncertain` : l'estimation a été doublée.
    Insufficient {
        short: Vec<Dimension>,
        uncertain: bool,
    },
    /// Une ressource exclusive est tenue.
    ExclusiveHeld { resource: String, by: LeaseId },
    /// Une attente plus ancienne passe d'abord, et la dépasser n'est pas sûr.
    BehindWaiter { workload: String },
    /// L'hôte n'a fourni aucune observation de la machine.
    NoObservation,
    /// La dernière observation est trop vieille.
    StaleObservation { age_ms: u64 },
}

/// Une attente expliquée.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deferral {
    pub reason: DeferReason,
    pub estimate: Estimate,
    /// Les baux de la machine dont la libération peut débloquer.
    pub waiting_on: Vec<LeaseId>,
    /// Rang dans la file de la machine (0 = tête).
    pub position: usize,
}

/// Pourquoi refuser. Un refus ne garde aucune place : redemander ne changera rien
/// tant que la cause demeure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Identifiant vide, trop long, ou trop de ressources exclusives.
    InvalidWorkload(String),
    /// Machine sans politique.
    UnknownMachine,
    /// Ni mesure de ce `kind`, ni déclaration : rien pour estimer.
    NoBasis,
    /// Même seule, la charge dépasse la capacité moins la marge.
    NeverFits {
        short: Vec<Dimension>,
        estimate: Estimate,
    },
    /// Cette charge tient déjà un bail.
    AlreadyHeld(LeaseId),
    /// L'horloge rend une valeur non finie ou négative.
    ClockUnreliable,
    /// Trop de baux ou d'attentes.
    Saturated,
    /// Le registre est empoisonné (un fil a paniqué en le tenant) : fermé.
    Poisoned,
}

/// La réponse de l'hôte.
#[derive(Debug, PartialEq, Eq)]
pub enum Admission {
    Admitted(Lease),
    Deferred(Deferral),
    Refused(Refusal),
}

/// Ce que dirait l'hôte, sans rien réserver ni mettre en file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Preview {
    Admit(Estimate),
    Defer(Deferral),
    Refuse(Refusal),
}

/// Pourquoi un bail n'est pas (ou plus) utilisable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeaseError {
    /// Le bail n'est plus dans le registre (libéré ou récupéré).
    Unknown,
    /// Le bail a expiré : il faut le renouveler avant de lancer.
    Expired,
    /// A launch was already claimed. Cancellation alone is no exit proof.
    LaunchClaimed,
    ClockUnreliable,
    Poisoned,
}

/// L'état d'un processus tel que l'HÔTE le constate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessState {
    Running,
    Exited,
    Unknown,
}

/// Le port par lequel l'hôte dit si la charge d'un bail tourne encore.
pub trait ProcessProbe {
    fn state(&self, lease: LeaseId, workload: &str) -> ProcessState;
}

/// Le bilan d'une récupération de baux expirés.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reaped {
    /// Libérés : processus constaté terminé.
    pub freed: Vec<LeaseId>,
    /// Gardés : processus encore actif ou état inconnu.
    pub kept: Vec<(LeaseId, ProcessState)>,
}

/// Ce qu'une libération a produit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Released {
    pub id: LeaseId,
    pub freed: Resources,
    /// La mesure fournie a été ajoutée à l'historique.
    pub measured_recorded: bool,
}

/// Un bail tel que le registre le montre.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeaseView {
    pub id: LeaseId,
    pub workload: String,
    pub conversation: String,
    pub estimate: Estimate,
    pub overdue: bool,
}

/// L'état d'une machine.
#[derive(Clone, Debug, PartialEq)]
pub struct MachineReport {
    pub policy: MachinePolicy,
    pub reserved: Resources,
    pub observation: Option<Observation>,
    pub leases: Vec<LeaseView>,
    pub waiting: Vec<String>,
}

// ---------------------------------------------------------------- registre

struct LeaseRecord {
    workload: String,
    conversation: String,
    machine: String,
    kind: String,
    estimate: Estimate,
    exclusive: Vec<String>,
    expires_at_ms: u64,
    launch_claimed: bool,
    overdue: bool,
}

struct Waiter {
    workload: String,
    machine: String,
    exclusive: Vec<String>,
    last_seen_ms: u64,
    bypassed: u32,
}

#[derive(Default)]
struct State {
    machines: BTreeMap<String, MachinePolicy>,
    observations: BTreeMap<String, Observation>,
    history: BTreeMap<String, VecDeque<Measured>>,
    leases: BTreeMap<LeaseId, LeaseRecord>,
    waiting: Vec<Waiter>,
    next_id: u64,
    last_now_ms: u64,
}

/// Le résultat d'une décision pure, avant toute mutation.
enum Decided {
    Admit(Estimate),
    Defer(Deferral),
    Refuse(Refusal),
}

/// Le port d'admission partagé. `Clone` donne une poignée sur le MÊME registre :
/// chaque conversation du processus en reçoit une.
#[derive(Clone, Default)]
pub struct LocalAdmission(Arc<Mutex<State>>);

fn valid_id(what: &str, value: &str) -> Result<(), Refusal> {
    if value.trim().is_empty() || value.chars().count() > MAX_ID_CHARS {
        return Err(Refusal::InvalidWorkload(format!(
            "{what} vide ou plus long que {MAX_ID_CHARS} caractères"
        )));
    }
    Ok(())
}

fn validate(w: &Workload) -> Result<(), Refusal> {
    valid_id("conversation", &w.conversation)?;
    valid_id("workload", &w.workload)?;
    valid_id("machine", &w.machine)?;
    valid_id("kind", &w.kind)?;
    if w.exclusive.len() > MAX_EXCLUSIVE {
        return Err(Refusal::InvalidWorkload(format!(
            "plus de {MAX_EXCLUSIVE} ressources exclusives"
        )));
    }
    for resource in &w.exclusive {
        valid_id("ressource exclusive", resource)?;
    }
    Ok(())
}

fn overlaps(a: &[String], b: &[String]) -> bool {
    a.iter().any(|x| b.contains(x))
}

impl State {
    /// Normalise l'heure : jamais en arrière (les fils lisent leur horloge avant le
    /// verrou, donc un léger désordre est normal), jamais non finie.
    fn now(&mut self, now_mono_ms: f64) -> Option<u64> {
        if !now_mono_ms.is_finite() || now_mono_ms < 0.0 {
            return None;
        }
        let now = (now_mono_ms as u64).max(self.last_now_ms);
        self.last_now_ms = now;
        Some(now)
    }

    fn estimate(&self, w: &Workload) -> Result<Estimate, Refusal> {
        let from_history = self
            .history
            .get(&w.kind)
            .filter(|s| !s.is_empty())
            .map(|samples| {
                let peak = samples
                    .iter()
                    .fold(Resources::default(), |acc, s| acc.max(s.peak));
                let longest = samples.iter().map(|s| s.duration_ms).max().unwrap_or(0);
                let shortest = samples.iter().map(|s| s.duration_ms).min().unwrap_or(0);
                let dispersed = longest > shortest.max(1).saturating_mul(SPREAD_LIMIT);
                let uncertain = samples.len() < MIN_SAMPLES || dispersed;
                let factor = if uncertain { UNCERTAIN_FACTOR } else { 1 };
                let percent = (100 + SAFETY_PERCENT) * factor;
                Estimate {
                    resources: peak.scale_percent(percent),
                    duration_ms: longest.saturating_mul(percent).div_ceil(100),
                    basis: Basis::History {
                        samples: samples.len(),
                        uncertain,
                    },
                }
            });
        let from_declared = w.declared.map(|d| {
            let percent = (100 + SAFETY_PERCENT) * UNCERTAIN_FACTOR;
            Estimate {
                resources: d.resources.scale_percent(percent),
                duration_ms: d.duration_ms.saturating_mul(percent).div_ceil(100),
                basis: Basis::Declared,
            }
        });
        match (from_history, from_declared) {
            (None, None) => Err(Refusal::NoBasis),
            (Some(e), None) | (None, Some(e)) => Ok(e),
            // Les deux : le plus prudent, dimension par dimension. La base reste
            // l'historique (des mesures), la déclaration ne fait que relever.
            (Some(h), Some(d)) => Ok(Estimate {
                resources: h.resources.max(d.resources),
                duration_ms: h.duration_ms.max(d.duration_ms),
                basis: h.basis,
            }),
        }
    }

    fn reserved_on(&self, machine: &str) -> Resources {
        self.leases
            .values()
            .filter(|l| l.machine == machine)
            .fold(Resources::default(), |acc, l| {
                acc.saturating_add(l.estimate.resources)
            })
    }

    fn leases_on(&self, machine: &str) -> Vec<LeaseId> {
        self.leases
            .iter()
            .filter(|(_, l)| l.machine == machine)
            .map(|(id, _)| *id)
            .collect()
    }

    /// Les attentes de la machine plus anciennes que celle de `workload` (toutes, si
    /// `workload` n'attend pas encore).
    fn ahead_of(&self, machine: &str, workload: &str) -> Vec<&Waiter> {
        self.waiting
            .iter()
            .filter(|w| w.machine == machine)
            .take_while(|w| w.workload != workload)
            .collect()
    }

    fn position(&self, machine: &str, workload: &str) -> usize {
        self.ahead_of(machine, workload).len()
    }

    fn forget_stale_waiters(&mut self, now: u64) {
        let machines = &self.machines;
        self.waiting.retain(|w| {
            machines
                .get(&w.machine)
                .is_some_and(|p| now.saturating_sub(w.last_seen_ms) <= p.wait_ttl_ms)
        });
    }

    /// La décision, sans rien changer.
    fn decide(&self, w: &Workload, now: u64) -> Decided {
        if let Err(refusal) = validate(w) {
            return Decided::Refuse(refusal);
        }
        let Some(policy) = self.machines.get(&w.machine) else {
            return Decided::Refuse(Refusal::UnknownMachine);
        };
        if let Some((id, _)) = self.leases.iter().find(|(_, l)| l.workload == w.workload) {
            return Decided::Refuse(Refusal::AlreadyHeld(*id));
        }
        let estimate = match self.estimate(w) {
            Ok(e) => e,
            Err(refusal) => return Decided::Refuse(refusal),
        };
        let ceiling = policy.capacity.saturating_sub(policy.margin);
        let short = estimate.resources.short_of(&ceiling);
        if !short.is_empty() {
            return Decided::Refuse(Refusal::NeverFits { short, estimate });
        }
        let defer = |reason| {
            Decided::Defer(Deferral {
                reason,
                estimate,
                waiting_on: self.leases_on(&w.machine),
                position: self.position(&w.machine, &w.workload),
            })
        };
        let observation = match self.observations.get(&w.machine) {
            None => return defer(DeferReason::NoObservation),
            Some(o) => o,
        };
        let age = now.saturating_sub(observation.at_mono_ms.max(0.0) as u64);
        if age > policy.max_observation_age_ms {
            return defer(DeferReason::StaleObservation { age_ms: age });
        }
        for (id, lease) in &self.leases {
            if lease.machine == w.machine
                && let Some(resource) = w.exclusive.iter().find(|r| lease.exclusive.contains(r))
            {
                return defer(DeferReason::ExclusiveHeld {
                    resource: resource.clone(),
                    by: *id,
                });
            }
        }
        // Passer devant une attente plus ancienne n'est permis que si c'est sûr :
        // aucune ressource exclusive en commun, une durée estimée courte, et un
        // nombre de dépassements borné pour cette attente.
        for waiter in self.ahead_of(&w.machine, &w.workload) {
            let safe = !overlaps(&waiter.exclusive, &w.exclusive)
                && estimate.duration_ms <= policy.bypass_max_ms
                && waiter.bypassed < policy.max_bypasses;
            if !safe {
                return defer(DeferReason::BehindWaiter {
                    workload: waiter.workload.clone(),
                });
            }
        }
        let available = policy
            .capacity
            .saturating_sub(self.reserved_on(&w.machine))
            .min(observation.free)
            .saturating_sub(policy.margin);
        let short = estimate.resources.short_of(&available);
        if !short.is_empty() {
            return defer(DeferReason::Insufficient {
                short,
                uncertain: estimate.basis.uncertain(),
            });
        }
        Decided::Admit(estimate)
    }

    fn enqueue(&mut self, w: &Workload, now: u64) -> bool {
        if let Some(waiter) = self.waiting.iter_mut().find(|x| x.workload == w.workload) {
            waiter.last_seen_ms = now;
            return true;
        }
        if self.waiting.len() >= MAX_WAITING {
            return false;
        }
        self.waiting.push(Waiter {
            workload: w.workload.clone(),
            machine: w.machine.clone(),
            exclusive: w.exclusive.clone(),
            last_seen_ms: now,
            bypassed: 0,
        });
        true
    }

    fn record(&mut self, kind: &str, measured: Measured) -> bool {
        if !self.history.contains_key(kind) && self.history.len() >= MAX_KINDS {
            return false;
        }
        let samples = self.history.entry(kind.to_string()).or_default();
        if samples.len() >= MAX_SAMPLES_PER_KIND {
            samples.pop_front();
        }
        samples.push_back(measured);
        true
    }
}

impl LocalAdmission {
    pub fn new() -> Self {
        Self::default()
    }

    /// Déclare (ou remplace) la politique d'une machine.
    pub fn with_machine(self, machine: impl Into<String>, policy: MachinePolicy) -> Self {
        if let Ok(mut state) = self.0.lock() {
            state.machines.insert(machine.into(), policy);
        }
        self
    }

    /// L'hôte rapporte ce qu'il voit de libre. Une observation plus ancienne que la
    /// précédente est ignorée (rend `false`).
    pub fn observe(&self, machine: &str, observation: Observation) -> bool {
        let Ok(mut state) = self.0.lock() else {
            return false;
        };
        if !observation.at_mono_ms.is_finite() || !state.machines.contains_key(machine) {
            return false;
        }
        if let Some(previous) = state.observations.get(machine)
            && previous.at_mono_ms > observation.at_mono_ms
        {
            return false;
        }
        state.observations.insert(machine.to_string(), observation);
        true
    }

    /// L'hôte verse une mesure d'une tâche de ce `kind`.
    pub fn record_measured(&self, kind: &str, measured: Measured) -> bool {
        valid_id("kind", kind).is_ok()
            && self
                .0
                .lock()
                .map(|mut state| state.record(kind, measured))
                .unwrap_or(false)
    }

    /// L'estimation qu'utiliserait l'admission, pour l'expliquer.
    pub fn estimate(&self, w: &Workload) -> Result<Estimate, Refusal> {
        let state = self.0.lock().map_err(|_| Refusal::Poisoned)?;
        state.estimate(w)
    }

    /// Ce que dirait l'hôte. Ne réserve rien, ne met rien en file, ne rend aucun bail.
    pub fn preview(&self, w: &Workload, clock: &dyn Clock) -> Preview {
        let now_mono = clock.now_mono_ms();
        let Ok(state) = self.0.lock() else {
            return Preview::Refuse(Refusal::Poisoned);
        };
        if !now_mono.is_finite() || now_mono < 0.0 {
            return Preview::Refuse(Refusal::ClockUnreliable);
        }
        let now = (now_mono as u64).max(state.last_now_ms);
        match state.decide(w, now) {
            Decided::Admit(e) => Preview::Admit(e),
            Decided::Defer(d) => Preview::Defer(d),
            Decided::Refuse(r) => Preview::Refuse(r),
        }
    }

    /// Les aperçus d'une proposition de la génération, dans l'ordre. Aucun effet.
    pub fn preview_proposal(&self, proposal: &Proposal, clock: &dyn Clock) -> Vec<Preview> {
        proposal
            .workloads
            .iter()
            .map(|w| self.preview(w, clock))
            .collect()
    }

    /// Vérifie ET réserve, sous un seul verrou : deux conversations qui demandent en
    /// même temps ne peuvent pas obtenir toutes deux la même place.
    pub fn admit(&self, w: &Workload, clock: &dyn Clock) -> Admission {
        let now_mono = clock.now_mono_ms();
        let Ok(mut guard) = self.0.lock() else {
            return Admission::Refused(Refusal::Poisoned);
        };
        let state = &mut *guard;
        let Some(now) = state.now(now_mono) else {
            return Admission::Refused(Refusal::ClockUnreliable);
        };
        state.forget_stale_waiters(now);
        match state.decide(w, now) {
            Decided::Refuse(refusal) => Admission::Refused(refusal),
            Decided::Defer(mut deferral) => {
                if !state.enqueue(w, now) {
                    return Admission::Refused(Refusal::Saturated);
                }
                deferral.position = state.position(&w.machine, &w.workload);
                Admission::Deferred(deferral)
            }
            Decided::Admit(estimate) => {
                if state.leases.len() >= MAX_LEASES {
                    return Admission::Refused(Refusal::Saturated);
                }
                let ttl = state.machines[&w.machine].lease_ttl_ms;
                // Chaque attente dépassée le compte : la famine est bornée.
                let ahead: Vec<String> = state
                    .ahead_of(&w.machine, &w.workload)
                    .iter()
                    .map(|x| x.workload.clone())
                    .collect();
                for waiter in state.waiting.iter_mut() {
                    if ahead.contains(&waiter.workload) {
                        waiter.bypassed += 1;
                    }
                }
                state.waiting.retain(|x| x.workload != w.workload);
                state.next_id += 1;
                let id = LeaseId(state.next_id);
                state.leases.insert(
                    id,
                    LeaseRecord {
                        workload: w.workload.clone(),
                        conversation: w.conversation.clone(),
                        machine: w.machine.clone(),
                        kind: w.kind.clone(),
                        estimate,
                        exclusive: w.exclusive.clone(),
                        expires_at_ms: now.saturating_add(ttl),
                        launch_claimed: false,
                        overdue: false,
                    },
                );
                Admission::Admitted(Lease {
                    origin: LeaseOrigin(Arc::downgrade(&self.0)),
                    id,
                    workload: w.workload.clone(),
                    conversation: w.conversation.clone(),
                    machine: w.machine.clone(),
                    estimate,
                    exclusive: w.exclusive.clone(),
                    granted_at_ms: now,
                })
            }
        }
    }

    fn check_origin(&self, lease: &Lease) -> Result<(), LeaseError> {
        if lease.origin.0.ptr_eq(&Arc::downgrade(&self.0)) {
            Ok(())
        } else {
            Err(LeaseError::Unknown)
        }
    }

    /// Lit la validité pour diagnostic. Ne réserve pas un lancement :
    /// seul claim_launch autorise de transmettre la charge au lanceur.
    pub fn verify(&self, lease: &Lease, clock: &dyn Clock) -> Result<(), LeaseError> {
        self.check_origin(lease)?;
        let now_mono = clock.now_mono_ms();
        let mut state = self.0.lock().map_err(|_| LeaseError::Poisoned)?;
        let now = state.now(now_mono).ok_or(LeaseError::ClockUnreliable)?;
        let record = state.leases.get(&lease.id).ok_or(LeaseError::Unknown)?;
        if record.workload != lease.workload || record.machine != lease.machine {
            return Err(LeaseError::Unknown);
        }
        if now >= record.expires_at_ms {
            return Err(LeaseError::Expired);
        }
        Ok(())
    }

    /// Reserve exactly one attempt to start a workload, before handing it to
    /// the host launcher. Success and cancellation-before-start are serialized.
    /// If launching then fails, only a host-confirmed absence releases it.
    pub fn claim_launch(&self, lease: &Lease, clock: &dyn Clock) -> Result<(), LeaseError> {
        self.check_origin(lease)?;
        let now_mono = clock.now_mono_ms();
        let mut state = self.0.lock().map_err(|_| LeaseError::Poisoned)?;
        let now = state.now(now_mono).ok_or(LeaseError::ClockUnreliable)?;
        let record = state.leases.get_mut(&lease.id).ok_or(LeaseError::Unknown)?;
        if record.launch_claimed {
            return Err(LeaseError::LaunchClaimed);
        }
        if now >= record.expires_at_ms {
            return Err(LeaseError::Expired);
        }
        record.launch_claimed = true;
        Ok(())
    }

    /// An owner cancellation can release a reservation only if no host launch
    /// was claimed. A started or uncertain work item stays charged until exit.
    pub fn cancel_unstarted(&self, lease: &Lease) -> Result<Released, LeaseError> {
        self.check_origin(lease)?;
        let mut state = self.0.lock().map_err(|_| LeaseError::Poisoned)?;
        let record = state.leases.get(&lease.id).ok_or(LeaseError::Unknown)?;
        if record.launch_claimed {
            return Err(LeaseError::LaunchClaimed);
        }
        let freed = record.estimate.resources;
        state.leases.remove(&lease.id);
        Ok(Released {
            id: lease.id,
            freed,
            measured_recorded: false,
        })
    }

    /// Prolonge un bail encore tenu (même en retard : le processus tourne).
    pub fn renew(&self, lease: &Lease, clock: &dyn Clock) -> Result<(), LeaseError> {
        self.check_origin(lease)?;
        let now_mono = clock.now_mono_ms();
        let mut guard = self.0.lock().map_err(|_| LeaseError::Poisoned)?;
        let state = &mut *guard;
        let now = state.now(now_mono).ok_or(LeaseError::ClockUnreliable)?;
        let ttl = state
            .machines
            .get(&lease.machine)
            .map(|p| p.lease_ttl_ms)
            .ok_or(LeaseError::Unknown)?;
        let record = state.leases.get_mut(&lease.id).ok_or(LeaseError::Unknown)?;
        record.expires_at_ms = now.saturating_add(ttl);
        record.overdue = false;
        Ok(())
    }

    /// Libère sur une sortie de processus que l'HÔTE a constatée. Consomme le bail.
    /// `measured`, si fourni, entre dans l'historique comme mesure.
    pub fn release_confirmed(
        &self,
        lease: Lease,
        measured: Option<Measured>,
    ) -> Result<Released, LeaseError> {
        self.check_origin(&lease)?;
        let mut state = self.0.lock().map_err(|_| LeaseError::Poisoned)?;
        let record = state.leases.remove(&lease.id).ok_or(LeaseError::Unknown)?;
        let measured_recorded = measured.is_some_and(|m| state.record(&record.kind, m));
        Ok(Released {
            id: lease.id,
            freed: record.estimate.resources,
            measured_recorded,
        })
    }

    /// Passe sur les baux expirés : seul un processus constaté `Exited` libère.
    pub fn reap(&self, probe: &dyn ProcessProbe, clock: &dyn Clock) -> Reaped {
        let now_mono = clock.now_mono_ms();
        let mut report = Reaped::default();
        let Ok(mut state) = self.0.lock() else {
            return report;
        };
        let Some(now) = state.now(now_mono) else {
            return report;
        };
        let expired: Vec<LeaseId> = state
            .leases
            .iter()
            .filter(|(_, l)| now >= l.expires_at_ms)
            .map(|(id, _)| *id)
            .collect();
        for id in expired {
            let workload = state.leases[&id].workload.clone();
            match probe.state(id, &workload) {
                ProcessState::Exited => {
                    state.leases.remove(&id);
                    report.freed.push(id);
                }
                other => {
                    if let Some(record) = state.leases.get_mut(&id) {
                        record.overdue = true;
                    }
                    report.kept.push((id, other));
                }
            }
        }
        report
    }

    /// L'état d'une machine, pour l'expliquer.
    pub fn report(&self, machine: &str) -> Option<MachineReport> {
        let state = self.0.lock().ok()?;
        let policy = *state.machines.get(machine)?;
        Some(MachineReport {
            policy,
            reserved: state.reserved_on(machine),
            observation: state.observations.get(machine).copied(),
            leases: state
                .leases
                .iter()
                .filter(|(_, l)| l.machine == machine)
                .map(|(id, l)| LeaseView {
                    id: *id,
                    workload: l.workload.clone(),
                    conversation: l.conversation.clone(),
                    estimate: l.estimate,
                    overdue: l.overdue,
                })
                .collect(),
            waiting: state
                .waiting
                .iter()
                .filter(|w| w.machine == machine)
                .map(|w| w.workload.clone())
                .collect(),
        })
    }
}
