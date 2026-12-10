//! # Le répertoire des serveurs MCP (`McpDirectory`)
//!
//! Un serveur MCP devient une **donnée versionnée** : un nom, un transport opaque, un statut
//! et, pour chaque outil, l'empreinte que la PERSONNE a confirmée. Le crate ne connaît ni
//! réseau ni stockage : [`McpDirectory`] est un port (l'hôte le tient sur son graphe),
//! [`MemDirectory`] son implémentation en mémoire.
//!
//! ## Fermé par défaut — les règles
//!
//! - **Rien n'est annoncé sans confirmation.** [`McpToolbox`](crate::McpToolbox) en mode
//!   répertoire n'annonce que les serveurs dont la version courante est
//!   [`ServerStatus::Active`], et de ceux-là, seulement les outils dont l'empreinte
//!   ([`tool_fingerprint`] : transport, serveur, outil, schéma canonique, description, effet)
//!   correspond ENCORE à une empreinte confirmée. Un serveur qui change sa description, son
//!   schéma, ou un hôte qui change le transport : l'outil disparaît jusqu'à reconfirmation.
//! - **Confirmer est une API Rust de l'hôte, jamais un outil.** [`McpDirectory::confirm`] est
//!   appelé par l'hôte, hors du modèle, après que la personne a vu la carte. Aucun outil de ce
//!   crate n'écrit le répertoire : la boîte MCP ne fait que lire. La porte `Permission` par nom
//!   ne suffit pas et ne sert pas à activer (décision 81feba8e).
//! - **Le transport est opaque.** [`TransportRef`] est une chaîne que seul l'hôte interprète
//!   (identifiant de son catalogue, URL https) ; le crate l'emploie dans l'empreinte et ne
//!   l'affiche jamais (son `Debug` est caviardé). [`McpLink::request`](crate::McpLink) ne
//!   reçoit que le NOM du serveur : l'hôte relit le transport ici, jamais dans un texte du
//!   modèle.
//! - **Un nom ne sert qu'une fois.** `^[a-z0-9]{2,24}$`, ni `tools`, ni `custom`, ni `mcp` ;
//!   un serveur retiré garde son nom pour toujours. Une collision REFUSE (pas de suffixe `_2`).
//! - **Append-only et borné.** Chaque changement ajoute une version ; au-delà de
//!   [`MAX_SERVER_VERSIONS`], la plus ancienne sort (comptée dans `dropped`). Le répertoire
//!   tient au plus [`MAX_SERVERS`] serveurs ; la liste des actifs se lit par pages.
//! - **Un statut inconnu est fermé.** Un enregistrement écrit par une version future
//!   (`dormant`…) se relit en [`ServerStatus::Unknown`] : jamais annoncé, jamais confirmé.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use this_agent::evidence::Effect;

/// Nombre de serveurs au-delà duquel [`McpDirectory::propose`] refuse.
pub const MAX_SERVERS: usize = 64;
/// Versions gardées par serveur ; au-delà, la plus ancienne sort (`dropped`).
pub const MAX_SERVER_VERSIONS: usize = 20;
/// Outils confirmables par version d'un serveur.
pub const MAX_TOOLS_PER_SERVER: usize = 64;
/// Taille d'une page de [`McpDirectory::active`].
pub const MAX_ACTIVE_PAGE: usize = 64;
/// Longueur maximale d'un transport (opaque).
pub const MAX_TRANSPORT_CHARS: usize = 2_048;

/// Le transport d'un serveur, **opaque** pour le crate : seul l'hôte l'interprète.
///
/// Il n'est jamais montré au modèle ni écrit dans un journal par ce crate : `Debug` n'en dit
/// que la longueur.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TransportRef(String);

impl TransportRef {
    pub fn new(descriptor: impl Into<String>) -> Self {
        Self(descriptor.into())
    }
    /// Le descripteur, pour l'HÔTE (son `McpLink`), jamais pour un texte destiné au modèle.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for TransportRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TransportRef(<{} caractères>)", self.0.chars().count())
    }
}

