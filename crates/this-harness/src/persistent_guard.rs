//! # Garde du harnais persistant : identité, limites, arrêt
//!
//! Un harnais qui vit longtemps (au-delà d'un tour, d'une fenêtre, d'une présence
//! humaine) pose trois questions qu'un run court n'a pas à se poser :
//!
//! - **Identité** — au nom de qui agit-il *maintenant* ? L'hôte authentifie ; le
//!   harnais ne fabrique ni ne devine une identité. La garde est liée à UN hôte
//!   et à UNE identité ([`HostIdentity`]), relue avant chaque appel.
//! - **Limites** — combien d'appels, pendant combien de temps ? Les deux bornes
//!   sont obligatoires, finies et plafonnées ([`GuardLimits`]) : « sans borne »
//!   n'est pas une valeur représentable.
//! - **Arrêt** — peut-on l'arrêter *et rester arrêté* ? Une révocation, un arrêt
//!   de l'hôte ou le coupe-circuit ([`KillSwitch`]) **verrouillent** la garde :
//!   plus aucun appel n'atteint le port, même si l'hôte redit « actif » ensuite.
//!
//! ## Ce que c'est
//!
//! [`PersistentGuard`] est un [`Toolbox`] qui en enveloppe un autre. Tout appel
//! (les cinq entrées du port : `call`, `call_with_cancel`, `call_with_context`,
//! `call_with_executor`, `call_nested`) passe par la même vérification, **avant**
//! de toucher l'outillage enveloppé. Un refus est un [`Outcome::refused`] au motif
//! stable (`persistent_guard.<code>`), jamais un silence.
//!
//! ## Ce que la garde ne fait pas
//!
//! - **Elle n'authentifie pas.** [`PersistentHost::identity`] est la parole de
//!   l'hôte ; la garde vérifie qu'elle n'a pas changé, pas qu'elle est vraie.
//! - **Elle ne stocke rien.** L'état de révocation vit chez l'hôte et se relit ;
//!   les compteurs sont en mémoire et meurent avec la garde. Une garde reconstruite
//!   repart de zéro : c'est à l'hôte de ne pas la reconstruire pour une identité
//!   qu'il a révoquée (il le dit par [`PersistentHost::standing`], relu à la liaison).
//! - **Elle n'étend aucun droit.** Le plafond ([`Grants`]) ne fait que retirer :
//!   la surface et les appels sont filtrés selon le plafond et l’outillage.
//!   Ne publie pas d’autorisations dynamiques : elles remplaceraient un refus
//!   installé sur le harnais. L'hôte doit installer ses propres autorisations.
//! - **Elle n'interrompt pas un appel en vol.** La vérification précède l'appel ;
//!   un effet déjà parti n'est pas rappelé. Les sous-appels que l’outil voudrait
//!   déléguer à un port non lié sont refusés : cette garde n’est pas encore
//!   un adaptateur pour les pipelines à outils dynamiques. Les travaux *différés* connus sont, eux,
//!   annulés au verrouillage ([`Toolbox::cancel_deferred`]), et contrôlés de
//!   nouveau lorsqu’un ticket arrive. Annuler un ticket n’est pas une preuve
//!   qu’aucun effet n’a déjà eu lieu.
//!
//! ## Câblage
//!
//! Opt-in : l'hôte enveloppe explicitement son outillage avant de construire
//! le harnais. Rien n'est installé par défaut. L'identité et l'époque
//! doivent représenter le véritable contexte autorisé de l'hôte (y compris
//! un changement d'espace de travail) ; la garde ne le déduit pas d'un nom.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use async_trait::async_trait;
use this_agent::cite::SeenLedger;
use this_agent::substrate::{Grants, Verdict};

use super::{
    Cancel, Clock, Declaration, Outcome, ToolCall, ToolCallContext, ToolExecution, ToolExecutor,
    ToolSpec, Toolbox,
};

/// Plafond dur du nombre d'appels qu'une garde peut admettre.
pub const MAX_CALLS_CEILING: u32 = 10_000;

/// Plafond dur de la durée de vie d'une garde : 24 h, en millisecondes.
pub const MAX_BUDGET_MS_CEILING: u64 = 24 * 60 * 60 * 1_000;

/// Longueur maximale d'un motif recopié de l'hôte dans un refus.
pub const MAX_REASON_CHARS: usize = 240;

