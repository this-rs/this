//! Les routes publiques du service de comptes.
//!
//! Aucune règle métier ici : elles vivent dans `this_account::Comptes`. Ce module lit la
//! requête, applique la limitation de débit, appelle le domaine, journalise, répond.
//!
//! Deux invariants de sécurité sont tenus ici et prouvés par les tests HTTP :
//! - la réponse de `/v1/auth/start` ne dépend pas de l'existence du compte ;
//! - le code en clair ne figure dans AUCUNE réponse (il ne sort que par le canal).

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use axum::extract::{ConnectInfo, FromRequestParts, Path, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Extension, Json, Router};
use chrono::NaiveDate;
use serde::Deserialize;
use serde_json::{Value, json};
use this::core::auth::AuthContext;
use this_account::descripteur::genre;
use this_account::droits::Droit;
use this_account::regles::normaliser_pseudo;
use this_account::store::{StoreAppareils, StoreComptes, StoreIdentites};
use this_account::{
    Appareil, AppareilId, CleAppareil, Compte, CompteId, Erreur, Identifiant, IdentifiantNormalise,
    Indicatif, Inscription, IssueVerification, Plateforme, Profil,
};

use crate::Service;
use crate::alea::AleaOs;
use crate::canal::masquer;
use crate::emetteur::{
    AUDIENCE_COMPTE, AUDIENCES_SERVICES, AUDIENCES_SOUS_DROIT, DemandeJetons, ErreurEmission,
    Jetons,
};
use crate::store_obrain::{Invitation, NouvelleEntree};
use this_account::conditions::Acces;

/// Le routeur des routes publiques.
pub fn routes(service: Arc<Service>) -> Router {
    Router::new()
        .route("/v1/auth/start", post(auth_start))
        .route("/v1/auth/verify", post(auth_verify))
        .route("/v1/auth/signup", post(auth_signup))
        .route("/v1/me", get(me).patch(me_patch))
        .route("/v1/me/profile", get(profil_lire).put(profil_ecrire))
        .route("/v1/me/identifiers", post(identifiant_ajouter))
        .route("/v1/me/invitation", post(invitation_accepter))
        .route("/v1/me/devices", get(appareils))
        .route("/v1/me/service-token", post(jeton_de_service))
        .route("/v1/me/services", get(services))
        .route("/v1/me/devices/{id}", delete(appareil_revoquer))
        .route("/v1/username-available", get(pseudo_disponible))
        .with_state(service)
}

// ── Erreurs ────────────────────────────────────────────────────────────────────────────

/// Une erreur HTTP : `{"error": {"code", "message"}, ...extra}`.
#[derive(Debug)]
pub struct ErreurApi {
    pub(crate) statut: StatusCode,
    code: String,
    message: String,
    extra: serde_json::Map<String, Value>,
    reessayer_apres_ms: Option<u64>,
}

impl ErreurApi {
    pub(crate) fn ajouter(&mut self, cle: &str, valeur: Value) {
        self.extra.insert(cle.into(), valeur);
    }

    pub(crate) fn new(statut: StatusCode, code: &str, message: impl Into<String>) -> Self {
        Self {
            statut,
            code: code.to_string(),
            message: message.into(),
            extra: Default::default(),
            reessayer_apres_ms: None,
        }
    }

    fn trop_de_requetes(attente_ms: u64) -> Self {
        let mut e = Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            "account.trop_de_requetes",
            "trop de requêtes, réessayez plus tard",
        );
        e.extra
            .insert("retry_after".into(), json!(attente_ms.div_ceil(1000)));
        e.reessayer_apres_ms = Some(attente_ms);
        e
    }

    fn non_authentifie() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "account.non_authentifie",
            "jeton d'accès du service de comptes requis",
        )
    }
}

