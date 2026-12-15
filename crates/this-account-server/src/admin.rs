//! L'API d'administration : `/v1/admin/*`.
//!
//! - **Rôle `admin` obligatoire**, relu dans l'IAM à chaque requête (pas dans le jeton) :
//!   un retrait du rôle ferme la console à l'instant. Tout autre compte reçoit 403.
//! - **Ré-authentification récente** pour les gestes destructeurs : le jeton doit porter un
//!   `ext.auth_time` (instant de la dernière vérification par code) de moins de
//!   [`REAUTH_MAX_SECS`]. Sinon 401 `account.reauth_requise` : l'admin repasse par
//!   `/v1/auth/start` + `/v1/auth/verify`.
//! - **Chaque geste est audité** : auteur (l'admin), cible (le compte), avant/après.
//! - Les codes de vérification simulés ne sortent que par `GET /v1/admin/verification-codes`,
//!   et chaque lecture est auditée (décision 5f7bb465).
//!
//! Le premier admin ne s'obtient pas ici : c'est la sous-commande `admin grant` du binaire
//! (voir [`crate::cli`]).

use std::sync::Arc;

use axum::extract::{FromRequestParts, Path, Query, State};
use axum::http::request::Parts;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use this_account::droits::{CATALOGUE, Droit};
use this_account::store::{StoreAppareils, StoreComptes, StoreIdentites};
use this_account::{
    AppareilId, Compte, CompteId, Erreur, EtatChallenge, StatutCompte, TypeIdentite,
};

use crate::Service;
use crate::alea::AleaOs;
use crate::api::{ErreurApi, Porteur, R, auditer, vue_appareil, vue_compte};
use crate::canal::masquer;
use crate::store_obrain::{EntreeAudit, Fermeture, Invitation, NouvelleEntree};

/// Âge maximal de la dernière vérification d'identité pour un geste destructeur.
pub const REAUTH_MAX_SECS: i64 = 10 * 60;
/// Durée de rétention d'un compte supprimé avant purge.
pub const RETENTION_MS: u64 = 30 * 24 * 3600 * 1000;
/// Durée de vie par défaut d'une invitation, et maximale.
pub const INVITATION_DEFAUT_SECS: u64 = 7 * 24 * 3600;
pub const INVITATION_MAX_SECS: u64 = 30 * 24 * 3600;

/// Le routeur `/v1/admin/*`.
pub fn routes(service: Arc<Service>) -> Router {
    Router::new()
        .route("/v1/admin/users", get(utilisateurs))
        .route(
            "/v1/admin/users/{id}",
            get(utilisateur).delete(utilisateur_supprimer),
        )
        .route("/v1/admin/users/{id}/suspend", post(utilisateur_suspendre))
        .route(
            "/v1/admin/users/{id}/reactivate",
            post(utilisateur_reactiver),
        )
        .route("/v1/admin/users/{id}/devices", get(appareils))
        .route(
            "/v1/admin/users/{id}/devices/{device}",
            delete(appareil_revoquer),
        )
        .route("/v1/admin/users/{id}/identities", get(identites))
        .route(
            "/v1/admin/users/{id}/identities/{kind}/{subject}",
            delete(identite_detacher),
        )
        .route(
            "/v1/admin/users/{id}/rights",
            get(droits_lire).post(droit_accorder),
        )
        .route("/v1/admin/users/{id}/rights/{right}", delete(droit_retirer))
        .route(
            "/v1/admin/users/{id}/sessions/revoke",
            post(sessions_revoquer),
        )
        .route("/v1/admin/rights", get(catalogue))
        .route(
            "/v1/admin/invitations",
            get(invitations).post(invitation_creer),
        )
        .route(
            "/v1/admin/invitations/{id}/expire",
            post(invitation_expirer),
        )
        .route("/v1/admin/audit", get(journal))
        .route("/v1/admin/verification-codes", get(codes_simules))
        .with_state(service)
}

// ── Garde ──────────────────────────────────────────────────────────────────────────────

