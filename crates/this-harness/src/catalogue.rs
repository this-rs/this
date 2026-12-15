//! # Le catalogue d'outils d'auteur
//!
//! Un agent qui sait écrire ses outils en écrira trop : le même, sous trois noms, avec
//! trois descriptions que le modèle relira à chaque tour. Ce module est le **noyau pur**
//! qui l'en empêche — il ne fait ni entrée/sortie ni horloge (le « temps » est un
//! compteur logique), donc il tourne identique dans une page wasm et dans une coquille.
//!
//! ## Ce qu'est un outil d'auteur
//!
//! Une **recette** : une suite bornée d'appels à des outils que l'hôte offre DÉJÀ, avec
//! des arguments qui reprennent les paramètres de l'appel (`"{{nom}}"`). Jamais du code.
//! Un outil d'auteur ne peut donc rien que ses étapes ne pouvaient déjà : le plafond de
//! capacités est hérité, jamais élargi (la garde vit dans
//! [`CatalogToolbox`](crate::CatalogToolbox)).
//!
//! **Deux non-fonctions, voulues.** Pas de `{{prev}}` : la sortie d'une étape n'entre pas
//! dans les arguments de la suivante. Le gate juge le NOM d'un outil, pas ses arguments :
//! un texte hostile rendu par un premier outil piloterait le second (confused deputy). Et
//! pas de récursion : une étape ne vise ni un outil du catalogue ni ses méta-outils.
//!
//! ## Ce que le catalogue garantit
//!
//! - **Pas de doublon.** Un nom pris, une recette identique à celle d'un outil actif, ou
//!   un outil trop proche (similarité lexicale) sont refusés — avec la liste des proches,
//!   pour que le modèle édite au lieu de recréer. Le « proche » seul se lève par une
//!   confirmation explicite ; le nom pris et la recette identique, jamais.
//! - **Versions append-only.** Éditer crée une version ; revenir en arrière crée une
//!   version qui COPIE l'ancienne. Rien n'est réécrit. L'édition exige la version
//!   courante attendue : deux éditeurs ne s'écrasent pas sans le savoir.
//! - **Renforcement mesuré.** Chaque appel compte (réussi, échoué, refusé) PAR VERSION.
//!   La fiabilité (lissée de Laplace) départage les résultats d'une recherche, et un outil
//!   qui échoue plus qu'il ne réussit est signalé « fragile ».
//! - **Recherche.** Lexicale, pondérée (nom ×3, étiquettes ×2, description ×1), sans
//!   accents ni pluriel simple : le coût d'un outil dans le contexte est payé à la demande.
//!
//! ## Ce qu'il ne garantit pas
//!
//! Sans [`crate::Embed`] branché, la recherche est lexicale : « liste mes courses » ne retrouve
//! pas « shopping » si aucun mot n'est partagé. Branché par [`Catalog::with_embed`], elle ajoute
//! une liste vectorielle (candidats du dépôt, cosinus dans l'espace annoncé) fusionnée par RRF.
//! Un repli vers le lexique seul est alors SIGNALÉ ([`Degrade`]), jamais silencieux.
//!
//! ## L'ordre de la fusion
//!
//! RRF seul : `score = 2/(60 + rang lexical) + 1/(60 + rang vectoriel)`, comparé en fractions
//! exactes ; à égalité, le nom. La FIABILITÉ n'agit qu'À TRAVERS le rang lexical (le classement
//! lexical l'inclut déjà) : elle n'est pas appliquée une seconde fois après la fusion, et deux
//! outils seulement vectoriels restent dans l'ordre de leur cosinus. Un outil n'a de rang que s'il
//! est rendu : doublon, outil inactif, version périmée ou cosinus sous le seuil n'en consomment pas.
//!
//! ## Écritures concurrentes
//!
//! `Embed` est asynchrone : pendant qu'on l'attend, un autre peut écrire. Chaque écriture relit
//! l'enregistrement après les attentes. Un dépôt qui expose [`AtomicToolRepo`] ne publie la
//! nouvelle valeur que si l'état relu est toujours courant. Sans ce port, le catalogue garde
//! le comportement lexical de l'ancien dépôt à écrivain unique, sans appeler Embed.

use async_trait::async_trait;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::embed::{
    Embed, EmbeddingModel, cosinus, vecteur_dense, verifier_espace, verifier_vecteur,
};

/// Constante RRF : `poids / (RRF_K + rang)`.
pub const RRF_K: f64 = K_EXACT as f64;
const K_EXACT: u32 = 60;
/// Poids de la liste lexicale dans la fusion RRF (deux fois celui de la liste vectorielle).
pub const POIDS_LEXICAL: f64 = LEXICAL_EXACT as f64;
const LEXICAL_EXACT: u32 = 2;
/// Poids de la liste vectorielle dans la fusion RRF.
pub const POIDS_VECTORIEL: f64 = VECTORIEL_EXACT as f64;
const VECTORIEL_EXACT: u32 = 1;
/// Cosinus minimal pour qu'un voisin vectoriel entre dans la fusion (donc puisse être rendu ou
/// chargé). La bonne valeur DÉPEND du modèle (certains, dont la famille E5, rendent des cosinus
/// élevés même entre textes sans rapport) : l'hôte la règle avec
/// [`Catalog::with_seuil_vectoriel`]. Ce défaut écarte le quasi orthogonal, il n'est calibré sur
/// aucun modèle.
pub const SEUIL_VECTORIEL: f64 = 0.3;

/// Longueur maximale d'un nom, en caractères.
pub const MAX_NAME_CHARS: usize = 40;
/// Longueur minimale d'un nom.
pub const MIN_NAME_CHARS: usize = 3;
/// Longueur maximale d'une description : elle est relue à chaque tour où l'outil est chargé.
pub const MAX_DESCRIPTION_CHARS: usize = 300;
/// Nombre maximal d'étapes d'une recette.
pub const MAX_STEPS: usize = 8;
/// Nombre maximal d'étiquettes.
pub const MAX_TAGS: usize = 8;
/// Longueur maximale d'une étiquette.
pub const MAX_TAG_CHARS: usize = 24;
/// Nombre maximal de paramètres.
pub const MAX_PARAMS: usize = 12;
/// Taille maximale du schéma de paramètres, sérialisé.
pub const MAX_SCHEMA_BYTES: usize = 4_096;
/// Taille maximale des arguments d'une étape, une fois les paramètres substitués.
pub const MAX_STEP_ARGS_BYTES: usize = 16_384;
/// Nombre maximal d'outils (actifs ou retirés) : un catalogue sans borne est une fuite.
pub const MAX_TOOLS: usize = 200;
/// Versions gardées par outil. Au-delà, la plus ancienne sort ; la courante jamais.
pub const MAX_VERSIONS: usize = 20;
/// Similarité (cosinus, 0..1) à partir de laquelle un outil est « proche » d'un autre.
pub const SIMILAR_MIN: f64 = 0.6;
/// Score minimal d'un résultat de recherche : en dessous, c'est du bruit.
pub const SEARCH_MIN: f64 = 0.08;

/// Une étape : un outil de l'hôte et ses arguments (`"{{param}}"` = un paramètre de l'appel).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecipeStep {
    pub tool: String,
    #[serde(default)]
    pub args: Value,
    /// Un pas d'enchaînement (la forme d'un pipeline `execute`), quand l'étape n'est pas un
    /// simple appel. Posé par le socle S0 ; sa validation et son exécution viennent avec
    /// l'enchaînement (S3). `None` : l'étape est l'appel de `tool` avec `args`. Absent du JSON
    /// quand il est `None`, donc un ancien enregistrement se relit et se réécrit à l'identique.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pipeline: Option<Value>,
}

/// Les compteurs d'une version.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolStats {
    pub uses: u32,
    pub ok: u32,
    pub failed: u32,
    pub refused: u32,
    /// Horloge logique du dernier appel (0 = jamais appelé).
    pub last_used: u64,
}

impl ToolStats {
    /// Fiabilité lissée : un outil jamais appelé vaut 0,5, pas 0 ni 1.
    pub fn reliability(&self) -> f64 {
        (f64::from(self.ok) + 1.0) / (f64::from(self.uses) + 2.0)
    }

    /// Vrai si l'outil a servi au moins trois fois et échoue plus qu'il ne réussit.
    pub fn fragile(&self) -> bool {
        self.uses >= 3 && self.ok * 2 < self.uses
    }
}

/// Ce que l'appel d'un outil a donné, pour le renforcement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Usage {
    Ok,
    Failed,
    Refused,
}

/// Une version d'un outil.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolDef {
    pub version: u32,
    pub description: String,
    /// Un JSON Schema d'objet : `{"type":"object","properties":{...},"required":[...]}`.
    pub parameters: Value,
    pub steps: Vec<RecipeStep>,
    /// L'empreinte de la recette ([`steps_hash`]) : ce que le dépôt indexe pour trouver un
    /// doublon sans comparer toutes les recettes.
    #[serde(default)]
    pub steps_hash: String,
    pub tags: Vec<String>,
    /// Pourquoi cette version existe (une phrase).
    pub note: String,
    /// Horloge logique de la création.
    pub seq: u64,
    #[serde(default)]
    pub stats: ToolStats,
}

impl ToolDef {
    fn same_content(&self, other: &ToolDef) -> bool {
        self.description == other.description
            && self.parameters == other.parameters
            && self.steps == other.steps
            && self.tags == other.tags
    }
}

/// L'état d'un outil. Seul `Active` est annoncé et appelable ; tous les autres restent lisibles
/// (`get`, `history`) et ne sont jamais supprimés.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ToolStatus {
    Active,
    Retired {
        reason: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replaced_by: Option<String>,
    },
    /// Proposé (distillé d'un run, ou soumis) : n'est ni annoncé ni appelable tant qu'une
    /// personne ne l'accepte pas. Aucun outil du modèle ne peut le rendre actif.
    Proposed,
    /// Endormi : inutilisé depuis longtemps, sorti de l'index, réveillable par une version.
    /// Jamais une suppression.
    Dormant,
}

/// Un outil et tout son historique.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolRecord {
    pub name: String,
    /// Du plus ancien au plus récent ; la dernière est la courante. Jamais vide.
    pub versions: Vec<ToolDef>,
    pub status: ToolStatus,
    /// Versions anciennes sorties du plafond [`MAX_VERSIONS`].
    #[serde(default)]
    pub dropped: u32,
}

impl ToolStatus {
    /// La clé stable de l'état, lisible par le modèle (`show`).
    pub fn key(&self) -> &'static str {
        match self {
            ToolStatus::Active => "active",
            ToolStatus::Retired { .. } => "retired",
            ToolStatus::Proposed => "proposed",
            ToolStatus::Dormant => "dormant",
        }
    }

    /// Le libellé français de l'état (`history`).
    pub fn label(&self) -> &'static str {
        match self {
            ToolStatus::Active => "actif",
            ToolStatus::Retired { .. } => "retiré",
            ToolStatus::Proposed => "proposé",
            ToolStatus::Dormant => "endormi",
        }
    }
}

impl ToolRecord {
    pub fn current(&self) -> &ToolDef {
        self.versions
            .last()
            .expect("un enregistrement a toujours une version")
    }

    pub fn version(&self, version: u32) -> Option<&ToolDef> {
        self.versions.iter().find(|d| d.version == version)
    }

    pub fn is_active(&self) -> bool {
        self.status == ToolStatus::Active
    }
}

/// Le vecteur dense d'une version, avec l'estampille de l'espace qui l'a produit. Il vit dans le
/// dépôt, HORS de [`ToolDef`] : le JSON d'une version n'en porte aucun (une version relue d'avant
/// la recherche vectorielle reste donc exactement la même).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoredVector {
    pub model: EmbeddingModel,
    pub values: Vec<f32>,
}

/// Un voisin vectoriel rendu par le dépôt.
#[derive(Clone, Debug, PartialEq)]
pub struct Voisin {
    pub name: String,
    /// La version dont le vecteur a été comparé : le catalogue refuse de la classer si elle n'est
    /// plus la courante.
    pub version: u32,
    /// Le cosinus avec la requête.
    pub similarite: f64,
}

/// Ce qu'une écriture a produit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ecrit {
    pub version: u32,
    /// Un espace est branché et la version n'a pas de vecteur gardé : pourquoi. La recherche
    /// vectorielle ne la verra pas.
    pub sans_vecteur: Option<String>,
}

/// Ce qu'on propose de créer.
#[derive(Clone, Debug)]
pub struct ToolDraft {
    pub name: String,
    pub description: String,
    pub parameters: Value,
    pub steps: Vec<RecipeStep>,
    pub tags: Vec<String>,
    /// « Je sais qu'il ressemble à un autre, et il en est distinct. » Ne lève ni un nom
    /// pris ni une recette identique.
    pub confirm_distinct: bool,
}

/// Ce qu'on change : seul ce qui est `Some` change.
#[derive(Clone, Debug, Default)]
pub struct ToolChange {
    pub description: Option<String>,
    pub parameters: Option<Value>,
    pub steps: Option<Vec<RecipeStep>>,
    pub tags: Option<Vec<String>>,
    pub note: String,
}

/// Un résultat de recherche.
#[derive(Clone, Debug, PartialEq)]
pub struct CatalogHit {
    pub name: String,
    pub version: u32,
    pub description: String,
    /// Pertinence seule, 0..1.
    pub score: f64,
    pub reliability: f64,
    pub uses: u32,
    pub fragile: bool,
}

