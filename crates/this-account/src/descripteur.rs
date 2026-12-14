//! Le `ModuleDescriptor` du module `account` : ses entités, leurs politiques, ses erreurs.
//!
//! Déclaré une fois, relu par le vrai `this_descriptor::ModuleDescriptor` et vérifié par
//! `check()` comme les autres modules (profil `Stored`, politiques explicites). Les
//! écritures passent par les routes du service (politique `service_only`) : le CRUD
//! générique ne crée jamais un compte sans ticket.

use crate::Erreur;
use crate::parcours::Etape;
use serde_json::{Value, json};
use this_descriptor::{ContractError, ErrorKind, ModuleDescriptor};

pub const NOM_MODULE: &str = "account";
pub const VERSION_MODULE: &str = "0.0.1";

/// Le genre (statut HTTP, code gRPC…) de chaque erreur du domaine. `match` exhaustif : une
/// nouvelle variante ne compile pas sans son genre.
pub fn genre(e: &Erreur) -> ErrorKind {
    use Erreur as E;
    match e {
        E::IndicatifInvalide
        | E::TelephoneInvalide
        | E::EmailInvalide
        | E::PseudoInvalide
        | E::NaissanceInvalide
        | E::NaissanceRequise
        | E::IdentiteInvalide
        | E::CleAppareilInvalide
        | E::ProfilIllisible(_)
        | E::ProfilContientSecret(_)
        | E::ProfilVersionInconnue(_)
        | E::DroitInconnu => ErrorKind::Validation,
        E::AgeInsuffisant { .. } | E::ConditionsNonAcceptees | E::AbonnementRequis => {
            ErrorKind::PermissionDenied
        }
        E::PseudoPris | E::IdentifiantPris | E::IdentiteDejaRattachee | E::AppareilDejaLie => {
            ErrorKind::Conflict
        }
        E::CodeIncorrect { .. }
        | E::TicketInconnu
        | E::TicketDejaUtilise
        | E::TicketExpire
        | E::CodeExpire => ErrorKind::Unauthenticated,
        E::EssaisEpuises => ErrorKind::RateLimited,
        E::ChallengeClos
        | E::TransitionInvalide
        | E::CompteInactif
        | E::InvitationInvalide
        | E::DernierAdmin
        | E::ConditionsDejaPubliees => ErrorKind::PreconditionFailed,
        E::ChallengeInconnu
        | E::AppareilInconnu
        | E::CompteInconnu
        | E::IdentiteInconnue
        | E::ConditionsInconnues => ErrorKind::NotFound,
        E::PolitiqueInvalide | E::Stockage(_) => ErrorKind::Internal,
        E::ConflitVersion { .. } => ErrorKind::Aborted,
    }
}

/// Un exemplaire de chaque variante, pour publier la table d'erreurs.
pub fn toutes_les_erreurs() -> Vec<Erreur> {
    use Erreur as E;
    vec![
        E::IndicatifInvalide,
        E::TelephoneInvalide,
        E::EmailInvalide,
        E::PseudoInvalide,
        E::PseudoPris,
        E::IdentifiantPris,
        E::IdentiteDejaRattachee,
        E::IdentiteInvalide,
        E::NaissanceInvalide,
        E::NaissanceRequise,
        E::AgeInsuffisant { minimum: 0 },
        E::PolitiqueInvalide,
        E::CodeIncorrect { restants: 0 },
        E::CodeExpire,
        E::EssaisEpuises,
        E::ChallengeClos,
        E::ChallengeInconnu,
        E::TicketInconnu,
        E::TicketDejaUtilise,
        E::TicketExpire,
        E::CleAppareilInvalide,
        E::AppareilDejaLie,
        E::AppareilInconnu,
        E::CompteInconnu,
        E::CompteInactif,
        E::TransitionInvalide,
        E::ProfilVersionInconnue(0),
        E::ProfilIllisible(String::new()),
        E::ProfilContientSecret(String::new()),
        E::ConflitVersion {
            attendue: None,
            actuelle: None,
        },
        E::DroitInconnu,
        E::IdentiteInconnue,
        E::InvitationInvalide,
        E::DernierAdmin,
        E::ConditionsNonAcceptees,
        E::AbonnementRequis,
        E::ConditionsDejaPubliees,
        E::ConditionsInconnues,
        E::Stockage(String::new()),
    ]
}

fn params(e: &Erreur) -> Vec<&'static str> {
    match e {
        Erreur::AgeInsuffisant { .. } => vec!["minimum"],
        Erreur::CodeIncorrect { .. } => vec!["restants"],
        _ => vec![],
    }
}

fn reference(entite: &str) -> Value {
    json!({"ref": {"entity": entite}})
}

fn enumeration(nom: &str, variantes: &[&str]) -> Value {
    json!({"enum": {"name": nom, "variants": variantes}})
}

/// Politiques : lecture par le propriétaire ou un service, liste et suppression réservées à
/// l'admin, écritures par le service seulement (les règles vivent dans [`crate::service`]).
fn politiques(update: &str) -> Value {
    json!({
        "list": "admin_only",
        "get": "owner_or_service",
        "create": "service_only",
        "update": update,
        "delete": "admin_only"
    })
}