impl From<Erreur> for ErreurApi {
    fn from(e: Erreur) -> Self {
        let statut = StatusCode::from_u16(genre(&e).http_status())
            .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let mut a = Self::new(statut, e.code(), e.to_string());
        match &e {
            Erreur::CodeIncorrect { restants } => {
                a.extra.insert("remaining_attempts".into(), json!(restants));
            }
            Erreur::ConflitVersion { actuelle, .. } => {
                a.extra.insert("current_revision".into(), json!(actuelle));
            }
            Erreur::Stockage(detail) => {
                tracing::error!("stockage : {detail}");
                a.message = "erreur interne".into();
            }
            _ => {}
        }
        a
    }
}

impl From<ErreurEmission> for ErreurApi {
    fn from(e: ErreurEmission) -> Self {
        match e {
            ErreurEmission::AudienceRefusee(aud) => Self::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "account.audience_refusee",
                format!("audience non prise en charge : {aud}"),
            ),
            ErreurEmission::NonDisponible(quoi) => Self::new(
                StatusCode::NOT_IMPLEMENTED,
                "account.non_disponible",
                quoi.to_string(),
            ),
            ErreurEmission::Interne(detail) => {
                tracing::error!("émission de jetons : {detail}");
                Self::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "account.emission",
                    "émission des jetons impossible",
                )
            }
        }
    }
}

impl IntoResponse for ErreurApi {
    fn into_response(self) -> Response {
        let mut corps = serde_json::Map::new();
        corps.insert(
            "error".into(),
            json!({ "code": self.code, "message": self.message }),
        );
        corps.extend(self.extra);
        let mut r = (self.statut, Json(Value::Object(corps))).into_response();
        if let Some(ms) = self.reessayer_apres_ms
            && let Ok(v) = header::HeaderValue::from_str(&ms.div_ceil(1000).to_string())
        {
            r.headers_mut().insert(header::RETRY_AFTER, v);
        }
        r
    }
}

pub(crate) type R<T> = Result<T, ErreurApi>;

// ── Entrées communes ───────────────────────────────────────────────────────────────────

/// L'adresse du client : la socket, ou `X-Forwarded-For` (premier saut) si le serveur est
/// configuré derrière un proxy de confiance.
fn ip_client(service: &Service, headers: &HeaderMap, connexion: Option<SocketAddr>) -> String {
    if service.reglages.faire_confiance_x_forwarded_for
        && let Some(ip) = headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(',').next())
            .and_then(|v| v.trim().parse::<IpAddr>().ok())
    {
        return ip.to_string();
    }
    connexion.map_or_else(|| "inconnue".into(), |a| a.ip().to_string())
}

fn connexion(req_ext: &Option<Extension<ConnectInfo<SocketAddr>>>) -> Option<SocketAddr> {
    req_ext.as_ref().map(|c| c.0.0)
}

fn lire_identifiant(
    service: &Service,
    saisie: &str,
    indicatif: Option<&str>,
) -> R<IdentifiantNormalise> {
    if saisie.contains('@') {
        return Ok(IdentifiantNormalise::email(saisie)?);
    }
    let t = saisie.trim();
    let ind = match (indicatif, service.reglages.indicatif_defaut) {
        (Some(s), _) => Indicatif::lire(s)?,
        (None, Some(n)) => Indicatif::new(n)?,
        // `+…` / `00…` fait foi : l'indicatif passé est ignoré par la normalisation.
        (None, None) if t.starts_with('+') || t.starts_with("00") => Indicatif::new(1)?,
        (None, None) => return Err(Erreur::IndicatifInvalide.into()),
    };
    Ok(IdentifiantNormalise::telephone(ind, saisie)?)
}

fn limiter(service: &Service, cle: &str, regle: crate::limite::Regle) -> R<()> {
    service
        .limiteur
        .passer(cle, regle, service.maintenant())
        .map_err(ErreurApi::trop_de_requetes)
}

pub(crate) fn auditer(service: &Service, entree: NouvelleEntree) {
    if let Err(e) = service
        .comptes
        .store()
        .journaliser(entree, service.maintenant())
    {
        tracing::error!("audit non écrit : {e}");
    }
}