/// Pourquoi le catalogue refuse. Chaque message dit quoi faire à la place.
#[derive(Clone, Debug, PartialEq)]
pub enum CatalogError {
    BadName(String),
    BadDescription(String),
    BadParameters(String),
    BadSteps(String),
    BadTags(String),
    NameTaken {
        name: String,
        version: u32,
    },
    Duplicate {
        of: String,
    },
    Similar {
        candidates: Vec<(String, u8)>,
    },
    Unknown(String),
    UnknownVersion {
        name: String,
        version: u32,
    },
    Stale {
        name: String,
        expected: u32,
        current: u32,
    },
    Retired(String),
    /// L'état a changé pendant l'écriture (hors retrait et version) : rien n'a été écrit.
    Concurrent(String),
    Full {
        capacity: usize,
    },
    /// Le dépôt a refusé l'écriture : rien n'a changé.
    Storage(String),
    NothingChanged,
}

impl CatalogError {
    /// Un code stable, pour les tests et les journaux.
    pub fn code(&self) -> &'static str {
        match self {
            Self::BadName(_) => "bad_name",
            Self::BadDescription(_) => "bad_description",
            Self::BadParameters(_) => "bad_parameters",
            Self::BadSteps(_) => "bad_steps",
            Self::BadTags(_) => "bad_tags",
            Self::NameTaken { .. } => "name_taken",
            Self::Duplicate { .. } => "duplicate",
            Self::Similar { .. } => "similar",
            Self::Unknown(_) => "unknown",
            Self::UnknownVersion { .. } => "unknown_version",
            Self::Stale { .. } => "stale",
            Self::Retired(_) => "retired",
            Self::Concurrent(_) => "concurrent",
            Self::Full { .. } => "full",
            Self::Storage(_) => "storage",
            Self::NothingChanged => "nothing_changed",
        }
    }
}

impl std::fmt::Display for CatalogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadName(why) => write!(f, "nom refusé : {why}"),
            Self::BadDescription(why) => write!(f, "description refusée : {why}"),
            Self::BadParameters(why) => write!(f, "paramètres refusés : {why}"),
            Self::BadSteps(why) => write!(f, "recette refusée : {why}"),
            Self::BadTags(why) => write!(f, "étiquettes refusées : {why}"),
            Self::NameTaken { name, version } => write!(
                f,
                "« {name} » existe déjà (v{version}) : modifie-le avec tools_author action=edit \
                 plutôt que d'en créer un second"
            ),
            Self::Duplicate { of } => write!(
                f,
                "cette recette est identique à celle de « {of} » : utilise-le, ou modifie-le"
            ),
            Self::Similar { candidates } => {
                let liste = candidates
                    .iter()
                    .map(|(n, p)| format!("{n} ({p} %)"))
                    .collect::<Vec<_>>()
                    .join(", ");
                write!(
                    f,
                    "outil trop proche de : {liste}. Regarde-les (tools_find action=show) et \
                     modifie-en un ; s'il est vraiment distinct, rappelle avec confirm_distinct=true"
                )
            }
            Self::Unknown(name) => write!(f, "aucun outil « {name} » dans le catalogue"),
            Self::UnknownVersion { name, version } => {
                write!(f, "« {name} » n'a pas de version {version}")
            }
            Self::Stale {
                name,
                expected,
                current,
            } => write!(
                f,
                "« {name} » est en v{current}, pas v{expected} : relis-le (tools_find \
                 action=show) avant de le modifier"
            ),
            Self::Retired(name) => write!(
                f,
                "« {name} » est retiré : rollback vers une de ses versions le réactive"
            ),
            Self::Concurrent(name) => write!(
                f,
                "« {name} » a changé pendant l'écriture : rien n'est écrit, relis-le \
                 (tools_find action=show)"
            ),
            Self::Full { capacity } => write!(
                f,
                "catalogue plein ({capacity} outils) : retire un outil inutilisé"
            ),
            Self::Storage(why) => write!(f, "rien n'a changé : le stockage a échoué ({why})"),
            Self::NothingChanged => {
                write!(f, "rien ne change : la version courante est déjà celle-là")
            }
        }
    }
}

/// Opérations indivisibles d'un dépôt, requises pour ajouter un Embed asynchrone
/// sans publier une version périmée ou fusionner deux états qui n'ont pas coexisté.
#[async_trait(?Send)]
pub trait AtomicToolRepo {
    /// Écrit seulement si la valeur stockée pour ce nom est toujours `attendu`
    /// (`None` : création). Comparer tout l'enregistrement protège aussi l'état et
    /// les compteurs d'usage, qui peuvent changer sans nouvelle version.
    /// La comparaison et l'écriture doivent être atomiques par rapport aux autres
    /// écritures : une paire `get` / `put` asynchrones ne suffit pas.
    async fn put_if(
        &self,
        record: &ToolRecord,
        attendu: Option<&ToolRecord>,
    ) -> Result<bool, String>;

    /// Lit les enregistrements présents parmi ces noms dans un même instantané ;
    /// une lecture impossible est une erreur, pas une absence. Les noms demandés
    /// sont distincts et bornés par les deux listes de candidats.
    async fn get_many(&self, names: &[String]) -> Result<Vec<ToolRecord>, String>;
}

/// Où vivent les outils : le catalogue ne garde AUCUN état, tout passe par ce port.
///
/// Un hôte l'implémente sur son graphe (`this::storage::ToolGraph` sur obrain) ; [`MemRepo`]
/// est l'implémentation en mémoire, pour les tests et les petits hôtes. Le catalogue ne
/// connaît ni obrain ni sérialisation : un seul contrat, que la suite
/// [`conformance`](crate::conformance) vérifie sur n'importe quelle implémentation.
///
/// **Une lecture qui échoue n'est pas une absence.** Toute lecture rend un `Result` : un dépôt
/// distant (le graphe natif, atteint par `invoke`) peut tomber en panne, et « je n'ai pas pu
/// lire » ne doit jamais se confondre avec « cet outil n'existe pas » — sans quoi `create`
/// écraserait en silence un outil que la panne a rendu invisible.
///
/// **Atomicité.** Le catalogue calcule le nouvel enregistrement EN ENTIER, puis appelle
/// une écriture du dépôt (conditionnelle si [`ToolRepo::atomic`] est branché) :
/// `Err` signifie que l'enregistrement n'a pas changé. C'est ce qui rend
/// « un échec du stockage annule l'opération » vrai sans copier le catalogue.
///
/// **Échelle.** Les méthodes ne rendent jamais « tous les outils » : `candidates` et `recent`
/// sont bornés, `active_with_steps` est une recherche par empreinte. Un dépôt peut donc
/// tenir des centaines de milliers d'outils sans que le catalogue les énumère.
#[async_trait(?Send)]
pub trait ToolRepo {
    /// L'enregistrement d'un outil (toutes ses versions gardées), ou `None`.
    async fn get(&self, name: &str) -> Result<Option<ToolRecord>, String>;

    /// Crée ou remplace un enregistrement, atomiquement : `Err` ⇒ rien n'a changé.
    async fn put(&self, record: &ToolRecord) -> Result<(), String>;

    /// Port optionnel pour les écritures concurrentes et les classements multi-sources.
    /// Un dépôt lexical historique continue de fonctionner sans l'implémenter.
    fn atomic(&self) -> Option<&dyn AtomicToolRepo> {
        None
    }

    /// Nombre d'outils, actifs ou retirés.
    async fn len(&self) -> Result<usize, String>;

    async fn is_empty(&self) -> Result<bool, String> {
        Ok(self.len().await? == 0)
    }

    /// Nombre d'outils actifs.
    async fn active_len(&self) -> Result<usize, String>;

    /// Nombre d'outils au-delà duquel `create` refuse ([`CatalogError::Full`]).
    fn capacity(&self) -> usize {
        MAX_TOOLS
    }

    /// Le nom d'un outil ACTIF (autre que `except`) dont la recette a cette empreinte
    /// ([`steps_hash`]). Une recherche par propriété, jamais un balayage côté appelant.
    async fn active_with_steps(
        &self,
        steps_hash: &str,
        except: Option<&str>,
    ) -> Result<Option<String>, String>;

    /// Les noms d'au plus `k` outils ACTIFS proches de `query`, du plus proche au moins
    /// proche. C'est le dépôt qui choisit comment (balayage lexical en mémoire, BM25 et
    /// vecteurs sur un graphe) ; le catalogue reclasse ces candidats, il ne les juge pas.
    async fn candidates(&self, query: &str, k: usize) -> Result<Vec<String>, String>;

    /// Les `n` outils ACTIFS dont la version courante est la plus récente (`seq` décroissant,
    /// puis nom), avec ce `seq`.
    async fn recent(&self, n: usize) -> Result<Vec<(String, u64)>, String>;

    /// Ancienne vue par noms. La recherche hybride utilise [`ToolRepo::semantic_neighbors`]
    /// pour ne jamais attribuer un ancien cosinus à une nouvelle version. Un dépôt qui ne
    /// fournit que les noms reste utilisable directement, mais ne participe pas à cette fusion.
    async fn semantic_candidates(
        &self,
        query: &[f32],
        model: &EmbeddingModel,
        k: usize,
    ) -> Result<Vec<String>, String> {
        Ok(self
            .semantic_neighbors(query, model, k)
            .await?
            .unwrap_or_default()
            .into_iter()
            .map(|v| v.name)
            .collect())
    }

    /// Au plus `k` outils ACTIFS les plus proches du vecteur `query` (cosinus décroissant, puis
    /// nom), chacun avec la version comparée (la courante), dans l'espace `model` — deux
    /// estampilles différentes sont deux espaces incomparables : `Err`, comme une requête de
    /// dimension fausse, nulle ou non finie. Les vecteurs vivent dans le dépôt, HORS de
    /// [`ToolDef`] (le JSON d'une version n'en porte aucun).
    ///
    /// `Ok(None)` (le défaut) : ce dépôt n'a PAS de recherche vectorielle — le catalogue se replie
    /// sur [`ToolRepo::candidates`] et le signale. `Ok(Some(vec![]))` : il en a une, aucun voisin.
    async fn semantic_neighbors(
        &self,
        _query: &[f32],
        _model: &EmbeddingModel,
        _k: usize,
    ) -> Result<Option<Vec<Voisin>>, String> {
        Ok(None)
    }

    /// Le vecteur gardé pour la version `version` de `name`, s'il existe. Hors de [`ToolDef`].
    /// Par défaut : aucun vecteur gardé.
    async fn get_vector(&self, _name: &str, _version: u32) -> Result<Option<StoredVector>, String> {
        Ok(None)
    }

    /// Ancien port sans accusé de conservation. Pour savoir si le vecteur sera
    /// retrouvable, utiliser [`ToolRepo::store_vector`] plutôt que supposer qu'un succès l'atteste.
    async fn put_vector(
        &self,
        name: &str,
        version: u32,
        vector: &StoredVector,
    ) -> Result<(), String> {
        self.store_vector(name, version, vector).await.map(|_| ())
    }

    /// Garde le vecteur d'une version existante (remplace celui de cette version, jamais ceux des
    /// autres). `Ok(false)` : rien n'est gardé (le défaut, ou version inconnue). Un vecteur
    /// invalide pour son estampille est une `Err`. Un [`ToolRepo::put`] qui retire une version
    /// retire aussi son vecteur, et garde celui des versions restantes.
    async fn store_vector(
        &self,
        _name: &str,
        _version: u32,
        _vector: &StoredVector,
    ) -> Result<bool, String> {
        Ok(false)
    }

    /// Les `n` outils PROPOSÉS ([`ToolStatus::Proposed`]) les plus récents (`seq` de la version
    /// courante décroissant, puis nom), avec ce `seq`. Par défaut : aucun.
    async fn proposed(&self, _n: usize) -> Result<Vec<(String, u64)>, String> {
        Ok(Vec::new())
    }

    /// Au plus `n` outils ACTIFS dont la dernière activité — le plus grand de `seq` (version
    /// courante) et de `stats.last_used` — est strictement avant `before`, par nom. De quoi
    /// endormir sans balayer. Par défaut : aucun.
    async fn stale(&self, _before: u64, _n: usize) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }

    /// L'horloge logique : l'avance d'un cran et rend la nouvelle valeur. Strictement
    /// croissante, et durable si le dépôt l'est.
    async fn tick(&self) -> Result<u64, String>;
}

/// Le dépôt en mémoire.
pub struct MemRepo {
    tools: RefCell<BTreeMap<String, ToolRecord>>,
    /// Les vecteurs, par (nom, version) : hors de la définition, comme le veut le port.
    vectors: RefCell<BTreeMap<(String, u32), StoredVector>>,
    seq: Cell<u64>,
    capacity: usize,
}

impl Default for MemRepo {
    fn default() -> Self {
        Self {
            tools: RefCell::new(BTreeMap::new()),
            vectors: RefCell::new(BTreeMap::new()),
            seq: Cell::new(0),
            capacity: MAX_TOOLS,
        }
    }
}

impl MemRepo {
    /// Un dépôt qui refuse la création au-delà de `capacity` outils.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            capacity,
            ..Self::default()
        }
    }
}

#[async_trait(?Send)]
impl AtomicToolRepo for MemRepo {
    async fn put_if(
        &self,
        record: &ToolRecord,
        attendu: Option<&ToolRecord>,
    ) -> Result<bool, String> {
        if self.tools.borrow().get(&record.name) != attendu {
            return Ok(false);
        }
        // MemRepo::put ne suspend pas : pas d'entrelacement sur ce dépôt mono-fil.
        self.put(record).await?;
        Ok(true)
    }

    async fn get_many(&self, names: &[String]) -> Result<Vec<ToolRecord>, String> {
        let tools = self.tools.borrow();
        Ok(names.iter().filter_map(|n| tools.get(n).cloned()).collect())
    }
}

#[async_trait(?Send)]
impl ToolRepo for MemRepo {
    async fn get(&self, name: &str) -> Result<Option<ToolRecord>, String> {
        Ok(self.tools.borrow().get(name).cloned())
    }

