//! # Client MCP fédéré, sans réseau
//!
//! Un serveur MCP est une **source d'outils**, pas un outil. Ce module parle
//! JSON-RPC 2.0 (`initialize`, `tools/list`, `tools/call`) à travers un port
//! ([`McpLink`]) que l'hôte implémente (`fetch` en wasm, `reqwest` en natif) :
//! le crate n'ouvre aucune connexion.
//!
//! Quatre règles, toutes fermées par défaut :
//! - l'outil exposé s'appelle `serveur__outil`, jamais le nom nu, et ce nom est
//!   toujours dans l'alphabet qu'un moteur accepte (voir [`exposed_name`]) ;
//! - la description distante et toute réponse sont des **données non fiables** :
//!   elles n'atteignent le modèle qu'enfermées (`this_agent::untrusted`) ;
//! - l'**effet** est déclaré par l'hôte ([`McpServer::allow`]), pas par le serveur :
//!   un outil non déclaré n'est pas annoncé et son appel est refusé sans toucher le lien ;
//! - un serveur qui tombe devient un `Outcome::failed`, jamais une panique, et ne
//!   prive pas les autres.
//!
//! **Mode répertoire** ([`McpToolbox::with_directory`], opt-in) : en plus des serveurs
//! statiques, la boîte annonce les serveurs d'un [`McpDirectory`] — seulement les `Active`,
//! et d'eux seulement les outils dont l'empreinte confirmée par la personne correspond encore
//! (voir [`crate::mcp_directory`]). Dans ce mode, le schéma distant est nettoyé et borné, la
//! description bornée AVANT d'être enfermée, et aucune cause d'erreur ne recopie le texte du
//! serveur. Sans répertoire, rien ne change.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use async_trait::async_trait;
use serde_json::{Value, json};
use this_agent::evidence::{Declaration, Effect};
use this_agent::untrusted;

use crate::event::Outcome;
use crate::mcp_directory::{
    MAX_REMOTE_DESCRIPTION_CHARS, MAX_SERVERS, McpDirectory, ServerStatus, ToolClaim, TransportRef,
    clean_schema, tool_fingerprint, valid_tool_name, validate_server_name,
};
use crate::ports::{Cancel, Toolbox};
use crate::wire::{Failure, ToolCall, ToolSpec};

/// Le transport d'un serveur MCP, fourni par l'hôte.
#[async_trait(?Send)]
pub trait McpLink {
    /// Envoie une requête JSON-RPC au serveur nommé et rend sa réponse
    /// (l'objet JSON-RPC entier, `result` ou `error`).
    async fn request(&self, server: &str, payload: Value) -> Result<Value, Failure>;
}

/// Un serveur et ce que l'hôte en autorise : la liste blanche, avec l'effet de chaque outil.
#[derive(Clone, Debug)]
pub struct McpServer {
    name: String,
    allowed: HashMap<String, Effect>,
}

impl McpServer {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            allowed: HashMap::new(),
        }
    }
    /// Autorise l'outil `tool` du serveur, avec l'effet que **l'hôte** lui reconnaît.
    pub fn allow(mut self, tool: impl Into<String>, effect: Effect) -> Self {
        self.allowed.insert(tool.into(), effect);
        self
    }
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// Les outils de plusieurs serveurs MCP, exposés comme un [`Toolbox`].
pub struct McpToolbox {
    link: Rc<dyn McpLink>,
    servers: Vec<McpServer>,
    /// Outils découverts ET déclarés : `serveur/outil` → (description brute, schéma).
    found: RefCell<Vec<Found>>,
    next_id: Cell<u64>,
    /// Le répertoire, en mode répertoire seulement : la boîte n'y fait que LIRE.
    directory: Option<Rc<dyn McpDirectory>>,
}

/// Ce qu'un outil du répertoire garde de sa découverte, pour revérifier à chaque appel.
#[derive(Clone)]
struct Origin {
    /// L'empreinte confirmée qui a permis l'annonce.
    fingerprint: String,
    /// Le schéma tel que le serveur l'a rendu (l'empreinte porte sur lui).
    raw_schema: Value,
}

