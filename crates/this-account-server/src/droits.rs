//! Les droits des comptes, persistés et décidés par l'**IAM matérialisé** de `this`
//! (`this::storage::iam`), sur le même store obrain que les comptes.
//!
//! Le modèle est celui de `this_account::droits` (personne → service → rôle, tenu par la
//! personne) ; ce module ne fait que le brancher :
//!
//! | IAM          | ici                                                     |
//! |--------------|---------------------------------------------------------|
//! | principal    | l'id du compte                                          |
//! | portée       | le service (`account`, `voix`, `atrium`, `forge`)       |
//! | `RoleGrant`  | un rôle tenu : `{ role, permissions: ["service.rôle"] }`|
//!
//! Chaque écriture rematérialise la décision du couple (compte, service) : l'époque IAM
//! avance, la décision est relue par index. La projection vers les jetons
//! (`roles`/`scopes`) est `this_account::droits::projection`.

use std::sync::{Arc, Mutex};

use this::storage::ObrainStore;
use this::storage::iam::{Iam, RoleGrant};
use this_account::droits::{CATALOGUE, Droit, ROLE_ADMIN, SERVICE_COMPTE, projection};
use this_account::{CompteId, Erreur, Resultat};

fn stockage(e: impl std::fmt::Display) -> Erreur {
    Erreur::Stockage(e.to_string())
}

/// Les droits de tous les comptes.
#[derive(Clone)]
pub struct Droits {
    iam: Iam,
    /// Sérialise les lectures-modifications-écritures (l'IAM rematérialise un couple
    /// entier : deux écritures concurrentes sur le même couple perdraient l'une).
    verrou: Arc<Mutex<()>>,
}

impl Droits {
    pub fn new(store: Arc<ObrainStore>) -> Self {
        Self {
            iam: store.iam(),
            verrou: Arc::default(),
        }
    }

    /// Les rôles tenus par le compte sur un service.
    fn roles_sur(&self, compte: CompteId, service: &str) -> Resultat<Vec<String>> {
        Ok(self
            .iam
            .decision(&compte.to_string(), service)
            .map_err(stockage)?
            .map(|d| d.roles)
            .unwrap_or_default())
    }

    /// Tous les droits du compte (triés). Un rôle inconnu du catalogue n'accorde rien.
    pub fn de(&self, compte: CompteId) -> Resultat<Vec<Droit>> {
        let mut tout = Vec::new();
        for s in CATALOGUE {
            for r in self.roles_sur(compte, s.id)? {
                if let Ok(d) = Droit::new(s.id, &r) {
                    tout.push(d);
                }
            }
        }
        tout.sort();
        Ok(tout)
    }

    fn ecrire(&self, compte: CompteId, service: &str, roles: &[String]) -> Resultat<()> {
        let grants: Vec<RoleGrant> = roles
            .iter()
            .map(|r| RoleGrant {
                role: r.clone(),
                permissions: vec![format!("{service}.{r}")],
            })
            .collect();
        self.iam
            .materialize(&compte.to_string(), service, &grants)
            .map_err(stockage)?;
        Ok(())
    }

    /// Accorde le droit. Rend `true` s'il ne l'avait pas déjà.
    pub fn accorder(&self, compte: CompteId, droit: &Droit) -> Resultat<bool> {
        let _g = self.verrou.lock().map_err(stockage)?;
        let mut roles = self.roles_sur(compte, droit.service())?;
        if roles.iter().any(|r| r == droit.role()) {
            return Ok(false);
        }
        roles.push(droit.role().to_string());
        roles.sort();
        self.ecrire(compte, droit.service(), &roles)?;
        Ok(true)
    }

    /// Retire le droit. Rend `true` s'il l'avait.
    pub fn retirer(&self, compte: CompteId, droit: &Droit) -> Resultat<bool> {
        let _g = self.verrou.lock().map_err(stockage)?;
        let mut roles = self.roles_sur(compte, droit.service())?;
        let avant = roles.len();
        roles.retain(|r| r != droit.role());
        if roles.len() == avant {
            return Ok(false);
        }
        self.ecrire(compte, droit.service(), &roles)?;
        Ok(true)
    }

    /// Le compte tient-il le rôle `admin` ? Lecture indexée de l'IAM (chemin chaud), qui
    /// refuse en cas de doute.
    pub fn est_admin(&self, compte: CompteId) -> bool {
        self.iam
            .allows(
                &compte.to_string(),
                SERVICE_COMPTE,
                &format!("{SERVICE_COMPTE}.{ROLE_ADMIN}"),
            )
            .unwrap_or(false)
    }

    /// `roles` et `scopes` à porter dans un jeton de cette audience.
    pub fn projection(
        &self,
        compte: CompteId,
        audience: &str,
    ) -> Resultat<(Vec<String>, Vec<String>)> {
        Ok(projection(&self.de(compte)?, audience))
    }
}