/// L'état d'une version d'un serveur. Seul `Active` est annoncé.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServerStatus {
    /// Proposé (par le modèle ou l'hôte) : ni contacté par la boîte, ni annoncé.
    Proposed,
    /// Une demande de confirmation attend la personne, liée à des empreintes (`pending`).
    PendingConfirmation,
    /// Confirmé par la personne : ses outils confirmés, d'empreinte inchangée, sont annoncés.
    Active,
    /// Coupé (suspect, en panne) : rien n'est annoncé ni appelé ; une reconfirmation le relève.
    Quarantined,
    /// Retiré, définitivement : le nom reste pris.
    Retired,
    /// Un statut que cette version du crate ne connaît pas (écrit par une version future) :
    /// fermé — jamais annoncé, jamais confirmé.
    #[serde(other)]
    Unknown,
}

impl ServerStatus {
    pub fn key(&self) -> &'static str {
        match self {
            Self::Proposed => "proposed",
            Self::PendingConfirmation => "pending_confirmation",
            Self::Active => "active",
            Self::Quarantined => "quarantined",
            Self::Retired => "retired",
            Self::Unknown => "unknown",
        }
    }
}

/// Un outil et l'empreinte qu'on demande à confirmer, ou qui a été confirmée.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolClaim {
    /// Le nom de l'outil chez le serveur (`^[A-Za-z0-9_-]{1,38}$`).
    pub tool: String,
    /// L'effet que l'HÔTE (la personne) reconnaît à l'outil — jamais celui que dit le serveur.
    pub effect: Effect,
    /// [`tool_fingerprint`] : 64 hexadécimaux minuscules.
    pub fingerprint: String,
}

/// Une version d'un serveur. Jamais modifiée une fois écrite : on en ajoute une autre.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerVersion {
    /// Strictement croissante, à partir de 1.
    pub version: u32,
    pub status: ServerStatus,
    pub transport: TransportRef,
    /// Les empreintes en attente de la personne (`PendingConfirmation`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<ToolClaim>,
    /// Les empreintes confirmées par la personne.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub confirmed: Vec<ToolClaim>,
    /// Le motif (quarantaine, retrait), composé par l'hôte.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Un serveur et son historique.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerRecord {
    pub name: String,
    /// Du plus ancien au plus récent ; la dernière est la courante. Jamais vide.
    pub versions: Vec<ServerVersion>,
    /// Versions anciennes sorties du plafond [`MAX_SERVER_VERSIONS`].
    #[serde(default)]
    pub dropped: u32,
}

impl ServerRecord {
    /// La version courante. Un enregistrement sans version (stockage corrompu) n'a pas de
    /// courante : voir [`ServerRecord::try_current`].
    ///
    /// # Panics
    /// Si `versions` est vide — contrat violé par le stockage.
    pub fn current(&self) -> &ServerVersion {
        self.try_current()
            .expect("un ServerRecord a au moins une version")
    }

    pub fn try_current(&self) -> Option<&ServerVersion> {
        self.versions.last()
    }

    /// Ajoute une version (numéro suivant) et applique le plafond. Rend le numéro.
    fn append(&mut self, mut next: ServerVersion) -> u32 {
        let n = self
            .try_current()
            .map_or(1, |c| c.version.saturating_add(1));
        next.version = n;
        self.versions.push(next);
        while self.versions.len() > MAX_SERVER_VERSIONS {
            self.versions.remove(0);
            self.dropped = self.dropped.saturating_add(1);
        }
        n
    }
}

/// Pourquoi une opération du répertoire est refusée. Rien n'a changé.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DirectoryError {
    InvalidName(String),
    InvalidTransport,
    /// Le nom est déjà pris (même retiré : un nom ne sert qu'une fois).
    Collision(String),
    Unknown(String),
    /// La version vue n'est plus la courante : relire avant de confirmer.
    Stale {
        name: String,
        expected: u32,
        current: u32,
    },
    Retired(String),
    /// Le statut courant n'admet pas l'opération.
    Forbidden {
        name: String,
        status: ServerStatus,
    },
    /// L'empreinte confirmée n'est pas celle qui a été demandée.
    Mismatch(String),
    InvalidFingerprint(String),
    InvalidClaims(String),
    Full {
        capacity: usize,
    },
    Storage(String),
}