/// Une description d'outil du répertoire est bornée à ce nombre de caractères AVANT d'être
/// enfermée : c'est le corps qui est coupé, jamais la balise.
pub const DIRECTORY_DESCRIPTION_CHARS: usize = 1_024;
/// Le message d'erreur d'un serveur du répertoire, borné avant d'être enfermé pour le modèle.
pub const DIRECTORY_ERROR_CHARS: usize = 1_000;

#[derive(Clone)]
struct Found {
    server: String,
    tool: String,
    /// Le nom tel qu'il part chez le moteur, dans l'alphabet admis — voir [`exposed_name`].
    /// Stocké, et non recalculé : deux outils distincts peuvent se rejoindre après nettoyage,
    /// et c'est ce nom-là qui doit désigner UN outil (voir `refresh`).
    exposed: String,
    effect: Effect,
    description: String,
    schema: Value,
    /// `Some` pour un outil venu du répertoire.
    origin: Option<Origin>,
}

/// Un outil tel qu'un serveur du répertoire le rend, pour la carte de confirmation de l'hôte.
#[derive(Clone, Debug)]
pub struct ProbedTool {
    pub tool: String,
    /// La description BRUTE du serveur : donnée non fiable, à n'afficher qu'enfermée.
    pub description: String,
    /// Le schéma BRUT du serveur.
    pub schema: Value,
    /// `Err(motif)` si le schéma serait refusé à l'annonce (trop gros, trop profond…).
    pub cleaned: Result<Value, String>,
    server: String,
    transport: TransportRef,
}

impl ProbedTool {
    /// L'empreinte à faire confirmer, avec l'effet que la PERSONNE reconnaît à l'outil.
    pub fn claim(&self, effect: Effect) -> ToolClaim {
        ToolClaim {
            tool: self.tool.clone(),
            effect,
            fingerprint: tool_fingerprint(
                &self.transport,
                &self.server,
                &self.tool,
                &self.schema,
                &self.description,
                effect,
            ),
        }
    }
}

impl McpToolbox {
    pub fn new(link: Rc<dyn McpLink>, servers: Vec<McpServer>) -> Self {
        Self {
            link,
            servers,
            found: RefCell::new(Vec::new()),
            next_id: Cell::new(1),
            directory: None,
        }
    }

    /// Mode répertoire (opt-in) : `refresh` annonce AUSSI les outils confirmés des serveurs
    /// actifs de `directory`. La boîte ne fait que lire le répertoire ; confirmer reste une
    /// API de l'hôte ([`McpDirectory::confirm`]). Un serveur du répertoire qui porte le nom
    /// d'un serveur statique est refusé.
    pub fn with_directory(mut self, directory: Rc<dyn McpDirectory>) -> Self {
        self.directory = Some(directory);
        self
    }

    fn rpc(&self, method: &str, params: Value) -> Value {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
    }

    /// Interroge chaque serveur (`initialize` puis `tools/list`) et retient les
    /// outils **déclarés**. Un serveur en échec n'empêche pas les autres ; ses
    /// échecs sont rendus, avec son nom.
    pub async fn refresh(&self) -> Vec<(String, Failure)> {
        let mut found = Vec::new();
        let mut errors = Vec::new();
        for server in &self.servers {
            match self.discover(server).await {
                Ok(list) => found.extend(list),
                Err(failure) => errors.push((server.name.clone(), failure)),
            }
        }
        // Deux outils DISTINCTS peuvent se rejoindre une fois nettoyés (`a/b` et `a_b`). Le
        // nom est ce que le modèle appelle et ce que `lookup` reconnaît : il doit désigner un
        // seul outil. On désambiguïse dans l'ordre de découverte, qui est stable, plutôt que
        // de laisser deux outils se confondre en silence.
        let mut pris = std::collections::HashSet::new();
        for outil in &mut found {
            let base = outil.exposed.clone();
            let mut rang = 1;
            while !pris.insert(outil.exposed.clone()) {
                rang += 1;
                outil.exposed = borner(format!("{base}_{rang}"));
            }
        }
        if let Some(directory) = &self.directory {
            let (list, errs) = self.discover_directory(directory.as_ref(), &pris).await;
            found.extend(list);
            errors.extend(errs);
        }
        *self.found.borrow_mut() = found;
        errors
    }

