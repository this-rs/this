//! Qualification du STS `wami` comme émetteur unique du service de comptes (C0).
//!
//! Ce que ce test établit, par le chemin réel :
//!
//! 1. le STS émet un jeton `aud=account` et un jeton `aud=voix` ;
//! 2. la clé publique se récupère par `GET /auth/keys` (JWKS), sélectionnée par
//!    le `kid` de l'en-tête JOSE — exactement ce que fera une partie de confiance ;
//! 3. chaque jeton se vérifie sous son audience ;
//! 4. un jeton `aud=voix` est **refusé** là où `aud=account` est attendu (et
//!    réciproquement).
//!
//! # Manque constaté (documenté, non contourné)
//!
//! L'audience est un attribut de l'**instance** de `StsService`
//! (`with_audience`, `src/core/auth/sts.rs`), pas de la requête : `login` n'a
//! aucun paramètre d'audience et `issue_token_pair` est `pub(crate)`. Pour obtenir
//! deux audiences, ce test construit donc **deux** STS sur la **même** clé et le
//! même émetteur. C'est faisable ici ; ce n'est pas un émetteur multi-audience
//! (la révocation, en mémoire, n'est pas partagée entre les deux instances, et
//! `refresh` refuse tout jeton d'une autre audience que la sienne).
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
use this::core::auth::sts::{LoginCredentials, StsClaims, StsService, TOKEN_USE_ACCESS};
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

/// Un STS pour une audience. Le login passe par le chemin public (`login`) :
/// l'annuaire en mémoire tient lieu ici de l'étape « code vérifié ».
fn sts_pour(private_pem: &str, audience: &str, user: Uuid, tenant: Uuid) -> StsService {
    let sts = StsService::new(private_pem, ISSUER.to_string())
        .expect("STS")
        .with_audience(audience)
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

fn jeton_acces(sts: &StsService) -> String {
    sts.login(&LoginCredentials {
        username: "+33600000000".into(),
        password: "ticket-verifie".into(),
    })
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

    let sts_compte = sts_pour(&private_pem, AUD_COMPTE, user, tenant);
    let sts_voix = sts_pour(&private_pem, AUD_VOIX, user, tenant);
    let jeton_compte = jeton_acces(&sts_compte);
    let jeton_voix = jeton_acces(&sts_voix);

    let state = Arc::new(StsState {
        sts: Arc::new(sts_compte),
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