impl fmt::Display for DirectoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName(n) => write!(
                f,
                "nom de serveur invalide « {} » : ^[a-z0-9]{{2,24}}$, ni tools, ni custom, ni mcp",
                n.chars().take(32).collect::<String>()
            ),
            Self::InvalidTransport => write!(
                f,
                "transport invalide (vide, ou plus de {MAX_TRANSPORT_CHARS} caractères)"
            ),
            Self::Collision(n) => write!(f, "le nom « {n} » est déjà pris, pour toujours"),
            Self::Unknown(n) => write!(f, "aucun serveur « {n} » dans le répertoire"),
            Self::Stale {
                name,
                expected,
                current,
            } => write!(
                f,
                "« {name} » est en v{current}, pas v{expected} : relis-le avant de confirmer"
            ),
            Self::Retired(n) => write!(f, "« {n} » est retiré"),
            Self::Forbidden { name, status } => {
                write!(f, "« {name} » est {} : opération refusée", status.key())
            }
            Self::Mismatch(t) => write!(
                f,
                "l'empreinte de « {t} » n'est pas celle qui a été demandée"
            ),
            Self::InvalidFingerprint(t) => {
                write!(f, "empreinte invalide pour « {t} » (64 hexadécimaux)")
            }
            Self::InvalidClaims(why) => write!(f, "liste d'outils invalide : {why}"),
            Self::Full { capacity } => write!(f, "répertoire plein ({capacity} serveurs)"),
            Self::Storage(why) => write!(f, "rien n'a changé : le stockage a échoué ({why})"),
        }
    }
}

impl std::error::Error for DirectoryError {}

/// Vérifie un nom de serveur : `^[a-z0-9]{2,24}$`, ni `tools`, ni `custom`, ni `mcp`.
///
/// L'alphabet exclut `_` : `serveur__outil` se lit donc sans ambiguïté, et aucun nom de
/// serveur ne tombe sous un préfixe réservé (`mcp_`, `tools_`, `custom_`).
pub fn validate_server_name(name: &str) -> Result<(), DirectoryError> {
    let len = name.len();
    let ok = (2..=24).contains(&len)
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && !matches!(name, "tools" | "custom" | "mcp");
    if ok {
        Ok(())
    } else {
        Err(DirectoryError::InvalidName(name.to_string()))
    }
}