    /// Les serveurs actifs du répertoire, page par page (au plus [`MAX_SERVERS`]). Toute
    /// cause rendue est composée ici : jamais le texte d'un serveur.
    async fn discover_directory(
        &self,
        directory: &dyn McpDirectory,
        taken: &std::collections::HashSet<String>,
    ) -> (Vec<Found>, Vec<(String, Failure)>) {
        let mut found = Vec::new();
        let mut errors = Vec::new();
        let mut after: Option<String> = None;
        let mut seen = 0usize;
        'pages: loop {
            let page = match directory.active(after.as_deref(), 16).await {
                Ok(p) => p,
                Err(_) => {
                    errors.push((
                        "mcp-directory".into(),
                        directory_failure("lecture impossible"),
                    ));
                    break;
                }
            };
            if page.is_empty() {
                break;
            }
            for name in page {
                // Un répertoire qui rend une page non croissante bouclerait : on s'arrête.
                if after.as_deref().is_some_and(|a| name.as_str() <= a) {
                    break 'pages;
                }
                after = Some(name.clone());
                seen += 1;
                if seen > MAX_SERVERS {
                    break 'pages;
                }
                if validate_server_name(&name).is_err() {
                    errors.push((
                        "mcp-directory".into(),
                        directory_failure("nom de serveur invalide ignoré"),
                    ));
                    continue;
                }
                if self.servers.iter().any(|s| s.name == name) {
                    errors.push((
                        name.clone(),
                        directory_failure("collision avec un serveur statique : refusé"),
                    ));
                    continue;
                }
                match self.discover_listed(directory, &name, taken).await {
                    Ok((list, errs)) => {
                        found.extend(list);
                        errors.extend(errs.into_iter().map(|e| (name.clone(), e)));
                    }
                    Err(f) => errors.push((name.clone(), f)),
                }
            }
        }
        (found, errors)
    }

    /// `initialize` puis `tools/list` d'un serveur, causes composées par le crate.
    async fn list_remote(&self, name: &str) -> Result<Vec<Value>, Failure> {
        let init = self.rpc(
            "initialize",
            json!({"protocolVersion": "2025-03-26", "capabilities": {},
                   "clientInfo": {"name": "this-harness", "version": env!("CARGO_PKG_VERSION")}}),
        );
        let response = self
            .link
            .request(name, init)
            .await
            .map_err(|f| remote_failure(name, "initialize", &f))?;
        result_composed(name, "initialize", response)?;
        let list = self.rpc("tools/list", json!({}));
        let response = self
            .link
            .request(name, list)
            .await
            .map_err(|f| remote_failure(name, "tools/list", &f))?;
        let result = result_composed(name, "tools/list", response)?;
        result
            .get("tools")
            .and_then(Value::as_array)
            .cloned()
            .ok_or_else(|| {
                Failure::new(
                    crate::wire::Code::Unreadable,
                    format!("serveur MCP « {name} » : tools/list sans tableau `tools`"),
                )
            })
    }

    /// Un serveur actif : ses outils confirmés dont l'empreinte correspond encore.
    async fn discover_listed(
        &self,
        directory: &dyn McpDirectory,
        name: &str,
        taken: &std::collections::HashSet<String>,
    ) -> Result<(Vec<Found>, Vec<Failure>), Failure> {
        let record = directory
            .get(name)
            .await
            .map_err(|_| directory_failure("lecture impossible"))?
            .ok_or_else(|| directory_failure("serveur absent"))?;
        let Some(current) = record.try_current() else {
            return Err(directory_failure("enregistrement sans version"));
        };
        // Fermé : seul `Active` avec au moins une confirmation contacte le serveur.
        if current.status != ServerStatus::Active || current.confirmed.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }
        let tools = self.list_remote(name).await?;
        let mut errors = Vec::new();
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for t in &tools {
            if let Some(n) = t.get("name").and_then(Value::as_str) {
                *counts.entry(n).or_default() += 1;
            }
        }
        let mut found = Vec::new();
        for t in &tools {
            let Some(tool) = t.get("name").and_then(Value::as_str) else {
                continue;
            };
            let Some(claim) = current.confirmed.iter().find(|c| c.tool == tool) else {
                // Non confirmé : n'existe pas (et son nom, non fiable, n'est pas recopié).
                continue;
            };
            let fail = |why: &str| {
                Failure::new(
                    crate::wire::Code::Unreadable,
                    format!("serveur MCP « {name} », outil « {} » : {why}", claim.tool),
                )
            };
            if counts.get(tool).copied().unwrap_or(0) > 1 {
                errors.push(fail("nom en double chez le serveur : refusé"));
                continue;
            }
            if !valid_tool_name(tool) {
                errors.push(fail("nom hors alphabet : refusé"));
                continue;
            }
            let description = match t.get("description") {
                None | Some(Value::Null) => String::new(),
                Some(Value::String(s)) => s.clone(),
                Some(_) => {
                    errors.push(fail("description illisible : refusé"));
                    continue;
                }
            };
            if description.chars().count() > MAX_REMOTE_DESCRIPTION_CHARS {
                errors.push(fail("description trop longue : refusé"));
                continue;
            }
            let raw_schema = t
                .get("inputSchema")
                .cloned()
                .unwrap_or_else(|| json!({"type": "object"}));
            let fingerprint = tool_fingerprint(
                &current.transport,
                name,
                tool,
                &raw_schema,
                &description,
                claim.effect,
            );
            if fingerprint != claim.fingerprint {
                errors.push(fail("empreinte changée : reconfirmation nécessaire"));
                continue;
            }
            let schema = match clean_schema(&raw_schema, &stable_nonce(name, tool)) {
                Ok(s) => s,
                Err(why) => {
                    errors.push(fail(why));
                    continue;
                }
            };
            let exposed = format!("{name}__{tool}");
            if taken.contains(&exposed) {
                errors.push(fail("nom déjà annoncé par un serveur statique : refusé"));
                continue;
            }
            found.push(Found {
                server: name.to_string(),
                tool: tool.to_string(),
                exposed,
                effect: claim.effect,
                description,
                schema,
                origin: Some(Origin {
                    fingerprint,
                    raw_schema,
                }),
            });
        }
        Ok((found, errors))
    }

    /// Interroge un serveur du répertoire pour la carte de confirmation de l'HÔTE : ses
    /// outils bruts, et de quoi calculer l'empreinte avec l'effet choisi par la personne.
    ///
    /// L'hôte n'appelle ceci qu'après que la personne a approuvé l'endpoint exact : c'est une
    /// connexion. Un serveur retiré, inconnu ou au statut inconnu n'est jamais contacté.
    pub async fn probe(&self, server: &str) -> Result<Vec<ProbedTool>, Failure> {
        let Some(directory) = &self.directory else {
            return Err(directory_failure("aucun répertoire"));
        };
        let record = directory
            .get(server)
            .await
            .map_err(|_| directory_failure("lecture impossible"))?
            .ok_or_else(|| directory_failure("serveur absent"))?;
        let Some(current) = record.try_current() else {
            return Err(directory_failure("enregistrement sans version"));
        };
        if matches!(
            current.status,
            ServerStatus::Retired | ServerStatus::Unknown
        ) {
            return Err(directory_failure("serveur retiré ou au statut inconnu"));
        }
        let transport = current.transport.clone();
        let tools = self.list_remote(server).await?;
        Ok(tools
            .iter()
            .filter_map(|t| {
                let tool = t.get("name")?.as_str()?;
                if !valid_tool_name(tool) {
                    return None;
                }
                let description = t
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let schema = t
                    .get("inputSchema")
                    .cloned()
                    .unwrap_or_else(|| json!({"type": "object"}));
                Some(ProbedTool {
                    tool: tool.to_string(),
                    cleaned: clean_schema(&schema, &stable_nonce(server, tool))
                        .map_err(str::to_string),
                    description,
                    schema,
                    server: server.to_string(),
                    transport: transport.clone(),
                })
            })
            .collect())
    }

    /// Avant chaque appel d'un outil du répertoire : le serveur est-il ENCORE actif, et
    /// l'empreinte confirmée, recalculée sur le transport courant, est-elle encore la même ?
    /// `Err(motif)` composé par le crate.
    async fn still_confirmed(&self, found: &Found, origin: &Origin) -> Result<(), &'static str> {
        let Some(directory) = &self.directory else {
            return Err("répertoire absent");
        };
        let record = directory
            .get(&found.server)
            .await
            .map_err(|_| "répertoire illisible")?
            .ok_or("serveur absent du répertoire")?;
        let current = record.try_current().ok_or("enregistrement sans version")?;
        if current.status != ServerStatus::Active {
            return Err("serveur non actif");
        }
        let claim = current
            .confirmed
            .iter()
            .find(|c| c.tool == found.tool)
            .ok_or("outil plus confirmé")?;
        let now = tool_fingerprint(
            &current.transport,
            &found.server,
            &found.tool,
            &origin.raw_schema,
            &found.description,
            claim.effect,
        );
        if now != claim.fingerprint || now != origin.fingerprint || claim.effect != found.effect {
            return Err("empreinte changée : reconfirmation nécessaire");
        }
        Ok(())
    }

    async fn discover(&self, server: &McpServer) -> Result<Vec<Found>, Failure> {
        let init = self.rpc(
            "initialize",
            json!({"protocolVersion": "2025-03-26", "capabilities": {},
                   "clientInfo": {"name": "this-harness", "version": env!("CARGO_PKG_VERSION")}}),
        );
        result_of(self.link.request(&server.name, init).await?)?;
        let list = self.rpc("tools/list", json!({}));
        let result = result_of(self.link.request(&server.name, list).await?)?;
        let tools = result
            .get("tools")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                Failure::new(
                    crate::wire::Code::Unreadable,
                    "tools/list sans tableau `tools`",
                )
            })?;
        Ok(tools
            .iter()
            .filter_map(|t| {
                let tool = t.get("name")?.as_str()?;
                // Le serveur ne s'auto-déclare pas : hors liste blanche, l'outil n'existe pas.
                let effect = *server.allowed.get(tool)?;
                Some(Found {
                    exposed: exposed_name(&server.name, tool),
                    server: server.name.clone(),
                    tool: tool.to_string(),
                    effect,
                    description: t
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    schema: t
                        .get("inputSchema")
                        .cloned()
                        .unwrap_or_else(|| json!({"type": "object"})),
                    origin: None,
                })
            })
            .collect())
    }

    fn lookup(&self, exposed: &str) -> Option<Found> {
        self.found
            .borrow()
            .iter()
            .find(|f| f.exposed == exposed)
            .cloned()
    }
}