    async fn put(&self, record: &ToolRecord) -> Result<(), String> {
        let mut tools = self.tools.borrow_mut();
        if !tools.contains_key(&record.name) && tools.len() >= self.capacity {
            return Err(format!("dépôt plein ({} outils)", self.capacity));
        }
        tools.insert(record.name.clone(), record.clone());
        // Une version sortie du plafond emporte son vecteur.
        self.vectors
            .borrow_mut()
            .retain(|(n, v), _| n != &record.name || record.version(*v).is_some());
        Ok(())
    }

    fn atomic(&self) -> Option<&dyn AtomicToolRepo> {
        Some(self)
    }

    async fn len(&self) -> Result<usize, String> {
        Ok(self.tools.borrow().len())
    }

    async fn active_len(&self) -> Result<usize, String> {
        Ok(self
            .tools
            .borrow()
            .values()
            .filter(|r| r.is_active())
            .count())
    }

    fn capacity(&self) -> usize {
        self.capacity
    }

    async fn active_with_steps(
        &self,
        steps_hash: &str,
        except: Option<&str>,
    ) -> Result<Option<String>, String> {
        Ok(self
            .tools
            .borrow()
            .values()
            .filter(|r| r.is_active() && Some(r.name.as_str()) != except)
            .find(|r| r.current().steps_hash == steps_hash)
            .map(|r| r.name.clone()))
    }

    async fn candidates(&self, query: &str, k: usize) -> Result<Vec<String>, String> {
        let tools = self.tools.borrow();
        let active: Vec<&ToolRecord> = tools.values().filter(|r| r.is_active()).collect();
        Ok(rank(&active, query, k)
            .into_iter()
            .map(|h| h.name)
            .collect())
    }

    async fn recent(&self, n: usize) -> Result<Vec<(String, u64)>, String> {
        let tools = self.tools.borrow();
        let mut all: Vec<(String, u64)> = tools
            .values()
            .filter(|r| r.is_active())
            .map(|r| (r.name.clone(), r.current().seq))
            .collect();
        all.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        all.truncate(n);
        Ok(all)
    }

    async fn tick(&self) -> Result<u64, String> {
        self.seq.set(self.seq.get() + 1);
        Ok(self.seq.get())
    }

    async fn get_vector(&self, name: &str, version: u32) -> Result<Option<StoredVector>, String> {
        Ok(self
            .vectors
            .borrow()
            .get(&(name.to_string(), version))
            .cloned())
    }

    async fn store_vector(
        &self,
        name: &str,
        version: u32,
        vector: &StoredVector,
    ) -> Result<bool, String> {
        verifier_vecteur(&vector.model, &vector.values).map_err(|e| e.to_string())?;
        let connue = self
            .tools
            .borrow()
            .get(name)
            .is_some_and(|r| r.version(version).is_some());
        if connue {
            self.vectors
                .borrow_mut()
                .insert((name.to_string(), version), vector.clone());
        }
        Ok(connue)
    }

    /// Cosinus exact sur les outils ACTIFS, version courante seulement. Une estampille
    /// différente de `model` fait échouer tout l'appel, NOMMÉMENT : deux espaces ne se
    /// comparent pas, et un vecteur incomparable n'entre jamais dans le classement.
    async fn semantic_neighbors(
        &self,
        query: &[f32],
        model: &EmbeddingModel,
        k: usize,
    ) -> Result<Option<Vec<Voisin>>, String> {
        verifier_vecteur(model, query).map_err(|e| e.to_string())?;
        let tools = self.tools.borrow();
        let vectors = self.vectors.borrow();
        let mut voisins: Vec<Voisin> = Vec::new();
        for record in tools.values().filter(|r| r.is_active()) {
            let version = record.current().version;
            let Some(stored) = vectors.get(&(record.name.clone(), version)) else {
                continue;
            };
            verifier_espace(model, &stored.model).map_err(|e| e.to_string())?;
            // Un cosinus nul ou négatif n'est pas un voisin.
            if let Some(similarite) = cosinus(query, &stored.values)
                && similarite > 0.0
            {
                voisins.push(Voisin {
                    name: record.name.clone(),
                    version,
                    similarite,
                });
            }
        }
        voisins.sort_by(|a, b| {
            b.similarite
                .total_cmp(&a.similarite)
                .then_with(|| a.name.cmp(&b.name))
        });
        voisins.truncate(k);
        Ok(Some(voisins))
    }
}

/// Le contrôle que l'hôte fait d'un outil visé par une étape (« existe-t-il, est-il permis
/// dans une recette ? »). Rend le motif du refus.
pub type StepCheck<'a> = &'a dyn Fn(&str) -> Result<(), String>;

/// Le catalogue : les règles (noms, doublons, versions, renforcement) au-dessus d'un
/// [`ToolRepo`]. Il se clone à bas prix : les clones partagent le même dépôt.
#[derive(Clone)]
pub struct Catalog {
    repo: Rc<dyn ToolRepo>,
    /// L'espace vectoriel branché, s'il y en a un. `None` : lexique seul, sans repli à signaler.
    embed: Option<Rc<dyn Embed>>,
    /// Cosinus minimal d'un voisin vectoriel ([`SEUIL_VECTORIEL`]).
    seuil: f64,
}

/// Un repli nommé : la recherche a tenté la liste vectorielle et ne l'a pas obtenue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Degrade {
    /// Seul le lexique a répondu ; `raison` dit pourquoi (vectorisation en échec, dimension
    /// fautive, estampille incomparable…).
    LexicalOnly { raison: String },
}

impl Degrade {
    /// La clé stable du repli, lisible par l'hôte.
    pub fn key(&self) -> &'static str {
        match self {
            Degrade::LexicalOnly { .. } => "lexical_only",
        }
    }
}

/// Le résultat détaillé d'une recherche : les outils, et le repli s'il y en a eu un.
#[derive(Clone, Debug, PartialEq)]
pub struct Recherche {
    pub hits: Vec<CatalogHit>,
    pub degraded: Option<Degrade>,
}

/// Le texte qu'on vectorise pour un outil : son nom, ses étiquettes, sa description.
fn texte_vectoriel(name: &str, tags: &[String], description: &str) -> String {
    format!("{name} {} {description}", tags.join(" "))
}

/// Un résultat vectoriel seul : sa pertinence lexicale est nulle, son score reste 0.
fn hit_de(record: &ToolRecord, score: f64) -> CatalogHit {
    let def = record.current();
    CatalogHit {
        name: record.name.clone(),
        version: def.version,
        description: def.description.clone(),
        score,
        reliability: def.stats.reliability(),
        uses: def.stats.uses,
        fragile: def.stats.fragile(),
    }
}

impl Default for Catalog {
    fn default() -> Self {
        Self::new()
    }
}

impl Catalog {
    /// Un catalogue en mémoire.
    pub fn new() -> Self {
        Self::with_repo(Rc::new(MemRepo::default()))
    }

    /// Un catalogue sur le dépôt de l'hôte.
    pub fn with_repo(repo: Rc<dyn ToolRepo>) -> Self {
        Self {
            repo,
            embed: None,
            seuil: SEUIL_VECTORIEL,
        }
    }

    /// Un catalogue dont la recherche ajoute une liste vectorielle, dans l'espace `embed`.
    /// `SansEmbed` (ou une estampille absente) = le lexique seul, exactement comme
    /// [`Catalog::with_repo`].
    pub fn with_embed(repo: Rc<dyn ToolRepo>, embed: Rc<dyn Embed>) -> Self {
        Self {
            repo,
            embed: Some(embed),
            seuil: SEUIL_VECTORIEL,
        }
    }

    /// Change le cosinus minimal d'un voisin vectoriel (voir [`SEUIL_VECTORIEL`]), ramené dans
    /// `0..=1`. Une valeur non finie est ignorée : un seuil illisible ne doit rien ouvrir.
    #[must_use]
    pub fn with_seuil_vectoriel(mut self, seuil: f64) -> Self {
        if seuil.is_finite() {
            self.seuil = seuil.clamp(0.0, 1.0);
        }
        self
    }

    /// Le vecteur d'un texte dans l'espace branché. `Ok(None)` : aucun espace branché. Un échec
    /// du fournisseur (`Err`) ne bloque jamais une écriture : il est rapporté ([`Ecrit`]).
    async fn vectoriser(&self, texte: &str) -> Result<Option<StoredVector>, String> {
        let Some(embed) = self.embed.as_ref() else {
            return Ok(None);
        };
        let Some(model) = embed.modele().cloned() else {
            return Ok(None);
        };
        if self.repo.atomic().is_none() {
            return Err("le dépôt ne fournit pas d'écriture conditionnelle".into());
        }
        match vecteur_dense(embed.as_ref(), texte).await {
            (Some(values), _) => Ok(Some(StoredVector { model, values })),
            (None, raison) => Err(raison.unwrap_or_else(|| "embedding sans vecteur".to_string())),
        }
    }

    fn espace_branche(&self) -> bool {
        self.embed.as_ref().is_some_and(|e| e.modele().is_some())
    }

    /// Garde le vecteur d'une version écrite ; rend pourquoi elle n'en a pas, le cas échéant.
    async fn garder(
        &self,
        name: &str,
        version: u32,
        vecteur: Result<Option<StoredVector>, String>,
    ) -> Option<String> {
        let vecteur = match vecteur {
            Ok(vecteur) => vecteur?,
            Err(raison) => return Some(raison),
        };
        match self.repo.store_vector(name, version, &vecteur).await {
            Ok(true) => None,
            Ok(false) => Some("le dépôt ne l'a pas gardé".to_string()),
            Err(raison) => Some(raison),
        }
    }

    /// Le dépôt sous-jacent.
    pub fn repo(&self) -> &Rc<dyn ToolRepo> {
        &self.repo
    }

    /// Nombre d'outils (actifs ou retirés).
    pub async fn len(&self) -> Result<usize, CatalogError> {
        self.repo.len().await.map_err(CatalogError::Storage)
    }

    pub async fn is_empty(&self) -> Result<bool, CatalogError> {
        self.repo.is_empty().await.map_err(CatalogError::Storage)
    }

    /// Nombre d'outils actifs.
    pub async fn active_len(&self) -> Result<usize, CatalogError> {
        self.repo.active_len().await.map_err(CatalogError::Storage)
    }

    /// L'enregistrement de `name`. `Ok(None)` : l'outil n'existe pas ; `Err` : le stockage n'a
    /// pas pu répondre — jamais confondu avec une absence.
    pub async fn get(&self, name: &str) -> Result<Option<ToolRecord>, CatalogError> {
        self.repo.get(name).await.map_err(CatalogError::Storage)
    }

    /// Les `n` outils actifs les plus récemment créés ou modifiés.
    pub async fn recent(&self, n: usize) -> Result<Vec<(String, u64)>, CatalogError> {
        self.repo.recent(n).await.map_err(CatalogError::Storage)
    }

    async fn with_steps(
        &self,
        hash: &str,
        except: Option<&str>,
    ) -> Result<Option<String>, CatalogError> {
        self.repo
            .active_with_steps(hash, except)
            .await
            .map_err(CatalogError::Storage)
    }

    /// Écrit `record` à condition que l'outil soit encore tel que `lu` (`None` : absent).
    async fn ecrire(
        &self,
        record: &ToolRecord,
        lu: Option<&ToolRecord>,
    ) -> Result<(), CatalogError> {
        let ecrit = match self.repo.atomic() {
            Some(port) => port
                .put_if(record, lu)
                .await
                .map_err(CatalogError::Storage)?,
            // Dépôt historique à écrivain unique : chemin lexical, sans attente d'Embed.
            None => {
                self.repo.put(record).await.map_err(CatalogError::Storage)?;
                true
            }
        };
        if ecrit {
            return Ok(());
        }
        Err(match (lu, self.get(&record.name).await?) {
            (None, Some(actuel)) => CatalogError::NameTaken {
                name: record.name.clone(),
                version: actuel.current().version,
            },
            (Some(lu), Some(actuel)) => conflit(lu, &actuel)
                .unwrap_or_else(|| CatalogError::Concurrent(record.name.clone())),
            _ => CatalogError::Concurrent(record.name.clone()),
        })
    }

    /// Relit après les attentes : version et état doivent être ceux de `lu`. Rend l'état FRAIS
    /// (les usages comptés entre-temps y sont), sur lequel bâtir l'écriture.
    async fn relire(&self, lu: &ToolRecord) -> Result<ToolRecord, CatalogError> {
        let actuel = self
            .get(&lu.name)
            .await?
            .ok_or_else(|| CatalogError::Unknown(lu.name.clone()))?;
        match conflit(lu, &actuel) {
            Some(refus) => Err(refus),
            None => Ok(actuel),
        }
    }

    // ----- création ---------------------------------------------------------------

    async fn verifier_creation(
        &self,
        name: &str,
        tags: &[String],
        description: &str,
        hash: &str,
        confirm_distinct: bool,
    ) -> Result<(), CatalogError> {
        if self.len().await? >= self.repo.capacity() {
            return Err(CatalogError::Full {
                capacity: self.repo.capacity(),
            });
        }
        if let Some(of) = self.with_steps(hash, None).await? {
            return Err(CatalogError::Duplicate { of });
        }
        if !confirm_distinct {
            let near = self.similar_to(name, tags, description).await?;
            if !near.is_empty() {
                return Err(CatalogError::Similar { candidates: near });
            }
        }
        Ok(())
    }

    /// Crée un outil (version 1), ou dit pourquoi pas.
    pub async fn create(
        &self,
        draft: ToolDraft,
        step_ok: StepCheck<'_>,
    ) -> Result<u32, CatalogError> {
        Ok(self.create_detailed(draft, step_ok).await?.version)
    }