pub(crate) fn vue_compte(c: &Compte) -> Value {
    json!({
        "id": c.id,
        "username": c.pseudo,
        "birthdate": c.naissance,
        "status": c.statut.code(),
        "created_at": c.cree_le.0,
    })
}

pub(crate) fn vue_appareil(a: &Appareil) -> Value {
    json!({
        "id": a.id,
        "name": a.nom,
        "platform": a.plateforme,
        "public_key": a.cle.hex(),
        "added_at": a.ajoute_le.0,
        "last_seen": a.derniere_vue.0,
        "revoked_at": a.revoque_le.map(|i| i.0),
    })
}

/// Ce qu'un client présente pour son appareil.
#[derive(Debug, Deserialize)]
struct AppareilSaisi {
    device_pubkey: String,
    #[serde(default)]
    device_name: Option<String>,
    platform: Plateforme,
}

fn enregistrer_appareil(service: &Service, compte: CompteId, a: &AppareilSaisi) -> R<Appareil> {
    let cle = CleAppareil::depuis_hex(&a.device_pubkey)?;
    let app = service.comptes.enregistrer_appareil(
        compte,
        cle,
        a.device_name.as_deref().unwrap_or(""),
        a.platform,
    )?;
    if app.est_revoque() {
        return Err(ErreurApi::new(
            StatusCode::FORBIDDEN,
            "account.appareil_revoque",
            "cet appareil a été révoqué",
        ));
    }
    service.comptes.appareil_vu(&app.id)?;
    Ok(app)
}

fn emettre(service: &Service, compte: CompteId, appareil: &Appareil) -> R<Jetons> {
    Ok(service.emetteur.emettre(&DemandeJetons {
        compte,
        appareil: Some(appareil.id.clone()),
        audience: AUDIENCE_COMPTE.into(),
        // La vérification par code vient d'avoir lieu : c'est l'instant de référence de la
        // ré-authentification récente (gestes d'administration destructeurs).
        auth_time: Some(service.maintenant().0 / 1000),
    })?)
}

// ── /v1/auth/* ─────────────────────────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
struct DemandeStart {
    identifier: String,
    #[serde(default)]
    country_code: Option<String>,
}

async fn auth_start(
    State(service): State<Arc<Service>>,
    connexion_tcp: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    Json(d): Json<DemandeStart>,
) -> R<Response> {
    let ip = ip_client(&service, &headers, connexion(&connexion_tcp));
    limiter(
        &service,
        &format!("start:ip:{ip}"),
        service.regles.start_par_ip,
    )?;
    let id = lire_identifiant(&service, &d.identifier, d.country_code.as_deref())?;
    let maintenant = service.maintenant();
    service
        .limiteur
        .espacer(
            &format!("start:id:{}", id.valeur()),
            service.regles.renvoi_ms,
            maintenant,
        )
        .map_err(ErreurApi::trop_de_requetes)?;
    limiter(
        &service,
        &format!("start:id:{}", id.valeur()),
        service.regles.start_par_identifiant,
    )?;

    // Même chemin que l'identifiant soit connu ou non : challenge, envoi, audit.
    let (_challenge, code) = service
        .comptes
        .demarrer_verification(id.clone(), &mut AleaOs)?;
    if let Err(e) = service.canal.envoyer(&id, &code, maintenant) {
        tracing::error!(canal = service.canal.nom(), "envoi du code en échec : {e}");
    }
    drop(code);
    auditer(
        &service,
        NouvelleEntree {
            action: "auth.start".into(),
            identifiant: Some(masquer(id.valeur())),
            ip: Some(ip),
            details: json!({ "canal": service.canal.nom() }),
            ..Default::default()
        },
    );
    let politique = service.comptes.config().politique;
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({
            "status": "code_sent",
            "expires_in": politique.ttl_ms() / 1000,
            "resend_after": service.regles.renvoi_ms / 1000,
        })),
    )
        .into_response())
}

#[derive(Debug, Deserialize)]
struct DemandeVerify {
    identifier: String,
    #[serde(default)]
    country_code: Option<String>,
    code: String,
    #[serde(flatten)]
    appareil: AppareilSaisi,
}

