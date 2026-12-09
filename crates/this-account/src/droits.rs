//! Le catalogue des droits : **personne → service → rôle**.
//!
//! C'est le modèle de l'Atelier (`droits.rs` du maillage), remonté dans `this` sans en
//! inventer un autre : un rôle est tenu par la **personne** (le compte), sur un
//! **service**, jamais par un appareil. Retirer un rôle à une personne coupe donc l'accès
//! de tous ses appareils.
//!
//! Un droit s'écrit `service.rôle` (`voix.utiliser`). Les rôles du service `account` sont
//! les rôles de base : `admin` et `membre`.
//!
//! Ce module ne stocke rien et ne décide rien : il dit quels triplets sont **légitimes**.
//! La persistance et la décision sont l'IAM matérialisé de `this` (`storage::iam`), branché
//! par le serveur ; la projection vers les jetons (claims `roles` et `scopes`) aussi.

use crate::{Erreur, Resultat};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Le service du compte lui-même : ses rôles sont les rôles de base.
pub const SERVICE_COMPTE: &str = "account";
/// Rôle de base : administration du service de comptes.
pub const ROLE_ADMIN: &str = "admin";
/// Rôle de base : toute personne inscrite.
pub const ROLE_MEMBRE: &str = "membre";

/// Un service du catalogue et les rôles qu'il connaît.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServiceDroits {
    pub id: &'static str,
    pub roles: &'static [&'static str],
    /// Un service **réservé** est déclaré (on peut accorder ses droits, par invitation ou
    /// par un admin) mais aucun serveur ne les vérifie encore. La forge l'est jusqu'à C10.
    pub reserve: bool,
}

/// Le catalogue. Un triplet hors catalogue est refusé : on n'accorde pas un droit que
/// personne ne sait lire.
pub const CATALOGUE: &[ServiceDroits] = &[
    ServiceDroits {
        id: SERVICE_COMPTE,
        roles: &[ROLE_ADMIN, ROLE_MEMBRE],
        reserve: false,
    },
    ServiceDroits {
        id: "voix",
        roles: &["utiliser", "cloner"],
        reserve: false,
    },
    ServiceDroits {
        id: "llm",
        roles: &["utiliser"],
        reserve: false,
    },
    ServiceDroits {
        id: "atrium",
        roles: &["relais"],
        reserve: false,
    },
    // La forge n'accepte pas d'inconnus (contrainte microVM) : `forge.build` reste un droit
    // accordé ; sa vérification par la forge arrive avec C10.
    ServiceDroits {
        id: "forge",
        roles: &["build"],
        reserve: true,
    },
];

/// Le service `id` du catalogue.
pub fn service(id: &str) -> Option<&'static ServiceDroits> {
    CATALOGUE.iter().find(|s| s.id == id)
}

/// Un droit : un rôle sur un service. Sérialisé `service.rôle`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Droit {
    service: &'static str,
    role: &'static str,
}

impl Droit {
    /// Le droit `service.rôle`, s'il est au catalogue ([`Erreur::DroitInconnu`] sinon).
    pub fn new(service_id: &str, role: &str) -> Resultat<Self> {
        let s = service(service_id).ok_or(Erreur::DroitInconnu)?;
        let r = s
            .roles
            .iter()
            .find(|r| **r == role)
            .ok_or(Erreur::DroitInconnu)?;
        Ok(Self {
            service: s.id,
            role: r,
        })
    }

    /// Lit `service.rôle`.
    pub fn lire(s: &str) -> Resultat<Self> {
        let (service_id, role) = s.trim().split_once('.').ok_or(Erreur::DroitInconnu)?;
        Self::new(service_id, role)
    }

    pub fn admin() -> Self {
        Self {
            service: SERVICE_COMPTE,
            role: ROLE_ADMIN,
        }
    }

    pub fn membre() -> Self {
        Self {
            service: SERVICE_COMPTE,
            role: ROLE_MEMBRE,
        }
    }

    pub fn service(&self) -> &'static str {
        self.service
    }

    pub fn role(&self) -> &'static str {
        self.role
    }

    /// Un rôle de base (`account.*`) ?
    pub fn est_de_base(&self) -> bool {
        self.service == SERVICE_COMPTE
    }

    /// Le droit sur un service réservé (pas encore vérifié par son serveur) ?
    pub fn est_reserve(&self) -> bool {
        service(self.service).is_some_and(|s| s.reserve)
    }

    /// La forme `service.rôle` : c'est aussi le nom de la permission dans l'IAM et du scope
    /// dans le jeton.
    pub fn nom(&self) -> String {
        format!("{}.{}", self.service, self.role)
    }
}

impl fmt::Display for Droit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.service, self.role)
    }
}

// Écrit à la main : les champs sont des `&'static str` du catalogue, que le dérivé de serde
// exigerait d'emprunter à l'entrée (`'de: 'static`).
impl Serialize for Droit {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.nom())
    }
}

impl<'de> Deserialize<'de> for Droit {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let texte = String::deserialize(d)?;
        Self::lire(&texte).map_err(serde::de::Error::custom)
    }
}

/// Ce que les jetons portent pour une audience : `roles` (les rôles de base tenus) et
/// `scopes` (les droits du service de l'audience ; tous pour l'audience du compte).
///
/// Moindre privilège : un jeton `aud=voix` ne porte jamais `forge.build`.
pub fn projection(droits: &[Droit], audience: &str) -> (Vec<String>, Vec<String>) {
    let mut roles: Vec<String> = droits
        .iter()
        .filter(|d| d.est_de_base())
        .map(|d| d.role().to_string())
        .collect();
    let mut scopes: Vec<String> = droits
        .iter()
        .filter(|d| !d.est_de_base())
        .filter(|d| audience == SERVICE_COMPTE || d.service() == audience)
        .map(Droit::nom)
        .collect();
    roles.sort();
    roles.dedup();
    scopes.sort();
    scopes.dedup();
    (roles, scopes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lecture_et_refus_hors_catalogue() {
        assert_eq!(Droit::lire("voix.utiliser").unwrap().nom(), "voix.utiliser");
        assert_eq!(Droit::lire("account.admin").unwrap(), Droit::admin());
        assert!(Droit::lire("forge.build").unwrap().est_reserve());
        for faux in ["voix", "voix.tout", "inconnu.x", "", ".", "voix.utiliser.x"] {
            assert_eq!(Droit::lire(faux), Err(Erreur::DroitInconnu), "{faux}");
        }
        let json = serde_json::to_string(&Droit::lire("atrium.relais").unwrap()).unwrap();
        assert_eq!(json, "\"atrium.relais\"");
        assert!(serde_json::from_str::<Droit>("\"voix.root\"").is_err());
    }

    #[test]
    fn projection_par_audience() {
        let d: Vec<Droit> = [
            "account.admin",
            "account.membre",
            "voix.utiliser",
            "forge.build",
        ]
        .iter()
        .map(|s| Droit::lire(s).unwrap())
        .collect();
        let (roles, scopes) = projection(&d, "voix");
        assert_eq!(roles, ["admin", "membre"]);
        assert_eq!(scopes, ["voix.utiliser"]);
        let (_, scopes) = projection(&d, "account");
        assert_eq!(scopes, ["forge.build", "voix.utiliser"]);
        let (_, scopes) = projection(&d, "atrium");
        assert!(scopes.is_empty());
    }
}