    /// Comme [`Catalog::create`], et dit si la version est restée sans vecteur.
    pub async fn create_detailed(
        &self,
        draft: ToolDraft,
        step_ok: StepCheck<'_>,
    ) -> Result<Ecrit, CatalogError> {
        let name = draft.name.trim().to_string();
        check_name(&name)?;
        if let Some(existing) = self.get(&name).await? {
            return Err(CatalogError::NameTaken {
                name,
                version: existing.current().version,
            });
        }
        let description = check_description(&draft.description)?;
        check_parameters(&draft.parameters)?;
        let parameters = normalize_parameters(&draft.parameters);
        let tags = check_tags(&draft.tags)?;
        check_steps(&draft.steps, &parameters, step_ok)?;
        let hash = steps_hash(&draft.steps);
        self.verifier_creation(&name, &tags, &description, &hash, draft.confirm_distinct)
            .await?;
        let vecteur = self
            .vectoriser(&texte_vectoriel(&name, &tags, &description))
            .await;
        let seq = self.repo.tick().await.map_err(CatalogError::Storage)?;
        // Un autre outil a pu être créé pendant Embed : rejouer les gardes
        // dans le même ordre pour ne pas masquer un nom pris par un doublon.
        if self.espace_branche() {
            if let Some(existing) = self.get(&name).await? {
                return Err(CatalogError::NameTaken {
                    name,
                    version: existing.current().version,
                });
            }
            self.verifier_creation(&name, &tags, &description, &hash, draft.confirm_distinct)
                .await?;
        }
        let record = ToolRecord {
            name: name.clone(),
            versions: vec![ToolDef {
                version: 1,
                description,
                parameters,
                steps: draft.steps,
                steps_hash: hash,
                tags,
                note: "création".to_string(),
                seq,
                stats: ToolStats::default(),
            }],
            status: ToolStatus::Active,
            dropped: 0,
        };
        self.ecrire(&record, None).await?;
        let sans_vecteur = self.garder(&name, 1, vecteur).await;
        Ok(Ecrit {
            version: 1,
            sans_vecteur,
        })
    }

    // ----- édition ----------------------------------------------------------------

    /// Crée une version de `name` à partir de la version `expected_version`, qui doit
    /// être la courante. Rend la nouvelle version.
    pub async fn edit(
        &self,
        name: &str,
        expected_version: u32,
        change: ToolChange,
        step_ok: StepCheck<'_>,
    ) -> Result<u32, CatalogError> {
        Ok(self
            .edit_detailed(name, expected_version, change, step_ok)
            .await?
            .version)
    }

    /// Comme [`Catalog::edit`], et dit si la version est restée sans vecteur.
    pub async fn edit_detailed(
        &self,
        name: &str,
        expected_version: u32,
        change: ToolChange,
        step_ok: StepCheck<'_>,
    ) -> Result<Ecrit, CatalogError> {
        let record = self
            .get(name)
            .await?
            .ok_or_else(|| CatalogError::Unknown(name.to_string()))?;
        if !record.is_active() {
            return Err(CatalogError::Retired(name.to_string()));
        }
        let current = record.current().clone();
        if current.version != expected_version {
            return Err(CatalogError::Stale {
                name: name.to_string(),
                expected: expected_version,
                current: current.version,
            });
        }
        let description = match &change.description {
            Some(d) => check_description(d)?,
            None => current.description.clone(),
        };
        let parameters = match &change.parameters {
            Some(p) => {
                check_parameters(p)?;
                normalize_parameters(p)
            }
            None => current.parameters.clone(),
        };
        let tags = match &change.tags {
            Some(t) => check_tags(t)?,
            None => current.tags.clone(),
        };
        let steps = change
            .steps
            .clone()
            .unwrap_or_else(|| current.steps.clone());
        // Les étapes se revalident TOUJOURS : changer les paramètres peut rendre un
        // `{{x}}` orphelin, et l'hôte a pu retirer un outil depuis la création.
        check_steps(&steps, &parameters, step_ok)?;
        let hash = steps_hash(&steps);
        let candidate = ToolDef {
            version: current.version + 1,
            description,
            parameters,
            steps,
            steps_hash: hash.clone(),
            tags,
            note: clip(change.note.trim(), MAX_DESCRIPTION_CHARS),
            seq: 0,
            stats: ToolStats::default(),
        };
        if candidate.same_content(&current) {
            return Err(CatalogError::NothingChanged);
        }
        if let Some(of) = self.with_steps(&hash, Some(name)).await? {
            return Err(CatalogError::Duplicate { of });
        }
        // Une version nouvelle se re-vectorise : son texte (nom, étiquettes, description) peut avoir changé.
        let vecteur = self
            .vectoriser(&texte_vectoriel(
                name,
                &candidate.tags,
                &candidate.description,
            ))
            .await;
        let seq = self.repo.tick().await.map_err(CatalogError::Storage)?;
        if self.espace_branche()
            && let Some(of) = self.with_steps(&hash, Some(name)).await?
        {
            return Err(CatalogError::Duplicate { of });
        }
        let attendu = self.relire(&record).await?;
        let mut frais = attendu.clone();
        let version = push_version(&mut frais, ToolDef { seq, ..candidate });
        self.ecrire(&frais, Some(&attendu)).await?;
        let sans_vecteur = self.garder(name, version, vecteur).await;
        Ok(Ecrit {
            version,
            sans_vecteur,
        })
    }

    /// Crée une version qui COPIE `to_version`. L'historique n'est jamais réécrit ; un
    /// outil retiré ou endormi redevient actif, un brouillon reste un brouillon.
    pub async fn rollback(
        &self,
        name: &str,
        to_version: u32,
        expected_version: u32,
        step_ok: StepCheck<'_>,
    ) -> Result<u32, CatalogError> {
        Ok(self
            .rollback_detailed(name, to_version, expected_version, step_ok)
            .await?
            .version)
    }

    /// Comme [`Catalog::rollback`], et dit si la version est restée sans vecteur.
    pub async fn rollback_detailed(
        &self,
        name: &str,
        to_version: u32,
        expected_version: u32,
        step_ok: StepCheck<'_>,
    ) -> Result<Ecrit, CatalogError> {
        let record = self
            .get(name)
            .await?
            .ok_or_else(|| CatalogError::Unknown(name.to_string()))?;
        let current = record.current().clone();
        if current.version != expected_version {
            return Err(CatalogError::Stale {
                name: name.to_string(),
                expected: expected_version,
                current: current.version,
            });
        }
        let old = record
            .version(to_version)
            .ok_or_else(|| CatalogError::UnknownVersion {
                name: name.to_string(),
                version: to_version,
            })?
            .clone();
        if old.same_content(&current) && record.is_active() {
            return Err(CatalogError::NothingChanged);
        }
        check_steps(&old.steps, &old.parameters, step_ok)?;
        let hash = steps_hash(&old.steps);
        if let Some(of) = self.with_steps(&hash, Some(name)).await? {
            return Err(CatalogError::Duplicate { of });
        }
        // Le retour COPIE le vecteur de la version copiée : pas de nouvel appel au fournisseur.
        let vecteur = self
            .repo
            .get_vector(name, to_version)
            .await
            .map_err(CatalogError::Storage)?;
        let seq = self.repo.tick().await.map_err(CatalogError::Storage)?;
        if let Some(of) = self.with_steps(&hash, Some(name)).await? {
            return Err(CatalogError::Duplicate { of });
        }
        let vecteur = match vecteur {
            None if self.espace_branche() => {
                Err("la version copiée n'a pas de vecteur".to_string())
            }
            vecteur => Ok(vecteur),
        };
        let attendu = self.relire(&record).await?;
        let mut frais = attendu.clone();
        let version = push_version(
            &mut frais,
            ToolDef {
                version: current.version + 1,
                steps_hash: hash,
                note: format!("retour à la v{to_version}"),
                seq,
                stats: ToolStats::default(),
                ..old
            },
        );
        // Un brouillon (Proposé) reste un brouillon : un retour arrière ne l'annonce pas. Un outil
        // retiré ou endormi redevient actif.
        if frais.status != ToolStatus::Proposed {
            frais.status = ToolStatus::Active;
        }
        self.ecrire(&frais, Some(&attendu)).await?;
        let sans_vecteur = self.garder(name, version, vecteur).await;
        Ok(Ecrit {
            version,
            sans_vecteur,
        })
    }

    /// Retire un outil du catalogue actif (jamais supprimé : son historique reste lisible).
    pub async fn retire(
        &self,
        name: &str,
        reason: &str,
        replaced_by: Option<&str>,
    ) -> Result<(), CatalogError> {
        let record = self
            .get(name)
            .await?
            .ok_or_else(|| CatalogError::Unknown(name.to_string()))?;
        if !record.is_active() {
            return Err(CatalogError::Retired(name.to_string()));
        }
        if let Some(other) = replaced_by {
            match self.get(other).await? {
                Some(r) if r.is_active() && other != name => {}
                _ => return Err(CatalogError::Unknown(other.to_string())),
            }
        }
        let attendu = self.relire(&record).await?;
        let mut retire = attendu.clone();
        retire.status = ToolStatus::Retired {
            reason: clip(reason.trim(), MAX_DESCRIPTION_CHARS),
            replaced_by: replaced_by.map(str::to_string),
        };
        self.ecrire(&retire, Some(&attendu)).await
    }

    // ----- renforcement -----------------------------------------------------------

    /// Compte un appel de `name` en `version`. Un outil ou une version inconnus (sortis du
    /// plafond) ne comptent pour personne : rien n'est inventé. **Au mieux** : un échec du
    /// stockage est ignoré, le renforcement est un avis et non une vérité à protéger.
    pub async fn record_use(&self, name: &str, version: u32, usage: Usage) {
        let Ok(Some(attendu)) = self.repo.get(name).await else {
            return;
        };
        let Ok(tick) = self.repo.tick().await else {
            return;
        };
        let mut record = attendu.clone();
        let Some(def) = record.versions.iter_mut().find(|d| d.version == version) else {
            return;
        };
        def.stats.uses = def.stats.uses.saturating_add(1);
        match usage {
            Usage::Ok => def.stats.ok = def.stats.ok.saturating_add(1),
            Usage::Failed => def.stats.failed = def.stats.failed.saturating_add(1),
            Usage::Refused => def.stats.refused = def.stats.refused.saturating_add(1),
        }
        def.stats.last_used = tick;
        // Conditionnel : compter un usage ne doit annuler ni un retrait ni une version.
        let _ = self.ecrire(&record, Some(&attendu)).await;
    }

    // ----- recherche --------------------------------------------------------------

    /// Les `limit` meilleurs outils ACTIFS pour `query`, du plus pertinent au moins.
    ///
    /// Le dépôt propose des candidats ([`ToolRepo::candidates`]) ; le catalogue les reclasse
    /// par `pertinence × (0,75 + 0,25 × fiabilité)` : à pertinence égale, un outil qui réussit
    /// passe devant un outil qui échoue. La pertinence seule est rendue dans
    /// [`CatalogHit::score`]. Le coût ne dépend pas de la taille du catalogue, seulement du
    /// nombre de candidats (au plus 200).
    pub async fn search(&self, query: &str, limit: usize) -> Result<Vec<CatalogHit>, CatalogError> {
        Ok(self.search_detailed(query, limit).await?.hits)
    }