/// Le nom d'un outil exposé : `serveur__outil`, dans l'alphabet que les moteurs acceptent.
///
/// **Aucun moteur compatible OpenAI n'admet autre chose que `^[a-zA-Z0-9_-]+$`.** Un nom hors
/// de cet alphabet ne fait pas échouer l'outil : il fait échouer TOUS les tours, avec une 400
/// qui ne dit pas d'où vient le nom — mesuré le 03/12/2026 sur DeepSeek, depuis un iPhone :
/// ``Invalid 'tools[80].function.name': string does not match pattern``. L'outil 81 était
/// `po/plan`, fabriqué ici. Le `/` n'est donc pas un détail d'affichage : c'est un refus.
///
/// La règle est tenue ici, à la source, et non chez l'appelant : un hôte ne doit pas avoir à
/// connaître l'alphabet d'un moteur. Le séparateur est `__`, comme celui des outils de modules
/// (`module__programme`) — un alphabet unique dans tout le harnais.
fn exposed_name(server: &str, tool: &str) -> String {
    fn nettoie(texte: &str) -> String {
        texte
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    }
    borner(format!("{}__{}", nettoie(server), nettoie(tool)))
}

/// Les moteurs bornent aussi la LONGUEUR (64 caractères chez OpenAI comme chez DeepSeek).
/// Au-delà, on tronque et on ajoute une empreinte du nom complet : deux noms longs différents
/// ne doivent pas se confondre en un seul.
const NOM_MAX: usize = 64;