/// Préfixe des motifs de refus de la garde (`persistent_guard.<code>`).
pub const REFUSAL_PREFIX: &str = "persistent_guard.";

/// L'identité que l'HÔTE a authentifiée. Le harnais ne la fabrique jamais.
///
/// `epoch` est la génération de l'authentification : une ré-authentification
/// (même après révocation) change d'époque, donc une ancienne garde ne se remet
/// pas à servir la nouvelle session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostIdentity {
    /// L'hôte qui porte cette identité : sa portée.
    pub host: String,
    /// Le sujet authentifié par cet hôte.
    pub principal: String,
    /// La génération de l'authentification.
    pub epoch: u64,
}

/// Ce que l'hôte dit d'une identité, à l'instant de la question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// L'identité peut agir.
    Active,
    /// L'hôte a arrêté ce harnais (motif).
    Stopped(String),
    /// L'hôte a révoqué cette identité (motif).
    Revoked(String),
}

/// Le port par lequel la garde interroge l'hôte. Synchrone et relu à chaque
/// appel : aucune réponse n'est mise en cache, et il n'y a aucun point de
/// suspension entre la vérification et l'appel au port.
pub trait PersistentHost {
    /// L'identité authentifiée MAINTENANT, ou `None` si l'hôte ne peut plus
    /// l'attester (session fermée, jeton expiré) : la garde refuse alors.
    fn identity(&self) -> Option<HostIdentity>;

    /// L'état de cette identité MAINTENANT.
    fn standing(&self, identity: &HostIdentity) -> Standing;
}

/// Le coupe-circuit local : une main le déclenche, la garde le lit avant chaque
/// appel. Sans retour arrière — il n'existe pas de `reset`.
#[derive(Clone, Default)]
pub struct KillSwitch(Rc<RefCell<Option<String>>>);

impl KillSwitch {
    pub fn new() -> Self {
        Self::default()
    }

    /// Déclenche l'arrêt. Le PREMIER motif est gardé : un second déclenchement
    /// ne réécrit pas l'histoire.
    pub fn trip(&self, reason: impl Into<String>) {
        let mut slot = self.0.borrow_mut();
        if slot.is_none() {
            *slot = Some(reason.into());
        }
    }

    /// Le motif du déclenchement, s'il a eu lieu.
    pub fn tripped(&self) -> Option<String> {
        self.0.borrow().clone()
    }
}

/// Les bornes d'une garde. Les deux sont obligatoires : le type ne sait pas dire
/// « illimité ».
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuardLimits {
    max_calls: u32,
    budget_ms: u64,
}

impl GuardLimits {
    /// `max_calls` dans `1..=MAX_CALLS_CEILING`, `budget_ms` dans
    /// `1..=MAX_BUDGET_MS_CEILING` ; sinon un refus [`Refusal::LimitsInvalid`].
    pub fn new(max_calls: u32, budget_ms: u64) -> Result<Self, Denial> {
        if max_calls == 0 || max_calls > MAX_CALLS_CEILING {
            return Err(Denial::new(
                Refusal::LimitsInvalid,
                format!("max_calls doit être dans 1..={MAX_CALLS_CEILING}, reçu {max_calls}"),
            ));
        }
        if budget_ms == 0 || budget_ms > MAX_BUDGET_MS_CEILING {
            return Err(Denial::new(
                Refusal::LimitsInvalid,
                format!("budget_ms doit être dans 1..={MAX_BUDGET_MS_CEILING}, reçu {budget_ms}"),
            ));
        }
        Ok(Self {
            max_calls,
            budget_ms,
        })
    }

    pub fn max_calls(&self) -> u32 {
        self.max_calls
    }

    pub fn budget_ms(&self) -> u64 {
        self.budget_ms
    }
}

/// Pourquoi la garde refuse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Bornes hors plage à la construction.
    LimitsInvalid,
    /// L'hôte n'atteste aucune identité.
    Unauthenticated,
    /// L'identité attestée est celle d'un autre hôte.
    ForeignHost,
    /// L'identité attestée n'est plus celle de la liaison (sujet ou époque).
    IdentityChanged,
    /// L'hôte a révoqué l'identité.
    Revoked,
    /// L'hôte a arrêté le harnais.
    Stopped,
    /// Le coupe-circuit local est déclenché.
    KillSwitch,
    /// L'horloge monotone a reculé ou n'est pas un nombre fini.
    ClockUnreliable,
    /// Le budget de temps est épuisé.
    TimeBudget,
    /// Le budget d'appels est épuisé.
    CallBudget,
    /// Le run est déjà annulé.
    Cancelled,
    /// L'outil n'est pas accordé (plafond de la garde ou autorisations de l'outillage).
    NotGranted,
}