async fn auth_verify(
    State(service): State<Arc<Service>>,
    connexion_tcp: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    Json(d): Json<DemandeVerify>,
) -> R<Response> {
    let ip = ip_client(&service, &headers, connexion(&connexion_tcp));
    limiter(
        &service,
        &format!("verify:ip:{ip}"),
        service.regles.verify_par_ip,
    )?;
    let id = lire_identifiant(&service, &d.identifier, d.country_code.as_deref())?;
    limiter(
        &service,
        &format!("verify:id:{}", id.valeur()),
        service.regles.verify_par_identifiant,
    )?;
    // La clé d'appareil est validée AVANT de consommer un essai.
    CleAppareil::depuis_hex(&d.appareil.device_pubkey)?;

    let challenge = service
        .comptes
        .store()
        .dernier_challenge(&id)?
        .ok_or(Erreur::ChallengeInconnu)?;
    let issue = service
        .comptes
        .verifier_code(&challenge.id, d.code.trim(), &mut AleaOs);
    let issue = match issue {
        Ok(i) => i,
        Err(e) => {
            auditer(
                &service,
                NouvelleEntree {
                    action: "auth.verify.echec".into(),
                    identifiant: Some(masquer(id.valeur())),
                    ip: Some(ip),
                    details: json!({ "erreur": e.code() }),
                    ..Default::default()
                },
            );
            return Err(e.into());
        }
    };
    match issue {
        IssueVerification::CompteExistant(compte) => {
            let app = enregistrer_appareil(&service, compte.id, &d.appareil)?;
            crate::amorce::nommer_si_prevu(&service, &compte)?;
            let jetons = emettre(&service, compte.id, &app)?;
            auditer(
                &service,
                NouvelleEntree {
                    action: "auth.connexion".into(),
                    compte: Some(compte.id),
                    appareil: Some(app.id.to_string()),
                    identifiant: Some(masquer(id.valeur())),
                    ip: Some(ip),
                    ..Default::default()
                },
            );
            Ok(Json(json!({
                "status": "signed_in",
                "account": vue_compte(&compte),
                "device": vue_appareil(&app),
                "tokens": jetons,
            }))
            .into_response())
        }
        IssueVerification::NouveauCompte(ticket) => {
            auditer(
                &service,
                NouvelleEntree {
                    action: "auth.verify.nouveau".into(),
                    identifiant: Some(masquer(id.valeur())),
                    ip: Some(ip),
                    ..Default::default()
                },
            );
            Ok(Json(json!({
                "status": "signup_required",
                "signup_ticket": ticket.as_str(),
                "expires_in": service.comptes.config().ttl_ticket_ms / 1000,
            }))
            .into_response())
        }
    }
}

#[derive(Debug, Deserialize)]
struct DemandeSignup {
    signup_ticket: String,
    username: String,
    #[serde(default)]
    birthdate: Option<NaiveDate>,
    /// Secret d'invitation : ses droits pré-attachés sont accordés au nouveau compte.
    #[serde(default)]
    invitation: Option<String>,
    #[serde(flatten)]
    appareil: AppareilSaisi,
}