/// Le porteur d'un jeton du service de comptes qui tient le rôle `admin`.
pub struct Admin {
    pub compte: Compte,
    /// `ext.auth_time` du jeton (secondes Unix).
    pub auth_time: Option<i64>,
}

impl FromRequestParts<Arc<Service>> for Admin {
    type Rejection = ErreurApi;

    async fn from_request_parts(parts: &mut Parts, service: &Arc<Service>) -> R<Self> {
        let porteur = Porteur::from_request_parts(parts, service).await?;
        if !service.droits.est_admin(porteur.compte.id) {
            return Err(ErreurApi::new(
                StatusCode::FORBIDDEN,
                "account.admin_requis",
                "rôle admin requis",
            ));
        }
        let auth_time = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .and_then(|j| service.emetteur.auth_time_du_jeton(j.trim()));
        Ok(Self {
            compte: porteur.compte,
            auth_time,
        })
    }
}

impl Admin {
    /// Exige une vérification d'identité de moins de [`REAUTH_MAX_SECS`].
    pub(crate) fn exiger_reauth(&self, service: &Service) -> R<()> {
        let maintenant = service.maintenant().0 / 1000;
        match self.auth_time {
            Some(t) if maintenant - t <= REAUTH_MAX_SECS && t <= maintenant + 60 => Ok(()),
            _ => Err(ErreurApi::new(
                StatusCode::UNAUTHORIZED,
                "account.reauth_requise",
                "geste sensible : reconnectez-vous (vérification par code) puis recommencez",
            )),
        }
    }
}

// ── Aides ──────────────────────────────────────────────────────────────────────────────

fn compte_id(id: &str) -> R<CompteId> {
    uuid::Uuid::parse_str(id)
        .map(CompteId)
        .map_err(|_| Erreur::CompteInconnu.into())
}

fn cible(service: &Service, id: &str) -> R<Compte> {
    Ok(service
        .comptes
        .store()
        .compte(compte_id(id)?)?
        .ok_or(Erreur::CompteInconnu)?)
}

fn noms(droits: &[Droit]) -> Vec<String> {
    droits.iter().map(Droit::nom).collect()
}

/// Un geste d'administration, audité : auteur, cible, avant, après.
fn auditer_geste(
    service: &Service,
    admin: &Admin,
    action: &str,
    cible: Option<CompteId>,
    avant: Value,
    apres: Value,
    extra: Value,
) {
    let mut details = json!({ "avant": avant, "apres": apres });
    if let (Some(d), Value::Object(e)) = (details.as_object_mut(), extra) {
        d.extend(e);
    }
    auditer(
        service,
        NouvelleEntree {
            action: action.into(),
            auteur: Some(admin.compte.id),
            compte: cible,
            details,
            ..Default::default()
        },
    );
}

/// Les comptes actifs qui tiennent le rôle admin.
fn admins_actifs(service: &Service) -> R<Vec<CompteId>> {
    Ok(service
        .comptes
        .store()
        .comptes()?
        .into_iter()
        .filter(|c| c.est_actif() && service.droits.est_admin(c.id))
        .map(|c| c.id)
        .collect())
}

/// Refuse un geste qui laisserait le service sans admin actif.
fn garder_dernier_admin(service: &Service, compte: CompteId) -> R<()> {
    let admins = admins_actifs(service)?;
    if admins == [compte] {
        return Err(Erreur::DernierAdmin.into());
    }
    Ok(())
}

/// Révoque toutes les sessions (familles de refresh, toutes audiences) de tous les
/// appareils du compte. Rend le nombre de familles révoquées.
pub(crate) fn revoquer_sessions(service: &Service, compte: CompteId) -> R<u64> {
    let mut total = 0;
    for a in service.comptes.store().appareils_du_compte(compte)? {
        total += service.emetteur.revoquer_appareil(compte, &a.id)?;
    }
    Ok(total)
}

fn vue_identifiants(service: &Service, compte: CompteId) -> R<Vec<Value>> {
    Ok(service
        .comptes
        .store()
        .identifiants_du_compte(compte)?
        .into_iter()
        .map(|i| {
            json!({
                "kind": i.kind().code(),
                "value": masquer(i.valeur.valeur()),
                "verified_at": i.verifie_le.0,
            })
        })
        .collect())
}