impl Refusal {
    /// Le code stable, suffixe du motif `persistent_guard.<code>`.
    pub fn code(&self) -> &'static str {
        match self {
            Refusal::LimitsInvalid => "limits_invalid",
            Refusal::Unauthenticated => "unauthenticated",
            Refusal::ForeignHost => "foreign_host",
            Refusal::IdentityChanged => "identity_changed",
            Refusal::Revoked => "revoked",
            Refusal::Stopped => "stopped",
            Refusal::KillSwitch => "kill_switch",
            Refusal::ClockUnreliable => "clock_unreliable",
            Refusal::TimeBudget => "time_budget",
            Refusal::CallBudget => "call_budget",
            Refusal::Cancelled => "cancelled",
            Refusal::NotGranted => "not_granted",
        }
    }

    /// Ce refus est-il DÉFINITIF pour cette garde ? Tout l'est, sauf ce qui ne
    /// concerne qu'un appel (outil non accordé) ou qu'un run (annulation).
    pub fn latches(&self) -> bool {
        !matches!(self, Refusal::Cancelled | Refusal::NotGranted)
    }
}

/// Un refus et son explication.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Denial {
    pub refusal: Refusal,
    pub reason: String,
}

impl Denial {
    fn new(refusal: Refusal, reason: impl Into<String>) -> Self {
        let reason: String = reason.into();
        Self {
            refusal,
            reason: reason.chars().take(MAX_REASON_CHARS).collect(),
        }
    }

    /// Le motif stable : identique pour la même cause, quel que soit l'appel.
    pub fn motif(&self) -> String {
        format!("{REFUSAL_PREFIX}{}", self.refusal.code())
    }

    fn outcome(&self, call: &ToolCall) -> Outcome {
        Outcome::refused(
            format!(
                "« {} » refusé par la garde persistante ({}) : {}",
                call.name,
                self.refusal.code(),
                self.reason
            ),
            self.motif(),
        )
    }
}

impl std::fmt::Display for Denial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} : {}", self.motif(), self.reason)
    }
}

impl std::error::Error for Denial {}

/// Ce qu'une garde a fait, lisible sans la consommer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuardReport {
    /// L'identité de la liaison.
    pub identity: HostIdentity,
    /// Appels transmis au port.
    pub admitted: u32,
    /// Appels refusés avant le port.
    pub refused: u32,
    /// Appels encore admissibles sur le budget.
    pub remaining_calls: u32,
    /// Le refus définitif, si la garde est verrouillée.
    pub latched: Option<Denial>,
}

/// Le [`Toolbox`] gardé. Voir la documentation du module.
pub struct PersistentGuard {
    inner: Rc<dyn Toolbox>,
    host: Rc<dyn PersistentHost>,
    clock: Rc<dyn Clock>,
    kill: KillSwitch,
    identity: HostIdentity,
    ceiling: Grants,
    limits: GuardLimits,
    started_mono_ms: f64,
    last_mono_ms: Cell<f64>,
    admitted: Cell<u32>,
    refused: Cell<u32>,
    latched: RefCell<Option<Denial>>,
    /// Tickets des travaux différés lancés à travers la garde, à annuler au
    /// verrouillage. Borné par `max_calls` : au plus un ticket par appel admis.
    tickets: RefCell<Vec<String>>,
}

