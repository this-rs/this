//! Qualification du STS `wami` comme émetteur unique du service de comptes
//! (C0, étendu en C1b).
//!
//! Ce que ce test établit, par le chemin réel :
//!
//! 1. **une seule instance** de `StsService` émet un jeton `aud=account` et un
//!    jeton `aud=voix` (`issue_for`, audience choisie par requête dans la liste
//!    autorisée) — une clé, un store de révocation ;
//! 2. la clé publique se récupère par `GET /auth/keys` (JWKS), sélectionnée par
//!    le `kid` de l'en-tête JOSE — exactement ce que fera une partie de confiance ;
//! 3. chaque jeton se vérifie sous son audience ;
//! 4. un jeton `aud=voix` est **refusé** là où `aud=account` est attendu (et
//!    réciproquement) ;
//! 5. après rotation de clé, `/auth/keys` publie encore l'ancienne clé, et un
//!    jeton signé avant la rotation se vérifie toujours.
//!
//! En C0, l'audience était un attribut de l'instance : il fallait deux STS sur
//! la même clé, sans révocation partagée. Ce manque est comblé.
#![cfg(feature = "wami")]

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use ed25519_dalek::SigningKey;
use ed25519_dalek::pkcs8::spki::der::pem::LineEnding;
use ed25519_dalek::pkcs8::{EncodePrivateKey, EncodePublicKey};
use jsonwebtoken::errors::ErrorKind;
use jsonwebtoken::jwk::JwkSet;
use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use this::core::auth::sts::{
    IdentiteVerifiee, IssueOptions, LoginCredentials, StsClaims, StsService, TOKEN_USE_ACCESS,
};
use this::server::exposure::rest::auth_routes::{StsState, auth_router};
use tower::ServiceExt;
use uuid::Uuid;

const ISSUER: &str = "https://compte.example";
const AUD_COMPTE: &str = "account";
const AUD_VOIX: &str = "voix";

fn paire_de_cles() -> (String, String) {
    let signing = SigningKey::from_bytes(&[42u8; 32]);
    let private_pem = signing
        .to_pkcs8_pem(LineEnding::LF)
        .expect("clé privée PEM")
        .to_string();
    let public_pem = signing
        .verifying_key()
        .to_public_key_pem(LineEnding::LF)
        .expect("clé publique PEM");
    (private_pem, public_pem)
}

/// UN STS, deux audiences autorisées (`account` par défaut, `voix`).
fn sts_multi_audience(private_pem: &str, user: Uuid, tenant: Uuid) -> StsService {
    let sts = StsService::new(private_pem, ISSUER.to_string())
        .expect("STS")
        .with_audience(AUD_COMPTE)
        .with_audiences([AUD_VOIX])
        .with_legacy_tokens(false);
    sts.register_user(
        "+33600000000".into(),
        "ticket-verifie".into(),
        user,
        tenant,
        vec!["membre".into()],
    );
    sts
}

/// Identité déjà vérifiée (l'étape « code vérifié » vit dans le service de
/// comptes) : émission publique, audience choisie par requête.
fn jeton_acces(sts: &StsService, identite: &IdentiteVerifiee, audience: &str) -> String {
    sts.issue_for(
        identite,
        IssueOptions {
            audience: Some(audience.to_string()),
            ..Default::default()
        },
    )
    .expect("émission")
    .access_token
}

/// `GET /auth/keys`, comme une partie de confiance.
async fn jwks_par_http(state: Arc<StsState>) -> JwkSet {
    let reponse = auth_router(state)
        .oneshot(
            Request::builder()
                .uri("/auth/keys")
                .body(Body::empty())
                .expect("requête"),
        )
        .await
        .expect("réponse");
    assert_eq!(reponse.status(), StatusCode::OK);
    let octets = axum::body::to_bytes(reponse.into_body(), 1 << 16)
        .await
        .expect("corps");
    serde_json::from_slice(&octets).expect("JWKS lisible")
}

/// Vérification côté partie de confiance : clé choisie par `kid`, `iss` et
/// `aud` exigés par `jsonwebtoken`.
fn verifier(
    jwks: &JwkSet,
    jeton: &str,
    audience: &str,
) -> Result<StsClaims, jsonwebtoken::errors::Error> {
    let kid = jsonwebtoken::decode_header(jeton)?
        .kid
        .expect("le STS pose un kid");
    let jwk = jwks
        .keys
        .iter()
        .find(|k| k.common.key_id.as_deref() == Some(kid.as_str()))
        .expect("le kid du jeton est publié dans le JWKS");
    let cle = DecodingKey::from_jwk(jwk)?;
    let mut validation = Validation::new(Algorithm::EdDSA);
    validation.set_issuer(&[ISSUER]);
    validation.set_audience(&[audience]);
    jsonwebtoken::decode::<StsClaims>(jeton, &cle, &validation).map(|d| d.claims)
}