fn vue_admin(service: &Service, c: &Compte) -> R<Value> {
    let mut v = vue_compte(c);
    v["rights"] = json!(noms(&service.droits.de(c.id)?));
    v["identifiers"] = json!(vue_identifiants(service, c.id)?);
    if let Some(f) = service.comptes.store().fermeture(c.id)? {
        v["closed_at"] = json!(f.ferme_le.0);
        v["purge_after"] = json!(f.purge_apres.0);
    }
    Ok(v)
}

fn vue_invitation(service: &Service, i: &Invitation) -> Value {
    json!({
        "id": i.id,
        "rights": noms(&i.droits),
        "created_by": i.cree_par,
        "created_at": i.cree_le.0,
        "expires_at": i.expire_le.0,
        "note": i.note,
        "status": i.statut(service.maintenant()),
        "used_by": i.utilisee_par,
        "used_at": i.utilisee_le.map(|t| t.0),
    })
}

// ── Utilisateurs ───────────────────────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
struct Page {
    #[serde(default)]
    q: Option<String>,
    #[serde(default)]
    offset: Option<usize>,
    #[serde(default)]
    limit: Option<usize>,
}

const LIMITE_DEFAUT: usize = 50;
const LIMITE_MAX: usize = 200;

async fn utilisateurs(
    admin: Admin,
    State(service): State<Arc<Service>>,
    Query(p): Query<Page>,
) -> R<Json<Value>> {
    let _ = admin;
    let store = service.comptes.store();
    let q = p.q.as_deref().map(|q| q.trim().to_lowercase());
    let mut trouves = Vec::new();
    for c in store.comptes()? {
        let garde = match q.as_deref() {
            None | Some("") => true,
            Some(q) => {
                c.pseudo.contains(q.trim_start_matches('@'))
                    || c.id.to_string().starts_with(q)
                    || store
                        .identifiants_du_compte(c.id)?
                        .iter()
                        .any(|i| i.valeur.valeur().to_lowercase().contains(q))
            }
        };
        if garde {
            trouves.push(c);
        }
    }
    let total = trouves.len();
    let offset = p.offset.unwrap_or(0);
    let limit = p.limit.unwrap_or(LIMITE_DEFAUT).clamp(1, LIMITE_MAX);
    let page = trouves
        .iter()
        .skip(offset)
        .take(limit)
        .map(|c| vue_admin(&service, c))
        .collect::<R<Vec<_>>>()?;
    Ok(Json(json!({
        "users": page,
        "total": total,
        "offset": offset,
        "limit": limit,
    })))
}

async fn utilisateur(
    admin: Admin,
    State(service): State<Arc<Service>>,
    Path(id): Path<String>,
) -> R<Json<Value>> {
    let _ = admin;
    let c = cible(&service, &id)?;
    let store = service.comptes.store();
    let mut appareils = store.appareils_du_compte(c.id)?;
    appareils.sort_by_key(|a| a.ajoute_le);
    let identites: Vec<Value> = store
        .identites_du_compte(c.id)?
        .iter()
        .map(vue_identite)
        .collect();
    Ok(Json(json!({
        "account": vue_admin(&service, &c)?,
        "devices": appareils.iter().map(vue_appareil).collect::<Vec<_>>(),
        "linked_identities": identites,
    })))
}

async fn utilisateur_suspendre(
    admin: Admin,
    State(service): State<Arc<Service>>,
    Path(id): Path<String>,
) -> R<Json<Value>> {
    admin.exiger_reauth(&service)?;
    let mut c = cible(&service, &id)?;
    if c.statut == StatutCompte::Closed {
        return Err(Erreur::CompteInactif.into());
    }
    garder_dernier_admin(&service, c.id)?;
    let avant = c.statut;
    c.statut = StatutCompte::Suspended;
    service.comptes.store().maj_compte(&c)?;
    let sessions = revoquer_sessions(&service, c.id)?;
    auditer_geste(
        &service,
        &admin,
        "admin.compte.suspendu",
        Some(c.id),
        json!({ "status": avant.code() }),
        json!({ "status": c.statut.code() }),
        json!({ "sessions_revoquees": sessions }),
    );
    Ok(Json(
        json!({ "account": vue_compte(&c), "sessions_revoked": sessions }),
    ))
}

