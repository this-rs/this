//! Conditions d'accès : publication des CGU/CGV par l'admin, acceptation par la personne,
//! consentements, état d'abonnement posé à la main (aucun fournisseur de paiement).
//!
//! La règle de décision est dans `this_account::conditions::verifier_acces` ; ce module lit
//! les requêtes, appelle le store, journalise. Le contrôle lui-même s'applique à l'émission
//! d'un **jeton de service** (voir `api::jeton_de_service`) : jamais à l'ouverture de
//! session, pour qu'on puisse toujours se connecter afin d'accepter.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use this_account::conditions::{
    Abonnement, Acceptation, Acces, ConditionManquante, Consentement, EtatAbonnement, Finalite,
    Tarif, VersionConditions, en_vigueur, verifier_acces,
};
use this_account::store::{StoreComptes, StoreConditions};
use this_account::{CompteId, Erreur, Instant};

use crate::Service;
use crate::admin::Admin;
use crate::api::{ErreurApi, Porteur, R, auditer};
use crate::store_obrain::NouvelleEntree;

pub fn routes(service: Arc<Service>) -> Router {
    Router::new()
        .route("/v1/me/conditions", get(mes_conditions))
        .route("/v1/me/conditions/accept", post(accepter))
        .route("/v1/me/consents/{finalite}", put(consentir))
        .route("/v1/admin/conditions", get(versions).post(publier))
        .route("/v1/admin/users/{id}/conditions", get(du_compte))
        .route(
            "/v1/admin/users/{id}/subscriptions/{service}",
            put(abonnement_poser),
        )
        .with_state(service)
}

impl Service {
    /// Le tarif d'un service : `Gratuit` sauf s'il figure dans `services_payants`.
    pub fn tarif(&self, audience: &str) -> Tarif {
        if self.reglages.services_payants.iter().any(|s| s == audience) {
            Tarif::Payant
        } else {
            Tarif::Gratuit
        }
    }

    /// Les versions en vigueur qui s'appliquent à un service : la générale et la sienne.
    pub fn conditions_applicables(&self, audience: &str) -> Result<Vec<VersionConditions>, Erreur> {
        let toutes = self.comptes.store().versions_conditions()?;
        let maintenant = self.maintenant();
        Ok([None, Some(audience)]
            .into_iter()
            .filter_map(|portee| en_vigueur(&toutes, portee, maintenant).cloned())
            .collect())
    }

    /// Décide l'accès d'un compte à un service (le droit est déjà établi par l'appelant).
    pub fn controler_acces(&self, compte: CompteId, audience: &str) -> Result<Acces, ErreurAcces> {
        let conditions = self.conditions_applicables(audience)?;
        let store = self.comptes.store();
        let acceptations = store.acceptations_du_compte(compte)?;
        let abonnement = store.abonnement(compte, audience)?;
        verifier_acces(
            self.tarif(audience),
            true,
            &conditions,
            &acceptations,
            abonnement.as_ref(),
            self.maintenant(),
        )
        .map_err(ErreurAcces::Refuse)
    }
}

pub enum ErreurAcces {
    Refuse(ConditionManquante),
    Domaine(Erreur),
}

impl From<Erreur> for ErreurAcces {
    fn from(e: Erreur) -> Self {
        Self::Domaine(e)
    }
}

impl From<ErreurAcces> for ErreurApi {
    fn from(e: ErreurAcces) -> Self {
        match e {
            ErreurAcces::Domaine(e) => e.into(),
            ErreurAcces::Refuse(ConditionManquante::ConditionsNonAcceptees {
                service,
                version,
            }) => {
                let mut a: ErreurApi = Erreur::ConditionsNonAcceptees.into();
                a.ajouter("service", json!(service));
                a.ajouter("version", json!(version));
                a
            }
            ErreurAcces::Refuse(ConditionManquante::AbonnementRequis) => {
                let mut a: ErreurApi = Erreur::AbonnementRequis.into();
                a.statut = StatusCode::PAYMENT_REQUIRED;
                a
            }
            // Le droit est vérifié avant ; si on arrive ici, c'est un refus sec.
            ErreurAcces::Refuse(ConditionManquante::Droit) => ErreurApi::new(
                StatusCode::FORBIDDEN,
                "account.droit_requis",
                "droit requis",
            ),
        }
    }
}

fn identifiant(service: &Service, c: &Acceptation) -> Value {
    let _ = service;
    json!({
        "service": c.service, "version": c.version, "fingerprint": c.empreinte,
        "accepted_at": c.accepte_le.0,
    })
}

fn version_json(v: &VersionConditions) -> Value {
    json!({
        "service": v.service, "version": v.version, "fingerprint": v.empreinte,
        "effective_at": v.en_vigueur.0, "grace_until": v.grace_jusqu.map(|g| g.0),
    })
}

