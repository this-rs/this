//! # Desktop control consent — the grant store behind the Atelier's direct control of a Mac
//!
//! RFC `c054153b` ("Contrôle direct du bureau") asks for four desktop capabilities, each
//! with its own consent, scope and lifetime. This module is the **pure decision core**:
//! it holds the grants the person gave, answers "may this module do this to this target
//! now?", and lets a grant be revoked while an action is already running.
//!
//! The rules, all fail-closed:
//!
//! - **Unknown capability refused first.** A wire name that is not one of
//!   [`DesktopCapability::ALL`] is refused by [`DesktopCapability::parse`] before any grant
//!   is looked at, so no consent is ever asked for it.
//! - **Default deny.** No grant for `(module, capability)` means [`Refusal::NoGrant`].
//!   Nothing here is an implicit agreement.
//! - **Scope.** A grant names the targets it covers (bundle ids for `Observe` and `Act`,
//!   command names or path prefixes for `ShellExec` and `FilesWrite`). An empty scope
//!   covers nothing.
//! - **Lifetime.** A grant may carry an expiry in milliseconds; at or after it, the grant
//!   is refused as [`Refusal::Expired`].
//! - **Revocation interrupts.** An [`Ticket`] is issued per authorised action. Revoking a
//!   grant makes every ticket issued under it dead, so a long action checks
//!   [`DesktopConsent::is_live`] between steps and stops, not only the next request.
//!
//! No OS call happens here. The shell (the macOS helper, later) asks the person, stores the
//! answer with [`DesktopConsent::grant`], and checks every step with this module.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// The four desktop capabilities of the RFC. Ordered from least to most powerful.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesktopCapability {
    /// Read the screen and the structure of the windows of the scoped apps.
    Observe,
    /// Click and type in the scoped apps.
    Act,
    /// Run a shell command. Scope: the command names allowed.
    ShellExec,
    /// Write a file. Scope: the path prefixes allowed.
    FilesWrite,
}

impl DesktopCapability {
    pub const ALL: [DesktopCapability; 4] = [
        DesktopCapability::Observe,
        DesktopCapability::Act,
        DesktopCapability::ShellExec,
        DesktopCapability::FilesWrite,
    ];

    /// The name a module uses on the wire.
    pub fn wire_name(self) -> &'static str {
        match self {
            DesktopCapability::Observe => "desktop.observe",
            DesktopCapability::Act => "desktop.act",
            DesktopCapability::ShellExec => "desktop.shell_exec",
            DesktopCapability::FilesWrite => "desktop.files_write",
        }
    }

    /// Reads a wire name. `None` for anything the bridge does not know: such a request is
    /// refused before consent is consulted.
    pub fn parse(name: &str) -> Option<DesktopCapability> {
        DesktopCapability::ALL
            .into_iter()
            .find(|capability| capability.wire_name() == name)
    }
}

/// Why an authorisation was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The wire name is not a desktop capability of the RFC.
    UnknownCapability,
    /// The person never granted this capability to this module, or revoked it.
    NoGrant,
    /// The grant existed but its lifetime is over.
    Expired,
    /// The grant exists and is live, but the target is not in its scope.
    OutOfScope,
}

/// Proof that one action was authorised under one grant. It stops being live as soon as
/// that grant is revoked or expires.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ticket {
    module: String,
    capability: DesktopCapability,
    grant_id: u64,
}

impl Ticket {
    pub fn module(&self) -> &str {
        &self.module
    }

    pub fn capability(&self) -> DesktopCapability {
        self.capability
    }
}

#[derive(Clone, Debug)]
struct Grant {
    id: u64,
    targets: BTreeSet<String>,
    expires_at_ms: Option<u64>,
}

impl Grant {
    fn expired_at(&self, now_ms: u64) -> bool {
        self.expires_at_ms.is_some_and(|at| now_ms >= at)
    }
}

/// Une question posée à la personne, en attente de sa réponse.
///
/// Sa seule raison d'être : un refus [`Refusal::NoGrant`] n'est pas une fin, c'est une
/// question qui n'a pas encore été posée. Sans cette file, une capacité que l'application
/// sait tenir reste inatteignable **même quand la personne veut l'accorder** — mesuré le
/// 01/12/2026 : l'agent refusait `adb connect` sur `ShellExec` et aucune surface ne
/// permettait de l'autoriser, ni en attente ni accordée.
///
/// Une question n'accorde rien : elle rend un refus actionnable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    /// L'identifiant que la réponse humaine rappellera. Rejouer la même demande le rend
    /// tel quel, il n'y a jamais deux questions identiques.
    pub id: u64,
    pub module: String,
    pub capability: DesktopCapability,
    /// La cible demandée — un nom de programme pour `ShellExec`, un chemin pour
    /// `FilesWrite`. C'est exactement ce que la personne verra et accordera.
    pub target: String,
    /// Sans réponse à cette échéance, la question cesse d'en être une : c'est un refus.
    /// Jamais un accord silencieux.
    pub expires_at_ms: u64,
}

