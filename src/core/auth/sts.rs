//! STS (Security Token Service) for JWT token issuance and management
//!
//! Provides token generation, refresh, and revocation.
//! Uses Ed25519 keys for JWT signing (same keys as WamiAuthProvider verification).
//!
//! # Émission (C1b)
//!
//! - [`StsService::login`] : identifiants vérifiés par l'annuaire ;
//! - [`StsService::issue_for`] : identité **déjà vérifiée** par l'appelant (un
//!   service de comptes qui a validé un code, par exemple), audience choisie
//!   **par requête** dans la liste autorisée ([`StsService::with_audiences`]),
//!   appareil et revendications additionnelles.
//!
//! Le refresh token est **opaque** ; son haché vit dans un [`RefreshStore`]
//! (famille par appareil, réutilisation ⇒ famille révoquée). Au refresh, rôles
//! et scopes sont **relus** dans l'annuaire, jamais recopiés de l'ancien jeton.

use crate::core::auth::refresh_store::{MemoryRefreshStore, RefreshRecord, RefreshStore, Rotation};
use anyhow::{Context, Result, bail};
use chrono::{Duration, Utc};
use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, RwLock};
use uuid::Uuid;

/// JWT claims for this-rs STS tokens
///
/// Every field added after the first release carries a serde default, so a
/// token issued before it existed still deserialises (and verifies).
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct StsClaims {
    /// Subject (principal / user_id)
    pub sub: String,
    /// Tenant ID
    pub tenant_id: Uuid,
    /// Roles granted to the subject
    pub roles: Vec<String>,
    /// Expiration time (Unix timestamp)
    pub exp: i64,
    /// Issued-at time (Unix timestamp)
    pub iat: i64,
    /// Unique JWT ID (used for revocation)
    pub jti: String,
    /// Issuer
    pub iss: String,
    /// Audience the token is addressed to (RFC 7519 §4.1.3).
    ///
    /// Absent on tokens issued before the audience was introduced: those are
    /// accepted only while [`StsService::accepts_legacy_tokens`] holds (ADR D4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aud: Option<String>,
    /// `"access"` or `"refresh"`: what the token may be used for (ADR D4).
    ///
    /// A refresh token must not authenticate a request, and an access token must
    /// not be exchanged for a new pair. Absent on tokens issued before this claim
    /// existed, which are accepted only while the legacy window holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_use: Option<String>,
    /// Scopes granted to the subject (C1b). Read from the directory at issuance
    /// and at every refresh. Absent (empty) on older tokens.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<String>,
    /// The device the session belongs to, when the issuer named one (C1b).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    /// Additional claims chosen by the issuer (C1b), nested under `ext` so they
    /// can never shadow a registered claim (`sub`, `aud`, `exp`…).
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub ext: serde_json::Map<String, serde_json::Value>,
}

/// The `token_use` value of an access token.
pub const TOKEN_USE_ACCESS: &str = "access";
/// The `token_use` value of a refresh token.
pub const TOKEN_USE_REFRESH: &str = "refresh";

/// Audience this STS issues for when none is configured.
pub const DEFAULT_AUDIENCE: &str = "this-rs";

/// Prefix of the opaque refresh tokens (C1b). A refresh token without it is a
/// legacy JWT refresh token.
pub const OPAQUE_REFRESH_PREFIX: &str = "rt_";

/// Seconds between two opportunistic purges of the refresh store.
const PURGE_INTERVAL_SECS: i64 = 60;

/// RFC 7638 thumbprint of an Ed25519 public key: the `kid` wami's `KeyManager`
/// gives the same key. Computed from the public bytes alone so a verifier that
/// holds only the public key can name the key a token was signed with.
pub fn kid_for_public_key(public: &[u8; 32]) -> String {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    let x = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(public);
    let canonical = format!(r#"{{"crv":"Ed25519","kty":"OKP","x":"{x}"}}"#);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(canonical.as_bytes()))
}

/// The store key of an opaque refresh token: SHA-256, base64url.
pub fn hash_refresh_token(token: &str) -> String {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(token.as_bytes()))
}

/// A fresh opaque refresh token: 32 bytes from the OS CSPRNG (two v4 UUIDs,
/// 244 random bits), base64url.
fn new_opaque_refresh_token() -> String {
    use base64::Engine;
    let mut bytes = [0u8; 32];
    bytes[..16].copy_from_slice(Uuid::new_v4().as_bytes());
    bytes[16..].copy_from_slice(Uuid::new_v4().as_bytes());
    format!(
        "{OPAQUE_REFRESH_PREFIX}{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
    )
}

/// Token pair returned by login / refresh
#[derive(Debug, Serialize, Deserialize)]
pub struct TokenPair {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_in: i64,
    pub token_type: String,
}

/// Login credentials submitted to POST /auth/token
#[derive(Debug, Deserialize)]
pub struct LoginCredentials {
    pub username: String,
    pub password: String,
}

/// Revoke request body for POST /auth/revoke
///
/// `jti` revokes an access token; `refresh_token` revokes the whole family the
/// refresh token belongs to (a device sign-out). At least one is required.
#[derive(Debug, Default, Deserialize)]
pub struct RevokeRequest {
    #[serde(default)]
    pub jti: Option<String>,
    #[serde(default)]
    pub refresh_token: Option<String>,
}

/// Refresh request body for POST /auth/refresh
#[derive(Debug, Deserialize)]
pub struct RefreshRequest {
    pub refresh_token: String,
}

/// Une identité vérifiée par un annuaire externe — ce que `login` a besoin
/// de savoir pour émettre un jeton, rien de plus.
#[derive(Debug, Clone, Default)]
pub struct IdentiteVerifiee {
    pub user_id: Uuid,
    pub tenant_id: Uuid,
    pub roles: Vec<String>,
    /// Scopes accordés (C1b). Vide : aucun scope.
    pub scopes: Vec<String>,
}

/// Contrat de vérification d'identités déléguée (chantier STS-PERSISTANT).
///
/// Quand un annuaire est branché sur le STS ([`StsService::set_directory`]),
/// il devient la **seule** source de vérité du login : l'annuaire en mémoire
/// historique (comparaison en clair, réservé aux tests) n'est plus consulté.
/// Implémenté par `storage::annuaire_identites::AnnuaireIdentites` (store
/// obrain dédié, hash argon2id).
pub trait AnnuaireVerification: Send + Sync {
    /// Rend l'identité si — et seulement si — le couple login/mot de passe
    /// est valide. `None` couvre indistinctement « inconnu » et « mauvais
    /// mot de passe » (on ne renseigne pas un attaquant).
    fn verifier_identite(&self, username: &str, mot_de_passe: &str) -> Option<IdentiteVerifiee>;

    /// Relit l'identité **actuelle** d'un utilisateur, par son identifiant
    /// (C1b) : c'est ce que le STS consulte à chaque refresh, pour qu'un
    /// changement de rôles ou de scopes — ou la suppression du compte — soit
    /// vu au refresh suivant, pas à la reconnexion. `None` : l'utilisateur
    /// n'existe plus, et le refresh est refusé.
    fn relire_identite(&self, user_id: Uuid) -> Option<IdentiteVerifiee>;

    /// Relit l'identité **pour une audience** (C2b) : c'est ce que le STS appelle
    /// à chaque refresh, avec l'audience du jeton rafraîchi. Un annuaire qui
    /// projette ses droits par service (moindre privilège : un jeton `aud=voix`
    /// ne porte que les scopes de la voix) la surcharge ; par défaut, l'identité
    /// ne dépend pas de l'audience.
    fn relire_identite_pour(&self, user_id: Uuid, _audience: &str) -> Option<IdentiteVerifiee> {
        self.relire_identite(user_id)
    }
}