/// Ce que la personne doit voir : chaque version en vigueur et si elle l'a acceptée, ses
/// consentements (les trois finalités, refusées par défaut) et ses abonnements.
async fn mes_conditions(State(service): State<Arc<Service>>, porteur: Porteur) -> R<Json<Value>> {
    let store = service.comptes.store();
    let toutes = store.versions_conditions()?;
    let maintenant = service.maintenant();
    let acceptations = store.acceptations_du_compte(porteur.compte.id)?;
    let mut portees: Vec<Option<&str>> = vec![None];
    for v in &toutes {
        let p = v.service.as_deref();
        if !portees.contains(&p) {
            portees.push(p);
        }
    }
    let applicables: Vec<Value> = portees
        .into_iter()
        .filter_map(|p| en_vigueur(&toutes, p, maintenant))
        .map(|v| {
            let mut j = version_json(v);
            j["accepted"] = json!(acceptations.iter().any(|a| a.couvre(v)));
            j
        })
        .collect();
    let consentements = store.consentements_du_compte(porteur.compte.id)?;
    let consents: Vec<Value> = Finalite::TOUTES
        .into_iter()
        .map(|f| {
            let c = consentements.iter().find(|c| c.finalite == f);
            json!({
                "purpose": f.code(),
                "granted": c.is_some_and(|c| c.accorde),
                "decided_at": c.map(|c| c.date.0),
            })
        })
        .collect();
    let abonnements: Vec<Value> = store
        .abonnements_du_compte(porteur.compte.id)?
        .iter()
        .map(|a| json!({ "service": a.service, "state": a.etat, "period_end": a.periode_fin.map(|p| p.0) }))
        .collect();
    Ok(Json(json!({
        "conditions": applicables,
        "consents": consents,
        "subscriptions": abonnements,
    })))
}

#[derive(Deserialize)]
struct DemandeAcceptation {
    #[serde(default)]
    service: Option<String>,
    version: u32,
    /// L'empreinte du texte que la personne a réellement lu.
    fingerprint: String,
}

/// Accepter une version : elle doit exister, être en vigueur, et l'empreinte annoncée doit
/// être celle publiée (on n'accepte pas un texte qu'on n'a pas vu).
async fn accepter(
    State(service): State<Arc<Service>>,
    porteur: Porteur,
    Json(d): Json<DemandeAcceptation>,
) -> R<Json<Value>> {
    let store = service.comptes.store();
    let toutes = store.versions_conditions()?;
    let maintenant = service.maintenant();
    let v = toutes
        .iter()
        .find(|v| v.service == d.service && v.version == d.version && v.en_vigueur <= maintenant)
        .ok_or(Erreur::ConditionsInconnues)?;
    if v.empreinte != d.fingerprint {
        return Err(Erreur::ConditionsInconnues.into());
    }
    let a = Acceptation {
        compte: porteur.compte.id,
        service: v.service.clone(),
        version: v.version,
        empreinte: v.empreinte.clone(),
        accepte_le: maintenant,
        appareil: Some(porteur.appareil.to_string()),
    };
    store.accepter_conditions(&a)?;
    auditer(
        &service,
        NouvelleEntree {
            action: "conditions.acceptation".into(),
            compte: Some(porteur.compte.id),
            appareil: Some(porteur.appareil.to_string()),
            details: json!({ "service": a.service, "version": a.version, "fingerprint": a.empreinte }),
            ..Default::default()
        },
    );
    Ok(Json(identifiant(&service, &a)))
}

#[derive(Deserialize)]
struct DemandeConsentement {
    granted: bool,
}

/// Poser ou retirer un consentement. Ne conditionne jamais l'accès à un service.
async fn consentir(
    State(service): State<Arc<Service>>,
    porteur: Porteur,
    Path(finalite): Path<String>,
    Json(d): Json<DemandeConsentement>,
) -> R<Json<Value>> {
    let finalite = Finalite::depuis_code(&finalite).ok_or(Erreur::ConditionsInconnues)?;
    let store = service.comptes.store();
    let version =
        en_vigueur(&store.versions_conditions()?, None, service.maintenant()).map(|v| v.version);
    let c = Consentement {
        compte: porteur.compte.id,
        finalite,
        accorde: d.granted,
        date: service.maintenant(),
        version,
    };
    store.poser_consentement(&c)?;
    auditer(
        &service,
        NouvelleEntree {
            action: "consentement.pose".into(),
            compte: Some(porteur.compte.id),
            appareil: Some(porteur.appareil.to_string()),
            details: json!({ "purpose": finalite.code(), "granted": c.accorde, "version": version }),
            ..Default::default()
        },
    );
    Ok(Json(
        json!({ "purpose": finalite.code(), "granted": c.accorde }),
    ))
}

#[derive(Deserialize)]
struct DemandePublication {
    #[serde(default)]
    service: Option<String>,
    version: u32,
    fingerprint: String,
    /// Entrée en vigueur (ms Unix) ; maintenant par défaut.
    #[serde(default)]
    effective_at: Option<i64>,
    /// Durée de grâce après l'entrée en vigueur, en secondes.
    #[serde(default)]
    grace_secs: Option<u64>,
}