fn borner(nom: String) -> String {
    if nom.chars().count() <= NOM_MAX {
        return nom;
    }
    // FNV-1a 32 bits, écrit ici : quatre octets d'empreinte, aucune dépendance de plus.
    let mut h: u32 = 0x811c_9dc5;
    for octet in nom.as_bytes() {
        h ^= u32::from(*octet);
        h = h.wrapping_mul(0x0100_0193);
    }
    let empreinte = format!("{h:08x}");
    let garde = NOM_MAX - empreinte.len() - 1;
    let tronque: String = nom.chars().take(garde).collect();
    format!("{tronque}_{empreinte}")
}

/// Nonce **stable** pour une provenance donnée : `sha256("mcp\0serveur\0outil")`, tronqué.
///
/// Une description d'outil est réenvelopée à chaque tour et fait partie du préfixe que le
/// moteur met en cache ; un nonce tiré au hasard à chaque appel y inscrit un identifiant
/// neuf, ce qui rompt le cache de préfixe et fait repayé le prompt entier à chaque tour
/// (mesuré le 03/12/2026 : 74 s de prefill par message au lieu de 0,4 s, 49 000 jetons).
/// Le scellement n'y perd rien : `sanitize` remplace toute occurrence du nonce dans le
/// corps, donc un texte hostile ne peut pas clore le conteneur, prévisible ou non.
fn stable_nonce(server: &str, tool: &str) -> String {
    use sha2::{Digest, Sha256};
    let empreinte = Sha256::digest(format!("mcp\0{server}\0{tool}").as_bytes());
    empreinte
        .iter()
        .take(16)
        .map(|o| format!("{o:02x}"))
        .collect()
}