#[tokio::test]
async fn les_audiences_account_et_voix_se_verifient_par_jwks_et_ne_se_confondent_pas() {
    let (private_pem, public_pem) = paire_de_cles();
    let (user, tenant) = (Uuid::new_v4(), Uuid::new_v4());

    let sts = Arc::new(sts_multi_audience(&private_pem, user, tenant));
    let identite = IdentiteVerifiee {
        user_id: user,
        tenant_id: tenant,
        roles: vec!["membre".into()],
        scopes: vec![],
    };
    let jeton_compte = jeton_acces(&sts, &identite, AUD_COMPTE);
    let jeton_voix = jeton_acces(&sts, &identite, AUD_VOIX);
    // `login` émet pour l'audience par défaut.
    let par_login = sts
        .login(&LoginCredentials {
            username: "+33600000000".into(),
            password: "ticket-verifie".into(),
        })
        .expect("login")
        .access_token;

    let state = Arc::new(StsState {
        sts: sts.clone(),
        decoding_key: DecodingKey::from_ed_pem(public_pem.as_bytes()).expect("clé"),
        public_key_pem: public_pem,
    });
    let jwks = jwks_par_http(state.clone()).await;
    assert_eq!(
        jwks.keys.len(),
        1,
        "une seule clé publiée (pas de clé retirée)"
    );
    assert_eq!(
        serde_json::to_value(&jwks).unwrap()["keys"][0]["kid"],
        state.sts.jwks()["keys"][0]["kid"],
        "/auth/keys et le KeyManager du STS nomment la même clé"
    );

    // Chaque jeton se vérifie sous son audience, et porte l'identité et les rôles.
    let c = verifier(&jwks, &jeton_compte, AUD_COMPTE).expect("account sous account");
    assert_eq!(c.aud.as_deref(), Some(AUD_COMPTE));
    assert_eq!(c.sub, user.to_string());
    assert_eq!(c.tenant_id, tenant);
    assert_eq!(c.roles, vec!["membre".to_string()]);
    assert_eq!(c.token_use.as_deref(), Some(TOKEN_USE_ACCESS));
    let v = verifier(&jwks, &jeton_voix, AUD_VOIX).expect("voix sous voix");
    assert_eq!(v.aud.as_deref(), Some(AUD_VOIX));
    let l = verifier(&jwks, &par_login, AUD_COMPTE).expect("login sous account");
    assert_eq!(l.roles, vec!["membre".to_string()]);

    // Une audience hors liste est refusée à l'émission.
    assert!(
        sts.issue_for(
            &identite,
            IssueOptions {
                audience: Some("ailleurs".into()),
                ..Default::default()
            },
        )
        .is_err()
    );

    // Le refus croisé : c'est la propriété qui justifie un `aud` par service.
    let refus = verifier(&jwks, &jeton_voix, AUD_COMPTE).expect_err("voix refusé sous account");
    assert!(
        matches!(refus.kind(), ErrorKind::InvalidAudience),
        "{refus:?}"
    );
    let refus = verifier(&jwks, &jeton_compte, AUD_VOIX).expect_err("account refusé sous voix");
    assert!(
        matches!(refus.kind(), ErrorKind::InvalidAudience),
        "{refus:?}"
    );

    // Le STS lui-même applique la même règle (porte `/auth/verify`, refresh).
    assert!(state.sts.check_audience(Some(AUD_VOIX)).is_err());
    assert!(state.sts.check_audience(Some(AUD_COMPTE)).is_ok());
}

/// Rotation : `/auth/keys` publie l'ancienne clé, l'ancien jeton se vérifie
/// encore par JWKS, le nouveau porte le nouveau `kid`.
#[tokio::test]
async fn apres_rotation_les_keys_publient_l_ancienne_cle() {
    let (private_pem, public_pem) = paire_de_cles();
    let (user, tenant) = (Uuid::new_v4(), Uuid::new_v4());
    let sts = Arc::new(sts_multi_audience(&private_pem, user, tenant));
    let identite = IdentiteVerifiee {
        user_id: user,
        tenant_id: tenant,
        roles: vec![],
        scopes: vec![],
    };
    let avant = jeton_acces(&sts, &identite, AUD_COMPTE);
    let ancien_kid = sts.active_kid();

    let nouvelle = SigningKey::from_bytes(&[43u8; 32])
        .to_pkcs8_pem(LineEnding::LF)
        .expect("PEM")
        .to_string();
    let nouveau_kid = sts.rotate_signing_key(&nouvelle).expect("rotation");
    let apres = jeton_acces(&sts, &identite, AUD_COMPTE);

    let state = Arc::new(StsState {
        sts: sts.clone(),
        decoding_key: DecodingKey::from_ed_pem(public_pem.as_bytes()).expect("clé"),
        public_key_pem: public_pem,
    });
    let jwks = jwks_par_http(state).await;
    let kids: Vec<_> = jwks
        .keys
        .iter()
        .filter_map(|k| k.common.key_id.clone())
        .collect();
    assert_eq!(
        kids,
        vec![nouveau_kid, ancien_kid],
        "active d'abord, puis retirée"
    );

    verifier(&jwks, &avant, AUD_COMPTE).expect("jeton d'avant la rotation");
    verifier(&jwks, &apres, AUD_COMPTE).expect("jeton d'après la rotation");
}

/// `POST /auth/revoke` sans jeton : 401 (faille corrigée en C1b).
#[tokio::test]
async fn revoquer_sans_jeton_est_refuse() {
    let (private_pem, public_pem) = paire_de_cles();
    let sts = Arc::new(sts_multi_audience(
        &private_pem,
        Uuid::new_v4(),
        Uuid::new_v4(),
    ));
    let state = Arc::new(StsState {
        sts,
        decoding_key: DecodingKey::from_ed_pem(public_pem.as_bytes()).expect("clé"),
        public_key_pem: public_pem,
    });
    let reponse = auth_router(state)
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/auth/revoke")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"jti":"n-importe-lequel"}"#))
                .expect("requête"),
        )
        .await
        .expect("réponse");
    assert_eq!(reponse.status(), StatusCode::UNAUTHORIZED);
}