async fn utilisateur_reactiver(
    admin: Admin,
    State(service): State<Arc<Service>>,
    Path(id): Path<String>,
) -> R<Json<Value>> {
    let mut c = cible(&service, &id)?;
    if c.statut != StatutCompte::Suspended {
        return Err(ErreurApi::new(
            StatusCode::CONFLICT,
            "account.pas_suspendu",
            "seul un compte suspendu se réactive",
        ));
    }
    let avant = c.statut;
    c.statut = StatutCompte::Active;
    service.comptes.store().maj_compte(&c)?;
    auditer_geste(
        &service,
        &admin,
        "admin.compte.reactive",
        Some(c.id),
        json!({ "status": avant.code() }),
        json!({ "status": c.statut.code() }),
        Value::Null,
    );
    Ok(Json(json!({ "account": vue_compte(&c) })))
}

/// Suppression **avec rétention** : le compte est clos (connexion refusée, identifiants
/// gardés pour qu'on ne les réattribue pas pendant la rétention), toutes ses sessions et
/// tous ses appareils sont révoqués, ses données restent jusqu'à `purge_after`.
async fn utilisateur_supprimer(
    admin: Admin,
    State(service): State<Arc<Service>>,
    Path(id): Path<String>,
) -> R<Json<Value>> {
    admin.exiger_reauth(&service)?;
    let mut c = cible(&service, &id)?;
    if c.statut == StatutCompte::Closed {
        return Err(Erreur::CompteInactif.into());
    }
    garder_dernier_admin(&service, c.id)?;
    let avant = c.statut;
    c.statut = StatutCompte::Closed;
    let store = service.comptes.store();
    store.maj_compte(&c)?;
    let sessions = revoquer_sessions(&service, c.id)?;
    let maintenant = service.maintenant();
    for a in store.appareils_du_compte(c.id)? {
        if !a.est_revoque() {
            store.modifier_appareil(&a.id, &mut |x| {
                x.revoque_le.get_or_insert(maintenant);
            })?;
        }
    }
    let f = Fermeture {
        compte: c.id,
        ferme_le: maintenant,
        purge_apres: maintenant.plus_ms(RETENTION_MS),
        par: Some(admin.compte.id),
    };
    store.noter_fermeture(&f)?;
    auditer_geste(
        &service,
        &admin,
        "admin.compte.supprime",
        Some(c.id),
        json!({ "status": avant.code() }),
        json!({ "status": c.statut.code(), "purge_after": f.purge_apres.0 }),
        json!({ "sessions_revoquees": sessions }),
    );
    Ok(Json(json!({
        "account": vue_compte(&c),
        "sessions_revoked": sessions,
        "purge_after": f.purge_apres.0,
    })))
}

// ── Appareils ──────────────────────────────────────────────────────────────────────────

async fn appareils(
    admin: Admin,
    State(service): State<Arc<Service>>,
    Path(id): Path<String>,
) -> R<Json<Value>> {
    let _ = admin;
    let c = cible(&service, &id)?;
    let mut liste = service.comptes.store().appareils_du_compte(c.id)?;
    liste.sort_by_key(|a| a.ajoute_le);
    Ok(Json(json!({
        "devices": liste.iter().map(vue_appareil).collect::<Vec<_>>(),
    })))
}