/// Vrai si `tool` est un nom d'outil admis en mode répertoire : `^[A-Za-z0-9_-]{1,38}$`.
/// `serveur__outil` tient alors dans les 64 caractères des moteurs, sans nettoyage ni
/// troncature — donc sans collision fabriquée.
pub(crate) fn valid_tool_name(tool: &str) -> bool {
    (1..=38).contains(&tool.len())
        && tool
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn valid_fingerprint(fp: &str) -> bool {
    fp.len() == 64 && fp.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// L'empreinte d'un outil : `sha256` de (transport, serveur, outil, schéma canonique,
/// description, effet), champs préfixés par leur longueur. 64 hexadécimaux minuscules.
///
/// Le schéma et la description sont ceux que le serveur a RENDUS (bruts) : le moindre
/// changement côté serveur exige une reconfirmation. Le schéma est canonique (clés triées) :
/// l'ordre de sérialisation n'y change rien.
pub fn tool_fingerprint(
    transport: &TransportRef,
    server: &str,
    tool: &str,
    schema: &Value,
    description: &str,
    effect: Effect,
) -> String {
    let mut canon = String::new();
    canonical(schema, 0, &mut canon);
    let effect = serde_json::to_string(&effect).unwrap_or_default();
    let mut h = Sha256::new();
    h.update(b"this-mcp-fingerprint/1");
    for field in [
        transport.as_str(),
        server,
        tool,
        canon.as_str(),
        description,
        effect.as_str(),
    ] {
        h.update((field.len() as u64).to_le_bytes());
        h.update(field.as_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// JSON canonique : clés triées, sans espace. Au-delà de 128 niveaux, un marqueur fixe
/// (un tel schéma est refusé avant toute annonce ; la récursion reste bornée).
fn canonical(v: &Value, depth: usize, out: &mut String) {
    if depth > 128 {
        out.push_str("\"<trop-profond>\"");
        return;
    }
    match v {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(k.clone()).to_string());
                out.push(':');
                canonical(&map[k], depth + 1, out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(item, depth + 1, out);
            }
            out.push(']');
        }
        scalar => out.push_str(&scalar.to_string()),
    }
}

fn validate_claims(claims: &[ToolClaim]) -> Result<(), DirectoryError> {
    if claims.is_empty() {
        return Err(DirectoryError::InvalidClaims("aucun outil".into()));
    }
    if claims.len() > MAX_TOOLS_PER_SERVER {
        return Err(DirectoryError::InvalidClaims(format!(
            "plus de {MAX_TOOLS_PER_SERVER} outils"
        )));
    }
    let mut seen = std::collections::HashSet::new();
    for c in claims {
        if !valid_tool_name(&c.tool) {
            return Err(DirectoryError::InvalidClaims(
                "nom d'outil hors de ^[A-Za-z0-9_-]{1,38}$".into(),
            ));
        }
        if !seen.insert(c.tool.as_str()) {
            return Err(DirectoryError::InvalidClaims(format!(
                "« {} » apparaît deux fois",
                c.tool
            )));
        }
        if !valid_fingerprint(&c.fingerprint) {
            return Err(DirectoryError::InvalidFingerprint(c.tool.clone()));
        }
    }
    Ok(())
}

fn bounded_reason(reason: &str) -> String {
    reason.chars().take(200).collect()
}

/// Le répertoire des serveurs MCP : le stockage (`get`, `put`, `len`, `active`) que l'hôte
/// implémente, et les règles (`propose`, `request_confirmation`, `confirm`, `quarantine`,
/// `retire`), fournies, qui n'écrivent que par `put`, une fois, atomiquement.
///
/// **Ces méthodes sont l'API de l'HÔTE.** Aucune n'est exposée au modèle par ce crate ;
/// [`confirm`](McpDirectory::confirm) en particulier ne s'appelle qu'après que la personne a
/// vu l'empreinte, hors du modèle. Une implémentation ne surcharge pas les règles.
///
/// **Échelle.** Rien ne rend « tous les serveurs » : `active` est paginé et borné.
#[async_trait(?Send)]
pub trait McpDirectory {
    /// L'enregistrement d'un serveur (toutes ses versions gardées), ou `None`. Une lecture
    /// qui échoue n'est pas une absence.
    async fn get(&self, name: &str) -> Result<Option<ServerRecord>, String>;

    /// Crée ou remplace un enregistrement, atomiquement : `Err` ⇒ rien n'a changé.
    async fn put(&self, record: &ServerRecord) -> Result<(), String>;

    /// Nombre de serveurs, retirés compris.
    async fn len(&self) -> Result<usize, String>;

    async fn is_empty(&self) -> Result<bool, String> {
        Ok(self.len().await? == 0)
    }

    /// Nombre de serveurs au-delà duquel `propose` refuse.
    fn capacity(&self) -> usize {
        MAX_SERVERS
    }

    /// Au plus `n` (borné à [`MAX_ACTIVE_PAGE`]) noms de serveurs dont la version courante est
    /// `Active`, strictement après `after`, par ordre de nom.
    async fn active(&self, after: Option<&str>, n: usize) -> Result<Vec<String>, String>;

    /// Propose un serveur neuf : version 1, [`ServerStatus::Proposed`]. Un nom déjà pris —
    /// même retiré — est refusé.
    async fn propose(
        &self,
        name: &str,
        transport: TransportRef,
    ) -> Result<ServerRecord, DirectoryError> {
        validate_server_name(name)?;
        if transport.as_str().is_empty() || transport.as_str().chars().count() > MAX_TRANSPORT_CHARS
        {
            return Err(DirectoryError::InvalidTransport);
        }
        if self
            .get(name)
            .await
            .map_err(DirectoryError::Storage)?
            .is_some()
        {
            return Err(DirectoryError::Collision(name.to_string()));
        }
        let capacity = self.capacity();
        if self.len().await.map_err(DirectoryError::Storage)? >= capacity {
            return Err(DirectoryError::Full { capacity });
        }
        let mut record = ServerRecord {
            name: name.to_string(),
            versions: Vec::new(),
            dropped: 0,
        };
        record.append(ServerVersion {
            version: 0,
            status: ServerStatus::Proposed,
            transport,
            pending: Vec::new(),
            confirmed: Vec::new(),
            reason: None,
        });
        self.put(&record).await.map_err(DirectoryError::Storage)?;
        Ok(record)
    }

    /// Change le transport d'un serveur : nouvelle version `Proposed`, sans aucune
    /// confirmation — un autre endpoint est un autre serveur pour la personne.
    async fn revise(&self, name: &str, transport: TransportRef) -> Result<u32, DirectoryError> {
        if transport.as_str().is_empty() || transport.as_str().chars().count() > MAX_TRANSPORT_CHARS
        {
            return Err(DirectoryError::InvalidTransport);
        }
        let mut record = load(self, name).await?;
        open_status(&record)?;
        let v = record.append(ServerVersion {
            version: 0,
            status: ServerStatus::Proposed,
            transport,
            pending: Vec::new(),
            confirmed: Vec::new(),
            reason: None,
        });
        self.put(&record).await.map_err(DirectoryError::Storage)?;
        Ok(v)
    }

    /// Demande la confirmation de ces empreintes, vues sur la version `version`. Nouvelle
    /// version `PendingConfirmation` : le serveur n'est plus annoncé tant que la personne n'a
    /// pas confirmé. Rend le numéro de la nouvelle version.
    async fn request_confirmation(
        &self,
        name: &str,
        version: u32,
        claims: Vec<ToolClaim>,
    ) -> Result<u32, DirectoryError> {
        let mut record = load(self, name).await?;
        let current = open_status(&record)?.clone();
        check_version(name, &current, version)?;
        validate_claims(&claims)?;
        let v = record.append(ServerVersion {
            version: 0,
            status: ServerStatus::PendingConfirmation,
            transport: current.transport,
            pending: claims,
            confirmed: Vec::new(),
            reason: None,
        });
        self.put(&record).await.map_err(DirectoryError::Storage)?;
        Ok(v)
    }

    /// La PERSONNE confirme ces empreintes, vues sur la version `version`. API de l'hôte,
    /// appelée hors du modèle. Si une demande est en attente, chaque empreinte confirmée doit
    /// être exactement l'une des empreintes demandées. Nouvelle version `Active` ; rend son
    /// numéro.
    async fn confirm(
        &self,
        name: &str,
        version: u32,
        claims: Vec<ToolClaim>,
    ) -> Result<u32, DirectoryError> {
        let mut record = load(self, name).await?;
        let current = open_status(&record)?.clone();
        check_version(name, &current, version)?;
        validate_claims(&claims)?;
        if current.status == ServerStatus::PendingConfirmation {
            for c in &claims {
                if !current.pending.contains(c) {
                    return Err(DirectoryError::Mismatch(c.tool.clone()));
                }
            }
        }
        let v = record.append(ServerVersion {
            version: 0,
            status: ServerStatus::Active,
            transport: current.transport,
            pending: Vec::new(),
            confirmed: claims,
            reason: None,
        });
        self.put(&record).await.map_err(DirectoryError::Storage)?;
        Ok(v)
    }

    /// Coupe le serveur : plus rien n'est annoncé ni appelé (même un outil déjà annoncé :
    /// l'appel relit le répertoire). Une reconfirmation le relève. Rend le numéro.
    async fn quarantine(&self, name: &str, reason: &str) -> Result<u32, DirectoryError> {
        let mut record = load(self, name).await?;
        let current = open_status(&record)?.clone();
        let v = record.append(ServerVersion {
            version: 0,
            status: ServerStatus::Quarantined,
            transport: current.transport,
            pending: Vec::new(),
            confirmed: current.confirmed,
            reason: Some(bounded_reason(reason)),
        });
        self.put(&record).await.map_err(DirectoryError::Storage)?;
        Ok(v)
    }

    /// Retire le serveur, définitivement ; le nom reste pris. Rend le numéro.
    async fn retire(&self, name: &str, reason: &str) -> Result<u32, DirectoryError> {
        let mut record = load(self, name).await?;
        let current = record
            .try_current()
            .ok_or_else(|| DirectoryError::Storage("enregistrement sans version".into()))?
            .clone();
        if current.status == ServerStatus::Retired {
            return Err(DirectoryError::Retired(name.to_string()));
        }
        let v = record.append(ServerVersion {
            version: 0,
            status: ServerStatus::Retired,
            transport: current.transport,
            pending: Vec::new(),
            confirmed: Vec::new(),
            reason: Some(bounded_reason(reason)),
        });
        self.put(&record).await.map_err(DirectoryError::Storage)?;
        Ok(v)
    }
}

async fn load<D: McpDirectory + ?Sized>(
    dir: &D,
    name: &str,
) -> Result<ServerRecord, DirectoryError> {
    dir.get(name)
        .await
        .map_err(DirectoryError::Storage)?
        .ok_or_else(|| DirectoryError::Unknown(name.to_string()))
}

/// La version courante, si elle admet encore un changement (ni retirée, ni inconnue).
fn open_status(record: &ServerRecord) -> Result<&ServerVersion, DirectoryError> {
    let current = record
        .try_current()
        .ok_or_else(|| DirectoryError::Storage("enregistrement sans version".into()))?;
    match current.status {
        ServerStatus::Retired => Err(DirectoryError::Retired(record.name.clone())),
        ServerStatus::Unknown => Err(DirectoryError::Forbidden {
            name: record.name.clone(),
            status: ServerStatus::Unknown,
        }),
        _ => Ok(current),
    }
}

fn check_version(name: &str, current: &ServerVersion, seen: u32) -> Result<(), DirectoryError> {
    if current.version == seen {
        Ok(())
    } else {
        Err(DirectoryError::Stale {
            name: name.to_string(),
            expected: seen,
            current: current.version,
        })
    }
}

/// Le répertoire en mémoire, pour les tests et les petits hôtes.
pub struct MemDirectory {
    servers: RefCell<BTreeMap<String, ServerRecord>>,
    capacity: usize,
}

impl Default for MemDirectory {
    fn default() -> Self {
        Self {
            servers: RefCell::new(BTreeMap::new()),
            capacity: MAX_SERVERS,
        }
    }
}

impl MemDirectory {
    /// Un répertoire qui refuse `propose` au-delà de `capacity` serveurs.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            capacity,
            ..Self::default()
        }
    }
}

#[async_trait(?Send)]
impl McpDirectory for MemDirectory {
    async fn get(&self, name: &str) -> Result<Option<ServerRecord>, String> {
        Ok(self.servers.borrow().get(name).cloned())
    }

    async fn put(&self, record: &ServerRecord) -> Result<(), String> {
        if record.versions.is_empty() {
            return Err("un enregistrement a au moins une version".into());
        }
        self.servers
            .borrow_mut()
            .insert(record.name.clone(), record.clone());
        Ok(())
    }

    async fn len(&self) -> Result<usize, String> {
        Ok(self.servers.borrow().len())
    }

    fn capacity(&self) -> usize {
        self.capacity
    }

    async fn active(&self, after: Option<&str>, n: usize) -> Result<Vec<String>, String> {
        use std::ops::Bound;
        let servers = self.servers.borrow();
        let lower = match after {
            Some(a) => Bound::Excluded(a.to_string()),
            None => Bound::Unbounded,
        };
        Ok(servers
            .range((lower, Bound::Unbounded))
            .filter(|(_, r)| {
                r.try_current()
                    .is_some_and(|c| c.status == ServerStatus::Active)
            })
            .take(n.min(MAX_ACTIVE_PAGE))
            .map(|(name, _)| name.clone())
            .collect())
    }
}

// ------------------------------------------------------------------ schémas distants

/// Profondeur maximale d'un schéma distant (niveaux JSON).
pub const MAX_SCHEMA_DEPTH: usize = 24;
/// Taille maximale d'un schéma distant, sérialisé.
pub const MAX_SCHEMA_BYTES: usize = 32 * 1024;
/// Longueur maximale d'une description distante acceptée (au-delà : outil refusé).
pub const MAX_REMOTE_DESCRIPTION_CHARS: usize = 8 * 1024;
/// Longueur d'une description de propriété, une fois nettoyée.
pub const PROPERTY_DESCRIPTION_CHARS: usize = 200;

/// Les mots-clés JSON Schema gardés ; tout autre (`x-*`, `$ref`, extensions) est retiré.
const KEYWORDS: &[&str] = &[
    "type",
    "properties",
    "required",
    "items",
    "additionalProperties",
    "anyOf",
    "oneOf",
    "allOf",
    "enum",
    "const",
    "default",
    "description",
    "title",
    "format",
    "pattern",
    "minimum",
    "maximum",
    "exclusiveMinimum",
    "exclusiveMaximum",
    "multipleOf",
    "minLength",
    "maxLength",
    "minItems",
    "maxItems",
    "uniqueItems",
    "minProperties",
    "maxProperties",
    "nullable",
];

fn depth_of(v: &Value) -> usize {
    // Itératif : un schéma hostile ne fait pas déborder la pile.
    let mut max = 0;
    let mut stack = vec![(v, 1usize)];
    while let Some((v, d)) = stack.pop() {
        max = max.max(d);
        if d > MAX_SCHEMA_DEPTH {
            return d;
        }
        match v {
            Value::Object(m) => stack.extend(m.values().map(|c| (c, d + 1))),
            Value::Array(a) => stack.extend(a.iter().map(|c| (c, d + 1))),
            _ => {}
        }
    }
    max
}

fn valid_property_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

/// Nettoie et borne un schéma distant : `Err(motif)` (composé par le crate) s'il est trop
/// gros, trop profond ou porte un nom de propriété hors alphabet ; sinon le schéma réduit aux
/// mots-clés connus, chaque texte (`description`, `title`, chaînes d'`enum`…) assaini et borné
/// avec le nonce `nonce` du conteneur de l'outil.
pub(crate) fn clean_schema(schema: &Value, nonce: &str) -> Result<Value, &'static str> {
    if serde_json::to_string(schema).map_or(usize::MAX, |s| s.len()) > MAX_SCHEMA_BYTES {
        return Err("schéma trop volumineux");
    }
    if depth_of(schema) > MAX_SCHEMA_DEPTH {
        return Err("schéma trop profond");
    }
    let mut cleaned = clean_node(schema, nonce)?;
    // Un moteur attend un objet typé à la racine.
    if let Value::Object(map) = &mut cleaned {
        map.entry("type")
            .or_insert_with(|| Value::String("object".into()));
    }
    Ok(cleaned)
}