async fn auth_signup(
    State(service): State<Arc<Service>>,
    connexion_tcp: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    Json(d): Json<DemandeSignup>,
) -> R<Response> {
    let ip = ip_client(&service, &headers, connexion(&connexion_tcp));
    limiter(
        &service,
        &format!("verify:ip:{ip}"),
        service.regles.verify_par_ip,
    )?;
    // Contrôles qui ne doivent pas brûler le ticket : clé valide et libre.
    let cle = CleAppareil::depuis_hex(&d.appareil.device_pubkey)?;
    if service
        .comptes
        .store()
        .appareil(&cle.appareil_id())?
        .is_some()
    {
        return Err(Erreur::AppareilDejaLie.into());
    }
    // Une invitation fautive refuse l'inscription AVANT de brûler le ticket.
    let invitation = d
        .invitation
        .as_deref()
        .map(|secret| invitation_utilisable(&service, secret))
        .transpose()?;
    let compte = match service.comptes.inscrire(
        &d.signup_ticket,
        Inscription {
            pseudo: d.username,
            naissance: d.birthdate,
        },
        &mut AleaOs,
    ) {
        Ok(c) => c,
        Err(e) => {
            auditer(
                &service,
                NouvelleEntree {
                    action: "auth.signup.echec".into(),
                    ip: Some(ip),
                    details: json!({ "erreur": e.code() }),
                    ..Default::default()
                },
            );
            return Err(e.into());
        }
    };
    // Tout compte naît `membre` ; une invitation y ajoute ses droits.
    service.droits.accorder(compte.id, &Droit::membre())?;
    let mut droits_invitation = Vec::new();
    if let Some(i) = invitation {
        droits_invitation = consommer_invitation(&service, &i, compte.id)?;
    }
    let app = enregistrer_appareil(&service, compte.id, &d.appareil)?;
    crate::amorce::nommer_si_prevu(&service, &compte)?;
    let jetons = emettre(&service, compte.id, &app)?;
    auditer(
        &service,
        NouvelleEntree {
            action: "compte.cree".into(),
            compte: Some(compte.id),
            appareil: Some(app.id.to_string()),
            ip: Some(ip),
            details: json!({ "droits_invitation": droits_invitation }),
            ..Default::default()
        },
    );
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "status": "signed_in",
            "account": vue_compte(&compte),
            "device": vue_appareil(&app),
            "tokens": jetons,
        })),
    )
        .into_response())
}

// ── /v1/me ─────────────────────────────────────────────────────────────────────────────

/// Le porteur d'un jeton d'accès du service de comptes.
///
/// Le compte vient du contexte posé par l'authentification du framework (jeton vérifié :
/// signature, émetteur, audience `account`, jeton d'accès) ; le serveur ne croit jamais un
/// identifiant fourni par le client. L'appareil vient du même jeton, et il doit être
/// encore actif : révoquer un appareil ferme ses jetons d'accès ici à l'instant, sans
/// attendre leur expiration.
pub struct Porteur {
    pub compte: Compte,
    pub appareil: AppareilId,
}

impl FromRequestParts<Arc<Service>> for Porteur {
    type Rejection = ErreurApi;

    async fn from_request_parts(parts: &mut Parts, service: &Arc<Service>) -> R<Self> {
        let Some(AuthContext::User { user_id, .. }) = parts.extensions.get::<AuthContext>() else {
            return Err(ErreurApi::non_authentifie());
        };
        let jeton = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or_else(ErreurApi::non_authentifie)?;
        let appareil = service
            .emetteur
            .appareil_du_jeton(jeton.trim())
            .ok_or_else(ErreurApi::non_authentifie)?;
        let store = service.comptes.store();
        let compte = store
            .compte(CompteId(*user_id))?
            .ok_or_else(ErreurApi::non_authentifie)?;
        if !compte.est_actif() {
            return Err(Erreur::CompteInactif.into());
        }
        let appareil = match store
            .appareils_du_compte(compte.id)?
            .into_iter()
            .find(|a| a.id.as_str() == appareil)
        {
            Some(a) if !a.est_revoque() => a.id,
            _ => {
                return Err(ErreurApi::new(
                    StatusCode::UNAUTHORIZED,
                    "account.appareil_revoque",
                    "l'appareil de cette session a été révoqué",
                ));
            }
        };
        Ok(Self { compte, appareil })
    }
}

async fn me(State(service): State<Arc<Service>>, porteur: Porteur) -> R<Json<Value>> {
    let compte = porteur.compte;
    let store = service.comptes.store();
    let identifiants: Vec<Value> = store
        .identifiants_du_compte(compte.id)?
        .into_iter()
        .map(|i| {
            json!({
                "kind": i.kind().code(),
                "value": i.valeur.valeur(),
                "verified_at": i.verifie_le.0,
            })
        })
        .collect();
    let identites: Vec<Value> = store
        .identites_du_compte(compte.id)?
        .into_iter()
        .map(|i| json!({ "kind": i.kind.code(), "subject": i.sujet, "linked_at": i.rattache_le.0 }))
        .collect();
    Ok(Json(json!({
        "account": vue_compte(&compte),
        "identifiers": identifiants,
        "linked_identities": identites,
    })))
}