async fn appareil_revoquer(
    admin: Admin,
    State(service): State<Arc<Service>>,
    Path((id, appareil)): Path<(String, String)>,
) -> R<Json<Value>> {
    admin.exiger_reauth(&service)?;
    let c = cible(&service, &id)?;
    let appareil: AppareilId =
        serde_json::from_value(json!(appareil)).map_err(|_| Erreur::AppareilInconnu)?;
    let avant = service
        .comptes
        .store()
        .appareil(&appareil)?
        .filter(|a| a.compte == c.id)
        .ok_or(Erreur::AppareilInconnu)?;
    service.comptes.revoquer_appareil(c.id, &appareil)?;
    let sessions = service.emetteur.revoquer_appareil(c.id, &appareil)?;
    auditer_geste(
        &service,
        &admin,
        "admin.appareil.revoque",
        Some(c.id),
        json!({ "device": appareil.as_str(), "revoked_at": avant.revoque_le.map(|t| t.0) }),
        json!({ "device": appareil.as_str(), "revoked": true }),
        json!({ "sessions_revoquees": sessions }),
    );
    Ok(Json(
        json!({ "revoked": true, "sessions_revoked": sessions }),
    ))
}

// ── Identités rattachées ───────────────────────────────────────────────────────────────

fn vue_identite(i: &this_account::IdentiteRattachee) -> Value {
    json!({
        "kind": i.kind.code(),
        "subject": i.sujet,
        "linked_at": i.rattache_le.0,
        "proof": i.preuve,
    })
}

async fn identites(
    admin: Admin,
    State(service): State<Arc<Service>>,
    Path(id): Path<String>,
) -> R<Json<Value>> {
    let _ = admin;
    let c = cible(&service, &id)?;
    let v: Vec<Value> = service
        .comptes
        .store()
        .identites_du_compte(c.id)?
        .iter()
        .map(vue_identite)
        .collect();
    Ok(Json(json!({ "linked_identities": v })))
}

async fn identite_detacher(
    admin: Admin,
    State(service): State<Arc<Service>>,
    Path((id, kind, sujet)): Path<(String, String, String)>,
) -> R<Json<Value>> {
    admin.exiger_reauth(&service)?;
    let c = cible(&service, &id)?;
    let kind: TypeIdentite =
        serde_json::from_value(json!(kind)).map_err(|_| Erreur::IdentiteInconnue)?;
    let avant = service
        .comptes
        .store()
        .detacher_identite(c.id, kind, &sujet)?;
    auditer_geste(
        &service,
        &admin,
        "admin.identite.detachee",
        Some(c.id),
        vue_identite(&avant),
        Value::Null,
        Value::Null,
    );
    Ok(Json(json!({ "detached": true })))
}

// ── Rôles et droits ────────────────────────────────────────────────────────────────────

async fn catalogue(admin: Admin) -> Json<Value> {
    let _ = admin;
    Json(json!({
        "services": CATALOGUE.iter().map(|s| json!({
            "service": s.id,
            "roles": s.roles,
            "reserved": s.reserve,
        })).collect::<Vec<_>>(),
    }))
}

async fn droits_lire(
    admin: Admin,
    State(service): State<Arc<Service>>,
    Path(id): Path<String>,
) -> R<Json<Value>> {
    let _ = admin;
    let c = cible(&service, &id)?;
    Ok(Json(json!({ "rights": noms(&service.droits.de(c.id)?) })))
}

#[derive(Debug, Deserialize)]
struct DemandeDroit {
    right: String,
}

async fn droit_accorder(
    admin: Admin,
    State(service): State<Arc<Service>>,
    Path(id): Path<String>,
    Json(d): Json<DemandeDroit>,
) -> R<Json<Value>> {
    let c = cible(&service, &id)?;
    let droit = Droit::lire(&d.right)?;
    let avant = service.droits.de(c.id)?;
    let change = service.droits.accorder(c.id, &droit)?;
    let apres = service.droits.de(c.id)?;
    auditer_geste(
        &service,
        &admin,
        "admin.droit.accorde",
        Some(c.id),
        json!(noms(&avant)),
        json!(noms(&apres)),
        json!({ "droit": droit.nom(), "change": change }),
    );
    Ok(Json(json!({ "rights": noms(&apres), "changed": change })))
}