/// Options of [`StsService::issue_for`].
#[derive(Debug, Clone, Default)]
pub struct IssueOptions {
    /// The audience, which must be in the allowed list. `None`: the default
    /// audience of the STS.
    pub audience: Option<String>,
    /// The device the session belongs to. Issuing for a device revokes the
    /// refresh family that device held before (one live session per device).
    pub device_id: Option<String>,
    /// Additional claims, nested under `ext` in both tokens and carried across
    /// refreshes.
    pub ext: serde_json::Map<String, serde_json::Value>,
}

/// Internal user record for the simple built-in store
struct UserRecord {
    user_id: Uuid,
    tenant_id: Uuid,
    /// For demo/testing: plaintext comparison (real deployments use WAMI IdP)
    password_hash: String,
    roles: Vec<String>,
}

/// Security Token Service
///
/// Issues, refreshes, and revokes Ed25519-signed JWT tokens.
pub struct StsService {
    /// Signs every token; its active `kid` goes in the JOSE header. Retired
    /// keys still verify and are still published (`/auth/keys`) after a
    /// rotation. Behind a lock so the key can rotate through the shared `Arc`.
    keys: RwLock<wami::wami::sts::jwt::KeyManager>,
    issuer: String,
    /// The default audience: the one `login` issues for and the gate accepts.
    audience: String,
    /// Every audience [`Self::issue_for`] may issue for, default included.
    audiences: Vec<String>,
    /// ADR D4: tokens without `aud` (issued before the audience existed) are
    /// accepted while this holds. Flip to `false` once every client reissued.
    accept_legacy_tokens: bool,
    access_token_ttl: Duration,
    refresh_token_ttl: Duration,
    /// Refresh families and access-token revocations (C1b). Replaces the
    /// unbounded in-memory `HashSet` of revoked `jti`.
    refresh_store: Arc<dyn RefreshStore>,
    /// Last opportunistic purge of `refresh_store` (Unix seconds).
    last_purge: AtomicI64,
    users: Arc<RwLock<HashMap<String, UserRecord>>>,
    /// L'annuaire persisté, quand il est branché : il fait alors foi seul.
    ///
    /// `OnceLock` et non `Option` : il se pose à travers une référence partagée
    /// (voir `set_directory`), une fois, au démarrage.
    annuaire: std::sync::OnceLock<Arc<dyn AnnuaireVerification>>,
}

impl StsService {
    /// Create a new STS service.
    ///
    /// `private_key_pem` must be a PEM-encoded Ed25519 private key (PKCS8).
    pub fn new(private_key_pem: &str, issuer: String) -> Result<Self> {
        // PKCS8 is parsed once here, into the bytes `KeyManager` derives its
        // `kid` from. Both the STS and wami's verifiers therefore name the key
        // the same way, which the rotation path depends on.
        let secret = secret_from_pem(private_key_pem)?;
        let keys = wami::wami::sts::jwt::KeyManager::from_bytes(&secret);

        Ok(Self {
            keys: RwLock::new(keys),
            issuer,
            audience: DEFAULT_AUDIENCE.to_string(),
            audiences: vec![DEFAULT_AUDIENCE.to_string()],
            accept_legacy_tokens: true,
            access_token_ttl: Duration::minutes(15),
            refresh_token_ttl: Duration::hours(24),
            refresh_store: Arc::new(MemoryRefreshStore::new()),
            last_purge: AtomicI64::new(0),
            users: Arc::new(RwLock::new(HashMap::new())),
            annuaire: std::sync::OnceLock::new(),
        })
    }

    /// Set the default audience: the one `login` issues for and the gate
    /// (`check_audience`) accepts. It is added to the allowed list.
    #[must_use]
    pub fn with_audience(mut self, audience: impl Into<String>) -> Self {
        let audience = audience.into();
        // The previous default leaves the allowed list unless named again by
        // `with_audiences`: an instance built for `account` must not keep
        // issuing for `this-rs` by accident.
        let previous = std::mem::replace(&mut self.audience, audience.clone());
        self.audiences.retain(|a| *a != previous);
        if !self.audiences.contains(&audience) {
            self.audiences.insert(0, audience);
        }
        self
    }

    /// Add audiences [`Self::issue_for`] may issue for, from this one instance
    /// (one key set, one revocation store). The default audience stays.
    #[must_use]
    pub fn with_audiences<I, S>(mut self, audiences: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        for a in audiences {
            let a = a.into();
            if !self.audiences.contains(&a) {
                self.audiences.push(a);
            }
        }
        self
    }

    /// Replace the refresh / revocation store (default: in memory). Use the
    /// obrain store (`storage::refresh_obrain`) for one that survives restarts.
    #[must_use]
    pub fn with_refresh_store(mut self, store: Arc<dyn RefreshStore>) -> Self {
        self.refresh_store = store;
        self
    }

    /// Whether tokens without `aud` are still accepted (ADR D4 window).
    #[must_use]
    pub fn with_legacy_tokens(mut self, accept: bool) -> Self {
        self.accept_legacy_tokens = accept;
        self
    }

    /// The default audience this STS issues for.
    pub fn audience(&self) -> &str {
        &self.audience
    }

    /// Every audience this STS may issue for, default first.
    pub fn audiences(&self) -> &[String] {
        &self.audiences
    }

    /// Whether `audience` is in the allowed list.
    pub fn is_allowed_audience(&self, audience: &str) -> bool {
        self.audiences.iter().any(|a| a == audience)
    }

    /// Whether a token with no `aud` is accepted. See ADR D4.
    pub fn accepts_legacy_tokens(&self) -> bool {
        self.accept_legacy_tokens
    }

    /// Check a token's `aud` against the **default** audience of this STS (the
    /// gate of this host). Tokens for the other allowed audiences are for other
    /// services and do not open this one.
    ///
    /// Done by hand because `jsonwebtoken` refuses any `aud` when no expected
    /// audience is set, which would reject every token this STS issues.
    pub fn check_audience(&self, aud: Option<&str>) -> Result<()> {
        match aud {
            Some(a) if a == self.audience => Ok(()),
            None if self.accept_legacy_tokens => Ok(()),
            Some(a) => bail!("token audience `{a}` is not `{}`", self.audience),
            None => bail!("token carries no audience and legacy tokens are refused"),
        }
    }

    /// Check a token's `aud` against the whole allowed list.
    pub fn check_allowed_audience(&self, aud: Option<&str>) -> Result<()> {
        match aud {
            Some(a) if self.is_allowed_audience(a) => Ok(()),
            None if self.accept_legacy_tokens => Ok(()),
            Some(a) => bail!("token audience `{a}` is not allowed by this STS"),
            None => bail!("token carries no audience and legacy tokens are refused"),
        }
    }

    /// The public keys as a JWK Set: the active key first, then every retired
    /// key that still verifies. What `GET /auth/keys` serves.
    pub fn jwks(&self) -> serde_json::Value {
        self.keys
            .read()
            .ok()
            .and_then(|k| serde_json::to_value(k.jwks()).ok())
            .unwrap_or_else(|| serde_json::json!({ "keys": [] }))
    }

    /// The `kid` of the key currently signing.
    pub fn active_kid(&self) -> String {
        self.keys
            .read()
            .map(|k| k.active().kid().to_string())
            .unwrap_or_default()
    }

    /// Rotate the signing key: `private_key_pem` (PKCS8 Ed25519) signs from now
    /// on, the previous key is retired — it still verifies and stays in the
    /// JWKS until [`Self::remove_retired_key`]. Returns the new `kid`.
    pub fn rotate_signing_key(&self, private_key_pem: &str) -> Result<String> {
        let secret = secret_from_pem(private_key_pem)?;
        let mut keys = self
            .keys
            .write()
            .map_err(|_| anyhow::anyhow!("key manager lock poisoned"))?;
        keys.rotate(ed25519_dalek::SigningKey::from_bytes(&secret));
        Ok(keys.active().kid().to_string())
    }