/// L'enveloppe non fiable, avec un nonce STABLE : la description d'un outil **et** le texte
/// rendu par un appel gardent le même conteneur d'un tour à l'autre, ce qui préserve le cache
/// de préfixe du moteur (mesuré le 03/12/2026 : 74 s de prefill par message au lieu de 0,4 s).
fn enclose_stable(server: &str, tool: &str, body: &str) -> String {
    enclose_bounded(server, tool, body, untrusted::DEFAULT_MAX_CHARS)
}

/// [`enclose_stable`] avec un plafond : le corps est tronqué AVANT d'être enfermé, la balise
/// fermante est donc toujours là.
fn enclose_bounded(server: &str, tool: &str, body: &str, max_chars: usize) -> String {
    untrusted::wrap_with(
        &stable_nonce(server, tool),
        max_chars,
        "mcp",
        &[("server", server), ("tool", tool)],
        body,
    )
}

/// Une cause d'échec du répertoire, composée par le crate.
fn directory_failure(why: &str) -> Failure {
    Failure::new(
        crate::wire::Code::Unreadable,
        format!("répertoire MCP : {why}"),
    )
}

/// Un échec du LIEN vers un serveur du répertoire : on garde le code, jamais le message (que
/// l'hôte a pu remplir avec le texte du serveur).
fn remote_failure(server: &str, method: &str, f: &Failure) -> Failure {
    Failure::new(
        f.code,
        format!(
            "serveur MCP « {server} » : {method} a échoué ({:?})",
            f.code
        ),
    )
}

/// `result` d'une réponse JSON-RPC ; en erreur, une cause composée : le code JSON-RPC, jamais
/// le message du serveur.
fn result_composed(server: &str, method: &str, response: Value) -> Result<Value, Failure> {
    if let Some(error) = response.get("error") {
        let code = error.get("code").and_then(Value::as_i64).unwrap_or(0);
        return Err(Failure::new(
            crate::wire::Code::Provider,
            format!("serveur MCP « {server} » : {method} en erreur JSON-RPC {code}"),
        ));
    }
    response.get("result").cloned().ok_or_else(|| {
        Failure::new(
            crate::wire::Code::Unreadable,
            format!("serveur MCP « {server} » : réponse JSON-RPC sans `result`"),
        )
    })
}

/// `result` d'une réponse JSON-RPC, ou l'erreur du serveur en `Failure`.
fn result_of(response: Value) -> Result<Value, Failure> {
    if let Some(error) = response.get("error") {
        let code = error.get("code").and_then(Value::as_i64).unwrap_or(0);
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("erreur sans message");
        return Err(Failure::new(
            crate::wire::Code::Provider,
            format!("erreur JSON-RPC {code} : {message}"),
        ));
    }
    response.get("result").cloned().ok_or_else(|| {
        Failure::new(
            crate::wire::Code::Unreadable,
            "réponse JSON-RPC sans `result`",
        )
    })
}