impl PersistentGuard {
    /// Lie une garde à l'identité que `host` atteste MAINTENANT pour `expected_host`.
    ///
    /// Refuse (sans construire) si l'hôte n'atteste rien, atteste l'identité d'un
    /// autre hôte ou un sujet vide, si l'identité est déjà arrêtée ou révoquée, si
    /// le coupe-circuit est déjà déclenché, ou si l'horloge n'est pas lisible.
    ///
    /// `ceiling` est le plafond d'outils : seul ce qu'il accorde peut passer, et
    /// il ne s'ajoute à rien. Enrober un outillage n'installe pas de
    /// nouvelle autorisation dans le harnais.
    pub fn bind(
        inner: Rc<dyn Toolbox>,
        host: Rc<dyn PersistentHost>,
        clock: Rc<dyn Clock>,
        kill: KillSwitch,
        expected_host: &str,
        ceiling: Grants,
        limits: GuardLimits,
    ) -> Result<Self, Denial> {
        let identity = host.identity().ok_or_else(|| {
            Denial::new(Refusal::Unauthenticated, "l'hôte n'atteste aucune identité")
        })?;
        if identity.host != expected_host {
            return Err(Denial::new(
                Refusal::ForeignHost,
                format!(
                    "identité portée par « {} », garde liée à « {expected_host} »",
                    identity.host
                ),
            ));
        }
        if identity.principal.trim().is_empty() {
            return Err(Denial::new(
                Refusal::Unauthenticated,
                "l'identité attestée n'a pas de sujet",
            ));
        }
        let started = clock.now_mono_ms();
        if !started.is_finite() {
            return Err(Denial::new(
                Refusal::ClockUnreliable,
                "horloge monotone illisible à la liaison",
            ));
        }
        let guard = Self {
            inner,
            host,
            clock,
            kill,
            identity,
            ceiling,
            limits,
            started_mono_ms: started,
            last_mono_ms: Cell::new(started),
            admitted: Cell::new(0),
            refused: Cell::new(0),
            latched: RefCell::new(None),
            tickets: RefCell::new(Vec::new()),
        };
        guard.standing()?;
        Ok(guard)
    }

    /// L'identité de la liaison.
    pub fn identity(&self) -> &HostIdentity {
        &self.identity
    }

    /// Les bornes de la liaison.
    pub fn limits(&self) -> GuardLimits {
        self.limits
    }

    /// Revérifie MAINTENANT identité, arrêt et temps, sans consommer d'appel.
    ///
    /// Un hôte l'appelle juste après avoir révoqué ou déclenché le coupe-circuit :
    /// la garde se verrouille tout de suite et annule les travaux différés connus,
    /// au lieu d'attendre le prochain appel du modèle.
    pub fn enforce(&self) -> Result<(), Denial> {
        self.standing()
    }

    /// Le bilan courant.
    pub fn report(&self) -> GuardReport {
        GuardReport {
            identity: self.identity.clone(),
            admitted: self.admitted.get(),
            refused: self.refused.get(),
            remaining_calls: self.limits.max_calls.saturating_sub(self.admitted.get()),
            latched: self.latched.borrow().clone(),
        }
    }

    /// La garde est-elle définitivement arrêtée ?
    pub fn is_latched(&self) -> bool {
        self.latched.borrow().is_some()
    }

    /// Verrouille (si le refus est définitif) et annule les travaux différés.
    fn deny(&self, denial: Denial) -> Denial {
        if denial.refusal.latches() && self.latched.borrow().is_none() {
            *self.latched.borrow_mut() = Some(denial.clone());
            let tickets = std::mem::take(&mut *self.tickets.borrow_mut());
            for ticket in tickets {
                self.inner.cancel_deferred(&ticket);
            }
        }
        denial
    }

    /// Identité, arrêt, horloge, budget de temps — dans cet ordre, à chaque fois.
    fn standing(&self) -> Result<(), Denial> {
        if let Some(denial) = self.latched.borrow().clone() {
            return Err(denial);
        }
        if let Some(reason) = self.kill.tripped() {
            return Err(self.deny(Denial::new(Refusal::KillSwitch, reason)));
        }
        let Some(now) = self.host.identity() else {
            return Err(self.deny(Denial::new(
                Refusal::Unauthenticated,
                "l'hôte n'atteste plus d'identité",
            )));
        };
        if now.host != self.identity.host {
            return Err(self.deny(Denial::new(
                Refusal::ForeignHost,
                format!(
                    "identité portée par « {} », garde liée à « {} »",
                    now.host, self.identity.host
                ),
            )));
        }
        if now != self.identity {
            return Err(self.deny(Denial::new(
                Refusal::IdentityChanged,
                "l'identité attestée n'est plus celle de la liaison",
            )));
        }
        match self.host.standing(&self.identity) {
            Standing::Active => {}
            Standing::Stopped(reason) => {
                return Err(self.deny(Denial::new(Refusal::Stopped, reason)));
            }
            Standing::Revoked(reason) => {
                return Err(self.deny(Denial::new(Refusal::Revoked, reason)));
            }
        }
        let mono = self.clock.now_mono_ms();
        if !mono.is_finite() || mono < self.last_mono_ms.get() {
            return Err(self.deny(Denial::new(
                Refusal::ClockUnreliable,
                "l'horloge monotone a reculé ou n'est pas lisible",
            )));
        }
        self.last_mono_ms.set(mono);
        if mono - self.started_mono_ms >= self.limits.budget_ms as f64 {
            return Err(self.deny(Denial::new(
                Refusal::TimeBudget,
                format!("budget de {} ms épuisé", self.limits.budget_ms),
            )));
        }
        Ok(())
    }