    /// Forget a retired key: it stops verifying and leaves the JWKS. Only once
    /// no token it signed can still be valid (the STS holds no such clock).
    pub fn remove_retired_key(&self, kid: &str) -> bool {
        self.keys
            .write()
            .map(|mut k| k.remove_retired(kid))
            .unwrap_or(false)
    }

    /// Verify a token signed by this STS: signature under the key its `kid`
    /// names (active or retired), expiry and issuer. Audience, `token_use` and
    /// revocation are left to the caller, which knows what it accepts.
    ///
    /// A token without `kid` (issued before kids existed) is tried against
    /// every key.
    pub fn verify_signature(&self, token: &str) -> Result<StsClaims> {
        let header = jsonwebtoken::decode_header(token).context("malformed token")?;
        let mut validation = Validation::new(Algorithm::EdDSA);
        validation.set_issuer(&[self.issuer.as_str()]);
        validation.validate_aud = false;
        validation.validate_exp = true;

        let candidates: Vec<[u8; 32]> = {
            let keys = self
                .keys
                .read()
                .map_err(|_| anyhow::anyhow!("key manager lock poisoned"))?;
            std::iter::once(keys.active())
                .chain(keys.retired().iter())
                .filter(|pair| header.kid.as_deref().is_none_or(|kid| kid == pair.kid()))
                .map(|pair| pair.public_key_bytes())
                .collect()
        };
        if candidates.is_empty() {
            bail!("token signed by an unknown key");
        }
        let mut last_error = None;
        for public in candidates {
            let x = {
                use base64::Engine;
                base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(public)
            };
            let key = DecodingKey::from_ed_components(&x).context("invalid public key")?;
            match jsonwebtoken::decode::<StsClaims>(token, &key, &validation) {
                Ok(data) => return Ok(data.claims),
                Err(e) => last_error = Some(e),
            }
        }
        Err(
            anyhow::Error::from(last_error.expect("at least one candidate"))
                .context("token verification failed"),
        )
    }

    /// Branche l'annuaire persisté : à partir d'ici, `login` ne consulte plus
    /// que lui (fail-closed : pas de repli sur l'annuaire en mémoire).
    ///
    /// ── POURQUOI `&self` ET NON `&mut self` (2026-09-20) ────────────────────
    ///
    /// Le host distribue le STS sous `Arc<StsService>`
    /// (`StsState::sts: Arc<StsService>`) : un appelant qui construit son serveur
    /// par `ServerBuilder` ne dispose donc **plus jamais** d'un `&mut` après le
    /// `build_host()`, et ne pouvait de ce fait pas brancher d'annuaire — il
    /// restait sur l'annuaire en mémoire, **en clair**, « réservé aux tests »
    /// (voir le commentaire de `UserRecord`). Le magasin de mots de passe hachés
    /// existait ; il était inatteignable depuis ce chemin.
    ///
    /// Le champ est donc un `OnceLock` : on le pose **une fois**, au démarrage, à
    /// travers la référence partagée. Poser deux annuaires serait un changement
    /// d'autorité à chaud, ce qu'aucun appelant ne demande et qu'il vaut mieux
    /// refuser bruyamment que subir en silence.
    ///
    /// Rend `true` si l'annuaire a été installé, `false` s'il y en avait déjà un
    /// (l'appelant peut alors le DIRE, plutôt que de croire avoir branché).
    #[must_use]
    pub fn set_directory(&self, annuaire: Arc<dyn AnnuaireVerification>) -> bool {
        self.annuaire.set(annuaire).is_ok()
    }

    /// Set the access token TTL in seconds
    pub fn set_access_ttl_secs(&mut self, secs: u64) {
        self.access_token_ttl = Duration::seconds(secs as i64);
    }

    /// Set the refresh token TTL in seconds
    pub fn set_refresh_ttl_secs(&mut self, secs: u64) {
        self.refresh_token_ttl = Duration::seconds(secs as i64);
    }

    /// Issue a token pair for valid credentials.
    ///
    /// Avec un annuaire branché ([`Self::set_directory`]), c'est lui qui
    /// vérifie (argon2id sur store persisté) — l'annuaire en mémoire
    /// ci-dessous ne sert plus qu'aux tests et aux démos sans persistance.
    pub fn login(&self, credentials: &LoginCredentials) -> Result<TokenPair> {
        if let Some(annuaire) = self.annuaire.get() {
            let identite = annuaire
                .verifier_identite(&credentials.username, &credentials.password)
                .ok_or_else(|| anyhow::anyhow!("invalid credentials"))?;
            return self.issue_for(&identite, IssueOptions::default());
        }

        let identite = {
            let users = self
                .users
                .read()
                .map_err(|_| anyhow::anyhow!("users lock poisoned"))?;
            let user = users
                .get(&credentials.username)
                .ok_or_else(|| anyhow::anyhow!("invalid credentials"))?;
            if user.password_hash != credentials.password {
                bail!("invalid credentials");
            }
            IdentiteVerifiee {
                user_id: user.user_id,
                tenant_id: user.tenant_id,
                roles: user.roles.clone(),
                scopes: Vec::new(),
            }
        };

        self.issue_for(&identite, IssueOptions::default())
    }

    /// Issue a token pair for an identity the caller **has already verified**
    /// (C1b): a code checked by an accounts service, a signup ticket…
    ///
    /// The audience is chosen per request among [`Self::audiences`]; a request
    /// for any other is refused. Issuing for a `device_id` revokes the refresh
    /// family that device held. `ext` is carried in both tokens and across
    /// refreshes.
    ///
    /// The identity must be one the directory can re-read
    /// ([`AnnuaireVerification::relire_identite`]): roles and scopes are read
    /// from it again at every refresh.
    pub fn issue_for(
        &self,
        identity: &IdentiteVerifiee,
        options: IssueOptions,
    ) -> Result<TokenPair> {
        let audience = match options.audience {
            Some(a) if self.is_allowed_audience(&a) => a,
            Some(a) => bail!("audience `{a}` is not allowed by this STS"),
            None => self.audience.clone(),
        };
        if let Some(device) = options.device_id.as_deref() {
            self.refresh_store
                .revoke_device(identity.user_id, device)
                .context("revoking the previous session of the device")?;
        }
        let family_id = Uuid::new_v4().to_string();
        self.mint(
            identity,
            audience,
            options.device_id,
            options.ext,
            family_id,
        )
    }

    /// Exchange a refresh token for a new pair.
    ///
    /// Opaque refresh tokens (C1b) are looked up in the store by hash and
    /// rotated atomically; presenting one that was already rotated revokes the
    /// whole family. Legacy JWT refresh tokens are still accepted (signature,
    /// issuer, allowed audience, `token_use`), and are exchanged once.
    ///
    /// Either way roles and scopes come from the directory, not from the old
    /// token.
    pub fn refresh(&self, refresh_token: &str) -> Result<TokenPair> {
        self.maybe_purge();
        if refresh_token.starts_with(OPAQUE_REFRESH_PREFIX) {
            self.refresh_opaque(refresh_token)
        } else {
            self.refresh_legacy_jwt(refresh_token)
        }
    }

