//! Les contrats de persistance. Le crate ne choisit aucun stockage : le serveur fournit
//! l'implémentation (obrain), les tests utilisent [`crate::memoire::Memoire`].
//!
//! Traits **synchrones**, en `&self` (l'implémentation porte sa propre synchronisation),
//! comme `AnnuaireVerification` du STS : aucun exécuteur asynchrone n'est imposé, et le
//! crate reste compilable en wasm32 sans dépendance.
//!
//! Le contrat d'atomicité est la moitié des règles : les **unicités** (pseudo, identifiant,
//! identité rattachée, clé d'appareil) sont garanties par le store, dans la même écriture
//! que l'insertion — un contrôle préalable par le service ne suffit pas sous concurrence.
//! Les lectures-modifications-écritures passent par `modifier_*` : la règle (closure) vient
//! du crate, l'implémentation l'exécute sous verrou/transaction et persiste le résultat.
//! La suite `test_support::conformite` vérifie ce contrat sur n'importe quelle implémentation.

use crate::Resultat;
use crate::challenge::{Challenge, ChallengeId, TicketInscription};
use crate::conditions::{Abonnement, Acceptation, Consentement, VersionConditions};
use crate::entites::{
    Appareil, AppareilId, Compte, CompteId, Identifiant, IdentiteRattachee, TypeIdentite,
};
use crate::normalisation::IdentifiantNormalise;
use crate::profil::Profil;

/// Comptes et identifiants (créés ensemble : un compte naît avec son identifiant vérifié).
pub trait StoreComptes {
    /// Crée le compte ET son premier identifiant, atomiquement.
    /// Erreurs : [`crate::Erreur::PseudoPris`], [`crate::Erreur::IdentifiantPris`].
    fn creer_compte(&self, compte: &Compte, identifiant: &Identifiant) -> Resultat<()>;
    fn compte(&self, id: CompteId) -> Resultat<Option<Compte>>;
    /// `pseudo` est déjà normalisé.
    fn compte_par_pseudo(&self, pseudo: &str) -> Resultat<Option<Compte>>;
    /// Remplace le compte (même id). Un changement de pseudo garde l'unicité :
    /// [`crate::Erreur::PseudoPris`] ; compte absent : [`crate::Erreur::CompteInconnu`].
    fn maj_compte(&self, compte: &Compte) -> Resultat<()>;

    fn identifiant(&self, valeur: &IdentifiantNormalise) -> Resultat<Option<Identifiant>>;
    /// Ajoute un identifiant vérifié à un compte existant : [`crate::Erreur::IdentifiantPris`].
    fn ajouter_identifiant(&self, identifiant: &Identifiant) -> Resultat<()>;
    fn identifiants_du_compte(&self, compte: CompteId) -> Resultat<Vec<Identifiant>>;
}

/// Appareils.
pub trait StoreAppareils {
    /// Une clé n'appartient qu'à un compte : [`crate::Erreur::AppareilDejaLie`] si elle est
    /// liée à un AUTRE compte ; idempotent pour le même compte (rend l'existant).
    fn ajouter_appareil(&self, appareil: &Appareil) -> Resultat<Appareil>;
    fn appareil(&self, id: &AppareilId) -> Resultat<Option<Appareil>>;
    fn appareils_du_compte(&self, compte: CompteId) -> Resultat<Vec<Appareil>>;
    /// [`crate::Erreur::AppareilInconnu`] si absent.
    fn modifier_appareil(
        &self,
        id: &AppareilId,
        maj: &mut dyn FnMut(&mut Appareil),
    ) -> Resultat<()>;
}

/// Identités rattachées.
pub trait StoreIdentites {
    /// `(kind, sujet)` n'est rattaché qu'à un compte : [`crate::Erreur::IdentiteDejaRattachee`]
    /// s'il l'est à un AUTRE ; idempotent pour le même compte (rend l'existant).
    fn rattacher(&self, identite: &IdentiteRattachee) -> Resultat<IdentiteRattachee>;
    fn identite(&self, kind: TypeIdentite, sujet: &str) -> Resultat<Option<IdentiteRattachee>>;
    fn identites_du_compte(&self, compte: CompteId) -> Resultat<Vec<IdentiteRattachee>>;
}

/// Challenges et tickets d'inscription.
pub trait StoreVerification {
    fn inserer_challenge(&self, challenge: &Challenge) -> Resultat<()>;
    /// Exécute `maj` sous verrou et persiste le challenge **quel que soit** ce que la
    /// closure a constaté (un essai raté doit compter). [`crate::Erreur::ChallengeInconnu`].
    fn modifier_challenge(
        &self,
        id: &ChallengeId,
        maj: &mut dyn FnMut(&mut Challenge),
    ) -> Resultat<()>;
    fn inserer_ticket(&self, ticket: &TicketInscription) -> Resultat<()>;
    fn ticket(&self, hache: &str) -> Resultat<Option<TicketInscription>>;
    /// Idem `modifier_challenge`, pour un ticket ([`crate::Erreur::TicketInconnu`]).
    fn modifier_ticket(
        &self,
        hache: &str,
        maj: &mut dyn FnMut(&mut TicketInscription),
    ) -> Resultat<()>;
}

/// Profils, avec version optimiste (révision incrémentée à chaque écriture).
pub trait StoreProfils {
    /// Le profil et sa révision, s'il existe.
    fn profil(&self, compte: CompteId) -> Resultat<Option<(Profil, u64)>>;
    /// Écrit si la révision courante vaut `attendue` (`None` = aucun profil encore) ; rend
    /// la nouvelle révision. Sinon [`crate::Erreur::ConflitVersion`], rien n'est écrit.
    fn ecrire_profil(
        &self,
        compte: CompteId,
        profil: &Profil,
        attendue: Option<u64>,
    ) -> Resultat<u64>;
}

/// Conditions d'accès : versions publiées (immuables), acceptations (ajoutées seulement),
/// consentements (le dernier fait foi), état d'abonnement.
pub trait StoreConditions {
    /// [`crate::Erreur::ConditionsDejaPubliees`] si `(service, version)` existe déjà.
    fn publier_conditions(&self, v: &VersionConditions) -> Resultat<()>;
    /// Toutes les versions publiées, tous services confondus, par (service, version).
    fn versions_conditions(&self) -> Resultat<Vec<VersionConditions>>;
    /// Idempotent pour la même `(compte, service, version)` ; l'acceptation initiale est
    /// conservée.
    fn accepter_conditions(&self, a: &Acceptation) -> Resultat<()>;
    fn acceptations_du_compte(&self, compte: CompteId) -> Resultat<Vec<Acceptation>>;
    fn poser_consentement(&self, c: &Consentement) -> Resultat<()>;
    fn consentements_du_compte(&self, compte: CompteId) -> Resultat<Vec<Consentement>>;
    fn poser_abonnement(&self, a: &Abonnement) -> Resultat<()>;
    fn abonnement(&self, compte: CompteId, service: &str) -> Resultat<Option<Abonnement>>;
    fn abonnements_du_compte(&self, compte: CompteId) -> Resultat<Vec<Abonnement>>;
}

/// Tous les stores du domaine.
pub trait Stores:
    StoreComptes + StoreAppareils + StoreIdentites + StoreVerification + StoreProfils + StoreConditions
{
}

impl<T> Stores for T where
    T: StoreComptes
        + StoreAppareils
        + StoreIdentites
        + StoreVerification
        + StoreProfils
        + StoreConditions
{
}