fn entites() -> Value {
    json!([
        {
            "name": "account", "plural": "accounts",
            "fields": [
                {"name": "pseudo", "ty": "string", "sortable": true},
                {"name": "birth_date", "ty": "date", "optional": true},
                // Le framework réserve `status` en String : on garde le type, on porte le
                // vocabulaire (active | suspended | closed) et la valeur de départ.
                {"name": "status", "ty": "string", "default": "active"}
            ],
            "indexed": ["pseudo"],
            "permissions": politiques("service_only")
        },
        {
            "name": "identifier", "plural": "identifiers",
            "fields": [
                {"name": "account", "ty": reference("account"), "on_delete": "cascade"},
                {"name": "kind", "ty": enumeration("identifier_kind", &["phone", "email"])},
                {"name": "value", "ty": "string", "immutable": true},
                {"name": "verified_at", "ty": "date_time", "read_only": true}
            ],
            "indexed": ["value"],
            "permissions": politiques("service_only")
        },
        {
            "name": "device", "plural": "devices",
            "fields": [
                {"name": "account", "ty": reference("account"), "on_delete": "cascade"},
                {"name": "public_key", "ty": "string", "immutable": true},
                {"name": "platform", "ty": enumeration("device_platform", &["macos", "ios"])},
                {"name": "last_seen", "ty": "date_time", "optional": true, "sortable": true},
                {"name": "revoked_at", "ty": "date_time", "optional": true}
            ],
            "indexed": ["public_key"],
            "permissions": politiques("service_only")
        },
        {
            "name": "linked_identity", "plural": "linked_identities",
            "fields": [
                {"name": "account", "ty": reference("account"), "on_delete": "cascade"},
                {"name": "kind", "ty": enumeration("linked_identity_kind", &["forge", "atrium", "voix", "po"])},
                {"name": "subject", "ty": "string", "immutable": true},
                {"name": "linked_at", "ty": "date_time", "read_only": true},
                {"name": "proof", "ty": "string"}
            ],
            "indexed": ["subject"],
            "permissions": politiques("service_only")
        },
        {
            "name": "profile", "plural": "profiles",
            "fields": [
                {"name": "account", "ty": reference("account"), "on_delete": "cascade"},
                {"name": "schema_version", "ty": "u32", "default": crate::profil::VERSION_SCHEMA},
                {"name": "voix", "ty": "json", "default": {}},
                {"name": "forge", "ty": "json", "default": {}},
                {"name": "revision", "ty": "u64", "read_only": true, "default": 0}
            ],
            "permissions": politiques("owner")
        }
    ])
}

fn erreurs() -> Value {
    Value::Array(
        toutes_les_erreurs()
            .iter()
            .map(|e| {
                json!({
                    "code": e.code(),
                    "kind": genre(e),
                    "message_key": e.code(),
                    "params": params(e),
                    "description": e.to_string(),
                })
            })
            .collect(),
    )
}

/// Le descripteur, sous sa forme sérialisée (manifeste).
pub fn manifeste() -> Value {
    json!({
        "name": NOM_MODULE,
        "version": VERSION_MODULE,
        "entities": entites(),
        "errors": erreurs(),
    })
}

/// Le descripteur relu par le vrai `ModuleDescriptor`.
pub fn descripteur() -> Result<ModuleDescriptor, Box<ContractError>> {
    ModuleDescriptor::from_json(&manifeste().to_string()).map_err(Box::new)
}

/// Les étapes du parcours, dans l'ordre (noms des vues que C6 déclarera).
pub fn etapes_du_parcours() -> Vec<&'static str> {
    Etape::TOUTES.iter().map(|e| e.code()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use this_descriptor::{CheckProfile, CustomRegistry};

    #[test]
    fn le_descripteur_passe_check_stored_comme_les_autres_modules() {
        let d = descripteur().expect("relu par le vrai descripteur");
        d.check(
            &CustomRegistry::default(),
            CheckProfile::Stored {
                allow_public: false,
            },
        )
        .unwrap_or_else(|e| panic!("check(Stored) : {e:?}"));
        d.check(&CustomRegistry::default(), CheckProfile::Compiled)
            .unwrap_or_else(|e| panic!("check(Compiled) : {e:?}"));
        let noms: Vec<_> = d.entities.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            noms,
            [
                "account",
                "identifier",
                "device",
                "linked_identity",
                "profile"
            ]
        );
        assert_eq!(
            d.entity("linked_identity").unwrap().plural,
            "linked_identities"
        );
    }

    #[test]
    fn chaque_erreur_du_domaine_est_declaree_une_fois() {
        let d = descripteur().unwrap();
        let declares: BTreeSet<_> = d.errors.iter().map(|e| e.code.0.clone()).collect();
        assert_eq!(declares.len(), toutes_les_erreurs().len(), "codes uniques");
        for e in toutes_les_erreurs() {
            assert!(declares.contains(e.code()), "{}", e.code());
        }
    }

    #[test]
    fn aucune_ecriture_generique_de_compte() {
        let d = descripteur().unwrap();
        let json = serde_json::to_value(&d).unwrap();
        for e in json["entities"].as_array().unwrap() {
            assert_eq!(e["permissions"]["create"], "service_only", "{}", e["name"]);
        }
    }

    #[test]
    fn etapes_publiees() {
        assert_eq!(etapes_du_parcours().len(), 8);
        assert_eq!(etapes_du_parcours()[0], "bienvenue");
    }
}