fn empreinte_valide(s: &str) -> bool {
    (16..=128).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn service_valide(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

async fn publier(
    State(service): State<Arc<Service>>,
    admin: Admin,
    Json(d): Json<DemandePublication>,
) -> R<Json<Value>> {
    admin.exiger_reauth(&service)?;
    if d.version == 0
        || !empreinte_valide(&d.fingerprint)
        || d.service.as_deref().is_some_and(|s| !service_valide(s))
    {
        return Err(ErreurApi::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "account.conditions_invalides",
            "version, empreinte hexadécimale ou service invalide",
        ));
    }
    let en_vigueur = d
        .effective_at
        .map(Instant)
        .unwrap_or_else(|| service.maintenant());
    let v = VersionConditions {
        service: d.service,
        version: d.version,
        empreinte: d.fingerprint.to_ascii_lowercase(),
        en_vigueur,
        grace_jusqu: d.grace_secs.map(|s| en_vigueur.plus_ms(s * 1000)),
    };
    service.comptes.store().publier_conditions(&v)?;
    auditer(
        &service,
        NouvelleEntree {
            action: "conditions.publication".into(),
            auteur: Some(admin.compte.id),
            details: version_json(&v),
            ..Default::default()
        },
    );
    Ok(Json(version_json(&v)))
}

/// Toutes les versions publiées, avec le nombre de comptes qui les ont acceptées.
async fn versions(State(service): State<Arc<Service>>, _admin: Admin) -> R<Json<Value>> {
    let store = service.comptes.store();
    let toutes = store.versions_conditions()?;
    let comptes = store.comptes()?;
    let mut acceptations = Vec::new();
    for c in &comptes {
        acceptations.extend(store.acceptations_du_compte(c.id)?);
    }
    let liste: Vec<Value> = toutes
        .iter()
        .map(|v| {
            let mut j = version_json(v);
            j["accepted_by"] = json!(acceptations.iter().filter(|a| a.couvre(v)).count());
            j
        })
        .collect();
    Ok(Json(json!({
        "versions": liste,
        "accounts": comptes.len(),
        "paid_services": service.reglages.services_payants,
    })))
}

fn id_compte(id: &str) -> R<CompteId> {
    uuid::Uuid::parse_str(id)
        .map(CompteId)
        .map_err(|_| Erreur::CompteInconnu.into())
}

/// Acceptations, consentements et abonnements d'un compte (lecture d'administration).
async fn du_compte(
    State(service): State<Arc<Service>>,
    _admin: Admin,
    Path(id): Path<String>,
) -> R<Json<Value>> {
    let id = id_compte(&id)?;
    let store = service.comptes.store();
    store.compte(id)?.ok_or(Erreur::CompteInconnu)?;
    Ok(Json(json!({
        "acceptances": store.acceptations_du_compte(id)?.iter().map(|a| identifiant(&service, a)).collect::<Vec<_>>(),
        "consents": store.consentements_du_compte(id)?.iter().map(|c| json!({
            "purpose": c.finalite.code(), "granted": c.accorde, "decided_at": c.date.0, "version": c.version,
        })).collect::<Vec<_>>(),
        "subscriptions": store.abonnements_du_compte(id)?.iter().map(|a| json!({
            "service": a.service, "state": a.etat, "period_end": a.periode_fin.map(|p| p.0),
        })).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
struct DemandeAbonnement {
    state: EtatAbonnement,
    #[serde(default)]
    period_end: Option<i64>,
}

/// Pose à la main l'état d'abonnement d'un compte (aucun paiement n'est effectué ni lu :
/// c'est le point d'entrée qu'un futur fournisseur de paiement appellera).
async fn abonnement_poser(
    State(service): State<Arc<Service>>,
    admin: Admin,
    Path((id, nom)): Path<(String, String)>,
    Json(d): Json<DemandeAbonnement>,
) -> R<Json<Value>> {
    admin.exiger_reauth(&service)?;
    if !service_valide(&nom) {
        return Err(Erreur::ConditionsInconnues.into());
    }
    let id = id_compte(&id)?;
    let store = service.comptes.store();
    store.compte(id)?.ok_or(Erreur::CompteInconnu)?;
    let avant = store.abonnement(id, &nom)?;
    let a = Abonnement {
        compte: id,
        service: nom,
        etat: d.state,
        periode_fin: d.period_end.map(Instant),
    };
    store.poser_abonnement(&a)?;
    auditer(
        &service,
        NouvelleEntree {
            action: "abonnement.pose".into(),
            auteur: Some(admin.compte.id),
            compte: Some(id),
            details: json!({
                "service": a.service,
                "avant": avant.map(|x| x.etat),
                "apres": a.etat,
                "period_end": a.periode_fin.map(|p| p.0),
            }),
            ..Default::default()
        },
    );
    Ok(Json(
        json!({ "service": a.service, "state": a.etat, "period_end": a.periode_fin.map(|p| p.0) }),
    ))
}