async fn droit_retirer(
    admin: Admin,
    State(service): State<Arc<Service>>,
    Path((id, droit)): Path<(String, String)>,
) -> R<Json<Value>> {
    admin.exiger_reauth(&service)?;
    let c = cible(&service, &id)?;
    let droit = Droit::lire(&droit)?;
    if droit == Droit::admin() {
        garder_dernier_admin(&service, c.id)?;
    }
    let avant = service.droits.de(c.id)?;
    let change = service.droits.retirer(c.id, &droit)?;
    let apres = service.droits.de(c.id)?;
    auditer_geste(
        &service,
        &admin,
        "admin.droit.retire",
        Some(c.id),
        json!(noms(&avant)),
        json!(noms(&apres)),
        json!({ "droit": droit.nom(), "change": change }),
    );
    Ok(Json(json!({ "rights": noms(&apres), "changed": change })))
}

// ── Sessions ───────────────────────────────────────────────────────────────────────────

async fn sessions_revoquer(
    admin: Admin,
    State(service): State<Arc<Service>>,
    Path(id): Path<String>,
) -> R<Json<Value>> {
    admin.exiger_reauth(&service)?;
    let c = cible(&service, &id)?;
    let n = revoquer_sessions(&service, c.id)?;
    auditer_geste(
        &service,
        &admin,
        "admin.sessions.revoquees",
        Some(c.id),
        Value::Null,
        json!({ "sessions_revoquees": n }),
        Value::Null,
    );
    Ok(Json(json!({ "sessions_revoked": n })))
}

// ── Invitations ────────────────────────────────────────────────────────────────────────

async fn invitations(admin: Admin, State(service): State<Arc<Service>>) -> R<Json<Value>> {
    let _ = admin;
    let v: Vec<Value> = service
        .comptes
        .store()
        .invitations()?
        .iter()
        .map(|i| vue_invitation(&service, i))
        .collect();
    Ok(Json(json!({ "invitations": v })))
}

#[derive(Debug, Deserialize)]
struct DemandeInvitation {
    #[serde(default)]
    rights: Vec<String>,
    #[serde(default)]
    expires_in_secs: Option<u64>,
    #[serde(default)]
    note: Option<String>,
}

/// Crée une invitation. Le secret est rendu UNE fois, ici ; seul son haché est gardé, et
/// il n'est ni journalisé ni audité.
async fn invitation_creer(
    admin: Admin,
    State(service): State<Arc<Service>>,
    Json(d): Json<DemandeInvitation>,
) -> R<Response> {
    let mut droits = d
        .rights
        .iter()
        .map(|r| Droit::lire(r))
        .collect::<Result<Vec<_>, _>>()?;
    droits.sort();
    droits.dedup();
    let ttl = d
        .expires_in_secs
        .unwrap_or(INVITATION_DEFAUT_SECS)
        .clamp(60, INVITATION_MAX_SECS);
    let mut octets = [0u8; 32];
    use this_account::Alea;
    AleaOs.remplir(&mut octets);
    let secret = format!("inv_{}", hex::encode(octets));
    let mut id = [0u8; 16];
    AleaOs.remplir(&mut id);
    let maintenant = service.maintenant();
    let invitation = Invitation {
        id: uuid::Builder::from_random_bytes(id).into_uuid().to_string(),
        hache: Invitation::hacher(&secret),
        droits,
        cree_par: Some(admin.compte.id),
        cree_le: maintenant,
        expire_le: maintenant.plus_ms(ttl * 1000),
        note: d
            .note
            .map(|n| n.trim().chars().take(200).collect::<String>()),
        expiree_le: None,
        utilisee_par: None,
        utilisee_le: None,
    };
    service.comptes.store().inserer_invitation(&invitation)?;
    let vue = vue_invitation(&service, &invitation);
    auditer_geste(
        &service,
        &admin,
        "admin.invitation.creee",
        None,
        Value::Null,
        vue.clone(),
        Value::Null,
    );
    Ok((
        StatusCode::CREATED,
        Json(json!({ "invitation": vue, "secret": secret })),
    )
        .into_response())
}