    /// Comme [`Catalog::search`], et dit si la liste vectorielle a manqué ([`Degrade`]).
    ///
    /// Sans espace branché (ou estampille absente), c'est le lexique d'avant, à l'identique, sans
    /// repli. Avec un espace : la requête est vectorisée D'ABORD, puis les deux listes de noms
    /// sont demandées au dépôt, puis les enregistrements sont lus UNE fois et les deux classements
    /// sont calculés sur ce même instantané — un voisin dont la version n'est plus la courante,
    /// un outil inactif ou un cosinus sous le seuil n'y entrent pas. Fusion RRF (voir la doc du
    /// module). Un outil vectoriel seul a un score de pertinence lexical de 0. Toute défaillance
    /// vectorielle (capacité absente, vectorisation, dimension, estampille) retombe sur le
    /// lexique, NOMMÉE.
    ///
    /// L'instantané porte sur les candidats déjà proposés, pas sur tout le catalogue : un outil
    /// apparu après la sélection peut n'être visible qu'à la prochaine recherche.
    pub async fn search_detailed(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Recherche, CatalogError> {
        if limit == 0 {
            return Ok(Recherche {
                hits: Vec::new(),
                degraded: None,
            });
        }
        let k = limit.saturating_mul(4).clamp(20, 200);
        let espace = self
            .embed
            .clone()
            .and_then(|e| e.modele().cloned().map(|m| (e, m)));

        let (Some((embed, modele)), Some(port)) = (&espace, self.repo.atomic()) else {
            // Le chemin historique ne demande aucune nouvelle méthode au dépôt.
            let mut records = Vec::new();
            for name in self
                .repo
                .candidates(query, k)
                .await
                .map_err(CatalogError::Storage)?
            {
                if let Some(record) = self.get(&name).await?
                    && record.is_active()
                {
                    records.push(record);
                }
            }
            return Ok(Recherche {
                hits: rank(&records.iter().collect::<Vec<_>>(), query, limit),
                degraded: espace.map(|_| Degrade::LexicalOnly {
                    raison: "le dépôt ne fournit pas d'instantané pour la recherche vectorielle"
                        .into(),
                }),
            });
        };
        let (vecteur, raison) = vecteur_dense(embed.as_ref(), query).await;
        let lexicaux = self
            .repo
            .candidates(query, k)
            .await
            .map_err(CatalogError::Storage)?;
        let (voisins, repli) = match vecteur {
            Some(vecteur) => match self.repo.semantic_neighbors(&vecteur, modele, k).await {
                Ok(Some(voisins)) => (voisins, None),
                Ok(None) => (
                    Vec::new(),
                    Some("le dépôt n'a pas de recherche vectorielle".into()),
                ),
                Err(raison) => (Vec::new(), Some(raison)),
            },
            None => (
                Vec::new(),
                Some(raison.unwrap_or_else(|| "embedding sans vecteur".into())),
            ),
        };

        // L'instantané : lu après les deux listes, il sert aux deux classements.
        let noms: Vec<String> = lexicaux
            .iter()
            .chain(voisins.iter().map(|v| &v.name))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .cloned()
            .collect();
        let instantane: BTreeMap<_, _> = port
            .get_many(&noms)
            .await
            .map_err(CatalogError::Storage)?
            .into_iter()
            .filter(ToolRecord::is_active)
            .map(|r| (r.name.clone(), r))
            .collect();
        let mut refs: Vec<&ToolRecord> =
            lexicaux.iter().filter_map(|n| instantane.get(n)).collect();
        let mut vus: BTreeSet<&str> = BTreeSet::new();
        refs.retain(|r| vus.insert(r.name.as_str()));
        let lexique = rank(&refs, query, refs.len());
        if let Some(raison) = repli {
            return Ok(Recherche {
                hits: lexique.into_iter().take(limit).collect(),
                degraded: Some(Degrade::LexicalOnly { raison }),
            });
        }

        let noms_lexicaux: Vec<&str> = lexique.iter().map(|h| h.name.as_str()).collect();
        let noms_vectoriels: Vec<&str> = voisins
            .iter()
            .filter(|v| v.similarite.is_finite() && v.similarite >= self.seuil)
            .filter(|v| {
                instantane
                    .get(&v.name)
                    .is_some_and(|r| r.current().version == v.version)
            })
            .map(|v| v.name.as_str())
            .collect();
        let hits = fusionner(&noms_lexicaux, &noms_vectoriels)
            .into_iter()
            .take(limit)
            .filter_map(|nom| {
                lexique
                    .iter()
                    .find(|h| h.name == nom)
                    .cloned()
                    .or_else(|| instantane.get(nom).map(|r| hit_de(r, 0.0)))
            })
            .collect();
        Ok(Recherche {
            hits,
            degraded: None,
        })
    }

    /// Les outils actifs proches d'une description (cosinus brut, sans idf), jusqu'à trois.
    /// Seuls les candidats du dépôt sont comparés : jamais tout le catalogue.
    async fn similar_to(
        &self,
        name: &str,
        tags: &[String],
        description: &str,
    ) -> Result<Vec<(String, u8)>, CatalogError> {
        let candidate = doc_vector(name, tags, description);
        let query = format!("{name} {} {description}", tags.join(" "));
        let mut near: Vec<(String, f64)> = Vec::new();
        for n in self
            .repo
            .candidates(&query, 50)
            .await
            .map_err(CatalogError::Storage)?
        {
            let Some(r) = self.get(&n).await? else {
                continue;
            };
            if !r.is_active() {
                continue;
            }
            let d = r.current();
            let score = cosine(&candidate, &doc_vector(&r.name, &d.tags, &d.description));
            if score >= SIMILAR_MIN {
                near.push((r.name.clone(), score));
            }
        }
        near.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        Ok(near
            .into_iter()
            .take(3)
            .map(|(n, s)| (n, (s * 100.0).round() as u8))
            .collect())
    }
}

/// Ce qui, entre `lu` et `actuel`, interdit d'écrire : un retrait, une autre version, un autre
/// état. `None` : rien (les compteurs d'usage, eux, peuvent avoir bougé).
fn conflit(lu: &ToolRecord, actuel: &ToolRecord) -> Option<CatalogError> {
    let name = lu.name.clone();
    let change = actuel.status != lu.status;
    if change && matches!(actuel.status, ToolStatus::Retired { .. }) {
        return Some(CatalogError::Retired(name));
    }
    let (expected, current) = (lu.current().version, actuel.current().version);
    if expected != current {
        return Some(CatalogError::Stale {
            name,
            expected,
            current,
        });
    }
    change.then_some(CatalogError::Concurrent(name))
}

/// La fusion RRF de deux listes de noms classées : rang à partir de 1, un doublon ne consomme pas
/// de rang. Les scores sont comparés en fractions entières (aucun arrondi) ; à égalité, le nom.
fn fusionner<'a>(lexique: &[&'a str], vecteurs: &[&'a str]) -> Vec<&'a str> {
    // nom → (numérateur, dénominateur) de la somme des `poids / (RRF_K + rang)`.
    let mut scores: BTreeMap<&str, (u128, u128)> = BTreeMap::new();
    for (liste, poids) in [(lexique, LEXICAL_EXACT), (vecteurs, VECTORIEL_EXACT)] {
        let mut vus: BTreeSet<&str> = BTreeSet::new();
        for nom in liste {
            if !vus.insert(nom) {
                continue;
            }
            let (poids, rang) = (u128::from(poids), u128::from(K_EXACT) + vus.len() as u128);
            let (num, den) = scores.entry(nom).or_insert((0, 1));
            (*num, *den) = (*num * rang + poids * *den, *den * rang);
        }
    }
    let mut classes: Vec<(&str, (u128, u128))> = scores.into_iter().collect();
    classes
        .sort_by(|(a, (na, da)), (b, (nb, db))| (nb * da).cmp(&(na * db)).then_with(|| a.cmp(b)));
    classes.into_iter().map(|(nom, _)| nom).collect()
}

/// Ajoute une version à un enregistrement ; au-delà de [`MAX_VERSIONS`], la plus ancienne
/// sort (la courante jamais).
fn push_version(record: &mut ToolRecord, def: ToolDef) -> u32 {
    let version = def.version;
    record.versions.push(def);
    while record.versions.len() > MAX_VERSIONS {
        record.versions.remove(0);
        record.dropped += 1;
    }
    version
}

/// Classe des enregistrements pour `query` : cosinus pondéré (nom ×3, étiquettes ×2,
/// description ×1) avec idf calculé sur CES enregistrements, puis fiabilité.
fn rank(records: &[&ToolRecord], query: &str, limit: usize) -> Vec<CatalogHit> {
    let q_tokens = tokens(query);
    if q_tokens.is_empty() || limit == 0 || records.is_empty() {
        return Vec::new();
    }
    let docs: Vec<(&ToolRecord, BTreeMap<String, f64>)> = records
        .iter()
        .map(|r| {
            let d = r.current();
            (*r, doc_vector(&r.name, &d.tags, &d.description))
        })
        .collect();
    let n = docs.len() as f64;
    let mut df: BTreeMap<&str, f64> = BTreeMap::new();
    for (_, v) in &docs {
        for t in v.keys() {
            *df.entry(t.as_str()).or_insert(0.0) += 1.0;
        }
    }
    let idf = |t: &str| (1.0 + n / df.get(t).copied().unwrap_or(1.0)).ln();
    let mut q: BTreeMap<String, f64> = BTreeMap::new();
    for t in &q_tokens {
        *q.entry(t.clone()).or_insert(0.0) += 1.0;
    }
    let q: BTreeMap<String, f64> = q
        .into_iter()
        .filter(|(t, _)| df.contains_key(t.as_str()))
        .map(|(t, w)| {
            let weight = w * idf(&t);
            (t, weight)
        })
        .collect();
    if q.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<(f64, u64, CatalogHit)> = docs
        .iter()
        .filter_map(|(record, vector)| {
            let weighted: BTreeMap<String, f64> = vector
                .iter()
                .map(|(t, w)| (t.clone(), w * idf(t)))
                .collect();
            let score = cosine(&q, &weighted);
            if score < SEARCH_MIN {
                return None;
            }
            let def = record.current();
            let reliability = def.stats.reliability();
            Some((
                score * (0.75 + 0.25 * reliability),
                def.stats.last_used.max(def.seq),
                CatalogHit {
                    name: record.name.clone(),
                    version: def.version,
                    description: def.description.clone(),
                    score,
                    reliability,
                    uses: def.stats.uses,
                    fragile: def.stats.fragile(),
                },
            ))
        })
        .collect();
    hits.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(b.1.cmp(&a.1))
            .then(a.2.name.cmp(&b.2.name))
    });
    hits.into_iter().take(limit).map(|(_, _, h)| h).collect()
}

/// L'empreinte d'une recette : SHA-256 (hex) de sa forme canonique (clés triées, `null`
/// d'arguments = objet vide). Deux recettes de même comportement ont la même empreinte,
/// quel que soit l'ordre des clés ; c'est ce qui permet au dépôt de trouver un doublon par
/// PROPRIÉTÉ au lieu de comparer toutes les recettes.
pub fn steps_hash(steps: &[RecipeStep]) -> String {
    let mut out = String::from("[");
    for (i, step) in steps.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&serde_json::to_string(&step.tool).unwrap_or_default());
        out.push(':');
        if step.args.is_null() {
            out.push_str("{}");
        } else {
            canonical_json(&step.args, &mut out);
        }
        // Un pas d'enchaînement fait partie de la définition : deux recettes qui ne diffèrent que
        // par lui ne sont pas des doublons. Absent, l'empreinte est celle d'avant.
        if let Some(pipeline) = &step.pipeline {
            out.push_str("|pipeline:");
            canonical_json(pipeline, &mut out);
        }
    }
    out.push(']');
    crate::session::out_hash(&out)
}