    /// L'outil est-il accordé par le plafond ET par l'outillage enveloppé ?
    fn granted(&self, tool: &str) -> Result<(), String> {
        if let Verdict::Refuse(reason) = self.ceiling.allows(tool) {
            return Err(reason);
        }
        if let Some(inner) = self.inner.grants()
            && let Verdict::Refuse(reason) = inner.allows(tool)
        {
            return Err(reason);
        }
        Ok(())
    }

    /// La décision complète pour UN appel. `Ok` consomme une unité du budget.
    fn admit(&self, call: &ToolCall, cancel: Option<&Cancel>) -> Result<(), Denial> {
        let verdict = self.standing().and_then(|()| {
            if cancel.is_some_and(Cancel::is_cancelled) {
                return Err(Denial::new(Refusal::Cancelled, "le run est annulé"));
            }
            // Avant le budget : un appel non accordé ne consomme rien.
            self.granted(&call.name)
                .map_err(|reason| Denial::new(Refusal::NotGranted, reason))?;
            if self.admitted.get() >= self.limits.max_calls {
                return Err(self.deny(Denial::new(
                    Refusal::CallBudget,
                    format!("budget de {} appels épuisé", self.limits.max_calls),
                )));
            }
            Ok(())
        });
        match verdict {
            Ok(()) => {
                // Compté AVANT l'appel : un outil qui échoue ou panique a consommé.
                self.admitted.set(self.admitted.get() + 1);
                Ok(())
            }
            Err(denial) => {
                self.refused.set(self.refused.get().saturating_add(1));
                Err(denial)
            }
        }
    }

    /// A returned deferred ticket can appear after the stop signal even if no
    /// one polled enforce() while the launch was in flight. Never forward it
    /// as pending in that case, and never describe the original call as absent.
    fn track(&self, call: &ToolCall, cancel: Option<&Cancel>, outcome: Outcome) -> Outcome {
        if outcome.refused.is_none()
            && outcome.failed.is_none()
            && let Some(ticket) = &outcome.deferred
        {
            // Reserve the returned ticket before checking standing so a
            // latched denial drains it together with earlier suspended work.
            let latched = self.latched.borrow().clone();
            if let Some(denial) = latched {
                self.inner.cancel_deferred(ticket);
                return Self::deferred_refusal(denial, call);
            }
            {
                let mut tickets = self.tickets.borrow_mut();
                if !tickets.contains(ticket) {
                    tickets.push(ticket.clone());
                }
            }
            if let Err(denial) = self.standing() {
                return Self::deferred_refusal(denial, call);
            }
            if cancel.is_some_and(Cancel::is_cancelled) {
                self.cancel_deferred(ticket);
                return Self::deferred_refusal(
                    Denial::new(Refusal::Cancelled, "le run est annulé"),
                    call,
                );
            }
        }
        outcome
    }

    fn deferred_refusal(denial: Denial, call: &ToolCall) -> Outcome {
        Outcome::refused(
            format!(
                "« {} » : arrêt demandé pour le travail différé ({}). Des effets peuvent avoir déjà eu lieu.",
                call.name,
                denial.refusal.code()
            ),
            denial.motif(),
        )
    }
}

// An untrusted composite can choose the target passed to ToolExecutor::call.
// It therefore must not receive the raw executor of this run. A separate
// explicitly bound child adapter is required before delegated tools can run.
struct RejectUnboundNested<'a>(&'a PersistentGuard);