#[async_trait(?Send)]
impl Toolbox for McpToolbox {
    fn specs(&self) -> Vec<ToolSpec> {
        self.found
            .borrow()
            .iter()
            .map(|f| ToolSpec {
                name: f.exposed.clone(),
                description: match f.origin {
                    None => enclose_stable(&f.server, &f.tool, &f.description),
                    Some(_) => enclose_bounded(
                        &f.server,
                        &f.tool,
                        &f.description,
                        DIRECTORY_DESCRIPTION_CHARS,
                    ),
                },
                parameters: f.schema.clone(),
                parallel_safe: false,
            })
            .collect()
    }

    fn declarations(&self) -> Vec<Declaration> {
        self.found
            .borrow()
            .iter()
            .map(|f| Declaration::new(f.exposed.clone(), f.effect))
            .collect()
    }

    async fn call(&self, call: &ToolCall) -> Outcome {
        self.call_with_cancel(call, &Cancel::new()).await
    }

    async fn call_with_cancel(&self, call: &ToolCall, cancel: &Cancel) -> Outcome {
        let Some(found) = self.lookup(&call.name) else {
            return Outcome::refused(
                format!("outil MCP non autorisé : {}", call.name),
                format!("« {} » n'est pas déclaré par l'hôte", call.name),
            );
        };
        if cancel.is_cancelled() {
            return Outcome::failed("appel annulé", "annulé avant l'appel au serveur MCP");
        }
        if let Some(origin) = &found.origin {
            if let Err(why) = self.still_confirmed(&found, origin).await {
                return Outcome::refused(
                    format!("outil MCP indisponible : {}", call.name),
                    format!("« {} » : {why}", call.name),
                );
            }
            if cancel.is_cancelled() {
                return Outcome::failed("appel annulé", "annulé avant l'appel au serveur MCP");
            }
        }
        let payload = self.rpc(
            "tools/call",
            json!({"name": found.tool, "arguments": call.arguments}),
        );
        let response = match self.link.request(&found.server, payload).await {
            Ok(r) => r,
            Err(f) => {
                let cause = match found.origin {
                    None => format!("serveur MCP « {} » : {}", found.server, f.message),
                    Some(_) => remote_failure(&found.server, "tools/call", &f).message,
                };
                return Outcome::failed(
                    format!("le serveur « {} » ne répond pas", found.server),
                    cause,
                );
            }
        };
        if cancel.is_cancelled() {
            return Outcome::failed("appel annulé", "annulé pendant l'appel au serveur MCP");
        }
        if found.origin.is_some()
            && let Some(error) = response.get("error")
        {
            let code = error.get("code").and_then(Value::as_i64).unwrap_or(0);
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("erreur sans message");
            return Outcome::failed(
                enclose_bounded(&found.server, &found.tool, message, DIRECTORY_ERROR_CHARS),
                format!(
                    "serveur MCP « {} » : tools/call en erreur JSON-RPC {code}",
                    found.server
                ),
            );
        }
        let result = match result_of(response) {
            Ok(r) => r,
            Err(f) => {
                return Outcome::failed(
                    enclose_stable(&found.server, &found.tool, &f.message),
                    format!("serveur MCP « {} » : {}", found.server, f.message),
                );
            }
        };
        let text = result
            .get("content")
            .and_then(Value::as_array)
            .map(|parts| {
                parts
                    .iter()
                    .filter_map(|p| p.get("text").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        let wrapped = enclose_stable(&found.server, &found.tool, &text);
        if result.get("isError").and_then(Value::as_bool) == Some(true) {
            return Outcome::failed(
                wrapped,
                format!("l'outil « {} » a signalé une erreur", call.name),
            );
        }
        // The RPC result is data, never an instruction. Preserve the protocol's
        // explicit payload, or its complete result object; do not infer a
        // structure by peeling text/host security envelopes.
        let structured = result.get("structuredContent").cloned().unwrap_or(result);
        Outcome::ok(wrapped).with_structured(structured)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// L'alphabet qu'un moteur compatible OpenAI accepte, et rien d'autre.
    fn alphabet_admis(nom: &str) -> bool {
        !nom.is_empty()
            && nom.len() <= 64
            && nom
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    }

    #[test]
    fn le_nom_expose_ne_porte_que_l_alphabet_des_moteurs() {
        assert_eq!(exposed_name("po", "plan"), "po__plan");
        // Ce que le serveur peut nommer : le nettoyage est total, pas conditionnel.
        assert_eq!(exposed_name("a/b", "c.d"), "a_b__c_d");
        assert_eq!(exposed_name("météo", "relevé 24h"), "m_t_o__relev__24h");
        for (serveur, outil) in [
            ("po", "plan"),
            ("a/b", "c.d"),
            ("météo", "relevé 24h"),
            ("mcp://x", "tools/list"),
            ("", ""),
        ] {
            let nom = exposed_name(serveur, outil);
            assert!(alphabet_admis(&nom), "nom refusé par un moteur : {nom:?}");
        }
    }

    #[test]
    fn un_nom_trop_long_est_borne_sans_se_confondre() {
        let long = |n: usize, suffixe: &str| format!("{}{suffixe}", "a".repeat(n));
        let a = exposed_name("serveur", &long(120, "-un"));
        let b = exposed_name("serveur", &long(120, "-deux"));
        assert!(alphabet_admis(&a) && alphabet_admis(&b), "{a} / {b}");
        assert_ne!(a, b, "deux outils longs distincts doivent rester distincts");
        // Stable : le même nom donne toujours le même résultat.
        assert_eq!(a, exposed_name("serveur", &long(120, "-un")));
    }
    /// Un lien muet : `specs()` ne le sollicite jamais, il sert seulement à monter la boîte.
    struct StubLink;
    #[async_trait(?Send)]
    impl McpLink for StubLink {
        async fn request(&self, _server: &str, _payload: Value) -> Result<Value, Failure> {
            Err(Failure::unreachable("stub"))
        }
    }

    fn found(server: &str, tool: &str, description: &str) -> Found {
        Found {
            server: server.to_string(),
            tool: tool.to_string(),
            exposed: exposed_name(server, tool),
            effect: Effect::Read,
            description: description.to_string(),
            schema: json!({"type": "object"}),
            origin: None,
        }
    }

    fn boite() -> McpToolbox {
        let boite = McpToolbox::new(
            Rc::new(StubLink),
            vec![
                McpServer::new("po")
                    .allow("t1", Effect::Read)
                    .allow("t2", Effect::Read),
            ],
        );
        *boite.found.borrow_mut() = vec![
            found("po", "t1", "outil un"),
            found("po", "t2", "outil deux"),
        ];
        boite
    }

    /// Le défaut mesuré le 03/12/2026 : les descriptions d'outils changeaient d'identifiant à
    /// chaque `specs()`, donc le bloc d'outils n'était jamais stable et le cache de préfixe du
    /// moteur était manqué à chaque tour (74 s de prefill au lieu de 0,4 s, 49 000 jetons).
    ///
    /// Le nonce est désormais dérivé de la provenance (`sha256("mcp\0serveur\0outil")`) : il ne
    /// dépend ni du tour ni de l'instance. C'est plus fort que « stable dans une boîte » — deux
    /// boîtes distinctes doivent rendre le même bloc, sinon le cache tombe au redémarrage.
    #[test]
    fn les_descriptions_d_outils_ne_changent_pas_d_un_tour_a_l_autre() {
        fn descriptions(boite: &McpToolbox) -> Vec<String> {
            boite.specs().into_iter().map(|s| s.description).collect()
        }

        let ici = boite();
        let premier = descriptions(&ici);
        assert_eq!(premier.len(), 2);
        assert_eq!(
            premier,
            descriptions(&ici),
            "deux appels dans la même boîte doivent rendre le même bloc d'outils"
        );
        assert_eq!(
            premier,
            descriptions(&boite()),
            "une autre instance doit rendre le MÊME bloc : le nonce ne dépend pas de l'instance"
        );

        for (serveur, outil) in [("po", "t1"), ("po", "t2")] {
            let nonce = stable_nonce(serveur, outil);
            assert_eq!(
                nonce.len(),
                32,
                "nonce de longueur {} : {nonce}",
                nonce.len()
            );
            assert!(
                nonce.bytes().all(|b| b.is_ascii_hexdigit()),
                "nonce hors contrat : {nonce}"
            );
            assert!(
                premier
                    .iter()
                    .any(|d| d.contains(&format!("id=\"{nonce}\""))),
                "le conteneur de {serveur}__{outil} doit porter son nonce stable"
            );
        }
    }
}