#[derive(Debug, Deserialize)]
struct MajMe {
    #[serde(default)]
    username: Option<String>,
}

async fn me_patch(
    State(service): State<Arc<Service>>,
    porteur: Porteur,
    Json(maj): Json<MajMe>,
) -> R<Json<Value>> {
    let mut compte = porteur.compte;
    if let Some(p) = maj.username {
        let ancien = compte.pseudo.clone();
        compte.pseudo = normaliser_pseudo(&p)?;
        if compte.pseudo != ancien {
            service.comptes.store().maj_compte(&compte)?;
            auditer(
                &service,
                NouvelleEntree {
                    action: "compte.pseudo".into(),
                    compte: Some(compte.id),
                    details: json!({ "avant": ancien, "apres": compte.pseudo }),
                    ..Default::default()
                },
            );
        }
    }
    Ok(Json(json!({ "account": vue_compte(&compte) })))
}

async fn profil_lire(State(service): State<Arc<Service>>, porteur: Porteur) -> R<Json<Value>> {
    let compte = porteur.compte;
    let (profil, revision) = service.comptes.profil(compte.id)?;
    Ok(Json(json!({ "profile": profil, "revision": revision })))
}

#[derive(Debug, Deserialize)]
struct EcritureProfil {
    profile: Value,
    /// La révision lue (`null` : aucun profil encore). Version optimiste.
    #[serde(default)]
    revision: Option<u64>,
}

async fn profil_ecrire(
    State(service): State<Arc<Service>>,
    porteur: Porteur,
    Json(e): Json<EcritureProfil>,
) -> R<Json<Value>> {
    let compte = porteur.compte;
    let profil = Profil::depuis_valeur(e.profile)?;
    let revision = service
        .comptes
        .ecrire_profil(compte.id, profil, e.revision)?;
    auditer(
        &service,
        NouvelleEntree {
            action: "profil.ecrit".into(),
            compte: Some(compte.id),
            details: json!({ "revision": revision }),
            ..Default::default()
        },
    );
    Ok(Json(json!({ "revision": revision })))
}

async fn appareils(State(service): State<Arc<Service>>, porteur: Porteur) -> R<Json<Value>> {
    let compte = porteur.compte;
    let mut liste = service.comptes.store().appareils_du_compte(compte.id)?;
    liste.sort_by_key(|a| a.ajoute_le);
    Ok(Json(json!({
        "devices": liste.iter().map(vue_appareil).collect::<Vec<_>>(),
    })))
}

async fn appareil_revoquer(
    State(service): State<Arc<Service>>,
    porteur: Porteur,
    Path(id): Path<String>,
) -> R<Json<Value>> {
    let compte = porteur.compte;
    let id: AppareilId = serde_json::from_value(json!(id)).map_err(|_| Erreur::AppareilInconnu)?;
    service.comptes.revoquer_appareil(compte.id, &id)?;
    let sessions = match service.emetteur.revoquer_appareil(compte.id, &id) {
        Ok(n) => Some(n),
        Err(ErreurEmission::NonDisponible(quoi)) => {
            tracing::warn!("{quoi}");
            None
        }
        Err(e) => return Err(e.into()),
    };
    auditer(
        &service,
        NouvelleEntree {
            action: "appareil.revoque".into(),
            compte: Some(compte.id),
            appareil: Some(id.to_string()),
            details: json!({ "sessions_revoquees": sessions }),
            ..Default::default()
        },
    );
    Ok(Json(
        json!({ "revoked": true, "sessions_revoked": sessions }),
    ))
}