    fn refresh_opaque(&self, refresh_token: &str) -> Result<TokenPair> {
        let now = Utc::now().timestamp();
        let hash = hash_refresh_token(refresh_token);
        let record = self
            .refresh_store
            .get(&hash)?
            .ok_or_else(|| anyhow::anyhow!("unknown refresh token"))?;

        if record.revoked {
            bail!("refresh token has been revoked");
        }
        if record.used_at.is_some() {
            self.on_reuse(&record)?;
            bail!("refresh token reuse detected: the family has been revoked");
        }
        if record.expires_at <= now {
            bail!("refresh token has expired");
        }
        if !self.is_allowed_audience(&record.audience) {
            bail!(
                "refresh token audience `{}` is no longer allowed",
                record.audience
            );
        }

        let identity = self.reread_identity(record.user_id, &record.audience)?;
        let new_token = new_opaque_refresh_token();
        let replacement = self.refresh_record(
            &new_token,
            &identity,
            record.audience.clone(),
            record.device_id.clone(),
            record.ext.clone(),
            record.family_id.clone(),
        );
        match self.refresh_store.rotate(&hash, replacement, now)? {
            Rotation::Rotated(_) => {}
            Rotation::Reused(old) => {
                // Lost the race to a concurrent presentation of the same token.
                self.on_reuse(&old)?;
                bail!("refresh token reuse detected: the family has been revoked");
            }
            Rotation::Revoked(_) => bail!("refresh token has been revoked"),
            Rotation::Expired(_) => bail!("refresh token has expired"),
            Rotation::Unknown => bail!("unknown refresh token"),
        }
        self.access_pair(
            &identity,
            record.audience,
            record.device_id,
            record.ext,
            new_token,
        )
    }

    fn on_reuse(&self, record: &RefreshRecord) -> Result<()> {
        let n = self.refresh_store.revoke_family(&record.family_id)?;
        tracing::warn!(
            user = %record.user_id,
            family = %record.family_id,
            revoked = n,
            "refresh token presented twice: family revoked"
        );
        Ok(())
    }

    fn refresh_legacy_jwt(&self, refresh_token: &str) -> Result<TokenPair> {
        let claims = self
            .verify_signature(refresh_token)
            .context("refresh token verification failed")?;
        self.check_allowed_audience(claims.aud.as_deref())
            .context("refresh token audience refused")?;
        // An access token must not buy a new pair (ADR D4). Legacy tokens carry no
        // `token_use`; they are accepted only while the legacy window is open.
        match claims.token_use.as_deref() {
            Some(TOKEN_USE_REFRESH) => {}
            None if self.accept_legacy_tokens => {}
            _ => bail!("token is not a refresh token"),
        }
        if self.is_revoked(&claims.jti) {
            bail!("refresh token has been revoked");
        }
        // Spent: revoked until its own expiry, then forgotten.
        self.refresh_store.revoke_jti(&claims.jti, claims.exp)?;

        let user_id = Uuid::parse_str(&claims.sub).context("invalid sub claim in refresh token")?;
        let audience = claims.aud.unwrap_or_else(|| self.audience.clone());
        let identity = self.reread_identity(user_id, &audience)?;
        self.mint(
            &identity,
            audience,
            claims.device_id,
            claims.ext,
            Uuid::new_v4().to_string(),
        )
    }

    /// The current identity of `user_id`, from the directory when one is
    /// plugged, from the in-memory users otherwise. Refused when unknown.
    fn reread_identity(&self, user_id: Uuid, audience: &str) -> Result<IdentiteVerifiee> {
        if let Some(annuaire) = self.annuaire.get() {
            return annuaire
                .relire_identite_pour(user_id, audience)
                .ok_or_else(|| anyhow::anyhow!("user {user_id} is no longer in the directory"));
        }
        let users = self
            .users
            .read()
            .map_err(|_| anyhow::anyhow!("users lock poisoned"))?;
        users
            .values()
            .find(|u| u.user_id == user_id)
            .map(|u| IdentiteVerifiee {
                user_id: u.user_id,
                tenant_id: u.tenant_id,
                roles: u.roles.clone(),
                scopes: Vec::new(),
            })
            .ok_or_else(|| anyhow::anyhow!("user {user_id} is no longer in the directory"))
    }

    /// Revoke an access token by its JTI.
    ///
    /// The revocation is kept until no token issued by this STS with that `jti`
    /// can still be valid (the longest TTL from now), then purged.
    pub fn revoke(&self, jti: &str) {
        let horizon = Utc::now() + self.access_token_ttl.max(self.refresh_token_ttl);
        self.revoke_until(jti, horizon.timestamp());
    }

    /// Revoke an access token by its JTI until `expires_at` (its `exp`).
    pub fn revoke_until(&self, jti: &str, expires_at: i64) {
        self.maybe_purge();
        if let Err(error) = self.refresh_store.revoke_jti(jti, expires_at) {
            tracing::error!(%error, jti, "revocation could not be recorded");
        }
    }

    /// Check whether a token JTI has been revoked. Fails closed: a store error
    /// counts as revoked.
    pub fn is_revoked(&self, jti: &str) -> bool {
        self.refresh_store
            .is_jti_revoked(jti)
            .unwrap_or_else(|error| {
                tracing::error!(%error, jti, "revocation store unreadable: token refused");
                true
            })
    }

    /// The owner of an opaque refresh token, if the store knows it.
    pub fn refresh_token_owner(&self, refresh_token: &str) -> Result<Option<Uuid>> {
        Ok(self
            .refresh_store
            .get(&hash_refresh_token(refresh_token))?
            .map(|r| r.user_id))
    }

    /// Revoke the family an opaque refresh token belongs to (device sign-out).
    /// Returns the number of links revoked (0 for an unknown token).
    pub fn revoke_refresh_family(&self, refresh_token: &str) -> Result<u64> {
        match self.refresh_store.get(&hash_refresh_token(refresh_token))? {
            Some(record) => self.refresh_store.revoke_family(&record.family_id),
            None => Ok(0),
        }
    }

    /// Revoke every refresh family of `user_id` on `device_id`.
    pub fn revoke_device(&self, user_id: Uuid, device_id: &str) -> Result<u64> {
        self.refresh_store.revoke_device(user_id, device_id)
    }

    /// L'émetteur que la vérification doit **exiger**.
    ///
    /// Un jeton signé par un autre émetteur ne doit pas ouvrir une porte : la
    /// signature seule ne dit pas *qui* a signé. Exposer l'émetteur permet à
    /// [`verify_handler`](crate::server::exposure::rest::auth_routes) de le
    /// vérifier au lieu de le supposer.
    pub fn issuer(&self) -> &str {
        &self.issuer
    }

    /// Register a user (for bootstrapping / testing).
    pub fn register_user(
        &self,
        username: String,
        password: String,
        user_id: Uuid,
        tenant_id: Uuid,
        roles: Vec<String>,
    ) {
        if let Ok(mut users) = self.users.write() {
            users.insert(
                username,
                UserRecord {
                    user_id,
                    tenant_id,
                    password_hash: password,
                    roles,
                },
            );
        }
    }

    /// Build a JWKS (JSON Web Key Set) response from a PEM-encoded Ed25519
    /// public key.
    ///
    /// Returns a JSON value with the standard `{ "keys": [ ... ] }` shape,
    /// using key type `OKP` and curve `Ed25519`. One key only: prefer
    /// [`Self::jwks`], which also publishes retired keys.
    pub fn jwks_response(public_key_pem: &str) -> Result<serde_json::Value> {
        use base64::Engine;
        use ed25519_dalek::VerifyingKey;
        use ed25519_dalek::pkcs8::DecodePublicKey;

        let vk = VerifyingKey::from_public_key_pem(public_key_pem)
            .context("Failed to parse Ed25519 public key PEM for JWKS")?;

        let x = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(vk.as_bytes());
        let kid = kid_for_public_key(vk.as_bytes());

        Ok(serde_json::json!({
            "keys": [
                {
                    "kty": "OKP",
                    "crv": "Ed25519",
                    "use": "sig",
                    "alg": "EdDSA",
                    "kid": kid,
                    "x": x,
                }
            ]
        }))
    }

    // ---- private helpers ----

    /// Issue a pair for the default audience, no device, no `ext` (tests).
    #[cfg(test)]
    pub(crate) fn issue_token_pair(
        &self,
        user_id: Uuid,
        tenant_id: Uuid,
        roles: Vec<String>,
    ) -> Result<TokenPair> {
        self.issue_for(
            &IdentiteVerifiee {
                user_id,
                tenant_id,
                roles,
                scopes: Vec::new(),
            },
            IssueOptions::default(),
        )
    }