/// JSON canonique : clés d'objet triées récursivement. Ne dépend pas de la feature
/// `preserve_order` de `serde_json`, qu'un autre crate du graphe peut activer.
pub(crate) fn canonical_json(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, key) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).unwrap_or_default());
                out.push(':');
                canonical_json(&map[key], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical_json(item, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

// ----- validation -----------------------------------------------------------------

fn check_name(name: &str) -> Result<(), CatalogError> {
    let ok_len = (MIN_NAME_CHARS..=MAX_NAME_CHARS).contains(&name.chars().count());
    let mut chars = name.chars();
    let ok_first = chars.next().is_some_and(|c| c.is_ascii_lowercase());
    let ok_rest = name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if ok_len && ok_first && ok_rest {
        Ok(())
    } else {
        Err(CatalogError::BadName(format!(
            "{MIN_NAME_CHARS} à {MAX_NAME_CHARS} caractères, une minuscule d'abord, puis \
             minuscules, chiffres ou « _ » (reçu « {} »)",
            clip(name, 60)
        )))
    }
}

fn check_description(description: &str) -> Result<String, CatalogError> {
    let d = description.trim();
    if d.is_empty() {
        return Err(CatalogError::BadDescription(
            "une description est nécessaire : c'est ce que la recherche lit".to_string(),
        ));
    }
    if d.chars().count() > MAX_DESCRIPTION_CHARS {
        return Err(CatalogError::BadDescription(format!(
            "plus de {MAX_DESCRIPTION_CHARS} caractères : elle est relue à chaque tour"
        )));
    }
    Ok(d.to_string())
}

fn check_tags(tags: &[String]) -> Result<Vec<String>, CatalogError> {
    let mut out: Vec<String> = Vec::new();
    for tag in tags {
        let t = tag.trim().to_lowercase();
        if t.is_empty() {
            continue;
        }
        if t.chars().count() > MAX_TAG_CHARS
            || !t
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
        {
            return Err(CatalogError::BadTags(format!(
                "« {} » : {MAX_TAG_CHARS} caractères au plus, minuscules, chiffres, « _ » ou « - »",
                clip(&t, 40)
            )));
        }
        if !out.contains(&t) {
            out.push(t);
        }
    }
    if out.len() > MAX_TAGS {
        return Err(CatalogError::BadTags(format!(
            "plus de {MAX_TAGS} étiquettes"
        )));
    }
    Ok(out)
}

const PARAM_TYPES: [&str; 6] = ["string", "integer", "number", "boolean", "array", "object"];

fn check_parameters(parameters: &Value) -> Result<(), CatalogError> {
    let bad = |why: &str| Err(CatalogError::BadParameters(why.to_string()));
    let Some(obj) = parameters.as_object() else {
        return bad("un objet `{\"type\":\"object\",\"properties\":{…}}` est attendu");
    };
    if obj.get("type").and_then(Value::as_str) != Some("object") {
        return bad("`type` doit valoir \"object\"");
    }
    let Some(props) = obj.get("properties").and_then(Value::as_object) else {
        return bad("`properties` doit être un objet (vide si l'outil n'a aucun paramètre)");
    };
    if props.len() > MAX_PARAMS {
        return Err(CatalogError::BadParameters(format!(
            "plus de {MAX_PARAMS} paramètres"
        )));
    }
    for (key, spec) in props {
        let valid_key = !key.is_empty()
            && key.chars().next().is_some_and(|c| c.is_ascii_lowercase())
            && key
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if !valid_key {
            return Err(CatalogError::BadParameters(format!(
                "nom de paramètre « {} » : minuscules, chiffres, « _ »",
                clip(key, 40)
            )));
        }
        let kind = spec.get("type").and_then(Value::as_str).unwrap_or("");
        if !PARAM_TYPES.contains(&kind) {
            return Err(CatalogError::BadParameters(format!(
                "paramètre « {key} » : `type` parmi {}",
                PARAM_TYPES.join(", ")
            )));
        }
    }
    if let Some(required) = obj.get("required") {
        let Some(list) = required.as_array() else {
            return bad("`required` doit être une liste de noms");
        };
        for r in list {
            match r.as_str() {
                Some(name) if props.contains_key(name) => {}
                _ => return bad("`required` ne nomme que des paramètres déclarés"),
            }
        }
    }
    if parameters.to_string().len() > MAX_SCHEMA_BYTES {
        return Err(CatalogError::BadParameters(format!(
            "schéma de plus de {MAX_SCHEMA_BYTES} octets"
        )));
    }
    Ok(())
}

/// Le schéma tel qu'il est RANGÉ, validé et annoncé : `type`, `properties` réduites à leur
/// `type`, `required`. Tout le reste (`description` d'un paramètre, `enum`, clés inconnues)
/// disparaît : ce texte d'auteur entrerait dans la liste d'outils sans passer par le
/// conteneur non fiable. Le sens d'un paramètre se dit dans la description de l'OUTIL.
fn normalize_parameters(parameters: &Value) -> Value {
    let props: serde_json::Map<String, Value> = parameters
        .get("properties")
        .and_then(Value::as_object)
        .map(|p| {
            p.iter()
                .map(|(k, v)| {
                    let kind = v.get("type").and_then(Value::as_str).unwrap_or("string");
                    (k.clone(), serde_json::json!({ "type": kind }))
                })
                .collect()
        })
        .unwrap_or_default();
    let required: Vec<Value> = parameters
        .get("required")
        .and_then(Value::as_array)
        .map(|r| r.iter().filter(|n| n.is_string()).cloned().collect())
        .unwrap_or_default();
    serde_json::json!({ "type": "object", "properties": props, "required": required })
}

pub(crate) fn check_steps(
    steps: &[RecipeStep],
    parameters: &Value,
    step_ok: StepCheck<'_>,
) -> Result<(), CatalogError> {
    if steps.is_empty() {
        return Err(CatalogError::BadSteps(
            "au moins une étape : un outil sans étape ne fait rien".to_string(),
        ));
    }
    if steps.len() > MAX_STEPS {
        return Err(CatalogError::BadSteps(format!(
            "{} étapes, au plus {MAX_STEPS} : découpe en deux outils",
            steps.len()
        )));
    }
    let declared: BTreeSet<&str> = parameters
        .get("properties")
        .and_then(Value::as_object)
        .map(|p| p.keys().map(String::as_str).collect())
        .unwrap_or_default();
    let mut used: BTreeSet<String> = BTreeSet::new();
    for (i, step) in steps.iter().enumerate() {
        step_ok(&step.tool).map_err(|why| {
            CatalogError::BadSteps(format!("étape {} « {} » : {why}", i + 1, step.tool))
        })?;
        if step.pipeline.is_some() {
            return Err(CatalogError::BadSteps(format!(
                "étape {} : un pas d'enchaînement (pipeline) n'est pas encore exécutable",
                i + 1
            )));
        }
        if !(step.args.is_null() || step.args.is_object()) {
            return Err(CatalogError::BadSteps(format!(
                "étape {} : `args` est un objet",
                i + 1
            )));
        }
        placeholders(&step.args, &mut used)
            .map_err(|why| CatalogError::BadSteps(format!("étape {} : {why}", i + 1)))?;
        if step.args.to_string().len() > MAX_STEP_ARGS_BYTES {
            return Err(CatalogError::BadSteps(format!(
                "étape {} : arguments de plus de {MAX_STEP_ARGS_BYTES} octets",
                i + 1
            )));
        }
    }
    if let Some(orphan) = used.iter().find(|p| !declared.contains(p.as_str())) {
        return Err(CatalogError::BadSteps(format!(
            "« {{{{{orphan}}}}} » n'est pas un paramètre de l'outil (paramètres : {})",
            if declared.is_empty() {
                "aucun".to_string()
            } else {
                declared.iter().copied().collect::<Vec<_>>().join(", ")
            }
        )));
    }
    Ok(())
}

// ----- paramètres : substitution et validation d'appel ----------------------------

/// Les noms `{{x}}` d'un arbre JSON. Une accolade ouverte sans fermeture, ou un nom
/// invalide, est une erreur : un `{{` qui n'en est pas un partirait tel quel vers l'outil.
fn placeholders(value: &Value, out: &mut BTreeSet<String>) -> Result<(), String> {
    match value {
        Value::String(s) => {
            let mut rest = s.as_str();
            while let Some(start) = rest.find("{{") {
                let after = &rest[start + 2..];
                let Some(end) = after.find("}}") else {
                    return Err("« {{ » sans « }} »".to_string());
                };
                let name = after[..end].trim();
                let valid = !name.is_empty()
                    && name.chars().next().is_some_and(|c| c.is_ascii_lowercase())
                    && name
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
                if !valid {
                    return Err(format!(
                        "« {{{{{}}}}} » : un nom de paramètre est attendu",
                        clip(name, 40)
                    ));
                }
                out.insert(name.to_string());
                rest = &after[end + 2..];
            }
            Ok(())
        }
        Value::Array(items) => items.iter().try_for_each(|v| placeholders(v, out)),
        Value::Object(map) => map.values().try_for_each(|v| placeholders(v, out)),
        _ => Ok(()),
    }
}

/// Remplace les `{{x}}` par les paramètres de l'appel.
///
/// Une chaîne qui est EXACTEMENT `{{x}}` reprend la valeur typée du paramètre ; ailleurs
/// elle s'intercale en texte. Un paramètre optionnel absent retire la clé (ou l'élément)
/// au lieu d'envoyer `null` : un outil qui reçoit `"limit": null` ne lit pas un défaut.
pub fn render_args(template: &Value, call: &Value) -> Result<Value, String> {
    let rendered = render(template, call).unwrap_or(Value::Null);
    let out = if rendered.is_null() {
        Value::Object(serde_json::Map::new())
    } else {
        rendered
    };
    if out.to_string().len() > MAX_STEP_ARGS_BYTES {
        return Err(format!(
            "arguments de plus de {MAX_STEP_ARGS_BYTES} octets après substitution"
        ));
    }
    Ok(out)
}

fn render(template: &Value, call: &Value) -> Option<Value> {
    match template {
        Value::String(s) => {
            let t = s.trim();
            if t.starts_with("{{") && t.ends_with("}}") && t.matches("{{").count() == 1 {
                let name = t[2..t.len() - 2].trim();
                return call.get(name).filter(|v| !v.is_null()).cloned();
            }
            let mut out = String::new();
            let mut rest = s.as_str();
            while let Some(start) = rest.find("{{") {
                out.push_str(&rest[..start]);
                let after = &rest[start + 2..];
                let Some(end) = after.find("}}") else {
                    out.push_str(&rest[start..]);
                    rest = "";
                    break;
                };
                if let Some(v) = call.get(after[..end].trim()) {
                    match v {
                        Value::String(text) => out.push_str(text),
                        Value::Null => {}
                        other => out.push_str(&other.to_string()),
                    }
                }
                rest = &after[end + 2..];
            }
            out.push_str(rest);
            Some(Value::String(out))
        }
        Value::Array(items) => Some(Value::Array(
            items.iter().filter_map(|v| render(v, call)).collect(),
        )),
        Value::Object(map) => Some(Value::Object(
            map.iter()
                .filter_map(|(k, v)| render(v, call).map(|r| (k.clone(), r)))
                .collect(),
        )),
        other => Some(other.clone()),
    }
}

/// Vérifie les arguments d'un appel contre le schéma de l'outil : un objet, les `required`
/// présents, aucune clé inconnue, chaque type respecté. Rend le motif du refus.
pub fn validate_args(parameters: &Value, args: &Value) -> Result<(), String> {
    let empty = serde_json::Map::new();
    let given = match args {
        Value::Null => &empty,
        Value::Object(map) => map,
        _ => return Err("les arguments doivent former un objet".to_string()),
    };
    let props = parameters
        .get("properties")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    if let Some(unknown) = given.keys().find(|k| !props.contains_key(k.as_str())) {
        return Err(format!("paramètre inconnu « {} »", clip(unknown, 40)));
    }
    if let Some(required) = parameters.get("required").and_then(Value::as_array) {
        for name in required.iter().filter_map(Value::as_str) {
            if given.get(name).is_none_or(Value::is_null) {
                return Err(format!("paramètre « {name} » manquant"));
            }
        }
    }
    for (key, value) in given {
        if value.is_null() {
            continue;
        }
        let kind = props
            .get(key)
            .and_then(|s| s.get("type"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let fits = match kind {
            "string" => value.is_string(),
            "integer" => value.is_i64() || value.is_u64(),
            "number" => value.is_number(),
            "boolean" => value.is_boolean(),
            "array" => value.is_array(),
            "object" => value.is_object(),
            _ => false,
        };
        if !fits {
            return Err(format!("paramètre « {key} » : attendu {kind}"));
        }
    }
    Ok(())
}

// ----- texte : jetons et similarité ------------------------------------------------

const STOP: [&str; 24] = [
    "le", "la", "les", "un", "une", "des", "du", "de", "et", "ou", "au", "aux", "en", "pour",
    "the", "an", "of", "to", "for", "and", "or", "in", "on", "with",
];

fn fold(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ä' => 'a',
        'ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'ö' | 'œ' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        other => other,
    }
}

/// Jetons d'un texte : minuscules, sans accents, mots vides retirés, pluriel simple en `s`
/// retiré. Volontairement rudimentaire : il doit être prévisible, pas linguistique.
pub(crate) fn tokens(text: &str) -> Vec<String> {
    let flat: String = text.to_lowercase().chars().map(fold).collect();
    flat.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| t.len() >= 2 && !STOP.contains(t))
        .map(|t| {
            if t.len() > 4 && t.ends_with('s') {
                t[..t.len() - 1].to_string()
            } else {
                t.to_string()
            }
        })
        .collect()
}

/// Vecteur pondéré d'un outil : nom ×3, étiquettes ×2, description ×1.
fn doc_vector(name: &str, tags: &[String], description: &str) -> BTreeMap<String, f64> {
    let mut v: BTreeMap<String, f64> = BTreeMap::new();
    for t in tokens(name) {
        *v.entry(t).or_insert(0.0) += 3.0;
    }
    for tag in tags {
        for t in tokens(tag) {
            *v.entry(t).or_insert(0.0) += 2.0;
        }
    }
    for t in tokens(description) {
        *v.entry(t).or_insert(0.0) += 1.0;
    }
    v
}

fn cosine(a: &BTreeMap<String, f64>, b: &BTreeMap<String, f64>) -> f64 {
    let dot: f64 = a
        .iter()
        .filter_map(|(t, wa)| b.get(t).map(|wb| wa * wb))
        .sum();
    let norm = |m: &BTreeMap<String, f64>| m.values().map(|w| w * w).sum::<f64>().sqrt();
    let (na, nb) = (norm(a), norm(b));
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na * nb)
    }
}