/// Ce qu'une réponse a produit. La personne doit pouvoir lire l'effet de son geste.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Accordé, pour ce `(module, capacité, cible)` seulement, jusqu'à `until_ms`.
    Accordee { until_ms: Option<u64> },
    /// Refusé : la question disparaît, aucun droit n'existe.
    Refusee,
    /// La question avait expiré, ou n'a jamais existé : rien n'a été accordé.
    Perimee,
}

/// The grants the person gave. Pure state: the caller persists it and decides when to
/// call it.
#[derive(Debug, Default)]
pub struct DesktopConsent {
    grants: BTreeMap<(String, DesktopCapability), Grant>,
    next_id: u64,
    pending: Vec<Pending>,
}

impl DesktopConsent {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records the person's agreement. A new grant replaces the previous one for the same
    /// `(module, capability)`, and the replaced grant's tickets die with it.
    pub fn grant<I, S>(
        &mut self,
        module: &str,
        capability: DesktopCapability,
        targets: I,
        expires_at_ms: Option<u64>,
    ) where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.next_id += 1;
        let grant = Grant {
            id: self.next_id,
            targets: targets.into_iter().map(Into::into).collect(),
            expires_at_ms,
        };
        self.grants.insert((module.to_owned(), capability), grant);
    }

    /// Authorises one action on one target. Checks, in order: the grant exists, it has
    /// not expired, the target is in its scope. An expired grant is removed.
    pub fn authorize(
        &mut self,
        module: &str,
        capability: DesktopCapability,
        target: &str,
        now_ms: u64,
    ) -> Result<Ticket, Refusal> {
        let key = (module.to_owned(), capability);
        let grant = self.grants.get(&key).ok_or(Refusal::NoGrant)?;
        if grant.expired_at(now_ms) {
            self.grants.remove(&key);
            return Err(Refusal::Expired);
        }
        if !grant.targets.contains(target) {
            return Err(Refusal::OutOfScope);
        }
        Ok(Ticket {
            module: module.to_owned(),
            capability,
            grant_id: grant.id,
        })
    }

    /// Whether the grant under `ticket` still stands. A caller running a multi-step action
    /// checks this before each step.
    pub fn is_live(&self, ticket: &Ticket, now_ms: u64) -> bool {
        self.grants
            .get(&(ticket.module.clone(), ticket.capability))
            .is_some_and(|grant| grant.id == ticket.grant_id && !grant.expired_at(now_ms))
    }

    /// Revokes one capability of one module. Its tickets die at once. Returns whether a
    /// grant was removed.
    pub fn revoke(&mut self, module: &str, capability: DesktopCapability) -> bool {
        self.grants
            .remove(&(module.to_owned(), capability))
            .is_some()
    }

    /// Revokes every capability of one module.
    pub fn revoke_module(&mut self, module: &str) {
        self.grants.retain(|(owner, _), _| owner != module);
    }

    /// The kill switch: every grant of every module is removed.
    pub fn revoke_all(&mut self) {
        self.grants.clear();
    }

    /// Dépose une QUESTION pour une cible hors de ce qui est accordé.
    ///
    /// Rejouer la même demande ne crée pas de seconde question : elle rend l'identifiant de
    /// celle qui attend déjà. Un agent qui boucle sur la même commande ne doit pas noyer la
    /// personne sous les doublons.
    ///
    /// Ne pose aucun droit. `ttl_ms` borne la question dans le temps : passé ce délai, elle
    /// n'existe plus et reste un refus.
    pub fn request(
        &mut self,
        module: &str,
        capability: DesktopCapability,
        target: &str,
        now_ms: u64,
        ttl_ms: u64,
    ) -> u64 {
        if let Some(deja) = self
            .pending
            .iter()
            .find(|p| {
                p.module == module
                    && p.capability == capability
                    && p.target == target
                    && now_ms < p.expires_at_ms
            })
            .map(|p| p.id)
        {
            return deja;
        }
        self.next_id += 1;
        let id = self.next_id;
        self.pending.push(Pending {
            id,
            module: module.to_owned(),
            capability,
            target: target.to_owned(),
            expires_at_ms: now_ms.saturating_add(ttl_ms),
        });
        id
    }

    /// Les questions qui attendent encore. Celles dont l'échéance est passée sont retirées
    /// au passage : une question périmée qui traînerait serait un accord qu'on croit donné.
    pub fn pending(&mut self, now_ms: u64) -> Vec<Pending> {
        self.pending.retain(|p| now_ms < p.expires_at_ms);
        self.pending.clone()
    }

    /// La réponse de la personne.
    ///
    /// Accorder ne pose de droit que sur la SEULE cible demandée, et **ajoute** cette cible
    /// à ce qui était déjà accordé au lieu de le remplacer : répondre à une question sur
    /// `adb` ne doit pas retirer silencieusement un accord antérieur sur `ls`.
    pub fn answer(&mut self, id: u64, accord: bool, now_ms: u64, expire_ms: Option<u64>) -> Answer {
        let Some(position) = self.pending.iter().position(|p| p.id == id) else {
            return Answer::Perimee;
        };
        let question = self.pending.swap_remove(position);
        if now_ms >= question.expires_at_ms {
            return Answer::Perimee;
        }
        if !accord {
            return Answer::Refusee;
        }
        let cle = (question.module.clone(), question.capability);
        let mut cibles: BTreeSet<String> = self
            .grants
            .get(&cle)
            .filter(|grant| !grant.expired_at(now_ms))
            .map(|grant| grant.targets.clone())
            .unwrap_or_default();
        cibles.insert(question.target);
        self.grant(&question.module, question.capability, cibles, expire_ms);
        Answer::Accordee {
            until_ms: expire_ms,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_000;

    #[test]
    fn unknown_capability_name_is_refused_by_parse() {
        assert_eq!(DesktopCapability::parse("desktop.root"), None);
        assert_eq!(DesktopCapability::parse("desktop.observe "), None);
        assert_eq!(DesktopCapability::parse(""), None);
        for capability in DesktopCapability::ALL {
            assert_eq!(
                DesktopCapability::parse(capability.wire_name()),
                Some(capability)
            );
        }
    }

    #[test]
    fn with_no_grant_every_capability_is_refused() {
        let mut consent = DesktopConsent::new();
        for capability in DesktopCapability::ALL {
            assert_eq!(
                consent.authorize("atelier", capability, "com.apple.Safari", NOW),
                Err(Refusal::NoGrant)
            );
        }
    }

    #[test]
    fn a_grant_to_one_module_does_not_reach_another() {
        let mut consent = DesktopConsent::new();
        consent.grant(
            "atelier",
            DesktopCapability::Observe,
            ["com.apple.Safari"],
            None,
        );
        assert!(
            consent
                .authorize(
                    "autre-module",
                    DesktopCapability::Observe,
                    "com.apple.Safari",
                    NOW
                )
                .is_err()
        );
    }

    #[test]
    fn a_grant_to_one_capability_does_not_reach_another() {
        let mut consent = DesktopConsent::new();
        consent.grant(
            "atelier",
            DesktopCapability::Observe,
            ["com.apple.Safari"],
            None,
        );
        assert_eq!(
            consent.authorize("atelier", DesktopCapability::Act, "com.apple.Safari", NOW),
            Err(Refusal::NoGrant)
        );
    }

    #[test]
    fn an_empty_scope_covers_nothing() {
        let mut consent = DesktopConsent::new();
        let none: [&str; 0] = [];
        consent.grant("atelier", DesktopCapability::Act, none, None);
        assert_eq!(
            consent.authorize("atelier", DesktopCapability::Act, "com.apple.Safari", NOW),
            Err(Refusal::OutOfScope)
        );
    }

    #[test]
    fn a_target_outside_the_scope_is_refused() {
        let mut consent = DesktopConsent::new();
        consent.grant(
            "atelier",
            DesktopCapability::Act,
            ["com.apple.Safari"],
            None,
        );
        assert_eq!(
            consent.authorize("atelier", DesktopCapability::Act, "com.apple.Terminal", NOW),
            Err(Refusal::OutOfScope)
        );
        assert!(
            consent
                .authorize("atelier", DesktopCapability::Act, "com.apple.Safari", NOW)
                .is_ok()
        );
    }

    #[test]
    fn an_expired_grant_is_refused_and_removed() {
        let mut consent = DesktopConsent::new();
        consent.grant(
            "atelier",
            DesktopCapability::Observe,
            ["com.apple.Safari"],
            Some(2_000),
        );
        assert!(
            consent
                .authorize(
                    "atelier",
                    DesktopCapability::Observe,
                    "com.apple.Safari",
                    1_999
                )
                .is_ok()
        );
        assert_eq!(
            consent.authorize(
                "atelier",
                DesktopCapability::Observe,
                "com.apple.Safari",
                2_000
            ),
            Err(Refusal::Expired)
        );
        assert_eq!(
            consent.authorize(
                "atelier",
                DesktopCapability::Observe,
                "com.apple.Safari",
                2_001
            ),
            Err(Refusal::NoGrant),
            "an expired grant is removed, not kept around"
        );
    }

    #[test]
    fn revoking_interrupts_a_ticket_already_issued() {
        let mut consent = DesktopConsent::new();
        consent.grant(
            "atelier",
            DesktopCapability::Act,
            ["com.apple.Safari"],
            None,
        );
        let ticket = consent
            .authorize("atelier", DesktopCapability::Act, "com.apple.Safari", NOW)
            .expect("authorised");
        assert!(consent.is_live(&ticket, NOW));

        assert!(consent.revoke("atelier", DesktopCapability::Act));
        assert!(
            !consent.is_live(&ticket, NOW),
            "a step of a running action must see the revocation"
        );
    }

    #[test]
    fn replacing_a_grant_kills_the_tickets_of_the_old_one() {
        let mut consent = DesktopConsent::new();
        consent.grant(
            "atelier",
            DesktopCapability::Act,
            ["com.apple.Safari"],
            None,
        );
        let old = consent
            .authorize("atelier", DesktopCapability::Act, "com.apple.Safari", NOW)
            .expect("authorised");
        consent.grant(
            "atelier",
            DesktopCapability::Act,
            ["com.apple.Safari"],
            None,
        );
        assert!(!consent.is_live(&old, NOW));
    }

    #[test]
    fn a_ticket_dies_when_its_grant_expires_mid_action() {
        let mut consent = DesktopConsent::new();
        consent.grant(
            "atelier",
            DesktopCapability::FilesWrite,
            ["/Users/triviere/Notes/"],
            Some(1_500),
        );
        let ticket = consent
            .authorize(
                "atelier",
                DesktopCapability::FilesWrite,
                "/Users/triviere/Notes/",
                NOW,
            )
            .expect("authorised");
        assert!(consent.is_live(&ticket, 1_499));
        assert!(!consent.is_live(&ticket, 1_500));
    }

    #[test]
    fn revoking_one_module_leaves_the_others_intact() {
        let mut consent = DesktopConsent::new();
        consent.grant(
            "atelier",
            DesktopCapability::Observe,
            ["com.apple.Safari"],
            None,
        );
        consent.grant(
            "autre",
            DesktopCapability::Observe,
            ["com.apple.Safari"],
            None,
        );
        consent.revoke_module("atelier");
        assert_eq!(
            consent.authorize(
                "atelier",
                DesktopCapability::Observe,
                "com.apple.Safari",
                NOW
            ),
            Err(Refusal::NoGrant)
        );
        assert!(
            consent
                .authorize("autre", DesktopCapability::Observe, "com.apple.Safari", NOW)
                .is_ok()
        );
    }

    #[test]
    fn the_kill_switch_removes_every_grant_and_kills_every_ticket() {
        let mut consent = DesktopConsent::new();
        consent.grant(
            "atelier",
            DesktopCapability::Observe,
            ["com.apple.Safari"],
            None,
        );
        consent.grant("atelier", DesktopCapability::ShellExec, ["ls"], None);
        let observe = consent
            .authorize(
                "atelier",
                DesktopCapability::Observe,
                "com.apple.Safari",
                NOW,
            )
            .expect("authorised");
        let shell = consent
            .authorize("atelier", DesktopCapability::ShellExec, "ls", NOW)
            .expect("authorised");

        consent.revoke_all();

        assert!(!consent.is_live(&observe, NOW));
        assert!(!consent.is_live(&shell, NOW));
        assert_eq!(
            consent.authorize("atelier", DesktopCapability::ShellExec, "ls", NOW),
            Err(Refusal::NoGrant)
        );
    }

    #[test]
    fn revoking_what_was_never_granted_reports_nothing_removed() {
        let mut consent = DesktopConsent::new();
        assert!(!consent.revoke("atelier", DesktopCapability::Act));
    }

    #[test]
    fn capability_names_are_stable_on_the_wire() {
        assert_eq!(
            serde_json::to_value(DesktopCapability::ShellExec).unwrap(),
            serde_json::json!("shell_exec")
        );
        let back: DesktopCapability =
            serde_json::from_value(serde_json::json!("files_write")).unwrap();
        assert_eq!(back, DesktopCapability::FilesWrite);
    }
}

/// La file de questions : ce qui fait qu'un refus est actionnable au lieu d'être un mur.
///
/// Ces témoins existent parce que le défaut a été VÉCU, pas imaginé : une capacité tenue par
/// l'application, une personne prête à l'accorder, et aucune surface entre les deux.
#[cfg(test)]
mod questions {
    use super::*;

    const CAP: DesktopCapability = DesktopCapability::ShellExec;

    /// Poser la question ne donne AUCUN droit. Sans ce témoin, on pourrait « corriger » le
    /// mur en accordant tout ce qu'on demande.
    #[test]
    fn une_question_n_accorde_rien() {
        let mut consent = DesktopConsent::new();
        let _ = consent.request("agent", CAP, "adb", 1_000, 60_000);
        assert_eq!(
            consent.authorize("agent", CAP, "adb", 2_000),
            Err(Refusal::NoGrant)
        );
        assert_eq!(consent.pending(2_000).len(), 1);
    }

    /// Répondre oui accorde la cible demandée, et elle seule.
    #[test]
    fn repondre_oui_accorde_la_seule_cible_demandee() {
        let mut consent = DesktopConsent::new();
        let id = consent.request("agent", CAP, "adb", 1_000, 60_000);
        assert_eq!(
            consent.answer(id, true, 2_000, None),
            Answer::Accordee { until_ms: None }
        );
        assert!(consent.authorize("agent", CAP, "adb", 3_000).is_ok());
        // Le voisin n'est pas accordé : une question sur `adb` n'ouvre pas `rm`.
        assert_eq!(
            consent.authorize("agent", CAP, "rm", 3_000),
            Err(Refusal::OutOfScope)
        );
        assert!(
            consent.pending(3_000).is_empty(),
            "la question est consommée"
        );
    }

    /// Refuser laisse le refus, et la personne n'est plus relancée pour la même chose.
    #[test]
    fn repondre_non_laisse_le_refus_et_consomme_la_question() {
        let mut consent = DesktopConsent::new();
        let id = consent.request("agent", CAP, "adb", 1_000, 60_000);
        assert_eq!(consent.answer(id, false, 2_000, None), Answer::Refusee);
        assert_eq!(
            consent.authorize("agent", CAP, "adb", 3_000),
            Err(Refusal::NoGrant)
        );
        assert!(consent.pending(3_000).is_empty());
    }

    /// Sans réponse à l'échéance, la question n'existe plus et reste un refus — jamais un
    /// accord silencieux, jamais une question éternellement pendante.
    #[test]
    fn une_question_perimee_n_est_plus_une_question() {
        let mut consent = DesktopConsent::new();
        let id = consent.request("agent", CAP, "adb", 1_000, 5_000);
        assert!(consent.pending(6_000).is_empty(), "périmée, retirée");
        assert_eq!(consent.answer(id, true, 6_000, None), Answer::Perimee);
        assert_eq!(
            consent.authorize("agent", CAP, "adb", 7_000),
            Err(Refusal::NoGrant)
        );
    }

    /// Un agent qui boucle sur la même commande ne noie pas la personne sous les doublons.
    #[test]
    fn la_meme_demande_ne_cree_pas_de_seconde_question() {
        let mut consent = DesktopConsent::new();
        let premiere = consent.request("agent", CAP, "adb", 1_000, 60_000);
        let seconde = consent.request("agent", CAP, "adb", 2_000, 60_000);
        assert_eq!(premiere, seconde);
        assert_eq!(consent.pending(2_000).len(), 1);
    }

    /// Accorder une cible AJOUTE à l'existant : répondre à une question sur `adb` ne doit
    /// pas retirer silencieusement un accord antérieur sur `ls`.
    #[test]
    fn accorder_ajoute_au_lieu_de_remplacer() {
        let mut consent = DesktopConsent::new();
        consent.grant("agent", CAP, ["ls"], None);
        let id = consent.request("agent", CAP, "adb", 1_000, 60_000);
        consent.answer(id, true, 2_000, None);
        assert!(consent.authorize("agent", CAP, "ls", 3_000).is_ok());
        assert!(consent.authorize("agent", CAP, "adb", 3_000).is_ok());
    }
}