    /// Open (or continue) a family: persist the refresh link, sign the access.
    fn mint(
        &self,
        identity: &IdentiteVerifiee,
        audience: String,
        device_id: Option<String>,
        ext: serde_json::Map<String, serde_json::Value>,
        family_id: String,
    ) -> Result<TokenPair> {
        self.maybe_purge();
        let refresh_token = new_opaque_refresh_token();
        let record = self.refresh_record(
            &refresh_token,
            identity,
            audience.clone(),
            device_id.clone(),
            ext.clone(),
            family_id,
        );
        self.refresh_store
            .insert(record)
            .context("failed to persist refresh token")?;
        self.access_pair(identity, audience, device_id, ext, refresh_token)
    }

    fn refresh_record(
        &self,
        refresh_token: &str,
        identity: &IdentiteVerifiee,
        audience: String,
        device_id: Option<String>,
        ext: serde_json::Map<String, serde_json::Value>,
        family_id: String,
    ) -> RefreshRecord {
        let now = Utc::now();
        RefreshRecord {
            token_hash: hash_refresh_token(refresh_token),
            family_id,
            user_id: identity.user_id,
            tenant_id: identity.tenant_id,
            device_id,
            audience,
            ext,
            issued_at: now.timestamp(),
            expires_at: (now + self.refresh_token_ttl).timestamp(),
            used_at: None,
            replaced_by: None,
            revoked: false,
        }
    }

    /// Sign the access token and pair it with `refresh_token`.
    fn access_pair(
        &self,
        identity: &IdentiteVerifiee,
        audience: String,
        device_id: Option<String>,
        ext: serde_json::Map<String, serde_json::Value>,
        refresh_token: String,
    ) -> Result<TokenPair> {
        let now = Utc::now();
        let access_claims = StsClaims {
            sub: identity.user_id.to_string(),
            tenant_id: identity.tenant_id,
            roles: identity.roles.clone(),
            exp: (now + self.access_token_ttl).timestamp(),
            iat: now.timestamp(),
            jti: Uuid::new_v4().to_string(),
            iss: self.issuer.clone(),
            aud: Some(audience),
            token_use: Some(TOKEN_USE_ACCESS.to_string()),
            scopes: identity.scopes.clone(),
            device_id,
            ext,
        };

        // Signed through `KeyManager`: the header carries the active `kid`.
        let access_token = self
            .keys
            .read()
            .map_err(|_| anyhow::anyhow!("key manager lock poisoned"))?
            .sign_claims(&access_claims)
            .context("failed to sign access token")?;

        Ok(TokenPair {
            access_token,
            refresh_token,
            expires_in: self.access_token_ttl.num_seconds(),
            token_type: "Bearer".to_string(),
        })
    }

    /// Purge expired links and revocations, at most once a minute.
    fn maybe_purge(&self) {
        let now = Utc::now().timestamp();
        let last = self.last_purge.load(Ordering::Relaxed);
        if now - last < PURGE_INTERVAL_SECS {
            return;
        }
        if self
            .last_purge
            .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
            && let Err(error) = self.refresh_store.purge_expired(now)
        {
            tracing::warn!(%error, "refresh store purge failed");
        }
    }
}