async fn invitation_expirer(
    admin: Admin,
    State(service): State<Arc<Service>>,
    Path(id): Path<String>,
) -> R<Json<Value>> {
    let maintenant = service.maintenant();
    let mut avant = None;
    let i = service.comptes.store().modifier_invitation(&id, &mut |i| {
        avant = Some(i.statut(maintenant));
        if i.utilisee_par.is_some() {
            return Err(Erreur::InvitationInvalide);
        }
        i.expiree_le.get_or_insert(maintenant);
        Ok(())
    })?;
    auditer_geste(
        &service,
        &admin,
        "admin.invitation.expiree",
        None,
        json!({ "id": i.id, "status": avant }),
        json!({ "id": i.id, "status": i.statut(maintenant) }),
        Value::Null,
    );
    Ok(Json(json!({ "invitation": vue_invitation(&service, &i) })))
}

// ── Journal d'audit ────────────────────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
struct FiltreAudit {
    /// Préfixe d'action (`admin.`, `auth.connexion`…).
    #[serde(default)]
    action: Option<String>,
    /// Le compte concerné (cible).
    #[serde(default)]
    account: Option<String>,
    /// L'auteur d'un geste d'administration.
    #[serde(default)]
    author: Option<String>,
    /// Bornes en ms Unix (incluses).
    #[serde(default)]
    since: Option<i64>,
    #[serde(default)]
    until: Option<i64>,
    #[serde(default)]
    offset: Option<usize>,
    #[serde(default)]
    limit: Option<usize>,
}

async fn journal(
    admin: Admin,
    State(service): State<Arc<Service>>,
    Query(f): Query<FiltreAudit>,
) -> R<Json<Value>> {
    let _ = admin;
    let compte = f.account.as_deref().map(compte_id).transpose()?;
    let auteur = f.author.as_deref().map(compte_id).transpose()?;
    let garde = |e: &EntreeAudit| {
        f.action.as_deref().is_none_or(|a| e.action.starts_with(a))
            && compte.is_none_or(|c| e.compte == Some(c))
            && auteur.is_none_or(|a| e.auteur == Some(a))
            && f.since.is_none_or(|t| e.horodatage.0 >= t)
            && f.until.is_none_or(|t| e.horodatage.0 <= t)
    };
    // Du plus récent au plus ancien.
    let tout: Vec<EntreeAudit> = service
        .comptes
        .store()
        .audit()?
        .into_iter()
        .rev()
        .filter(garde)
        .collect();
    let offset = f.offset.unwrap_or(0);
    let limit = f.limit.unwrap_or(LIMITE_DEFAUT).clamp(1, LIMITE_MAX);
    Ok(Json(json!({
        "entries": tout.iter().skip(offset).take(limit).collect::<Vec<_>>(),
        "total": tout.len(),
        "offset": offset,
        "limit": limit,
    })))
}

// ── Codes de vérification simulés ──────────────────────────────────────────────────────

/// Les codes simulés **en cours** (challenge encore ouvert), par identifiant masqué. C'est
/// la SEULE route qui expose un code ; chaque lecture est auditée.
async fn codes_simules(admin: Admin, State(service): State<Arc<Service>>) -> R<Json<Value>> {
    let Some(console) = service.canal.console() else {
        return Ok(Json(json!({ "channel": service.canal.nom(), "codes": [] })));
    };
    let maintenant = service.maintenant();
    let store = service.comptes.store();
    let mut codes = Vec::new();
    for (identifiant, emis) in console.tous() {
        let Some(ch) = store.dernier_challenge(&identifiant)? else {
            continue;
        };
        if ch.etat_a(maintenant) != EtatChallenge::Emis {
            continue;
        }
        codes.push(json!({
            "identifier": masquer(identifiant.valeur()),
            "kind": identifiant.kind().code(),
            "code": emis.code,
            "issued_at": emis.emis_le.0,
            "expires_at": ch.expire_le.0,
            "remaining_attempts": ch.essais_restants(),
        }));
    }
    let masques: Vec<Value> = codes.iter().map(|c| c["identifier"].clone()).collect();
    auditer(
        &service,
        NouvelleEntree {
            action: "admin.codes.lus".into(),
            auteur: Some(admin.compte.id),
            details: json!({ "nombre": codes.len(), "identifiants": masques }),
            ..Default::default()
        },
    );
    Ok(Json(
        json!({ "channel": service.canal.nom(), "codes": codes }),
    ))
}