#[derive(Debug, Deserialize)]
struct AjoutIdentifiant {
    identifier: String,
    #[serde(default)]
    country_code: Option<String>,
    code: String,
}

/// Ajoute un identifiant au compte, sur preuve de possession : le code reçu par
/// `/v1/auth/start` pour CET identifiant. Un identifiant déjà rattaché (à ce compte ou à un
/// autre) est refusé (409) ; le ticket d'inscription que la vérification pourrait émettre
/// n'est jamais rendu.
async fn identifiant_ajouter(
    State(service): State<Arc<Service>>,
    porteur: Porteur,
    Json(d): Json<AjoutIdentifiant>,
) -> R<Response> {
    let compte = porteur.compte;
    let id = lire_identifiant(&service, &d.identifier, d.country_code.as_deref())?;
    limiter(
        &service,
        &format!("verify:id:{}", id.valeur()),
        service.regles.verify_par_identifiant,
    )?;
    let challenge = service
        .comptes
        .store()
        .dernier_challenge(&id)?
        .ok_or(Erreur::ChallengeInconnu)?;
    match service
        .comptes
        .verifier_code(&challenge.id, d.code.trim(), &mut AleaOs)?
    {
        IssueVerification::CompteExistant(_) => return Err(Erreur::IdentifiantPris.into()),
        IssueVerification::NouveauCompte(_ticket) => {}
    }
    let maintenant = service.maintenant();
    service.comptes.store().ajouter_identifiant(&Identifiant {
        valeur: id.clone(),
        compte: compte.id,
        verifie_le: maintenant,
    })?;
    auditer(
        &service,
        NouvelleEntree {
            action: "identifiant.ajoute".into(),
            compte: Some(compte.id),
            identifiant: Some(masquer(id.valeur())),
            ..Default::default()
        },
    );
    Ok((
        StatusCode::CREATED,
        Json(
            json!({ "kind": id.kind().code(), "value": id.valeur(), "verified_at": maintenant.0 }),
        ),
    )
        .into_response())
}

#[derive(Debug, Deserialize)]
struct DemandeJetonService {
    aud: String,
}

/// L'annuaire : les services de l'opérateur auxquels les droits du porteur donnent accès.
/// Les droits sont relus à chaque appel : un retrait prend effet tout de suite.
async fn services(State(service): State<Arc<Service>>, porteur: Porteur) -> R<Json<Value>> {
    let droits = service.droits.de(porteur.compte.id)?;
    Ok(Json(json!({ "services": service.annuaire.pour(&droits) })))
}

/// Un jeton pour un service (`voix`, `atrium`, `llm`, `forge`), émis pour le compte ET l'appareil du
/// porteur : révoquer l'appareil révoque aussi ces sessions.
async fn jeton_de_service(
    State(service): State<Arc<Service>>,
    porteur: Porteur,
    Json(d): Json<DemandeJetonService>,
) -> R<Json<Value>> {
    // Sans droit sur `llm` ou `forge`, même refus que pour une audience inconnue.
    if !AUDIENCES_SERVICES.contains(&d.aud.as_str())
        || (AUDIENCES_SOUS_DROIT.contains(&d.aud.as_str())
            && service
                .droits
                .projection(porteur.compte.id, &d.aud)?
                .1
                .is_empty())
    {
        return Err(ErreurEmission::AudienceRefusee(d.aud).into());
    }
    // Conditions d'accès : acceptées (ou en grâce), abonnement si le service est payant.
    let acces = match service.controler_acces(porteur.compte.id, &d.aud) {
        Ok(a) => a,
        Err(refus) => {
            let erreur: ErreurApi = refus.into();
            auditer(
                &service,
                NouvelleEntree {
                    action: "jeton.refuse_conditions".into(),
                    compte: Some(porteur.compte.id),
                    appareil: Some(porteur.appareil.to_string()),
                    details: json!({ "aud": d.aud, "code": erreur.code }),
                    ..Default::default()
                },
            );
            return Err(erreur);
        }
    };
    let jetons = service.emetteur.emettre(&DemandeJetons {
        compte: porteur.compte.id,
        appareil: Some(porteur.appareil.clone()),
        audience: d.aud.clone(),
        auth_time: None,
    })?;
    auditer(
        &service,
        NouvelleEntree {
            action: "jeton.service".into(),
            compte: Some(porteur.compte.id),
            appareil: Some(porteur.appareil.to_string()),
            details: json!({ "aud": d.aud }),
            ..Default::default()
        },
    );
    let mut corps = json!({ "tokens": jetons });
    if let Acces::EnGrace { jusqu } = acces {
        corps["conditions_grace_until"] = json!(jusqu.0);
    }
    Ok(Json(corps))
}