/// The 32-byte Ed25519 secret of a PKCS8 PEM.
fn secret_from_pem(private_key_pem: &str) -> Result<[u8; 32]> {
    use ed25519_dalek::SigningKey;
    use ed25519_dalek::pkcs8::DecodePrivateKey;
    Ok(SigningKey::from_pkcs8_pem(private_key_pem)
        .context("Failed to parse Ed25519 private key PEM (PKCS8)")?
        .to_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;
    use ed25519_dalek::pkcs8::spki::der::pem::LineEnding;
    use ed25519_dalek::pkcs8::{EncodePrivateKey, EncodePublicKey};

    /// Generate a fresh Ed25519 key pair and return (private PEM, public PEM)
    fn generate_test_keypair() -> (String, String) {
        let u1 = Uuid::new_v4();
        let u2 = Uuid::new_v4();
        let mut secret = [0u8; 32];
        secret[..16].copy_from_slice(u1.as_bytes());
        secret[16..].copy_from_slice(u2.as_bytes());

        let signing_key = SigningKey::from_bytes(&secret);
        let verifying_key = signing_key.verifying_key();

        let private_pem = signing_key
            .to_pkcs8_pem(LineEnding::LF)
            .expect("encode private key PEM");
        let public_pem = verifying_key
            .to_public_key_pem(LineEnding::LF)
            .expect("encode public key PEM");

        (private_pem.to_string(), public_pem)
    }

    fn build_sts(private_pem: &str) -> StsService {
        StsService::new(private_pem, "test-issuer".to_string()).expect("StsService::new")
    }

    fn decoding_key(public_pem: &str) -> DecodingKey {
        DecodingKey::from_ed_pem(public_pem.as_bytes()).expect("DecodingKey from PEM")
    }

    // ---- login ----

    #[test]
    fn test_login_success() {
        let (priv_pem, _pub_pem) = generate_test_keypair();
        let sts = build_sts(&priv_pem);

        let uid = Uuid::new_v4();
        let tid = Uuid::new_v4();
        sts.register_user(
            "alice".into(),
            "secret".into(),
            uid,
            tid,
            vec!["admin".into()],
        );

        let pair = sts
            .login(&LoginCredentials {
                username: "alice".into(),
                password: "secret".into(),
            })
            .expect("login should succeed");

        assert_eq!(pair.token_type, "Bearer");
        assert!(!pair.access_token.is_empty());
        assert!(!pair.refresh_token.is_empty());
        assert!(pair.expires_in > 0);
    }

    #[test]
    fn test_login_wrong_password() {
        let (priv_pem, _) = generate_test_keypair();
        let sts = build_sts(&priv_pem);

        sts.register_user(
            "alice".into(),
            "secret".into(),
            Uuid::new_v4(),
            Uuid::new_v4(),
            vec![],
        );

        let err = sts
            .login(&LoginCredentials {
                username: "alice".into(),
                password: "wrong".into(),
            })
            .unwrap_err();
        assert!(err.to_string().contains("invalid credentials"));
    }

    #[test]
    fn test_login_unknown_user() {
        let (priv_pem, _) = generate_test_keypair();
        let sts = build_sts(&priv_pem);

        let err = sts
            .login(&LoginCredentials {
                username: "nobody".into(),
                password: "x".into(),
            })
            .unwrap_err();
        assert!(err.to_string().contains("invalid credentials"));
    }

    // ---- annuaire délégué (chantier STS-PERSISTANT) ----

    /// Un annuaire jouet : un seul couple valide, comptabilise les appels.
    struct AnnuaireJouet {
        tenant: Uuid,
        user: Uuid,
    }

    impl AnnuaireVerification for AnnuaireJouet {
        fn verifier_identite(
            &self,
            username: &str,
            mot_de_passe: &str,
        ) -> Option<IdentiteVerifiee> {
            (username == "persistee" && mot_de_passe == "bon-mdp").then(|| IdentiteVerifiee {
                user_id: self.user,
                tenant_id: self.tenant,
                roles: vec!["lecteur".into()],
                scopes: vec![],
            })
        }

        fn relire_identite(&self, user_id: Uuid) -> Option<IdentiteVerifiee> {
            (user_id == self.user).then(|| IdentiteVerifiee {
                user_id: self.user,
                tenant_id: self.tenant,
                roles: vec!["lecteur".into()],
                scopes: vec![],
            })
        }
    }

    #[test]
    fn annuaire_branche_fait_foi_seul() {
        let (priv_pem, pub_pem) = generate_test_keypair();
        let sts = build_sts(&priv_pem);
        let (user, tenant) = (Uuid::new_v4(), Uuid::new_v4());

        // Un utilisateur en mémoire préexiste — il doit cesser de compter.
        sts.register_user(
            "fantome".into(),
            "clair".into(),
            Uuid::new_v4(),
            Uuid::new_v4(),
            vec![],
        );
        // `set_directory` pose l'annuaire UNE fois : il rend `false` si un autre
        // était déjà posé — auquel cas celui-ci serait ignoré en silence, et le
        // test mesurerait l'ancien. Le constat est donc exigé ici.
        assert!(
            sts.set_directory(Arc::new(AnnuaireJouet { tenant, user })),
            "l'annuaire du test doit être celui qui fait foi (aucun autre n'était posé)"
        );

        // Le couple de l'annuaire passe, et le jeton porte SON identité.
        let pair = sts
            .login(&LoginCredentials {
                username: "persistee".into(),
                password: "bon-mdp".into(),
            })
            .expect("login via l'annuaire");
        let dk = decoding_key(&pub_pem);
        let mut validation = Validation::new(Algorithm::EdDSA);
        validation.set_issuer(&["test-issuer"]);
        validation.validate_aud = false;
        let claims = jsonwebtoken::decode::<StsClaims>(&pair.access_token, &dk, &validation)
            .unwrap()
            .claims;
        assert_eq!(claims.sub, user.to_string());
        assert_eq!(claims.tenant_id, tenant);
        assert_eq!(claims.roles, vec!["lecteur".to_string()]);

        // Mauvais mot de passe : refus.
        assert!(
            sts.login(&LoginCredentials {
                username: "persistee".into(),
                password: "faux".into(),
            })
            .is_err()
        );

        // Fail-closed : l'annuaire en mémoire n'est PLUS un repli.
        assert!(
            sts.login(&LoginCredentials {
                username: "fantome".into(),
                password: "clair".into(),
            })
            .is_err(),
            "l'annuaire branché fait foi seul — pas de repli sur le clair"
        );
    }

    // ---- refresh ----

    #[test]
    fn test_refresh_success() {
        let (priv_pem, _) = generate_test_keypair();
        let sts = build_sts(&priv_pem);

        sts.register_user(
            "bob".into(),
            "pass".into(),
            Uuid::new_v4(),
            Uuid::new_v4(),
            vec!["viewer".into()],
        );

        let pair = sts
            .login(&LoginCredentials {
                username: "bob".into(),
                password: "pass".into(),
            })
            .unwrap();

        let new_pair = sts
            .refresh(&pair.refresh_token)
            .expect("refresh should succeed");
        assert!(!new_pair.access_token.is_empty());
        assert_ne!(new_pair.access_token, pair.access_token);
    }

    #[test]
    fn test_refresh_rotates_token() {
        let (priv_pem, _) = generate_test_keypair();
        let sts = build_sts(&priv_pem);

        sts.register_user(
            "carol".into(),
            "pw".into(),
            Uuid::new_v4(),
            Uuid::new_v4(),
            vec![],
        );

        let pair = sts
            .login(&LoginCredentials {
                username: "carol".into(),
                password: "pw".into(),
            })
            .unwrap();

        // First refresh succeeds
        let _new = sts.refresh(&pair.refresh_token).unwrap();

        // Second refresh with same token fails (rotated / revoked)
        let err = sts.refresh(&pair.refresh_token).unwrap_err();
        assert!(err.to_string().contains("reuse"), "got: {err}");
    }

    #[test]
    fn test_refresh_invalid_token() {
        let (priv_pem, _) = generate_test_keypair();
        let sts = build_sts(&priv_pem);

        let err = sts.refresh("not.a.valid.jwt").unwrap_err();
        assert!(
            err.to_string().contains("verification failed") || err.to_string().contains("failed")
        );
    }

    // ---- revocation ----

    #[test]
    fn test_revoke_and_is_revoked() {
        let (priv_pem, _) = generate_test_keypair();
        let sts = build_sts(&priv_pem);

        let jti = "test-jti-123";
        assert!(!sts.is_revoked(jti));

        sts.revoke(jti);
        assert!(sts.is_revoked(jti));
    }

    #[test]
    fn test_is_revoked_unknown_jti() {
        let (priv_pem, _) = generate_test_keypair();
        let sts = build_sts(&priv_pem);

        assert!(!sts.is_revoked("nonexistent"));
    }

    // ---- JWKS ----

    #[test]
    fn test_jwks_response_format() {
        let (_priv_pem, pub_pem) = generate_test_keypair();
        let jwks = StsService::jwks_response(&pub_pem).expect("jwks_response should succeed");

        assert!(jwks.get("keys").is_some());
        let keys = jwks["keys"].as_array().expect("keys should be an array");
        assert_eq!(keys.len(), 1);

        let key = &keys[0];
        assert_eq!(key["kty"], "OKP");
        assert_eq!(key["crv"], "Ed25519");
        assert_eq!(key["use"], "sig");
        assert_eq!(key["alg"], "EdDSA");
        assert!(key["x"].as_str().is_some());
        // Ed25519 public key is 32 bytes -> 43 base64url chars (no padding)
        let x_len = key["x"].as_str().unwrap().len();
        assert_eq!(x_len, 43);
    }

    #[test]
    fn test_jwks_response_invalid_pem() {
        let err = StsService::jwks_response("not a pem").unwrap_err();
        assert!(err.to_string().contains("public key"));
    }

    // ---- token claims verification ----

    #[test]
    fn test_issued_token_verifiable() {
        let (priv_pem, pub_pem) = generate_test_keypair();
        let sts = build_sts(&priv_pem);
        let dk = decoding_key(&pub_pem);

        let uid = Uuid::new_v4();
        let tid = Uuid::new_v4();
        sts.register_user("dave".into(), "pw".into(), uid, tid, vec!["editor".into()]);

        let pair = sts
            .login(&LoginCredentials {
                username: "dave".into(),
                password: "pw".into(),
            })
            .unwrap();

        // Verify the access token
        let mut validation = Validation::new(Algorithm::EdDSA);
        validation.set_issuer(&["test-issuer"]);
        validation.validate_aud = false;

        let token_data = jsonwebtoken::decode::<StsClaims>(&pair.access_token, &dk, &validation)
            .expect("access token should verify");

        assert_eq!(token_data.claims.sub, uid.to_string());
        assert_eq!(token_data.claims.tenant_id, tid);
        assert_eq!(token_data.claims.roles, vec!["editor".to_string()]);
        assert_eq!(token_data.claims.iss, "test-issuer");
        assert!(!token_data.claims.jti.is_empty());
    }

    // ---- audience, kid, and agreement with wami's KeyManager (ADR D4) ----

    fn secret_of(private_pem: &str) -> [u8; 32] {
        use ed25519_dalek::pkcs8::DecodePrivateKey;
        SigningKey::from_pkcs8_pem(private_pem)
            .expect("pkcs8")
            .to_bytes()
    }

    fn public_bytes_of(public_pem: &str) -> [u8; 32] {
        use ed25519_dalek::pkcs8::DecodePublicKey;
        ed25519_dalek::VerifyingKey::from_public_key_pem(public_pem)
            .expect("spki")
            .to_bytes()
    }

    #[test]
    fn issued_token_carries_default_audience_and_active_kid() {
        let (priv_pem, pub_pem) = generate_test_keypair();
        let sts = build_sts(&priv_pem);
        let pair = sts
            .issue_token_pair(Uuid::new_v4(), Uuid::new_v4(), vec![])
            .unwrap();

        let mut validation = Validation::new(Algorithm::EdDSA);
        validation.validate_aud = false;
        validation.set_issuer(&["test-issuer"]);
        let data = jsonwebtoken::decode::<StsClaims>(
            &pair.access_token,
            &decoding_key(&pub_pem),
            &validation,
        )
        .unwrap();
        assert_eq!(data.claims.aud.as_deref(), Some(DEFAULT_AUDIENCE));

        let public = public_bytes_of(&pub_pem);
        let kid = jsonwebtoken::decode_header(&pair.access_token)
            .unwrap()
            .kid
            .unwrap();
        assert_eq!(kid, kid_for_public_key(&public));
        // The same key, named the same way by wami: the two sides agree.
        let km = wami::wami::sts::jwt::KeyManager::from_bytes(&secret_of(&priv_pem));
        assert_eq!(km.active().kid(), kid);
    }

    #[test]
    fn jwks_names_the_same_kid_as_the_tokens() {
        let (priv_pem, pub_pem) = generate_test_keypair();
        let sts = build_sts(&priv_pem);
        let expected = kid_for_public_key(&public_bytes_of(&pub_pem));
        let from_sts = sts.jwks();
        assert_eq!(from_sts["keys"][0]["kid"], expected);
        let from_pem = StsService::jwks_response(&pub_pem).unwrap();
        assert_eq!(from_pem["keys"][0]["kid"], expected);
    }

    #[test]
    fn check_audience_enforces_match_and_legacy_window() {
        let (priv_pem, _) = generate_test_keypair();
        let sts = build_sts(&priv_pem);
        assert!(sts.check_audience(Some(DEFAULT_AUDIENCE)).is_ok());
        assert!(sts.check_audience(Some("other-service")).is_err());
        assert!(
            sts.check_audience(None).is_ok(),
            "legacy window is open by default"
        );

        let strict = build_sts(&priv_pem).with_legacy_tokens(false);
        assert!(strict.check_audience(None).is_err());
        assert!(strict.check_audience(Some(DEFAULT_AUDIENCE)).is_ok());
    }

    #[test]
    fn access_token_cannot_be_exchanged_for_a_new_pair() {
        let (priv_pem, pub_pem) = generate_test_keypair();
        let _ = pub_pem;
        let sts = build_sts(&priv_pem).with_legacy_tokens(false);
        let user = Uuid::new_v4();
        sts.register_user("u".into(), "p".into(), user, Uuid::new_v4(), vec![]);
        let pair = sts.issue_token_pair(user, Uuid::new_v4(), vec![]).unwrap();
        let err = sts.refresh(&pair.access_token).unwrap_err();
        assert!(
            err.to_string().contains("not a refresh token"),
            "got: {err}"
        );
        // The refresh token of the same pair still works.
        assert!(sts.refresh(&pair.refresh_token).is_ok());
    }

    #[test]
    fn refresh_refuses_token_addressed_to_another_audience() {
        let (priv_pem, pub_pem) = generate_test_keypair();
        let sts = build_sts(&priv_pem);
        let now = Utc::now();
        let foreign = StsClaims {
            sub: Uuid::new_v4().to_string(),
            tenant_id: Uuid::new_v4(),
            roles: vec![],
            exp: (now + Duration::hours(1)).timestamp(),
            iat: now.timestamp(),
            jti: Uuid::new_v4().to_string(),
            iss: "test-issuer".to_string(),
            aud: Some("some-other-service".to_string()),
            token_use: Some(TOKEN_USE_REFRESH.to_string()),
            scopes: vec![],
            device_id: None,
            ext: serde_json::Map::new(),
        };
        let _ = pub_pem;
        let token = sts.keys.read().unwrap().sign_claims(&foreign).unwrap();
        let err = sts.refresh(&token).unwrap_err();
        assert!(err.to_string().contains("audience"), "got: {err}");
    }

    // ---- C1b : émission vérifiée, audiences, claims ouverts, refresh persistants ----

    /// Un annuaire dont les rôles changent entre deux refresh.
    struct AnnuaireMutable {
        identite: RwLock<Option<IdentiteVerifiee>>,
    }

    impl AnnuaireVerification for AnnuaireMutable {
        fn verifier_identite(&self, _: &str, _: &str) -> Option<IdentiteVerifiee> {
            None
        }
        fn relire_identite(&self, user_id: Uuid) -> Option<IdentiteVerifiee> {
            self.identite
                .read()
                .unwrap()
                .clone()
                .filter(|i| i.user_id == user_id)
        }
    }

    fn claims_of(sts: &StsService, token: &str) -> StsClaims {
        sts.verify_signature(token).expect("jeton vérifiable")
    }

    fn identite(roles: &[&str], scopes: &[&str]) -> IdentiteVerifiee {
        IdentiteVerifiee {
            user_id: Uuid::new_v4(),
            tenant_id: Uuid::new_v4(),
            roles: roles.iter().map(|s| s.to_string()).collect(),
            scopes: scopes.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn sts_avec_annuaire(identite: &IdentiteVerifiee) -> (StsService, Arc<AnnuaireMutable>) {
        let (priv_pem, _) = generate_test_keypair();
        let sts = build_sts(&priv_pem)
            .with_audience("account")
            .with_audiences(["voix"])
            .with_legacy_tokens(false);
        let annuaire = Arc::new(AnnuaireMutable {
            identite: RwLock::new(Some(identite.clone())),
        });
        assert!(sts.set_directory(annuaire.clone()));
        (sts, annuaire)
    }

    #[test]
    fn issue_for_chooses_the_audience_per_request_from_one_instance() {
        let id = identite(&["membre"], &["profil:lire"]);
        let (sts, _) = sts_avec_annuaire(&id);
        assert_eq!(sts.audiences(), ["account".to_string(), "voix".to_string()]);
        assert!(
            !sts.is_allowed_audience(DEFAULT_AUDIENCE),
            "with_audience remplace l'audience par défaut"
        );

        let mut ext = serde_json::Map::new();
        ext.insert("phone_verified".into(), serde_json::json!(true));
        let compte = sts
            .issue_for(
                &id,
                IssueOptions {
                    audience: None,
                    device_id: Some("tel-1".into()),
                    ext: ext.clone(),
                },
            )
            .unwrap();
        let voix = sts
            .issue_for(
                &id,
                IssueOptions {
                    audience: Some("voix".into()),
                    ..Default::default()
                },
            )
            .unwrap();

        let c = claims_of(&sts, &compte.access_token);
        assert_eq!(c.aud.as_deref(), Some("account"));
        assert_eq!(c.scopes, vec!["profil:lire".to_string()]);
        assert_eq!(c.device_id.as_deref(), Some("tel-1"));
        assert_eq!(c.ext, ext);
        let v = claims_of(&sts, &voix.access_token);
        assert_eq!(v.aud.as_deref(), Some("voix"));

        // Le refus croisé reste : la porte de ce STS n'ouvre qu'`account`.
        assert!(sts.check_audience(Some("voix")).is_err());
        assert!(sts.check_audience(Some("account")).is_ok());

        // Une audience hors liste est refusée à l'émission.
        let err = sts
            .issue_for(
                &id,
                IssueOptions {
                    audience: Some("ailleurs".into()),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(err.to_string().contains("not allowed"), "{err}");

        // Le refresh garde l'audience, l'appareil et `ext`.
        let r = sts.refresh(&compte.refresh_token).unwrap();
        let rc = claims_of(&sts, &r.access_token);
        assert_eq!(rc.aud.as_deref(), Some("account"));
        assert_eq!(rc.device_id.as_deref(), Some("tel-1"));
        assert_eq!(rc.ext, ext);
        let rv = claims_of(
            &sts,
            &sts.refresh(&voix.refresh_token).unwrap().access_token,
        );
        assert_eq!(rv.aud.as_deref(), Some("voix"));
    }

    #[test]
    fn roles_and_scopes_are_reread_from_the_directory_at_refresh() {
        let id = identite(&["membre"], &["a"]);
        let (sts, annuaire) = sts_avec_annuaire(&id);
        let pair = sts.issue_for(&id, IssueOptions::default()).unwrap();

        *annuaire.identite.write().unwrap() = Some(IdentiteVerifiee {
            roles: vec!["admin".into()],
            scopes: vec!["a".into(), "b".into()],
            ..id.clone()
        });
        let next = sts.refresh(&pair.refresh_token).unwrap();
        let c = claims_of(&sts, &next.access_token);
        assert_eq!(c.roles, vec!["admin".to_string()]);
        assert_eq!(c.scopes, vec!["a".to_string(), "b".to_string()]);

        // Compte supprimé : le refresh suivant est refusé.
        *annuaire.identite.write().unwrap() = None;
        assert!(sts.refresh(&next.refresh_token).is_err());
    }

    /// Un annuaire qui projette ses scopes par audience (C2b).
    struct AnnuaireParAudience(IdentiteVerifiee);

    impl AnnuaireVerification for AnnuaireParAudience {
        fn verifier_identite(&self, _: &str, _: &str) -> Option<IdentiteVerifiee> {
            None
        }
        fn relire_identite(&self, user_id: Uuid) -> Option<IdentiteVerifiee> {
            (user_id == self.0.user_id).then(|| self.0.clone())
        }
        fn relire_identite_pour(&self, user_id: Uuid, audience: &str) -> Option<IdentiteVerifiee> {
            let mut i = self.relire_identite(user_id)?;
            i.scopes.retain(|s| s.starts_with(&format!("{audience}.")));
            Some(i)
        }
    }

    #[test]
    fn the_refresh_rereads_the_identity_for_the_audience_of_the_token() {
        let id = identite(&["membre"], &["voix.utiliser", "forge.build"]);
        let (priv_pem, _) = generate_test_keypair();
        let sts = build_sts(&priv_pem)
            .with_audience("account")
            .with_audiences(["voix"])
            .with_legacy_tokens(false);
        assert!(sts.set_directory(Arc::new(AnnuaireParAudience(id.clone()))));
        let voix = sts
            .issue_for(
                &id,
                IssueOptions {
                    audience: Some("voix".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        let c = claims_of(
            &sts,
            &sts.refresh(&voix.refresh_token).unwrap().access_token,
        );
        assert_eq!(c.aud.as_deref(), Some("voix"));
        assert_eq!(c.scopes, vec!["voix.utiliser".to_string()]);
        assert_eq!(c.roles, vec!["membre".to_string()]);
    }

    #[test]
    fn a_replayed_refresh_token_revokes_the_whole_family() {
        let id = identite(&[], &[]);
        let (sts, _) = sts_avec_annuaire(&id);
        let first = sts.issue_for(&id, IssueOptions::default()).unwrap();
        assert!(first.refresh_token.starts_with(OPAQUE_REFRESH_PREFIX));
        let second = sts.refresh(&first.refresh_token).unwrap();

        // Rejeu du premier (volé) : réutilisation détectée…
        let err = sts.refresh(&first.refresh_token).unwrap_err();
        assert!(err.to_string().contains("reuse"), "{err}");
        // … et le maillon légitime, plus récent, tombe avec la famille.
        let err = sts.refresh(&second.refresh_token).unwrap_err();
        assert!(err.to_string().contains("revoked"), "{err}");
    }

    #[test]
    fn issuing_again_for_a_device_revokes_its_previous_family_only() {
        let id = identite(&[], &[]);
        let (sts, _) = sts_avec_annuaire(&id);
        let sur = |device: &str| IssueOptions {
            device_id: Some(device.into()),
            ..Default::default()
        };
        let tel_old = sts.issue_for(&id, sur("tel")).unwrap();
        let laptop = sts.issue_for(&id, sur("laptop")).unwrap();
        let tel_new = sts.issue_for(&id, sur("tel")).unwrap();

        assert!(sts.refresh(&tel_old.refresh_token).is_err());
        assert!(sts.refresh(&laptop.refresh_token).is_ok());
        assert!(sts.refresh(&tel_new.refresh_token).is_ok());

        // Déconnexion d'un appareil par son refresh.
        let tel = sts.issue_for(&id, sur("tel")).unwrap();
        assert_eq!(
            sts.refresh_token_owner(&tel.refresh_token).unwrap(),
            Some(id.user_id)
        );
        assert_eq!(sts.revoke_refresh_family(&tel.refresh_token).unwrap(), 1);
        assert!(sts.refresh(&tel.refresh_token).is_err());
    }

    /// Un jeton émis AVANT C1b (sans `scopes`, `device_id`, `ext`, refresh JWT)
    /// se vérifie et se rafraîchit encore.
    #[test]
    fn tokens_issued_before_c1b_still_verify_and_refresh() {
        let (priv_pem, _) = generate_test_keypair();
        let sts = build_sts(&priv_pem);
        let user = Uuid::new_v4();
        sts.register_user(
            "old".into(),
            "pw".into(),
            user,
            Uuid::new_v4(),
            vec!["r".into()],
        );
        let now = Utc::now();
        let ancien = |token_use: &str| {
            serde_json::json!({
                "sub": user.to_string(),
                "tenant_id": Uuid::new_v4(),
                "roles": ["r"],
                "exp": (now + Duration::hours(1)).timestamp(),
                "iat": now.timestamp(),
                "jti": Uuid::new_v4().to_string(),
                "iss": "test-issuer",
                "aud": DEFAULT_AUDIENCE,
                "token_use": token_use,
            })
        };
        let keys = sts.keys.read().unwrap();
        let access = keys.sign_claims(&ancien(TOKEN_USE_ACCESS)).unwrap();
        let refresh = keys.sign_claims(&ancien(TOKEN_USE_REFRESH)).unwrap();
        drop(keys);

        let c = claims_of(&sts, &access);
        assert!(c.scopes.is_empty() && c.device_id.is_none() && c.ext.is_empty());

        let pair = sts.refresh(&refresh).expect("ancien refresh JWT accepté");
        assert!(pair.refresh_token.starts_with(OPAQUE_REFRESH_PREFIX));
        // Échangé une fois seulement.
        assert!(sts.refresh(&refresh).is_err());
    }

    #[test]
    fn rotated_key_still_verifies_and_both_are_published() {
        let (priv_pem, _) = generate_test_keypair();
        let sts = build_sts(&priv_pem);
        let id = identite(&[], &[]);
        let avant = sts.issue_for(&id, IssueOptions::default()).unwrap();
        let ancien_kid = sts.active_kid();

        let (nouvelle, nouvelle_pub) = generate_test_keypair();
        let kid = sts.rotate_signing_key(&nouvelle).unwrap();
        assert_eq!(kid, kid_for_public_key(&public_bytes_of(&nouvelle_pub)));
        assert_ne!(kid, ancien_kid);

        let jwks = sts.jwks();
        let kids: Vec<&str> = jwks["keys"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k["kid"].as_str().unwrap())
            .collect();
        assert_eq!(kids, vec![kid.as_str(), ancien_kid.as_str()]);

        // L'ancien jeton se vérifie encore ; le nouveau porte le nouveau kid.
        assert!(sts.verify_signature(&avant.access_token).is_ok());
        let apres = sts.issue_for(&id, IssueOptions::default()).unwrap();
        assert_eq!(
            jsonwebtoken::decode_header(&apres.access_token)
                .unwrap()
                .kid,
            Some(kid)
        );

        assert!(sts.remove_retired_key(&ancien_kid));
        assert!(sts.verify_signature(&avant.access_token).is_err());
    }

    #[test]
    fn revocations_are_kept_in_the_store_until_expiry() {
        let (priv_pem, _) = generate_test_keypair();
        let store = Arc::new(MemoryRefreshStore::new());
        let sts = build_sts(&priv_pem).with_refresh_store(store.clone());
        sts.revoke_until("expire", Utc::now().timestamp() - 1);
        sts.revoke("vivant");
        assert!(sts.is_revoked("vivant"));
        store.purge_expired(Utc::now().timestamp()).unwrap();
        assert!(!sts.is_revoked("expire"), "purgé à l'échéance");
        assert!(sts.is_revoked("vivant"));
        assert_eq!(store.len(), 1, "la liste est bornée par les jetons vivants");
    }
}