#[async_trait(?Send)]
impl ToolExecutor for RejectUnboundNested<'_> {
    async fn call(&self, _: &dyn Toolbox, call: &ToolCall, cancel: &Cancel) -> ToolExecution {
        self.0.refused.set(self.0.refused.get().saturating_add(1));
        let cancelled = cancel.is_cancelled();
        let denial = if cancelled {
            Denial::new(Refusal::Cancelled, "le run est annulé")
        } else {
            Denial::new(
                Refusal::NotGranted,
                "le port enfant n’est pas lié à cette garde",
            )
        };
        ToolExecution {
            outcome: denial.outcome(call),
            needs_human: false,
            interrupted: cancelled,
        }
    }
}

#[async_trait(?Send)]
impl Toolbox for PersistentGuard {
    /// La surface de l'outillage enveloppé, moins ce que le plafond ou ses
    /// propres autorisations refusent. Vide dès que la garde est arrêtée.
    fn specs(&self) -> Vec<ToolSpec> {
        if self.standing().is_err() {
            return Vec::new();
        }
        self.inner
            .specs()
            .into_iter()
            .filter(|spec| self.granted(&spec.name).is_ok())
            .collect()
    }

    /// Le minimum du délai de l'outillage et du temps restant au budget : la
    /// garde ne relâche jamais une borne.
    fn tool_timeout_ms(&self, call: &ToolCall) -> Option<u64> {
        // Harness queries this before transferring the call to this guard.
        // Refresh monotonic time now instead of using the prior admission.
        if self.standing().is_err() {
            return Some(0);
        }
        let elapsed = self.last_mono_ms.get() - self.started_mono_ms;
        let remaining = (self.limits.budget_ms as f64 - elapsed).max(0.0).floor() as u64;
        Some(match self.inner.tool_timeout_ms(call) {
            Some(inner) => inner.min(remaining),
            None => remaining,
        })
    }

    fn declarations(&self) -> Vec<Declaration> {
        self.inner.declarations()
    }

    fn unknown_tool_hint(&self, call: &ToolCall) -> Option<String> {
        if self.is_latched() {
            return None;
        }
        self.inner.unknown_tool_hint(call)
    }

    /// Preserve any static host authorization in Harness::with_grants. The
    /// runtime treats a dynamic set as overriding that host set, not as an
    /// intersection. Inner grants are still enforced in granted()/specs().
    fn grants(&self) -> Option<Grants> {
        None
    }

    /// Arrêter reste toujours permis, même garde verrouillée.
    fn cancel_deferred(&self, ticket: &str) {
        self.tickets.borrow_mut().retain(|known| known != ticket);
        self.inner.cancel_deferred(ticket);
    }

    fn vus(&self) -> Option<Rc<RefCell<SeenLedger>>> {
        self.inner.vus()
    }

    async fn call(&self, call: &ToolCall) -> Outcome {
        if let Err(refus) = self.admit(call, None) {
            return refus.outcome(call);
        }
        self.track(call, None, self.inner.call(call).await)
    }

    async fn call_with_cancel(&self, call: &ToolCall, cancel: &Cancel) -> Outcome {
        if let Err(refus) = self.admit(call, Some(cancel)) {
            return refus.outcome(call);
        }
        self.track(
            call,
            Some(cancel),
            self.inner.call_with_cancel(call, cancel).await,
        )
    }

    async fn call_with_context(
        &self,
        call: &ToolCall,
        cancel: &Cancel,
        context: &ToolCallContext<'_>,
    ) -> Outcome {
        if let Err(refus) = self.admit(call, Some(cancel)) {
            return refus.outcome(call);
        }
        self.track(
            call,
            Some(cancel),
            self.inner.call_with_context(call, cancel, context).await,
        )
    }

    async fn call_with_executor(
        &self,
        call: &ToolCall,
        cancel: &Cancel,
        context: &ToolCallContext<'_>,
        _executor: &dyn ToolExecutor,
    ) -> Outcome {
        if let Err(refus) = self.admit(call, Some(cancel)) {
            return refus.outcome(call);
        }
        self.track(
            call,
            Some(cancel),
            self.inner
                .call_with_executor(call, cancel, context, &RejectUnboundNested(self))
                .await,
        )
    }

    async fn call_nested(
        &self,
        call: &ToolCall,
        cancel: &Cancel,
        parent: Option<&ToolCallContext<'_>>,
    ) -> Outcome {
        if let Err(refus) = self.admit(call, Some(cancel)) {
            return refus.outcome(call);
        }
        self.track(
            call,
            Some(cancel),
            self.inner.call_nested(call, cancel, parent).await,
        )
    }
}