fn text(s: &str, nonce: &str, max: usize) -> Value {
    Value::String(this_agent::untrusted::sanitize(s, nonce, max))
}

fn clean_node(v: &Value, nonce: &str) -> Result<Value, &'static str> {
    let Value::Object(map) = v else {
        // `true`/`false` sont des schémas ; le reste n'en est pas.
        return Ok(match v {
            Value::Bool(_) => v.clone(),
            _ => serde_json::json!({}),
        });
    };
    let mut out = serde_json::Map::new();
    for (k, val) in map {
        if !KEYWORDS.contains(&k.as_str()) {
            continue;
        }
        let kept = match (k.as_str(), val) {
            ("properties", Value::Object(props)) => {
                let mut p = serde_json::Map::new();
                for (name, sub) in props {
                    if !valid_property_name(name) {
                        return Err("nom de propriété hors alphabet");
                    }
                    p.insert(name.clone(), clean_node(sub, nonce)?);
                }
                Some(Value::Object(p))
            }
            ("items" | "additionalProperties", sub) => Some(clean_node(sub, nonce)?),
            ("anyOf" | "oneOf" | "allOf", Value::Array(subs)) => Some(Value::Array(
                subs.iter()
                    .take(32)
                    .map(|s| clean_node(s, nonce))
                    .collect::<Result<_, _>>()?,
            )),
            ("required", Value::Array(names)) => Some(Value::Array(
                names
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|n| valid_property_name(n))
                    .map(|n| Value::String(n.to_string()))
                    .collect(),
            )),
            ("description", Value::String(s)) => Some(text(s, nonce, PROPERTY_DESCRIPTION_CHARS)),
            ("title", Value::String(s)) => Some(text(s, nonce, 64)),
            ("type", Value::String(_)) => Some(val.clone()),
            ("type", Value::Array(ts)) if ts.iter().all(Value::is_string) => Some(val.clone()),
            ("format" | "pattern", Value::String(s)) => {
                (s.chars().count() <= 200 && !s.chars().any(char::is_control)).then(|| val.clone())
            }
            ("enum", Value::Array(items)) => Some(Value::Array(
                items
                    .iter()
                    .take(64)
                    .filter_map(|i| scalar(i, nonce))
                    .collect(),
            )),
            ("const" | "default", i) => scalar(i, nonce),
            (_, Value::Number(_) | Value::Bool(_)) => Some(val.clone()),
            _ => None,
        };
        if let Some(kept) = kept {
            out.insert(k.clone(), kept);
        }
    }
    Ok(Value::Object(out))
}

fn scalar(v: &Value, nonce: &str) -> Option<Value> {
    match v {
        Value::String(s) => Some(text(s, nonce, PROPERTY_DESCRIPTION_CHARS)),
        Value::Number(_) | Value::Bool(_) | Value::Null => Some(v.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn la_profondeur_se_mesure_sans_recursion() {
        assert_eq!(depth_of(&json!(1)), 1);
        assert_eq!(depth_of(&json!({"a": {"b": 1}})), 3);
    }

    #[test]
    fn un_schema_non_objet_devient_un_objet_vide_type() {
        assert_eq!(
            clean_schema(&json!("x"), &"0".repeat(32)).unwrap(),
            json!({"type":"object"})
        );
    }
}