/// Tronque à `max` caractères, avec « … » quand on coupe.
pub(crate) fn clip(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        None => text.to_string(),
        Some((byte, _)) => format!("{}…", &text[..byte]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use futures::executor::block_on;

    /// Une façade SYNCHRONE du catalogue (asynchrone) : les tests gardent leur forme.
    #[derive(Clone)]
    struct C(Catalog);

    impl C {
        fn new() -> Self {
            C(Catalog::new())
        }
        fn with_repo(repo: Rc<dyn ToolRepo>) -> Self {
            C(Catalog::with_repo(repo))
        }
        fn create(&self, d: ToolDraft, check: StepCheck<'_>) -> Result<u32, CatalogError> {
            block_on(self.0.create(d, check))
        }
        fn edit(
            &self,
            n: &str,
            v: u32,
            c: ToolChange,
            check: StepCheck<'_>,
        ) -> Result<u32, CatalogError> {
            block_on(self.0.edit(n, v, c, check))
        }
        fn rollback(
            &self,
            n: &str,
            to: u32,
            v: u32,
            check: StepCheck<'_>,
        ) -> Result<u32, CatalogError> {
            block_on(self.0.rollback(n, to, v, check))
        }
        fn retire(&self, n: &str, r: &str, by: Option<&str>) -> Result<(), CatalogError> {
            block_on(self.0.retire(n, r, by))
        }
        fn record_use(&self, n: &str, v: u32, u: Usage) {
            block_on(self.0.record_use(n, v, u))
        }
        fn search(&self, q: &str, limit: usize) -> Vec<CatalogHit> {
            block_on(self.0.search(q, limit)).unwrap()
        }
        fn get(&self, n: &str) -> Option<ToolRecord> {
            block_on(self.0.get(n)).unwrap()
        }
        fn len(&self) -> usize {
            block_on(self.0.len()).unwrap()
        }
    }
    use serde_json::json;

    fn any_tool(_: &str) -> Result<(), String> {
        Ok(())
    }

    fn schema(props: &[&str]) -> Value {
        let properties: serde_json::Map<String, Value> = props
            .iter()
            .map(|p| ((*p).to_string(), json!({"type": "string"})))
            .collect();
        json!({"type": "object", "properties": properties, "required": props})
    }

    fn draft(name: &str, description: &str, tool: &str, arg: &str) -> ToolDraft {
        ToolDraft {
            name: name.to_string(),
            description: description.to_string(),
            parameters: schema(&["x"]),
            steps: vec![RecipeStep {
                tool: tool.to_string(),
                args: json!({ arg: "{{x}}" }),
                pipeline: None,
            }],
            tags: vec![],
            confirm_distinct: false,
        }
    }

    #[test]
    fn creer_un_nom_pris_est_refuse_et_designe_l_edition() {
        let c = C::new();
        c.create(
            draft(
                "ouvrir_taches",
                "Liste les tâches ouvertes",
                "t/list",
                "plan",
            ),
            &any_tool,
        )
        .unwrap();
        let err = c
            .create(
                draft("ouvrir_taches", "autre chose", "t/other", "id"),
                &any_tool,
            )
            .unwrap_err();
        assert_eq!(err.code(), "name_taken");
        assert!(err.to_string().contains("action=edit"), "{err}");
    }

    #[test]
    fn une_recette_identique_est_refusee_sous_un_autre_nom_meme_confirmee() {
        let c = C::new();
        c.create(
            draft("alpha_un", "Premier outil de listing", "t/list", "plan"),
            &any_tool,
        )
        .unwrap();
        let mut d = draft("beta_deux", "Tout autre vocabulaire ici", "t/list", "plan");
        assert_eq!(
            c.create(d.clone(), &any_tool).unwrap_err().code(),
            "duplicate"
        );
        d.confirm_distinct = true;
        assert_eq!(
            c.create(d, &any_tool).unwrap_err().code(),
            "duplicate",
            "la confirmation ne lève pas une recette identique"
        );
    }

    #[test]
    fn un_outil_proche_est_refuse_avec_ses_proches_et_la_confirmation_le_leve() {
        let c = C::new();
        c.create(
            draft(
                "list_open_tasks",
                "Liste les tâches ouvertes du plan",
                "t/list",
                "plan",
            ),
            &any_tool,
        )
        .unwrap();
        let near = draft(
            "show_open_tasks",
            "Affiche les tâches ouvertes du plan",
            "t/show",
            "plan",
        );
        let err = c.create(near.clone(), &any_tool).unwrap_err();
        let CatalogError::Similar { candidates } = &err else {
            panic!("attendu Similar, reçu {err:?}")
        };
        assert_eq!(candidates[0].0, "list_open_tasks");
        assert!(candidates[0].1 >= 60, "{candidates:?}");
        let mut confirmed = near;
        confirmed.confirm_distinct = true;
        assert_eq!(c.create(confirmed, &any_tool), Ok(1));
    }

    #[test]
    fn un_outil_sans_rapport_n_est_pas_proche() {
        let c = C::new();
        c.create(
            draft(
                "list_open_tasks",
                "Liste les tâches ouvertes du plan",
                "t/list",
                "plan",
            ),
            &any_tool,
        )
        .unwrap();
        assert_eq!(
            c.create(
                draft(
                    "rotate_backup_keys",
                    "Fait tourner les clés de sauvegarde",
                    "k/rotate",
                    "kid"
                ),
                &any_tool
            ),
            Ok(1)
        );
    }

    #[test]
    fn editer_exige_la_version_courante_et_garde_tout_l_historique() {
        let c = C::new();
        c.create(draft("alpha_un", "Premier outil", "t/a", "k"), &any_tool)
            .unwrap();
        let change = ToolChange {
            description: Some("Premier outil, corrigé".to_string()),
            note: "précision".to_string(),
            ..ToolChange::default()
        };
        assert_eq!(c.edit("alpha_un", 1, change.clone(), &any_tool), Ok(2));
        let err = c.edit("alpha_un", 1, change, &any_tool).unwrap_err();
        assert_eq!(
            err,
            CatalogError::Stale {
                name: "alpha_un".into(),
                expected: 1,
                current: 2
            }
        );
        let record = c.get("alpha_un").unwrap();
        assert_eq!(record.versions.len(), 2);
        assert_eq!(record.version(1).unwrap().description, "Premier outil");
        assert_eq!(record.current().note, "précision");
    }

    #[test]
    fn editer_sans_rien_changer_est_refuse() {
        let c = C::new();
        c.create(draft("alpha_un", "Premier outil", "t/a", "k"), &any_tool)
            .unwrap();
        let same = ToolChange {
            description: Some("Premier outil".to_string()),
            ..ToolChange::default()
        };
        assert_eq!(
            c.edit("alpha_un", 1, same, &any_tool).unwrap_err().code(),
            "nothing_changed"
        );
    }

    #[test]
    fn le_retour_arriere_copie_l_ancienne_version_dans_une_nouvelle() {
        let c = C::new();
        c.create(draft("alpha_un", "Version un", "t/a", "k"), &any_tool)
            .unwrap();
        c.edit(
            "alpha_un",
            1,
            ToolChange {
                description: Some("Version deux".into()),
                ..ToolChange::default()
            },
            &any_tool,
        )
        .unwrap();
        assert_eq!(c.rollback("alpha_un", 1, 2, &any_tool), Ok(3));
        let r = c.get("alpha_un").unwrap();
        assert_eq!(r.versions.len(), 3, "rien n'est réécrit");
        assert_eq!(r.current().description, "Version un");
        assert_eq!(r.current().note, "retour à la v1");
        assert_eq!(r.version(2).unwrap().description, "Version deux");
    }

    #[test]
    fn un_outil_retire_n_est_plus_cherche_et_le_retour_arriere_le_reactive() {
        let c = C::new();
        c.create(
            draft("alpha_un", "Liste les factures", "t/a", "k"),
            &any_tool,
        )
        .unwrap();
        assert_eq!(c.search("factures", 5).len(), 1);
        c.retire("alpha_un", "obsolète", None).unwrap();
        assert!(c.search("factures", 5).is_empty());
        assert_eq!(
            c.edit("alpha_un", 1, ToolChange::default(), &any_tool)
                .unwrap_err()
                .code(),
            "retired"
        );
        assert_eq!(c.rollback("alpha_un", 1, 1, &any_tool), Ok(2));
        assert_eq!(c.search("factures", 5).len(), 1);
    }

    #[test]
    fn le_plafond_de_versions_ne_sort_jamais_la_courante() {
        let c = C::new();
        c.create(draft("alpha_un", "d0", "t/a", "k"), &any_tool)
            .unwrap();
        for i in 1..=(MAX_VERSIONS as u32 + 5) {
            c.edit(
                "alpha_un",
                i,
                ToolChange {
                    description: Some(format!("d{i}")),
                    ..ToolChange::default()
                },
                &any_tool,
            )
            .unwrap();
        }
        let r = c.get("alpha_un").unwrap();
        assert_eq!(r.versions.len(), MAX_VERSIONS);
        assert_eq!(r.dropped, 6);
        assert_eq!(r.current().version, MAX_VERSIONS as u32 + 6);
    }

    #[test]
    fn la_recherche_trouve_sans_accent_ni_pluriel_et_classe_par_pertinence() {
        let c = C::new();
        c.create(
            draft(
                "list_open_tasks",
                "Liste les tâches ouvertes",
                "t/list",
                "plan",
            ),
            &any_tool,
        )
        .unwrap();
        c.create(
            draft("rotate_keys", "Fait tourner les clés", "k/rot", "kid"),
            &any_tool,
        )
        .unwrap();
        let hits = c.search("taches ouvertes", 5);
        assert_eq!(hits[0].name, "list_open_tasks");
        assert!(hits.iter().all(|h| h.name != "rotate_keys"), "{hits:?}");
        assert!(c.search("zzzz", 5).is_empty());
        assert!(c.search("", 5).is_empty());
    }

    #[test]
    fn a_pertinence_egale_l_outil_fiable_passe_devant_l_outil_fragile() {
        let c = C::new();
        let mut a = draft("rapport_alpha", "Génère le rapport mensuel", "t/a", "k");
        a.confirm_distinct = true;
        let mut b = draft("rapport_bravo", "Génère le rapport mensuel", "t/b", "k");
        b.confirm_distinct = true;
        c.create(a, &any_tool).unwrap();
        c.create(b, &any_tool).unwrap();
        // bravo réussit quatre fois PUIS alpha échoue quatre fois : alpha est le plus RÉCENT.
        // Le repli à égalité est la récence ; si la fiabilité n'entrait pas dans le classement,
        // alpha passerait devant. Seule la fiabilité peut donc expliquer l'ordre attendu.
        for _ in 0..4 {
            c.record_use("rapport_bravo", 1, Usage::Ok);
        }
        for _ in 0..4 {
            c.record_use("rapport_alpha", 1, Usage::Failed);
        }
        let hits = c.search("rapport mensuel", 5);
        assert_eq!(hits[0].name, "rapport_bravo", "{hits:?}");
        assert!(hits[1].fragile && !hits[0].fragile, "{hits:?}");
        assert!(
            (hits[0].score - hits[1].score).abs() < 1e-9,
            "même pertinence"
        );
    }

    #[test]
    fn le_renforcement_se_compte_par_version() {
        let c = C::new();
        c.create(draft("alpha_un", "d0", "t/a", "k"), &any_tool)
            .unwrap();
        c.record_use("alpha_un", 1, Usage::Ok);
        c.record_use("alpha_un", 1, Usage::Refused);
        c.edit(
            "alpha_un",
            1,
            ToolChange {
                description: Some("d1".into()),
                ..ToolChange::default()
            },
            &any_tool,
        )
        .unwrap();
        let r = c.get("alpha_un").unwrap();
        assert_eq!(
            (
                r.version(1).unwrap().stats.uses,
                r.version(1).unwrap().stats.refused
            ),
            (2, 1)
        );
        assert_eq!(
            r.current().stats,
            ToolStats::default(),
            "une version neuve repart de zéro"
        );
        // Une version ou un outil inconnus ne comptent pour personne.
        c.record_use("alpha_un", 99, Usage::Ok);
        c.record_use("nulle_part", 1, Usage::Ok);
        assert_eq!(c.get("alpha_un").unwrap().version(1).unwrap().stats.uses, 2);
    }

    #[test]
    fn une_recette_vide_trop_longue_ou_orpheline_est_refusee() {
        let c = C::new();
        let mut d = draft("alpha_un", "d", "t/a", "k");
        d.steps.clear();
        assert_eq!(c.create(d, &any_tool).unwrap_err().code(), "bad_steps");
        let mut d = draft("alpha_un", "d", "t/a", "k");
        d.steps = (0..=MAX_STEPS)
            .map(|i| RecipeStep {
                tool: format!("t/{i}"),
                args: json!({"k": "{{x}}"}),
                pipeline: None,
            })
            .collect();
        assert_eq!(c.create(d, &any_tool).unwrap_err().code(), "bad_steps");
        let mut d = draft("alpha_un", "d", "t/a", "k");
        d.steps[0].args = json!({"k": "{{absent}}"});
        let err = c.create(d, &any_tool).unwrap_err();
        assert!(err.to_string().contains("absent"), "{err}");
        let mut d = draft("alpha_un", "d", "t/a", "k");
        d.steps[0].args = json!({"k": "{{x"});
        assert_eq!(c.create(d, &any_tool).unwrap_err().code(), "bad_steps");
    }

    #[test]
    fn le_controle_de_l_hote_sur_les_etapes_est_applique_a_la_creation_et_a_l_edition() {
        let c = C::new();
        let only_t = |t: &str| {
            if t.starts_with("t/") {
                Ok(())
            } else {
                Err("non offert par l'hôte".to_string())
            }
        };
        assert_eq!(
            c.create(draft("alpha_un", "d", "shell/run", "k"), &only_t)
                .unwrap_err()
                .code(),
            "bad_steps"
        );
        c.create(draft("alpha_un", "d", "t/a", "k"), &only_t)
            .unwrap();
        let change = ToolChange {
            steps: Some(vec![RecipeStep {
                tool: "shell/run".into(),
                args: json!({"k": "{{x}}"}),
                pipeline: None,
            }]),
            ..ToolChange::default()
        };
        assert_eq!(
            c.edit("alpha_un", 1, change, &only_t).unwrap_err().code(),
            "bad_steps"
        );
    }

    #[test]
    fn les_noms_invalides_sont_refuses() {
        let c = C::new();
        for bad in [
            "",
            "ab",
            "Alpha",
            "1alpha",
            "al pha",
            "alpha-un",
            &"a".repeat(41),
        ] {
            assert_eq!(
                c.create(draft(bad, "d", "t/a", "k"), &any_tool)
                    .unwrap_err()
                    .code(),
                "bad_name",
                "{bad:?}"
            );
        }
    }

    #[test]
    fn les_parametres_mal_formes_sont_refuses() {
        let c = C::new();
        for schema in [
            json!("x"),
            json!({"type": "array"}),
            json!({"type": "object"}),
            json!({"type": "object", "properties": {"x": {}}}),
            json!({"type": "object", "properties": {"x": {"type": "string"}}, "required": ["y"]}),
            json!({"type": "object", "properties": {"X": {"type": "string"}}}),
        ] {
            let mut d = draft("alpha_un", "d", "t/a", "k");
            d.parameters = schema.clone();
            d.steps[0].args = json!({});
            assert_eq!(
                c.create(d, &any_tool).unwrap_err().code(),
                "bad_parameters",
                "{schema}"
            );
        }
    }

    #[test]
    fn le_catalogue_plein_refuse_une_creation() {
        let c = C::new();
        for i in 0..MAX_TOOLS {
            let mut d = draft(
                &format!("outil_{i:03}"),
                &format!("zz{i} qq{i}"),
                &format!("t/{i}"),
                "k",
            );
            d.confirm_distinct = true;
            c.create(d, &any_tool).unwrap();
        }
        let mut d = draft("un_de_trop", "ww vv", "t/extra", "k");
        d.confirm_distinct = true;
        assert_eq!(
            c.create(d, &any_tool).unwrap_err(),
            CatalogError::Full {
                capacity: MAX_TOOLS
            }
        );
    }

    // ----- la fusion, isolée --------------------------------------------------------

    #[test]
    fn la_fusion_est_le_rrf_k60_poids_deux_un() {
        // « b » : 2/62 + 1/61 ; « a » : 2/61. La somme des deux listes passe devant.
        assert_eq!(fusionner(&["a", "b"], &["b"]), ["b", "a"]);
        // Vectoriel seul : l'ordre de sa liste, derrière tout lexical de rang raisonnable.
        assert_eq!(fusionner(&["a"], &["z", "c"]), ["a", "z", "c"]);
    }

    #[test]
    fn a_egalite_exacte_le_nom_departage() {
        // Rang lexical 64 contre rang vectoriel 2 : 2/124 = 1/62, la même fraction.
        let remplissage: Vec<String> = (0..63).map(|i| format!("l{i:02}")).collect();
        let mut lexique: Vec<&str> = remplissage.iter().map(String::as_str).collect();
        lexique.push("zz_lexical");
        let ordre = fusionner(&lexique, &["premier", "aa_vectoriel"]);
        let place = |n: &str| ordre.iter().position(|x| *x == n).unwrap();
        assert_eq!(
            place("aa_vectoriel") + 1,
            place("zz_lexical"),
            "ex æquo : le nom, et rien entre eux"
        );
    }

    #[test]
    fn un_doublon_ne_consomme_pas_de_rang() {
        assert_eq!(
            fusionner(&["a", "b"], &["b", "b", "b", "a"]),
            fusionner(&["a", "b"], &["b", "a"])
        );
        assert_eq!(fusionner(&["a", "a", "b"], &[]), ["a", "b"]);
    }

    // ----- le dépôt -----------------------------------------------------------------

    #[test]
    fn le_depot_en_memoire_respecte_le_contrat() {
        block_on(crate::conformance::check_repo(&|| {
            Rc::new(MemRepo::default())
        }));
    }

    #[test]
    fn deux_catalogues_sur_le_meme_depot_voient_les_memes_outils() {
        let repo: Rc<dyn ToolRepo> = Rc::new(MemRepo::default());
        let (a, b) = (C::with_repo(repo.clone()), C::with_repo(repo));
        a.create(
            draft("alpha_un", "Premier outil de listing", "t/a", "k"),
            &any_tool,
        )
        .unwrap();
        assert_eq!(b.get("alpha_un").unwrap().current().version, 1);
        b.edit(
            "alpha_un",
            1,
            ToolChange {
                description: Some("Premier outil, corrigé".into()),
                ..ToolChange::default()
            },
            &any_tool,
        )
        .unwrap();
        assert_eq!(a.get("alpha_un").unwrap().current().version, 2);
        // Et un clone partage le dépôt, il ne le copie pas.
        let c = a.clone();
        c.retire("alpha_un", "obsolète", None).unwrap();
        assert!(!a.get("alpha_un").unwrap().is_active());
    }

    /// Un dépôt dont l'écriture peut tomber, par-dessus un vrai.
    struct Failing {
        inner: MemRepo,
        broken: Cell<bool>,
        read_broken: Cell<bool>,
    }

    impl Failing {
        fn new() -> Rc<Self> {
            Rc::new(Self {
                inner: MemRepo::default(),
                broken: Cell::new(false),
                read_broken: Cell::new(false),
            })
        }
        fn reading(&self) -> Result<(), String> {
            if self.read_broken.get() {
                Err("graphe injoignable".into())
            } else {
                Ok(())
            }
        }
    }

    #[async_trait(?Send)]
    impl ToolRepo for Failing {
        async fn get(&self, n: &str) -> Result<Option<ToolRecord>, String> {
            self.reading()?;
            self.inner.get(n).await
        }
        async fn put(&self, r: &ToolRecord) -> Result<(), String> {
            if self.broken.get() {
                Err("disque plein".into())
            } else {
                self.inner.put(r).await
            }
        }
        async fn len(&self) -> Result<usize, String> {
            self.reading()?;
            self.inner.len().await
        }
        async fn active_len(&self) -> Result<usize, String> {
            self.reading()?;
            self.inner.active_len().await
        }
        async fn active_with_steps(
            &self,
            h: &str,
            e: Option<&str>,
        ) -> Result<Option<String>, String> {
            self.reading()?;
            self.inner.active_with_steps(h, e).await
        }
        async fn candidates(&self, q: &str, k: usize) -> Result<Vec<String>, String> {
            self.reading()?;
            self.inner.candidates(q, k).await
        }
        async fn recent(&self, n: usize) -> Result<Vec<(String, u64)>, String> {
            self.reading()?;
            self.inner.recent(n).await
        }
        async fn tick(&self) -> Result<u64, String> {
            self.reading()?;
            self.inner.tick().await
        }
    }

    #[test]
    fn une_lecture_qui_echoue_n_est_pas_une_absence_et_create_n_ecrase_rien() {
        // Le scénario qui a fait rendre les lectures faillibles : le graphe natif tombe pendant
        // `get`. Si cela se lisait « absent », `create` écraserait un outil existant.
        let repo = Failing::new();
        let c = C::with_repo(repo.clone());
        c.create(
            draft("alpha_un", "Premier outil de listing", "t/a", "k"),
            &any_tool,
        )
        .unwrap();
        let before = repo.inner.tools.borrow().get("alpha_un").cloned();
        repo.read_broken.set(true);
        let mut again = draft("alpha_un", "Un autre outil, même nom", "t/b", "k");
        again.confirm_distinct = true;
        let err = c.create(again, &any_tool).unwrap_err();
        assert_eq!(err.code(), "storage", "{err}");
        repo.read_broken.set(false);
        assert_eq!(
            repo.inner.tools.borrow().get("alpha_un").cloned(),
            before,
            "l'outil existant n'a pas été écrasé"
        );
        // Mêmes garanties pour l'édition et la recherche : une erreur, pas un « inconnu ».
        repo.read_broken.set(true);
        assert_eq!(
            block_on(c.0.edit("alpha_un", 1, ToolChange::default(), &any_tool))
                .unwrap_err()
                .code(),
            "storage"
        );
        assert_eq!(
            block_on(c.0.search("listing", 5)).unwrap_err().code(),
            "storage"
        );
        assert_eq!(block_on(c.0.get("alpha_un")).unwrap_err().code(), "storage");
    }

    #[test]
    fn un_echec_du_depot_annule_l_operation_et_ne_change_rien() {
        let repo = Failing::new();
        let c = C::with_repo(repo.clone());
        c.create(
            draft("alpha_un", "Premier outil de listing", "t/a", "k"),
            &any_tool,
        )
        .unwrap();
        repo.broken.set(true);
        let err = c
            .create(
                draft("bravo_deux", "Tout autre vocabulaire ici", "t/b", "k"),
                &any_tool,
            )
            .unwrap_err();
        assert_eq!(err.code(), "storage", "{err}");
        let edit = ToolChange {
            description: Some("autre".into()),
            ..ToolChange::default()
        };
        assert_eq!(
            c.edit("alpha_un", 1, edit, &any_tool).unwrap_err().code(),
            "storage"
        );
        assert_eq!(
            c.retire("alpha_un", "x", None).unwrap_err().code(),
            "storage"
        );
        // Rien n'a changé : ni le second outil, ni une version, ni le statut.
        assert_eq!(c.len(), 1);
        assert_eq!(c.get("alpha_un").unwrap().current().version, 1);
        assert!(c.get("alpha_un").unwrap().is_active());
        repo.broken.set(false);
        assert_eq!(
            c.edit(
                "alpha_un",
                1,
                ToolChange {
                    description: Some("autre".into()),
                    ..ToolChange::default()
                },
                &any_tool
            ),
            Ok(2)
        );
    }

    #[test]
    fn l_empreinte_d_une_recette_ignore_l_ordre_des_cles_et_le_null() {
        let a = vec![RecipeStep {
            tool: "t".into(),
            args: json!({"a": 1, "b": {"y": 2, "x": 3}}),
            pipeline: None,
        }];
        let b = vec![RecipeStep {
            tool: "t".into(),
            args: json!({"b": {"x": 3, "y": 2}, "a": 1}),
            pipeline: None,
        }];
        assert_eq!(
            steps_hash(&a),
            steps_hash(&b),
            "l'ordre des clés ne change pas l'empreinte"
        );
        let nul = vec![RecipeStep {
            tool: "t".into(),
            args: Value::Null,
            pipeline: None,
        }];
        let vide = vec![RecipeStep {
            tool: "t".into(),
            args: json!({}),
            pipeline: None,
        }];
        assert_eq!(
            steps_hash(&nul),
            steps_hash(&vide),
            "null d'arguments = objet vide"
        );
        let autre = vec![RecipeStep {
            tool: "t".into(),
            args: json!({"a": 2, "b": {"y": 2, "x": 3}}),
            pipeline: None,
        }];
        assert_ne!(
            steps_hash(&a),
            steps_hash(&autre),
            "une valeur différente change l'empreinte"
        );
        let outil = vec![RecipeStep {
            tool: "u".into(),
            args: json!({"a": 1, "b": {"y": 2, "x": 3}}),
            pipeline: None,
        }];
        assert_ne!(
            steps_hash(&a),
            steps_hash(&outil),
            "un autre outil change l'empreinte"
        );
        // L'ordre des ÉTAPES, lui, compte.
        let ab = [a[0].clone(), outil[0].clone()];
        let ba = [outil[0].clone(), a[0].clone()];
        assert_ne!(steps_hash(&ab), steps_hash(&ba));
    }

    // ----- paramètres -------------------------------------------------------------

    #[test]
    fn la_substitution_garde_le_type_d_une_valeur_entiere_et_intercale_ailleurs() {
        let call = json!({"n": 7, "who": "Ada", "tags": ["a", "b"]});
        let out = render_args(
            &json!({"count": "{{n}}", "greeting": "Bonjour {{who}} ({{n}})", "list": "{{tags}}", "fixe": 3}),
            &call,
        )
        .unwrap();
        assert_eq!(
            out,
            json!({"count": 7, "greeting": "Bonjour Ada (7)", "list": ["a", "b"], "fixe": 3})
        );
    }

    #[test]
    fn un_parametre_optionnel_absent_retire_la_cle_au_lieu_d_envoyer_null() {
        let out = render_args(
            &json!({"q": "{{q}}", "limit": "{{limit}}"}),
            &json!({"q": "x"}),
        )
        .unwrap();
        assert_eq!(out, json!({"q": "x"}));
        let out = render_args(
            &json!({"q": "{{q}}", "limit": "{{limit}}"}),
            &json!({"q": "x", "limit": null}),
        )
        .unwrap();
        assert_eq!(
            out,
            json!({"q": "x"}),
            "un null explicite est traité comme absent"
        );
    }

    #[test]
    fn la_substitution_ne_reevalue_pas_une_valeur_qui_contient_des_accolades() {
        // Une valeur d'appel qui ressemble à un paramètre reste du TEXTE : pas d'injection
        // de second niveau.
        let out = render_args(
            &json!({"a": "{{v}}", "b": "pre {{v}}"}),
            &json!({"v": "{{w}}", "w": "secret"}),
        )
        .unwrap();
        assert_eq!(out, json!({"a": "{{w}}", "b": "pre {{w}}"}));
    }

    #[test]
    fn des_arguments_trop_gros_apres_substitution_sont_refuses() {
        let big = "x".repeat(MAX_STEP_ARGS_BYTES);
        assert!(render_args(&json!({"a": "{{v}}"}), &json!({"v": big})).is_err());
    }

    #[test]
    fn la_validation_d_appel_controle_requis_inconnus_et_types() {
        let schema = json!({
            "type": "object",
            "properties": {"q": {"type": "string"}, "n": {"type": "integer"}, "f": {"type": "boolean"}},
            "required": ["q"]
        });
        assert_eq!(
            validate_args(&schema, &json!({"q": "x", "n": 3, "f": true})),
            Ok(())
        );
        assert!(
            validate_args(&schema, &json!({}))
                .unwrap_err()
                .contains("manquant")
        );
        assert!(
            validate_args(&schema, &json!({"q": null}))
                .unwrap_err()
                .contains("manquant")
        );
        assert!(
            validate_args(&schema, &json!({"q": "x", "z": 1}))
                .unwrap_err()
                .contains("inconnu")
        );
        assert!(
            validate_args(&schema, &json!({"q": 5}))
                .unwrap_err()
                .contains("attendu string")
        );
        assert!(
            validate_args(&schema, &json!({"q": "x", "n": 1.5}))
                .unwrap_err()
                .contains("integer")
        );
        assert!(validate_args(&schema, &json!("texte")).is_err());
    }

    #[test]
    fn les_jetons_retirent_accents_mots_vides_et_pluriel() {
        assert_eq!(
            tokens("Liste les tâches OUVERTES du plan"),
            ["liste", "tache", "ouverte", "plan"]
        );
        assert!(tokens("le la de").is_empty());
    }

    #[test]
    fn un_brouillon_reste_propose_apres_un_retour_arriere_et_aucun_chemin_ne_l_active() {
        let repo: Rc<dyn ToolRepo> = Rc::new(MemRepo::default());
        let c = C::with_repo(Rc::clone(&repo));
        c.create(
            draft("alpha_un", "Liste les factures", "t/a", "k"),
            &any_tool,
        )
        .unwrap();
        c.edit(
            "alpha_un",
            1,
            ToolChange {
                description: Some("Version deux".into()),
                ..ToolChange::default()
            },
            &any_tool,
        )
        .unwrap();
        // Un brouillon distillé : même historique, état Proposé.
        let mut draft_record = c.get("alpha_un").unwrap();
        draft_record.status = ToolStatus::Proposed;
        block_on(repo.put(&draft_record)).unwrap();

        // Le retour arrière d'un brouillon reste un brouillon.
        assert_eq!(c.rollback("alpha_un", 1, 2, &any_tool), Ok(3));
        assert_eq!(c.get("alpha_un").unwrap().status, ToolStatus::Proposed);

        // Aucun autre chemin d'écriture ne le rend actif.
        let change = ToolChange {
            description: Some("Autre".into()),
            ..ToolChange::default()
        };
        assert!(c.edit("alpha_un", 3, change, &any_tool).is_err());
        assert!(
            c.create(
                draft("alpha_un", "Liste les factures", "t/a", "k"),
                &any_tool
            )
            .is_err()
        );
        assert!(c.retire("alpha_un", "x", None).is_err());
        assert_eq!(c.get("alpha_un").unwrap().status, ToolStatus::Proposed);
        assert!(
            c.search("factures", 5).is_empty(),
            "un brouillon n'est pas cherché"
        );
    }
}