// ── Invitations ────────────────────────────────────────────────────────────────────────

/// L'invitation de ce secret, si elle est utilisable. Inconnue, expirée ou déjà utilisée :
/// la même erreur (on ne renseigne pas sur le sort d'un secret).
fn invitation_utilisable(service: &Service, secret: &str) -> R<Invitation> {
    service
        .comptes
        .store()
        .invitation_par_hache(&Invitation::hacher(secret))?
        .filter(|i| i.utilisable(service.maintenant()))
        .ok_or_else(|| Erreur::InvitationInvalide.into())
}

/// Consomme l'invitation (une seule fois, sous verrou) et accorde ses droits. Rend les
/// droits accordés.
fn consommer_invitation(service: &Service, i: &Invitation, compte: CompteId) -> R<Vec<String>> {
    let maintenant = service.maintenant();
    service
        .comptes
        .store()
        .modifier_invitation(&i.id, &mut |x| {
            if !x.utilisable(maintenant) {
                return Err(Erreur::InvitationInvalide);
            }
            x.utilisee_par = Some(compte);
            x.utilisee_le = Some(maintenant);
            Ok(())
        })?;
    let mut accordes = Vec::new();
    for d in &i.droits {
        service.droits.accorder(compte, d)?;
        accordes.push(d.nom());
    }
    Ok(accordes)
}

#[derive(Debug, Deserialize)]
struct AcceptationInvitation {
    invitation: String,
}

/// Un compte existant présente une invitation : ses droits lui sont accordés. Ils sont
/// portés par les jetons au prochain refresh.
async fn invitation_accepter(
    State(service): State<Arc<Service>>,
    porteur: Porteur,
    Json(d): Json<AcceptationInvitation>,
) -> R<Json<Value>> {
    limiter(
        &service,
        &format!("invitation:{}", porteur.compte.id),
        service.regles.verify_par_identifiant,
    )?;
    let i = invitation_utilisable(&service, &d.invitation)?;
    let avant = service.droits.de(porteur.compte.id)?;
    let accordes = consommer_invitation(&service, &i, porteur.compte.id)?;
    let apres = service.droits.de(porteur.compte.id)?;
    auditer(
        &service,
        NouvelleEntree {
            action: "invitation.acceptee".into(),
            compte: Some(porteur.compte.id),
            details: json!({
                "invitation": i.id,
                "avant": avant.iter().map(Droit::nom).collect::<Vec<_>>(),
                "apres": apres.iter().map(Droit::nom).collect::<Vec<_>>(),
            }),
            ..Default::default()
        },
    );
    Ok(Json(json!({ "granted": accordes })))
}

// ── /v1/username-available ─────────────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
struct QuestionPseudo {
    username: String,
}

async fn pseudo_disponible(
    State(service): State<Arc<Service>>,
    connexion_tcp: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    Query(q): Query<QuestionPseudo>,
) -> R<Json<Value>> {
    let ip = ip_client(&service, &headers, connexion(&connexion_tcp));
    limiter(
        &service,
        &format!("pseudo:ip:{ip}"),
        service.regles.pseudo_par_ip,
    )?;
    let normalise = normaliser_pseudo(&q.username)?;
    let libre = service.comptes.pseudo_disponible(&normalise)?;
    Ok(Json(json!({ "username": normalise, "available": libre })))
}
