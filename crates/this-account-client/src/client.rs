//! Le client du service de comptes.
//!
//! Ce que la page reçoit : [`EtatCompte`] et [`ErreurCompte`], jamais un jeton. Les jetons
//! restent dans le [`StockageSession`] (trousseau Apple) et dans ce processus.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use chrono::NaiveDate;
use reqwest::{Method, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use this_account::annuaire::valider_url;
use this_account::{CleAppareil, EntreeAnnuaire, Plateforme};

use crate::attente::{AttenteMemoire, EcritureEnAttente, StockageAttente};
use crate::session::{Secret, Session, StockageSession};

// ── Horloge ───────────────────────────────────────────────────────────────────────────

/// L'horloge du client, en millisecondes Unix. Injectée pour les tests.
pub trait Horloge: Send + Sync {
    fn maintenant_ms(&self) -> i64;
}

/// L'horloge du système.
pub struct HorlogeSysteme;

impl Horloge for HorlogeSysteme {
    fn maintenant_ms(&self) -> i64 {
        chrono::Utc::now().timestamp_millis()
    }
}

// ── Configuration ─────────────────────────────────────────────────────────────────────

/// Comment ce client se présente.
#[derive(Debug, Clone)]
pub struct ConfigClient {
    /// La racine du service, sans `/` final : `https://id.oneway.cloud`.
    pub url_base: String,
    /// La clé publique Ed25519 de l'appareil, fournie par l'appelant (dans l'Atelier :
    /// `trust::device_key().verifying_key().to_bytes()`). Ce crate n'en génère jamais.
    pub cle_appareil: [u8; 32],
    pub nom_appareil: String,
    pub plateforme: Plateforme,
    /// On rafraîchit le jeton d'accès s'il expire dans moins de ce délai.
    pub marge_rafraichissement: Duration,
    /// Délai maximal d'une requête HTTP.
    pub delai_requete: Duration,
}

impl ConfigClient {
    pub fn new(
        url_base: impl Into<String>,
        cle_appareil: [u8; 32],
        nom_appareil: impl Into<String>,
        plateforme: Plateforme,
    ) -> Self {
        Self {
            url_base: url_base.into().trim_end_matches('/').to_string(),
            cle_appareil,
            nom_appareil: nom_appareil.into(),
            plateforme,
            marge_rafraichissement: Duration::from_secs(60),
            delai_requete: Duration::from_secs(15),
        }
    }
}

// ── Ce que la page voit ───────────────────────────────────────────────────────────────
//
// Les types vus par la page vivent dans le domaine pur (`this_account::page`) : la page,
// compilée en wasm32, les relit sans tirer ce client (réseau, trousseau).

pub use this_account::page::{
    AppareilVue, ErreurPage, EtapeParcours, EtatCompte, IdentifiantVue, IdentiteVue,
};

/// Les erreurs du client.
#[derive(Debug, thiserror::Error)]
pub enum ErreurCompte {
    #[error("aucune session")]
    NonConnecte,
    #[error("serveur injoignable : {0}")]
    Injoignable(String),
    #[error("session révoquée : reconnexion requise")]
    SessionRevoquee,
    #[error("{code} ({statut}) : {message}")]
    Serveur {
        statut: u16,
        code: String,
        message: String,
        reessayer_apres_s: Option<u64>,
        essais_restants: Option<u64>,
    },
    #[error("parcours : {0}")]
    Parcours(&'static str),
    #[error("clé d'appareil invalide")]
    CleAppareil,
    #[error("adresse du service refusée : {0}")]
    UrlRefusee(String),
    #[error(transparent)]
    Stockage(#[from] crate::session::ErreurStockage),
    #[error("réponse illisible : {0}")]
    Reponse(String),
    #[error("profil : {0}")]
    Attente(&'static str),
}

/// L'erreur rendue quand la modification en file est en conflit avec le serveur : la même
/// forme que celle du serveur (`account.conflit_version`, 409), pour la page.
fn conflit_profil() -> ErreurCompte {
    ErreurCompte::Serveur {
        statut: 409,
        code: "account.conflit_version".into(),
        message: "le profil a changé ailleurs : garder la modification ou prendre celle du serveur"
            .into(),
        reessayer_apres_s: None,
        essais_restants: None,
    }
}

impl ErreurCompte {
    /// La forme montrable à la page.
    pub fn pour_la_page(&self) -> ErreurPage {
        let (code, reessayer, essais) = match self {
            Self::NonConnecte => ("account.client.non_connecte".to_string(), None, None),
            Self::Injoignable(_) => ("account.client.injoignable".into(), None, None),
            Self::SessionRevoquee => ("account.client.session_revoquee".into(), None, None),
            Self::Serveur {
                code,
                reessayer_apres_s,
                essais_restants,
                ..
            } => (code.clone(), *reessayer_apres_s, *essais_restants),
            Self::Parcours(_) => ("account.client.parcours".into(), None, None),
            Self::CleAppareil => ("account.client.cle_appareil".into(), None, None),
            Self::UrlRefusee(_) => ("account.client.url_refusee".into(), None, None),
            Self::Stockage(_) => ("account.client.stockage".into(), None, None),
            Self::Reponse(_) => ("account.client.reponse".into(), None, None),
            Self::Attente(_) => ("account.client.profil_attente".into(), None, None),
        };
        let message = match self {
            Self::Serveur { message, .. } => message.clone(),
            autre => autre.to_string(),
        };
        ErreurPage {
            code,
            message,
            reessayer_apres_s: reessayer,
            essais_restants: essais,
        }
    }
}

impl From<ErreurCompte> for ErreurPage {
    fn from(e: ErreurCompte) -> Self {
        e.pour_la_page()
    }
}

type R<T> = Result<T, ErreurCompte>;

/// Un jeton de service (`voix`, `atrium`) pour la coquille, qui l'injecte elle-même dans
/// l'en-tête `Authorization`. Jamais rendu à la page.
#[derive(Clone)]
pub struct JetonService {
    jeton: Secret,
    pub audience: String,
    pub expire_a_ms: i64,
}

impl JetonService {
    /// La valeur du jeton, pour l'en-tête `Authorization: Bearer …`.
    pub fn valeur(&self) -> &str {
        self.jeton.expose()
    }

    /// L'en-tête complet.
    pub fn en_tete_authorization(&self) -> String {
        format!("Bearer {}", self.jeton.expose())
    }
}

impl std::fmt::Debug for JetonService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JetonService")
            .field("jeton", &self.jeton)
            .field("audience", &self.audience)
            .field("expire_a_ms", &self.expire_a_ms)
            .finish()
    }
}

// ── Formats du serveur ────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
struct JetonsRecus {
    access_token: String,
    refresh_token: String,
    expires_in: i64,
}

#[derive(Deserialize)]
struct CompteRecu {
    id: String,
    username: String,
}

#[derive(Deserialize)]
struct AppareilRecu {
    id: String,
    #[serde(default)]
    name: String,
    platform: String,
    public_key: String,
    added_at: i64,
    last_seen: i64,
    revoked_at: Option<i64>,
}

// ── Le parcours en cours (mémoire seulement) ──────────────────────────────────────────

#[derive(Default)]
struct ParcoursEnCours {
    identifiant: Option<String>,
    indicatif: Option<String>,
    ticket: Option<Secret>,
    etape: EtapeParcours,
}

#[derive(Default)]
struct Cache {
    appareils: Vec<AppareilVue>,
    identifiants: Vec<IdentifiantVue>,
    identites: Vec<IdentiteVue>,
    profil: Option<Value>,
    profil_revision: Option<u64>,
    hors_ligne: bool,
    jetons_service: HashMap<String, JetonService>,
}

// ── Le client ─────────────────────────────────────────────────────────────────────────

/// Le client natif. Partagé (`Arc`) par toutes les commandes de la coquille.
pub struct ClientCompte {
    http: reqwest::Client,
    config: ConfigClient,
    cle_hex: String,
    stockage: Box<dyn StockageSession>,
    horloge: Arc<dyn Horloge>,
    /// UNE seule requête de rafraîchissement en vol à la fois.
    verrou_refresh: tokio::sync::Mutex<()>,
    /// Une écriture de profil à la fois : la file se lit, s'envoie et se vide sous ce verrou.
    verrou_profil: tokio::sync::Mutex<()>,
    /// Les modifications de profil faites hors ligne ou en conflit (voir `attente`).
    attente: Box<dyn StockageAttente>,
    parcours: Mutex<ParcoursEnCours>,
    cache: Mutex<Cache>,
}

impl ClientCompte {
    /// Construit le client. La clé d'appareil est validée (point de la courbe Ed25519).
    pub fn new(config: ConfigClient, stockage: Box<dyn StockageSession>) -> R<Self> {
        Self::avec_horloge(config, stockage, Arc::new(HorlogeSysteme))
    }

    pub fn avec_horloge(
        config: ConfigClient,
        stockage: Box<dyn StockageSession>,
        horloge: Arc<dyn Horloge>,
    ) -> R<Self> {
        valider_url_service(&config.url_base)?;
        let cle = CleAppareil::depuis_octets(config.cle_appareil)
            .map_err(|_| ErreurCompte::CleAppareil)?;
        let http = reqwest::Client::builder()
            .timeout(config.delai_requete)
            .build()
            .map_err(|e| ErreurCompte::Injoignable(e.to_string()))?;
        Ok(Self {
            http,
            cle_hex: cle.hex(),
            config,
            stockage,
            horloge,
            verrou_refresh: tokio::sync::Mutex::new(()),
            verrou_profil: tokio::sync::Mutex::new(()),
            attente: Box::new(AttenteMemoire::default()),
            parcours: Mutex::default(),
            cache: Mutex::default(),
        })
    }

    /// Le stockage durable de la file hors ligne. Par défaut : la mémoire du processus, donc
    /// une modification en attente disparaît au redémarrage. La coquille doit fournir mieux.
    pub fn avec_attente(mut self, attente: Box<dyn StockageAttente>) -> Self {
        self.attente = attente;
        self
    }

    fn maintenant(&self) -> i64 {
        self.horloge.maintenant_ms()
    }

    fn marge_ms(&self) -> i64 {
        i64::try_from(self.config.marge_rafraichissement.as_millis()).unwrap_or(i64::MAX)
    }

    // ── Session ───────────────────────────────────────────────────────────────────────

    fn session(&self) -> R<Option<Session>> {
        Ok(self
            .stockage
            .lire()?
            .and_then(|o| Session::depuis_octets(&o)))
    }

    fn garder(&self, s: &Session) -> R<()> {
        Ok(self.stockage.ecrire(&s.en_octets())?)
    }

    /// Efface tout l'état local : session, caches, parcours.
    fn oublier(&self) {
        if let Err(e) = self.stockage.effacer() {
            tracing::warn!("effacement de la session : {e}");
        }
        // La file part avec la session : une modification non envoyée, faite sur ce compte,
        // est abandonnée à la déconnexion (choix explicite, voir la note de C5).
        if let Err(e) = self.attente.effacer() {
            tracing::warn!("effacement de la file de profil : {e}");
        }
        if let Ok(mut c) = self.cache.lock() {
            *c = Cache::default();
        }
        if let Ok(mut p) = self.parcours.lock() {
            *p = ParcoursEnCours::default();
        }
    }

    fn noter_hors_ligne(&self, hors_ligne: bool) {
        if let Ok(mut c) = self.cache.lock() {
            c.hors_ligne = hors_ligne;
        }
    }

    // ── HTTP ──────────────────────────────────────────────────────────────────────────

    async fn envoyer(
        &self,
        methode: Method,
        chemin: &str,
        jeton: Option<&Secret>,
        corps: Option<&Value>,
    ) -> R<(StatusCode, Value, Option<u64>)> {
        let url = format!("{}{chemin}", self.config.url_base);
        let mut req = self.http.request(methode.clone(), &url);
        if let Some(j) = jeton {
            req = req.bearer_auth(j.expose());
        }
        if let Some(c) = corps {
            req = req.json(c);
        }
        let rep = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                // `reqwest::Error` ne contient ni en-têtes ni corps : pas de jeton ici.
                tracing::info!(%methode, chemin, "service de comptes injoignable");
                self.noter_hors_ligne(true);
                return Err(ErreurCompte::Injoignable(e.without_url().to_string()));
            }
        };
        self.noter_hors_ligne(false);
        let statut = rep.status();
        let retry = rep
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok());
        let octets = rep
            .bytes()
            .await
            .map_err(|e| ErreurCompte::Injoignable(e.without_url().to_string()))?;
        let v = serde_json::from_slice(&octets).unwrap_or(Value::Null);
        tracing::debug!(%methode, chemin, statut = statut.as_u16(), "service de comptes");
        Ok((statut, v, retry))
    }

    fn erreur_serveur(statut: StatusCode, v: &Value, retry: Option<u64>) -> ErreurCompte {
        // Deux formes : `{"error": {"code", "message"}}` (/v1) et `{"error": "code"}` (/auth).
        let (code, message) = match &v["error"] {
            Value::Object(o) => (
                o.get("code")
                    .and_then(Value::as_str)
                    .unwrap_or("account.inconnue"),
                o.get("message").and_then(Value::as_str).unwrap_or(""),
            ),
            Value::String(s) => (s.as_str(), ""),
            _ => ("account.http", ""),
        };
        ErreurCompte::Serveur {
            statut: statut.as_u16(),
            code: code.to_string(),
            message: if message.is_empty() {
                format!("HTTP {}", statut.as_u16())
            } else {
                message.to_string()
            },
            reessayer_apres_s: retry.or_else(|| v["retry_after"].as_u64()),
            essais_restants: v["remaining_attempts"].as_u64(),
        }
    }

    async fn public(&self, methode: Method, chemin: &str, corps: Option<&Value>) -> R<Value> {
        let (s, v, retry) = self.envoyer(methode, chemin, None, corps).await?;
        if s.is_success() {
            Ok(v)
        } else {
            Err(Self::erreur_serveur(s, &v, retry))
        }
    }

    // ── Rafraîchissement ──────────────────────────────────────────────────────────────

    /// Un jeton d'accès valide : celui de la session, rafraîchi AVANT expiration.
    async fn jeton_acces(&self) -> R<Secret> {
        let s = self.session()?.ok_or(ErreurCompte::NonConnecte)?;
        if s.expire_a_ms - self.marge_ms() > self.maintenant() {
            return Ok(s.access_token);
        }
        self.rafraichir(&s.access_token).await
    }

    /// Rafraîchit la session dont le jeton d'accès `perime` n'est plus bon.
    ///
    /// Une seule requête en vol : les appels concurrents attendent le verrou, puis
    /// constatent que le jeton a déjà changé et reprennent le nouveau. Rejouer un refresh
    /// déjà tourné révoquerait toute la famille côté serveur : ce verrou l'évite.
    async fn rafraichir(&self, perime: &Secret) -> R<Secret> {
        let _verrou = self.verrou_refresh.lock().await;
        let s = self.session()?.ok_or(ErreurCompte::NonConnecte)?;
        if s.access_token != *perime {
            return Ok(s.access_token);
        }
        let corps = json!({ "refresh_token": s.refresh_token.expose() });
        let (statut, v, retry) = self
            .envoyer(Method::POST, "/auth/refresh", None, Some(&corps))
            .await?;
        if statut == StatusCode::UNAUTHORIZED {
            tracing::info!("rafraîchissement refusé : session révoquée, déconnexion locale");
            self.oublier();
            return Err(ErreurCompte::SessionRevoquee);
        }
        if !statut.is_success() {
            return Err(Self::erreur_serveur(statut, &v, retry));
        }
        let j: JetonsRecus =
            serde_json::from_value(v).map_err(|e| ErreurCompte::Reponse(e.to_string()))?;
        let neuve = Session {
            access_token: Secret::new(j.access_token),
            refresh_token: Secret::new(j.refresh_token),
            expire_a_ms: self.maintenant() + j.expires_in * 1000,
            ..s
        };
        self.garder(&neuve)?;
        tracing::debug!("session rafraîchie");
        Ok(neuve.access_token)
    }

    /// Un appel authentifié : rafraîchit avant expiration, et une fois sur 401.
    pub(crate) async fn authentifie(
        &self,
        methode: Method,
        chemin: &str,
        corps: Option<&Value>,
    ) -> R<Value> {
        let jeton = self.jeton_acces().await?;
        let (mut s, mut v, mut retry) = self
            .envoyer(methode.clone(), chemin, Some(&jeton), corps)
            .await?;
        // « Reconnectez-vous » n'est pas un jeton périmé : rafraîchir ne rajeunit pas la
        // vérification par code, et le second 401 effacerait une session valide.
        if s == StatusCode::UNAUTHORIZED && v["error"]["code"] != "account.reauth_requise" {
            let neuf = self.rafraichir(&jeton).await?;
            (s, v, retry) = self.envoyer(methode, chemin, Some(&neuf), corps).await?;
            if s == StatusCode::UNAUTHORIZED {
                tracing::info!(chemin, "401 après rafraîchissement : déconnexion locale");
                self.oublier();
                return Err(ErreurCompte::SessionRevoquee);
            }
        }
        if s.is_success() {
            Ok(v)
        } else {
            Err(Self::erreur_serveur(s, &v, retry))
        }
    }

    // ── Parcours de connexion ─────────────────────────────────────────────────────────

    fn appareil_json(&self) -> Value {
        json!({
            "device_pubkey": self.cle_hex,
            "device_name": self.config.nom_appareil,
            "platform": self.config.plateforme,
        })
    }

    /// Demande un code pour cet identifiant (téléphone ou email).
    pub async fn demarrer(&self, identifiant: &str, indicatif: Option<&str>) -> R<EtatCompte> {
        let mut corps = json!({ "identifier": identifiant });
        if let Some(i) = indicatif {
            corps["country_code"] = json!(i);
        }
        let v = self
            .public(Method::POST, "/v1/auth/start", Some(&corps))
            .await?;
        {
            let mut p = self
                .parcours
                .lock()
                .map_err(|_| ErreurCompte::Parcours("verrou"))?;
            *p = ParcoursEnCours {
                identifiant: Some(identifiant.to_string()),
                indicatif: indicatif.map(str::to_string),
                ticket: None,
                etape: EtapeParcours::CodeEnvoye {
                    expire_dans_s: v["expires_in"].as_u64().unwrap_or(0),
                    renvoi_apres_s: v["resend_after"].as_u64().unwrap_or(0),
                },
            };
        }
        self.etat_local()
    }

    /// Vérifie le code reçu. Compte connu : connecté. Compte inconnu : inscription requise.
    pub async fn verifier(&self, code: &str) -> R<EtatCompte> {
        let (identifiant, indicatif) = {
            let p = self
                .parcours
                .lock()
                .map_err(|_| ErreurCompte::Parcours("verrou"))?;
            (
                p.identifiant
                    .clone()
                    .ok_or(ErreurCompte::Parcours("aucun code demandé"))?,
                p.indicatif.clone(),
            )
        };
        let mut corps = self.appareil_json();
        corps["identifier"] = json!(identifiant);
        corps["code"] = json!(code);
        if let Some(i) = indicatif {
            corps["country_code"] = json!(i);
        }
        let v = self
            .public(Method::POST, "/v1/auth/verify", Some(&corps))
            .await?;
        match v["status"].as_str() {
            Some("signed_in") => self.ouvrir_session(v).await,
            Some("signup_required") => {
                let ticket = v["signup_ticket"]
                    .as_str()
                    .ok_or_else(|| ErreurCompte::Reponse("ticket absent".into()))?;
                let mut p = self
                    .parcours
                    .lock()
                    .map_err(|_| ErreurCompte::Parcours("verrou"))?;
                p.ticket = Some(Secret::new(ticket));
                p.etape = EtapeParcours::InscriptionRequise;
                drop(p);
                self.etat_local()
            }
            _ => Err(ErreurCompte::Reponse("statut inattendu".into())),
        }
    }

    /// Crée le compte (après un `verifier` qui a demandé l'inscription).
    pub async fn inscrire(&self, pseudo: &str, naissance: Option<NaiveDate>) -> R<EtatCompte> {
        let ticket = {
            let p = self
                .parcours
                .lock()
                .map_err(|_| ErreurCompte::Parcours("verrou"))?;
            p.ticket
                .clone()
                .ok_or(ErreurCompte::Parcours("aucune inscription en cours"))?
        };
        let mut corps = self.appareil_json();
        corps["signup_ticket"] = json!(ticket.expose());
        corps["username"] = json!(pseudo);
        if let Some(n) = naissance {
            corps["birthdate"] = json!(n);
        }
        let v = self
            .public(Method::POST, "/v1/auth/signup", Some(&corps))
            .await?;
        self.ouvrir_session(v).await
    }

    async fn ouvrir_session(&self, v: Value) -> R<EtatCompte> {
        let compte: CompteRecu = serde_json::from_value(v["account"].clone())
            .map_err(|e| ErreurCompte::Reponse(e.to_string()))?;
        let appareil: AppareilRecu = serde_json::from_value(v["device"].clone())
            .map_err(|e| ErreurCompte::Reponse(e.to_string()))?;
        // Le serveur doit avoir enregistré NOTRE clé, pas une autre.
        if !appareil.public_key.eq_ignore_ascii_case(&self.cle_hex) {
            return Err(ErreurCompte::Reponse(
                "l'appareil enregistré ne porte pas la clé de cet appareil".into(),
            ));
        }
        let j: JetonsRecus = serde_json::from_value(v["tokens"].clone())
            .map_err(|e| ErreurCompte::Reponse(e.to_string()))?;
        let s = Session {
            access_token: Secret::new(j.access_token),
            refresh_token: Secret::new(j.refresh_token),
            expire_a_ms: self.maintenant() + j.expires_in * 1000,
            compte_id: compte.id,
            pseudo: compte.username,
            appareil_id: appareil.id,
        };
        self.garder(&s)?;
        if let Ok(mut p) = self.parcours.lock() {
            *p = ParcoursEnCours::default();
        }
        tracing::info!(appareil = %s.appareil_id, "session ouverte");
        // Les appareils sont lus tout de suite ; un échec ici ne défait pas la connexion.
        let _ = self.appareils().await;
        self.etat_local()
    }

    /// Le pseudo est-il libre ? (le serveur le normalise d'abord)
    pub async fn pseudo_disponible(&self, pseudo: &str) -> R<bool> {
        let url = format!("/v1/username-available?username={}", encoder(pseudo));
        let v = self.public(Method::GET, &url, None).await?;
        Ok(v["available"].as_bool().unwrap_or(false))
    }

    // ── Compte ────────────────────────────────────────────────────────────────────────

    /// L'état local, sans réseau.
    pub fn etat_local(&self) -> R<EtatCompte> {
        let session = self.session()?;
        let attente = if session.is_some() {
            self.attente_lue()?
        } else {
            None
        };
        let cache = self
            .cache
            .lock()
            .map_err(|_| ErreurCompte::Parcours("verrou"))?;
        let parcours = self
            .parcours
            .lock()
            .map_err(|_| ErreurCompte::Parcours("verrou"))?
            .etape
            .clone();
        Ok(match session {
            Some(s) => EtatCompte {
                connecte: true,
                pseudo: Some(s.pseudo),
                appareils: cache.appareils.clone(),
                profil: cache.profil.clone(),
                profil_revision: cache.profil_revision,
                parcours: EtapeParcours::Aucune,
                hors_ligne: cache.hors_ligne,
                identifiants: cache.identifiants.clone(),
                identites: cache.identites.clone(),
                profil_conflit: attente.as_ref().is_some_and(|a| a.conflit),
                profil_attente: attente.map(|a| a.profil),
            },
            None => EtatCompte {
                parcours,
                ..EtatCompte::default()
            },
        })
    }

    /// `GET /v1/me` : relit le pseudo, les identifiants et les identités rattachées.
    pub async fn moi(&self) -> R<Value> {
        let v = self.authentifie(Method::GET, "/v1/me", None).await?;
        let identifiants = v["identifiers"]
            .as_array()
            .map(|l| {
                l.iter()
                    .map(|i| IdentifiantVue {
                        kind: i["kind"].as_str().unwrap_or_default().to_string(),
                        valeur: i["value"].as_str().unwrap_or_default().to_string(),
                        verifie_le: i["verified_at"].as_i64().unwrap_or_default(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let identites = v["linked_identities"]
            .as_array()
            .map(|l| {
                l.iter()
                    .map(|i| IdentiteVue {
                        kind: i["kind"].as_str().unwrap_or_default().to_string(),
                        sujet: i["subject"].as_str().unwrap_or_default().to_string(),
                        rattache_le: i["linked_at"].as_i64().unwrap_or_default(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        if let Ok(mut c) = self.cache.lock() {
            c.identifiants = identifiants;
            c.identites = identites;
        }
        if let Some(p) = v["account"]["username"].as_str()
            && let Some(mut s) = self.session()?
            && s.pseudo != p
        {
            s.pseudo = p.to_string();
            self.garder(&s)?;
        }
        Ok(v)
    }

    /// Le validateur de session au retour au premier plan.
    ///
    /// - serveur injoignable (ou en erreur 5xx) : la session est GARDÉE, `hors_ligne` ;
    /// - refresh révoqué : état déconnecté propre (session et caches effacés) ;
    /// - sinon : pseudo relu, état connecté.
    pub async fn valider_au_premier_plan(&self) -> EtatCompte {
        match self.session() {
            Ok(Some(_)) => {}
            _ => return self.etat_local().unwrap_or_default(),
        }
        match self.moi().await {
            Ok(_) => {
                // Le retour du réseau : la modification faite hors ligne part maintenant. Un
                // conflit n'est pas rejoué (il attend la décision de la personne).
                let _verrou = self.verrou_profil.lock().await;
                let en_attente = self.attente_lue().ok().flatten();
                if en_attente.is_some_and(|a| !a.conflit)
                    && let Err(e) = self.rejouer_profil().await
                {
                    tracing::warn!("profil hors ligne : rejeu impossible : {e}");
                }
            }
            Err(ErreurCompte::Injoignable(_)) => {
                tracing::info!("validation : serveur injoignable, session gardée");
            }
            Err(ErreurCompte::SessionRevoquee) | Err(ErreurCompte::NonConnecte) => {}
            Err(e) => tracing::warn!("validation : {e} ; session gardée"),
        }
        self.etat_local().unwrap_or_default()
    }

    /// Les appareils du compte.
    pub async fn appareils(&self) -> R<Vec<AppareilVue>> {
        let v = self
            .authentifie(Method::GET, "/v1/me/devices", None)
            .await?;
        let courant = self.session()?.map(|s| s.appareil_id);
        let recus: Vec<AppareilRecu> = serde_json::from_value(v["devices"].clone())
            .map_err(|e| ErreurCompte::Reponse(e.to_string()))?;
        let vues: Vec<AppareilVue> = recus
            .into_iter()
            .map(|a| AppareilVue {
                courant: courant.as_deref() == Some(a.id.as_str()),
                id: a.id,
                nom: a.name,
                plateforme: a.platform,
                cle_publique: a.public_key,
                ajoute_le: a.added_at,
                derniere_vue: a.last_seen,
                revoque_le: a.revoked_at,
            })
            .collect();
        if let Ok(mut c) = self.cache.lock() {
            c.appareils = vues.clone();
        }
        Ok(vues)
    }

    /// Révoque un appareil du compte (`DELETE /v1/me/devices/{id}`) : ses sessions meurent
    /// côté serveur. Révoquer CET appareil revient à se déconnecter : l'état local est
    /// effacé. Sinon la liste des appareils est relue.
    pub async fn revoquer_appareil(&self, id: &str) -> R<EtatCompte> {
        let courant = self.session()?.map(|s| s.appareil_id);
        let chemin = format!("/v1/me/devices/{}", encoder(id));
        self.authentifie(Method::DELETE, &chemin, None).await?;
        if courant.as_deref() == Some(id) {
            tracing::info!("appareil courant révoqué : déconnexion locale");
            self.oublier();
            return self.etat_local();
        }
        self.appareils().await?;
        self.etat_local()
    }

    /// Redemande un code pour l'identifiant en cours (le serveur impose le délai : un
    /// renvoi trop tôt rend `reessayer_apres_s`).
    pub async fn renvoyer(&self) -> R<EtatCompte> {
        let (identifiant, indicatif) = {
            let p = self
                .parcours
                .lock()
                .map_err(|_| ErreurCompte::Parcours("verrou"))?;
            (
                p.identifiant
                    .clone()
                    .ok_or(ErreurCompte::Parcours("aucun code demandé"))?,
                p.indicatif.clone(),
            )
        };
        self.demarrer(&identifiant, indicatif.as_deref()).await
    }

    /// Abandonne le parcours en cours (changer d'identifiant) : rien n'est gardé, ni
    /// identifiant, ni ticket.
    pub fn abandonner_parcours(&self) -> R<EtatCompte> {
        if let Ok(mut p) = self.parcours.lock() {
            *p = ParcoursEnCours::default();
        }
        self.etat_local()
    }

    /// Lit le profil (et sa révision).
    pub async fn profil_lire(&self) -> R<EtatCompte> {
        let v = self
            .authentifie(Method::GET, "/v1/me/profile", None)
            .await?;
        if let Ok(mut c) = self.cache.lock() {
            c.profil = Some(v["profile"].clone());
            c.profil_revision = v["revision"].as_u64();
        }
        self.etat_local()
    }

    /// Écrit le profil. `revision` : celle lue ; `None` reprend la dernière lue ici.
    ///
    /// La modification est d'abord gardée dans la file, puis envoyée :
    /// - serveur joignable : écrite, la file se vide ;
    /// - serveur injoignable : elle reste dans la file (`profil_attente`), rejouée au retour ;
    /// - conflit de version : rien n'est écrasé, l'erreur `account.conflit_version` est rendue
    ///   et la modification reste dans la file, marquée `profil_conflit`.
    pub async fn profil_ecrire(&self, profil: Value, revision: Option<u64>) -> R<EtatCompte> {
        let _verrou = self.verrou_profil.lock().await;
        let attente = self.attente_lue()?;
        if attente.as_ref().is_some_and(|a| a.conflit) {
            // Un conflit se tranche d'abord : une nouvelle écriture ne le contourne pas.
            return Err(conflit_profil());
        }
        // Une modification déjà en file garde sa révision de base : c'est sur elle que le
        // serveur doit confronter l'ensemble des modifications faites hors ligne.
        let base = match attente {
            Some(a) => a.revision,
            None => match revision {
                Some(r) => Some(r),
                None => {
                    self.cache
                        .lock()
                        .map_err(|_| ErreurCompte::Parcours("verrou"))?
                        .profil_revision
                }
            },
        };
        self.attente_gardee(&EcritureEnAttente {
            profil,
            revision: base,
            conflit: false,
        })?;
        self.rejouer_profil().await
    }

    /// Tranche un conflit de profil. `garder_local` : la modification de la personne est
    /// réécrite sur la version actuelle du serveur (à montrer clairement avant). Sinon elle
    /// est abandonnée et le profil du serveur reste.
    pub async fn resoudre_conflit(&self, garder_local: bool) -> R<EtatCompte> {
        let _verrou = self.verrou_profil.lock().await;
        let Some(mut en_attente) = self.attente_lue()? else {
            return Err(ErreurCompte::Attente("aucune modification en attente"));
        };
        if !en_attente.conflit {
            return Err(ErreurCompte::Attente("aucun conflit à trancher"));
        }
        if !garder_local {
            self.attente.effacer()?;
            return self.profil_lire().await;
        }
        let actuel = self.profil_lire().await?;
        en_attente.revision = actuel.profil_revision;
        en_attente.conflit = false;
        self.attente_gardee(&en_attente)?;
        self.rejouer_profil().await
    }

    /// Envoie la modification en file. Sous `verrou_profil` (l'appelant le tient).
    async fn rejouer_profil(&self) -> R<EtatCompte> {
        let Some(mut en_attente) = self.attente_lue()? else {
            return self.profil_lire().await;
        };
        if en_attente.conflit {
            return Err(conflit_profil());
        }
        let corps = json!({ "profile": en_attente.profil, "revision": en_attente.revision });
        match self
            .authentifie(Method::PUT, "/v1/me/profile", Some(&corps))
            .await
        {
            Ok(_) => {
                self.attente.effacer()?;
                // Le serveur normalise le profil (bornes, valeurs par défaut) : on relit ce
                // qu'il a gardé plutôt que d'afficher ce qu'on a envoyé.
                self.profil_lire().await
            }
            // La modification reste en file : rien n'est perdu, elle partira au retour.
            Err(ErreurCompte::Injoignable(_)) => self.etat_local(),
            Err(e @ ErreurCompte::Serveur { statut: 409, .. }) => {
                en_attente.conflit = true;
                self.attente_gardee(&en_attente)?;
                // La version du serveur entre dans le cache, pour que la page puisse la
                // comparer à la modification. Échec de lecture : sans gravité ici.
                let _ = self.profil_lire().await;
                Err(e)
            }
            Err(e) => Err(e),
        }
    }

    fn attente_lue(&self) -> R<Option<EcritureEnAttente>> {
        Ok(self
            .attente
            .lire()?
            .and_then(|o| EcritureEnAttente::depuis_octets(&o)))
    }

    fn attente_gardee(&self, e: &EcritureEnAttente) -> R<()> {
        Ok(self.attente.ecrire(&e.en_octets())?)
    }

    /// `GET /v1/me/services` : les services auxquels ce compte a droit, et le jeton à
    /// demander pour chacun ([`Self::jeton_service`]). Chaque adresse est revalidée ici : le
    /// client ne se fie pas au serveur pour envoyer un jeton en clair. Une seule adresse
    /// fautive refuse tout l'annuaire.
    pub async fn services(&self) -> R<Vec<EntreeAnnuaire>> {
        let v = self
            .authentifie(Method::GET, "/v1/me/services", None)
            .await?;
        lire_annuaire(&v)
    }

    /// Un jeton pour un service (`voix`, `atrium`, `llm`, `forge`). Usage INTERNE de la coquille : ne
    /// jamais le rendre à la page. Mis en cache tant qu'il reste valide.
    pub async fn jeton_service(&self, aud: &str) -> R<JetonService> {
        if let Some(j) = self
            .cache
            .lock()
            .ok()
            .and_then(|c| c.jetons_service.get(aud).cloned())
            && j.expire_a_ms - self.marge_ms() > self.maintenant()
        {
            return Ok(j);
        }
        let corps = json!({ "aud": aud });
        let v = self
            .authentifie(Method::POST, "/v1/me/service-token", Some(&corps))
            .await?;
        // Le refresh du service n'est pas gardé : on en redemande un par le compte.
        let j: JetonsRecus = serde_json::from_value(v["tokens"].clone())
            .map_err(|e| ErreurCompte::Reponse(e.to_string()))?;
        let jeton = JetonService {
            jeton: Secret::new(j.access_token),
            audience: aud.to_string(),
            expire_a_ms: self.maintenant() + j.expires_in * 1000,
        };
        if let Ok(mut c) = self.cache.lock() {
            c.jetons_service.insert(aud.to_string(), jeton.clone());
        }
        Ok(jeton)
    }

    /// Oublie le jeton de service refusé (HTTP 401) sans toucher à la session du
    /// compte ni aux autres services. Un appel plus récent peut déjà l'avoir remplacé.
    /// L'appelant peut ensuite demander un jeton et réessayer sa requête une seule fois.
    pub fn invalider_jeton_service(&self, refuse: &JetonService) {
        if let Ok(mut cache) = self.cache.lock() {
            let aud = &refuse.audience;
            if cache
                .jetons_service
                .get(aud)
                .is_some_and(|j| j.valeur() == refuse.valeur())
            {
                cache.jetons_service.remove(aud);
            }
        }
    }

    /// Déconnexion : révoque côté serveur la famille de refresh de CET appareil (et le
    /// jeton d'accès courant), puis efface tout l'état local, même si le serveur est
    /// injoignable.
    pub async fn deconnecter(&self) -> EtatCompte {
        if let Ok(Some(_)) = self.session() {
            match self.revoquer_cote_serveur().await {
                Ok(()) => tracing::info!("session révoquée côté serveur"),
                Err(e) => tracing::warn!("révocation côté serveur impossible : {e}"),
            }
        }
        self.oublier();
        self.etat_local().unwrap_or_default()
    }

    async fn revoquer_cote_serveur(&self) -> R<()> {
        let acces = self.jeton_acces().await?;
        // Relue APRÈS un éventuel rafraîchissement : c'est le refresh courant qu'on révoque.
        let s = self.session()?.ok_or(ErreurCompte::NonConnecte)?;
        let mut corps = json!({ "refresh_token": s.refresh_token.expose() });
        if let Some(jti) = jti(acces.expose()) {
            corps["jti"] = json!(jti);
        }
        let (statut, v, retry) = self
            .envoyer(Method::POST, "/auth/revoke", Some(&acces), Some(&corps))
            .await?;
        if statut.is_success() {
            Ok(())
        } else {
            Err(Self::erreur_serveur(statut, &v, retry))
        }
    }
}

/// L'adresse du service de comptes est-elle acceptable ? `https://` toujours ; `http://`
/// SEULEMENT vers la machine elle-même (`localhost`, `127.0.0.1`, `[::1]`) — un jeton ne
/// traverse jamais un réseau en clair. Ni identifiants (`user:pass@`), ni requête, ni
/// fragment. Rend l'adresse sans `/` final.
pub fn valider_url_service(url: &str) -> R<String> {
    let url = url.trim().trim_end_matches('/');
    let refus = |raison: &str| Err(ErreurCompte::UrlRefusee(format!("{raison} : {url}")));
    let (schema, reste) = match url.split_once("://") {
        Some(p) => p,
        None => return refus("schéma absent"),
    };
    let hote_port = reste.split('/').next().unwrap_or_default();
    if hote_port.is_empty() {
        return refus("hôte absent");
    }
    if hote_port.contains('@') || url.contains('?') || url.contains('#') {
        return refus("identifiants, requête ou fragment interdits");
    }
    let hote = if let Some(v6) = hote_port.strip_prefix('[') {
        v6.split(']').next().unwrap_or_default()
    } else {
        hote_port.split(':').next().unwrap_or_default()
    };
    match schema.to_ascii_lowercase().as_str() {
        "https" => Ok(url.to_string()),
        "http" if matches!(hote, "localhost" | "127.0.0.1" | "::1") => Ok(url.to_string()),
        "http" => refus("http:// n'est admis que vers cette machine (localhost)"),
        _ => refus("schéma non admis"),
    }
}

/// La réponse de `/v1/me/services`, adresses revalidées.
fn lire_annuaire(v: &Value) -> R<Vec<EntreeAnnuaire>> {
    let mut entrees: Vec<EntreeAnnuaire> = serde_json::from_value(v["services"].clone())
        .map_err(|e| ErreurCompte::Reponse(e.to_string()))?;
    for e in &mut entrees {
        e.url = valider_url(&e.url)
            .map_err(|raison| ErreurCompte::UrlRefusee(format!("{} : {raison}", e.service)))?;
    }
    Ok(entrees)
}

/// Le `jti` d'un JWT, lu sans vérification (c'est le nôtre, il sert à le révoquer).
fn jti(jwt: &str) -> Option<String> {
    let charge = jwt.split('.').nth(1)?;
    let octets = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(charge)
        .ok()?;
    let v: Value = serde_json::from_slice(&octets).ok()?;
    v["jti"].as_str().map(str::to_string)
}

/// Encodage minimal d'un paramètre de requête.
pub(crate) fn encoder(s: &str) -> String {
    let mut sortie = String::with_capacity(s.len());
    for o in s.bytes() {
        match o {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                sortie.push(o as char)
            }
            _ => sortie.push_str(&format!("%{o:02X}")),
        }
    }
    sortie
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoder_echappe_les_caracteres_reserves() {
        assert_eq!(encoder("a b&c=é"), "a%20b%26c%3D%C3%A9");
    }

    #[test]
    fn jti_est_lu_dans_la_charge() {
        let charge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(r#"{"jti":"j1"}"#);
        assert_eq!(jti(&format!("e.{charge}.s")).as_deref(), Some("j1"));
        assert_eq!(jti("pas-un-jwt"), None);
    }

    #[test]
    fn url_https_partout_http_seulement_en_local() {
        assert_eq!(
            valider_url_service("https://id.oneway.cloud/").unwrap(),
            "https://id.oneway.cloud"
        );
        for local in [
            "http://127.0.0.1:8787",
            "http://localhost:8787/",
            "http://[::1]:8787",
        ] {
            assert!(valider_url_service(local).is_ok(), "{local}");
        }
        for refusee in [
            "http://id.oneway.cloud",
            "http://192.168.1.10:8787",
            "http://127.0.0.1.nip.io",
            "ftp://127.0.0.1",
            "https://u:p@id.oneway.cloud",
            "https://id.oneway.cloud/?x=1",
            "id.oneway.cloud",
            "https://",
        ] {
            assert!(
                matches!(
                    valider_url_service(refusee),
                    Err(ErreurCompte::UrlRefusee(_))
                ),
                "{refusee}"
            );
        }
    }

    #[test]
    fn l_annuaire_recu_est_revalide() {
        let recu =
            |url: &str| json!({ "services": [{ "id": "llm", "url": url, "audience": "llm" }] });
        let bon = lire_annuaire(&recu("https://llm.exemple.fr/v1/")).unwrap();
        assert_eq!(bon[0].url, "https://llm.exemple.fr/v1");
        assert!(
            lire_annuaire(&json!({ "services": [] }))
                .unwrap()
                .is_empty()
        );
        for url in [
            "http://llm.exemple.fr",
            "https://u:secret@llm.exemple.fr",
            "https://llm.exemple.fr?k=1",
        ] {
            match lire_annuaire(&recu(url)) {
                Err(ErreurCompte::UrlRefusee(m)) => assert!(!m.contains("secret"), "{m}"),
                autre => panic!("{url} : {autre:?}"),
            }
        }
        assert!(matches!(
            lire_annuaire(&json!({})),
            Err(ErreurCompte::Reponse(_))
        ));
    }

    #[test]
    fn une_cle_hors_courbe_est_refusee() {
        // Le point y = 2 n'est pas sur la courbe Ed25519.
        let mut cle = [0u8; 32];
        cle[0] = 2;
        let r = ClientCompte::new(
            ConfigClient::new("http://127.0.0.1:1", cle, "x", Plateforme::Macos),
            Box::new(crate::SessionMemoire::new()),
        );
        assert!(matches!(r, Err(ErreurCompte::CleAppareil)));
    }
}
